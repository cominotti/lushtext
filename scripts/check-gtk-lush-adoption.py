#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Validate the bounded GTK Lush adoption evidence maintained for the internal
# platform and any future reopened publication track.

from __future__ import annotations

import argparse
import sys
import tempfile
import tomllib
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[1]
LAB_MEMBER = "crates/gtk-lush-adoption-lab"
EXPECTED_PACKAGES = {
    "gtk-lush-signals",
    "gtk-lush-settle",
    "gtk-lush-tasks",
    "gtk-lush-viewport",
    "gtk-lush-widgets",
    "gtk-lush-proof-harness",
    "gtk-lush-proof-spine",
}
LUSHTEXT_PACKAGES = {
    "lushtext",
    "lushtext-build-support",
    "lushtext-model",
    "lushtext-services",
    "lushtext-ui",
}
REQUIRED_MATRIX_FIELDS = (
    "package",
    "lab_workflow",
    "standalone_example",
    "stock_fixture_status",
    "tests_proof_evidence",
    "friction_status",
    "api_decision",
    "follow_up",
)
REQUIRED_EVIDENCE_FILES = (
    "docs/gtk-lush-adoption/README.md",
    "docs/gtk-lush-adoption/matrix.toml",
    "docs/gtk-lush-adoption/timed-stock-settle.md",
    "docs/gtk-lush-adoption/external-project-spike.md",
    "docs/gtk-lush-adoption/api-review.md",
    "docs/gtk-lush-adoption/review-notes.md",
    "docs/gtk-lush-adoption/archive-handoff.md",
)
REQUIRED_GITIGNORE_PATTERNS = (
    "/build/gtk-lush-adoption/",
    "/fixtures/gtk-lush-adoption/*/target/",
    "/.claude/worktrees/",
)
DISALLOWED_RESIDUE_PATHS = (
    "docs/gtk-lush-adoption/external-checkouts",
)


def run_checks(repo_root: Path = REPO_ROOT) -> list[str]:
    errors: list[str] = []
    root_manifest = load_toml(repo_root / "Cargo.toml", errors, repo_root=repo_root)
    matrix = load_toml(repo_root / "docs" / "gtk-lush-adoption" / "matrix.toml", errors, repo_root=repo_root)
    if isinstance(root_manifest, dict):
        check_workspace(root_manifest, errors, repo_root=repo_root)
    if isinstance(matrix, dict):
        check_matrix(matrix, errors, repo_root=repo_root)
    check_evidence_files(errors, repo_root=repo_root)
    check_stock_fixtures(matrix if isinstance(matrix, dict) else {}, errors, repo_root=repo_root)
    check_gitignore(errors, repo_root=repo_root)
    check_disallowed_residue(errors, repo_root=repo_root)
    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="run policy self-tests")
    args = parser.parse_args(argv)
    if args.self_test:
        run_self_tests()
        print("GTK Lush adoption policy self-test passed")
        return 0
    return report(run_checks(REPO_ROOT))


