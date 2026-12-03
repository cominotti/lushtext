#!/usr/bin/env python3
"""Discover agent-facing Cargo, release, and test topology without fixed crate paths."""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path, PurePosixPath


SCRIPT_PATH = Path(__file__).resolve()
DEFAULT_REPO_ROOT = SCRIPT_PATH.parent.parent
POLICY_FILENAME = "skill-policy.toml"
DEFAULT_POLICY = DEFAULT_REPO_ROOT / ".agents" / "skills" / POLICY_FILENAME


def normalized(path: str | Path) -> str:
    """Return one repository-style relative path without accepting traversal."""

    value = str(path).replace("\\", "/").removeprefix("./")
    pure = PurePosixPath(value)
    if pure.is_absolute() or ".." in pure.parts:
        raise ValueError(f"unsafe repository-relative path: {path}")
    return pure.as_posix()


def is_under(path: str, root: str) -> bool:
    path_parts = PurePosixPath(path).parts
    root_parts = PurePosixPath(root).parts
    return len(path_parts) >= len(root_parts) and path_parts[: len(root_parts)] == root_parts


def load_policy(path: Path = DEFAULT_POLICY) -> dict[str, object]:
    return tomllib.loads(path.read_text(encoding="utf-8"))


def load_cargo_metadata(repo_root: Path, metadata_json: Path | None = None) -> dict[str, object]:
    if metadata_json is not None:
        return json.loads(metadata_json.read_text(encoding="utf-8"))
    override = os.environ.get("LUSHTEXT_AGENT_METADATA_JSON")
    if override:
        return json.loads(Path(override).read_text(encoding="utf-8"))
    result = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version=1"],
        cwd=repo_root,
        check=True,
        text=True,
        capture_output=True,
    )
    return json.loads(result.stdout)


@dataclass(frozen=True)
class WorkspacePackage:
    name: str
    root: str
    manifest: str
    metadata: dict[str, object]
    targets: tuple[dict[str, object], ...]


