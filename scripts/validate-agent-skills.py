#!/usr/bin/env python3
"""Validate maintained repository skills without third-party dependencies."""

from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path, PurePosixPath
from urllib.parse import unquote


REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_SKILLS_ROOT = REPO_ROOT / ".agents" / "skills"
DEFAULT_RULES_ROOT = REPO_ROOT / ".agents" / "rules"
# Claude Code scopes a rule file with a `paths:` list of globs, and loads a file
# with no `paths:` key unconditionally. Cursor's `globs:` key is not recognized,
# so a file carrying it loads globally while *reading* as if it were scoped --
# the silent failure this check exists to catch.
RULE_SCOPE_KEY = "paths"
UNRECOGNIZED_SCOPE_KEYS = ("globs",)
# An inert HTML comment rather than a frontmatter key: the agent's handling of an
# unknown frontmatter key is undocumented, and relying on undocumented frontmatter
# behavior is the defect this check closes.
GLOBAL_RULE_MARKER = "<!-- global rule: loaded for every request -->"
REGISTRY_FILENAME = "skill-policy.toml"
FRONTMATTER_KEYS = {"name", "description"}
INTERFACE_KEYS = {
    "display_name",
    "short_description",
    "default_prompt",
    "icon_small",
    "icon_large",
    "brand_color",
}
REQUIRED_INTERFACE_KEYS = {"display_name", "short_description", "default_prompt"}
TOP_LEVEL_OPENAI_KEYS = {"interface", "dependencies", "policy"}
FENCE_RE = re.compile(r"```.*?```|~~~.*?~~~", re.DOTALL)
FRONTMATTER_RE = re.compile(r"\A---\n(.*?)\n---(?:\n|\Z)", re.DOTALL)
TOC_RE = re.compile(r"^## (?:Table of Contents|Contents)\s*$", re.MULTILINE)
KEY_VALUE_RE = re.compile(r"^([A-Za-z_][A-Za-z0-9_-]*):(.*)$")
EXPLICIT_ANCHOR_RE = re.compile(r"<(?:a\s+(?:id|name)|span\s+id)=[\"']([^\"']+)[\"']", re.I)
EXTERNAL_SCHEME_RE = re.compile(r"^[A-Za-z][A-Za-z0-9+.-]*:")
BRACE_RE = re.compile(r"\{([^{}]*)\}")


class SubsetYamlError(ValueError):
    """Raised when metadata leaves the deterministic supported YAML subset."""


