#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Validate the GTK Lush family rails before any extracted API can drift away
# from the in-tree platform contract or toward accidental publication.

from __future__ import annotations

import argparse
import re
import sys
import tempfile
import tomllib
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[1]
FAMILY_ROOT = REPO_ROOT / "crates" / "gtk-lush"
CARGO_PROOF_TOOL_MEMBER = "crates/cargo-gtk-proof"
ADOPTION_LAB_TOOL_MEMBER = "crates/gtk-lush-adoption-lab"
GTK_AXIOMS_TOOL_MEMBER = "crates/gtk-axioms"
FORBIDDEN_INTERNAL_TOOL_DEPS = frozenset(
    {
        "workspace-hack",
        "cargo-gtk-proof",
        "gtk-lush-axioms",
    }
)
FORBIDDEN_INTERNAL_TOOL_PATHS = (
    "workspace-hack",
    CARGO_PROOF_TOOL_MEMBER,
    GTK_AXIOMS_TOOL_MEMBER,
)
EXPECTED_MEMBERS = {
    "proof-harness": "gtk-lush-proof-harness",
    "proof-spine": "gtk-lush-proof-spine",
    "signals": "gtk-lush-signals",
    "settle": "gtk-lush-settle",
    "tasks": "gtk-lush-tasks",
    "viewport": "gtk-lush-viewport",
    "widgets": "gtk-lush-widgets",
}
LUSHTEXT_CRATES = {
    "lushtext",
    "lushtext-build-support",
    "lushtext-model",
    "lushtext-services",
    "lushtext-ui",
}
REQUIRED_FILES = (
    "Cargo.toml",
    "README.md",
    "CHANGELOG.md",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "src/lib.rs",
)
SPDX_HEADER = "// SPDX-License-Identifier: MIT OR Apache-2.0"
PUBLIC_API_PATTERN = re.compile(
    r"(?m)^\s*pub\s+(?:use|extern\s+crate|mod|struct|enum|trait|fn|type|const|static|macro)\b"
)
MACRO_EXPORT_PATTERN = re.compile(r"(?m)^\s*#\s*\[\s*macro_export\s*\]")


def run_checks(repo_root: Path = REPO_ROOT) -> list[str]:
    errors: list[str] = []
    root_manifest = load_toml(repo_root / "Cargo.toml", errors, repo_root=repo_root)
    if not isinstance(root_manifest, dict):
        return errors

    workspace = root_manifest.get("workspace", {})
    workspace_members = set(workspace.get("members", []))
    workspace_deps = root_manifest.get("workspace", {}).get("dependencies", {})
    check_workspace_tools(workspace_members, workspace_deps, errors, repo_root=repo_root)

    family_root = repo_root / "crates" / "gtk-lush"
    members = family_members(errors, family_root=family_root)
    check_makefile_lists(members, errors, repo_root=repo_root)
    for member, package_name in members.items():
        crate_root = family_root / member
        relative_member = f"crates/gtk-lush/{member}"
        if not crate_root.is_dir():
            errors.append(f"missing GTK Lush crate directory: {relative_member}")
            continue

        if relative_member not in workspace_members:
            errors.append(f"{relative_member} is missing from [workspace].members")

        workspace_dep = workspace_deps.get(package_name)
        if not isinstance(workspace_dep, dict) or workspace_dep.get("path") != relative_member:
            errors.append(
                f"{package_name} must be listed in [workspace.dependencies] with path {relative_member}"
            )

        check_crate(crate_root, member, package_name, errors, repo_root=repo_root)

    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="run policy self-tests")
    args = parser.parse_args(argv)
    if args.self_test:
        run_self_tests()
        print("GTK Lush policy self-test passed.")
        return 0
    return report(run_checks(REPO_ROOT))