class WorkspaceTopology:
    """Semantic workspace view derived from Cargo's versioned metadata JSON."""

    def __init__(
        self,
        metadata: dict[str, object],
        policy: dict[str, object],
        workspace_root: Path,
    ) -> None:
        workspace_root = workspace_root.resolve()
        reported_root = os.path.realpath(str(metadata["workspace_root"]))
        if reported_root != str(workspace_root):
            raise ValueError(
                f"Cargo metadata workspace root {reported_root!r} does not match {workspace_root}"
            )
        member_ids = set(metadata["workspace_members"])
        packages: list[WorkspacePackage] = []
        for package in metadata["packages"]:
            if package["id"] not in member_ids:
                continue
            manifest_real = os.path.realpath(str(package["manifest_path"]))
            if os.path.commonpath((str(workspace_root), manifest_real)) != str(workspace_root):
                raise ValueError(f"Cargo manifest escapes workspace root: {manifest_real}")
            manifest = normalized(os.path.relpath(manifest_real, workspace_root))
            root = PurePosixPath(manifest).parent.as_posix()
            packages.append(
                WorkspacePackage(
                    name=package["name"],
                    root="" if root == "." else root,
                    manifest=manifest,
                    metadata=package.get("metadata") or {},
                    targets=tuple(package.get("targets", [])),
                )
            )
        self.workspace_root = workspace_root
        self.packages = tuple(sorted(packages, key=lambda package: (-len(package.root), package.name)))
        self.performance_policy = policy["performance"]

    def owner(self, path: str) -> WorkspacePackage | None:
        for package in self.packages:
            if not package.root or is_under(path, package.root):
                return package
        return None

    @staticmethod
    def package_relative(path: str, package: WorkspacePackage) -> str:
        if not package.root:
            return path
        return PurePosixPath(path).relative_to(package.root).as_posix()

    def role_roots(self, package: WorkspacePackage, key: str) -> tuple[str, ...]:
        namespace = self.performance_policy["package_metadata_namespace"]
        namespace_data = package.metadata.get(namespace, {})
        if not isinstance(namespace_data, dict):
            return ()
        roots = namespace_data.get(key, [])
        if not isinstance(roots, list) or any(not isinstance(root, str) for root in roots):
            return ()
        return tuple(normalized(root) for root in roots)

    def performance_path(self, path: str) -> bool:
        if path == "Cargo.lock":
            return any(
                self.role_roots(package, self.performance_policy["package_metadata_key"])
                for package in self.packages
            )
        owner = self.owner(path)
        if owner is not None:
            if path == owner.manifest:
                return bool(
                    self.role_roots(owner, self.performance_policy["package_metadata_key"])
                )
            relative = self.package_relative(path, owner)
            roots = self.role_roots(owner, self.performance_policy["package_metadata_key"])
            if any(is_under(relative, root) for root in roots):
                return True
        return any(
            path == suffix or f"/{suffix}/" in f"/{path}/" or path.endswith(f"/{suffix}")
            for suffix in self.performance_policy["fallback_suffixes"]
        )

    def release_categories(self, path: str) -> set[str]:
        categories: set[str] = set()
        owner = self.owner(path)
        if owner is not None:
            relative = self.package_relative(path, owner)
            for key, category in (
                ("release-ui-roots", "ui"),
                ("release-service-roots", "services"),
                ("release-model-roots", "model"),
            ):
                if any(is_under(relative, root) for root in self.role_roots(owner, key)):
                    categories.add(category)
        pure = PurePosixPath(path)
        name = pure.name
        if (
            name.endswith(
                (
                    ".metainfo.xml",
                    ".metainfo.xml.in",
                    ".desktop",
                    ".desktop.in",
                    ".Flatpak.json",
                    ".flatpakref",
                    ".flatpakrepo",
                    ".gschema.xml",
                    ".gresource.xml",
                )
            )
            or name in {"meson.build", "meson_options.txt"}
            or "icons" in pure.parts
            or pure.parts[:1] == ("po",)
        ):
            categories.add("packaging")
        if name.endswith((".blp", ".ui", ".css")):
            categories.add("ui")
        if (
            is_under(path, ".github/workflows")
            or is_under(path, "scripts")
            or name == "invowkfile.cue"
        ):
            categories.add("release-automation")
        if name == "Cargo.lock" or name == "Cargo.toml":
            categories.add("dependencies")
        return categories

    def testing_surfaces(self) -> list[dict[str, object]]:
        surfaces: list[dict[str, object]] = []
        for package in sorted(self.packages, key=lambda package: package.name):
            for target in package.targets:
                kinds = target.get("kind", [])
                if not target.get("test", False) and not any(
                    kind in {"test", "bench"} for kind in kinds
                ):
                    continue
                src_real = os.path.realpath(str(target["src_path"]))
                if os.path.commonpath((str(self.workspace_root), src_real)) != str(
                    self.workspace_root
                ):
                    raise ValueError(f"Cargo target source escapes workspace root: {src_real}")
                surfaces.append(
                    {
                        "package": package.name,
                        "manifest": package.manifest,
                        "target": target["name"],
                        "kind": kinds,
                        "src_path": normalized(os.path.relpath(src_real, self.workspace_root)),
                        "required_features": target.get("required-features", []),
                    }
                )
        return surfaces

    def validation_errors(self) -> list[str]:
        """Reject stale package-local role roots before they can hide review scope."""

        errors: list[str] = []
        namespace = self.performance_policy["package_metadata_namespace"]
        registered_performance = 0
        for package in self.packages:
            namespace_data = package.metadata.get(namespace, {})
            if not isinstance(namespace_data, dict):
                errors.append(f"{package.name}: {namespace} metadata must be a table")
                continue
            for key, roots in namespace_data.items():
                if not key.endswith("-roots"):
                    errors.append(f"{package.name}: unsupported {namespace} metadata key: {key}")
                    continue
                if not isinstance(roots, list) or any(not isinstance(root, str) for root in roots):
                    errors.append(f"{package.name}: {key} must contain relative path strings")
                    continue
                if key == self.performance_policy["package_metadata_key"] and roots:
                    registered_performance += 1
                for root in roots:
                    try:
                        relative = normalized(root)
                    except ValueError as error:
                        errors.append(f"{package.name}: {key}: {error}")
                        continue
                    candidate = os.path.realpath(
                        os.path.join(str(self.workspace_root), package.root, relative)
                    )
                    if os.path.commonpath((str(self.workspace_root), candidate)) != str(
                        self.workspace_root
                    ):
                        errors.append(f"{package.name}: {key} root escapes workspace: {relative}")
                    elif not os.path.exists(candidate):
                        errors.append(f"{package.name}: {key} root does not exist: {relative}")
        if registered_performance == 0:
            errors.append("no Cargo package registers performance roots")
        return sorted(errors)