def load_policy_registry(skills_root: Path, errors: list[str]) -> dict[str, object] | None:
    """Load the single source of truth for maintained-skill routing policy."""

    path = skills_root / REGISTRY_FILENAME
    if not path.is_file():
        errors.append(f"{display_path(path)}: required policy registry is missing")
        return None
    try:
        registry = tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        errors.append(f"{display_path(path)}: invalid TOML: {error}")
        return None
    if set(registry) != {
        "schema_version",
        "excluded_prefixes",
        "implicit_invocation",
        "performance",
        "filesystem_contract",
        "release",
        "data_safety",
        "architecture",
    }:
        errors.append(f"{display_path(path)}: unsupported or missing top-level registry keys")
        return None
    if registry["schema_version"] != 1:
        errors.append(f"{display_path(path)}: schema_version must be 1")
    prefixes = registry["excluded_prefixes"]
    if (
        not isinstance(prefixes, list)
        or not prefixes
        or any(not isinstance(prefix, str) or not prefix for prefix in prefixes)
    ):
        errors.append(f"{display_path(path)}: excluded_prefixes must be non-empty strings")
    implicit = registry["implicit_invocation"]
    if not isinstance(implicit, dict) or any(
        not isinstance(name, str) or not isinstance(value, bool)
        for name, value in implicit.items()
    ):
        errors.append(f"{display_path(path)}: implicit_invocation must map skill names to booleans")
    performance = registry["performance"]
    expected_performance_keys = {
        "umbrella",
        "leaves",
        "package_metadata_namespace",
        "package_metadata_key",
        "fallback_suffixes",
    }
    if not isinstance(performance, dict) or set(performance) != expected_performance_keys:
        errors.append(f"{display_path(path)}: performance policy has unsupported shape")
    else:
        if not isinstance(performance["umbrella"], str) or not performance["umbrella"]:
            errors.append(f"{display_path(path)}: performance.umbrella must be a skill name")
        for key in ("leaves", "fallback_suffixes"):
            values = performance[key]
            if not isinstance(values, list) or any(
                not isinstance(value, str) or not value for value in values
            ):
                errors.append(f"{display_path(path)}: performance.{key} must contain strings")
        for key in ("package_metadata_namespace", "package_metadata_key"):
            if not isinstance(performance[key], str) or not performance[key]:
                errors.append(f"{display_path(path)}: performance.{key} must be a string")
    filesystem = registry["filesystem_contract"]
    if not isinstance(filesystem, dict) or set(filesystem) != {"paths"}:
        errors.append(f"{display_path(path)}: filesystem_contract must contain only paths")
    else:
        paths = filesystem["paths"]
        if not isinstance(paths, list) or any(
            not isinstance(value, str)
            or not value
            or Path(value).is_absolute()
            or ".." in Path(value).parts
            for value in paths
        ):
            errors.append(
                f"{display_path(path)}: filesystem_contract.paths must be safe relative paths"
            )
    data_safety = registry["data_safety"]
    if not isinstance(data_safety, dict) or set(data_safety) != {
        "skill",
        "path_suffixes",
        "content_patterns",
    }:
        errors.append(f"{display_path(path)}: data_safety policy has unsupported shape")
    else:
        if not isinstance(data_safety["skill"], str) or not data_safety["skill"]:
            errors.append(f"{display_path(path)}: data_safety.skill must be a skill name")
        suffixes = data_safety["path_suffixes"]
        if not isinstance(suffixes, list) or not suffixes or any(
            not isinstance(value, str) or not value for value in suffixes
        ):
            errors.append(f"{display_path(path)}: data_safety.path_suffixes must be non-empty strings")
        patterns = data_safety["content_patterns"]
        if not isinstance(patterns, list) or not patterns:
            errors.append(f"{display_path(path)}: data_safety.content_patterns must be a non-empty list")
        else:
            for entry in patterns:
                if (
                    not isinstance(entry, dict)
                    or set(entry) != {"keyword", "pattern"}
                    or not all(isinstance(entry[key], str) and entry[key] for key in entry)
                ):
                    errors.append(
                        f"{display_path(path)}: each data_safety.content_patterns entry needs a keyword and a pattern"
                    )
                    continue
                try:
                    re.compile(entry["pattern"])
                except re.error as error:
                    errors.append(
                        f"{display_path(path)}: data_safety pattern {entry['pattern']!r} is not a regex: {error}"
                    )
    architecture = registry["architecture"]
    if not isinstance(architecture, dict) or set(architecture) != {"skill", "path_suffixes"}:
        errors.append(f"{display_path(path)}: architecture policy has unsupported shape")
    else:
        if not isinstance(architecture["skill"], str) or not architecture["skill"].strip():
            errors.append(f"{display_path(path)}: architecture.skill must be a skill name")
        arch_suffixes = architecture["path_suffixes"]
        if (
            not isinstance(arch_suffixes, list)
            or not arch_suffixes
            or any(
                not isinstance(value, str)
                or not value.strip()
                or value.startswith("/")
                or value.endswith("/")
                for value in arch_suffixes
            )
        ):
            errors.append(
                f"{display_path(path)}: architecture.path_suffixes must be non-empty relative path strings without leading/trailing '/'"
            )
    release = registry["release"]
    if not isinstance(release, dict) or set(release) != {
        "workflow_role_marker",
        "required_workflow_roles",
    }:
        errors.append(f"{display_path(path)}: release policy has unsupported shape")
    else:
        marker = release["workflow_role_marker"]
        roles = release["required_workflow_roles"]
        if not isinstance(marker, str) or not marker:
            errors.append(f"{display_path(path)}: release.workflow_role_marker must be a string")
        if (
            not isinstance(roles, list)
            or not roles
            or any(not isinstance(role, str) or not role for role in roles)
            or len(roles) != len(set(roles))
        ):
            errors.append(
                f"{display_path(path)}: release.required_workflow_roles must be unique strings"
            )
    return registry


def expand_braces(pattern: str) -> list[str]:
    """Expand `{a,b}` alternation into the flat list of literal glob patterns."""

    match = BRACE_RE.search(pattern)
    if match is None:
        return [pattern]
    head, tail = pattern[: match.start()], pattern[match.end() :]
    expanded: list[str] = []
    for option in match.group(1).split(","):
        expanded.extend(expand_braces(f"{head}{option}{tail}"))
    return expanded


def glob_to_regex(pattern: str) -> re.Pattern[str]:
    """Translate one globset-style pattern into an anchored regex.

    Deliberately the same translation `scripts/check-workflow-boundaries.py`
    uses -- `**/` spans zero or more path components and a trailing `**` spans the
    rest of the path -- so the two gates cannot disagree about what a repository
    glob means.
    """

    parts: list[str] = []
    index = 0
    while index < len(pattern):
        char = pattern[index]
        if pattern.startswith("**/", index):
            parts.append(r"(?:[^/]+/)*")
            index += 3
        elif pattern.startswith("**", index):
            parts.append(r".*")
            index += 2
        elif char == "*":
            parts.append(r"[^/]*")
            index += 1
        elif char == "?":
            parts.append(r"[^/]")
            index += 1
        else:
            parts.append(re.escape(char))
            index += 1
    return re.compile("^" + "".join(parts) + "$")


