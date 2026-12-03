#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Validate LushText v1 persistent JSON schemas with pinned `cue` CLI.

Checks:
1. 1-to-1 parity between every `pub const KIND_*` in
   `crates/lushtext-services/src/persistence/json_format.rs`, this registry,
   and `crates/lushtext-services/schemas/persistence/v1/*.cue` closed/open definitions.
2. CUE package compilation (`cue vet -c .`).
3. Every checked-in fixture under
   `crates/lushtext-services/tests/fixtures/persistent_json/`:
   - positive v1 fixtures pass closed writer schemas (`#<Kind>V1`),
   - additive unknown-field fixtures pass open reader schemas (`#<Kind>V1Open`)
     and fail closed writer schemas,
   - negative fixtures fail both closed writer and open reader schemas.
4. Rust-serialized fixtures exported by `persistent_json_format::export_cue_validation_fixtures`
   across all 18 `KIND_*` envelopes (including `.jsonl` and additive unknown-field reader fixtures)
   plus synthetic minimal/maximal/negative corpus validation.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
JSON_FORMAT_PATH = (
    REPO_ROOT / "crates" / "lushtext-services" / "src" / "persistence" / "json_format.rs"
)
SCHEMA_DIR = (
    REPO_ROOT / "crates" / "lushtext-services" / "schemas" / "persistence" / "v1"
)
FIXTURES_DIR = (
    REPO_ROOT / "crates" / "lushtext-services" / "tests" / "fixtures" / "persistent_json"
)
TOOLING_PINS_PATH = REPO_ROOT / "scripts" / "tooling-pins.toml"

KIND_CONST_RE = re.compile(
    r'pub\s+const\s+(KIND_[A-Z0-9_]+)\s*:\s*&str\s*=\s*"([^"]+)"\s*;'
)
CUE_DEF_RE = re.compile(r"^(#[A-Za-z0-9_]+)\s*:", re.MULTILINE)

SAMPLE_SHA256_A = "a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447"
SAMPLE_SHA256_B = "6db7d803e74f1ffa7d8f5adc0bf95b3e15bf4c8373fffadf546227cc6c6742cb"
SAMPLE_SIDECAR_A = "923e82eb674b3aac3a2c14e33d32267c"
SAMPLE_SIDECAR_B = "f630ad93b344dd6bd04d44ecde70b128"


@dataclass(frozen=True)
class SchemaPair:
    writer_def: str
    reader_def: str


KIND_SCHEMAS: dict[str, SchemaPair] = {
    "dev.cominotti.lushtext.workspace-state": SchemaPair(
        "#WorkspaceStateV1", "#WorkspaceStateV1Open"
    ),
    "dev.cominotti.lushtext.recent-documents": SchemaPair(
        "#RecentDocumentsV1", "#RecentDocumentsV1Open"
    ),
    "dev.cominotti.lushtext.saved-searches": SchemaPair(
        "#SavedSearchesV1", "#SavedSearchesV1Open"
    ),
    "dev.cominotti.lushtext.search-history": SchemaPair(
        "#SearchHistoryV1", "#SearchHistoryV1Open"
    ),
    "dev.cominotti.lushtext.session": SchemaPair("#SessionV1", "#SessionV1Open"),
    "dev.cominotti.lushtext.draft-manifest": SchemaPair(
        "#DraftManifestV1", "#DraftManifestV1Open"
    ),
    "dev.cominotti.lushtext.bookmark-sidecar": SchemaPair(
        "#BookmarkSidecarV1", "#BookmarkSidecarV1Open"
    ),
    "dev.cominotti.lushtext.document-note-sidecar": SchemaPair(
        "#DocumentNoteSidecarV1", "#DocumentNoteSidecarV1Open"
    ),
    "dev.cominotti.lushtext.folder-note-sidecar": SchemaPair(
        "#FolderNoteSidecarV1", "#FolderNoteSidecarV1Open"
    ),
    "dev.cominotti.lushtext.workspace-note-sidecar": SchemaPair(
        "#LegacyWorkspaceNoteSidecarV1", "#LegacyWorkspaceNoteSidecarV1Open"
    ),
    "dev.cominotti.lushtext.local-history-index": SchemaPair(
        "#LocalHistoryIndexV1", "#LocalHistoryIndexV1Open"
    ),
    "dev.cominotti.lushtext.migration-ledger": SchemaPair(
        "#MigrationLedgerV1", "#MigrationLedgerV1Open"
    ),
    "dev.cominotti.lushtext.replace-all-undo-manifest": SchemaPair(
        "#ReplaceUndoManifestV1", "#ReplaceUndoManifestV1Open"
    ),
    "dev.cominotti.lushtext.replace-all-undo-entry": SchemaPair(
        "#ReplaceUndoEntryV1", "#ReplaceUndoEntryV1Open"
    ),
    "dev.cominotti.lushtext.replace-all-undo-stream-entry": SchemaPair(
        "#ReplaceUndoStreamEntryV1", "#ReplaceUndoStreamEntryV1Open"
    ),
    "dev.cominotti.lushtext.replace-all-undo-cleanup-marker": SchemaPair(
        "#ReplaceUndoCleanupMarkerV1", "#ReplaceUndoCleanupMarkerV1Open"
    ),
    "dev.cominotti.lushtext.retired-replace-all-undo-backup": SchemaPair(
        "#RetiredReplaceUndoBackupV1", "#RetiredReplaceUndoBackupV1Open"
    ),
    "dev.cominotti.lushtext.format-upgrade-backup-manifest": SchemaPair(
        "#FormatUpgradeBackupManifestV1", "#FormatUpgradeBackupManifestV1Open"
    ),
}

REPO_WRITER_FIXTURES: dict[str, str] = {
    "bookmark-sidecar-v1.json": "#BookmarkSidecarV1",
    "document-note-sidecar-v1.json": "#DocumentNoteSidecarV1",
    "draft-manifest-v1.json": "#DraftManifestV1",
    "folder-note-sidecar-v1.json": "#FolderNoteSidecarV1",
    "legacy-folder-note-sidecar-v1.json": "#LegacyWorkspaceNoteSidecarV1",
    "local-history-index-v1.json": "#LocalHistoryIndexV1",
    "migration-ledger-v1.json": "#MigrationLedgerV1",
    "recent-documents-v1.json": "#RecentDocumentsV1",
    "replace-undo-cleanup-marker-v1.json": "#ReplaceUndoCleanupMarkerV1",
    "replace-undo-entry-v1.json": "#ReplaceUndoEntryV1",
    "replace-undo-manifest-launch-v1.json": "#ReplaceUndoManifestV1",
    "replace-undo-manifest-v1.json": "#ReplaceUndoManifestV1",
    "replace-undo-stream-entry-v1.json": "#ReplaceUndoStreamEntryV1",
    "saved-searches-v1.json": "#SavedSearchesV1",
    "search-history-v1.json": "#SearchHistoryV1",
    "session-missing-optional-v1.json": "#SessionV1",
    "session-v1.json": "#SessionV1",
    "workspace-state-v1.json": "#WorkspaceStateV1",
}

