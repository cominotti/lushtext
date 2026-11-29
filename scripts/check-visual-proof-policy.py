#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later

"""Require visual geometry proof when local visual-sensitive files changed."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[1]
DEFAULT_ARTIFACT_DIR = REPO_ROOT / "build/smoke/visual-geometry"
# The `ViewportSliceBin` widget directory, keyed as a prefix so a later split of
# its `imp.rs` cannot disarm the workspace-tree rendered-row gate.
WORKSPACE_TREE_SLICE_BIN_PREFIX = "crates/gtk-lush/widgets/src/viewport_slice_bin/"
VISUAL_SENSITIVE_PREFIXES = (
    "crates/cargo-gtk-proof/src/",
    "crates/lushtext-ui/src/ui/",
    "resources/ui/",
    "resources/style/",
    "scripts/visual-geometry-scenarios/",
)
# Every path the workspace-tree rendered-row invariant keys on is visual-sensitive
# as well, through `is_visual_sensitive`, so those paths are not repeated here.
VISUAL_SENSITIVE_EXACT = (
    "crates/gtk-lush/widgets/src/render_hold.rs",
    "crates/lushtext-model/src/automation/mod.rs",
    "scripts/check-visual-proof-policy.py",
    "scripts/lushtext-automation.py",
    "scripts/test-visual-geometry.py",
    "scripts/visual-geometry-smoke.py",
    "scripts/visual_geometry_png.py",
)
VISUAL_SENSITIVE_SUFFIXES = (
    ".blp",
    ".css",
    ".ui",
)
# The minimap workflow's role home. This is a *prefix* rather than a literal
# file path so that a later split inside the directory cannot silently disarm the
# two invariants below: a gate keyed on one file name stops protecting anything
# the moment that file is renamed, and it keeps exiting 0 while it does.
# `crates/cargo-gtk-proof/src/policy.rs` implements the same predicate and must
# stay keyed identically; both sides carry a self-test asserting it.
NATIVE_MINIMAP_ROLE_HOME_PREFIX = "crates/lushtext-ui/src/ui/editor_page/minimap/"
# `WFR-SHELL-GEOMETRY`'s role home, added by slot 7b's §E3 re-key.
#
# The geometry code that drives the workspace-sidebar and document-properties
# transitions used to live in `ui/window/imp.rs` and `ui/window/actions.rs`,
# which are still keys below because both retain protected code. This prefix is
# the narrowest key that also selects the code that moved. A
# `crates/lushtext-ui/src/ui/window/` prefix is deliberately not used: it
# would demand two pixel invariants and the sidebar animation matrix of seven
# subdirectories, four of them migrated role homes no predicate has ever
# protected.
SHELL_GEOMETRY_ROLE_HOME_PREFIX = "crates/lushtext-ui/src/ui/window/geometry/"
# Invariant proving the workspace sidebar's rendered rows against screenshot
# anchors after a `win.reveal-workspace-path` reveal. The path set below mirrors
# `crates/cargo-gtk-proof/src/policy.rs` exactly; both self-tests assert the
# same required and not-required paths. The whole of `ui/sidebar/` is
# deliberately not a key: dialog and persistence edits cannot move a row.
WORKSPACE_TREE_ROW_ANCHORS_INVARIANT = "workspace-tree-rendered-row-anchors"
WORKSPACE_TREE_REVEAL_SCENARIO_PREFIX = "scripts/visual-geometry-scenarios/workspace-tree-reveal"
WORKSPACE_TREE_ROW_ANCHOR_EXACT = (
    "crates/gtk-lush/widgets/src/scroll_request.rs",
    "crates/gtk-lush/widgets/src/slice_geometry.rs",
    "crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs",
    "crates/lushtext-ui/src/ui/sidebar/workspace_section/folder_execution.rs",
    "crates/lushtext-ui/src/ui/sidebar/workspace_section/imp.rs",
    "crates/lushtext-ui/src/ui/sidebar/workspace_section/row_factory.rs",
    "resources/ui/workspace-section.blp",
    "resources/ui/workspace-section.ui",
)
# Invariant proving the staged window composition's first frame
# (`first-frame-window-shell`). Mirrors `crates/cargo-gtk-proof/src/policy.rs`
# exactly; both self-tests assert the same required and not-required paths.
FIRST_FRAME_SHELL_INVARIANT = "first-frame-shell-chrome"
WINDOW_COMPOSITION_ROLE_HOME_PREFIX = "crates/lushtext-ui/src/ui/window/composition/"
CLIP_BIN_PREFIX = "crates/gtk-lush/widgets/src/clip_bin/"
FIRST_FRAME_SHELL_SCENARIO_PREFIX = "scripts/visual-geometry-scenarios/first-frame-shell"
FIRST_FRAME_SHELL_EXACT = (
    "crates/gtk-lush/widgets/src/single_child.rs",
    "resources/ui/window.blp",
    "resources/ui/window.ui",
)
NATIVE_MINIMAP_HIGHLIGHT_INVARIANT = "native-minimap-highlight-anchors"
NATIVE_MINIMAP_ANIMATION_INVARIANT = "native-minimap-animation-highlight-anchors"
WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS = (
    "minimap-sidebar-workspace-animation--compact-overlay--force-light--wrap-true--hide",
    "minimap-sidebar-workspace-animation--compact-overlay--force-light--wrap-true--show",
    "minimap-sidebar-workspace-animation--intermediate-1100sp--force-light--wrap-true--hide",
    "minimap-sidebar-workspace-animation--intermediate-1100sp--force-light--wrap-true--show",
    "minimap-sidebar-workspace-animation--wide-desktop--force-light--wrap-true--hide",
    "minimap-sidebar-workspace-animation--wide-desktop--force-light--wrap-true--show",
)


def delegate_cli_to_rust(argv: list[str]) -> int:
    """Run the Rust policy checker without masking its status or output."""

    command = [
        "cargo",
        "run",
        "-q",
        "-p",
        "cargo-gtk-proof",
        "--",
        "policy",
        *argv,
    ]
    try:
        return subprocess.run(command, cwd=REPO_ROOT, check=False).returncode
    except FileNotFoundError as exc:
        print(f"missing Rust proof tooling command: {exc.filename}", file=sys.stderr)
        return 2


def visual_proof_needed(base_ref: str | None, repo_root: Path = REPO_ROOT) -> tuple[bool, str]:
    """Return True if Rust visual proof policy checks are required (fail-closed)."""
    if not (repo_root / ".git").exists():
        return True, "no .git directory; delegating to Rust proof policy"
    try:
        changed = _changed_files_for_root(base_ref, repo_root)
    except Exception as exc:
        return True, f"git query failed ({exc}); delegating fail-closed"
    for path in changed:
        normalized = path.replace("\\", "/")
        if is_visual_sensitive(normalized) or normalized.startswith("crates/cargo-gtk-proof/"):
            return True, f"visual-sensitive path changed: {normalized}"
    return False, "no visual-sensitive changes"


def _parse_fast_path_args(argv: list[str]) -> tuple[bool, Path, str | None]:
    """Parse only --artifact-dir/--base-ref for pure-Python skip; fail closed otherwise."""
    artifact_dir = DEFAULT_ARTIFACT_DIR
    base_ref: str | None = None
    i = 0
    while i < len(argv):
        arg = argv[i]
        if arg == "--artifact-dir":
            if i + 1 >= len(argv):
                return False, artifact_dir, base_ref
            artifact_dir = Path(argv[i + 1])
            i += 2
        elif arg.startswith("--artifact-dir="):
            artifact_dir = Path(arg.split("=", 1)[1])
            i += 1
        elif arg == "--base-ref":
            if i + 1 >= len(argv):
                return False, artifact_dir, base_ref
            base_ref = argv[i + 1]
            i += 2
        elif arg.startswith("--base-ref="):
            base_ref = arg.split("=", 1)[1]
            i += 1
        else:
            return False, artifact_dir, base_ref
    return True, artifact_dir, base_ref


PRECOMMIT_RUST_SELF_TEST_TRIGGERS = frozenset(
    {
        "crates/cargo-gtk-proof/src/policy.rs",
        "scripts/check-visual-proof-policy.py",
    }
)


def precommit_can_skip_rust_self_test(
    argv: list[str],
    repo_root: Path = REPO_ROOT,
    base_ref: str = "origin/main",
) -> tuple[bool, str]:
    """Allow `--self-test` to skip Cargo only during pre-commit when policy files are untouched."""
    if os.environ.get("LUSHTEXT_PRECOMMIT") != "1":
        return False, "LUSHTEXT_PRECOMMIT!=1"
    if argv != ["--self-test"]:
        return False, "unexpected extra args"
    if not (repo_root / ".git").exists():
        return False, "no .git directory"
    try:
        changed = _changed_files_for_root(base_ref, repo_root)
    except Exception as exc:
        return False, f"git query failed ({exc}); running Rust self-tests fail-closed"
    for path in changed:
        normalized = path.replace("\\", "/")
        if normalized in PRECOMMIT_RUST_SELF_TEST_TRIGGERS:
            return False, f"{normalized} changed"
    return True, f"neither policy.rs nor check-visual-proof-policy.py changed vs {base_ref}"


def _cli_entry_point(argv: list[str]) -> int:
    """Run this module's own self-tests, fast-skip non-visual trees, or delegate to Rust.

    `crates/cargo-gtk-proof` owns the authoritative policy check, but this
    module's predicates stay live: `scripts/visual-geometry-smoke.py` imports it
    and computes the recorded fingerprint from these functions. Running
    `run_self_tests()` here is what makes this side of the path-keyed-gate parity
    assertion execute; delegating `--self-test` straight through would leave the
    Python half asserting nothing while the Rust half passed.
    """

    if "--query-required" in argv:
        rest = [a for a in argv if a != "--query-required"]
        ok_args, _artifact_dir, base_ref = _parse_fast_path_args(rest)
        if not ok_args:
            print("required")
            return 0
        needed, _detail = visual_proof_needed(base_ref, REPO_ROOT)
        print("required" if needed else "not-required")
        return 0 if needed else 1

    if "--self-test" in argv:
        run_self_tests()
        print("PASS: visual proof policy self-tests (python)")
        skip_rust, skip_detail = precommit_can_skip_rust_self_test(argv, REPO_ROOT)
        if skip_rust:
            print(f"PASS: visual proof policy Rust self-tests skipped in pre-commit ({skip_detail})")
            return 0
        return delegate_cli_to_rust(argv)

    ok_args, _artifact_dir, base_ref = _parse_fast_path_args(argv)
    if ok_args:
        needed, _detail = visual_proof_needed(base_ref, REPO_ROOT)
        if not needed:
            print("PASS: no visual-sensitive changes (python fast path)")
            return 0
    return delegate_cli_to_rust(argv)


def run_git_raw(args: list[str], repo_root: Path = REPO_ROOT) -> tuple[bytes, str | None]:
    env = dict(os.environ)
    for var in ("GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_PREFIX"):
        env.pop(var, None)
    if repo_root.resolve() != REPO_ROOT.resolve():
        env.pop("GIT_INDEX_FILE", None)
    result = subprocess.run(
        ["git", *args],
        cwd=repo_root,
        env=env,
        check=False,
        capture_output=True,
    )
    if result.returncode != 0:
        detail = result.stderr.decode("utf-8", errors="replace").strip() or f"exit {result.returncode}"
        return b"", f"git {args!r} failed: {detail}"
    return result.stdout, None


def run_git_checked(args: list[str], repo_root: Path = REPO_ROOT) -> tuple[list[str], str | None]:
    raw, error = run_git_raw(args, repo_root)
    if error:
        return [], error
    text = raw.decode("utf-8", errors="replace")
    return [line.rstrip() for line in text.splitlines() if line.strip()], None


def run_git(args: list[str], repo_root: Path = REPO_ROOT) -> list[str]:
    lines, error = run_git_checked(args, repo_root)
    return [] if error else lines


def status_changed_files(repo_root: Path = REPO_ROOT) -> list[str]:
    if not (repo_root / ".git").exists():
        return []
    raw, error = run_git_raw(
        ["status", "--porcelain=v1", "--untracked-files=all", "-z"], repo_root
    )
    if error:
        raise RuntimeError(error)
    entries = raw.split(b"\0")
    files: list[str] = []
    index = 0
    while index < len(entries):
        entry = entries[index]
        index += 1
        if len(entry) < 4 or entry[2:3] != b" ":
            continue
        status_x = chr(entry[0])
        status_y = chr(entry[1])
        path = entry[3:].decode("utf-8", errors="replace")
        if path:
            files.append(path)
        if status_x in ("R", "C") or status_y in ("R", "C"):
            if index < len(entries):
                orig = entries[index].decode("utf-8", errors="replace")
                index += 1
                if orig:
                    files.append(orig)
    return sorted(set(files))


def base_ref_changed_files(base_ref: str, repo_root: Path = REPO_ROOT) -> list[str]:
    _, verify_err = run_git_checked(
        ["rev-parse", "--verify", "--quiet", f"{base_ref}^{{commit}}"], repo_root
    )
    if verify_err:
        raise RuntimeError(f"Visual proof policy failed: base ref '{base_ref}' could not be resolved.")
    _, mb_err = run_git_checked(["merge-base", base_ref, "HEAD"], repo_root)
    if mb_err is None:
        files, diff_err = run_git_checked(
            ["diff", "--name-only", "--no-renames", f"{base_ref}...HEAD"], repo_root
        )
    else:
        files, diff_err = run_git_checked(
            ["diff", "--name-only", "--no-renames", base_ref, "HEAD"], repo_root
        )
    if diff_err:
        raise RuntimeError(diff_err)
    return sorted(set(files))


def _changed_files_for_root(base_ref: str | None, repo_root: Path) -> list[str]:
    working = set(status_changed_files(repo_root))
    if base_ref:
        return sorted(working | set(base_ref_changed_files(base_ref, repo_root)))

    github_base = os.environ.get("GITHUB_BASE_REF")
    if github_base:
        for candidate in (f"origin/{github_base}", github_base):
            _, err = run_git_checked(
                ["rev-parse", "--verify", "--quiet", f"{candidate}^{{commit}}"], repo_root
            )
            if err is None:
                return sorted(working | set(base_ref_changed_files(candidate, repo_root)))

    return sorted(working)


def changed_files(base_ref: str | None) -> list[str]:
    return _changed_files_for_root(base_ref, REPO_ROOT)


def is_visual_sensitive(path: str) -> bool:
    normalized = path.replace("\\", "/")
    return (
        normalized in VISUAL_SENSITIVE_EXACT
        or normalized.startswith(VISUAL_SENSITIVE_PREFIXES)
        or normalized.endswith(VISUAL_SENSITIVE_SUFFIXES)
        or workspace_tree_row_anchor_path(normalized)
        or first_frame_shell_path(normalized)
    )


def required_invariants_for_changes(paths: list[str]) -> list[str]:
    # Keep this mapping narrow: these paths can change the native minimap
    # highlight, its Automation1 crop hints, or the pixel detector. Other
    # visual-sensitive files still need proof, but should not require this
    # specific invariant unless they touch the minimap effect.
    required: set[str] = set()
    for path in (item.replace("\\", "/") for item in paths):
        if (
            path.startswith(NATIVE_MINIMAP_ROLE_HOME_PREFIX)
            or path == "crates/gtk-lush/widgets/src/render_hold.rs"
            or path == "crates/lushtext-ui/src/ui/window/actions.rs"
            or path.startswith(SHELL_GEOMETRY_ROLE_HOME_PREFIX)
            or path == "crates/lushtext-ui/src/ui/window/imp.rs"
            or path == "crates/lushtext-ui/src/ui/automation.rs"
            or path == "crates/lushtext-model/src/automation/mod.rs"
            or path == "resources/style/style.css"
            or path == "scripts/check-visual-proof-policy.py"
            or path == "scripts/lushtext-automation.py"
            or path == "scripts/test-visual-geometry.py"
            or path == "scripts/visual-geometry-smoke.py"
            or path == "scripts/visual_geometry_png.py"
            or path.startswith("crates/cargo-gtk-proof/src/")
            or path.startswith("scripts/visual-geometry-scenarios/minimap-sidebar-")
        ):
            required.add(NATIVE_MINIMAP_HIGHLIGHT_INVARIANT)
        if workspace_tree_row_anchor_path(path):
            required.add(WORKSPACE_TREE_ROW_ANCHORS_INVARIANT)
        if first_frame_shell_path(path):
            required.add(FIRST_FRAME_SHELL_INVARIANT)
    return sorted(required)


def first_frame_shell_path(path: str) -> bool:
    """Whether `path` can change what the staged window's first frame draws."""

    return (
        path.startswith(WINDOW_COMPOSITION_ROLE_HOME_PREFIX)
        or path.startswith(CLIP_BIN_PREFIX)
        or path.startswith(FIRST_FRAME_SHELL_SCENARIO_PREFIX)
        or path in FIRST_FRAME_SHELL_EXACT
    )


