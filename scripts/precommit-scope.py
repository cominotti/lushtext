#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Decide whether a commit may skip the pre-commit hook's Clippy step.

Design D8 of openspec/changes/archive/2026-11-15-reduce-build-disk-writes.

Usage:
  scripts/precommit-scope.py docs-only                   # exit 0 only for a staged docs-only commit
  scripts/precommit-scope.py docs-only-range BASE HEAD   # exit 0 only when BASE...HEAD is non-empty and all docs
  scripts/precommit-scope.py tooling-only                # exit 0 only for a staged docs/allowlisted-tooling commit
  scripts/precommit-scope.py verify-scope-range B H      # print docs-only | tooling-only | full (fail-closed)
  scripts/precommit-scope.py verify-scope-worktree [B]   # print docs-only | tooling-only | full (fail-closed)
  scripts/precommit-scope.py self-tests-needed-worktree [B] # exit 0 when tooling/CI/toolchain diffs need self-tests
  scripts/precommit-scope.py gtk-lush-changed            # exit 0 when staged diff touches GTK Lush family crates
  scripts/precommit-scope.py gtk-lush-changed-range B H
  scripts/precommit-scope.py axioms-changed            # exit 0 when staged diff touches GTK axioms or headless runner
  scripts/precommit-scope.py axioms-changed-range B H
  scripts/precommit-scope.py axioms-changed-worktree   # exit 0 when branch/worktree touches GTK axioms vs merge-base
  scripts/precommit-scope.py stock-fixtures-changed-range B H
  scripts/precommit-scope.py stock-fixtures-changed-worktree [BASE]
  scripts/precommit-scope.py stamp-write               # record clean git write-tree stamp after invowk cmd check
  scripts/precommit-scope.py stamp-valid               # exit 0 only when clean tree matches recent stamp
  scripts/precommit-scope.py check-includes            # fail when a Rust build input is allowlisted
  scripts/precommit-scope.py --self-test

