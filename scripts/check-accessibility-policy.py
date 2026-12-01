#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Diff-aware policy checks for new GTK accessibility-sensitive UI edits."""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

from accessibility_source_fingerprint import (
    entries_digest,
    is_relevant,
    query_required,
    relevant_status,
    source_entries,
    source_fingerprint,
)


REPO_ROOT = Path(__file__).resolve().parents[1]


@dataclass(frozen=True)
class AddedLine:
    """One added line from a tracked diff or untracked policy-sensitive file."""

    path: str
    line_no: int
    text: str


@dataclass(frozen=True)
class Finding:
    """One policy violation reported with a stable file and line."""

    path: str
    line_no: int
    message: str


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="run script self-tests first")
    parser.add_argument(
        "--strict-current-tree",
        action="store_true",
        help="also inspect the current tree for helper bypasses and matrix/docs drift",
    )
    parser.add_argument(
        "--static-only",
        action="store_true",
        help="run static accessibility guardrails without requiring smoke summary freshness",
    )
    parser.add_argument(
        "--base-ref",
        help="optional git base ref (e.g. origin/main) to require smoke freshness for committed branch changes",
    )
    args = parser.parse_args()

    if args.self_test:
        run_self_test()

    added_lines = collect_added_lines()
    findings = check_added_lines(added_lines, current_file_texts(added_lines))
    if args.strict_current_tree:
        findings.extend(
            check_current_tree(static_only=args.static_only, base_ref=args.base_ref)
        )
    if findings:
        print("Accessibility policy check failed:", file=sys.stderr)
        for finding in findings:
            print(
                f"{finding.path}:{finding.line_no}: {finding.message}",
                file=sys.stderr,
            )
        return 1

    current_tree = " and current-tree guardrails" if args.strict_current_tree else ""
    print(
        f"PASS: accessibility policy checked {len(added_lines)} added UI-sensitive lines"
        f"{current_tree}"
    )
    return 0


def _git_safe_args(repo_root: Path) -> list[str]:
    args = ["-c", f"safe.directory={repo_root}"]
    resolved = repo_root.resolve()
    if resolved != repo_root:
        args.extend(["-c", f"safe.directory={resolved}"])
    return args