def input_paths(arguments: list[str]) -> list[str]:
    values = arguments if arguments else [line for line in sys.stdin.read().splitlines() if line]
    return sorted({normalized(value) for value in values})


_GIT_REPO_ENV_VARS = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
)


def _clean_git_env() -> dict[str, str]:
    """Strip inherited repository hook vars so git inspects `repo_root`, not an outer commit index."""
    return {key: value for key, value in os.environ.items() if key not in _GIT_REPO_ENV_VARS}


def discover_metainfo(repo_root: Path) -> list[str]:
    result = subprocess.run(
        ["git", "ls-files", "*metainfo*.xml*"],
        cwd=repo_root,
        env=_clean_git_env(),
        check=True,
        text=True,
        capture_output=True,
    )
    return sorted(line for line in result.stdout.splitlines() if line)


def discover_release_workflows(repo_root: Path, policy: dict[str, object]) -> list[dict[str, object]]:
    """Resolve required release responsibilities from semantic workflow markers."""

    release_policy = policy["release"]
    marker = re.escape(release_policy["workflow_role_marker"])
    role_pattern = re.compile(rf"^\s*#\s*{marker}:\s*([a-z0-9-]+)\s*$", re.MULTILINE)
    def has_v_tag_trigger(text: str) -> bool:
        lines = text.splitlines()
        for index, line in enumerate(lines):
            stripped = line.lstrip()
            if not stripped.startswith("tags:"):
                continue
            indent = len(line) - len(stripped)
            if "v*" in stripped.partition(":")[2]:
                return True
            for nested in lines[index + 1 :]:
                if not nested.strip():
                    continue
                nested_indent = len(nested) - len(nested.lstrip())
                if nested_indent <= indent:
                    break
                if "v*" in nested:
                    return True
        return False

    def workflow_name(text: str) -> str | None:
        for line in text.splitlines():
            if line.startswith("name:"):
                return line.partition(":")[2].strip().strip("'\"")
        return None
    workflows: list[dict[str, object]] = []
    workflow_root = repo_root / ".github" / "workflows"
    for path in sorted((*workflow_root.glob("*.yml"), *workflow_root.glob("*.yaml"))):
        text = path.read_text(encoding="utf-8")
        role_match = role_pattern.search(text)
        if role_match is None:
            continue
        name = workflow_name(text)
        if not name:
            raise ValueError(f"release workflow has no top-level name: {path}")
        workflows.append(
            {
                "role": role_match.group(1),
                "name": name,
                "path": path.relative_to(repo_root).as_posix(),
                "tag_triggered": has_v_tag_trigger(text),
            }
        )
    by_role: dict[str, list[dict[str, object]]] = {}
    for workflow in workflows:
        by_role.setdefault(workflow["role"], []).append(workflow)
    for role in release_policy["required_workflow_roles"]:
        matches = by_role.get(role, [])
        if len(matches) != 1:
            raise ValueError(
                f"required release workflow role {role!r} must have exactly one owner; found {len(matches)}"
            )
        if not matches[0]["tag_triggered"]:
            raise ValueError(f"required release workflow role {role!r} must trigger on v* tags")
    return sorted(workflows, key=lambda workflow: workflow["role"])


def scrubbed_git_env() -> dict[str, str]:
    """The environment without the repository variables a git hook exports."""

    env = dict(os.environ)
    try:
        names = subprocess.run(
            ["git", "rev-parse", "--local-env-vars"], check=True, text=True, capture_output=True
        ).stdout.split()
    except (OSError, subprocess.CalledProcessError):
        names = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_COMMON_DIR",
                 "GIT_PREFIX"]
    for name in names:
        env.pop(name, None)
    return env


def git_output(repo_root: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-C", str(repo_root), *args],
        check=True,
        text=True,
        capture_output=True,
        env=scrubbed_git_env(),
    ).stdout