def glob_matches_any(pattern: str, tracked: tuple[str, ...]) -> bool:
    """Return whether a rule-scope glob selects at least one tracked file."""

    matchers = [glob_to_regex(expansion) for expansion in expand_braces(pattern)]
    return any(matcher.match(candidate) for candidate in tracked for matcher in matchers)


def tracked_repository_files() -> tuple[str, ...] | None:
    """Return the tracked paths, or None when git cannot answer.

    A `None` skips the dead-scope half rather than guessing: an unanswerable
    question must not become a finding, and must not become a silent pass on the
    findings it *can* answer either.
    """

    try:
        completed = subprocess.run(
            ["git", "-C", str(REPO_ROOT), "ls-files", "-z"],
            check=True,
            capture_output=True,
            text=True,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    return tuple(entry for entry in completed.stdout.split("\0") if entry)


def display_path(path: Path) -> str:
    try:
        return str(path.relative_to(REPO_ROOT))
    except ValueError:
        return str(path)


def parse_scalar(value: str, line_number: int) -> object:
    value = value.strip()
    if not value:
        raise SubsetYamlError(f"line {line_number}: missing scalar value")
    if value.startswith('"'):
        try:
            parsed = json.loads(value)
        except json.JSONDecodeError as error:
            raise SubsetYamlError(f"line {line_number}: malformed double-quoted scalar: {error.msg}") from error
        if not isinstance(parsed, str):
            raise SubsetYamlError(f"line {line_number}: quoted metadata values must be strings")
        return parsed
    if value.startswith("'"):
        if len(value) < 2 or not value.endswith("'"):
            raise SubsetYamlError(f"line {line_number}: malformed single-quoted scalar")
        return value[1:-1].replace("''", "'")
    if value in {"true", "false"}:
        return value == "true"
    if value in {"null", "~"}:
        return None
    if value[0] in "[{&*!|>@`" or value.endswith(":"):
        raise SubsetYamlError(f"line {line_number}: unsupported YAML syntax")
    return value


def yaml_logical_lines(text: str) -> list[tuple[int, int, str]]:
    physical = text.splitlines()
    logical: list[tuple[int, int, str]] = []
    index = 0
    while index < len(physical):
        raw = physical[index]
        line_number = index + 1
        index += 1
        if not raw.strip() or raw.lstrip().startswith("#"):
            continue
        if "\t" in raw[: len(raw) - len(raw.lstrip())]:
            raise SubsetYamlError(f"line {line_number}: tabs are not allowed for indentation")
        indent = len(raw) - len(raw.lstrip(" "))
        if indent % 2:
            raise SubsetYamlError(f"line {line_number}: indentation must use two-space steps")
        content = raw[indent:].rstrip()

        match = KEY_VALUE_RE.match(content.removeprefix("- "))
        if match and match.group(2).lstrip().startswith('"'):
            prefix = content[: content.find(":") + 1]
            scalar = match.group(2).strip()
            while True:
                try:
                    json.loads(scalar)
                    break
                except json.JSONDecodeError as error:
                    if "Unterminated string" not in error.msg or index >= len(physical):
                        raise SubsetYamlError(
                            f"line {line_number}: malformed double-quoted scalar: {error.msg}"
                        ) from error
                    scalar += " " + physical[index].strip()
                    index += 1
            content = prefix + " " + scalar
        logical.append((line_number, indent, content))
    return logical


def parse_yaml_subset(text: str) -> object:
    """Parse mappings/lists/scalars used by SKILL.md and agents/openai.yaml."""

    lines = yaml_logical_lines(text)
    if not lines:
        raise SubsetYamlError("document is empty")

    def parse_block(index: int, indent: int) -> tuple[object, int]:
        if index >= len(lines) or lines[index][1] != indent:
            raise SubsetYamlError("invalid nested indentation")
        if lines[index][2].startswith("- "):
            return parse_list(index, indent)
        return parse_mapping(index, indent)

    def parse_mapping(index: int, indent: int) -> tuple[dict[str, object], int]:
        result: dict[str, object] = {}
        while index < len(lines):
            line_number, current_indent, content = lines[index]
            if current_indent < indent:
                break
            if current_indent > indent:
                raise SubsetYamlError(f"line {line_number}: unexpected indentation")
            if content.startswith("- "):
                break
            match = KEY_VALUE_RE.match(content)
            if not match:
                raise SubsetYamlError(f"line {line_number}: expected key: value")
            key, raw_value = match.groups()
            if key in result:
                raise SubsetYamlError(f"line {line_number}: duplicate key {key!r}")
            index += 1
            if raw_value.strip():
                result[key] = parse_scalar(raw_value, line_number)
            else:
                if index >= len(lines) or lines[index][1] != indent + 2:
                    raise SubsetYamlError(f"line {line_number}: key {key!r} needs a nested value")
                result[key], index = parse_block(index, indent + 2)
        return result, index

    def parse_list(index: int, indent: int) -> tuple[list[object], int]:
        result: list[object] = []
        while index < len(lines):
            line_number, current_indent, content = lines[index]
            if current_indent < indent:
                break
            if current_indent != indent or not content.startswith("- "):
                raise SubsetYamlError(f"line {line_number}: malformed list indentation")
            item = content[2:].strip()
            if not item:
                raise SubsetYamlError(f"line {line_number}: empty list items are unsupported")
            match = KEY_VALUE_RE.match(item)
            index += 1
            if not match:
                result.append(parse_scalar(item, line_number))
                continue
            key, raw_value = match.groups()
            entry: dict[str, object] = {}
            if raw_value.strip():
                entry[key] = parse_scalar(raw_value, line_number)
            else:
                if index >= len(lines) or lines[index][1] != indent + 2:
                    raise SubsetYamlError(f"line {line_number}: key {key!r} needs a nested value")
                entry[key], index = parse_block(index, indent + 2)
            if index < len(lines) and lines[index][1] == indent + 2 and not lines[index][2].startswith("- "):
                continuation, index = parse_mapping(index, indent + 2)
                duplicate = set(entry) & set(continuation)
                if duplicate:
                    raise SubsetYamlError(
                        f"line {line_number}: duplicate key {min(duplicate)!r}"
                    )
                entry.update(continuation)
            result.append(entry)
        return result, index

    parsed, final_index = parse_block(0, lines[0][1])
    if lines[0][1] != 0 or final_index != len(lines):
        line_number = lines[final_index][0] if final_index < len(lines) else lines[0][0]
        raise SubsetYamlError(f"line {line_number}: document must have one root mapping")
    return parsed


def load_yaml(path: Path, text: str, errors: list[str]) -> object | None:
    try:
        return parse_yaml_subset(text)
    except SubsetYamlError as error:
        errors.append(f"{display_path(path)}: invalid YAML: {error}")
        return None


def validate_frontmatter(skill_dir: Path, errors: list[str]) -> str | None:
    path = skill_dir / "SKILL.md"
    if not path.is_file():
        errors.append(f"{display_path(path)}: required file is missing")
        return None
    text = path.read_text(encoding="utf-8")
    if len(text.splitlines()) > 500:
        errors.append(f"{display_path(path)}: SKILL.md exceeds the 500-line ceiling")
    match = FRONTMATTER_RE.match(text)
    if not match:
        errors.append(f"{display_path(path)}: missing or malformed YAML frontmatter")
        return None
    if not text[match.end() :].strip():
        errors.append(f"{display_path(path)}: instruction body must not be empty")
    data = load_yaml(path, match.group(1), errors)
    if not isinstance(data, dict):
        errors.append(f"{display_path(path)}: frontmatter must be a mapping")
        return None
    unexpected = sorted(set(data) - FRONTMATTER_KEYS)
    if unexpected:
        errors.append(f"{display_path(path)}: unsupported frontmatter keys: {', '.join(unexpected)}")
    name = data.get("name")
    description = data.get("description")
    if not isinstance(name, str) or not re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", name):
        errors.append(f"{display_path(path)}: name must be non-empty hyphen-case")
        return None
    if len(name) > 64:
        errors.append(f"{display_path(path)}: name exceeds 64 characters")
    if name != skill_dir.name:
        errors.append(f"{display_path(path)}: frontmatter name {name!r} does not match directory")
    if not isinstance(description, str) or not description.strip():
        errors.append(f"{display_path(path)}: description must be a non-empty string")
    elif len(description) > 1024 or "<" in description or ">" in description:
        errors.append(
            f"{display_path(path)}: description must be at most 1024 characters and contain no angle brackets"
        )
    return name


def require_string(mapping: dict[object, object], key: str, path: Path, errors: list[str]) -> str | None:
    value = mapping.get(key)
    if not isinstance(value, str) or not value.strip():
        errors.append(f"{display_path(path)}: {key} must be a non-empty string")
        return None
    return value


def validate_openai_yaml(
    skill_dir: Path,
    skill_name: str | None,
    expected_implicit: bool | None,
    errors: list[str],
) -> None:
    path = skill_dir / "agents" / "openai.yaml"
    if not path.is_file():
        errors.append(f"{display_path(path)}: required file is missing")
        return
    data = load_yaml(path, path.read_text(encoding="utf-8"), errors)
    if not isinstance(data, dict):
        errors.append(f"{display_path(path)}: document must be a mapping")
        return
    unexpected_top = sorted(set(data) - TOP_LEVEL_OPENAI_KEYS)
    if unexpected_top:
        errors.append(f"{display_path(path)}: unsupported top-level keys: {', '.join(unexpected_top)}")
    interface = data.get("interface")
    if not isinstance(interface, dict):
        errors.append(f"{display_path(path)}: interface must be a mapping")
        return
    missing = sorted(REQUIRED_INTERFACE_KEYS - set(interface))
    unexpected = sorted(set(interface) - INTERFACE_KEYS)
    if missing:
        errors.append(f"{display_path(path)}: missing interface keys: {', '.join(missing)}")
    if unexpected:
        errors.append(f"{display_path(path)}: unsupported interface keys: {', '.join(unexpected)}")
    for key in sorted(set(interface) & INTERFACE_KEYS):
        require_string(interface, key, path, errors)
    short = interface.get("short_description")
    if isinstance(short, str) and not 25 <= len(short) <= 64:
        errors.append(f"{display_path(path)}: short_description must be 25-64 characters")
    prompt = interface.get("default_prompt")
    if skill_name and isinstance(prompt, str) and f"${skill_name}" not in prompt:
        errors.append(f"{display_path(path)}: default_prompt must mention ${skill_name}")
    color = interface.get("brand_color")
    if color is not None and (not isinstance(color, str) or not re.fullmatch(r"#[0-9A-Fa-f]{6}", color)):
        errors.append(f"{display_path(path)}: brand_color must be a six-digit hex color")
    assets_root = (skill_dir / "assets").resolve()
    for key in ("icon_small", "icon_large"):
        icon = interface.get(key)
        if not isinstance(icon, str):
            continue
        icon_path = Path(icon)
        resolved = (skill_dir / icon_path).resolve()
        if icon_path.is_absolute() or not resolved.is_relative_to(assets_root) or not resolved.is_file():
            errors.append(
                f"{display_path(path)}: {key} must be an existing relative file contained in assets/: {icon}"
            )
    policy = data.get("policy")
    if policy is not None:
        if not isinstance(policy, dict) or set(policy) - {"allow_implicit_invocation"}:
            errors.append(f"{display_path(path)}: policy has unsupported shape")
        elif "allow_implicit_invocation" in policy and not isinstance(policy["allow_implicit_invocation"], bool):
            errors.append(f"{display_path(path)}: allow_implicit_invocation must be boolean")
    implicit = policy.get("allow_implicit_invocation") if isinstance(policy, dict) else None
    if expected_implicit is not None and implicit is not expected_implicit:
        expected = str(expected_implicit).lower()
        errors.append(
            f"{display_path(path)}: {skill_name} must set allow_implicit_invocation: {expected}"
        )
    dependencies = data.get("dependencies")
    if dependencies is not None:
        if not isinstance(dependencies, dict) or set(dependencies) != {"tools"}:
            errors.append(f"{display_path(path)}: dependencies must contain only tools")
        elif not isinstance(dependencies["tools"], list):
            errors.append(f"{display_path(path)}: dependencies.tools must be a list")
        else:
            allowed = {"type", "value", "description", "transport", "url"}
            for index, tool in enumerate(dependencies["tools"]):
                if not isinstance(tool, dict) or set(tool) - allowed:
                    errors.append(f"{display_path(path)}: dependencies.tools[{index}] has unsupported shape")
                    continue
                for key in ("type", "value", "description"):
                    require_string(tool, key, path, errors)
                if tool.get("type") != "mcp":
                    errors.append(f"{display_path(path)}: dependencies.tools[{index}].type must be mcp")


REFERENCE_USE_RE = re.compile(r"!?\[([^\]]*)\]\[([^\]]*)\]")


def strip_inline_code(text: str) -> str:
    """Blank CommonMark-style code spans so examples are not treated as links."""

    output = list(text)
    index = 0
    while index < len(text):
        if text[index] != "`":
            index += 1
            continue
        run_end = index
        while run_end < len(text) and text[run_end] == "`":
            run_end += 1
        marker = text[index:run_end]
        close = text.find(marker, run_end)
        if close < 0:
            index = run_end
            continue
        for position in range(index, close + len(marker)):
            output[position] = " "
        index = close + len(marker)
    return "".join(output)


def markdown_destination(raw: str) -> str:
    """Return a destination while discarding an optional CommonMark link title."""

    raw = raw.strip()
    if not raw:
        return ""
    if raw.startswith("<"):
        escaped = False
        for index, char in enumerate(raw[1:], start=1):
            if escaped:
                escaped = False
            elif char == "\\":
                escaped = True
            elif char == ">":
                return raw[1:index]
        return raw

    depth = 0
    escaped = False
    for index, char in enumerate(raw):
        if escaped:
            escaped = False
            continue
        if char == "\\":
            escaped = True
        elif char == "(":
            depth += 1
        elif char == ")" and depth:
            depth -= 1
        elif char.isspace() and depth == 0:
            return raw[:index]
    return raw


def markdown_links(text: str) -> list[str]:
    """Extract inline and reference link/image destinations deterministically."""

    links: list[str] = []
    index = 0
    while True:
        marker = text.find("](", index)
        if marker < 0:
            break
        cursor = marker + 2
        depth = 1
        end = cursor
        while end < len(text) and depth:
            char = text[end]
            if char == "\\":
                end += 2
                continue
            if char == "(":
                depth += 1
            elif char == ")":
                depth -= 1
            end += 1
        if depth == 0:
            destination = markdown_destination(text[cursor : end - 1])
            if destination:
                links.append(destination)
            index = end
        else:
            index = marker + 2

    definitions: dict[str, str] = {}
    for line in text.splitlines():
        indent = len(line) - len(line.lstrip(" "))
        if indent > 3:
            continue
        definition = line[indent:]
        if not definition.startswith("["):
            continue
        separator = definition.find("]:", 1)
        if separator < 0:
            continue
        label = " ".join(definition[1:separator].lower().split())
        destination = markdown_destination(definition[separator + 2 :].lstrip(" \t"))
        if not label:
            continue
        if destination:
            definitions[label] = destination
            links.append(destination)
    for match in REFERENCE_USE_RE.finditer(text):
        label_text = match.group(2) or match.group(1)
        label = " ".join(label_text.lower().split())
        destination = definitions.get(label)
        if destination:
            links.append(destination)
    return links


def markdown_anchors(text: str) -> set[str]:
    anchors = set(EXPLICIT_ANCHOR_RE.findall(text))
    counts: dict[str, int] = {}
    for line in FENCE_RE.sub("", text).splitlines():
        level = 0
        while level < min(6, len(line)) and line[level] == "#":
            level += 1
        if level == 0 or level >= len(line) or line[level] not in " \t":
            continue
        heading = line[level:].lstrip(" \t").rstrip()
        closing_start = len(heading)
        while closing_start > 0 and heading[closing_start - 1] == "#":
            closing_start -= 1
        if closing_start > 0 and closing_start < len(heading) and heading[closing_start - 1].isspace():
            heading = heading[:closing_start].rstrip()
        heading = re.sub(r"<[^>]+>", "", heading.lower())
        heading = heading.replace("`", "").replace("*", "").replace("~", "")
        slug = "".join(char for char in heading if char.isalnum() or char in "-_" or char.isspace())
        slug = re.sub(r"\s", "-", slug)
        duplicate = counts.get(slug, 0)
        counts[slug] = duplicate + 1
        anchors.add(slug if duplicate == 0 else f"{slug}-{duplicate}")
    return anchors


def validate_markdown(skill_dir: Path, allowed_root: Path, errors: list[str]) -> None:
    repo_root = allowed_root.resolve()
    for path in sorted(skill_dir.rglob("*.md")):
        text = path.read_text(encoding="utf-8")
        if "references" in path.relative_to(skill_dir).parts and len(text.splitlines()) > 100:
            first_lines = "\n".join(text.splitlines()[:40])
            if not TOC_RE.search(first_lines):
                errors.append(
                    f"{display_path(path)}: references over 100 lines need a Contents section in the first 40 lines"
                )
        searchable = strip_inline_code(FENCE_RE.sub("", text))
        for raw_target in markdown_links(searchable):
            target = raw_target.strip()
            if not target or EXTERNAL_SCHEME_RE.match(target):
                continue
            file_part, separator, fragment = target.partition("#")
            file_part = unquote(file_part.split("?", 1)[0])
            target_path = path if not file_part else path.parent / file_part
            resolved = target_path.resolve()
            if Path(file_part).is_absolute() or not resolved.is_relative_to(repo_root):
                errors.append(f"{display_path(path)}: local link escapes the repository: {target!r}")
                continue
            if not resolved.is_file():
                errors.append(f"{display_path(path)}: broken local file/image link {target!r}")
                continue
            if separator and resolved.suffix.lower() == ".md":
                anchors = markdown_anchors(resolved.read_text(encoding="utf-8"))
                decoded_fragment = unquote(fragment)
                if decoded_fragment not in anchors:
                    errors.append(f"{display_path(path)}: broken Markdown anchor {target!r}")


def validate_rules(
    rules_root: Path, tracked_files: tuple[str, ...] | None = None
) -> list[str]:
    """Validate that every rule file declares the scope the agent actually honors.

    Four findings, all silent without this check:

    * a rule that is neither path-scoped nor explicitly global has an unstated
      scope, so nobody can tell from the file whether it reaches a given request;
    * a rule carrying an unrecognized scoping key such as Cursor's ``globs:``
      loads for *every* request while reading as if it were narrow;
    * a rule carrying both a ``paths:`` list and the global marker states its
      scope twice, and the two statements contradict each other, so the file
      cannot be read as authoritative either way;
    * a ``paths:`` glob matching no tracked file is dead scope -- it reads as
      coverage while selecting nothing, which is how a rename silently narrows a
      rule.

    `tracked_files` is injected by the self-tests; production passes ``None`` and
    the tracked set is read from git.
    """

    errors: list[str] = []
    if not rules_root.is_dir():
        return [f"{display_path(rules_root)}: rules root is missing"]
    rule_files = sorted(rules_root.glob("*.md"))
    if not rule_files:
        return [f"{display_path(rules_root)}: no rule files found"]
    tracked = tracked_repository_files() if tracked_files is None else tracked_files
    for path in rule_files:
        text = path.read_text(encoding="utf-8")
        match = FRONTMATTER_RE.match(text)
        body = text[match.end() :] if match else text
        data: object = {}
        if match:
            data = load_yaml(path, match.group(1), errors)
            if not isinstance(data, dict):
                errors.append(f"{display_path(path)}: frontmatter must be a mapping")
                continue
        for key in UNRECOGNIZED_SCOPE_KEYS:
            if key in data:
                errors.append(
                    f"{display_path(path)}: `{key}:` is not a scoping key the agent "
                    f"recognizes, so this rule loads for every request while reading as "
                    f"if it were scoped; use a `{RULE_SCOPE_KEY}:` list or drop the key "
                    f"and add the global marker"
                )
        if RULE_SCOPE_KEY in data:
            scope = data[RULE_SCOPE_KEY]
            if (
                not isinstance(scope, list)
                or not scope
                or any(not isinstance(value, str) or not value.strip() for value in scope)
            ):
                errors.append(
                    f"{display_path(path)}: `{RULE_SCOPE_KEY}:` must be a non-empty list "
                    "of glob strings"
                )
                continue
            if GLOBAL_RULE_MARKER in body:
                errors.append(
                    f"{display_path(path)}: declares a `{RULE_SCOPE_KEY}:` list *and* "
                    f"carries the `{GLOBAL_RULE_MARKER}` marker, so its scope is stated "
                    "twice and the two statements disagree; remove the marker or remove "
                    f"the `{RULE_SCOPE_KEY}:` list"
                )
            if tracked is not None:
                for glob in scope:
                    if not glob_matches_any(glob, tracked):
                        errors.append(
                            f"{display_path(path)}: `{RULE_SCOPE_KEY}:` glob {glob!r} "
                            "matches no tracked file, so that scope entry is dead and "
                            "reads as coverage while selecting nothing; re-key it or "
                            "drop it"
                        )
            continue
        if GLOBAL_RULE_MARKER not in body:
            errors.append(
                f"{display_path(path)}: declares no `{RULE_SCOPE_KEY}:` list and carries "
                f"no `{GLOBAL_RULE_MARKER}` marker, so its scope is unstated; add the "
                "list or mark the file global on purpose"
            )
    return sorted(set(errors))


def skill_description(skill_dir: Path) -> str | None:
    """The frontmatter description of one skill, or None when it cannot be read."""

    path = skill_dir / "SKILL.md"
    try:
        text = path.read_text(encoding="utf-8")
    except OSError:
        return None
    match = FRONTMATTER_RE.match(text)
    if not match:
        return None
    data = load_yaml(path, match.group(1), [])
    if not isinstance(data, dict):
        return None
    description = data.get("description")
    return description if isinstance(description, str) else None


def validate_data_safety_triggers(skills_root: Path, registry: dict[str, object]) -> list[str]:
    """Keep the machine form of the data-safety triggers inside the skill's own description.

    The review-lens routing (`scripts/agent-topology.py review-lenses`) reads
    the `[data_safety]` table; the skill's description is what agents read.
    Each path suffix's last component (as `<name>/`) and each pattern's
    keyword must appear in that description, so the two cannot drift apart.
    """

    policy = registry.get("data_safety")
    if not isinstance(policy, dict) or not isinstance(policy.get("skill"), str) or not policy["skill"].strip():
        return []
    where = display_path(skills_root / REGISTRY_FILENAME)
    description = skill_description(skills_root / policy["skill"])
    if description is None:
        return [f"{where}: data_safety.skill has no readable description: {policy['skill']}"]
    errors: list[str] = []
    suffixes = policy.get("path_suffixes")
    if isinstance(suffixes, list):
        for suffix in suffixes:
            if isinstance(suffix, str) and suffix.strip():
                path = PurePosixPath(suffix)
                short = path.parent.name if path.name == "src" and path.parent.name else path.name
                if f"{short}/" not in description:
                    errors.append(
                        f"{where}: data_safety path suffix {suffix!r} is not named in the {policy['skill']} description"
                    )
    patterns = policy.get("content_patterns")
    if isinstance(patterns, list):
        for entry in patterns:
            if isinstance(entry, dict) and isinstance(entry.get("keyword"), str) and entry["keyword"].strip():
                if entry["keyword"] not in description:
                    errors.append(
                        f"{where}: data_safety keyword {entry['keyword']!r} is not in the {policy['skill']} description"
                    )
    return errors


def validate_architecture_triggers(skills_root: Path, registry: dict[str, object]) -> list[str]:
    """Keep `[architecture].path_suffixes` aligned with the `rust-hex-arch` description."""

    policy = registry.get("architecture")
    if not isinstance(policy, dict) or not isinstance(policy.get("skill"), str) or not policy["skill"].strip():
        return []
    where = display_path(skills_root / REGISTRY_FILENAME)
    description = skill_description(skills_root / policy["skill"])
    if description is None:
        return [f"{where}: architecture.skill has no readable description: {policy['skill']}"]
    errors: list[str] = []
    suffixes = policy.get("path_suffixes")
    if isinstance(suffixes, list):
        for suffix in suffixes:
            if isinstance(suffix, str) and suffix.strip():
                path = PurePosixPath(suffix)
                short = path.parent.name if path.name == "src" and path.parent.name else path.name
                if f"{short}/" not in description:
                    errors.append(
                        f"{where}: architecture path suffix {suffix!r} is not named in the {policy['skill']} description"
                    )
    return errors


def validate_skills(skills_root: Path) -> list[str]:
    errors: list[str] = []
    if not skills_root.is_dir():
        return [f"{display_path(skills_root)}: skills root is missing"]
    registry = load_policy_registry(skills_root, errors)
    if registry is None:
        return sorted(set(errors))
    prefixes = tuple(registry["excluded_prefixes"])
    skill_dirs = sorted(
        (path for path in skills_root.iterdir() if path.is_dir() and not path.name.startswith(prefixes)),
        key=lambda path: path.name,
    )
    if not skill_dirs:
        return [f"{display_path(skills_root)}: no maintained agent skills found"]
    skill_names = {path.name for path in skill_dirs}
    implicit = registry["implicit_invocation"]
    performance = registry["performance"]
    registered_names = {
        *implicit,
        performance["umbrella"],
        *performance["leaves"],
    }
    data_safety_skill = registry["data_safety"].get("skill") if isinstance(registry["data_safety"], dict) else None
    if isinstance(data_safety_skill, str) and data_safety_skill:
        registered_names.add(data_safety_skill)
    architecture_skill = registry["architecture"].get("skill") if isinstance(registry["architecture"], dict) else None
    if isinstance(architecture_skill, str) and architecture_skill:
        registered_names.add(architecture_skill)
    for missing in sorted(registered_names - skill_names):
        errors.append(
            f"{display_path(skills_root / REGISTRY_FILENAME)}: registered skill is missing: {missing}"
        )
    umbrella = performance["umbrella"]
    if implicit.get(umbrella) is not True:
        errors.append(
            f"{display_path(skills_root / REGISTRY_FILENAME)}: performance umbrella must allow implicit invocation"
        )
    for leaf in performance["leaves"]:
        if implicit.get(leaf) is not False:
            errors.append(
                f"{display_path(skills_root / REGISTRY_FILENAME)}: performance leaf must disable implicit invocation: {leaf}"
            )
    errors.extend(validate_data_safety_triggers(skills_root, registry))
    errors.extend(validate_architecture_triggers(skills_root, registry))
    allowed_root = REPO_ROOT if skills_root.resolve() == DEFAULT_SKILLS_ROOT.resolve() else skills_root
    for skill_dir in skill_dirs:
        skill_name = validate_frontmatter(skill_dir, errors)
        validate_openai_yaml(skill_dir, skill_name, implicit.get(skill_name), errors)
        validate_markdown(skill_dir, allowed_root, errors)
    if skills_root.resolve() == DEFAULT_SKILLS_ROOT.resolve():
        for relative in registry["filesystem_contract"]["paths"]:
            if not (REPO_ROOT / relative).is_file():
                errors.append(
                    f"{display_path(skills_root / REGISTRY_FILENAME)}: filesystem contract path is missing: {relative}"
                )
    return sorted(set(errors))


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skills-root", type=Path, default=DEFAULT_SKILLS_ROOT)
    parser.add_argument("--rules-root", type=Path, default=DEFAULT_RULES_ROOT)
    parser.add_argument("--print-filesystem-contract-paths", action="store_true")
    args = parser.parse_args(argv)
    if args.print_filesystem_contract_paths:
        errors: list[str] = []
        registry = load_policy_registry(args.skills_root.resolve(), errors)
        if registry is None or errors:
            for error in errors:
                print(error, file=sys.stderr)
            return 1
        print("\n".join(registry["filesystem_contract"]["paths"]))
        return 0
    errors = validate_skills(args.skills_root.resolve())
    rule_errors = validate_rules(args.rules_root.resolve())
    if errors or rule_errors:
        print("Agent guidance validation failed:", file=sys.stderr)
        for error in [*errors, *rule_errors]:
            print(f"- {error}", file=sys.stderr)
        return 1
    registry_errors: list[str] = []
    registry = load_policy_registry(args.skills_root.resolve(), registry_errors)
    if registry is None or registry_errors:
        for error in registry_errors:
            print(error, file=sys.stderr)
        return 1
    prefixes = tuple(registry["excluded_prefixes"])
    count = sum(
        1
        for path in args.skills_root.iterdir()
        if path.is_dir()
        and not path.name.startswith(prefixes)
    )
    rule_count = len(sorted(args.rules_root.resolve().glob("*.md")))
    print(f"Validated {count} maintained agent skills and {rule_count} rule files.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