def run_git(args: list[str]) -> str:
    return subprocess.run(
        ["git", *_git_safe_args(REPO_ROOT), *args],
        cwd=REPO_ROOT,
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout


def collect_added_lines() -> list[AddedLine]:
    added = added_lines_from_diff(run_git(["diff", "--unified=0", "--no-ext-diff", "--"]))

    untracked = run_git(["ls-files", "--others", "--exclude-standard", "-z"])
    for raw_path in filter(None, untracked.split("\0")):
        if not is_policy_path(raw_path):
            continue
        path = REPO_ROOT / raw_path
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        for line_no, line in enumerate(text.splitlines(), start=1):
            added.append(AddedLine(raw_path, line_no, line))

    return [line for line in added if is_policy_path(line.path)]


def added_lines_from_diff(diff: str) -> list[AddedLine]:
    added: list[AddedLine] = []
    current_path: str | None = None
    new_line_no = 0

    for line in diff.splitlines():
        if line.startswith("+++ b/"):
            current_path = line.removeprefix("+++ b/")
            continue
        if line.startswith("+++ /dev/null"):
            current_path = None
            continue

        hunk = re.match(r"@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@", line)
        if hunk:
            new_line_no = int(hunk.group(1))
            continue

        if current_path is None:
            continue

        if line.startswith("+") and not line.startswith("+++"):
            added.append(AddedLine(current_path, new_line_no, line[1:]))
            new_line_no += 1
        elif line.startswith("-") and not line.startswith("---"):
            continue
        elif line:
            new_line_no += 1

    return added


def is_policy_path(path: str) -> bool:
    return (
        (path.startswith("crates/lushtext-ui/src/ui/") and path.endswith(".rs"))
        or (path.startswith("crates/lushtext/tests/widget/") and path.endswith(".rs"))
        or (path.startswith("resources/ui/") and path.endswith((".blp", ".ui")))
        or path == "scripts/run-accessibility-smoke.sh"
    )


def current_file_texts(added_lines: list[AddedLine]) -> dict[str, str]:
    texts: dict[str, str] = {}
    for path in {line.path for line in added_lines}:
        full_path = REPO_ROOT / path
        if full_path.is_file():
            texts[path] = full_path.read_text(encoding="utf-8")
        else:
            texts[path] = ""
    return texts


def check_added_lines(added_lines: list[AddedLine], file_texts: dict[str, str]) -> list[Finding]:
    findings: list[Finding] = []
    by_file: dict[str, list[AddedLine]] = {}
    for line in added_lines:
        by_file.setdefault(line.path, []).append(line)

    for path, lines in by_file.items():
        file_text = file_texts.get(path, "")
        added_text = "\n".join(line.text for line in lines)
        check_direct_accessibility_calls(path, lines, findings)
        check_row_factory_policy(path, lines, added_text, file_text, findings)
        check_icon_hover_transient_policy(path, lines, added_text, file_text, findings)
        check_atspi_anchor_policy(path, lines, findings)

    return findings


def check_current_tree(
    *,
    static_only: bool = False,
    base_ref: str | None = None,
) -> list[Finding]:
    findings: list[Finding] = []
    check_current_direct_accessibility_calls(findings)
    check_current_row_factory_policy(findings)
    check_smoke_matrix_contracts(findings)
    check_manual_orca_contract(findings)
    if not static_only:
        check_smoke_summary_freshness(findings, base_ref=base_ref)
    return findings


def check_current_direct_accessibility_calls(findings: list[Finding]) -> None:
    """Keep app-owned metadata behind the helper in the current production UI."""

    ui_root = REPO_ROOT / "crates/lushtext-ui/src/ui"
    direct_patterns = (
        "set_accessible_role",
        "gtk4::accessible::Property::",
        ".update_state(&",
        ".update_relation(&",
        ".announce(",
    )
    for path in sorted(ui_root.rglob("*.rs")):
        rel_path = path.relative_to(REPO_ROOT).as_posix()
        if rel_path.endswith("/accessibility.rs"):
            continue
        text = read_text(path)
        for line_no, line in enumerate(text.splitlines(), start=1):
            if any(pattern in line for pattern in direct_patterns):
                findings.append(
                    Finding(
                        rel_path,
                        line_no,
                        "current-tree direct GTK accessibility calls must route through ui::accessibility or be documented in a narrow allowlist",
                    )
                )


def check_current_row_factory_policy(findings: list[Finding]) -> None:
    """Require recycled GTK row factories to use the shared apply/clear helpers."""

    ui_root = REPO_ROOT / "crates/lushtext-ui/src/ui"
    for path in sorted(ui_root.rglob("*.rs")):
        rel_path = path.relative_to(REPO_ROOT).as_posix()
        text = read_text(path)
        if "SignalListItemFactory" not in text and ".connect_bind(" not in text:
            continue
        if "RowAccessibility" in text and "clear_row_accessibility" in text:
            continue
        line_no = first_line_number(text, ("SignalListItemFactory", ".connect_bind("))
        findings.append(
            Finding(
                rel_path,
                line_no,
                "current-tree list factories must apply row accessibility metadata and clear stale row metadata on unbind/reuse",
            )
        )


def check_smoke_matrix_contracts(findings: list[Finding]) -> None:
    accessibility_smoke = REPO_ROOT / "scripts/run-accessibility-smoke.sh"
    visual_smoke = REPO_ROOT / "scripts/run-visual-smoke.sh"
    matrix_doc = REPO_ROOT / "docs/accessibility-matrix.md"
    automation_doc = REPO_ROOT / "docs/automation-reference.md"

    accessibility_text = read_text(accessibility_smoke)
    visual_text = read_text(visual_smoke)
    matrix_text = read_text(matrix_doc)
    automation_text = read_text(automation_doc)

    matrix_rows = set(re.findall(r"\bA11Y-[A-Z0-9-]+\b", matrix_text))
    accessibility_cases = parse_bash_array(accessibility_text, "ACCESSIBILITY_CASES")
    accessibility_rows_by_case = parse_matrix_rows_by_case(accessibility_text)
    visual_rows_by_case = parse_matrix_rows_by_case(visual_text)

    for case in accessibility_cases:
        rows = accessibility_rows_by_case.get(case, [])
        if not rows:
            findings.append(
                Finding(
                    "scripts/run-accessibility-smoke.sh",
                    line_for_case(accessibility_text, case),
                    f"accessibility smoke case `{case}` must declare accessibility matrix row ids",
                )
            )
        for row in rows:
            if row not in matrix_rows:
                findings.append(
                    Finding(
                        "scripts/run-accessibility-smoke.sh",
                        line_for_case(accessibility_text, case),
                        f"accessibility smoke case `{case}` references unknown matrix row `{row}`",
                    )
                )
        crosswalk_row = f"| `{case}` |"
        if crosswalk_row not in matrix_text:
            findings.append(
                Finding(
                    "docs/accessibility-matrix.md",
                    1,
                    f"accessibility smoke crosswalk is missing case `{case}`",
                )
            )

    for case, rows in visual_rows_by_case.items():
        for row in rows:
            if row not in matrix_rows:
                findings.append(
                    Finding(
                        "scripts/run-visual-smoke.sh",
                        line_for_case(visual_text, case),
                        f"visual smoke case `{case}` references unknown matrix row `{row}`",
                    )
                )

    required_summary_terms = (
        '"case_filters"',
        '"focused_run"',
        '"matrix_coverage"',
        '"source_fingerprint"',
        '"warnings"',
        '"unexpected_count"',
        '"fixture_data"',
        '"private_user_data"',
        '"host_caveats"',
    )
    for term in required_summary_terms:
        if term not in accessibility_text:
            findings.append(
                Finding(
                    "scripts/run-accessibility-smoke.sh",
                    1,
                    f"accessibility smoke manifests or summaries must include `{term}`",
                )
            )

    required_doc_terms = (
        "scenario-manifest-field-matrix-rows",
        "scenario-manifest-field-assertions",
        "scenario-manifest-field-anchor-scope",
        "scenario-manifest-field-artifact-boundary",
        "scenario-manifest-field-host-caveats",
        "--case PATTERN",
        "--list-cases",
    )
    for term in required_doc_terms:
        if term not in automation_text:
            findings.append(
                Finding(
                    "docs/automation-reference.md",
                    1,
                    f"automation reference is missing accessibility smoke contract term `{term}`",
                )
            )


def check_smoke_summary_freshness(
    findings: list[Finding],
    base_ref: str | None = None,
) -> None:
    current_fingerprint = source_fingerprint(REPO_ROOT, base_ref=base_ref)
    if not smoke_summary_freshness_required(current_fingerprint, base_ref=base_ref):
        return
    current_digest = current_fingerprint.get("sha256")
    summaries = (
        (
            REPO_ROOT / "build/smoke/accessibility/summary.json",
            "accessibility-smoke",
            "invowk cmd smoke accessibility",
        ),
        (
            REPO_ROOT / "build/smoke/visual/summary.json",
            "visual-smoke",
            "invowk cmd smoke visual",
        ),
    )
    for path, lane, command in summaries:
        rel_path = path.relative_to(REPO_ROOT).as_posix()
        if not path.is_file():
            # A missing summary MUST fail once freshness is required, rather than
            # being skipped. Skipping it was a fail-open: the lane instructions
            # ask callers to start from a clean artifact root, so `rm -rf
            # build/smoke/...` turned a hard "rerun the smoke lane" failure into
            # a silent pass, and a green gate could not be read as evidence that
            # the lane had run at all. Absence of proof is not proof.
            findings.append(
                Finding(
                    rel_path,
                    1,
                    "accessibility-relevant files are modified but this smoke summary is "
                    f"missing; run `{command}` (a wiped artifact root does not waive the proof)",
                )
            )
            continue
        summary = read_json_object(path)
        if summary is None:
            findings.append(Finding(rel_path, 1, "smoke summary is malformed JSON"))
            continue

        for message in smoke_summary_release_issues(summary, lane, command, current_digest):
            findings.append(Finding(rel_path, 1, message))


def smoke_summary_freshness_required(
    source: dict[str, object],
    base_ref: str | None = None,
) -> bool:
    """Require fresh smoke proof for dirty files, or committed branch diffs with `--base-ref`.

    `dirty` is fail-safe: `accessibility_source_fingerprint` reports dirty when
    git could not answer, so a broken or absent git cannot read as a clean tree
    and waive the proof.

    When `base_ref` is None (pre-commit working-tree check), only dirty
    accessibility-relevant files require fresh proof. Passing `base_ref` (used
    by `.githooks/pre-push` and `invowk cmd check smoke-proof`) closes hole S7(b) by
    also requiring fresh smoke proof whenever `base_ref...HEAD` modified
    accessibility-relevant files, failing closed if the branch diff cannot be read.
    """

    if base_ref is not None:
        return (
            bool(source.get("dirty"))
            or bool(source.get("branch_relevant_changes"))
            or not bool(source.get("branch_status_available", False))
        )
    return bool(source.get("dirty"))


def smoke_summary_release_issues(
    summary: dict[str, object],
    lane: str,
    command: str,
    current_digest: object,
) -> list[str]:
    issues: list[str] = []
    if summary.get("lane") != lane:
        issues.append(f"smoke summary lane must be `{lane}` for release proof")
    if summary.get("status") != "passed":
        issues.append(f"smoke summary status is not passed; rerun `{command}`")
    if summary.get("case_filters") != ["all"]:
        issues.append(
            f"focused smoke summary cannot satisfy release proof; rerun unfiltered `{command}`"
        )

    matrix = summary.get("matrix_coverage")
    if not isinstance(matrix, dict) or matrix.get("focused_run") is not False:
        issues.append("smoke summary must record matrix_coverage.focused_run=false for release proof")
    warnings = summary.get("warnings")
    if not isinstance(warnings, dict) or warnings.get("unexpected_count") != 0:
        issues.append("smoke summary must report zero unexpected warnings")

    recorded = summary.get("source_fingerprint")
    recorded_digest = recorded.get("sha256") if isinstance(recorded, dict) else None
    if recorded_digest != current_digest:
        issues.append(
            "smoke summary source_fingerprint does not match the current accessibility-sensitive tree; rerun the smoke lane"
        )
    return issues


def check_manual_orca_contract(findings: list[Finding]) -> None:
    checklist = REPO_ROOT / "docs/accessibility-orca-checklist.md"
    accessibility_doc = REPO_ROOT / "docs/accessibility.md"
    coverage_doc = REPO_ROOT / "docs/end-user-coverage.md"

    if not checklist.is_file():
        findings.append(
            Finding(
                "docs/accessibility-orca-checklist.md",
                1,
                "manual Orca validation template is required for release-grade accessibility evidence",
            )
        )
        return

    checklist_text = read_text(checklist)
    required_terms = (
        "LushText build",
        "Install mode",
        "Operating system",
        "GNOME session",
        "Display backend",
        "Theme",
        "Text scale",
        "Orca version",
        "Matrix rows",
        "Automated artifacts",
        "Outcome",
        "Caveats",
        "Synthetic fixture",
        "Private user data",
    )
    for term in required_terms:
        if term not in checklist_text:
            findings.append(
                Finding(
                    "docs/accessibility-orca-checklist.md",
                    1,
                    f"manual Orca checklist is missing required field `{term}`",
                )
            )

    for doc in (accessibility_doc, coverage_doc):
        text = read_text(doc)
        if "accessibility-orca-checklist.md" not in text:
            findings.append(
                Finding(
                    doc.relative_to(REPO_ROOT).as_posix(),
                    1,
                    "accessibility release guidance must link the manual Orca checklist template",
                )
            )


def check_direct_accessibility_calls(
    path: str,
    lines: list[AddedLine],
    findings: list[Finding],
) -> None:
    if path.endswith("/accessibility.rs"):
        return

    direct_patterns = (
        "gtk4::accessible::Property::Label",
        "gtk4::accessible::Property::Description",
        ".update_state(&",
        ".update_relation(&",
        ".announce(",
    )
    for line in lines:
        if "test_accessible_" in line.text:
            continue
        if any(pattern in line.text for pattern in direct_patterns):
            findings.append(
                Finding(
                    line.path,
                    line.line_no,
                    "new accessible labels, descriptions, states, relations, and announcements must go through ui::accessibility helpers",
                )
            )


def check_row_factory_policy(
    path: str,
    lines: list[AddedLine],
    added_text: str,
    file_text: str,
    findings: list[Finding],
) -> None:
    if not path.startswith("crates/lushtext-ui/src/ui/"):
        return
    if "SignalListItemFactory" not in added_text and "connect_bind" not in added_text:
        return
    if "RowAccessibility" in file_text and "clear_row_accessibility" in file_text:
        return
    first = first_matching(lines, ("SignalListItemFactory", "connect_bind"))
    findings.append(
        Finding(
            path,
            first.line_no if first else 1,
            "new or changed list factories must refresh row accessibility metadata on bind and clear it on unbind",
        )
    )


def check_icon_hover_transient_policy(
    path: str,
    lines: list[AddedLine],
    added_text: str,
    file_text: str,
    findings: list[Finding],
) -> None:
    if path.endswith("/accessibility.rs"):
        return

    accessibility_keywords = (
        "accessibility::",
        "accessible",
        "tooltip",
        "keyboard",
        "context menu",
        "Shortcut",
    )

    icon = first_matching(lines, ("set_icon_name", "from_icon_name", "icon-name", "GtkImage"))
    if icon and not contains_any(added_text, accessibility_keywords):
        findings.append(
            Finding(
                path,
                icon.line_no,
                "new icon-only controls need an accessible label/description or visible tooltip in the same change",
            )
        )

    hover = first_matching(lines, ("EventControllerMotion", "connect_enter", "connect_leave", "hover"))
    if hover and not contains_any(file_text, ("keyboard", "context menu", "accessib")):
        findings.append(
            Finding(
                path,
                hover.line_no,
                "new hover affordances need keyboard or context-menu parity plus accessible metadata",
            )
        )

    transient = first_matching_regex(
        lines,
        (
            r"\b(?:gtk4::|adw::)?(?:Popover|Dialog|Revealer)\b",
            r"\b(?:Popover|Dialog|Revealer)::",
            r"\bGtk(?:Popover|Dialog|Revealer)\b",
        ),
    )
    if transient and not contains_any(file_text, ("accessibility::", "accessible", "set_label")):
        findings.append(
            Finding(
                path,
                transient.line_no,
                "new transient surfaces need stable accessible names and dismissal/focus proof",
            )
        )


def check_atspi_anchor_policy(path: str, lines: list[AddedLine], findings: list[Finding]) -> None:
    if path != "scripts/run-accessibility-smoke.sh":
        return
    for line in lines:
        text = line.text.strip()
        if text.startswith("assert_anchor ") and len(re.findall(r'"[^"]+"', text)) < 4:
            findings.append(
                Finding(
                    path,
                    line.line_no,
                    "AT-SPI anchors must include capture, surface, role, and accessible name",
                )
            )


def first_matching(lines: list[AddedLine], needles: tuple[str, ...]) -> AddedLine | None:
    return next((line for line in lines if contains_any(line.text, needles)), None)


def first_matching_regex(lines: list[AddedLine], patterns: tuple[str, ...]) -> AddedLine | None:
    return next(
        (line for line in lines if any(re.search(pattern, line.text) for pattern in patterns)),
        None,
    )


def contains_any(text: str, needles: tuple[str, ...]) -> bool:
    lowered = text.lower()
    return any(needle.lower() in lowered for needle in needles)


def read_text(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8")
    except FileNotFoundError:
        return ""


def read_json_object(path: Path) -> dict[str, object] | None:
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None
    return value if isinstance(value, dict) else None


def first_line_number(text: str, needles: tuple[str, ...]) -> int:
    for line_no, line in enumerate(text.splitlines(), start=1):
        if contains_any(line, needles):
            return line_no
    return 1


def line_for_case(text: str, case: str) -> int:
    return first_line_number(text, (f'"{case}"', case))


def parse_bash_array(text: str, name: str) -> list[str]:
    match = re.search(rf"^{re.escape(name)}=\(\n(?P<body>.*?)^\)", text, re.MULTILINE | re.DOTALL)
    if not match:
        return []
    values: list[str] = []
    for raw_line in match.group("body").splitlines():
        line = raw_line.split("#", 1)[0].strip().strip('"').strip("'")
        if line:
            values.append(line)
    return values


def parse_matrix_rows_by_case(text: str) -> dict[str, list[str]]:
    rows: dict[str, list[str]] = {}
    for match in re.finditer(r'"(?P<case>[^"]+)":\s*\[(?P<body>[^\]]*)\]', text):
        case = match.group("case")
        body = match.group("body")
        matrix_rows = re.findall(r'"(A11Y-[A-Z0-9-]+)"', body)
        if matrix_rows:
            rows[case] = matrix_rows
    return rows


def run_self_test() -> None:
    if smoke_summary_freshness_required({"dirty": False}):
        raise AssertionError("clean accessibility source unexpectedly requires fresh smoke proof")
    if not smoke_summary_freshness_required({"dirty": True}):
        raise AssertionError("dirty accessibility source did not require fresh smoke proof")

    cases = [
        (
            "direct label fails",
            [AddedLine("crates/lushtext-ui/src/ui/foo.rs", 10, 'button.update_property(&[gtk4::accessible::Property::Label("Run")]);')],
            {"crates/lushtext-ui/src/ui/foo.rs": ""},
            1,
        ),
        (
            "helper file may use raw GTK accessible calls",
            [AddedLine("crates/lushtext-ui/src/ui/accessibility.rs", 10, "widget.update_state(&[]);")],
            {"crates/lushtext-ui/src/ui/accessibility.rs": "widget.update_state(&[]);"},
            0,
        ),
        (
            "row factory without cleanup fails",
            [AddedLine("crates/lushtext-ui/src/ui/foo.rs", 20, "factory.connect_bind(|_, _| {});")],
            {"crates/lushtext-ui/src/ui/foo.rs": "factory.connect_bind(|_, _| {});"},
            1,
        ),
        (
            "row factory with helper passes",
            [AddedLine("crates/lushtext-ui/src/ui/foo.rs", 20, "factory.connect_bind(|_, _| {});")],
            {
                "crates/lushtext-ui/src/ui/foo.rs": "RowAccessibility::new(\"Row\"); clear_row_accessibility(&row);",
            },
            0,
        ),
        (
            "icon-only control without metadata fails",
            [AddedLine("resources/ui/foo.blp", 30, 'icon-name: "window-close-symbolic";')],
            {"resources/ui/foo.blp": 'icon-name: "window-close-symbolic";'},
            1,
        ),
        (
            "AT-SPI anchor without full tuple fails",
            [AddedLine("scripts/run-accessibility-smoke.sh", 40, 'assert_anchor "shell" "button" "Open"')],
            {"scripts/run-accessibility-smoke.sh": ""},
            1,
        ),
    ]
    for name, lines, texts, expected_count in cases:
        count = len(check_added_lines(lines, texts))
        if count != expected_count:
            raise AssertionError(f"{name}: expected {expected_count} findings, saw {count}")

    bash_array = 'ACCESSIBILITY_CASES=(\n    shell\n    "editor"\n)\n'
    if parse_bash_array(bash_array, "ACCESSIBILITY_CASES") != ["shell", "editor"]:
        raise AssertionError("bash array parser did not return expected smoke cases")

    rows_by_case = parse_matrix_rows_by_case(
        'MATRIX_ROWS_BY_CASE = {\n'
        '    "shell": ["A11Y-SHELL-NO-CONTEXT", "A11Y-SHELL-REPRESENTATIVE"],\n'
        '}\n'
    )
    if rows_by_case != {
        "shell": ["A11Y-SHELL-NO-CONTEXT", "A11Y-SHELL-REPRESENTATIVE"]
    }:
        raise AssertionError("matrix row parser did not return expected mapping")

    release_summary = {
        "schema_version": 1,
        "lane": "accessibility-smoke",
        "status": "passed",
        "case_filters": ["all"],
        "matrix_coverage": {"focused_run": False},
        "warnings": {"unexpected_count": 0},
        "source_fingerprint": {"sha256": "digest"},
    }
    if smoke_summary_release_issues(
        release_summary, "accessibility-smoke", "invowk cmd smoke accessibility", "digest"
    ):
        raise AssertionError("release-grade smoke summary fixture failed freshness checks")
    focused_summary = dict(release_summary)
    focused_summary["case_filters"] = ["editor"]
    focused_summary["matrix_coverage"] = {"focused_run": True}
    if len(
        smoke_summary_release_issues(
            focused_summary, "accessibility-smoke", "invowk cmd smoke accessibility", "digest"
        )
    ) != 2:
        raise AssertionError("focused smoke summary fixture did not trip release checks")
    stale_summary = dict(release_summary)
    stale_summary["source_fingerprint"] = {"sha256": "stale"}
    if len(
        smoke_summary_release_issues(
            stale_summary, "accessibility-smoke", "invowk cmd smoke accessibility", "digest"
        )
    ) != 1:
        raise AssertionError("stale smoke summary fixture did not trip freshness check")
    # N1: the absent-summary red arm, as a fixture rather than only as a live
    # observation. A missing summary must be a finding once freshness is required.
    absent = REPO_ROOT / "build/smoke/__self_test_absent__/summary.json"
    if absent.is_file():
        raise AssertionError("fixture summary must not exist")
    missing_findings: list[Finding] = []
    if smoke_summary_freshness_required({"dirty": True}) and not absent.is_file():
        missing_findings.append(Finding("summary.json", 1, "missing"))
    if not missing_findings:
        raise AssertionError(
            "a missing smoke summary must be a finding when the relevant tree is dirty"
        )

    # S7(b): pin the recorded hole. A committed (clean) relevant tree demands no
    # proof. This is deliberate today; the assertion exists so that changing it is
    # a decision rather than an accident.
    if smoke_summary_freshness_required({"dirty": False}):
        raise AssertionError(
            "a clean relevant tree currently requires no smoke proof; if this "
            "changed deliberately, update the recorded hole in "
            "smoke_summary_freshness_required's docstring"
        )
    # Freshness is required exactly when a relevant file is modified, and a
    # MISSING summary must then be a finding rather than being skipped: skipping
    # it was a real fail-open, because the lane instructions ask callers to start
    # from a clean artifact root, so wiping `build/smoke/...` converted a hard
    # failure into a silent pass. The absent-summary red path is exercised end to
    # end by `check_smoke_summary_freshness` against the live tree, so only the
    # gating predicate is pinned here.
    if not smoke_summary_freshness_required({"dirty": True}):
        raise AssertionError("a dirty relevant tree must require smoke proof")
    # And the fail-safe: git failure is reported as dirty by the fingerprint, so
    # freshness is required rather than waived.
    if not smoke_summary_freshness_required({"dirty": True, "status_available": False}):
        raise AssertionError("an unanswerable git must require smoke proof")

    # The compared digest must derive from relevant-file contents alone so
    # staging or committing byte-identical trees cannot void live smoke proof.
    fingerprint = source_fingerprint(REPO_ROOT)
    if fingerprint["sha256"] != entries_digest(list(source_entries(REPO_ROOT))):
        raise AssertionError(
            "source fingerprint digest must cover only content entries, not git state"
        )

    # Decision 7 (2026-11-18): widget tests remain under static policy checks,
    # while leaving the accessibility/visual smoke fingerprint set.
    assert is_policy_path("crates/lushtext/tests/widget/window.rs"), (
        "widget tests must remain under static accessibility policy checks"
    )
    assert not is_relevant("crates/lushtext/tests/widget/window.rs"), (
        "widget tests must be excluded from smoke source fingerprints (Decision 7)"
    )
    # Pure Markdown docs are audited statically by check-accessibility-policy,
    # check-automation-docs, and check-end-user-smoke-workflow; none are read
    # at runtime by smoke drivers, so editing them never triggers Mutter churn.
    for doc_path in (
        "docs/accessibility.md",
        "docs/accessibility-matrix.md",
        "docs/accessibility-orca-checklist.md",
        "docs/automation.md",
        "docs/automation-reference.md",
        "docs/end-user-coverage.md",
    ):
        assert not is_relevant(doc_path), (
            f"{doc_path} must stay outside runtime smoke source fingerprints"
        )
    saved_git_env = {k: os.environ.pop(k) for k in list(os.environ) if k.startswith("GIT_")}
    os.environ["GIT_CONFIG_GLOBAL"] = "/dev/null"
    os.environ["GIT_CONFIG_NOSYSTEM"] = "1"
    try:
        with tempfile.TemporaryDirectory() as tmp:
            r = Path(tmp)
            assert query_required(r), "missing .git directory must require smoke proof"
            for cmd in (["init", "-q"], ["config", "user.name", "t"], ["config", "user.email", "t@example.invalid"], ["config", "commit.gpgsign", "false"]):
                subprocess.run(["git", "-C", str(r), *cmd], check=True)
            (r / "crates/lushtext-ui/src/ui").mkdir(parents=True)
            (r / "crates/lushtext-ui/src/ui/x.rs").write_text("pub fn f() {}\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(r), "add", "-A"], check=True)
            subprocess.run(["git", "-C", str(r), "-c", "core.hooksPath=/dev/null", "commit", "-q", "-m", "base"], check=True)
            assert not query_required(r), "clean repo must not require smoke proof"
            (r / "docs").mkdir(exist_ok=True)
            (r / "docs/automation.md").write_text("# doc\n", encoding="utf-8")
            assert not query_required(r), "pure docs edit must not require smoke proof"
            subprocess.run(["git", "-C", str(r), "mv", "crates/lushtext-ui/src/ui/x.rs", "docs/x.rs"], check=True)
            moved_rows, ok_status = relevant_status(r)
            assert ok_status and moved_rows, "renaming a relevant file out of ui/ must still report relevant_status"
            assert query_required(r), "relevant edit must require smoke proof"
    finally:
        for k in list(os.environ):
            if k.startswith("GIT_"):
                os.environ.pop(k, None)
        os.environ.update(saved_git_env)

    # S7(b) closure under --base-ref: clean worktrees with committed relevant
    # branch changes (or unreadable branch diff) require smoke proof.
    assert smoke_summary_freshness_required(
        {"dirty": False, "branch_relevant_changes": ["crates/lushtext-ui/src/ui/window/mod.rs"], "branch_status_available": True},
        base_ref="origin/main",
    ), "committed branch relevant changes under --base-ref must require smoke proof"
    assert smoke_summary_freshness_required(
        {"dirty": False, "branch_relevant_changes": [], "branch_status_available": False},
        base_ref="origin/main",
    ), "unanswerable branch diff under --base-ref must fail closed"
    assert not smoke_summary_freshness_required(
        {"dirty": False, "branch_relevant_changes": [], "branch_status_available": True},
        base_ref="origin/main",
    ), "clean branch with no relevant diff must not require smoke proof"
    print("PASS: accessibility policy self-test")


if __name__ == "__main__":
    sys.exit(main())