@dataclass(frozen=True)
class ChangedPath:
    """One path of a change: its git status letter (A, C, D, M, R, T) and name."""

    status: str
    path: str


DESCRIPTION_PATH_RE = re.compile(r"(?<![\w$/.-])([a-z_-]+)/(?![\w/])")
DATA_KEYWORD_CLAUSE_RE = re.compile(r"\btouching (?P<items>[^;]+);")
PERF_AREA_CLAUSE_RE = re.compile(r"\bRust changes in (?P<items>.+?) crates\b")
LIST_SPLIT_RE = re.compile(r"\s*,\s*|\s*\bor\b\s*|\s*\band\b\s*|\bthe GTK Lush\b\s*")


def _suffix_name(suffix: str) -> str:
    """Short path component named in `SKILL.md` for a `[data_safety].path_suffixes` entry."""
    path = PurePosixPath(suffix)
    return path.parent.name if path.name == "src" and path.parent.name else path.name


def read_skill_description(skills_root: Path, skill: str) -> str:
    """The frontmatter `description` of `.agents/skills/<skill>/SKILL.md`, or ''.

    It reuses `scripts/validate-agent-skills.py`'s `skill_description`, the
    one frontmatter reader, so both checks read the same text.
    """

    spec = importlib.util.spec_from_file_location(
        "lushtext_validate_agent_skills", Path(__file__).with_name("validate-agent-skills.py")
    )
    if spec is None or spec.loader is None:
        return ""
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.skill_description(skills_root / skill) or ""


def _list_items(text: str) -> set[str]:
    return {item.strip() for item in LIST_SPLIT_RE.split(text) if item.strip()}