def check_workspace_tools(
    workspace_members: set[str],
    workspace_deps: dict[str, object],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    family_root = repo_root / "crates" / "gtk-lush"
    tools = (
        (CARGO_PROOF_TOOL_MEMBER, "cargo-gtk-proof", "cargo-gtk-proof", True, False),
        (ADOPTION_LAB_TOOL_MEMBER, "gtk-lush-adoption-lab", "adoption-lab", True, False),
        (GTK_AXIOMS_TOOL_MEMBER, "gtk-lush-axioms", "axioms", True, True),
    )
    for member_path, package_name, family_dirname, require_unpublished, require_workspace_dep in tools:
        if member_path not in workspace_members:
            errors.append(f"{member_path} is missing from [workspace].members")

        if require_workspace_dep:
            workspace_dep = workspace_deps.get(package_name)
            if not isinstance(workspace_dep, dict) or workspace_dep.get("path") != member_path:
                errors.append(
                    f"{package_name} must be listed in [workspace.dependencies] with path {member_path}"
                )

        misplaced_tool = family_root / family_dirname
        if misplaced_tool.exists():
            errors.append(
                f"{package_name} is a workspace tool and must not live under crates/gtk-lush/"
            )

        manifest = load_toml(repo_root / member_path / "Cargo.toml", errors, repo_root=repo_root)
        if not isinstance(manifest, dict):
            continue
        package = manifest.get("package", {})
        if package.get("name") != package_name:
            errors.append(f"{member_path}/Cargo.toml package.name must be '{package_name}'")
        if require_unpublished and package.get("publish") is not False:
            errors.append(f"{member_path}/Cargo.toml must set publish = false")
        rust_version = package.get("rust-version")
        if not (isinstance(rust_version, dict) and rust_version.get("workspace") is True):
            errors.append(f"{member_path}/Cargo.toml must inherit rust-version from the workspace")
        lints = manifest.get("lints")
        if not (isinstance(lints, dict) and lints.get("workspace") is True):
            errors.append(f"{member_path}/Cargo.toml must opt into the workspace lint table")


def _extract_makefile_var(makefile_text: str, var_name: str) -> str | None:
    lines = makefile_text.splitlines()
    prefix_re = re.compile(rf"^{re.escape(var_name)}\s*(?::=|\?=|=)(.*)$")
    idx = 0
    while idx < len(lines):
        match = prefix_re.match(lines[idx])
        if not match:
            idx += 1
            continue
        parts = [match.group(1)]
        while parts[-1].rstrip().endswith("\\") and idx + 1 < len(lines):
            parts[-1] = parts[-1].rstrip()[:-1].rstrip()
            idx += 1
            parts.append(lines[idx].strip())
        return " ".join(part.strip() for part in parts if part.strip())
    return None


def _parse_makefile_packages(raw: str, errors: list[str]) -> set[str]:
    tokens = raw.split()
    packages: list[str] = []
    idx = 0
    while idx < len(tokens):
        if tokens[idx] == "-p" and idx + 1 < len(tokens):
            packages.append(tokens[idx + 1])
            idx += 2
        else:
            errors.append(f"Makefile GTK_LUSH_PACKAGES contains unexpected token {tokens[idx]!r}")
            idx += 1
    if len(packages) != len(set(packages)):
        errors.append("Makefile GTK_LUSH_PACKAGES contains duplicate package entries")
    return set(packages)


def check_makefile_lists(
    members: dict[str, str],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    makefile_path = repo_root / "Makefile"
    if not makefile_path.is_file():
        errors.append("missing Makefile")
        return
    text = makefile_path.read_text(encoding="utf-8")
    expected_packages = set(members.values())
    expected_crates = {f"crates/gtk-lush/{member}" for member in members}

    raw_packages = _extract_makefile_var(text, "GTK_LUSH_PACKAGES")
    if raw_packages is None:
        errors.append("Makefile missing GTK_LUSH_PACKAGES definition")
    else:
        actual_packages = _parse_makefile_packages(raw_packages, errors)
        missing_pkgs = sorted(expected_packages - actual_packages)
        extra_pkgs = sorted(actual_packages - expected_packages)
        if missing_pkgs or extra_pkgs:
            errors.append(
                f"Makefile GTK_LUSH_PACKAGES out of sync with crates/gtk-lush/*: "
                f"missing={missing_pkgs}, extra={extra_pkgs}"
            )

    raw_crates = _extract_makefile_var(text, "GTK_LUSH_CRATES")
    if raw_crates is None:
        errors.append("Makefile missing GTK_LUSH_CRATES definition")
    else:
        crate_tokens = raw_crates.split()
        if len(crate_tokens) != len(set(crate_tokens)):
            errors.append("Makefile GTK_LUSH_CRATES contains duplicate path entries")
        actual_crates = set(crate_tokens)
        missing_crates = sorted(expected_crates - actual_crates)
        extra_crates = sorted(actual_crates - expected_crates)
        if missing_crates or extra_crates:
            errors.append(
                f"Makefile GTK_LUSH_CRATES out of sync with crates/gtk-lush/*: "
                f"missing={missing_crates}, extra={extra_crates}"
            )


def family_members(errors: list[str], family_root: Path = FAMILY_ROOT) -> dict[str, str]:
    discovered: dict[str, str] = {}
    if family_root.is_dir():
        for child in sorted(family_root.iterdir()):
            if child.is_dir() and (child / "Cargo.toml").is_file():
                discovered[child.name] = f"gtk-lush-{child.name}"

    for member, package_name in EXPECTED_MEMBERS.items():
        if member not in discovered:
            errors.append(f"missing GTK Lush crate directory: crates/gtk-lush/{member}")
            discovered[member] = package_name

    return discovered


def check_crate(
    crate_root: Path,
    member: str,
    package_name: str,
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    for required in REQUIRED_FILES:
        if not (crate_root / required).is_file():
            errors.append(f"{crate_root.relative_to(repo_root)} missing {required}")

    manifest = load_toml(crate_root / "Cargo.toml", errors, repo_root=repo_root)
    if not isinstance(manifest, dict):
        return

    package = manifest.get("package", {})
    if package.get("name") != package_name:
        errors.append(f"{crate_root / 'Cargo.toml'} package.name must be {package_name!r}")
    if package.get("version") != "0.0.0":
        errors.append(f"{package_name} must remain version 0.0.0 in the internal platform")
    if package.get("license") != "MIT OR Apache-2.0":
        errors.append(f"{package_name} license must be exactly 'MIT OR Apache-2.0'")
    rust_version = package.get("rust-version")
    if not (isinstance(rust_version, dict) and rust_version.get("workspace") is True):
        errors.append(f"{package_name} must inherit rust-version from the workspace")
    lints = manifest.get("lints")
    if not (isinstance(lints, dict) and lints.get("workspace") is True):
        errors.append(f"{package_name} must opt into the workspace lint table")

    check_dependency_direction(crate_root, package_name, manifest, errors, repo_root=repo_root)
    check_spdx_headers(crate_root, errors, repo_root=repo_root)
    readme_text = check_readme(crate_root, member, errors, repo_root=repo_root)
    check_lib_contract(crate_root, package_name, readme_text, errors)
    check_examples(crate_root, errors, repo_root=repo_root)


def check_dependency_direction(
    crate_root: Path,
    package_name: str,
    manifest: dict[str, Any],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    dependency_sections = (
        "dependencies",
        "build-dependencies",
        "dev-dependencies",
        "target",
    )
    for section in dependency_sections:
        values = manifest.get(section, {})
        if section == "target":
            for target_values in values.values():
                if isinstance(target_values, dict):
                    for target_section in ("dependencies", "build-dependencies", "dev-dependencies"):
                        target_deps = target_values.get(target_section, {})
                        if isinstance(target_deps, dict):
                            check_dependency_map(crate_root, package_name, target_deps, errors, repo_root=repo_root)
            continue
        if isinstance(values, dict):
            check_dependency_map(crate_root, package_name, values, errors, repo_root=repo_root)


def check_dependency_map(
    crate_root: Path,
    package_name: str,
    values: dict[str, Any],
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    for dependency, spec in values.items():
        check_dependency_name(crate_root, package_name, dependency, errors, repo_root=repo_root)
        if isinstance(spec, dict):
            package_alias = spec.get("package")
            if isinstance(package_alias, str):
                check_dependency_name(crate_root, package_name, package_alias, errors, repo_root=repo_root)

            dependency_path = spec.get("path")
            if isinstance(dependency_path, str):
                check_dependency_path(crate_root, package_name, dependency_path, errors, repo_root=repo_root)


def check_dependency_name(
    crate_root: Path,
    package_name: str,
    dependency: str,
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    if dependency in LUSHTEXT_CRATES:
        errors.append(
            f"{package_name} must not depend on LushText crate {dependency!r}: "
            f"{crate_root.relative_to(repo_root)}/Cargo.toml"
        )
    if dependency in FORBIDDEN_INTERNAL_TOOL_DEPS:
        errors.append(
            f"{package_name} must remain a family leaf crate and not depend on internal tool "
            f"{dependency!r}: {crate_root.relative_to(repo_root)}/Cargo.toml"
        )
    elif dependency.startswith("gtk-lush-"):
        errors.append(f"{package_name} must remain a leaf crate and not depend on {dependency!r}")


def check_dependency_path(
    crate_root: Path,
    package_name: str,
    dependency_path: str,
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    resolved_path = (crate_root / dependency_path).resolve(strict=False)
    crate_path = crate_root.resolve(strict=False)
    family_path = (repo_root / "crates" / "gtk-lush").resolve(strict=False)

    if path_is_relative_to(resolved_path, family_path) and resolved_path != crate_path:
        errors.append(
            f"{package_name} must remain a leaf crate and not path-depend on "
            f"{resolved_path.relative_to(repo_root)}"
        )

    for tool_rel in FORBIDDEN_INTERNAL_TOOL_PATHS:
        tool_path = (repo_root / tool_rel).resolve(strict=False)
        if path_is_relative_to(resolved_path, tool_path):
            errors.append(
                f"{package_name} must remain a family leaf crate and not path-depend on internal tool "
                f"{resolved_path.relative_to(repo_root)}"
            )

    for lushtext_crate in LUSHTEXT_CRATES:
        lushtext_path = (repo_root / "crates" / lushtext_crate).resolve(strict=False)
        if path_is_relative_to(resolved_path, lushtext_path):
            errors.append(
                f"{package_name} must not path-depend on LushText crate "
                f"{resolved_path.relative_to(repo_root)}"
            )


def path_is_relative_to(path: Path, parent: Path) -> bool:
    try:
        path.relative_to(parent)
    except ValueError:
        return False
    return True


def check_spdx_headers(
    crate_root: Path,
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    for subdir in ("src", "examples", "tests", "benches"):
        subpath = crate_root / subdir
        if not subpath.is_dir():
            continue
        for path in sorted(subpath.glob("**/*.rs")):
            lines = path.read_text(encoding="utf-8").splitlines()
            first_line = lines[0] if lines else ""
            if first_line != SPDX_HEADER:
                errors.append(f"{path.relative_to(repo_root)} missing SPDX header {SPDX_HEADER!r}")


def check_lib_contract(
    crate_root: Path,
    package_name: str,
    readme_text: str,
    errors: list[str],
) -> None:
    lib_path = crate_root / "src" / "lib.rs"
    if not lib_path.is_file():
        return

    text = lib_path.read_text(encoding="utf-8")
    if "//! " not in text:
        errors.append(f"{package_name} src/lib.rs must have crate-level docs")
    if "#![forbid(unsafe_code)]" not in text:
        errors.append(f"{package_name} src/lib.rs must forbid unsafe code")
    if "#![deny(missing_docs)]" not in text:
        errors.append(f"{package_name} src/lib.rs must deny missing docs")
    exposes_public_api = bool(PUBLIC_API_PATTERN.search(text) or MACRO_EXPORT_PATTERN.search(text))
    if exposes_public_api and not is_functional_in_tree_readme(readme_text):
        errors.append(f"{package_name} 0.0.0 placeholder must not expose public API items")


def check_readme(
    crate_root: Path,
    member: str,
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> str:
    readme_path = crate_root / "README.md"
    if not readme_path.is_file():
        return ""

    text = readme_path.read_text(encoding="utf-8")
    expected_name = f"gtk-lush-{member}"
    base_required_phrases = (
        expected_name,
        "0.0.0",
        "docs/next/gtk-lush.md",
    )
    for phrase in base_required_phrases:
        if phrase not in text:
            errors.append(f"{readme_path.relative_to(repo_root)} must mention {phrase!r}")
    if is_functional_in_tree_readme(text):
        for phrase in ("Internal Platform Status", "not a stable external dependency"):
            if phrase not in text:
                errors.append(f"{readme_path.relative_to(repo_root)} must mention {phrase!r}")
    else:
        for phrase in ("no public API", "Placeholder"):
            if phrase not in text:
                errors.append(f"{readme_path.relative_to(repo_root)} must mention {phrase!r}")

    return text


def is_functional_in_tree_readme(text: str) -> bool:
    return "Internal Platform Status" in text and "functional in-tree" in text


def check_examples(
    crate_root: Path,
    errors: list[str],
    repo_root: Path = REPO_ROOT,
) -> None:
    examples_dir = crate_root / "examples"
    if not examples_dir.is_dir():
        errors.append(f"{crate_root.relative_to(repo_root)} missing examples directory")
        return

    if not any(examples_dir.glob("*.rs")):
        errors.append(f"{examples_dir.relative_to(repo_root)} must contain at least one Rust example")


def load_toml(path: Path, errors: list[str], repo_root: Path = REPO_ROOT) -> dict[str, Any] | None:
    try:
        with path.open("rb") as file:
            return tomllib.load(file)
    except FileNotFoundError:
        errors.append(f"missing TOML file: {path.relative_to(repo_root)}")
    except tomllib.TOMLDecodeError as exc:
        errors.append(f"invalid TOML in {path.relative_to(repo_root)}: {exc}")
    return None


def report(errors: list[str]) -> int:
    if errors:
        print("GTK Lush policy check failed:", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    print("GTK Lush policy check passed.")
    return 0


def _build_self_test_repo(root: Path) -> None:
    members = [
        "crates/cargo-gtk-proof",
        "crates/gtk-axioms",
        "crates/gtk-lush-adoption-lab",
        "workspace-hack",
    ]
    workspace_deps: list[str] = ['gtk-lush-axioms = { path = "crates/gtk-axioms" }']
    makefile_pkgs: list[str] = []
    makefile_crates: list[str] = []
    for member, pkg in sorted(EXPECTED_MEMBERS.items()):
        rel = f"crates/gtk-lush/{member}"
        members.append(rel)
        workspace_deps.append(f'{pkg} = {{ path = "{rel}" }}')
        makefile_pkgs.append(f"-p {pkg}")
        makefile_crates.append(rel)

        crate_dir = root / rel
        (crate_dir / "src").mkdir(parents=True, exist_ok=True)
        (crate_dir / "examples").mkdir(parents=True, exist_ok=True)
        (crate_dir / "Cargo.toml").write_text(
            f'[package]\nname = "{pkg}"\nversion = "0.0.0"\n'
            'license = "MIT OR Apache-2.0"\nrust-version.workspace = true\n\n'
            '[lints]\nworkspace = true\n',
            encoding="utf-8",
        )
        (crate_dir / "README.md").write_text(
            f"# {pkg}\n\nInternal Platform Status: functional in-tree 0.0.0 API; "
            "not a stable external dependency. See docs/next/gtk-lush.md.\n",
            encoding="utf-8",
        )
        (crate_dir / "CHANGELOG.md").write_text("# Changelog\n", encoding="utf-8")
        (crate_dir / "LICENSE-MIT").write_text("MIT\n", encoding="utf-8")
        (crate_dir / "LICENSE-APACHE").write_text("Apache-2.0\n", encoding="utf-8")
        (crate_dir / "src" / "lib.rs").write_text(
            f"{SPDX_HEADER}\n//! Docs.\n#![forbid(unsafe_code)]\n#![deny(missing_docs)]\n",
            encoding="utf-8",
        )
        (crate_dir / "examples" / "demo.rs").write_text(
            f"{SPDX_HEADER}\nfn main() {{}}\n",
            encoding="utf-8",
        )

    members_toml = ",\n    ".join(f'"{m}"' for m in sorted(members))
    deps_toml = "\n".join(workspace_deps)
    (root / "Cargo.toml").write_text(
        f"[workspace]\nmembers = [\n    {members_toml},\n]\n\n[workspace.dependencies]\n{deps_toml}\n",
        encoding="utf-8",
    )
    (root / "Makefile").write_text(
        f"GTK_LUSH_PACKAGES := {' '.join(makefile_pkgs)}\n"
        f"GTK_LUSH_CRATES := {' '.join(makefile_crates)}\n",
        encoding="utf-8",
    )
    (root / "workspace-hack").mkdir(parents=True, exist_ok=True)
    for rel, pkg in (
        ("crates/cargo-gtk-proof", "cargo-gtk-proof"),
        ("crates/gtk-lush-adoption-lab", "gtk-lush-adoption-lab"),
        ("crates/gtk-axioms", "gtk-lush-axioms"),
    ):
        tool_dir = root / rel
        tool_dir.mkdir(parents=True, exist_ok=True)
        (tool_dir / "Cargo.toml").write_text(
            f'[package]\nname = "{pkg}"\nversion = "0.0.0"\npublish = false\n'
            'rust-version.workspace = true\n\n[lints]\nworkspace = true\n',
            encoding="utf-8",
        )


def run_self_tests() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp) / "valid"
        base.mkdir()
        _build_self_test_repo(base)
        assert not run_checks(base), f"valid fixture failed: {run_checks(base)}"

        # Reject Makefile GTK_LUSH_PACKAGES and GTK_LUSH_CRATES drift.
        drift = Path(tmp) / "makefile_drift"
        drift.mkdir()
        _build_self_test_repo(drift)
        mk = drift / "Makefile"
        mk.write_text(mk.read_text(encoding="utf-8").replace(" -p gtk-lush-signals", ""), encoding="utf-8")
        drift_errors = run_checks(drift)
        assert any("GTK_LUSH_PACKAGES" in err and "gtk-lush-signals" in err for err in drift_errors), (
            f"expected Makefile GTK_LUSH_PACKAGES drift error, got: {drift_errors}"
        )

        crates_drift = Path(tmp) / "makefile_crates_drift"
        crates_drift.mkdir()
        _build_self_test_repo(crates_drift)
        mk_crates = crates_drift / "Makefile"
        mk_crates.write_text(
            mk_crates.read_text(encoding="utf-8").replace(" crates/gtk-lush/signals", ""),
            encoding="utf-8",
        )
        crates_drift_errors = run_checks(crates_drift)
        assert any("GTK_LUSH_CRATES" in err and "crates/gtk-lush/signals" in err for err in crates_drift_errors), (
            f"expected Makefile GTK_LUSH_CRATES drift error, got: {crates_drift_errors}"
        )

        # Reject FORBIDDEN_INTERNAL_TOOL_DEPS (workspace-hack at repo root, cargo-gtk-proof, crates/gtk-axioms).
        for label, dep_line in (
            ("workspace-hack", 'workspace-hack = { path = "../../../workspace-hack" }'),
            ("cargo-gtk-proof", 'cargo-gtk-proof = { path = "../../cargo-gtk-proof" }'),
            ("gtk-lush-axioms", 'gtk-lush-axioms = { path = "../../gtk-axioms" }'),
        ):
            bad_dep = Path(tmp) / f"dep_{label}"
            bad_dep.mkdir()
            _build_self_test_repo(bad_dep)
            manifest = bad_dep / "crates" / "gtk-lush" / "signals" / "Cargo.toml"
            manifest.write_text(
                manifest.read_text(encoding="utf-8") + f"\n[dependencies]\n{dep_line}\n",
                encoding="utf-8",
            )
            dep_errors = run_checks(bad_dep)
            assert any(label in err or "gtk-axioms" in err or "internal tool" in err for err in dep_errors), (
                f"expected forbidden internal tool dep error for {label}, got: {dep_errors}"
            )

        # Reject missing publish = false, rust-version.workspace, and lints.workspace on internal tools.
        for tool_rel in ("crates/cargo-gtk-proof", "crates/gtk-lush-adoption-lab", "crates/gtk-axioms"):
            bad_pub = Path(tmp) / f"pub_{Path(tool_rel).name}"
            bad_pub.mkdir()
            _build_self_test_repo(bad_pub)
            manifest = bad_pub / tool_rel / "Cargo.toml"
            manifest.write_text(
                manifest.read_text(encoding="utf-8").replace("publish = false\n", ""),
                encoding="utf-8",
            )
            pub_errors = run_checks(bad_pub)
            assert any("publish = false" in err for err in pub_errors), (
                f"expected publish = false error for {tool_rel}, got: {pub_errors}"
            )

            bad_rv = Path(tmp) / f"rv_{Path(tool_rel).name}"
            bad_rv.mkdir()
            _build_self_test_repo(bad_rv)
            rv_manifest = bad_rv / tool_rel / "Cargo.toml"
            rv_manifest.write_text(
                rv_manifest.read_text(encoding="utf-8").replace("rust-version.workspace = true\n", ""),
                encoding="utf-8",
            )
            rv_errors = run_checks(bad_rv)
            assert any("rust-version" in err for err in rv_errors), (
                f"expected rust-version error for {tool_rel}, got: {rv_errors}"
            )

            bad_lints = Path(tmp) / f"lints_{Path(tool_rel).name}"
            bad_lints.mkdir()
            _build_self_test_repo(bad_lints)
            lints_manifest = bad_lints / tool_rel / "Cargo.toml"
            lints_manifest.write_text(
                lints_manifest.read_text(encoding="utf-8").replace("[lints]\nworkspace = true\n", ""),
                encoding="utf-8",
            )
            lints_errors = run_checks(bad_lints)
            assert any("workspace lint table" in err for err in lints_errors), (
                f"expected workspace lint error for {tool_rel}, got: {lints_errors}"
            )

        # Reject missing SPDX header in tests/ and benches/.
        bad_spdx = Path(tmp) / "bad_spdx"
        bad_spdx.mkdir()
        _build_self_test_repo(bad_spdx)
        tests_dir = bad_spdx / "crates" / "gtk-lush" / "widgets" / "tests"
        tests_dir.mkdir(parents=True, exist_ok=True)
        (tests_dir / "properties.rs").write_text("// missing spdx\n", encoding="utf-8")
        benches_dir = bad_spdx / "crates" / "gtk-lush" / "settle" / "benches"
        benches_dir.mkdir(parents=True, exist_ok=True)
        (benches_dir / "bench.rs").write_text("// missing spdx\n", encoding="utf-8")
        spdx_errors = run_checks(bad_spdx)
        assert any("missing SPDX header" in err and "properties.rs" in err for err in spdx_errors), (
            f"expected missing SPDX header in tests/ error, got: {spdx_errors}"
        )
        assert any("missing SPDX header" in err and "bench.rs" in err for err in spdx_errors), (
            f"expected missing SPDX header in benches/ error, got: {spdx_errors}"
        )


if __name__ == "__main__":
    raise SystemExit(main())
