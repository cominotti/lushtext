#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later

"""Thin fail-closed shim delegating visual proof policy to `cargo-gtk-proof`."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
from collections.abc import Iterable
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[1]
PRECOMMIT_RUST_SELF_TEST_TRIGGERS = frozenset(
    {
        "crates/cargo-gtk-proof/src/policy.rs",
        "scripts/check-visual-proof-policy.py",
    }
)


def _find_repo_root() -> Path:
    """Locate the repository root even when this module is loaded from a temp copy."""
    script_root = Path(__file__).resolve().parents[1]
    if (script_root / "crates/cargo-gtk-proof/Cargo.toml").is_file():
        return script_root
    cwd = Path.cwd().resolve()
    for candidate in (cwd, *cwd.parents):
        if (candidate / "crates/cargo-gtk-proof/Cargo.toml").is_file():
            return candidate
    raise RuntimeError("cannot locate repository root containing crates/cargo-gtk-proof/Cargo.toml")


def _cached_proof_binary(repo_root: Path) -> Path | None:
    target_env = os.environ.get("CARGO_TARGET_DIR")
    if target_env:
        raw_target = Path(target_env)
        target_dir = (raw_target if raw_target.is_absolute() else (repo_root / raw_target)).resolve()
    else:
        target_dir = (repo_root / "target").resolve()
    binary = target_dir / "debug" / "cargo-gtk-proof"
    if not binary.is_file() or not os.access(binary, os.X_OK):
        return None
    bin_mtime = binary.stat().st_mtime_ns
    inputs = [
        repo_root / "Cargo.toml",
        repo_root / "Cargo.lock",
        repo_root / "crates/cargo-gtk-proof/Cargo.toml",
        repo_root / "crates/gtk-lush/proof-spine/Cargo.toml",
        repo_root / "crates/gtk-lush/proof-harness/Cargo.toml",
    ]
    schemas_dir = repo_root / "crates/cargo-gtk-proof/schemas"
    if schemas_dir.is_dir():
        inputs.extend(schemas_dir.glob("*.schema.json"))
    for src_dir in (
        repo_root / "crates/cargo-gtk-proof/src",
        repo_root / "crates/gtk-lush/proof-spine/src",
        repo_root / "crates/gtk-lush/proof-harness/src",
    ):
        if src_dir.is_dir():
            inputs.extend(src_dir.rglob("*.rs"))
    newest_input = max((p.stat().st_mtime_ns for p in inputs if p.is_file()), default=0)
    return binary if bin_mtime > newest_input else None


def _proof_command(repo_root: Path) -> list[str]:
    cached = _cached_proof_binary(repo_root)
    if cached is not None:
        return [str(cached)]
    return ["cargo", "run", "-q", "-p", "cargo-gtk-proof", "--"]


def _run_policy(args: list[str], repo_root: Path | None = None) -> tuple[int, str, str]:
    root = _find_repo_root() if repo_root is None else repo_root
    cmd = [*_proof_command(root), "policy", *args]
    try:
        proc = subprocess.run(cmd, cwd=root, capture_output=True, text=True, check=False)
    except OSError as exc:
        return 2, "", f"missing Rust proof tooling: {exc}"
    return proc.returncode, proc.stdout, proc.stderr


def _extract_envelope_detail(stdout: str) -> str | None:
    text = stdout.strip()
    if not text:
        return None
    try:
        payload = json.loads(text)
    except json.JSONDecodeError:
        return None
    if isinstance(payload, dict) and isinstance(payload.get("detail"), str):
        return payload["detail"]
    return None


def _normalize_argv(argv: list[str]) -> list[str]:
    normalized: list[str] = []
    for arg in argv:
        if arg.startswith(("--artifact-dir=", "--base-ref=", "--repo-root=")):
            flag, value = arg.split("=", 1)
            normalized.extend((flag, value))
        else:
            normalized.append(arg)
    return normalized


def _translate_query_required_exit(rc: int) -> tuple[int, str]:
    # Only an explicit Rust exit 1 ("not-required") skips visual-geometry-smoke;
    # exit 0 and every error code fail closed to exit 0 ("required") for Makefile.
    if rc == 1:
        return 1, "not-required"
    return 0, "required"


def _run_git_raw(args: list[str], repo_root: Path) -> tuple[bytes, str | None]:
    env = dict(os.environ)
    for var in (
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
    ):
        env.pop(var, None)
    if repo_root.resolve() != REPO_ROOT.resolve():
        env.pop("GIT_INDEX_FILE", None)
    git_cmd = ["git", "-c", f"safe.directory={repo_root}"]
    resolved_root = repo_root.resolve()
    if str(resolved_root) != str(repo_root):
        git_cmd.extend(["-c", f"safe.directory={resolved_root}"])
    git_cmd.extend(args)
    result = subprocess.run(
        git_cmd,
        cwd=repo_root,
        env=env,
        check=False,
        capture_output=True,
    )
    if result.returncode != 0:
        detail = result.stderr.decode("utf-8", errors="replace").strip() or f"exit {result.returncode}"
        return b"", f"git {args!r} failed: {detail}"
    return result.stdout, None


def _run_git_lines(args: list[str], repo_root: Path) -> tuple[list[str], str | None]:
    raw, error = _run_git_raw(args, repo_root)
    if error:
        return [], error
    text = raw.decode("utf-8", errors="replace")
    return [line.rstrip() for line in text.splitlines() if line.strip()], None


def _status_changed_files(repo_root: Path) -> list[str]:
    if not (repo_root / ".git").exists():
        return []
    raw, error = _run_git_raw(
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
        if (status_x in ("R", "C") or status_y in ("R", "C")) and index < len(entries):
            orig = entries[index].decode("utf-8", errors="replace")
            index += 1
            if orig:
                files.append(orig)
    return sorted(set(files))


def _base_ref_changed_files(base_ref: str, repo_root: Path) -> list[str]:
    _, verify_err = _run_git_lines(
        ["rev-parse", "--verify", "--quiet", f"{base_ref}^{{commit}}"], repo_root
    )
    if verify_err:
        raise RuntimeError(f"base ref '{base_ref}' could not be resolved")
    _, mb_err = _run_git_lines(["merge-base", base_ref, "HEAD"], repo_root)
    diff_range = [f"{base_ref}...HEAD"] if mb_err is None else [base_ref, "HEAD"]
    files, diff_err = _run_git_lines(["diff", "--name-only", "--no-renames", *diff_range], repo_root)
    if diff_err:
        raise RuntimeError(diff_err)
    return sorted(set(files))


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
        working = set(_status_changed_files(repo_root))
        committed = set(_base_ref_changed_files(base_ref, repo_root))
        changed = sorted(working | committed)
    except Exception as exc:
        return False, f"git query failed ({exc}); running Rust self-tests fail-closed"
    for path in changed:
        normalized = path.replace("\\", "/")
        if normalized in PRECOMMIT_RUST_SELF_TEST_TRIGGERS:
            return False, f"{normalized} changed"
    return True, f"neither policy.rs nor check-visual-proof-policy.py changed vs {base_ref}"


def any_visual_sensitive(paths: Iterable[str]) -> bool:
    """Delegate batched path sensitivity classification to `cargo-gtk-proof policy --check-paths`."""
    path_list = [path for path in paths if path]
    if not path_list:
        return False
    rc, stdout, stderr = _run_policy(["--check-paths", "--", *path_list])
    if rc == 0:
        return True
    if rc == 1:
        return False
    detail = _extract_envelope_detail(stdout) or stderr.strip() or stdout.strip() or f"exit {rc}"
    raise RuntimeError(f"cargo-gtk-proof policy --check-paths failed ({rc}): {detail}")


def is_visual_sensitive(path: str) -> bool:
    """Delegate path sensitivity classification to `cargo-gtk-proof policy --check-paths`."""
    return any_visual_sensitive((path,))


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
            os.environ["LUSHTEXT_PRECOMMIT"] = "1"
            assert not precommit_can_skip_rust_self_test(["--self-test"], repo)[0]

            base_sha = subprocess.run(
                ["git", "-C", str(repo), "rev-parse", "HEAD"],
                check=True,
                capture_output=True,
                text=True,
            ).stdout.strip()
            subprocess.run(["git", "-C", str(repo), "update-ref", "refs/remotes/origin/main", base_sha], check=True)

            (repo / "README.md").write_text("edited\n", encoding="utf-8")
            os.environ.pop("LUSHTEXT_PRECOMMIT", None)
            assert not precommit_can_skip_rust_self_test(["--self-test"], repo)[0]
            os.environ["LUSHTEXT_PRECOMMIT"] = "1"
            assert precommit_can_skip_rust_self_test(["--self-test"], repo)[0]

            (repo / "crates/cargo-gtk-proof/src/policy.rs").write_text("// changed\n", encoding="utf-8")
            assert not precommit_can_skip_rust_self_test(["--self-test"], repo)[0]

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


def _run_shim_self_tests() -> None:
    _self_test_precommit_rust_skip()
    assert not precommit_can_skip_rust_self_test(["--self-test", "--shim-only"], REPO_ROOT)[0]
    assert _translate_query_required_exit(1) == (1, "not-required")
    for code in (0, 2, 127):
        assert _translate_query_required_exit(code) == (0, "required")
    assert _find_repo_root().joinpath("crates/cargo-gtk-proof/Cargo.toml").is_file()


def run_self_tests() -> None:
    """Run shim self-tests and delegate Rust policy self-tests to `cargo-gtk-proof`."""
    _run_shim_self_tests()
    assert not any_visual_sensitive(())
    assert not any_visual_sensitive(["", ""])
    assert is_visual_sensitive("crates/lushtext-ui/src/ui/window/imp.rs")
    assert not is_visual_sensitive("docs/automation.md")
    assert not is_visual_sensitive("crates/lushtext/tests/widget/window.rs")
    assert any_visual_sensitive(
        ("docs/automation.md", "crates/lushtext-ui/src/ui/window/imp.rs")
    )
    assert not any_visual_sensitive(
        ("docs/automation.md", "crates/lushtext/tests/widget/window.rs")
    )
    rc, stdout, stderr = _run_policy(["--self-test"])
    if rc != 0:
        detail = _extract_envelope_detail(stdout) or stderr.strip() or stdout.strip() or f"exit {rc}"
        raise AssertionError(f"Rust visual proof policy self-tests failed: {detail}")


def _print_policy_result(rc: int, stdout: str, stderr: str) -> int:
    detail = _extract_envelope_detail(stdout)
    if detail:
        print(detail)
    elif stdout.strip():
        print(stdout.strip())
    if stderr.strip():
        print(stderr.strip(), file=sys.stderr)
    return rc


def main(argv: list[str] | None = None) -> int:
    raw_argv = sys.argv[1:] if argv is None else argv
    args = _normalize_argv(raw_argv)
    flag_args = args[: args.index("--")] if "--" in args else args

    if "--self-test" in flag_args:
        _run_shim_self_tests()
        print("PASS: visual proof policy self-tests (shim)")
        if "--shim-only" in flag_args:
            return 0
        skip_rust, skip_detail = precommit_can_skip_rust_self_test(raw_argv, _find_repo_root())
        if skip_rust:
            print(f"PASS: visual proof policy Rust self-tests skipped in pre-commit ({skip_detail})")
            return 0
        return _print_policy_result(*_run_policy(args))

    if "--query-required" in flag_args:
        rc, stdout, stderr = _run_policy(args)
        translated_rc, label = _translate_query_required_exit(rc)
        if rc not in (0, 1):
            detail = _extract_envelope_detail(stdout) or stderr.strip() or stdout.strip() or f"exit {rc}"
            print(f"visual proof policy query failed fail-closed ({rc}): {detail}", file=sys.stderr)
        print(label)
        return translated_rc

    return _print_policy_result(*_run_policy(args))


if __name__ == "__main__":
    raise SystemExit(main())