def lens_trigger_errors(
    topology: "WorkspaceTopology",
    policy: dict[str, object],
    descriptions: dict[str, str],
) -> list[str]:
    """Check, in both directions, that the lens selector matches the skills' triggers.

    `review-lenses` selects from machine tables; agents read the skills'
    descriptions. Data safety: every `<name>/` path the description names is
    a `[data_safety].path_suffixes` entry and every entry is named, and every
    item of its "touching ...;" clause is a content-pattern keyword and every
    keyword is in that clause. Performance: every area of the umbrella's
    "Rust changes in ... crates" clause is in the scope `performance_path`
    uses (package `performance-roots`, a `src` root counting as the package
    directory's name, plus the fallback suffixes), and every scope area is
    named.
    """

    errors: list[str] = []
    data_policy = policy.get("data_safety")
    if not isinstance(data_policy, dict) or not isinstance(data_policy.get("skill"), str) or not data_policy["skill"].strip():
        errors.append("skill-policy.toml: [data_safety] must define a non-empty skill")
    else:
        data_skill = data_policy["skill"]
        raw_suffixes = data_policy.get("path_suffixes")
        raw_patterns = data_policy.get("content_patterns")
        if (
            not isinstance(raw_suffixes, list)
            or not raw_suffixes
            or any(not isinstance(s, str) or not s.strip() for s in raw_suffixes)
        ):
            errors.append(f"{data_skill}: [data_safety].path_suffixes must be a non-empty list of strings")
        elif (
            not isinstance(raw_patterns, list)
            or not raw_patterns
            or any(
                not isinstance(entry, dict)
                or not isinstance(entry.get("keyword"), str)
                or not entry["keyword"].strip()
                for entry in raw_patterns
            )
        ):
            errors.append(f"{data_skill}: [data_safety].content_patterns must be a non-empty list of keyword tables")
        else:
            description = descriptions.get(data_skill, "")
            named_paths = set(DESCRIPTION_PATH_RE.findall(description))
            selected_paths = {_suffix_name(s) for s in raw_suffixes}
            for name in sorted(named_paths - selected_paths):
                errors.append(f"{data_skill}: the description names {name}/, which is not in [data_safety].path_suffixes")
            for name in sorted(selected_paths - named_paths):
                errors.append(f"{data_skill}: [data_safety] path suffix {name}/ is not named in the description")
            clause = DATA_KEYWORD_CLAUSE_RE.search(description)
            keywords = {entry["keyword"] for entry in raw_patterns}
            if clause is None:
                errors.append(f"{data_skill}: the description has no \"touching ...;\" trigger clause to check the keywords against")
            else:
                # Keywords may contain the list words themselves ("tab or window
                # close"), so take each keyword out of the clause whole, then
                # whatever is left between separators is an unselected trigger.
                remainder = clause.group("items")
                for keyword in sorted(keywords, key=len, reverse=True):
                    if keyword in remainder:
                        remainder = remainder.replace(keyword, ",")
                    else:
                        errors.append(f"{data_skill}: [data_safety] keyword {keyword!r} is not named in the description's trigger clause")
                for item in sorted(_list_items(remainder)):
                    errors.append(f"{data_skill}: the description's trigger {item!r} has no content pattern in [data_safety]")
    architecture = policy.get("architecture")
    if not isinstance(architecture, dict) or not isinstance(architecture.get("skill"), str) or not architecture["skill"].strip():
        errors.append("skill-policy.toml: [architecture] must define a non-empty skill")
    else:
        arch_skill = architecture["skill"]
        raw_arch_suffixes = architecture.get("path_suffixes")
        if (
            not isinstance(raw_arch_suffixes, list)
            or not raw_arch_suffixes
            or any(not isinstance(s, str) or not s.strip() for s in raw_arch_suffixes)
        ):
            errors.append(f"{arch_skill}: [architecture].path_suffixes must be a non-empty list of strings")
        else:
            description = descriptions.get(arch_skill, "")
            named_paths = set(DESCRIPTION_PATH_RE.findall(description))
            selected_paths = {_suffix_name(s) for s in raw_arch_suffixes}
            for name in sorted(named_paths - selected_paths):
                errors.append(f"{arch_skill}: the description names {name}/, which is not in [architecture].path_suffixes")
            for name in sorted(selected_paths - named_paths):
                errors.append(f"{arch_skill}: [architecture] path suffix {name}/ is not named in the description")
    performance = policy.get("performance") or {}
    umbrella = performance.get("umbrella")
    if isinstance(umbrella, str):
        description = descriptions.get(umbrella, "")
        key = performance["package_metadata_key"]
        scope = {PurePosixPath(s).name for s in performance.get("fallback_suffixes", ())}
        for package in topology.packages:
            for root in topology.role_roots(package, key):
                scope.add(PurePosixPath(package.root).name if root == "src" else PurePosixPath(root).name)
        clause = PERF_AREA_CLAUSE_RE.search(description)
        if clause is None:
            errors.append(f"{umbrella}: the description has no \"Rust changes in ... crates\" clause to check the scope against")
        else:
            named = _list_items(clause.group("items"))
            for item in sorted(named - scope):
                errors.append(f"{umbrella}: the description names {item!r}, which is not in the performance scope")
            for item in sorted(scope - named):
                errors.append(f"{umbrella}: performance scope area {item!r} is not named in the description")
    return errors


def collect_changes(repo_root: Path, base: str) -> tuple[list[ChangedPath], dict[str, str]]:
    """The change's paths against `base` and the changed text of each Rust file.

    Paths come from the committed diff `base...HEAD` (both sides of a rename
    or copy), the uncommitted diff against HEAD, and untracked files git does
    not ignore (status A). The text of a Rust file is its added and removed
    lines against the merge base, or the whole file when it is untracked.
    """

    changes: dict[str, ChangedPath] = {}
    for diff in (
        git_output(repo_root, "diff", "--name-status", "--find-renames", f"{base}...HEAD"),
        git_output(repo_root, "diff", "--name-status", "--find-renames", "HEAD"),
    ):
        for line in diff.splitlines():
            fields = line.split("\t")
            if len(fields) < 2 or not fields[0]:
                continue
            status = fields[0][0]
            for path in fields[1:]:
                changes.setdefault(normalized(path), ChangedPath(status, normalized(path)))
    untracked = [
        normalized(line)
        for line in git_output(repo_root, "ls-files", "--others", "--exclude-standard").splitlines()
        if line
    ]
    for path in untracked:
        changes.setdefault(path, ChangedPath("A", path))
    merge_base = git_output(repo_root, "merge-base", base, "HEAD").strip()
    texts: dict[str, str] = {}
    for change in changes.values():
        if not change.path.endswith(".rs"):
            continue
        if change.path in untracked:
            try:
                texts[change.path] = (repo_root / change.path).read_text(encoding="utf-8", errors="replace")
            except OSError:
                texts[change.path] = ""
            continue
        diff = git_output(repo_root, "diff", merge_base, "--", change.path)
        texts[change.path] = "\n".join(
            line[1:]
            for line in diff.splitlines()
            if line[:1] in "+-" and not line.startswith(("+++", "---"))
        )
    return sorted(changes.values(), key=lambda change: change.path), texts