REPO_OPEN_ONLY_FIXTURES: dict[str, tuple[str, str]] = {
    "session-unknown-fields-v1.json": ("#SessionV1Open", "#SessionV1"),
    "replace-undo-stream-entry-unknown-field-v1.json": (
        "#ReplaceUndoStreamEntryV1Open",
        "#ReplaceUndoStreamEntryV1",
    ),
}

REPO_NEGATIVE_FIXTURES: dict[str, tuple[str, str]] = {
    "malformed.json": ("#SessionV1", "#SessionV1Open"),
    "session-unsupported-version.json": ("#SessionV1", "#SessionV1Open"),
    "session-wrong-kind.json": ("#SessionV1", "#SessionV1Open"),
    "workspace-old-shape.json": ("#WorkspaceStateV1", "#WorkspaceStateV1Open"),
}


def parse_json_format_kinds(json_format_path: Path) -> dict[str, str]:
    """Return {const_name: kind_string} for every `pub const KIND_*` in json_format.rs."""
    text = json_format_path.read_text(encoding="utf-8")
    kinds: dict[str, str] = {}
    for match in KIND_CONST_RE.finditer(text):
        const_name, kind_value = match.group(1), match.group(2)
        if const_name in kinds:
            raise ValueError(f"duplicate constant {const_name} in {json_format_path}")
        kinds[const_name] = kind_value
    if not kinds:
        raise ValueError(f"no KIND_* constants found in {json_format_path}")

    fn_start = text.find("pub const fn supported_version")
    if fn_start != -1:
        brace_start = text.find("{", fn_start)
        fn_end = text.find("\n}", brace_start) if brace_start != -1 else -1
        if brace_start != -1 and fn_end != -1:
            sv_body = text[brace_start + 1 : fn_end]
            for const_name in kinds:
                if const_name not in sv_body:
                    raise ValueError(
                        f"{const_name} is missing from supported_version() in {json_format_path}"
                    )
    return kinds


def collect_cue_definitions(schema_dir: Path) -> set[str]:
    """Return all `#Definition` names declared in `schema_dir/*.cue`."""
    defs: set[str] = set()
    for cue_file in sorted(schema_dir.glob("*.cue")):
        text = cue_file.read_text(encoding="utf-8")
        defs.update(CUE_DEF_RE.findall(text))
    return defs


def check_kind_parity(
    json_format_path: Path,
    registry: dict[str, SchemaPair],
    schema_dir: Path,
) -> list[str]:
    """Verify 1-to-1 parity across json_format.rs, registry, and .cue definitions."""
    errors: list[str] = []
    try:
        rust_kinds = parse_json_format_kinds(json_format_path)
    except ValueError as exc:
        return [str(exc)]

    rust_values = set(rust_kinds.values())
    if len(rust_values) != len(rust_kinds):
        errors.append(f"duplicate KIND_* string values in {json_format_path}")

    missing_in_registry = sorted(rust_values - set(registry))
    for kind in missing_in_registry:
        const_names = [k for k, v in rust_kinds.items() if v == kind]
        errors.append(
            f"unmapped KIND_* constant {', '.join(const_names)} ({kind!r}) missing from schema registry"
        )

    stale_in_registry = sorted(set(registry) - rust_values)
    for kind in stale_in_registry:
        errors.append(f"stale schema registry entry {kind!r} absent from {json_format_path}")

    if not schema_dir.is_dir():
        errors.append(f"missing CUE schema directory: {schema_dir}")
        return errors

    cue_defs = collect_cue_definitions(schema_dir)
    for kind, pair in sorted(registry.items()):
        for def_name in (pair.writer_def, pair.reader_def):
            if def_name not in cue_defs:
                errors.append(
                    f"schema definition {def_name} for {kind!r} not found in {schema_dir}"
                )
    for extra_def in (
        "#ReplaceUndoStreamEntryJsonlV1",
        "#ReplaceUndoStreamEntryJsonlV1Open",
    ):
        if extra_def not in cue_defs:
            errors.append(f"JSONL schema definition {extra_def} not found in {schema_dir}")

    return errors


def resolve_cue_binary(pins_path: Path = TOOLING_PINS_PATH) -> tuple[str | None, str | None]:
    """Return `(cue_path, error_message)` after checking pinned `version_prefix`."""
    pins = tomllib.loads(pins_path.read_text(encoding="utf-8"))
    cue_pin = pins.get("tools", {}).get("cue")
    if not isinstance(cue_pin, dict):
        return None, f"missing [tools.cue] in {pins_path}"
    version_flag = str(cue_pin.get("version_flag", "version"))
    version_prefix = str(cue_pin.get("version_prefix", ""))
    cue_bin = shutil.which("cue")
    if cue_bin is None:
        return None, "cue binary not found on PATH"
    proc = subprocess.run(
        [cue_bin, version_flag],
        capture_output=True,
        text=True,
        check=False,
    )
    first_line = proc.stdout.splitlines()[0] if proc.stdout.splitlines() else ""
    if proc.returncode != 0 or not first_line.startswith(version_prefix):
        return (
            None,
            f"cue version mismatch at {cue_bin}: got {first_line!r}, expected prefix {version_prefix!r}",
        )
    return cue_bin, None


def cue_vet(
    cue_bin: str,
    schema_dir: Path,
    definition: str | None,
    data_files: list[Path],
) -> tuple[bool, str]:
    """Run `cue vet -c` against `schema_dir` and optional `data_files`."""
    cmd = [cue_bin, "vet", "-c"]
    if definition is not None:
        cmd.extend(["-d", definition])
    cmd.append(".")
    cmd.extend(str(p.resolve()) for p in data_files)
    proc = subprocess.run(
        cmd,
        cwd=schema_dir,
        capture_output=True,
        text=True,
        check=False,
    )
    output = (proc.stderr or proc.stdout).strip()
    return proc.returncode == 0, output