docs-only exits 0 only when the commit is not a merge (`MERGE_HEAD` absent),
the index differs from HEAD in at least one path (`git diff --cached
--name-only --no-renames`, which lists both sides of a rename and deletions),
and every such path is on the documentation allowlist:

  docs/**, openspec/**, .claude/**, .agents/** (excluding gtk-axiom-ledger.md
  and gtk-agentic-debugging/SKILL.md), and *.md at the repository root.

Any other commit, an empty one, and any git error exit 1, so the hook falls
back to the full `invowk cmd verify pre-commit`. It reads the index git hands the hook
(`GIT_INDEX_FILE`), so it sees exactly what is being committed.

check-includes keeps the allowlist honest: it fails when a compile-time input
of a Rust source under crates/, fuzz/ or workspace-hack/ resolves to an
allowlisted path, because a docs-only commit would then change what Clippy
reports. Compile-time inputs are the argument of include_str!, include_bytes!
and include! and a #[path = "..."] attribute, resolved against the source
file's directory as rustc does, and every string literal of a build.rs (which
covers cargo:rerun-if-changed and files the build script reads). An include
argument that is not one literal (concat!, env!) fails closed when any literal
in it names an allowlisted location. Runtime reads of documentation, and
string literals elsewhere, are not build inputs and stay allowed.
"""

from __future__ import annotations

from collections.abc import Callable
import importlib.util
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
ALLOWED_DIRS = ("docs", "openspec", ".claude", ".agents")
SOURCE_ROOTS = ("crates", "fuzz", "workspace-hack")
AXIOM_LEDGER_PATH = ".agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md"
SHARED_BUILD_PREFIXES = (
    ".cargo/",
    "workspace-hack/",
)
SHARED_BUILD_EXACT = frozenset(
    {
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "invowkfile.cue",
        "scripts/tooling-pins.toml",
        ".github/workflows/ci.yml",
        "scripts/headless-session",
        "scripts/bounded-log-scan.sh",
        "scripts/smoke_warning_classifiers.py",
        "scripts/with-temp-scope.sh",
        "scripts/precommit-scope.py",
    }
)
GTK_LUSH_PREFIXES = (
    "crates/gtk-lush/",
    "crates/gtk-lush-adoption-lab/",
    "fixtures/gtk-lush-adoption/",
) + SHARED_BUILD_PREFIXES
GTK_LUSH_EXACT = SHARED_BUILD_EXACT | frozenset(
    {
        "scripts/install-cargo-public-api.sh",
    }
)
TOOLING_ONLY_CONFIG_EXACT = frozenset(
    {
        "sonar-project.properties",
        "ruff.toml",
        "ty.toml",
        "scripts/lint-advisory-policy.toml",
        ".agents/skills/skill-policy.toml",
    }
)
TOOLING_ONLY_WORKFLOW_EXACT = frozenset(
    {
        ".claude/workflows/programme-change.js",
        ".claude/workflows/programme-change.test.mjs",
    }
)
TOOLING_ONLY_RUNTIME_ONLY_EXACT = frozenset(
    {
        "scripts/sonar-local.sh",
        "scripts/lint-advisory.py",
    }
)
DOCS_ONLY_FORBIDDEN_SUFFIXES = (".py", ".sh", ".js", ".mjs", ".rs")
DOCS_ONLY_SKILL_SCRIPTS_RE = re.compile(r"^\.agents/skills/[^/]+/scripts/")
SELF_TEST_TRIGGER_PREFIXES = (
    "scripts/",
    ".githooks/",
    ".github/",
    ".claude/workflows/",
    "build-aux/",
)
SELF_TEST_TRIGGER_EXACT = frozenset(
    {
        "invowkfile.cue",
        "rust-toolchain.toml",
        "ruff.toml",
        "ty.toml",
        "sonar-project.properties",
    }
)
TOOLING_ONLY_SCRIPT_EXACT = frozenset(
    {
        "scripts/agent-locks.sh",
        "scripts/agent-topology.py",
        "scripts/check-accessibility-policy.py",
        "scripts/check-agent-docs.sh",
        "scripts/check-arc-safety.py",
        "scripts/check-automation-docs.py",
        "scripts/check-domain-value-types.py",
        "scripts/check-end-user-smoke-workflow.py",
        "scripts/check-error-contracts.py",
        "scripts/check-explicit-simd.py",
        "scripts/check-fast-lane.py",
        "scripts/check-filesystem-boundary.sh",
        "scripts/check-flatpak-ci-builds.py",
        "scripts/check-flatpak-permissions.py",
        "scripts/check-font-zoom-registration.py",
        "scripts/check-gtk-lush-adoption.py",
        "scripts/check-gtk-lush-policy.py",
        "scripts/check-hexagonal-boundaries.py",
        "scripts/check-idiomatic-state.py",
        "scripts/check-kill-point-gating.sh",
        "scripts/check-python-hygiene.py",
        "scripts/check-session-hygiene.py",
        "scripts/check-settings-writes.py",
        "scripts/check-signal-connections.py",
        "scripts/check-terminology.py",
        "scripts/check-threshold-kinds.py",
        "scripts/check-ui-template-contract.py",
        "scripts/check-workflow-boundaries.py",
        "scripts/check-workflow-scripts.sh",
        "scripts/check-workflow-timeouts.py",
        "scripts/gate-trees.sh",
        "scripts/impl-slots.sh",
        "scripts/install-ci-tool.sh",
        "scripts/proof-strength.py",
        "scripts/quiet-gate.py",
        "scripts/run-miri.sh",
        "scripts/test-agent-topology.py",
        "scripts/test-git-hooks.sh",
        "scripts/test-gtk-debug-config.py",
        "scripts/test-validate-agent-skills.py",
        "scripts/validate-agent-skills.py",
        "scripts/wait-for.sh",
    }
)
TOOLING_ONLY_EXACT = (
    TOOLING_ONLY_CONFIG_EXACT
    | TOOLING_ONLY_WORKFLOW_EXACT
    | TOOLING_ONLY_RUNTIME_ONLY_EXACT
    | TOOLING_ONLY_SCRIPT_EXACT
)
TOOLING_ONLY_PREFIXES = (".githooks/",)
AXIOMS_PREFIXES = (
    "crates/gtk-axioms/",
    "crates/gtk-lush/proof-harness/",
) + SHARED_BUILD_PREFIXES
AXIOMS_EXACT = SHARED_BUILD_EXACT | frozenset(
    {
        AXIOM_LEDGER_PATH,
        "scripts/run-gtk-axioms.sh",
        "scripts/check-gtk-axioms.py",
    }
)
STOCK_FIXTURES_PREFIXES = (
    "crates/gtk-lush/settle/",
    "fixtures/gtk-lush-adoption/stock-settle/",
    ".cargo/",
)
STOCK_FIXTURES_EXACT = frozenset(
    {
        "Cargo.toml",
        "rust-toolchain.toml",
        "invowkfile.cue",
        "scripts/tooling-pins.toml",
        ".github/workflows/ci.yml",
        "scripts/precommit-scope.py",
    }
)
INCLUDE_MACROS = ("include_str", "include_bytes", "include")
STAMP_FILENAME = "lushtext-precommit-check-stamp"
STAMP_TTL_SECONDS = 1800


def is_gtk_lush_path(rel: str) -> bool:
    """Whether a path can affect GTK Lush family crates, MSRV, or API surface."""
    norm = rel.replace("\\", "/")
    if norm in GTK_LUSH_EXACT:
        return True
    return norm.startswith(GTK_LUSH_PREFIXES)


def is_axioms_path(rel: str) -> bool:
    """Whether a path can affect GTK axioms, the ledger, or the headless probe runner."""
    norm = rel.replace("\\", "/")
    if norm in AXIOMS_EXACT:
        return True
    return norm.startswith(AXIOMS_PREFIXES)


def is_stock_fixtures_path(rel: str) -> bool:
    """Whether a path can affect the standalone stock-settle adoption fixture."""
    norm = rel.replace("\\", "/")
    if norm in STOCK_FIXTURES_EXACT:
        return True
    return norm.startswith(STOCK_FIXTURES_PREFIXES)


def allowlisted(rel: str) -> bool:
    """Whether a repository-relative path is on the documentation allowlist."""
    rel = rel.replace("\\", "/")
    if rel.startswith(("../", "/")):
        return False
    # All skill scripts, workflow scripts/tests, and skill policy manifest stay off docs-only.
    if DOCS_ONLY_SKILL_SCRIPTS_RE.match(rel):
        return False
    if rel.startswith(".claude/workflows/") or rel == ".agents/skills/skill-policy.toml":
        return False
    if rel.endswith(DOCS_ONLY_FORBIDDEN_SUFFIXES):
        return False
    # Normative GTK axiom ledger changes drive GTK Axioms CI and verify-local.
    if rel == AXIOM_LEDGER_PATH:
        return False
    first = rel.split("/", 1)[0]
    if first in ALLOWED_DIRS and "/" in rel:
        return True
    return "/" not in rel and rel.endswith(".md")


def is_self_test_trigger_path(rel: str) -> bool:
    """Whether a changed path requires running pure script self-test suites."""
    norm = rel.replace("\\", "/")
    if norm in SELF_TEST_TRIGGER_EXACT:
        return True
    if norm.startswith(SELF_TEST_TRIGGER_PREFIXES):
        return True
    return bool(DOCS_ONLY_SKILL_SCRIPTS_RE.match(norm))


def self_tests_needed_worktree(repo: Path, base_ref: str | None = "origin/main") -> tuple[bool, str]:
    """Fail-closed query: return True when tooling, CI, toolchain, or force flags require self-tests."""
    if os.environ.get("VERIFY_FORCE_FULL") == "1":
        return True, "VERIFY_FORCE_FULL=1"
    if os.environ.get("LUSHTEXT_FORCE_SELF_TESTS") == "1":
        return True, "LUSHTEXT_FORCE_SELF_TESTS=1"
    return _worktree_matches(repo, base_ref or "origin/main", is_self_test_trigger_path, "self-tests")


def tooling_allowlisted(rel: str) -> bool:
    """Whether `rel` is on the docs-only or exact-path tooling-only allowlist."""
    norm = rel.replace("\\", "/")
    if norm.startswith(("../", "/")) or norm.endswith(".rs"):
        return False
    return allowlisted(norm) or norm in TOOLING_ONLY_EXACT or norm.startswith(TOOLING_ONLY_PREFIXES)


def classify_paths(paths: list[str]) -> tuple[str, str]:
    """Fail-closed 3-tier classification: docs-only, tooling-only, or full."""
    if not paths:
        return "full", "diff is empty"
    if all(allowlisted(p) for p in paths):
        return "docs-only", f"{len(paths)} changed path(s), all documentation"
    if all(tooling_allowlisted(p) for p in paths):
        return "tooling-only", f"{len(paths)} changed path(s), all allowlisted tooling/docs"
    for p in paths:
        if not tooling_allowlisted(p):
            return "full", f"{p} is outside docs-only and tooling-only allowlists"
    return "full", "fail-closed fallback"


def _git_env() -> dict[str, str]:
    env = dict(os.environ)
    # Strip repo-locating overrides so `git -C <repo>` cannot follow a decoy
    # checkout, while keeping GIT_INDEX_FILE for partial-stage hook runs.
    for var in (
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
    ):
        env.pop(var, None)
    return env


def _git_safe_args(repo: Path) -> list[str]:
    args = ["-c", f"safe.directory={repo}"]
    resolved = repo.resolve()
    if resolved != repo:
        args.extend(["-c", f"safe.directory={resolved}"])
    return args


def git(repo: Path, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(
        ["git", *_git_safe_args(repo), "-C", str(repo), *args],
        capture_output=True,
        env=_git_env(),
    )


def docs_only(repo: Path) -> tuple[bool, str]:
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return False, "not inside a git work tree"
    if git(repo, "rev-parse", "-q", "--verify", "MERGE_HEAD").returncode == 0:
        return False, "a merge is in progress"
    diff = git(repo, "diff", "--cached", "--name-only", "--no-renames", "-z")
    if diff.returncode != 0:
        return False, "git diff --cached failed: " + diff.stderr.decode(errors="replace").strip()
    paths = [os.fsdecode(p) for p in diff.stdout.split(b"\0") if p]
    if not paths:
        return False, "nothing is staged"
    outside = [p for p in paths if not allowlisted(p)]
    if outside:
        return False, f"{outside[0]} is outside the documentation allowlist"
    return True, f"{len(paths)} staged path(s), all documentation"


def docs_only_range(repo: Path, base_ref: str, head_ref: str) -> tuple[bool, str]:
    if not base_ref or not head_ref:
        return False, "base and head refs are required"
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return False, "not inside a git work tree"
    if (
        git(repo, "rev-parse", "-q", "--verify", f"{base_ref}^{{commit}}").returncode != 0
        or git(repo, "rev-parse", "-q", "--verify", f"{head_ref}^{{commit}}").returncode != 0
    ):
        return False, "base or head commit could not be resolved"
    diff = git(repo, "diff", "--name-only", "--no-renames", "-z", f"{base_ref}...{head_ref}")
    if diff.returncode != 0:
        # Shallow clones may lack a merge-base for `...`; fallback to two-dot diff only then.
        if git(repo, "merge-base", base_ref, head_ref).returncode != 0:
            diff = git(repo, "diff", "--name-only", "--no-renames", "-z", base_ref, head_ref)
    if diff.returncode != 0:
        return False, "git diff range failed: " + diff.stderr.decode(errors="replace").strip()
    paths = [os.fsdecode(p) for p in diff.stdout.split(b"\0") if p]
    if not paths:
        return False, "range is empty"
    outside = [p for p in paths if not allowlisted(p)]
    if outside:
        return False, f"{outside[0]} is outside the documentation allowlist"
    return True, f"{len(paths)} changed path(s) in range, all documentation"


def tooling_only(repo: Path) -> tuple[bool, str]:
    """Fail-closed staged check: return True only when every staged path is on the tooling/docs allowlist."""
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return False, "not inside a git work tree"
    if git(repo, "rev-parse", "-q", "--verify", "MERGE_HEAD").returncode == 0:
        return False, "a merge is in progress"
    diff = git(repo, "diff", "--cached", "--name-only", "--no-renames", "-z")
    if diff.returncode != 0:
        return False, "git diff --cached failed: " + diff.stderr.decode(errors="replace").strip()
    paths = [os.fsdecode(p) for p in diff.stdout.split(b"\0") if p]
    if not paths:
        return False, "nothing is staged"
    outside = [p for p in paths if not tooling_allowlisted(p)]
    if outside:
        return False, f"{outside[0]} is outside the tooling-only allowlist"
    return True, f"{len(paths)} staged path(s), all allowlisted tooling/docs"


def verify_scope_range(repo: Path, base_ref: str, head_ref: str) -> tuple[str, str]:
    """Fail-closed 3-tier scope classifier for `base_ref...head_ref`."""
    if not base_ref or not head_ref:
        return "full", "base and head refs are required"
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return "full", "not inside a git work tree"
    if git(repo, "rev-parse", "-q", "--verify", "MERGE_HEAD").returncode == 0:
        return "full", "a merge is in progress"
    if (
        git(repo, "rev-parse", "-q", "--verify", f"{base_ref}^{{commit}}").returncode != 0
        or git(repo, "rev-parse", "-q", "--verify", f"{head_ref}^{{commit}}").returncode != 0
    ):
        return "full", "base or head commit could not be resolved"
    diff = git(repo, "diff", "--name-only", "--no-renames", "-z", f"{base_ref}...{head_ref}")
    if diff.returncode != 0:
        if git(repo, "merge-base", base_ref, head_ref).returncode != 0:
            diff = git(repo, "diff", "--name-only", "--no-renames", "-z", base_ref, head_ref)
    if diff.returncode != 0:
        return "full", "git diff range failed: " + diff.stderr.decode(errors="replace").strip()
    paths = [os.fsdecode(p) for p in diff.stdout.split(b"\0") if p]
    return classify_paths(paths)


def verify_scope_worktree(repo: Path, base_ref: str | None = None) -> tuple[str, str]:
    """Fail-closed 3-tier scope classifier for working tree plus optional `base_ref...HEAD`."""
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return "full", "not inside a git work tree"
    if git(repo, "rev-parse", "-q", "--verify", "MERGE_HEAD").returncode == 0:
        return "full", "a merge is in progress"
    ok_wt, paths = _porcelain_paths(repo)
    if not ok_wt:
        return "full", "failed to inspect working tree status"
    all_paths = list(paths)
    if base_ref:
        if git(repo, "rev-parse", "-q", "--verify", f"{base_ref}^{{commit}}").returncode != 0:
            return "full", f"base ref '{base_ref}' could not be resolved"
        diff = git(repo, "diff", "--name-only", "--no-renames", "-z", f"{base_ref}...HEAD")
        if diff.returncode != 0 and git(repo, "merge-base", base_ref, "HEAD").returncode != 0:
            diff = git(repo, "diff", "--name-only", "--no-renames", "-z", base_ref, "HEAD")
        if diff.returncode != 0:
            return "full", "git diff failed"
        all_paths.extend(os.fsdecode(p) for p in diff.stdout.split(b"\0") if p)
    return classify_paths(all_paths)


def _range_matches(
    repo: Path,
    base_ref: str,
    head_ref: str,
    predicate: Callable[[str], bool],
    label: str,
) -> tuple[bool, str]:
    """Fail-closed range match: return True on predicate hit, empty diff, or git error."""
    if not base_ref or not head_ref:
        return True, "base and head refs are required"
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return True, "not inside a git work tree"
    if (
        git(repo, "rev-parse", "-q", "--verify", f"{base_ref}^{{commit}}").returncode != 0
        or git(repo, "rev-parse", "-q", "--verify", f"{head_ref}^{{commit}}").returncode != 0
    ):
        return True, "base or head commit could not be resolved"
    diff = git(repo, "diff", "--name-only", "--no-renames", "-z", f"{base_ref}...{head_ref}")
    if diff.returncode != 0 and git(repo, "merge-base", base_ref, head_ref).returncode != 0:
        diff = git(repo, "diff", "--name-only", "--no-renames", "-z", base_ref, head_ref)
    if diff.returncode != 0:
        return True, "git diff range failed: " + diff.stderr.decode(errors="replace").strip()
    paths = [os.fsdecode(p) for p in diff.stdout.split(b"\0") if p]
    if not paths:
        return True, "range is empty"
    matched = [p for p in paths if predicate(p)]
    if matched:
        return True, f"{matched[0]} affects {label}"
    return False, f"{len(paths)} changed path(s) in range, none affect {label}"


def gtk_lush_changed_range(repo: Path, base_ref: str, head_ref: str) -> tuple[bool, str]:
    """Fail-closed: return True on any gtk-lush path, empty diff, or git error."""
    return _range_matches(repo, base_ref, head_ref, is_gtk_lush_path, "gtk-lush")


def axioms_changed_range(repo: Path, base_ref: str, head_ref: str) -> tuple[bool, str]:
    """Fail-closed: return True on any GTK axiom path, empty diff, or git error."""
    return _range_matches(repo, base_ref, head_ref, is_axioms_path, "axioms")


def stock_fixtures_changed_range(repo: Path, base_ref: str, head_ref: str) -> tuple[bool, str]:
    """Fail-closed: return True on any stock-settle path, empty diff, or git error."""
    return _range_matches(repo, base_ref, head_ref, is_stock_fixtures_path, "stock-fixtures")


def _porcelain_paths(repo: Path) -> tuple[bool, list[str]]:
    res = git(repo, "status", "--porcelain=v1", "--untracked-files=all", "-z")
    if res.returncode != 0:
        return False, []
    entries = res.stdout.split(b"\0")
    out: list[str] = []
    i = 0
    while i < len(entries):
        entry = entries[i]
        i += 1
        if not entry:
            continue
        if len(entry) < 4:
            return False, []
        xy = entry[:2].decode(errors="replace")
        path = os.fsdecode(entry[3:])
        out.append(path)
        if "R" in xy or "C" in xy:
            if i < len(entries) and entries[i]:
                out.append(os.fsdecode(entries[i]))
            i += 1
    return True, out


def _worktree_matches(
    repo: Path,
    base_ref: str | None,
    predicate: Callable[[str], bool],
    label: str,
) -> tuple[bool, str]:
    """Fail-closed worktree + optional branch diff query."""
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return True, "not inside a git work tree"
    ok_wt, paths = _porcelain_paths(repo)
    if not ok_wt:
        return True, "failed to inspect working tree status"
    all_paths = list(paths)
    if base_ref:
        if git(repo, "rev-parse", "-q", "--verify", f"{base_ref}^{{commit}}").returncode != 0:
            return True, f"base ref '{base_ref}' could not be resolved"
        diff = git(repo, "diff", "--name-only", "--no-renames", "-z", f"{base_ref}...HEAD")
        if diff.returncode != 0 and git(repo, "merge-base", base_ref, "HEAD").returncode != 0:
            diff = git(repo, "diff", "--name-only", "--no-renames", "-z", base_ref, "HEAD")
        if diff.returncode != 0:
            return True, "git diff failed"
        all_paths.extend(os.fsdecode(p) for p in diff.stdout.split(b"\0") if p)
    matched = [p for p in all_paths if predicate(p)]
    if matched:
        return True, f"{matched[0]} affects {label}"
    return False, f"{len(all_paths)} changed path(s), none affect {label}"


def gtk_lush_changed_worktree(repo: Path, base_ref: str | None = None) -> tuple[bool, str]:
    """Fail-closed worktree + optional branch diff query for GTK Lush scope."""
    return _worktree_matches(repo, base_ref, is_gtk_lush_path, "gtk-lush")


def axioms_changed_worktree(repo: Path, base_ref: str | None = None) -> tuple[bool, str]:
    """Fail-closed worktree + optional branch diff query for GTK axioms scope."""
    return _worktree_matches(repo, base_ref, is_axioms_path, "axioms")


def stock_fixtures_changed_worktree(repo: Path, base_ref: str | None = None) -> tuple[bool, str]:
    """Fail-closed worktree + optional branch diff query for stock-settle scope."""
    return _worktree_matches(repo, base_ref, is_stock_fixtures_path, "stock-fixtures")


def stamp_path(repo: Path) -> Path:
    res = git(repo, "rev-parse", "--path-format=absolute", "--git-dir")
    if res.returncode != 0:
        raise RuntimeError(res.stderr.decode(errors="replace").strip() or "git-dir unavailable")
    return Path(res.stdout.decode().strip()) / STAMP_FILENAME


def _remove_stamp(path: Path) -> None:
    try:
        path.unlink()
    except FileNotFoundError:
        pass


def _clean_index_tree(repo: Path) -> tuple[bool, str, str | None]:
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return False, "not inside a git work tree", None
    if git(repo, "rev-parse", "-q", "--verify", "MERGE_HEAD").returncode == 0:
        return False, "a merge is in progress", None
    if git(repo, "diff", "--quiet").returncode != 0:
        return False, "working tree has unstaged edits", None
    untracked = git(repo, "ls-files", "--others", "--exclude-standard", "-z")
    if untracked.returncode != 0:
        return False, "failed to inspect untracked files", None
    if untracked.stdout:
        return False, "working tree has untracked files", None
    wt = git(repo, "write-tree")
    if wt.returncode != 0:
        return False, "git write-tree failed", None
    return True, "clean", wt.stdout.decode().strip()


def _working_tree_hash(repo: Path) -> tuple[bool, str, str | None]:
    """Hash all tracked and non-ignored untracked files via a throwaway index."""
    if git(repo, "rev-parse", "--is-inside-work-tree").returncode != 0:
        return False, "not inside a git work tree", None
    if git(repo, "rev-parse", "-q", "--verify", "MERGE_HEAD").returncode == 0:
        return False, "a merge is in progress", None
    with tempfile.TemporaryDirectory() as tmp:
        env = _git_env()
        env["GIT_INDEX_FILE"] = str(Path(tmp) / "index")
        add = subprocess.run(
            ["git", *_git_safe_args(repo), "-C", str(repo), "add", "-A"],
            capture_output=True,
            env=env,
        )
        if add.returncode != 0:
            return False, "failed to hash working tree", None
        wt = subprocess.run(
            ["git", *_git_safe_args(repo), "-C", str(repo), "write-tree"],
            capture_output=True,
            env=env,
        )
        if wt.returncode != 0:
            return False, "git write-tree failed on working tree", None
    return True, "hashed", wt.stdout.decode().strip()


def stamp_write(repo: Path) -> tuple[bool, str]:
    try:
        sp = stamp_path(repo)
    except RuntimeError as exc:
        return False, str(exc)
    ok, why, tree_sha = _working_tree_hash(repo)
    if not ok or tree_sha is None:
        _remove_stamp(sp)
        return False, f"no stamp written ({why})"
    sp.write_text(f"{tree_sha}\t{int(time.time())}\n", encoding="utf-8")
    return True, f"stamped working tree {tree_sha[:12]}"


def stamp_valid(repo: Path, now: int | None = None) -> tuple[bool, str]:
    if os.environ.get("LUSHTEXT_SKIP_PRECOMMIT_STAMP") == "1":
        return False, "LUSHTEXT_SKIP_PRECOMMIT_STAMP=1"
    try:
        sp = stamp_path(repo)
    except RuntimeError as exc:
        return False, str(exc)
    ok, why, tree_sha = _clean_index_tree(repo)
    if not ok or tree_sha is None:
        return False, why
    if not sp.is_file():
        return False, "no pre-commit stamp found"
    try:
        raw = sp.read_text(encoding="utf-8").strip()
        recorded_tree, recorded_epoch_str = raw.split("\t", 1)
        recorded_epoch = int(recorded_epoch_str)
    except (OSError, ValueError):
        return False, "malformed pre-commit stamp"
    if recorded_tree != tree_sha:
        return False, "index tree changed since stamp"
    current_time = int(time.time()) if now is None else now
    age = current_time - recorded_epoch
    if age < 0 or age > STAMP_TTL_SECONDS:
        return False, f"pre-commit stamp expired (age={age}s)"
    return True, f"matches clean tree {tree_sha[:12]} (age={age}s)"


# --- check-includes -------------------------------------------------------------

TOKEN = re.compile(
    r"""
    (?P<ws>\s+)
  | (?P<line_comment>//[^\n]*)
  | (?P<block_comment>/\*)
  | (?P<raw>b?r(?P<hashes>\#*)")
  | (?P<str>b?"(?:\\.|[^"\\])*")
  | (?P<char>b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^'\\\n])')
  | (?P<lifetime>'[A-Za-z_][A-Za-z0-9_]*)
  | (?P<ident>[A-Za-z_][A-Za-z0-9_]*)
  | (?P<number>[0-9][0-9A-Za-z_.]*)
  | (?P<punct>.)
    """,
    re.X | re.S,
)


def unescape(body: str) -> str:
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t", "0": "\0"}.get(m.group(1), m.group(1)), body)


def tokens(text: str) -> list[tuple[str, str]]:
    """A small Rust lexer: (kind, value), comments dropped, string values unescaped."""
    out: list[tuple[str, str]] = []
    pos = 0
    while pos < len(text):
        m = TOKEN.match(text, pos)
        kind = m.lastgroup if m.lastgroup != "hashes" else "raw"
        if m.group("raw") is not None:
            kind = "raw"
        if kind == "block_comment":
            depth, pos = 1, m.end()
            while depth and pos < len(text):
                if text.startswith("/*", pos):
                    depth, pos = depth + 1, pos + 2
                elif text.startswith("*/", pos):
                    depth, pos = depth - 1, pos + 2
                else:
                    pos += 1
            continue
        if kind == "raw":
            close = '"' + m.group("hashes")
            end = text.find(close, m.end())
            end = len(text) if end < 0 else end
            out.append(("str", text[m.end() : end]))
            pos = end + len(close)
            continue
        if kind == "str":
            body = m.group(0)
            out.append(("str", unescape(body[body.index('"') + 1 : -1])))
        elif kind not in ("ws", "line_comment"):
            out.append((kind, m.group(0)))
        pos = m.end()
    return out