def review_lenses(
    topology: "WorkspaceTopology",
    policy: dict[str, object],
    changes: list[ChangedPath],
    texts: dict[str, str],
) -> dict[str, object]:
    """Which review lenses a change needs, from the triggers the skills declare.

    - `architecture`: a Rust path under one of `[architecture].path_suffixes`;
    - `data`: a Rust path under one of `[data_safety].path_suffixes`, or a
      changed Rust line matching one of its `content_patterns` (the machine
      form of the data-safety skill's description);
    - `performance`: a path in the gtk-perf-review scope (`performance-scope`);
    - `modules_moved`: an added, deleted, renamed or copied `.rs` file under
      a `src/` tree.

    Raises ValueError when `[data_safety]` or `[architecture]` is missing or
    incomplete: a branch whose policy predates the tables would otherwise read as
    "no domain lens owed".
    """

    def _require_non_empty_str(table: dict[str, object], section: str, key: str) -> str:
        value = table.get(key)
        if not isinstance(value, str) or not value.strip():
            raise ValueError(f"the skill policy's [{section}] table has no valid {key}")
        return value

    def _require_suffixes(table: dict[str, object], section: str) -> tuple[str, ...]:
        raw = table.get("path_suffixes")
        if (
            not isinstance(raw, list)
            or not raw
            or any(
                not isinstance(s, str) or not s.strip() or s.startswith("/") or s.endswith("/")
                for s in raw
            )
        ):
            raise ValueError(
                f"the skill policy's [{section}] table must have a non-empty list of path_suffixes strings without leading/trailing '/'"
            )
        return tuple(raw)

    data_policy = policy.get("data_safety")
    if not isinstance(data_policy, dict):
        raise ValueError("the skill policy has no [data_safety] table; merge origin/main first")
    _require_non_empty_str(data_policy, "data_safety", "skill")
    suffixes = _require_suffixes(data_policy, "data_safety")
    raw_patterns = data_policy.get("content_patterns")
    if not isinstance(raw_patterns, list) or not raw_patterns:
        raise ValueError("the skill policy's [data_safety] table has no content_patterns")
    patterns: list[tuple[str, re.Pattern[str]]] = []
    for entry in raw_patterns:
        if (
            not isinstance(entry, dict)
            or not isinstance(entry.get("keyword"), str)
            or not entry["keyword"].strip()
            or not isinstance(entry.get("pattern"), str)
            or not entry["pattern"]
        ):
            raise ValueError(
                "the skill policy's [data_safety].content_patterns entries need keyword and pattern strings"
            )
        patterns.append((entry["keyword"], re.compile(entry["pattern"])))

    arch_policy = policy.get("architecture")
    if not isinstance(arch_policy, dict):
        raise ValueError("the skill policy has no [architecture] table; merge origin/main first")
    _require_non_empty_str(arch_policy, "architecture", "skill")
    arch_suffixes = _require_suffixes(arch_policy, "architecture")
    architecture_paths: list[str] = []
    data_paths: list[str] = []
    data_hits: dict[str, list[str]] = {}
    performance_paths: list[str] = []
    moved: list[str] = []
    for change in changes:
        path = change.path
        if topology.performance_path(path):
            performance_paths.append(path)
        if not path.endswith(".rs"):
            continue
        if change.status in {"A", "C", "D", "R"} and "src" in PurePosixPath(path).parts[:-1]:
            moved.append(path)
        if any(f"/{suffix}/" in f"/{path}" for suffix in arch_suffixes):
            architecture_paths.append(path)
        if any(f"/{suffix}/" in f"/{path}" for suffix in suffixes):
            data_paths.append(path)
            continue
        text = texts.get(path, "")
        keywords = [keyword for keyword, pattern in patterns if pattern.search(text)]
        if keywords:
            data_paths.append(path)
            data_hits[path] = keywords
    return {
        "architecture": bool(architecture_paths),
        "data": bool(data_paths),
        "performance": bool(performance_paths),
        "modules_moved": bool(moved),
        "paths": [change.path for change in changes],
        "architecture_paths": architecture_paths,
        "data_paths": data_paths,
        "data_content_hits": data_hits,
        "performance_paths": performance_paths,
        "moved_modules": moved,
    }