def _identity_doc(file_identity: dict[str, int] | None = None) -> dict[str, object]:
    doc: dict[str, object] = {
        "display_path": "/tmp/project/src/main.rs",
        "canonical_path": "/tmp/project/src/main.rs",
        "sidecar_id": SAMPLE_SIDECAR_A,
    }
    if file_identity is not None:
        doc["last_file_identity"] = file_identity
    return doc


def synthetic_positive_cases() -> dict[str, list[tuple[str, dict[str, object]]]]:
    """Return minimal and maximal valid v1 writer payloads for all 18 KIND_* types."""
    return {
        "dev.cominotti.lushtext.workspace-state": [
            (
                "minimal-all-scope",
                {
                    "kind": "dev.cominotti.lushtext.workspace-state",
                    "version": 1,
                    "data": {"current_scope": {"kind": "all"}, "workspaces": []},
                },
            ),
            (
                "maximal-workspace-scope",
                {
                    "kind": "dev.cominotti.lushtext.workspace-state",
                    "version": 1,
                    "data": {
                        "current_scope": {
                            "kind": "workspace",
                            "workspace_id": "ws-1",
                        },
                        "workspaces": [
                            {
                                "id": "ws-1",
                                "name": "Main",
                                "folders": [
                                    {"id": "f-1", "path": "/tmp/project"},
                                    {"id": "f-2", "path": "/tmp/docs"},
                                ],
                            }
                        ],
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.recent-documents": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.recent-documents",
                    "version": 1,
                    "data": {"entries": []},
                },
            ),
            (
                "maximal-entries",
                {
                    "kind": "dev.cominotti.lushtext.recent-documents",
                    "version": 1,
                    "data": {
                        "entries": [
                            {
                                "path": "/tmp/link.rs",
                                "canonical_path": "/tmp/real.rs",
                                "last_opened_secs": 1780720800,
                            },
                            {
                                "path": "/tmp/other.rs",
                                "last_opened_secs": 1780720700,
                            },
                        ]
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.saved-searches": [
            (
                "minimal-empty",
                {"kind": "dev.cominotti.lushtext.saved-searches", "version": 1, "data": []},
            ),
            (
                "maximal-with-hidden",
                {
                    "kind": "dev.cominotti.lushtext.saved-searches",
                    "version": 1,
                    "data": [
                        {
                            "name": "All TODOs",
                            "query": "TODO",
                            "case_sensitive": True,
                            "regex": False,
                            "whole_word": True,
                            "gitignore": False,
                            "glob": "*.rs",
                            "hidden": True,
                        }
                    ],
                },
            ),
        ],
        "dev.cominotti.lushtext.search-history": [
            (
                "minimal-empty",
                {"kind": "dev.cominotti.lushtext.search-history", "version": 1, "data": []},
            ),
            (
                "maximal-with-hidden",
                {
                    "kind": "dev.cominotti.lushtext.search-history",
                    "version": 1,
                    "data": [
                        {
                            "query": "fn\\s+\\w+",
                            "case_sensitive": False,
                            "regex": True,
                            "whole_word": False,
                            "gitignore": True,
                            "glob": None,
                            "hidden": False,
                        }
                    ],
                },
            ),
        ],
        "dev.cominotti.lushtext.session": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.session",
                    "version": 1,
                    "data": {"tabs": [], "active_tab_index": None},
                },
            ),
            (
                "maximal-tabs",
                {
                    "kind": "dev.cominotti.lushtext.session",
                    "version": 1,
                    "data": {
                        "tabs": [
                            {
                                "path": "/tmp/a.rs",
                                "cursor_line": 10,
                                "cursor_col": 4,
                                "scroll_line": 2,
                                "pinned": True,
                            },
                            {
                                "path": None,
                                "draft_id": "untitled-0000000000000001",
                                "cursor_line": 0,
                                "cursor_col": 0,
                                "scroll_line": 0,
                                "pinned": False,
                            },
                        ],
                        "active_tab_index": 0,
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.draft-manifest": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.draft-manifest",
                    "version": 1,
                    "data": {"drafts": []},
                },
            ),
            (
                "maximal-all-freshness-variants",
                {
                    "kind": "dev.cominotti.lushtext.draft-manifest",
                    "version": 1,
                    "data": {
                        "drafts": [
                            {
                                "draft_id": "untitled-0000000000000001",
                                "original_path": None,
                                "saved_at_secs": 1780720800,
                            },
                            {
                                "draft_id": SAMPLE_SIDECAR_A,
                                "original_path": "/tmp/project/src/main.rs",
                                "backing_freshness": {
                                    "kind": "verified",
                                    "mtime": {"secs": 1780720800, "nanos": 999999999},
                                    "byte_size": 128,
                                    "file_identity": {"device": 12, "inode": 345},
                                    "backing_sha256": SAMPLE_SHA256_A,
                                },
                                "saved_at_secs": 1780720810,
                            },
                            {
                                "draft_id": SAMPLE_SIDECAR_B,
                                "original_path": "/tmp/project/src/lib.rs",
                                "backing_freshness": {"kind": "unknown_at_save"},
                                "saved_at_secs": 1780720820,
                            },
                            {
                                "draft_id": "0123456789abcdef0123456789abcdef",
                                "original_path": "/tmp/project/src/mod.rs",
                                "backing_freshness": {"kind": "unproven_leftover"},
                                "saved_at_secs": 1780720830,
                            },
                        ],
                        "cleanup_continuation": {
                            "last_completed_file_name": "923e82eb674b3aac3a2c14e33d32267c.draft",
                            "wraparound_pending": True,
                        },
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.bookmark-sidecar": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.bookmark-sidecar",
                    "version": 1,
                    "data": {"identity": _identity_doc(), "bookmarks": []},
                },
            ),
            (
                "maximal-with-file-identity",
                {
                    "kind": "dev.cominotti.lushtext.bookmark-sidecar",
                    "version": 1,
                    "data": {
                        "identity": _identity_doc({"device": 7, "inode": 42}),
                        "bookmarks": [
                            {
                                "id": "bookmark-1",
                                "line": 4,
                                "label": None,
                                "created_at_secs": 10,
                                "updated_at_secs": 20,
                            }
                        ],
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.document-note-sidecar": [
            (
                "minimal",
                {
                    "kind": "dev.cominotti.lushtext.document-note-sidecar",
                    "version": 1,
                    "data": {
                        "identity": _identity_doc(),
                        "note": {
                            "text": "",
                            "created_at_secs": 0,
                            "updated_at_secs": 0,
                        },
                    },
                },
            ),
            (
                "maximal",
                {
                    "kind": "dev.cominotti.lushtext.document-note-sidecar",
                    "version": 1,
                    "data": {
                        "identity": _identity_doc({"device": 7, "inode": 42}),
                        "note": {
                            "text": "Important invariants",
                            "created_at_secs": 100,
                            "updated_at_secs": 200,
                        },
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.folder-note-sidecar": [
            (
                "minimal",
                {
                    "kind": "dev.cominotti.lushtext.folder-note-sidecar",
                    "version": 1,
                    "data": {
                        "identity": {
                            "display_folder": "/tmp/project",
                            "canonical_folder": "/tmp/project",
                            "sidecar_id": SAMPLE_SIDECAR_B,
                        },
                        "note": {
                            "text": "Folder overview",
                            "created_at_secs": 1,
                            "updated_at_secs": 2,
                        },
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.workspace-note-sidecar": [
            (
                "legacy-root-fields",
                {
                    "kind": "dev.cominotti.lushtext.workspace-note-sidecar",
                    "version": 1,
                    "data": {
                        "identity": {
                            "display_root": "/tmp/project",
                            "canonical_root": "/tmp/project",
                            "sidecar_id": SAMPLE_SIDECAR_B,
                        },
                        "note": {
                            "text": "Legacy note",
                            "created_at_secs": 1,
                            "updated_at_secs": 2,
                        },
                    },
                },
            ),
            (
                "folder-fields",
                {
                    "kind": "dev.cominotti.lushtext.workspace-note-sidecar",
                    "version": 1,
                    "data": {
                        "identity": {
                            "display_folder": "/tmp/project",
                            "canonical_folder": "/tmp/project",
                            "sidecar_id": SAMPLE_SIDECAR_B,
                        },
                        "note": {
                            "text": "Upgraded fields",
                            "created_at_secs": 1,
                            "updated_at_secs": 2,
                        },
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.local-history-index": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.local-history-index",
                    "version": 1,
                    "data": {"identity": _identity_doc(), "snapshots": []},
                },
            ),
            (
                "maximal-all-origins",
                {
                    "kind": "dev.cominotti.lushtext.local-history-index",
                    "version": 1,
                    "data": {
                        "identity": _identity_doc({"device": 7, "inode": 42}),
                        "snapshots": [
                            {
                                "snapshot_id": f"history-{idx}",
                                "captured_at_millis": 1780720800000 + idx,
                                "origin": origin,
                                "byte_len": idx,
                                "content_sha256": SAMPLE_SHA256_A,
                            }
                            for idx, origin in enumerate(
                                ("Baseline", "Periodic", "Save", "RestoreSafety", "Recovered")
                            )
                        ],
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.migration-ledger": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.migration-ledger",
                    "version": 1,
                    "data": {"next_generation": 1, "entries": []},
                },
            ),
            (
                "maximal-all-stages-and-outcomes",
                {
                    "kind": "dev.cominotti.lushtext.migration-ledger",
                    "version": 1,
                    "data": {
                        "next_generation": 4,
                        "entries": [
                            {
                                "generation": 1,
                                "old_path": "/tmp/a.rs",
                                "new_path": "/tmp/b.rs",
                                "stage": {
                                    "stage": "pre_rename",
                                    "expected_identity": {"device": 1, "inode": 2},
                                },
                                "created_at_secs": 100,
                                "updated_at_secs": 101,
                                "kinds": [
                                    {
                                        "kind": "Bookmarks",
                                        "completed": False,
                                        "attempts": 0,
                                        "last_attempt_secs": None,
                                        "last_error": None,
                                    }
                                ],
                            },
                            {
                                "generation": 2,
                                "old_path": "/tmp/c.rs",
                                "new_path": "/tmp/d.rs",
                                "stage": {"stage": "committed"},
                                "created_at_secs": 102,
                                "updated_at_secs": 103,
                                "kinds": [
                                    {
                                        "kind": "DocumentNotes",
                                        "completed": True,
                                        "attempts": 1,
                                        "last_attempt_secs": 103,
                                        "last_error": None,
                                    },
                                    {
                                        "kind": "RecentDocuments",
                                        "completed": False,
                                        "exhausted": True,
                                        "attempts": 4,
                                        "last_attempt_secs": 103,
                                        "last_error": "permission denied",
                                    },
                                ],
                            },
                            {
                                "generation": 3,
                                "old_path": "/tmp/e.rs",
                                "new_path": "/tmp/f.rs",
                                "stage": {
                                    "stage": "needs_attention",
                                    "reason": "destination already exists",
                                    "expected_identity": None,
                                },
                                "created_at_secs": 104,
                                "updated_at_secs": 105,
                                "kinds": [
                                    {
                                        "kind": "FolderNotes",
                                        "completed": False,
                                        "attempts": 1,
                                        "last_attempt_secs": 105,
                                        "last_error": "ambiguous",
                                    },
                                    {
                                        "kind": "LocalHistory",
                                        "completed": True,
                                        "attempts": 0,
                                        "last_attempt_secs": None,
                                        "last_error": None,
                                    },
                                    {
                                        "kind": "ClosedDrafts",
                                        "completed": True,
                                        "attempts": 0,
                                        "last_attempt_secs": None,
                                        "last_error": None,
                                    },
                                ],
                            },
                        ],
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.replace-all-undo-manifest": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.replace-all-undo-manifest",
                    "version": 1,
                    "data": {"entries": []},
                },
            ),
            (
                "maximal-incremental-launch",
                {
                    "kind": "dev.cominotti.lushtext.replace-all-undo-manifest",
                    "version": 1,
                    "data": {
                        "incremental": True,
                        "entries": [
                            {
                                "path": "/tmp/project/src/main.rs",
                                "entry_file": f"{SAMPLE_SIDECAR_A}.json",
                            }
                        ],
                        "pid": 4242,
                        "launch_nonce": 7,
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.replace-all-undo-entry": [
            (
                "minimal",
                {
                    "kind": "dev.cominotti.lushtext.replace-all-undo-entry",
                    "version": 1,
                    "data": {
                        "path": "/tmp/project/src/main.rs",
                        "original_content": "old",
                        "replaced_content": "new",
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.replace-all-undo-stream-entry": [
            (
                "minimal",
                {
                    "kind": "dev.cominotti.lushtext.replace-all-undo-stream-entry",
                    "version": 1,
                    "data": {
                        "path": "/tmp/project/src/main.rs",
                        "body_file": f"{SAMPLE_SIDECAR_A}.body",
                        "original": {"len": 6, "sha256": SAMPLE_SHA256_B},
                        "replaced": {"len": 5, "sha256": SAMPLE_SHA256_A},
                        "identity": {
                            "dev": 64769,
                            "ino": 1234,
                            "size": 6,
                            "mtime_ns": 1700000000000000000,
                        },
                    },
                },
            ),
        ],
        "dev.cominotti.lushtext.replace-all-undo-cleanup-marker": [
            (
                "minimal",
                {
                    "kind": "dev.cominotti.lushtext.replace-all-undo-cleanup-marker",
                    "version": 1,
                    "data": {"reason": "stale replace undo journal cleanup started"},
                },
            ),
        ],
        "dev.cominotti.lushtext.retired-replace-all-undo-backup": [
            (
                "minimal",
                {
                    "kind": "dev.cominotti.lushtext.retired-replace-all-undo-backup",
                    "version": 1,
                    "data": {"entries": []},
                },
            ),
        ],
        "dev.cominotti.lushtext.format-upgrade-backup-manifest": [
            (
                "minimal-empty",
                {
                    "kind": "dev.cominotti.lushtext.format-upgrade-backup-manifest",
                    "version": 1,
                    "data": {
                        "lushtext_version": "0.1.0",
                        "created_at_unix_secs": 1780720800,
                        "action": "start-fresh",
                        "records": [],
                    },
                },
            ),
            (
                "maximal-copied-and-failed",
                {
                    "kind": "dev.cominotti.lushtext.format-upgrade-backup-manifest",
                    "version": 1,
                    "data": {
                        "lushtext_version": "0.1.0",
                        "created_at_unix_secs": 1780720800,
                        "action": "convert",
                        "records": [
                            {
                                "original_relative_path": "session.json",
                                "metadata_kind": "session",
                                "original_classification": "upgradeable",
                                "original_version": 0,
                                "backup_relative_path": "format-upgrade-backups/run/items/abc.json",
                                "result": "copied-to-backup",
                                "detail": None,
                            },
                            {
                                "original_relative_path": "workspaces.json",
                                "metadata_kind": "workspace state",
                                "original_classification": "damaged",
                                "original_version": None,
                                "backup_relative_path": None,
                                "result": "failed",
                                "detail": "permission denied",
                            },
                        ],
                    },
                },
            ),
        ],
    }


def synthetic_negative_cases(
    positives: dict[str, list[tuple[str, dict[str, object]]]],
) -> list[tuple[str, str, dict[str, object]]]:
    """Return `(kind, label, invalid_doc)` covering generic and domain-specific rejections."""
    cases: list[tuple[str, str, dict[str, object]]] = []

    for kind, samples in positives.items():
        base = json.loads(json.dumps(samples[0][1]))
        wrong_ver = json.loads(json.dumps(base))
        wrong_ver["version"] = 2
        cases.append((kind, "wrong-version-2", wrong_ver))

        wrong_kind = json.loads(json.dumps(base))
        wrong_kind["kind"] = "dev.cominotti.lushtext.nonexistent"
        cases.append((kind, "wrong-kind", wrong_kind))

        stray_env = json.loads(json.dumps(base))
        stray_env["undocumented_envelope_field"] = True
        cases.append((kind, "undocumented-envelope-field", stray_env))

        missing_data = json.loads(json.dumps(base))
        missing_data.pop("data", None)
        cases.append((kind, "missing-data", missing_data))

        if (
            isinstance(base.get("data"), dict)
            and kind != "dev.cominotti.lushtext.retired-replace-all-undo-backup"
        ):
            stray_data = json.loads(json.dumps(base))
            stray_data["data"]["undocumented_payload_field"] = "nope"
            cases.append((kind, "undocumented-payload-field", stray_data))

    # Domain-specific invariant rejections:
    cases.extend(
        [
            (
                "dev.cominotti.lushtext.local-history-index",
                "bad-content-sha256-length",
                {
                    "kind": "dev.cominotti.lushtext.local-history-index",
                    "version": 1,
                    "data": {
                        "identity": _identity_doc(),
                        "snapshots": [
                            {
                                "snapshot_id": "history-1",
                                "captured_at_millis": 1,
                                "origin": "Save",
                                "byte_len": 1,
                                "content_sha256": "abc123",
                            }
                        ],
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.bookmark-sidecar",
                "bad-sidecar-id-hex",
                {
                    "kind": "dev.cominotti.lushtext.bookmark-sidecar",
                    "version": 1,
                    "data": {
                        "identity": {
                            "display_path": "/tmp/a.rs",
                            "canonical_path": "/tmp/a.rs",
                            "sidecar_id": "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
                        },
                        "bookmarks": [],
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.draft-manifest",
                "invalid-backing-freshness-tag",
                {
                    "kind": "dev.cominotti.lushtext.draft-manifest",
                    "version": 1,
                    "data": {
                        "drafts": [
                            {
                                "draft_id": SAMPLE_SIDECAR_A,
                                "original_path": "/tmp/a.rs",
                                "backing_freshness": {"kind": "bogus_variant"},
                                "saved_at_secs": 1,
                            }
                        ]
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.draft-manifest",
                "file-backed-missing-freshness",
                {
                    "kind": "dev.cominotti.lushtext.draft-manifest",
                    "version": 1,
                    "data": {
                        "drafts": [
                            {
                                "draft_id": SAMPLE_SIDECAR_A,
                                "original_path": "/tmp/a.rs",
                                "saved_at_secs": 1,
                            }
                        ]
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.draft-manifest",
                "untitled-with-backing-freshness",
                {
                    "kind": "dev.cominotti.lushtext.draft-manifest",
                    "version": 1,
                    "data": {
                        "drafts": [
                            {
                                "draft_id": "untitled-0000000000000001",
                                "original_path": None,
                                "backing_freshness": {"kind": "unknown_at_save"},
                                "saved_at_secs": 1,
                            }
                        ]
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.draft-manifest",
                "nanos-out-of-range",
                {
                    "kind": "dev.cominotti.lushtext.draft-manifest",
                    "version": 1,
                    "data": {
                        "drafts": [
                            {
                                "draft_id": SAMPLE_SIDECAR_A,
                                "original_path": "/tmp/a.rs",
                                "backing_freshness": {
                                    "kind": "verified",
                                    "mtime": {"secs": 1, "nanos": 1000000000},
                                    "byte_size": 0,
                                },
                                "saved_at_secs": 1,
                            }
                        ]
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.migration-ledger",
                "completed-and-exhausted-conflict",
                {
                    "kind": "dev.cominotti.lushtext.migration-ledger",
                    "version": 1,
                    "data": {
                        "next_generation": 2,
                        "entries": [
                            {
                                "generation": 1,
                                "old_path": "/tmp/a.rs",
                                "new_path": "/tmp/b.rs",
                                "stage": {"stage": "committed"},
                                "created_at_secs": 1,
                                "updated_at_secs": 2,
                                "kinds": [
                                    {
                                        "kind": "Bookmarks",
                                        "completed": True,
                                        "exhausted": True,
                                        "attempts": 1,
                                        "last_attempt_secs": 2,
                                        "last_error": None,
                                    }
                                ],
                            }
                        ],
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.migration-ledger",
                "invalid-stage-tag",
                {
                    "kind": "dev.cominotti.lushtext.migration-ledger",
                    "version": 1,
                    "data": {
                        "next_generation": 2,
                        "entries": [
                            {
                                "generation": 1,
                                "old_path": "/tmp/a.rs",
                                "new_path": "/tmp/b.rs",
                                "stage": {"stage": "unknown_stage"},
                                "created_at_secs": 1,
                                "updated_at_secs": 2,
                                "kinds": [],
                            }
                        ],
                    },
                },
            ),
            (
                "dev.cominotti.lushtext.format-upgrade-backup-manifest",
                "copied-with-non-null-detail",
                {
                    "kind": "dev.cominotti.lushtext.format-upgrade-backup-manifest",
                    "version": 1,
                    "data": {
                        "lushtext_version": "0.1.0",
                        "created_at_unix_secs": 1,
                        "action": "convert",
                        "records": [
                            {
                                "original_relative_path": "session.json",
                                "metadata_kind": "session",
                                "original_classification": "current",
                                "original_version": 1,
                                "backup_relative_path": "format-upgrade-backups/r/items/a.json",
                                "result": "copied-to-backup",
                                "detail": "should be null",
                            }
                        ],
                    },
                },
            ),
        ]
    )
    return cases


def _validate_rust_exported_fixtures(cue_bin: str) -> list[str]:
    """Serialize live production Rust structs via cargo test and vet against CUE."""
    errors: list[str] = []
    with tempfile.TemporaryDirectory(prefix="lushtext-cue-rust-export-") as tmp:
        export_dir = Path(tmp)
        env = dict(os.environ)
        env["LUSHTEXT_EXPORT_CUE_FIXTURES_DIR"] = str(export_dir)
        proc = subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "lushtext-services",
                "--test",
                "persistent_json_format",
                "--features",
                "test-utils",
                "export_cue_validation_fixtures",
                "--",
                "--exact",
            ],
            cwd=REPO_ROOT,
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            errors.append(
                f"Rust fixture exporter failed (exit {proc.returncode}): {proc.stdout}\n{proc.stderr}"
            )
            return errors

        writer_root = export_dir / "writer"
        open_root = export_dir / "open"
        for kind, pair in sorted(KIND_SCHEMAS.items()):
            wdir = writer_root / kind
            odir = open_root / kind
            wfiles = sorted(wdir.glob("*.json")) if wdir.is_dir() else []
            ofiles = sorted(odir.glob("*.json")) if odir.is_dir() else []
            if not wfiles:
                errors.append(f"Rust exporter omitted writer fixtures for kind {kind}")
                continue
            ok, out = cue_vet(cue_bin, SCHEMA_DIR, pair.writer_def, wfiles)
            if not ok:
                errors.append(f"Rust writer fixture(s) for {kind} failed {pair.writer_def}: {out}")
            if not ofiles:
                errors.append(f"Rust exporter omitted open-reader fixtures for kind {kind}")
                continue
            ok_open, out_open = cue_vet(cue_bin, SCHEMA_DIR, pair.reader_def, ofiles)
            if not ok_open:
                errors.append(f"Rust open fixture(s) for {kind} failed {pair.reader_def}: {out_open}")
            ok_closed_open, _ = cue_vet(cue_bin, SCHEMA_DIR, pair.writer_def, ofiles)
            if ok_closed_open:
                errors.append(
                    f"Rust open fixture(s) for {kind} unexpectedly passed closed {pair.writer_def}"
                )

        jsonl_path = writer_root / "dev.cominotti.lushtext.replace-all-undo-stream-entry" / "stream.jsonl"
        if not jsonl_path.is_file():
            errors.append("Rust exporter omitted stream.jsonl for replace-all-undo-stream-entry")
        else:
            ok_jsonl, out_jsonl = cue_vet(
                cue_bin, SCHEMA_DIR, "#ReplaceUndoStreamEntryJsonlV1", [jsonl_path]
            )
            if not ok_jsonl:
                errors.append(
                    f"Rust stream.jsonl failed #ReplaceUndoStreamEntryJsonlV1: {out_jsonl}"
                )

    return errors


def _validate_repo_fixtures(cue_bin: str) -> list[str]:
    errors: list[str] = []
    if not FIXTURES_DIR.is_dir():
        return [f"missing fixtures directory: {FIXTURES_DIR}"]

    all_json = {p.name for p in FIXTURES_DIR.glob("*.json")}
    classified = (
        set(REPO_WRITER_FIXTURES)
        | set(REPO_OPEN_ONLY_FIXTURES)
        | set(REPO_NEGATIVE_FIXTURES)
    )
    unclassified = sorted(all_json - classified)
    if unclassified:
        errors.append(
            f"unclassified fixture file(s) in {FIXTURES_DIR}: {', '.join(unclassified)}"
        )

    for fname, schema_def in sorted(REPO_WRITER_FIXTURES.items()):
        path = FIXTURES_DIR / fname
        if not path.is_file():
            errors.append(f"missing repo fixture: {path}")
            continue
        ok, out = cue_vet(cue_bin, SCHEMA_DIR, schema_def, [path])
        if not ok:
            errors.append(f"repo fixture {fname} failed {schema_def}: {out}")

    for fname, (open_def, closed_def) in sorted(REPO_OPEN_ONLY_FIXTURES.items()):
        path = FIXTURES_DIR / fname
        if not path.is_file():
            errors.append(f"missing repo fixture: {path}")
            continue
        ok_open, out_open = cue_vet(cue_bin, SCHEMA_DIR, open_def, [path])
        if not ok_open:
            errors.append(f"open-reader fixture {fname} failed {open_def}: {out_open}")
        ok_closed, _ = cue_vet(cue_bin, SCHEMA_DIR, closed_def, [path])
        if ok_closed:
            errors.append(
                f"open-reader fixture {fname} unexpectedly passed closed writer {closed_def}"
            )

    for fname, (closed_def, open_def) in sorted(REPO_NEGATIVE_FIXTURES.items()):
        path = FIXTURES_DIR / fname
        if not path.is_file():
            errors.append(f"missing repo negative fixture: {path}")
            continue
        for schema_def in (closed_def, open_def):
            ok, _ = cue_vet(cue_bin, SCHEMA_DIR, schema_def, [path])
            if ok:
                errors.append(
                    f"negative repo fixture {fname} unexpectedly passed {schema_def}"
                )

    return errors


def _validate_synthetic_corpus(cue_bin: str) -> list[str]:
    errors: list[str] = []
    positives = synthetic_positive_cases()

    with tempfile.TemporaryDirectory(prefix="lushtext-cue-check-") as tmp:
        root = Path(tmp)

        for kind, samples in sorted(positives.items()):
            pair = KIND_SCHEMAS[kind]
            pos_files: list[Path] = []
            for label, doc in samples:
                p = root / f"pos-{kind.rsplit('.', 1)[-1]}-{label}.json"
                p.write_text(json.dumps(doc), encoding="utf-8")
                pos_files.append(p)
            ok, out = cue_vet(cue_bin, SCHEMA_DIR, pair.writer_def, pos_files)
            if not ok:
                errors.append(
                    f"synthetic positive fixture(s) for {kind} failed {pair.writer_def}: {out}"
                )

            open_doc = json.loads(json.dumps(samples[0][1]))
            open_doc["future_envelope_field"] = "additive"
            if isinstance(open_doc.get("data"), dict):
                open_doc["data"]["future_payload_field"] = 42
            open_path = root / f"open-{kind.rsplit('.', 1)[-1]}.json"
            open_path.write_text(json.dumps(open_doc), encoding="utf-8")
            ok_open, out_open = cue_vet(cue_bin, SCHEMA_DIR, pair.reader_def, [open_path])
            if not ok_open:
                errors.append(
                    f"synthetic open-reader fixture for {kind} failed {pair.reader_def}: {out_open}"
                )
            ok_closed, _ = cue_vet(cue_bin, SCHEMA_DIR, pair.writer_def, [open_path])
            if ok_closed:
                errors.append(
                    f"synthetic open-reader fixture for {kind} passed closed {pair.writer_def}"
                )

        # JSONL stream validation for KIND_REPLACE_UNDO_STREAM_ENTRY.
        stream_base = positives["dev.cominotti.lushtext.replace-all-undo-stream-entry"][0][1]
        jsonl_pos = root / "stream-valid.jsonl"
        jsonl_pos.write_text(
            json.dumps(stream_base) + "\n" + json.dumps(stream_base) + "\n",
            encoding="utf-8",
        )
        ok_jsonl, out_jsonl = cue_vet(
            cue_bin, SCHEMA_DIR, "#ReplaceUndoStreamEntryJsonlV1", [jsonl_pos]
        )
        if not ok_jsonl:
            errors.append(f"valid JSONL stream failed #ReplaceUndoStreamEntryJsonlV1: {out_jsonl}")

        stream_open = json.loads(json.dumps(stream_base))
        stream_open["data"]["future_stream_hint"] = True
        jsonl_open = root / "stream-open.jsonl"
        jsonl_open.write_text(json.dumps(stream_open) + "\n", encoding="utf-8")
        ok_jopen, out_jopen = cue_vet(
            cue_bin, SCHEMA_DIR, "#ReplaceUndoStreamEntryJsonlV1Open", [jsonl_open]
        )
        if not ok_jopen:
            errors.append(
                f"open JSONL stream failed #ReplaceUndoStreamEntryJsonlV1Open: {out_jopen}"
            )
        ok_jclosed, _ = cue_vet(
            cue_bin, SCHEMA_DIR, "#ReplaceUndoStreamEntryJsonlV1", [jsonl_open]
        )
        if ok_jclosed:
            errors.append("open JSONL stream unexpectedly passed closed JSONL schema")

        stream_bad = json.loads(json.dumps(stream_base))
        stream_bad["data"]["original"]["sha256"] = "not-a-sha256"
        jsonl_bad = root / "stream-bad.jsonl"
        jsonl_bad.write_text(
            json.dumps(stream_base) + "\n" + json.dumps(stream_bad) + "\n",
            encoding="utf-8",
        )
        ok_jbad, _ = cue_vet(
            cue_bin, SCHEMA_DIR, "#ReplaceUndoStreamEntryJsonlV1", [jsonl_bad]
        )
        if ok_jbad:
            errors.append("invalid JSONL line unexpectedly passed #ReplaceUndoStreamEntryJsonlV1")

        # Negative synthetic corpus (each case must fail closed writer schema).
        for idx, (kind, label, neg_doc) in enumerate(synthetic_negative_cases(positives)):
            pair = KIND_SCHEMAS[kind]
            neg_path = root / f"neg-{idx}-{label}.json"
            neg_path.write_text(json.dumps(neg_doc), encoding="utf-8")
            ok_neg, _ = cue_vet(cue_bin, SCHEMA_DIR, pair.writer_def, [neg_path])
            if ok_neg:
                errors.append(
                    f"negative fixture {kind}/{label} unexpectedly passed {pair.writer_def}"
                )

    return errors


def _cue_required(args: argparse.Namespace) -> bool:
    if args.require_cue or args.ci:
        return True
    if os.environ.get("CI") == "true" or os.environ.get("LUSHTEXT_REQUIRE_CUE") == "1":
        return True
    base_ref = os.environ.get("SMOKE_PROOF_BASE_REF", "origin/main")
    try:
        st = subprocess.run(
            [
                "git",
                "-C",
                str(REPO_ROOT),
                "status",
                "--porcelain=v1",
                "--untracked-files=all",
                "--",
                "crates/lushtext-services/schemas/",
                "scripts/check-json-schemas.py",
                "crates/lushtext-services/src/persistence/json_format.rs",
            ],
            capture_output=True,
            text=True,
            check=False,
        )
        if st.returncode == 0 and st.stdout.strip():
            return True
        if base_ref:
            df = subprocess.run(
                [
                    "git",
                    "-C",
                    str(REPO_ROOT),
                    "diff",
                    "--name-only",
                    f"{base_ref}...HEAD",
                    "--",
                    "crates/lushtext-services/schemas/",
                    "scripts/check-json-schemas.py",
                    "crates/lushtext-services/src/persistence/json_format.rs",
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            if df.returncode == 0 and df.stdout.strip():
                return True
    except OSError:
        return True
    return False


def run_self_test() -> int:
    """Exercise parity drift detection and CUE negative-case rejection on synthetic inputs."""
    failures: list[str] = []

    with tempfile.TemporaryDirectory(prefix="lushtext-json-schema-selftest-") as tmp:
        root = Path(tmp)

        # 1. Synthetic json_format.rs with an unmapped KIND_* must fail parity.
        synthetic_rs = root / "json_format.rs"
        synthetic_rs.write_text(
            JSON_FORMAT_PATH.read_text(encoding="utf-8")
            + '\npub const KIND_UNMAPPED_TEST: &str = "dev.cominotti.lushtext.unmapped-test";\n',
            encoding="utf-8",
        )
        parity_err = check_kind_parity(synthetic_rs, KIND_SCHEMAS, SCHEMA_DIR)
        if not any("KIND_UNMAPPED_TEST" in msg for msg in parity_err):
            failures.append(f"expected KIND_UNMAPPED_TEST parity failure, got: {parity_err}")

        # 2. Missing .cue definition must fail parity.
        empty_schemas = root / "empty_schemas"
        empty_schemas.mkdir()
        (empty_schemas / "empty.cue").write_text("package persistentjson\n", encoding="utf-8")
        missing_def_err = check_kind_parity(JSON_FORMAT_PATH, KIND_SCHEMAS, empty_schemas)
        if not any("#SessionV1" in msg for msg in missing_def_err):
            failures.append(f"expected missing #SessionV1 failure, got: {missing_def_err}")

        # 3. Live repo parity must pass.
        live_parity = check_kind_parity(JSON_FORMAT_PATH, KIND_SCHEMAS, SCHEMA_DIR)
        if live_parity:
            failures.extend(live_parity)

        # 4. If pinned `cue` is installed, verify negative mutations fail `cue vet`.
        cue_bin, cue_err = resolve_cue_binary()
        if cue_bin is not None:
            positives = synthetic_positive_cases()
            neg_samples = [
                ("dev.cominotti.lushtext.session", "wrong-version-2"),
                ("dev.cominotti.lushtext.session", "undocumented-payload-field"),
                ("dev.cominotti.lushtext.local-history-index", "bad-content-sha256-length"),
                ("dev.cominotti.lushtext.bookmark-sidecar", "bad-sidecar-id-hex"),
                ("dev.cominotti.lushtext.draft-manifest", "invalid-backing-freshness-tag"),
                ("dev.cominotti.lushtext.migration-ledger", "invalid-stage-tag"),
            ]
            all_negs = {
                (kind, label): doc
                for kind, label, doc in synthetic_negative_cases(positives)
            }
            for kind, label in neg_samples:
                neg_path = root / f"selftest-{label}.json"
                neg_path.write_text(json.dumps(all_negs[(kind, label)]), encoding="utf-8")
                pair = KIND_SCHEMAS[kind]
                ok, _ = cue_vet(cue_bin, SCHEMA_DIR, pair.writer_def, [neg_path])
                if ok:
                    failures.append(
                        f"self-test negative {kind}/{label} unexpectedly passed {pair.writer_def}"
                    )
        elif os.environ.get("CI") == "true" or os.environ.get("LUSHTEXT_REQUIRE_CUE") == "1":
            failures.append(f"pinned cue is required for self-test: {cue_err}")

    if failures:
        for failure in failures:
            print(f"check-json-schemas self-test FAILED: {failure}", file=sys.stderr)
        return 1
    print(f"check-json-schemas self-test: ok ({len(KIND_SCHEMAS)} kinds verified)")
    return 0


def run_check(args: argparse.Namespace) -> int:
    errors = check_kind_parity(JSON_FORMAT_PATH, KIND_SCHEMAS, SCHEMA_DIR)
    if errors:
        for err in errors:
            print(f"check-json-schemas FAILED: {err}", file=sys.stderr)
        return 1

    cue_bin, cue_err = resolve_cue_binary()
    if cue_bin is None:
        if _cue_required(args):
            print(
                f"check-json-schemas FAILED: {cue_err}. Run ./scripts/install-ci-tool.sh cue",
                file=sys.stderr,
            )
            return 1
        print(
            f"WARNING: skipping CUE vet ({cue_err}; parity ok for {len(KIND_SCHEMAS)} kinds). "
            "Install via ./scripts/install-ci-tool.sh cue"
        )
        return 0

    ok_pkg, pkg_out = cue_vet(cue_bin, SCHEMA_DIR, None, [])
    if not ok_pkg:
        print(f"check-json-schemas FAILED: CUE module {SCHEMA_DIR} invalid: {pkg_out}", file=sys.stderr)
        return 1

    errors.extend(_validate_repo_fixtures(cue_bin))
    errors.extend(_validate_synthetic_corpus(cue_bin))
    if (
        os.environ.get("CHECK_POLICY_AGGREGATE") != "1"
        and os.environ.get("LUSHTEXT_SKIP_RUST_FIXTURE_EXPORT") != "1"
    ):
        errors.extend(_validate_rust_exported_fixtures(cue_bin))
    if errors:
        for err in errors:
            print(f"check-json-schemas FAILED: {err}", file=sys.stderr)
        return 1

    print(
        f"check-json-schemas: ok ({len(KIND_SCHEMAS)} KIND_* contracts, "
        f"{len(REPO_WRITER_FIXTURES) + len(REPO_OPEN_ONLY_FIXTURES) + len(REPO_NEGATIVE_FIXTURES)} repo fixtures, "
        "synthetic + Rust-exported positive/open/JSONL/negative corpus)"
    )
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="Run self-tests")
    parser.add_argument("--ci", action="store_true", help="Require pinned cue CLI")
    parser.add_argument(
        "--require-cue", action="store_true", help="Fail closed when pinned cue is missing"
    )
    args = parser.parse_args(argv)
    if args.self_test:
        return run_self_test()
    return run_check(args)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