def names_allowlisted(literal: str) -> bool:
    """Whether a literal names an allowlisted location anywhere in it."""
    parts = re.split(r"[/\\=]", literal)
    return any(p in ALLOWED_DIRS for p in parts) or literal.endswith(".md")


def resolve(repo: Path, source: Path, literal: str) -> str | None:
    """The repository-relative path a literal resolves to from `source`'s directory."""
    if os.path.isabs(literal):
        return None
    full = os.path.normpath(os.path.join(str(source.parent), literal))
    rel = os.path.relpath(full, str(repo))
    return None if rel.startswith("..") else rel


def _is_tooling_path(rel: str) -> bool:
    norm = rel.replace("\\", "/")
    return norm in TOOLING_ONLY_EXACT or norm.startswith(TOOLING_ONLY_PREFIXES)


def _strip_leading_rel_segments(literal: str) -> str:
    norm = literal.replace("\\", "/").lstrip("/")
    while norm.startswith(("../", "./")):
        norm = norm[3:] if norm.startswith("../") else norm[2:]
    return norm


def include_findings(repo: Path, source: Path, text: str) -> list[str]:
    findings = []
    toks = tokens(text)
    rel_source = source.relative_to(repo)
    has_manifest_dir = any(kind in ("ident", "str") and value == "CARGO_MANIFEST_DIR" for kind, value in toks)
    for i, (kind, value) in enumerate(toks):
        # include_str!( ... ), balanced parentheses
        if kind == "ident" and value in INCLUDE_MACROS and toks[i + 1 : i + 3] == [("punct", "!"), ("punct", "(")]:
            depth, j, inner = 1, i + 3, []
            while j < len(toks) and depth:
                if toks[j] == ("punct", "("):
                    depth += 1
                elif toks[j] == ("punct", ")"):
                    depth -= 1
                if depth:
                    inner.append(toks[j])
                j += 1
            literals = [v for k, v in inner if k == "str"]
            if len(inner) == 1 and literals:
                target = resolve(repo, source, literals[0])
                if target is not None and tooling_allowlisted(target):
                    findings.append(f"{rel_source}: {value}!(\"{literals[0]}\") includes {target}")
            elif any(names_allowlisted(lit) or _is_tooling_path(_strip_leading_rel_segments(lit)) for lit in literals):
                findings.append(
                    f"{rel_source}: {value}! built from {literals} names an allowlisted location and cannot be resolved"
                )
        # #[path = "..."] / #![path = "..."]
        if kind == "punct" and value == "#":
            j = i + 1
            if toks[j : j + 1] == [("punct", "!")]:
                j += 1
            seq = toks[j : j + 5]
            if (
                len(seq) == 5
                and seq[0] == ("punct", "[")
                and seq[1] == ("ident", "path")
                and seq[2] == ("punct", "=")
                and seq[3][0] == "str"
                and seq[4] == ("punct", "]")
            ):
                target = resolve(repo, source, seq[3][1])
                if target is not None and tooling_allowlisted(target):
                    findings.append(f"{rel_source}: #[path = \"{seq[3][1]}\"] names {target}")
        if has_manifest_dir and kind == "str":
            candidate = _strip_leading_rel_segments(value)
            if _is_tooling_path(candidate):
                findings.append(f"{rel_source}: CARGO_MANIFEST_DIR references tooling-only path \"{value}\"")
    if source.name == "build.rs":
        for kind, value in toks:
            if kind != "str":
                continue
            literal = re.sub(r"^cargo::?[a-z-]+=", "", value)
            target = resolve(repo, source, literal)
            if names_allowlisted_dirs(literal) or (target is not None and tooling_allowlisted(target)):
                findings.append(f"{rel_source}: build script names \"{value}\", an allowlisted location")
    return findings