def flags_line(lenses: dict[str, object]) -> str:
    """The four lens flags as one compact JSON line (`review-lenses --flags-only`)."""

    return json.dumps(
        {key: lenses[key] for key in ("architecture", "data", "modules_moved", "performance")},
        sort_keys=True,
        separators=(",", ":"),
    )


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo-root", type=Path, default=DEFAULT_REPO_ROOT)
    parser.add_argument("--metadata-json", type=Path)
    parser.add_argument("--policy", type=Path)
    subparsers = parser.add_subparsers(dest="command", required=True)
    for command in ("performance-scope", "release-hints"):
        child = subparsers.add_parser(command)
        child.add_argument("paths", nargs="*")
    subparsers.add_parser("testing-surfaces")
    subparsers.add_parser("metainfo-files")
    subparsers.add_parser("release-workflows")
    subparsers.add_parser("validate")
    lenses = subparsers.add_parser("review-lenses")
    lenses.add_argument("--base", required=True)
    lenses.add_argument(
        "--flags-only",
        action="store_true",
        help="print only the architecture, data, performance and modules_moved flags, on one line",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    repo_root = args.repo_root.resolve()
    policy = load_policy(
        args.policy
        if args.policy is not None
        else repo_root / ".agents" / "skills" / POLICY_FILENAME
    )
    if args.command == "metainfo-files":
        print("\n".join(discover_metainfo(repo_root)))
        return 0
    if args.command == "release-workflows":
        json.dump(discover_release_workflows(repo_root, policy), sys.stdout, indent=2, sort_keys=True)
        print()
        return 0
    topology = WorkspaceTopology(
        load_cargo_metadata(repo_root, args.metadata_json),
        policy,
        repo_root,
    )
    if args.command == "validate":
        errors = topology.validation_errors()
        skills_root = repo_root / ".agents" / "skills"
        arch_policy = policy.get("architecture")
        data_policy = policy.get("data_safety")
        perf_policy = policy.get("performance")
        errors.extend(
            lens_trigger_errors(
                topology,
                policy,
                {
                    name: read_skill_description(skills_root, name)
                    for name in (
                        arch_policy.get("skill") if isinstance(arch_policy, dict) else None,
                        data_policy.get("skill") if isinstance(data_policy, dict) else None,
                        perf_policy.get("umbrella") if isinstance(perf_policy, dict) else None,
                    )
                    if isinstance(name, str) and name.strip()
                },
            )
        )
        try:
            discover_release_workflows(repo_root, policy)
        except ValueError as error:
            errors.append(str(error))
        if errors:
            print("Agent topology validation failed:", file=sys.stderr)
            for error in sorted(errors):
                print(f"- {error}", file=sys.stderr)
            return 1
        print(
            f"Validated {len(topology.packages)} Cargo packages and required release workflow roles."
        )
    elif args.command == "performance-scope":
        print("\n".join(path for path in input_paths(args.paths) if topology.performance_path(path)))
    elif args.command == "release-hints":
        for path in input_paths(args.paths):
            for category in sorted(topology.release_categories(path)):
                print(f"{category}\t{path}")
    elif args.command == "review-lenses":
        changes, texts = collect_changes(repo_root, args.base)
        try:
            lenses = review_lenses(topology, policy, changes, texts)
        except ValueError as error:
            print(f"review-lenses: {error}", file=sys.stderr)
            return 2
        if args.flags_only:
            print(flags_line(lenses))
        else:
            json.dump(lenses, sys.stdout, indent=2, sort_keys=True)
            print()
    elif args.command == "testing-surfaces":
        json.dump(topology.testing_surfaces(), sys.stdout, indent=2, sort_keys=True)
        print()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