def workspace_tree_row_anchor_path(path: str) -> bool:
    """Whether `path` can move the workspace sidebar's rendered rows."""

    return (
        path.startswith(WORKSPACE_TREE_SLICE_BIN_PREFIX)
        or path.startswith(WORKSPACE_TREE_REVEAL_SCENARIO_PREFIX)
        or path in WORKSPACE_TREE_ROW_ANCHOR_EXACT
    )


def required_animation_invariants_for_changes(paths: list[str]) -> list[str]:
    # Animation coverage is narrower than general pixel coverage: require it
    # only when the diff can affect source-map rendering during editor/sidebar
    # width reflow or the animation proof lane itself.
    required: set[str] = set()
    for path in (item.replace("\\", "/") for item in paths):
        if (
            path == "crates/lushtext-ui/src/ui/editor_page/imp.rs"
            or path.startswith(NATIVE_MINIMAP_ROLE_HOME_PREFIX)
            or path == "crates/gtk-lush/widgets/src/render_hold.rs"
            or path == "crates/lushtext-ui/src/ui/editor_page/overscroll.rs"
            or path == "crates/lushtext-ui/src/ui/window/actions.rs"
            or path.startswith(SHELL_GEOMETRY_ROLE_HOME_PREFIX)
            or path == "crates/lushtext-ui/src/ui/window/imp.rs"
            or path == "crates/lushtext-ui/src/ui/automation.rs"
            or path == "crates/lushtext-model/src/automation/mod.rs"
            or path == "scripts/check-visual-proof-policy.py"
            or path == "scripts/lushtext-automation.py"
            or path == "scripts/test-visual-geometry.py"
            or path == "scripts/visual-geometry-smoke.py"
            or path == "scripts/visual_geometry_png.py"
            or path.startswith("crates/cargo-gtk-proof/src/")
            or path.startswith("scripts/visual-geometry-scenarios/minimap-sidebar-")
        ):
            required.add(NATIVE_MINIMAP_ANIMATION_INVARIANT)
    return sorted(required)