def names_allowlisted_dirs(literal: str) -> bool:
    return any(p in ALLOWED_DIRS for p in re.split(r"[/\\]", literal))


def rust_sources(repo: Path) -> list[Path]:
    out = []
    for root in SOURCE_ROOTS:
        base = repo / root
        if not base.is_dir():
            continue
        for dirpath, dirnames, filenames in os.walk(base):
            dirnames[:] = [d for d in dirnames if d not in ("target", ".git")]
            out += [Path(dirpath) / f for f in filenames if f.endswith(".rs")]
    return sorted(out)


def _load_script_module(path: Path, name: str):
    spec = importlib.util.spec_from_file_location(name, str(path))
    if spec is None or spec.loader is None:
        return None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _extract_rust_str_const(text: str, name: str) -> str | None:
    m = re.search(rf'\bconst\s+{name}\s*:\s*&str\s*=\s*"([^"]+)";', text)
    return m.group(1) if m else None


def _extract_rust_str_slice(text: str, name: str) -> list[str] | None:
    m = re.search(rf"\bconst\s+{name}\s*:\s*&\[&str\]\s*=\s*&\[([^\]]*)\];", text, re.S)
    if not m:
        return None
    return re.findall(r'"([^"]+)"', m.group(1))


def _policy_rs_visual_sensitive(policy_text: str) -> tuple[Callable[[str], bool] | None, list[str]]:
    errors: list[str] = []
    exact: set[str] = set()
    prefixes: list[str] = []
    suffixes: list[str] = []
    for arr_name in ("VISUAL_SENSITIVE_EXACT", "WORKSPACE_TREE_ROW_ANCHOR_EXACT", "FIRST_FRAME_SHELL_EXACT"):
        vals = _extract_rust_str_slice(policy_text, arr_name)
        if vals is None:
            errors.append(f"crates/cargo-gtk-proof/src/policy.rs is missing const {arr_name}")
        else:
            exact.update(vals)
    vals = _extract_rust_str_slice(policy_text, "VISUAL_SENSITIVE_PREFIXES")
    if vals is None:
        errors.append("crates/cargo-gtk-proof/src/policy.rs is missing const VISUAL_SENSITIVE_PREFIXES")
    else:
        prefixes.extend(vals)
    vals = _extract_rust_str_slice(policy_text, "VISUAL_SENSITIVE_SUFFIXES")
    if vals is None:
        errors.append("crates/cargo-gtk-proof/src/policy.rs is missing const VISUAL_SENSITIVE_SUFFIXES")
    else:
        suffixes.extend(vals)
    for const_name in (
        "WORKSPACE_TREE_SLICE_BIN_PREFIX",
        "WORKSPACE_TREE_REVEAL_SCENARIO_PREFIX",
        "WINDOW_COMPOSITION_ROLE_HOME_PREFIX",
        "CLIP_BIN_PREFIX",
        "FIRST_FRAME_SHELL_SCENARIO_PREFIX",
    ):
        val = _extract_rust_str_const(policy_text, const_name)
        if val is None:
            errors.append(f"crates/cargo-gtk-proof/src/policy.rs is missing const {const_name}")
        else:
            prefixes.append(val)
    if errors:
        return None, errors

    exact_set = frozenset(exact)
    prefix_tuple = tuple(prefixes)
    suffix_tuple = tuple(suffixes)

    def _is_sensitive(rel: str) -> bool:
        norm = rel.replace("\\", "/")
        return norm in exact_set or norm.startswith(prefix_tuple) or norm.endswith(suffix_tuple)

    return _is_sensitive, []


def _smoke_overlap_findings(repo: Path) -> list[str]:
    findings: list[str] = []
    a11y_script = repo / "scripts/accessibility_source_fingerprint.py"
    policy_rs = repo / "crates/cargo-gtk-proof/src/policy.rs"
    candidates = sorted(TOOLING_ONLY_EXACT | {".githooks/pre-commit", ".githooks/pre-push"})
    if a11y_script.is_file():
        mod = _load_script_module(a11y_script, "_precommit_scope_a11y")
        is_relevant = getattr(mod, "is_relevant", None)
        if not callable(is_relevant):
            findings.append("scripts/accessibility_source_fingerprint.py is missing is_relevant()")
        else:
            for rel in candidates:
                if is_relevant(rel):
                    findings.append(f"tooling-only path {rel} matches accessibility_source_fingerprint.is_relevant()")
    if policy_rs.is_file():
        is_visual_sensitive, parse_errors = _policy_rs_visual_sensitive(policy_rs.read_text(encoding="utf-8"))
        if parse_errors or is_visual_sensitive is None:
            findings.extend(parse_errors)
        else:
            for rel in candidates:
                if is_visual_sensitive(rel):
                    findings.append(f"tooling-only path {rel} matches cargo-gtk-proof/src/policy.rs is_visual_sensitive()")
    return findings


def _parse_run_one_cases(text: str) -> dict[str, str]:
    cases: dict[str, str] = {}
    in_run_one = False
    current_name: str | None = None
    body: list[str] = []
    case_re = re.compile(r"^\s{8}([a-z0-9-]+)\)\s*$")
    for line in text.splitlines():
        if not in_run_one:
            if line.strip() == "run_one() {":
                in_run_one = True
            continue
        if line.strip() == "esac":
            if current_name is not None:
                cases[current_name] = "\n".join(body)
            break
        m = case_re.match(line)
        if m:
            if current_name is not None:
                cases[current_name] = "\n".join(body)
            current_name = m.group(1)
            body = []
        elif current_name is not None:
            if line.strip() == ";;":
                cases[current_name] = "\n".join(body)
                current_name = None
                body = []
            else:
                body.append(line)
    return cases