def check_workspace(
    root_manifest: dict[str, Any],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    workspace = root_manifest.get("workspace", {})
    members = set(workspace.get("members", []))
    if LAB_MEMBER not in members:
        errors.append(f"{LAB_MEMBER} must be listed in [workspace].members")

    lab_path = repo_root / LAB_MEMBER
    family_root = repo_root / "crates" / "gtk-lush"
    if path_is_relative_to(lab_path.resolve(strict=False), family_root.resolve(strict=False)):
        errors.append("adoption lab must not live under crates/gtk-lush/")

    lab_manifest = load_toml(lab_path / "Cargo.toml", errors, repo_root=repo_root)
    if not isinstance(lab_manifest, dict):
        return
    package = lab_manifest.get("package", {})
    if package.get("name") != "gtk-lush-adoption-lab":
        errors.append("adoption lab package name must be gtk-lush-adoption-lab")
    if package.get("publish") is not False:
        errors.append("adoption lab must set publish = false")
    rust_version = package.get("rust-version")
    if not (isinstance(rust_version, dict) and rust_version.get("workspace") is True):
        errors.append("adoption lab must inherit rust-version from the workspace")
    lints = lab_manifest.get("lints")
    if not (isinstance(lints, dict) and lints.get("workspace") is True):
        errors.append("adoption lab must opt into the workspace lints table")
    if (lab_path / "tests" / "axiom_probes.rs").exists():
        errors.append("adoption lab must not host tests/axiom_probes.rs (relocated to crates/gtk-axioms/)")
    check_no_lushtext_dependencies(lab_path, lab_manifest, errors, repo_root=repo_root)


def extract_example_paths(value: str) -> list[str]:
    return [
        token
        for segment in value.split(",")
        for token in segment.split()
        if token and token != "and"
    ]


def check_matrix(
    matrix: dict[str, Any],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    rows = matrix.get("crates", [])
    if not isinstance(rows, list):
        errors.append("matrix.toml must contain [[crates]] rows")
        return

    by_package: dict[str, dict[str, Any]] = {}
    repo_resolved = repo_root.resolve(strict=False)
    for index, row in enumerate(rows, start=1):
        if not isinstance(row, dict):
            errors.append(f"matrix row {index} is not a TOML table")
            continue
        package = row.get("package")
        if not isinstance(package, str):
            errors.append(f"matrix row {index} missing package")
            continue
        if package in by_package:
            errors.append(f"duplicate matrix row for {package}")
        by_package[package] = row
        for field in REQUIRED_MATRIX_FIELDS:
            value = row.get(field)
            if not isinstance(value, str) or not value.strip():
                errors.append(f"matrix row for {package} missing non-empty {field}")
                continue
            if field == "standalone_example":
                paths = extract_example_paths(value)
                if not paths:
                    errors.append(f"matrix row for {package} standalone_example lists no paths")
                for rel_path in paths:
                    candidate = (repo_root / rel_path).resolve(strict=False)
                    if Path(rel_path).is_absolute() or not path_is_relative_to(candidate, repo_resolved):
                        errors.append(
                            f"matrix row for {package} cites out-of-repo standalone_example path: {rel_path}"
                        )
                    elif rel_path.endswith(".rs") and not candidate.is_file():
                        errors.append(
                            f"matrix row for {package} cites nonexistent standalone_example path: {rel_path}"
                        )
                    elif not candidate.exists():
                        errors.append(
                            f"matrix row for {package} cites nonexistent standalone_example path: {rel_path}"
                        )

    missing = EXPECTED_PACKAGES - set(by_package)
    extra = set(by_package) - EXPECTED_PACKAGES
    for package in sorted(missing):
        errors.append(f"matrix missing functional crate {package}")
    for package in sorted(extra):
        errors.append(f"matrix contains unexpected GTK Lush package {package}")


def check_evidence_files(errors: list[str], repo_root: Path = REPO_ROOT) -> None:
    for relative_path in REQUIRED_EVIDENCE_FILES:
        path = repo_root / relative_path
        if not path.is_file():
            errors.append(f"missing adoption evidence file: {relative_path}")
        elif not path.read_text(encoding="utf-8").strip():
            errors.append(f"adoption evidence file is empty: {relative_path}")


def check_stock_fixtures(
    matrix: dict[str, Any],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    fixture_paths = matrix.get("stock_fixtures", [])
    if not isinstance(fixture_paths, list) or not fixture_paths:
        errors.append("matrix.toml must list stock_fixtures")
        return

    repo_resolved = repo_root.resolve(strict=False)
    for relative_path in fixture_paths:
        if not isinstance(relative_path, str) or not relative_path.strip():
            errors.append("stock fixture entries must be non-empty strings")
            continue
        candidate = (repo_root / relative_path).resolve(strict=False)
        if Path(relative_path).is_absolute() or not path_is_relative_to(candidate, repo_resolved):
            errors.append(f"matrix stock_fixtures cites out-of-repo path: {relative_path}")
            continue
        if not candidate.is_dir():
            errors.append(f"matrix stock_fixtures directory does not exist: {relative_path}")
            continue
        manifest_path = candidate / "Cargo.toml"
        manifest = load_toml(manifest_path, errors, repo_root=repo_root)
        if not isinstance(manifest, dict):
            continue
        check_one_stock_fixture(candidate, manifest, errors, repo_root=repo_root)


def check_one_stock_fixture(
    fixture_root: Path,
    manifest: dict[str, Any],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    family_deps: list[tuple[str, str]] = []
    forbidden_deps: list[str] = []
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        dependencies = manifest.get(section, {})
        if not isinstance(dependencies, dict):
            continue
        for dependency, spec in dependencies.items():
            package_name = dependency
            dependency_path = ""
            if isinstance(spec, dict):
                package_name = spec.get("package", dependency)
                dependency_path = spec.get("path", "")
            if package_name in LUSHTEXT_PACKAGES:
                forbidden_deps.append(package_name)
            if package_name.startswith("gtk-lush-"):
                family_deps.append((package_name, dependency_path))

    relative_fixture = _display_path(fixture_root, repo_root)
    if forbidden_deps:
        errors.append(
            f"{relative_fixture} must not depend on LushText crates: {sorted(forbidden_deps)}"
        )
    if len(family_deps) != 1:
        errors.append(
            f"{relative_fixture} must declare exactly one gtk-lush-* dependency; found {family_deps}"
        )
        return

    package_name, dependency_path = family_deps[0]
    if not dependency_path:
        errors.append(f"{relative_fixture} {package_name} dependency must use a path")
        return
    resolved = (fixture_root / dependency_path).resolve(strict=False)
    family_root = (repo_root / "crates" / "gtk-lush").resolve(strict=False)
    if not path_is_relative_to(resolved, family_root):
        errors.append(
            f"{relative_fixture} {package_name} dependency must point inside crates/gtk-lush/"
        )


def check_no_lushtext_dependencies(
    crate_root: Path,
    manifest: dict[str, Any],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    forbidden: list[str] = []
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        dependencies = manifest.get(section, {})
        if not isinstance(dependencies, dict):
            continue
        for dependency, spec in dependencies.items():
            package_name = dependency
            if isinstance(spec, dict):
                package_name = spec.get("package", dependency)
            if package_name in LUSHTEXT_PACKAGES or package_name == "gtk-lush-axioms":
                forbidden.append(package_name)
    if forbidden:
        relative = crate_root.relative_to(repo_root)
        errors.append(f"{relative} must not depend on forbidden crates: {sorted(forbidden)}")


def check_gitignore(errors: list[str], repo_root: Path = REPO_ROOT) -> None:
    gitignore = (repo_root / ".gitignore").read_text(encoding="utf-8")
    for pattern in REQUIRED_GITIGNORE_PATTERNS:
        if pattern not in gitignore:
            errors.append(f".gitignore missing adoption artifact pattern: {pattern}")


def check_disallowed_residue(errors: list[str], repo_root: Path = REPO_ROOT) -> None:
    for relative_path in DISALLOWED_RESIDUE_PATHS:
        if (repo_root / relative_path).exists():
            errors.append(
                f"temporary adoption residue must stay out of committed docs: {relative_path}"
            )


def _display_path(path: Path, repo_root: Path) -> str:
    try:
        return str(path.resolve(strict=False).relative_to(repo_root.resolve(strict=False)))
    except ValueError:
        return str(path)


def load_toml(path: Path, errors: list[str], repo_root: Path = REPO_ROOT) -> dict[str, Any] | None:
    display = _display_path(path, repo_root)
    try:
        return tomllib.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        errors.append(f"missing TOML file: {display}")
    except tomllib.TOMLDecodeError as exc:
        errors.append(f"invalid TOML {display}: {exc}")
    return None


def path_is_relative_to(path: Path, parent: Path) -> bool:
    try:
        path.relative_to(parent)
    except ValueError:
        return False
    return True


def report(errors: list[str]) -> int:
    if errors:
        print("GTK Lush adoption policy failed:", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1
    print("GTK Lush adoption policy passed")
    return 0


def _build_self_test_repo(root: Path) -> None:
    (root / "Cargo.toml").write_text(
        '[workspace]\nmembers = ["crates/gtk-lush-adoption-lab"]\n',
        encoding="utf-8",
    )
    (root / ".gitignore").write_text(
        "\n".join(REQUIRED_GITIGNORE_PATTERNS) + "\n",
        encoding="utf-8",
    )
    lab_dir = root / LAB_MEMBER
    lab_dir.mkdir(parents=True, exist_ok=True)
    (lab_dir / "Cargo.toml").write_text(
        '[package]\nname = "gtk-lush-adoption-lab"\nversion = "0.0.0"\n'
        'publish = false\nrust-version.workspace = true\n\n'
        '[lints]\nworkspace = true\n',
        encoding="utf-8",
    )
    fixture_dir = root / "fixtures" / "gtk-lush-adoption" / "stock-settle"
    fixture_dir.mkdir(parents=True, exist_ok=True)
    (fixture_dir / "Cargo.toml").write_text(
        '[package]\nname = "stock-settle"\nversion = "0.0.0"\n\n'
        '[dependencies]\ngtk-lush-settle = { path = "../../../crates/gtk-lush/settle" }\n',
        encoding="utf-8",
    )
    for rel in REQUIRED_EVIDENCE_FILES:
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("# ok\n", encoding="utf-8")

    rows: list[str] = ['stock_fixtures = ["fixtures/gtk-lush-adoption/stock-settle"]', ""]
    for pkg in sorted(EXPECTED_PACKAGES):
        member = pkg.removeprefix("gtk-lush-")
        ex_rel = f"crates/gtk-lush/{member}/examples/demo.rs"
        ex_path = root / ex_rel
        ex_path.parent.mkdir(parents=True, exist_ok=True)
        ex_path.write_text("// ok\n", encoding="utf-8")
        rows.extend(
            [
                "[[crates]]",
                f'package = "{pkg}"',
                'lab_workflow = "demo"',
                f'standalone_example = "{ex_rel}"',
                'stock_fixture_status = "none"',
                'tests_proof_evidence = "tests"',
                'friction_status = "none"',
                'api_decision = "keep"',
                'follow_up = "none"',
                "",
            ]
        )
    (root / "docs" / "gtk-lush-adoption" / "matrix.toml").write_text(
        "\n".join(rows),
        encoding="utf-8",
    )


def run_self_tests() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp) / "valid"
        root.mkdir()
        _build_self_test_repo(root)
        assert not run_checks(root), f"valid fixture failed: {run_checks(root)}"

        # Reject nonexistent standalone_example path.
        bad_ex = Path(tmp) / "bad_example"
        bad_ex.mkdir()
        _build_self_test_repo(bad_ex)
        matrix_path = bad_ex / "docs" / "gtk-lush-adoption" / "matrix.toml"
        matrix_path.write_text(
            matrix_path.read_text(encoding="utf-8").replace(
                "crates/gtk-lush/signals/examples/demo.rs",
                "crates/gtk-lush/signals/examples/missing.rs",
            ),
            encoding="utf-8",
        )
        ex_errors = run_checks(bad_ex)
        assert any("nonexistent standalone_example" in err for err in ex_errors), (
            f"expected nonexistent standalone_example error, got: {ex_errors}"
        )

        # Reject missing adoption-lab rust-version.workspace.
        bad_rv = Path(tmp) / "bad_rv"
        bad_rv.mkdir()
        _build_self_test_repo(bad_rv)
        lab_toml = bad_rv / LAB_MEMBER / "Cargo.toml"
        lab_toml.write_text(
            lab_toml.read_text(encoding="utf-8").replace("rust-version.workspace = true\n", ""),
            encoding="utf-8",
        )
        rv_errors = run_checks(bad_rv)
        assert any("rust-version" in err for err in rv_errors), (
            f"expected rust-version workspace error, got: {rv_errors}"
        )

        # Reject missing adoption-lab lints.workspace.
        bad_lints = Path(tmp) / "bad_lints"
        bad_lints.mkdir()
        _build_self_test_repo(bad_lints)
        lab_toml = bad_lints / LAB_MEMBER / "Cargo.toml"
        lab_toml.write_text(
            lab_toml.read_text(encoding="utf-8").replace("[lints]\nworkspace = true\n", ""),
            encoding="utf-8",
        )
        lint_errors = run_checks(bad_lints)
        assert any("lints" in err for err in lint_errors), (
            f"expected lints workspace error, got: {lint_errors}"
        )

        # Reject out-of-repo standalone_example path.
        out_ex = Path(tmp) / "out_example"
        out_ex.mkdir()
        _build_self_test_repo(out_ex)
        out_matrix = out_ex / "docs" / "gtk-lush-adoption" / "matrix.toml"
        out_matrix.write_text(
            out_matrix.read_text(encoding="utf-8").replace(
                "crates/gtk-lush/signals/examples/demo.rs",
                "../outside.rs",
            ),
            encoding="utf-8",
        )
        out_ex_errors = run_checks(out_ex)
        assert any("out-of-repo standalone_example" in err for err in out_ex_errors), (
            f"expected out-of-repo standalone_example error, got: {out_ex_errors}"
        )

        # Reject "and"-only standalone_example (yields no paths).
        and_ex = Path(tmp) / "and_example"
        and_ex.mkdir()
        _build_self_test_repo(and_ex)
        and_matrix = and_ex / "docs" / "gtk-lush-adoption" / "matrix.toml"
        and_matrix.write_text(
            and_matrix.read_text(encoding="utf-8").replace(
                "crates/gtk-lush/signals/examples/demo.rs",
                "and",
            ),
            encoding="utf-8",
        )
        and_ex_errors = run_checks(and_ex)
        assert any("lists no paths" in err for err in and_ex_errors), (
            f"expected empty standalone_example path list error, got: {and_ex_errors}"
        )

        # Reject nonexistent and out-of-repo stock_fixtures paths cleanly.
        missing_sf = Path(tmp) / "missing_sf"
        missing_sf.mkdir()
        _build_self_test_repo(missing_sf)
        sf_matrix = missing_sf / "docs" / "gtk-lush-adoption" / "matrix.toml"
        sf_matrix.write_text(
            sf_matrix.read_text(encoding="utf-8").replace(
                "fixtures/gtk-lush-adoption/stock-settle",
                "fixtures/gtk-lush-adoption/nonexistent",
            ),
            encoding="utf-8",
        )
        missing_sf_errors = run_checks(missing_sf)
        assert any("stock_fixtures directory does not exist" in err for err in missing_sf_errors), (
            f"expected nonexistent stock_fixtures error, got: {missing_sf_errors}"
        )

        out_sf = Path(tmp) / "out_sf"
        out_sf.mkdir()
        _build_self_test_repo(out_sf)
        out_sf_matrix = out_sf / "docs" / "gtk-lush-adoption" / "matrix.toml"
        out_sf_matrix.write_text(
            out_sf_matrix.read_text(encoding="utf-8").replace(
                'stock_fixtures = ["fixtures/gtk-lush-adoption/stock-settle"]',
                'stock_fixtures = ["../outside"]',
            ),
            encoding="utf-8",
        )
        out_sf_errors = run_checks(out_sf)
        assert any("out-of-repo path" in err for err in out_sf_errors), (
            f"expected out-of-repo stock_fixtures error, got: {out_sf_errors}"
        )


if __name__ == "__main__":
    raise SystemExit(main())