def workspace_sidebar_animation_matrix_required(paths: list[str]) -> bool:
    return any(
        path.startswith(SHELL_GEOMETRY_ROLE_HOME_PREFIX)
        or path in {
            "crates/lushtext-ui/src/ui/window/actions.rs",
            "crates/lushtext-ui/src/ui/window/imp.rs",
            "scripts/check-visual-proof-policy.py",
            "scripts/test-visual-geometry.py",
            "scripts/visual-geometry-smoke.py",
            "scripts/visual-geometry-scenarios/minimap-sidebar-workspace-animation.json",
        }
        or path.startswith("crates/cargo-gtk-proof/src/")
        for path in (item.replace("\\", "/") for item in paths)
    )


def visual_change_fingerprint(paths: list[str], repo_root: Path = REPO_ROOT) -> dict[str, object]:
    entries = []
    for path in sorted(set(path.replace("\\", "/") for path in paths)):
        absolute = repo_root / path
        entry: dict[str, object] = {"path": path}
        try:
            if absolute.is_file():
                data = absolute.read_bytes()
                entry.update(
                    {
                        "state": "file",
                        "size": len(data),
                        "sha256": hashlib.sha256(data).hexdigest(),
                    }
                )
            elif absolute.exists():
                entry["state"] = "non-file"
            else:
                entry["state"] = "missing"
        except OSError as exc:
            entry.update({"state": "error", "error": type(exc).__name__})
        entries.append(entry)

    encoded = json.dumps(entries, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return {
        "schema_version": 1,
        "digest": hashlib.sha256(encoded).hexdigest(),
        "files": entries,
    }


def visual_proof_policy_metadata(base_ref: str | None = None) -> dict[str, object]:
    visual_changes = [path for path in changed_files(base_ref) if is_visual_sensitive(path)]
    fingerprint = visual_change_fingerprint(visual_changes)
    return {
        "schema_version": 1,
        "changed_file_count": len(visual_changes),
        "changed_files": [
            {"path": item["path"], "state": item["state"]} for item in fingerprint["files"]
        ],
        "changed_files_digest": fingerprint["digest"],
        "required_invariant_ids": required_invariants_for_changes(visual_changes),
        "required_animation_invariant_ids": required_animation_invariants_for_changes(
            visual_changes
        ),
    }


def read_summary(artifact_dir: Path) -> tuple[dict[str, object] | None, str | None]:
    path = artifact_dir / "summary.json"
    if not path.is_file():
        return None, f"missing visual geometry summary: {path}"
    try:
        payload = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        return None, f"malformed visual geometry summary {path}: {exc}"
    if not isinstance(payload, dict):
        return None, f"visual geometry summary is not an object: {path}"
    return payload, None


def proof_is_verified(summary: dict[str, object]) -> tuple[bool, str]:
    status = summary.get("status")
    case_count = summary.get("case_count")
    passed = summary.get("passed")
    failed = summary.get("failed")
    skipped = summary.get("skipped")
    if status != "passed":
        return False, f"summary status is {status!r}, not 'passed'"
    if not isinstance(case_count, int) or case_count <= 0:
        return False, "summary has no executed visual geometry cases"
    if failed not in (0, None):
        return False, f"summary reports failed cases: {failed}"
    if skipped not in (0, None):
        return False, f"summary reports skipped cases: {skipped}; skipped coverage is not proof"
    if not isinstance(passed, int) or passed <= 0:
        return False, "summary reports no passing visual geometry cases"
    if summary.get("case_filter"):
        return False, "filtered visual geometry runs do not satisfy visual proof policy"
    return True, "visual geometry proof summary passed"


def proof_matches_current_changes(
    summary: dict[str, object], visual_changes: list[str]
) -> tuple[bool, str]:
    metadata = summary.get("visual_proof_policy")
    if not isinstance(metadata, dict):
        return False, "summary has no current-diff fingerprint; rerun visual geometry smoke"
    recorded_digest = metadata.get("changed_files_digest")
    if not isinstance(recorded_digest, str):
        return False, "summary has no changed-files digest; rerun visual geometry smoke"
    current = visual_change_fingerprint(visual_changes)
    if current["digest"] != recorded_digest:
        return (
            False,
            "summary changed-files digest does not match current visual-sensitive diff; "
            "rerun visual geometry smoke",
        )
    return True, "summary matches current visual-sensitive diff"


def proof_covers_required_invariants(
    summary: dict[str, object], visual_changes: list[str]
) -> tuple[bool, str]:
    required = required_invariants_for_changes(visual_changes)
    if not required:
        return proof_covers_required_animation_invariants(summary, visual_changes)
    # Require the pixel-specific field, not generic `verified_invariant_ids`, so
    # rectangle-only smoke runs cannot satisfy a pixel-anchor policy gate.
    verified = summary.get("pixel_verified_invariant_ids")
    if not isinstance(verified, list):
        return (
            False,
            "summary has no pixel_verified_invariant_ids; rerun visual geometry smoke",
        )
    missing = sorted(set(required) - {str(item) for item in verified})
    if missing:
        return False, (
            "summary did not pixel-verify required visual invariant ids: "
            f"{', '.join(missing)}"
        )
    evidence_ok, evidence_detail = proof_has_required_case_evidence(summary, required)
    if not evidence_ok:
        return False, evidence_detail
    animation_ok, animation_detail = proof_covers_required_animation_invariants(
        summary,
        visual_changes,
    )
    if not animation_ok:
        return False, animation_detail
    return True, (
        f"summary pixel-verified required visual invariant ids: {', '.join(required)}; "
        f"{animation_detail}"
    )


def proof_covers_required_animation_invariants(
    summary: dict[str, object],
    visual_changes: list[str],
) -> tuple[bool, str]:
    required = required_animation_invariants_for_changes(visual_changes)
    if not required:
        return True, "no animation-frame invariants required by current diff"
    verified = summary.get("animation_verified_invariant_ids")
    if not isinstance(verified, list):
        return (
            False,
            "summary has no animation_verified_invariant_ids; rerun visual geometry smoke with animation sampling",
        )
    missing = sorted(set(required) - {str(item) for item in verified})
    if missing:
        return False, (
            "summary did not animation-verify required visual invariant ids: "
            f"{', '.join(missing)}"
        )
    evidence_ok, evidence_detail = proof_has_required_animation_case_evidence(summary, required)
    if not evidence_ok:
        return False, evidence_detail
    details = [f"summary animation-verified required visual invariant ids: {', '.join(required)}"]
    if workspace_sidebar_animation_matrix_required(visual_changes):
        matrix_ok, matrix_detail = proof_has_workspace_sidebar_animation_matrix(summary)
        if not matrix_ok:
            return False, matrix_detail
        details.append(matrix_detail)
    return True, "; ".join(details)


def proof_has_required_case_evidence(
    summary: dict[str, object],
    required: list[str],
) -> tuple[bool, str]:
    cases = summary.get("cases")
    if not isinstance(cases, list):
        return False, "summary has no case rows with pixel evidence; rerun visual geometry smoke"
    for invariant_id in required:
        matching_cases = [
            case
            for case in cases
            if isinstance(case, dict)
            and case.get("status") == "passed"
            and invariant_id in [str(item) for item in case.get("pixel_verified_invariant_ids", [])]
        ]
        if not matching_cases:
            return False, f"summary has no passing pixel-evidence case for {invariant_id}"
        if not any(case_has_actionable_pixel_evidence(case) for case in matching_cases):
            return False, f"summary case for {invariant_id} lacks pixel rows or final geometry"
    return True, "required visual invariant cases include pixel rows and final geometry"


def proof_has_required_animation_case_evidence(
    summary: dict[str, object],
    required: list[str],
) -> tuple[bool, str]:
    cases = summary.get("cases")
    if not isinstance(cases, list):
        return False, "summary has no case rows with animation evidence; rerun visual geometry smoke"
    for invariant_id in required:
        matching_cases = [
            case
            for case in cases
            if isinstance(case, dict)
            and case.get("status") == "passed"
            and invariant_id
            in [str(item) for item in case.get("animation_verified_invariant_ids", [])]
        ]
        if not matching_cases:
            return False, f"summary has no passing animation-evidence case for {invariant_id}"
        if not any(case_has_actionable_animation_evidence(case) for case in matching_cases):
            return False, f"summary case for {invariant_id} lacks animation frame rows"
    return True, "required visual animation cases include sampled frame rows"


def proof_has_workspace_sidebar_animation_matrix(
    summary: dict[str, object],
) -> tuple[bool, str]:
    cases = summary.get("cases")
    if not isinstance(cases, list):
        return (
            False,
            "summary has no workspace-sidebar animation matrix cases; rerun visual geometry smoke",
        )
    for case_id in WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS:
        case = next(
            (
                item
                for item in cases
                if isinstance(item, dict) and item.get("case_id") == case_id
            ),
            None,
        )
        if case is None:
            return False, f"summary is missing workspace-sidebar animation matrix case {case_id}"
        if case.get("status") != "passed":
            return False, f"workspace-sidebar animation matrix case {case_id} did not pass"
        pixel_ids = [str(item) for item in case.get("pixel_verified_invariant_ids", [])]
        if (
            NATIVE_MINIMAP_HIGHLIGHT_INVARIANT not in pixel_ids
            or not case_has_actionable_pixel_evidence(case)
        ):
            return False, f"workspace-sidebar animation matrix case {case_id} lacks pixel evidence"
        animation_ids = [
            str(item) for item in case.get("animation_verified_invariant_ids", [])
        ]
        if (
            NATIVE_MINIMAP_ANIMATION_INVARIANT not in animation_ids
            or not case_has_actionable_animation_evidence(case)
        ):
            return (
                False,
                f"workspace-sidebar animation matrix case {case_id} lacks animation frame rows",
            )
    return (
        True,
        f"workspace-sidebar animation matrix verified {len(WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS)} cases",
    )


def case_has_actionable_pixel_evidence(case: dict[str, object]) -> bool:
    evidence = case.get("pixel_anchor_evidence")
    final_geometry = case.get("final_geometry")
    if not isinstance(evidence, list) or not evidence:
        return False
    if not isinstance(final_geometry, dict):
        return False
    # A before/after anchor compares two detections; a reference anchor
    # compares one after detection with the app's reported row.
    return any(
        isinstance(row, dict)
        and row.get("after_row_y") is not None
        and (row.get("before_row_y") is not None or row.get("reference_top_y") is not None)
        for row in evidence
    )


def case_has_actionable_animation_evidence(case: dict[str, object]) -> bool:
    evidence = case.get("animation_frame_evidence")
    if not isinstance(evidence, dict):
        return False
    if evidence.get("status") != "passed":
        return False
    if evidence.get("capture_mode") != "stream":
        return False
    if not isinstance(evidence.get("sampled_frame_count"), int) or int(evidence["sampled_frame_count"]) <= 0:
        return False
    if (
        not isinstance(evidence.get("mapped_intermediate_frame_count"), int)
        or int(evidence["mapped_intermediate_frame_count"]) <= 0
    ):
        return False
    if not isinstance(evidence.get("max_sample_skew_ms"), int):
        return False
    observed_skew = evidence.get("max_sample_skew_observed_ms")
    if observed_skew is None or not isinstance(observed_skew, int):
        return False
    if observed_skew > int(evidence["max_sample_skew_ms"]):
        return False
    frames = evidence.get("frames")
    if not isinstance(frames, list) or not frames:
        return False
    has_mapped_intermediate_anchor = False
    for frame in frames:
        if not isinstance(frame, dict):
            continue
        if frame.get("status") != "passed":
            return False
        if frame.get("mapped_sample_elapsed_ms") is None:
            return False
        if not isinstance(frame.get("sample_skew_ms"), int):
            return False
        if int(frame["sample_skew_ms"]) > int(evidence["max_sample_skew_ms"]):
            return False
        anchors = frame.get("anchors")
        if not isinstance(anchors, list):
            continue
        has_passed_anchor = any(
            isinstance(anchor, dict)
            and anchor.get("status") == "passed"
            and anchor.get("baseline_row_y") is not None
            and anchor.get("frame_row_y") is not None
            for anchor in anchors
        )
        if frame.get("sidebar_phase") == "intermediate" and has_passed_anchor:
            has_mapped_intermediate_anchor = True
    return has_mapped_intermediate_anchor


def check_policy(artifact_dir: Path, base_ref: str | None) -> tuple[bool, str]:
    try:
        changed = changed_files(base_ref)
    except RuntimeError as exc:
        return False, str(exc)
    visual_changes = [path for path in changed if is_visual_sensitive(path)]
    if not visual_changes:
        return True, "No local visual-sensitive changes require visual geometry proof."

    summary, error = read_summary(artifact_dir)
    required = required_invariants_for_changes(visual_changes)
    required_lines = [f"Required pixel invariants: {', '.join(required)}"] if required else []
    if error:
        return (
            False,
            "\n".join(
                [
                    "Visual-sensitive changes require same-session visual geometry proof.",
                    "Changed files:",
                    *(f"  - {path}" for path in visual_changes),
                    *required_lines,
                    error,
                    "Run `make visual-geometry-smoke` and rerun this check.",
                ]
            ),
        )
    assert summary is not None
    ok, detail = proof_is_verified(summary)
    if ok:
        matched, match_detail = proof_matches_current_changes(summary, visual_changes)
        if matched:
            covered, coverage_detail = proof_covers_required_invariants(summary, visual_changes)
            if covered:
                return True, (
                    f"{detail}; {match_detail}; {coverage_detail}: "
                    f"{artifact_dir / 'summary.json'}"
                )
            detail = coverage_detail
        else:
            detail = match_detail
    return (
        False,
        "\n".join(
            [
                "Visual-sensitive changes require a passing visual geometry proof.",
                "Changed files:",
                *(f"  - {path}" for path in visual_changes),
                *required_lines,
                detail,
                f"Artifact summary: {artifact_dir / 'summary.json'}",
            ]
        ),
    )


def run_self_tests() -> None:
    _self_test_shell_geometry_role_home_rekey()
    _self_test_workspace_tree_row_anchor_paths()
    _self_test_precommit_rust_skip()
    assert is_visual_sensitive("crates/lushtext-ui/src/ui/window/imp.rs")
    assert is_visual_sensitive("crates/lushtext-model/src/automation/mod.rs")
    assert is_visual_sensitive("resources/ui/window.blp")
    assert is_visual_sensitive("resources/style/style.css")
    assert is_visual_sensitive("scripts/visual-geometry-scenarios/example.json")
    assert is_visual_sensitive("scripts/check-visual-proof-policy.py")
    assert is_visual_sensitive("scripts/lushtext-automation.py")
    assert is_visual_sensitive("scripts/test-visual-geometry.py")
    assert is_visual_sensitive("scripts/visual-geometry-smoke.py")
    assert is_visual_sensitive("crates/cargo-gtk-proof/src/live.rs")
    assert not is_visual_sensitive("docs/automation.md")
    assert not is_visual_sensitive("crates/lushtext/tests/widget/window.rs"), (
        "widget tests must be excluded from visual-geometry smoke triggers (Decision 7)"
    )
    # Failing-first digest invariance across commit under base_ref.
    saved_git_env = {k: os.environ.pop(k) for k in list(os.environ) if k.startswith("GIT_")}
    os.environ["GIT_CONFIG_GLOBAL"] = "/dev/null"
    os.environ["GIT_CONFIG_NOSYSTEM"] = "1"
    try:
        with tempfile.TemporaryDirectory() as git_tmp:
            repo = Path(git_tmp) / "repo"
            subprocess.run(["git", "init", "-q", str(repo)], check=True)
            for k, v in (("user.name", "t"), ("user.email", "t@example.invalid"), ("commit.gpgsign", "false")):
                subprocess.run(["git", "-C", str(repo), "config", k, v], check=True)
            (repo / "resources/ui").mkdir(parents=True)
            (repo / "resources/ui/a.blp").write_text("base\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(repo), "add", "-A"], check=True)
            subprocess.run(["git", "-C", str(repo), "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "base"], check=True)
            base_sha = subprocess.run(["git", "-C", str(repo), "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()
            (repo / "resources/ui/a.blp").write_text("edited\n", encoding="utf-8")
            dirty_files = [
                p for p in _changed_files_for_root(base_sha, repo)
                if is_visual_sensitive(p)
            ]
            subprocess.run(["git", "-C", str(repo), "add", "-A"], check=True)
            subprocess.run(["git", "-C", str(repo), "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "ui"], check=True)
            clean_files = [
                p for p in _changed_files_for_root(base_sha, repo)
                if is_visual_sensitive(p)
            ]
            assert dirty_files == ["resources/ui/a.blp"], f"dirty union missed file: {dirty_files}"
            assert clean_files == dirty_files, f"changed_files changed across commit: {dirty_files} vs {clean_files}"
            try:
                _changed_files_for_root("refs/heads/does-not-exist", repo)
            except RuntimeError:
                pass
            else:
                raise AssertionError("unresolvable --base-ref must fail closed")
            (repo / "docs").mkdir(exist_ok=True)
            subprocess.run(["git", "-C", str(repo), "mv", "resources/ui/a.blp", "docs/a.blp"], check=True)
            moved_dirty = [
                p for p in _changed_files_for_root(base_sha, repo)
                if is_visual_sensitive(p)
            ]
            assert "resources/ui/a.blp" in moved_dirty, (
                f"renaming a visual file out of ui/ must still trigger visual proof: {moved_dirty}"
            )
            non_git = Path(git_tmp) / "tarball"
            non_git.mkdir()
            assert _changed_files_for_root(None, non_git) == []
            try:
                _changed_files_for_root("origin/main", non_git)
            except RuntimeError:
                pass
            else:
                raise AssertionError("explicit --base-ref on gitless directory must fail closed")
    finally:
        for k in list(os.environ):
            if k.startswith("GIT_"):
                os.environ.pop(k, None)
        os.environ.update(saved_git_env)
    assert required_invariants_for_changes(["resources/style/style.css"]) == [
        NATIVE_MINIMAP_HIGHLIGHT_INVARIANT
    ]
    assert required_invariants_for_changes(["crates/cargo-gtk-proof/src/live.rs"]) == [
        NATIVE_MINIMAP_HIGHLIGHT_INVARIANT
    ]
    assert required_animation_invariants_for_changes(
        ["crates/lushtext-ui/src/ui/editor_page/overscroll.rs"]
    ) == [NATIVE_MINIMAP_ANIMATION_INVARIANT]
    assert required_animation_invariants_for_changes(
        ["crates/cargo-gtk-proof/src/live.rs"]
    ) == [NATIVE_MINIMAP_ANIMATION_INVARIANT]
    assert required_invariants_for_changes(["resources/ui/window.blp"]) == [
        FIRST_FRAME_SHELL_INVARIANT
    ]

    # RenderHoldOverlay and ClipBin/single_child triggers.
    render_hold = "crates/gtk-lush/widgets/src/render_hold.rs"
    assert is_visual_sensitive(render_hold), f"{render_hold} must be visual-sensitive"
    assert NATIVE_MINIMAP_HIGHLIGHT_INVARIANT in required_invariants_for_changes([render_hold]), (
        f"{render_hold} must require {NATIVE_MINIMAP_HIGHLIGHT_INVARIANT}"
    )
    assert required_animation_invariants_for_changes([render_hold]) == [
        NATIVE_MINIMAP_ANIMATION_INVARIANT
    ], f"{render_hold} must require {NATIVE_MINIMAP_ANIMATION_INVARIANT}"

    for clip_path in (
        "crates/gtk-lush/widgets/src/clip_bin/mod.rs",
        "crates/gtk-lush/widgets/src/clip_bin/imp.rs",
        "crates/gtk-lush/widgets/src/single_child.rs",
    ):
        assert is_visual_sensitive(clip_path), f"{clip_path} must be visual-sensitive"
        assert FIRST_FRAME_SHELL_INVARIANT in required_invariants_for_changes([clip_path]), (
            f"{clip_path} must require {FIRST_FRAME_SHELL_INVARIANT}"
        )

    # Path-keyed-gate parity. `crates/cargo-gtk-proof/src/policy.rs` implements
    # this same predicate; nothing links the two, so each side asserts the
    # minimap role home separately. A one-sided re-key would otherwise leave the
    # two implementations disagreeing while both kept exiting 0.
    for minimap_role_path in (
        "crates/lushtext-ui/src/ui/editor_page/minimap/mod.rs",
        "crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs",
        "crates/lushtext-ui/src/ui/editor_page/minimap/reflow_execution.rs",
    ):
        assert is_visual_sensitive(minimap_role_path)
        assert required_invariants_for_changes([minimap_role_path]) == [
            NATIVE_MINIMAP_HIGHLIGHT_INVARIANT
        ]
        assert required_animation_invariants_for_changes([minimap_role_path]) == [
            NATIVE_MINIMAP_ANIMATION_INVARIANT
        ]
    assert visual_change_fingerprint(["docs/automation.md"])["digest"] != visual_change_fingerprint(
        ["missing-visual-proof-file.rs"]
    )["digest"]

    with tempfile.TemporaryDirectory() as directory:
        artifact_dir = Path(directory)
        artifact_dir.mkdir(exist_ok=True)
        summary_path = artifact_dir / "summary.json"

        summary_path.write_text(
            json.dumps(
                {
                    "status": "passed",
                    "case_count": 1,
                    "passed": 1,
                    "failed": 0,
                    "skipped": 0,
                    "cases": [],
                }
            ),
            encoding="utf-8",
        )
        summary, error = read_summary(artifact_dir)
        assert error is None
        assert summary is not None
        ok, _detail = proof_is_verified(summary)
        assert ok
        ok, detail = proof_matches_current_changes(summary, ["docs/automation.md"])
        assert not ok
        assert "fingerprint" in detail

        policy = visual_change_fingerprint(["docs/automation.md"])
        summary["visual_proof_policy"] = {"changed_files_digest": policy["digest"]}
        ok, _detail = proof_matches_current_changes(summary, ["docs/automation.md"])
        assert ok
        ok, detail = proof_covers_required_invariants(summary, ["resources/style/style.css"])
        assert not ok
        assert "pixel_verified_invariant_ids" in detail
        summary["verified_invariant_ids"] = [NATIVE_MINIMAP_HIGHLIGHT_INVARIANT]
        ok, detail = proof_covers_required_invariants(summary, ["resources/style/style.css"])
        assert not ok
        assert "pixel_verified_invariant_ids" in detail
        summary["pixel_verified_invariant_ids"] = [NATIVE_MINIMAP_HIGHLIGHT_INVARIANT]
        ok, detail = proof_covers_required_invariants(summary, ["resources/style/style.css"])
        assert not ok
        assert "pixel-evidence case" in detail
        summary["cases"] = [
            {
                "status": "passed",
                "pixel_verified_invariant_ids": [NATIVE_MINIMAP_HIGHLIGHT_INVARIANT],
                "pixel_anchor_evidence": [
                    {
                        "name": "minimap-native-viewport-top-edge",
                        "before_row_y": 10,
                        "after_row_y": 10,
                    }
                ],
                "final_geometry": {
                    "before": [{"name": "workspace-sidebar"}],
                    "after": [{"name": "workspace-sidebar"}],
                },
            }
        ]
        ok, detail = proof_covers_required_invariants(summary, ["resources/style/style.css"])
        assert ok
        assert NATIVE_MINIMAP_HIGHLIGHT_INVARIANT in detail
        ok, detail = proof_covers_required_invariants(
            summary,
            ["crates/lushtext-ui/src/ui/editor_page/overscroll.rs"],
        )
        assert not ok
        assert "animation_verified_invariant_ids" in detail
        summary["animation_verified_invariant_ids"] = [NATIVE_MINIMAP_ANIMATION_INVARIANT]
        ok, detail = proof_covers_required_invariants(
            summary,
            ["crates/lushtext-ui/src/ui/editor_page/overscroll.rs"],
        )
        assert not ok
        assert "animation-evidence case" in detail
        summary["cases"][0]["animation_verified_invariant_ids"] = [
            NATIVE_MINIMAP_ANIMATION_INVARIANT
        ]
        summary["cases"][0]["animation_frame_evidence"] = {
            "status": "passed",
            "sampled_frame_count": 2,
            "frames": [
                {
                    "frame_index": 0,
                    "status": "passed",
                    "anchors": [
                        {
                            "name": "minimap-native-viewport-top-edge",
                            "status": "passed",
                            "baseline_row_y": 10,
                            "frame_row_y": 10,
                        }
                    ],
                }
            ],
        }
        ok, detail = proof_covers_required_invariants(
            summary,
            ["crates/lushtext-ui/src/ui/editor_page/overscroll.rs"],
        )
        assert not ok
        assert "lacks animation frame rows" in detail
        summary["cases"][0]["animation_frame_evidence"].update(
            {
                "capture_mode": "stream",
                "mapped_intermediate_frame_count": 1,
                "max_sample_skew_ms": 80,
                "max_sample_skew_observed_ms": 12,
            }
        )
        summary["cases"][0]["animation_frame_evidence"]["frames"][0].update(
            {
                "mapped_sample_elapsed_ms": 48,
                "sample_skew_ms": 12,
                "sidebar_phase": "intermediate",
            }
        )

        valid_animation_evidence = json.loads(
            json.dumps(summary["cases"][0]["animation_frame_evidence"])
        )
        for mutation in (
            lambda evidence: evidence.update({"capture_mode": "screenshot"}),
            lambda evidence: evidence.update({"mapped_intermediate_frame_count": 0}),
            lambda evidence: evidence.update({"max_sample_skew_observed_ms": 120}),
            lambda evidence: evidence["frames"][0].update({"mapped_sample_elapsed_ms": None}),
            lambda evidence: evidence["frames"][0].update({"anchors": []}),
        ):
            invalid = json.loads(json.dumps(valid_animation_evidence))
            mutation(invalid)
            summary["cases"][0]["animation_frame_evidence"] = invalid
            ok, detail = proof_covers_required_invariants(
                summary,
                ["crates/lushtext-ui/src/ui/editor_page/overscroll.rs"],
            )
            assert not ok
            assert "lacks animation frame rows" in detail

        summary["cases"][0]["animation_frame_evidence"] = valid_animation_evidence
        ok, detail = proof_covers_required_invariants(
            summary,
            ["crates/lushtext-ui/src/ui/editor_page/overscroll.rs"],
        )
        assert ok
        assert NATIVE_MINIMAP_ANIMATION_INVARIANT in detail
        ok, detail = proof_covers_required_invariants(
            summary,
            ["crates/lushtext-ui/src/ui/window/imp.rs"],
        )
        assert not ok
        assert "workspace-sidebar animation matrix" in detail
        pixel_anchor_evidence = json.loads(json.dumps(summary["cases"][0]["pixel_anchor_evidence"]))
        final_geometry = json.loads(json.dumps(summary["cases"][0]["final_geometry"]))
        summary["cases"] = [
            {
                "case_id": case_id,
                "status": "passed",
                "pixel_verified_invariant_ids": [NATIVE_MINIMAP_HIGHLIGHT_INVARIANT],
                "animation_verified_invariant_ids": [NATIVE_MINIMAP_ANIMATION_INVARIANT],
                "pixel_anchor_evidence": pixel_anchor_evidence,
                "animation_frame_evidence": valid_animation_evidence,
                "final_geometry": final_geometry,
            }
            for case_id in WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS
        ]
        summary["case_count"] = len(WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS)
        summary["passed"] = len(WORKSPACE_SIDEBAR_ANIMATION_CASE_IDS)
        ok, detail = proof_covers_required_invariants(
            summary,
            ["crates/lushtext-ui/src/ui/window/imp.rs"],
        )
        assert ok
        assert "workspace-sidebar animation matrix verified" in detail

        summary_path.write_text(
            json.dumps(
                {
                    "status": "passed",
                    "case_count": 1,
                    "passed": 0,
                    "failed": 0,
                    "skipped": 1,
                }
            ),
            encoding="utf-8",
        )
        summary, error = read_summary(artifact_dir)
        assert error is None
        assert summary is not None
        ok, detail = proof_is_verified(summary)
        assert not ok
        assert "skipped" in detail


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--artifact-dir",
        type=Path,
        default=DEFAULT_ARTIFACT_DIR,
        help="Visual geometry smoke artifact directory.",
    )
    parser.add_argument(
        "--base-ref",
        help="Optional git base ref for committed-change checks, for example origin/main.",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run parser and policy self-tests.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    if args.self_test:
        run_self_tests()
        print("PASS: visual proof policy self-tests")
        return 0

    ok, detail = check_policy(args.artifact_dir.resolve(), args.base_ref)
    print(detail)
    return 0 if ok else 1


def _self_test_shell_geometry_role_home_rekey() -> None:
    """Parity assertion for the slot-7b §E3 re-key.

    `WFR-SHELL-GEOMETRY`'s role home is `ui/window/geometry/`. Before the
    re-key, moving the geometry code there disarmed both named pixel invariants
    and the sidebar animation matrix **while this gate still exited 0** — a
    path-keyed gate that matches nothing does not fail, it passes while
    protecting nothing.

    The identical assertion lives in `crates/cargo-gtk-proof/src/policy.rs`.
    One assertion on one side is the half that passes while the other side is
    wrong, which is the failure mode this pair exists to prevent.
    """
    moved = [
        "crates/lushtext-ui/src/ui/window/geometry/mod.rs",
        "crates/lushtext-ui/src/ui/window/geometry/execution.rs",
    ]
    assert required_invariants_for_changes(moved) == [NATIVE_MINIMAP_HIGHLIGHT_INVARIANT], (
        "the geometry role home must require the native minimap highlight invariant"
    )
    assert required_animation_invariants_for_changes(moved) == [
        NATIVE_MINIMAP_ANIMATION_INVARIANT
    ], "the geometry role home must require the native minimap animation invariant"
    assert workspace_sidebar_animation_matrix_required(moved), (
        "the geometry role home must require the workspace-sidebar animation matrix"
    )

    # The re-key must stay narrow: a `ui/window/` prefix would sweep in seven
    # subdirectories, four of them migrated role homes no predicate has ever
    # protected. Broadening a gate is a scope change, not a rename side effect.
    for sibling in (
        "crates/lushtext-ui/src/ui/window/focus_mode/mod.rs",
        "crates/lushtext-ui/src/ui/window/tab_strip/mod.rs",
        "crates/lushtext-ui/src/ui/window/transient_dismissal/mod.rs",
        "crates/lushtext-ui/src/ui/window/notes/browser.rs",
    ):
        assert not required_invariants_for_changes([sibling]), (
            f"{sibling} must not have been pulled into the pixel-invariant key"
        )
        assert not workspace_sidebar_animation_matrix_required([sibling]), (
            f"{sibling} must not have been pulled into the animation matrix key"
        )

    # The retained literal keys must survive: both files keep protected code.
    for retained in (
        "crates/lushtext-ui/src/ui/window/actions.rs",
        "crates/lushtext-ui/src/ui/window/imp.rs",
    ):
        assert required_invariants_for_changes([retained]) == [
            NATIVE_MINIMAP_HIGHLIGHT_INVARIANT
        ], f"{retained} must still require the highlight invariant"
        assert workspace_sidebar_animation_matrix_required([retained]), (
            f"{retained} must still require the animation matrix"
        )


def _self_test_workspace_tree_row_anchor_paths() -> None:
    """Parity assertion for the workspace-tree rendered-row invariant.

    The identical required and not-required cases are asserted in
    `crates/cargo-gtk-proof/src/policy.rs`, so a one-sided edit to either path
    set fails a self-test instead of leaving the two gates disagreeing.
    """
    for path in (
        "crates/gtk-lush/widgets/src/scroll_request.rs",
        "crates/gtk-lush/widgets/src/slice_geometry.rs",
        "crates/gtk-lush/widgets/src/viewport_slice_bin/imp.rs",
        "crates/lushtext-ui/src/ui/sidebar/workspace_section/row_factory.rs",
        "crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs",
        "resources/ui/workspace-section.blp",
        "scripts/visual-geometry-scenarios/workspace-tree-reveal.json",
        "scripts/visual-geometry-scenarios/workspace-tree-reveal-at-rest.json",
    ):
        assert is_visual_sensitive(path), f"{path} must be visual-sensitive"
        assert WORKSPACE_TREE_ROW_ANCHORS_INVARIANT in required_invariants_for_changes([path]), (
            f"{path} must require the workspace-tree rendered-row invariant"
        )
    for path in (
        "crates/lushtext-services/src/persistence/draft_service.rs",
        "crates/lushtext-ui/src/ui/sidebar/dialogs.rs",
        "crates/lushtext-ui/src/ui/sidebar/persist_execution.rs",
        "crates/gtk-lush/widgets/src/clip_bin/mod.rs",
    ):
        assert WORKSPACE_TREE_ROW_ANCHORS_INVARIANT not in required_invariants_for_changes(
            [path]
        ), f"{path} must not require the workspace-tree rendered-row invariant"
    # Mirrored in `crates/cargo-gtk-proof/src/policy.rs`'s self-test.
    for path in (
        "crates/lushtext-ui/src/ui/window/composition/execution.rs",
        "crates/lushtext-ui/src/ui/window/composition/policy.rs",
        "resources/ui/window.blp",
        "resources/ui/window.ui",
        "scripts/visual-geometry-scenarios/first-frame-shell.json",
    ):
        assert is_visual_sensitive(path), f"{path} must be visual-sensitive"
        assert FIRST_FRAME_SHELL_INVARIANT in required_invariants_for_changes([path]), (
            f"{path} must require the first-frame-shell invariant"
        )
    for path in (
        "crates/lushtext-ui/src/ui/window/construction.rs",
        "crates/lushtext-ui/src/ui/window/session_restore/policy.rs",
        "resources/ui/status-bar.blp",
    ):
        assert FIRST_FRAME_SHELL_INVARIANT not in required_invariants_for_changes([path]), (
            f"{path} must not require the first-frame-shell invariant"
        )
    reference_case = {
        "status": "passed",
        "pixel_anchor_evidence": [
            {
                "name": "workspace-revealed-row-ink",
                "mode": "after-against-reference-surface",
                "after_row_y": 210,
                "reference_top_y": 210,
                "status": "passed",
            }
        ],
        "final_geometry": {"before": [], "after": []},
    }
    assert case_has_actionable_pixel_evidence(reference_case)
    reference_case["pixel_anchor_evidence"][0]["reference_top_y"] = None
    assert not case_has_actionable_pixel_evidence(reference_case)

    with tempfile.TemporaryDirectory() as tmp:
        no_git = Path(tmp)
        needed, _ = visual_proof_needed(None, no_git)
        assert needed, "missing .git directory must fail closed to Rust delegation"

        saved_git_env = {k: os.environ.pop(k) for k in list(os.environ) if k.startswith("GIT_")}
        os.environ["GIT_CONFIG_GLOBAL"] = "/dev/null"
        os.environ["GIT_CONFIG_NOSYSTEM"] = "1"
        try:
            for cmd in (
                ["init", "-q"],
                ["config", "user.name", "t"],
                ["config", "user.email", "t@example.invalid"],
                ["config", "commit.gpgsign", "false"],
            ):
                subprocess.run(["git", "-C", str(no_git), *cmd], check=True)
            (no_git / "docs").mkdir()
            (no_git / "docs/a.md").write_text("hi\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(no_git), "add", "-A"], check=True)
            subprocess.run(
                ["git", "-C", str(no_git), "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "base"],
                check=True,
            )
            needed_clean, _ = visual_proof_needed(None, no_git)
            assert not needed_clean, "clean repo must take Python fast path"

            (no_git / "crates/cargo-gtk-proof/src").mkdir(parents=True)
            (no_git / "crates/cargo-gtk-proof/src/policy.rs").write_text("// x\n", encoding="utf-8")
            needed_proof, _ = visual_proof_needed(None, no_git)
            assert needed_proof, "crates/cargo-gtk-proof edits must require Rust delegation"

            quoted = no_git / 'resources/ui/quoted "name".blp'
            quoted.parent.mkdir(parents=True, exist_ok=True)
            quoted.write_text("x\n", encoding="utf-8")
            assert 'resources/ui/quoted "name".blp' in status_changed_files(no_git)
        finally:
            for k in list(os.environ):
                if k.startswith("GIT_"):
                    os.environ.pop(k, None)
            os.environ.update(saved_git_env)


def _self_test_precommit_rust_skip() -> None:
    saved_git_env = {k: os.environ.pop(k) for k in list(os.environ) if k.startswith("GIT_")}
    saved_precommit = os.environ.pop("LUSHTEXT_PRECOMMIT", None)
    os.environ["GIT_CONFIG_GLOBAL"] = "/dev/null"
    os.environ["GIT_CONFIG_NOSYSTEM"] = "1"
    try:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "repo"
            repo.mkdir()
            for cmd in (
                ["init", "-q", "-b", "main"],
                ["config", "user.name", "t"],
                ["config", "user.email", "t@example.invalid"],
                ["config", "commit.gpgsign", "false"],
            ):
                subprocess.run(["git", "-C", str(repo), *cmd], check=True)
            (repo / "crates/cargo-gtk-proof/src").mkdir(parents=True)
            (repo / "crates/cargo-gtk-proof/src/policy.rs").write_text("// base\n", encoding="utf-8")
            (repo / "scripts").mkdir(parents=True)
            (repo / "scripts/check-visual-proof-policy.py").write_text("# base\n", encoding="utf-8")
            (repo / "README.md").write_text("base\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(repo), "add", "-A"], check=True)
            subprocess.run(
                ["git", "-C", str(repo), "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "base"],
                check=True,
            )
            # Without origin/main, must fail closed.
            os.environ["LUSHTEXT_PRECOMMIT"] = "1"
            assert not precommit_can_skip_rust_self_test(["--self-test"], repo)[0]

            # Create origin/main at base commit.
            base_sha = subprocess.run(
                ["git", "-C", str(repo), "rev-parse", "HEAD"],
                check=True,
                capture_output=True,
                text=True,
            ).stdout.strip()
            subprocess.run(["git", "-C", str(repo), "update-ref", "refs/remotes/origin/main", base_sha], check=True)

            # Unrelated edit -> skips only when LUSHTEXT_PRECOMMIT=1.
            (repo / "README.md").write_text("edited\n", encoding="utf-8")
            os.environ.pop("LUSHTEXT_PRECOMMIT", None)
            assert not precommit_can_skip_rust_self_test(["--self-test"], repo)[0]
            os.environ["LUSHTEXT_PRECOMMIT"] = "1"
            assert precommit_can_skip_rust_self_test(["--self-test"], repo)[0]

            # Working-tree edit to policy.rs -> must NOT skip.
            (repo / "crates/cargo-gtk-proof/src/policy.rs").write_text("// changed\n", encoding="utf-8")
            assert not precommit_can_skip_rust_self_test(["--self-test"], repo)[0]

            # Committed edit to check-visual-proof-policy.py in origin/main...HEAD -> must NOT skip.
            subprocess.run(["git", "-C", str(repo), "checkout", "--", "crates/cargo-gtk-proof/src/policy.rs"], check=True)
            (repo / "scripts/check-visual-proof-policy.py").write_text("# changed\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(repo), "add", "scripts/check-visual-proof-policy.py"], check=True)
            subprocess.run(
                ["git", "-C", str(repo), "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "script"],
                check=True,
            )
            assert not precommit_can_skip_rust_self_test(["--self-test"], repo)[0]
    finally:
        for k in list(os.environ):
            if k.startswith("GIT_"):
                os.environ.pop(k, None)
        os.environ.update(saved_git_env)
        if saved_precommit is not None:
            os.environ["LUSHTEXT_PRECOMMIT"] = saved_precommit
        else:
            os.environ.pop("LUSHTEXT_PRECOMMIT", None)


if __name__ == "__main__":
    raise SystemExit(_cli_entry_point(sys.argv[1:]))