def _parse_run_suite_checks(text: str, mode_name: str) -> list[str] | None:
    lines = text.splitlines()
    in_case = False
    collecting = False
    items: list[str] = []
    for line in lines:
        stripped = line.strip()
        if not in_case:
            if stripped == f"{mode_name})":
                in_case = True
            continue
        if stripped == ";;":
            break
        suite_prefix = None
        if stripped.startswith("run_parallel_suite"):
            suite_prefix = "run_parallel_suite"
        elif stripped.startswith("run_suite"):
            suite_prefix = "run_suite"
        if suite_prefix is not None:
            collecting = True
            rest = stripped[len(suite_prefix) :].strip()
            if rest.endswith("\\"):
                items.extend(rest[:-1].split())
            elif rest:
                items.extend(rest.split())
                collecting = False
            continue
        if collecting:
            if stripped.endswith("\\"):
                items.extend(stripped[:-1].split())
            else:
                items.extend(stripped.split())
                collecting = False
    return items if in_case and items else None


def _invowk_policy_findings(invowkfile: Path, check_policy_sh: Path, repo: Path | None = None) -> list[str]:
    findings: list[str] = []
    if not invowkfile.is_file():
        return [f"missing {invowkfile.name}"]
    if not check_policy_sh.is_file():
        return ["missing scripts/check-policy.sh"]

    invowk_text = invowkfile.read_text(encoding="utf-8")
    for mode in ("full", "repo", "self-tests", "scripts", "docs"):
        if not re.search(rf"\./scripts/check-policy\.sh\s+{re.escape(mode)}\b", invowk_text):
            findings.append(f"invowkfile.cue is missing ./scripts/check-policy.sh {mode}")

    policy_text = check_policy_sh.read_text(encoding="utf-8")
    cases = _parse_run_one_cases(policy_text)
    repo_checks = _parse_run_suite_checks(policy_text, "repo")
    self_test_checks = _parse_run_suite_checks(policy_text, "self-tests")
    scripts_checks = _parse_run_suite_checks(policy_text, "scripts")
    if repo_checks is None:
        return [*findings, "scripts/check-policy.sh is missing repo) run_suite/run_parallel_suite list"]
    if self_test_checks is None:
        return [*findings, "scripts/check-policy.sh is missing self-tests) run_suite/run_parallel_suite list"]
    if scripts_checks is None:
        return [*findings, "scripts/check-policy.sh is missing scripts) run_suite/run_parallel_suite list"]

    full_universe = set(repo_checks) | set(self_test_checks)
    excluded_from_scripts = {"hakari", "rust-ast-policy", "visual-proof-policy", "blueprint"}
    scripts_substitutes = {"ui-template-contract"}
    missing_from_scripts = sorted((full_universe - excluded_from_scripts) - set(scripts_checks))
    if missing_from_scripts:
        findings.append(f"check-policy.sh scripts) is missing full check(s): {', '.join(missing_from_scripts)}")
    missing_from_full = sorted((set(scripts_checks) - scripts_substitutes) - full_universe)
    if missing_from_full:
        findings.append(f"check-policy.sh repo)/self-tests) is missing scripts check(s): {', '.join(missing_from_full)}")
    forbidden = sorted(set(scripts_checks) & excluded_from_scripts)
    if forbidden:
        findings.append(f"check-policy.sh scripts) must not include Cargo/Blueprint check(s): {', '.join(forbidden)}")

    orphans = sorted(set(cases) - (full_universe | scripts_substitutes))
    if orphans:
        findings.append(f"check-policy.sh run_one() has orphan check(s): {', '.join(orphans)}")

    def _mode_body(mode: str) -> str:
        m_mode = re.search(rf"^\s*{re.escape(mode)}\)\s*$", policy_text, re.M)
        if m_mode is None:
            return ""
        end_idx = policy_text.find(";;", m_mode.end())
        return policy_text[m_mode.start() : end_idx] if end_idx != -1 else policy_text[m_mode.start() :]

    self_test_body = _mode_body("self-tests")
    scripts_body = _mode_body("scripts")
    if "./scripts/install-ci-tool.sh --self-test" not in self_test_body:
        findings.append("check-policy.sh self-tests) must run ./scripts/install-ci-tool.sh --self-test")
    if "./scripts/install-ci-tool.sh --self-test" not in scripts_body:
        findings.append("check-policy.sh scripts) must run ./scripts/install-ci-tool.sh --self-test")

    body_chunks = [cases.get(name, "") for name in scripts_checks]
    body_chunks.append(scripts_body)
    joined = "\n".join(body_chunks)
    if repo is not None:
        for driver in sorted(set(re.findall(r"scripts/[A-Za-z0-9_.-]+\.sh", joined))):
            driver_path = repo / driver
            if driver_path.is_file():
                body_chunks.append(driver_path.read_text(encoding="utf-8", errors="replace"))
        joined = "\n".join(body_chunks)
    for script in sorted(TOOLING_ONLY_SCRIPT_EXACT):
        if script not in joined:
            findings.append(f"tooling-only script {script} is not exercised by check-policy.sh scripts)")
    if TOOLING_ONLY_WORKFLOW_EXACT and "scripts/check-workflow-scripts.sh" not in joined:
        findings.append("tooling-only workflow scripts are not exercised by scripts/check-workflow-scripts.sh in scripts)")
    return findings


def _zero_rs_allowlist_findings(repo: Path) -> list[str]:
    findings: list[str] = []
    for source in rust_sources(repo):
        rel = source.relative_to(repo).as_posix()
        if allowlisted(rel) or tooling_allowlisted(rel):
            findings.append(f"Rust source {rel} matched docs-only or tooling-only allowlist")
    for sample in (
        "docs/generated.rs",
        "openspec/sample.rs",
        ".agents/sample.rs",
        ".claude/sample.rs",
        ".githooks/helper.rs",
    ):
        if allowlisted(sample) or tooling_allowlisted(sample):
            findings.append(f"synthetic Rust path {sample} matched docs-only or tooling-only allowlist")
    return findings


def check_includes(repo: Path) -> list[str]:
    findings = []
    for source in rust_sources(repo):
        findings += include_findings(repo, source, source.read_text(encoding="utf-8", errors="replace"))
    findings += _zero_rs_allowlist_findings(repo)
    findings += _smoke_overlap_findings(repo)
    findings += _invowk_policy_findings(repo / "invowkfile.cue", repo / "scripts/check-policy.sh", repo)
    return findings


# --- self-test ------------------------------------------------------------------


def self_test() -> None:
    for name in ("GIT_DIR", "GIT_INDEX_FILE", "GIT_WORK_TREE", "GIT_PREFIX", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR"):
        os.environ.pop(name, None)

    def run(repo: Path, *args: str) -> None:
        subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True)

    def fresh(scratch: Path, name: str) -> Path:
        repo = scratch / name
        run(scratch, "init", "-q", str(repo))
        for key, value in (("user.name", "t"), ("user.email", "t@example.invalid"), ("commit.gpgsign", "false")):
            run(repo, "config", key, value)
        for rel in ("docs/a.md", "openspec/x.md", "README.md", ".claude/notes.md", "crates/c/README.md", "crates/c/src/lib.rs"):
            (repo / rel).parent.mkdir(parents=True, exist_ok=True)
            (repo / rel).write_text("x\n")
        run(repo, "add", "-A")
        run(repo, "commit", "-q", "-m", "fixture")
        return repo

    with tempfile.TemporaryDirectory() as tmp:
        scratch = Path(tmp)
        cases = [
            ("docs/ edit", lambda r: (r / "docs/a.md").write_text("y\n"), True),
            ("openspec/ edit", lambda r: (r / "openspec/x.md").write_text("y\n"), True),
            ("root *.md edit", lambda r: (r / "README.md").write_text("y\n"), True),
            (".claude/ deletion", lambda r: (r / ".claude/notes.md").unlink(), True),
            ("crates/**/*.md edit", lambda r: (r / "crates/c/README.md").write_text("y\n"), False),
            (".rs edit", lambda r: (r / "crates/c/src/lib.rs").write_text("y\n"), False),
            (".rs deletion", lambda r: (r / "crates/c/src/lib.rs").unlink(), False),
            ("rename out of docs/", lambda r: (r / "docs/a.md").rename(r / "crates/a.md"), False),
            ("docs/ edit plus .rs edit", lambda r: [(r / "docs/a.md").write_text("y\n"), (r / "crates/c/src/lib.rs").write_text("y\n")], False),
            ("empty index", lambda r: None, False),
        ]
        for n, (label, edit, expected) in enumerate(cases):
            repo = fresh(scratch, f"r{n}")
            edit(repo)
            run(repo, "add", "-A")
            got, why = docs_only(repo)
            assert got == expected, f"{label}: docs_only={got} ({why})"
        # A merge in progress always runs the full gate.
        repo = fresh(scratch, "merge")
        (repo / "docs/a.md").write_text("y\n")
        run(repo, "add", "-A")
        head = subprocess.run(["git", "-C", str(repo), "rev-parse", "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
        (repo / ".git/MERGE_HEAD").write_text(head + "\n")
        assert docs_only(repo) == (False, "a merge is in progress")
        # A git error (no repository) refuses.
        not_repo = scratch / "plain"
        not_repo.mkdir()
        assert docs_only(not_repo)[0] is False
        # The command exits 1 on refusal, 0 on a docs-only commit.
        me = [sys.executable, str(Path(__file__).resolve()), "docs-only"]
        assert subprocess.run(me, cwd=not_repo, capture_output=True).returncode == 1
        ok = fresh(scratch, "cmd")
        (ok / "docs/a.md").write_text("z\n")
        run(ok, "add", "-A")
        assert subprocess.run(me, cwd=ok, capture_output=True).returncode == 0

        # check-includes: compile-time inputs that resolve into the allowlist fail.
        fixture = scratch / "tree"
        (fixture / "crates/c/src").mkdir(parents=True)
        (fixture / "docs").mkdir()
        (fixture / "docs/x.md").write_text("x\n")
        (fixture / "README.md").write_text("x\n")
        cases = {
            'pub const X: &str = include_str!("../../docs/x.md");\n': True,
            'pub const X: &str = include_str!(\n    "../../docs/x.md"\n);\n': True,
            '#![doc = include_str!("../../README.md")]\n': True,
            '#[path = "../../docs/m.inc"]\nmod m;\n': True,
            '#[path = "../../docs/m.rs"]\nmod m;\n': False,
            '#![doc = include_str!("../README.md")]\n': False,
            'const X: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/x.md"));\n': True,
            'const X: &str = include_str!(r#"../../openspec/a.md"#);\n': True,
            # Not compile-time inputs: runtime reads, plain literals, comments.
            'fn f() { let _ = std::fs::read_to_string("docs/x.md"); }\n': False,
            '// include_str!("../../docs/x.md")\nfn g() {}\n': False,
            'const S: &str = "include_str!(\\"../../docs/x.md\\")";\n': False,
            'const X: &str = include_str!("../fixtures/a.json");\n': False,
            'const X: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/r.gresource"));\n': False,
            "fn h<'a>(x: &'a str) -> char { let _ = x; 'x' }\n": False,
        }
        for n, (source, expected) in enumerate(cases.items()):
            path = fixture / f"crates/c/case{n}.rs"  # crates/c/, so ../../ is the root
            path.write_text(source)
            got = include_findings(fixture, path, source)
            assert bool(got) == expected, f"case {source!r}: {got}"
            path.unlink()
        build = fixture / "crates/c/build.rs"
        for source, expected in (
            ('fn main() { println!("cargo:rerun-if-changed=../../openspec/specs"); }\n', True),
            ('fn main() { println!("cargo:rerun-if-changed=../../README.md"); }\n', True),
            ('fn main() { println!("cargo:rerun-if-changed=README.md"); }\n', False),
            ('fn main() { println!("cargo:rerun-if-changed=../../resources"); }\n', False),
        ):
            build.write_text(source)
            got = include_findings(fixture, build, source)
            assert bool(got) == expected, f"build.rs {source!r}: {got}"
        build.unlink()

    # The current tree passes.
    findings = check_includes(REPO_ROOT)
    assert not findings, findings

    # Failing-first tests for docs-only-range and stamp-write / stamp-valid.
    with tempfile.TemporaryDirectory() as tmp:
        scratch = Path(tmp)
        range_repo = fresh(scratch, "range")
        base_sha = subprocess.run(
            ["git", "-C", str(range_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        (range_repo / "docs/a.md").write_text("docs only change\n")
        run(range_repo, "add", "docs/a.md")
        run(range_repo, "commit", "-q", "-m", "docs")
        docs_head = subprocess.run(
            ["git", "-C", str(range_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        ok_range, why_range = docs_only_range(range_repo, base_sha, docs_head)
        assert ok_range, f"docs-only range failed: {why_range}"

        # Mixed commit (docs + Rust) -> False.
        (range_repo / "crates/c/src/lib.rs").write_text("pub fn z() {}\n")
        run(range_repo, "add", "crates/c/src/lib.rs")
        run(range_repo, "commit", "-q", "-m", "rust")
        mixed_head = subprocess.run(
            ["git", "-C", str(range_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        ok_mixed, _ = docs_only_range(range_repo, base_sha, mixed_head)
        assert not ok_mixed, "mixed range unexpectedly passed docs_only_range"

        # Empty range / invalid ref -> False (fail-closed).
        assert not docs_only_range(range_repo, mixed_head, mixed_head)[0]
        assert not docs_only_range(range_repo, "0" * 40, mixed_head)[0]

        # Rename out of docs/ -> False.
        rename_repo = fresh(scratch, "rename")
        r_base = subprocess.run(
            ["git", "-C", str(rename_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        (rename_repo / "docs/a.md").rename(rename_repo / "crates/moved.md")
        run(rename_repo, "add", "-A")
        run(rename_repo, "commit", "-q", "-m", "rename out")
        r_head = subprocess.run(
            ["git", "-C", str(rename_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert not docs_only_range(rename_repo, r_base, r_head)[0]

        # Stamp lifecycle: edit -> stamp-write -> git add -> stamp-valid HITS;
        # poison attack & partial staging MISS; expired/MERGE_HEAD/env bypass MISS.
        stamp_repo = fresh(scratch, "stamp")
        (stamp_repo / "crates/c/src/lib.rs").write_text("pub fn a() {}\n")
        wrote, why_write = stamp_write(stamp_repo)
        assert wrote, f"working-tree stamp_write before git add failed: {why_write}"
        # Still unstaged -> stamp_valid MUST refuse.
        assert not stamp_valid(stamp_repo)[0], "unstaged edits matched stamp before git add"
        run(stamp_repo, "add", "crates/c/src/lib.rs")
        valid, why_valid = stamp_valid(stamp_repo)
        assert valid, f"edit -> stamp_write -> git add -> stamp_valid missed: {why_valid}"

        # Partial staging: edit A & B -> stamp_write -> add only A -> MUST miss.
        (stamp_repo / "crates/c/src/lib.rs").write_text("pub fn part_a() {}\n")
        (stamp_repo / "README.md").write_text("part b\n")
        assert stamp_write(stamp_repo)[0]
        run(stamp_repo, "add", "crates/c/src/lib.rs")
        assert not stamp_valid(stamp_repo)[0], "partial stage matched working-tree stamp"

        # Poisoning attack: stage A -> dirty B -> stamp_write -> checkout -- B -> commit A MUST miss!
        run(stamp_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "a")
        run(stamp_repo, "checkout", "--", "README.md")
        (stamp_repo / "crates/c/src/lib.rs").write_text("pub fn staged_a() {}\n")
        run(stamp_repo, "add", "crates/c/src/lib.rs")
        (stamp_repo / "README.md").write_text("dirty b\n")
        assert stamp_write(stamp_repo)[0]
        run(stamp_repo, "checkout", "--", "README.md")
        assert not stamp_valid(stamp_repo)[0], "poisoned stamp matched after reverting B"

        # Clean tree stamp hit + invalidation conditions.
        run(stamp_repo, "add", "crates/c/src/lib.rs")
        assert stamp_write(stamp_repo)[0]
        assert stamp_valid(stamp_repo)[0]
        (stamp_repo / "crates/c/src/lib.rs").write_text("pub fn unstaged() {}\n")
        assert not stamp_valid(stamp_repo)[0], "unstaged edit did not invalidate stamp"
        run(stamp_repo, "checkout", "--", "crates/c/src/lib.rs")
        assert stamp_valid(stamp_repo)[0]

        (stamp_repo / "untracked.txt").write_text("x\n")
        assert not stamp_valid(stamp_repo)[0], "untracked file did not invalidate stamp"
        (stamp_repo / "untracked.txt").unlink()
        assert stamp_valid(stamp_repo)[0]

        (stamp_repo / "crates/c/src/lib.rs").write_text("pub fn changed_stage() {}\n")
        run(stamp_repo, "add", "crates/c/src/lib.rs")
        assert not stamp_valid(stamp_repo)[0], "staged content change did not invalidate stamp"
        assert stamp_write(stamp_repo)[0]
        assert stamp_valid(stamp_repo)[0]

        # Expired timestamp (> 1800s).
        sp = stamp_path(stamp_repo)
        tree_sha = sp.read_text(encoding="utf-8").split("\t", 1)[0]
        sp.write_text(f"{tree_sha}\t1\n", encoding="utf-8")
        assert not stamp_valid(stamp_repo)[0], "expired stamp was accepted"
        assert stamp_write(stamp_repo)[0]

        # MERGE_HEAD invalidates both stamp_valid and stamp_write.
        s_head = subprocess.run(
            ["git", "-C", str(stamp_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        (stamp_repo / ".git/MERGE_HEAD").write_text(s_head + "\n")
        assert not stamp_valid(stamp_repo)[0], "MERGE_HEAD did not invalidate stamp"
        assert not stamp_write(stamp_repo)[0], "stamp_write succeeded during merge"
        (stamp_repo / ".git/MERGE_HEAD").unlink()
        assert stamp_write(stamp_repo)[0]

        # Env bypass.
        os.environ["LUSHTEXT_SKIP_PRECOMMIT_STAMP"] = "1"
        try:
            assert not stamp_valid(stamp_repo)[0], "env skip did not invalidate stamp"
        finally:
            os.environ.pop("LUSHTEXT_SKIP_PRECOMMIT_STAMP", None)

        # Worktree isolation: linked worktree gets its own stamp separate from main repo.
        wt_path = scratch / "wt-linked"
        run(stamp_repo, "worktree", "add", "-q", "-b", "wt-branch", str(wt_path))
        assert stamp_path(wt_path) != stamp_path(stamp_repo), "linked worktree shared stamp path"
        (wt_path / "crates/c/src/lib.rs").write_text("pub fn wt_only() {}\n")
        run(wt_path, "add", "crates/c/src/lib.rs")
        assert not stamp_valid(wt_path)[0], "linked worktree inherited main repo stamp"
        assert stamp_write(wt_path)[0]
        assert stamp_valid(wt_path)[0]
        run(stamp_repo, "worktree", "remove", "--force", str(wt_path))

        res = subprocess.run(
            [sys.executable, str(Path(__file__).resolve()), "stamp-valid"],
            cwd=stamp_repo,
            capture_output=True,
        )
        assert res.returncode == 0, f"CLI stamp-valid failed: {res.stderr.decode()}"

        # gtk-lush scope classification (fail-closed on missing/invalid refs).
        assert gtk_lush_changed_range(stamp_repo, "missing-ref", "HEAD")[0]
        assert not gtk_lush_changed_worktree(stamp_repo, None)[0]
        (stamp_repo / "crates/lushtext-ui/src").mkdir(parents=True, exist_ok=True)
        (stamp_repo / "crates/lushtext-ui/src/u.rs").write_text("pub fn u() {}\n")
        run(stamp_repo, "add", "crates/lushtext-ui/src/u.rs")
        run(stamp_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "ui-only")
        head_after_ui = subprocess.run(
            ["git", "-C", str(stamp_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert not gtk_lush_changed_range(stamp_repo, f"{head_after_ui}~1", head_after_ui)[0]
        (stamp_repo / "crates/gtk-lush/widgets/src").mkdir(parents=True, exist_ok=True)
        (stamp_repo / "crates/gtk-lush/widgets/src/w.rs").write_text("pub fn w() {}\n")
        assert gtk_lush_changed_worktree(stamp_repo, f"{head_after_ui}~1")[0]
        run(stamp_repo, "add", "crates/gtk-lush/widgets/src/w.rs")
        run(stamp_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "gtk-lush")
        head_after_gl = subprocess.run(
            ["git", "-C", str(stamp_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert gtk_lush_changed_range(stamp_repo, head_after_ui, head_after_gl)[0]
        assert not axioms_changed_range(stamp_repo, head_after_ui, head_after_gl)[0]

        # gtk-axiom-ledger.md is excluded from docs-only and sets axioms_changed (not gtk_lush_changed).
        ledger_rel = Path(AXIOM_LEDGER_PATH)
        (stamp_repo / ledger_rel).parent.mkdir(parents=True, exist_ok=True)
        (stamp_repo / ledger_rel).write_text("| A1 | x |\n")
        run(stamp_repo, "add", str(ledger_rel))
        assert not docs_only(stamp_repo)[0], "gtk-axiom-ledger.md must not be docs-only"
        run(stamp_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "ledger")
        head_after_ledger = subprocess.run(
            ["git", "-C", str(stamp_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert not docs_only_range(stamp_repo, head_after_gl, head_after_ledger)[0]
        assert axioms_changed_range(stamp_repo, head_after_gl, head_after_ledger)[0]
        assert not gtk_lush_changed_range(stamp_repo, head_after_gl, head_after_ledger)[0]

        # crates/gtk-axioms/ sets axioms_changed without triggering family-only gtk_lush_changed.
        (stamp_repo / "crates/gtk-axioms/src").mkdir(parents=True, exist_ok=True)
        (stamp_repo / "crates/gtk-axioms/src/lib.rs").write_text("pub fn a() {}\n")
        assert axioms_changed_worktree(stamp_repo, head_after_ledger)[0]
        assert not gtk_lush_changed_worktree(stamp_repo, head_after_ledger)[0]
        run(stamp_repo, "add", "crates/gtk-axioms/src/lib.rs")
        run(stamp_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "axioms")
        head_after_ax = subprocess.run(
            ["git", "-C", str(stamp_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert axioms_changed_range(stamp_repo, head_after_ledger, head_after_ax)[0]
        assert not gtk_lush_changed_range(stamp_repo, head_after_ledger, head_after_ax)[0]

        # proof-harness affects both gtk_lush_changed and axioms_changed, but NOT stock_fixtures_changed.
        (stamp_repo / "crates/gtk-lush/proof-harness/src").mkdir(parents=True, exist_ok=True)
        (stamp_repo / "crates/gtk-lush/proof-harness/src/lib.rs").write_text("pub fn h() {}\n")
        assert axioms_changed_worktree(stamp_repo, head_after_ax)[0]
        assert gtk_lush_changed_worktree(stamp_repo, head_after_ax)[0]
        assert not stock_fixtures_changed_worktree(stamp_repo, head_after_ax)[0]
        assert not stock_fixtures_changed_range(stamp_repo, head_after_ui, head_after_gl)[0]
        assert stock_fixtures_changed_range(stamp_repo, "missing-ref", "HEAD")[0]

        # settle and stock-settle trigger stock_fixtures_changed in both worktree and range.
        (stamp_repo / "crates/gtk-lush/settle/src").mkdir(parents=True, exist_ok=True)
        (stamp_repo / "crates/gtk-lush/settle/src/lib.rs").write_text("pub fn s() {}\n")
        assert stock_fixtures_changed_worktree(stamp_repo, head_after_ax)[0]
        run(stamp_repo, "add", "crates/gtk-lush/settle/src/lib.rs")
        run(stamp_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "settle")
        head_after_settle = subprocess.run(
            ["git", "-C", str(stamp_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert stock_fixtures_changed_range(stamp_repo, head_after_ax, head_after_settle)[0]

        (stamp_repo / "fixtures/gtk-lush-adoption/stock-settle/src").mkdir(parents=True, exist_ok=True)
        (stamp_repo / "fixtures/gtk-lush-adoption/stock-settle/src/main.rs").write_text("fn main() {}\n")
        assert stock_fixtures_changed_worktree(stamp_repo, head_after_settle)[0]
        run(stamp_repo, "add", "fixtures/gtk-lush-adoption/stock-settle/src/main.rs")
        run(stamp_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "stock-settle")
        head_after_stock = subprocess.run(
            ["git", "-C", str(stamp_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert stock_fixtures_changed_range(stamp_repo, head_after_settle, head_after_stock)[0]

        # Failing-first tests for 3-tier verify-scope, tooling-only, and check-includes invariants.
        scope_repo = fresh(scratch, "scope-tier")
        head_0 = subprocess.run(
            ["git", "-C", str(scope_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        (scope_repo / "docs/a.md").write_text("docs step\n")
        assert verify_scope_worktree(scope_repo, head_0)[0] == "docs-only"
        run(scope_repo, "add", "docs/a.md")
        assert verify_scope_range(scope_repo, head_0, "HEAD")[0] == "full"  # empty range fail-closes
        run(scope_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "docs")
        head_docs = subprocess.run(
            ["git", "-C", str(scope_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert verify_scope_range(scope_repo, head_0, head_docs)[0] == "docs-only"

        (scope_repo / "scripts").mkdir(exist_ok=True)
        (scope_repo / "scripts/proof-strength.py").write_text("#!/usr/bin/env python3\n")
        run(scope_repo, "add", "scripts/proof-strength.py")
        assert tooling_only(scope_repo)[0] is True
        assert verify_scope_worktree(scope_repo, head_0)[0] == "tooling-only"
        run(scope_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "tooling")
        head_tool = subprocess.run(
            ["git", "-C", str(scope_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        assert verify_scope_range(scope_repo, head_docs, head_tool)[0] == "tooling-only"
        assert verify_scope_range(scope_repo, head_0, head_tool)[0] == "tooling-only"

        # Unlisted script or CI/runner paths ALWAYS fail closed to full.
        for unlisted in (
            "scripts/kani-shards.py",
            "scripts/precommit-scope.py",
            "scripts/tooling-pins.toml",
            "invowkfile.cue",
            ".github/workflows/ci.yml",
            "scripts/unknown-new.py",
        ):
            target = scope_repo / unlisted
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("# full\n")
            assert verify_scope_worktree(scope_repo, head_0)[0] == "full", unlisted
            target.unlink()

        # MERGE_HEAD and missing refs fail closed to full / False.
        (scope_repo / "scripts/proof-strength.py").write_text("# updated\n")
        run(scope_repo, "add", "scripts/proof-strength.py")
        (scope_repo / ".git/MERGE_HEAD").write_text(head_tool + "\n")
        assert tooling_only(scope_repo)[0] is False
        assert verify_scope_worktree(scope_repo, head_0)[0] == "full"
        (scope_repo / ".git/MERGE_HEAD").unlink()
        assert verify_scope_range(scope_repo, "missing-ref", head_tool)[0] == "full"

        # CLI outputs and exit codes.
        scope_cmd = [sys.executable, str(Path(__file__).resolve()), "verify-scope-range", head_0, head_tool]
        res = subprocess.run(scope_cmd, cwd=scope_repo, capture_output=True, text=True, check=True)
        assert res.stdout.strip() == "tooling-only", res.stdout

        # check-includes invariants against synthetic Rust + Invowk/check-policy.sh fixtures.
        assert not is_gtk_lush_path("scripts/check-gtk-lush-policy.py")
        assert not is_gtk_lush_path("scripts/check-gtk-lush-adoption.py")
        tool_src = fixture / "crates/c/manifest_ref.rs"
        manifest_case = 'fn p() -> std::path::PathBuf { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/proof-strength.py") }\n'
        assert include_findings(fixture, tool_src, manifest_case), "CARGO_MANIFEST_DIR reference to tooling-only must fail"

        bad_invowk = scratch / "bad_invowkfile.cue"
        bad_invowk.write_text('cmds: [{name: "check policy"}]\n')
        bad_cp = scratch / "bad_check_policy.sh"
        bad_cp.write_text(
            "run_one() {\n    case \"$name\" in\n        foo)\n            echo none\n            ;;\n        orphan-case)\n            echo orphan\n            ;;\n    esac\n}\n"
            "case \"$mode\" in\n    repo)\n        run_parallel_suite \\\n            foo\n        ;;\n"
            "    self-tests)\n        run_suite \\\n            bar\n        ;;\n"
            "    scripts)\n        run_suite \\\n            baz\n        ;;\nesac\n"
        )
        cp_findings = _invowk_policy_findings(bad_invowk, bad_cp)
        assert any("check-policy.sh scripts) is missing full check(s): bar, foo" in msg for msg in cp_findings), cp_findings
        assert any("check-policy.sh repo)/self-tests) is missing scripts check(s): baz" in msg for msg in cp_findings), cp_findings
        assert any("check-policy.sh run_one() has orphan check(s): orphan-case" in msg for msg in cp_findings), cp_findings
        assert any("is not exercised by check-policy.sh scripts)" in msg for msg in cp_findings), cp_findings
        assert any("invowkfile.cue is missing" in msg for msg in cp_findings), cp_findings
        missing_findings = _invowk_policy_findings(scratch / "missing.cue", bad_cp)
        assert any("missing missing.cue" in msg for msg in missing_findings), missing_findings

        # Option E & Option A classifier tests: executables excluded from docs-only, workflows -> tooling-only,
        # skill scripts -> full, and self-tests-needed-worktree canonical triggers fail closed.
        for wf_path in (".claude/workflows/programme-change.js", ".claude/workflows/programme-change.test.mjs", ".agents/skills/skill-policy.toml"):
            assert not allowlisted(wf_path), wf_path
            assert tooling_allowlisted(wf_path), wf_path
        for full_path in (
            ".agents/skills/gtk-agentic-debugging/scripts/atspi-click-button.py",
            ".agents/skills/publish-release/scripts/collect-release-context.sh",
            ".agents/skills/publish-release/scripts/validate-release-notes.py",
            "docs/helper.py",
            "openspec/check.sh",
            ".agents/custom.js",
            ".claude/helper.mjs",
            "formal/models/README.md",
            "formal/models/Cargo.toml",
            "formal/models/stateright-journal/src/lib.rs",
        ):
            assert not allowlisted(full_path), full_path
            assert not tooling_allowlisted(full_path), full_path
        assert not _zero_rs_allowlist_findings(fixture)

        st_repo = fresh(scratch, "self-tests-trigger")
        st_base = subprocess.run(
            ["git", "-C", str(st_repo), "rev-parse", "HEAD"],
            capture_output=True, text=True, check=True,
        ).stdout.strip()
        (st_repo / "crates/c/src/pure.rs").write_text("pub fn pure() {}\n")
        needed, why_st = self_tests_needed_worktree(st_repo, st_base)
        assert not needed, f"pure Rust diff unexpectedly needed self-tests: {why_st}"
        run(st_repo, "add", "crates/c/src/pure.rs")
        run(st_repo, "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "rust")
        assert not self_tests_needed_worktree(st_repo, st_base)[0]

        for trig in (
            "scripts/check-policy.sh",
            "scripts/formal-models.sh",
            ".githooks/pre-commit",
            ".github/workflows/ci.yml",
            ".github/workflows/formal-concurrency.yml",
            ".agents/skills/publish-release/scripts/validate-release-notes.py",
            ".claude/workflows/programme-change.js",
            "build-aux/meson.build",
            "invowkfile.cue",
            "rust-toolchain.toml",
            "ruff.toml",
            "ty.toml",
            "sonar-project.properties",
        ):
            tpath = st_repo / trig
            tpath.parent.mkdir(parents=True, exist_ok=True)
            tpath.write_text("# trigger\n")
            assert self_tests_needed_worktree(st_repo, st_base)[0], f"trigger {trig} failed to request self-tests"
            tpath.unlink()

        os.environ["LUSHTEXT_FORCE_SELF_TESTS"] = "1"
        try:
            assert self_tests_needed_worktree(st_repo, st_base)[0]
        finally:
            os.environ.pop("LUSHTEXT_FORCE_SELF_TESTS", None)
        os.environ["VERIFY_FORCE_FULL"] = "1"
        try:
            assert self_tests_needed_worktree(st_repo, st_base)[0]
        finally:
            os.environ.pop("VERIFY_FORCE_FULL", None)
        assert self_tests_needed_worktree(st_repo, "missing-ref")[0]

        bad_smoke = scratch / "bad_smoke"
        (bad_smoke / "scripts").mkdir(parents=True)
        (bad_smoke / "scripts/accessibility_source_fingerprint.py").write_text(
            "def is_relevant(rel: str) -> bool:\n    return rel == 'scripts/proof-strength.py'\n"
        )
        (bad_smoke / "crates/cargo-gtk-proof/src").mkdir(parents=True)
        (bad_smoke / "crates/cargo-gtk-proof/src/policy.rs").write_text(
            'const VISUAL_SENSITIVE_EXACT: &[&str] = &["scripts/gate-trees.sh"];\n'
            'const WORKSPACE_TREE_ROW_ANCHOR_EXACT: &[&str] = &[];\n'
            'const FIRST_FRAME_SHELL_EXACT: &[&str] = &[];\n'
            'const VISUAL_SENSITIVE_PREFIXES: &[&str] = &[];\n'
            'const VISUAL_SENSITIVE_SUFFIXES: &[&str] = &[];\n'
            'const WORKSPACE_TREE_SLICE_BIN_PREFIX: &str = "a/";\n'
            'const WORKSPACE_TREE_REVEAL_SCENARIO_PREFIX: &str = "b/";\n'
            'const WINDOW_COMPOSITION_ROLE_HOME_PREFIX: &str = "c/";\n'
            'const CLIP_BIN_PREFIX: &str = "d/";\n'
            'const FIRST_FRAME_SHELL_SCENARIO_PREFIX: &str = "e/";\n'
        )
        overlap_findings = _smoke_overlap_findings(bad_smoke)
        assert any("scripts/proof-strength.py" in msg for msg in overlap_findings), overlap_findings
        assert any("scripts/gate-trees.sh" in msg for msg in overlap_findings), overlap_findings
        (bad_smoke / "crates/cargo-gtk-proof/src/policy.rs").write_text("// broken\n")
        assert _smoke_overlap_findings(bad_smoke), "missing policy.rs constants must fail closed"

    print("precommit-scope self-test: ok")


def main(argv: list[str]) -> int:
    if argv == ["--self-test"]:
        self_test()
        return 0
    if argv == ["docs-only"]:
        ok, why = docs_only(Path.cwd())
        print(f"precommit-scope: {'docs-only' if ok else 'full gate'}: {why}", file=sys.stderr)
        return 0 if ok else 1
    if len(argv) == 3 and argv[0] == "docs-only-range":
        ok, why = docs_only_range(Path.cwd(), argv[1], argv[2])
        print(f"precommit-scope: {'docs-only' if ok else 'full gate'}: {why}", file=sys.stderr)
        return 0 if ok else 1
    if argv == ["tooling-only"]:
        ok, why = tooling_only(Path.cwd())
        print(f"precommit-scope: {'tooling-only' if ok else 'full gate'}: {why}", file=sys.stderr)
        return 0 if ok else 1
    if len(argv) == 3 and argv[0] == "verify-scope-range":
        scope, why = verify_scope_range(Path.cwd(), argv[1], argv[2])
        print(f"precommit-scope: {scope}: {why}", file=sys.stderr)
        print(scope)
        return 0
    if argv and argv[0] == "verify-scope-worktree" and len(argv) in (1, 2):
        base = argv[1] if len(argv) == 2 and argv[1] else None
        scope, why = verify_scope_worktree(Path.cwd(), base)
        print(f"precommit-scope: {scope}: {why}", file=sys.stderr)
        print(scope)
        return 0
    if argv and argv[0] == "self-tests-needed-worktree" and len(argv) in (1, 2):
        base = argv[1] if len(argv) == 2 and argv[1] else "origin/main"
        needed, why = self_tests_needed_worktree(Path.cwd(), base)
        print(f"precommit-scope: self-tests {'needed' if needed else 'skipped'}: {why}", file=sys.stderr)
        return 0 if needed else 1
    if len(argv) == 3 and argv[0] == "gtk-lush-changed-range":
        changed, why = gtk_lush_changed_range(Path.cwd(), argv[1], argv[2])
        print(f"precommit-scope: gtk-lush {'changed' if changed else 'unchanged'}: {why}", file=sys.stderr)
        return 0 if changed else 1
    if argv and argv[0] == "gtk-lush-changed-worktree" and len(argv) in (1, 2):
        base = argv[1] if len(argv) == 2 and argv[1] else None
        changed, why = gtk_lush_changed_worktree(Path.cwd(), base)
        print(f"precommit-scope: gtk-lush {'changed' if changed else 'unchanged'}: {why}", file=sys.stderr)
        return 0 if changed else 1
    if len(argv) == 3 and argv[0] == "axioms-changed-range":
        changed, why = axioms_changed_range(Path.cwd(), argv[1], argv[2])
        print(f"precommit-scope: axioms {'changed' if changed else 'unchanged'}: {why}", file=sys.stderr)
        return 0 if changed else 1
    if argv and argv[0] == "axioms-changed-worktree" and len(argv) in (1, 2):
        base = argv[1] if len(argv) == 2 and argv[1] else None
        changed, why = axioms_changed_worktree(Path.cwd(), base)
        print(f"precommit-scope: axioms {'changed' if changed else 'unchanged'}: {why}", file=sys.stderr)
        return 0 if changed else 1
    if len(argv) == 3 and argv[0] == "stock-fixtures-changed-range":
        changed, why = stock_fixtures_changed_range(Path.cwd(), argv[1], argv[2])
        print(f"precommit-scope: stock-fixtures {'changed' if changed else 'unchanged'}: {why}", file=sys.stderr)
        return 0 if changed else 1
    if argv and argv[0] == "stock-fixtures-changed-worktree" and len(argv) in (1, 2):
        base = argv[1] if len(argv) == 2 and argv[1] else None
        changed, why = stock_fixtures_changed_worktree(Path.cwd(), base)
        print(f"precommit-scope: stock-fixtures {'changed' if changed else 'unchanged'}: {why}", file=sys.stderr)
        return 0 if changed else 1
    if argv == ["stamp-write"]:
        ok, why = stamp_write(Path.cwd())
        print(f"precommit-scope: {why}", file=sys.stderr)
        return 0
    if argv == ["stamp-valid"]:
        ok, why = stamp_valid(Path.cwd())
        print(f"precommit-scope: {'stamp hit' if ok else 'stamp miss'}: {why}", file=sys.stderr)
        return 0 if ok else 1
    if argv == ["check-includes"]:
        findings = check_includes(REPO_ROOT)
        for finding in findings:
            print(f"precommit-scope: {finding}", file=sys.stderr)
        if findings:
            print(
                "precommit-scope: a documentation path is a Rust build input, so docs-only commits could change "
                "what Clippy reports; move the file out of the allowlist or narrow the allowlist in "
                "scripts/precommit-scope.py and .githooks/pre-commit",
                file=sys.stderr,
            )
            return 1
        print(f"precommit-scope: no Rust build input is on the documentation allowlist ({len(rust_sources(REPO_ROOT))} sources)")
        return 0
    print(__doc__.split("\n\n")[1], file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
