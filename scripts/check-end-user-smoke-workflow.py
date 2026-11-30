#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later

"""Check that scheduled/manual end-user smoke lanes stay wired correctly."""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = REPO_ROOT / ".github/workflows/end-user-smoke.yml"
INVOWKFILE = REPO_ROOT / "invowkfile.cue"
SMOKE_DRIVER = REPO_ROOT / "scripts/smoke-ui.sh"

RUST_VISUAL_GEOMETRY_COMMAND = (
    'cargo run -q -p cargo-gtk-proof -- run --artifact-dir "$artifact_dir/visual-geometry" '
    '--scenario-dir scripts/visual-geometry-scenarios --binary "$repo_root/target/debug/lushtext" '
    '--composition-hold-binary "$repo_root/target/composition-hold/debug/lushtext"'
)
EDITOR_GLYPH_COMMAND = (
    './scripts/editor-glyph-live-smoke.py --artifact-dir "$artifact_dir/editor-glyph-live" '
    '--binary "$repo_root/target/debug/lushtext"'
)

EXPECTED_LANES: dict[str, tuple[str, str]] = {
    "automation": (
        "invowk cmd smoke automation --artifact-dir build/smoke",
        "build/smoke/automation",
    ),
    "builder-diagnostics": (
        "LUSHTEXT_BUILDER_DIAGNOSTICS_PROVIDER=host LUSHTEXT_BUILDER_DIAGNOSTICS_REQUIRED=1 invowk cmd smoke builder-diagnostics --artifact-dir build/smoke",
        "build/smoke/builder-diagnostics",
    ),
    "visual-geometry": (
        "invowk cmd smoke visual-geometry --artifact-dir build/smoke",
        "build/smoke/visual-geometry",
    ),
    "visual": (
        "invowk cmd smoke visual --artifact-dir build/smoke",
        "build/smoke/visual",
    ),
    "editor-glyph-live": (
        "invowk cmd smoke editor-glyph-live --artifact-dir build/smoke",
        "build/smoke/editor-glyph-live",
    ),
    "crash-recovery": (
        "invowk cmd smoke crash-recovery --artifact-dir build/smoke",
        "build/smoke/crash-recovery",
    ),
    "portal-sandbox": (
        "invowk cmd smoke portal-sandbox --artifact-dir build/smoke",
        "build/smoke/portal-sandbox",
    ),
    "accessibility": (
        "invowk cmd smoke accessibility --artifact-dir build/smoke",
        "build/smoke/accessibility",
    ),
    "performance-search-index": (
        "invowk cmd smoke performance --artifact-dir build/smoke --group search-index",
        "build/smoke/performance-search-index",
    ),
    "performance-io-recovery": (
        "invowk cmd smoke performance --artifact-dir build/smoke --group io-recovery",
        "build/smoke/performance-io-recovery",
    ),
}


def lane_blocks(workflow: str) -> dict[str, str]:
    """Extract matrix lane blocks with enough structure for this policy check."""
    blocks: dict[str, str] = {}
    current_lane: str | None = None
    current_lines: list[str] = []

    def flush_current() -> None:
        if current_lane is not None:
            blocks[current_lane] = "\n".join(current_lines)

    for line in workflow.splitlines():
        stripped = line.strip()
        if stripped.startswith("- lane: "):
            flush_current()
            current_lane = stripped.removeprefix("- lane: ").strip()
            current_lines = [stripped]
            continue
        if current_lane is not None:
            if stripped.startswith("- ") and not stripped.startswith("- lane: "):
                flush_current()
                current_lane = None
                current_lines = []
            else:
                current_lines.append(stripped)
    flush_current()
    return blocks


def check_workflow(workflow: str) -> list[str]:
    """Return human-readable drift findings for the scheduled smoke matrix."""
    blocks = lane_blocks(workflow)
    findings: list[str] = []

    for lane, (command, artifact_path) in EXPECTED_LANES.items():
        block = blocks.get(lane)
        if block is None:
            findings.append(f"missing lane: {lane}")
            continue
        if f"command: {command}" not in block:
            findings.append(f"{lane}: expected command `{command}`")
        if f"artifact_path: {artifact_path}" not in block:
            findings.append(f"{lane}: expected artifact path `{artifact_path}`")

    required_terms = [
        "workflow_dispatch:",
        "schedule:",
        "if: always()",
        "actions/upload-artifact",
    ]
    findings.extend(
        f"workflow is missing required term `{term}`"
        for term in required_terms
        if term not in workflow
    )
    return findings


def _smoke_driver_case(driver: str, lane: str) -> str:
    marker = f"    {lane})"
    if marker not in driver:
        return ""
    rest = driver.split(marker, 1)[1]
    return rest.split("\n        ;;", 1)[0]


def check_invowk(invowkfile: str, driver: str) -> list[str]:
    """Return drift findings for local Invowk/smoke-ui entry points mirrored in CI."""
    findings: list[str] = []
    for cmd_name, script_call in (
        ("smoke visual-geometry", "./scripts/smoke-ui.sh visual-geometry"),
        ("smoke editor-glyph-live", "./scripts/smoke-ui.sh editor-glyph-live"),
        ("smoke end-user", "./scripts/smoke-ui.sh end-user"),
    ):
        if not re.search(rf'\bname:\s*"{re.escape(cmd_name)}"', invowkfile):
            findings.append(f'invowkfile.cue is missing required command `name: "{cmd_name}"`')
        if script_call not in invowkfile:
            findings.append(f"invowkfile.cue is missing required term `{script_call}`")
    if "visual-geometry-oracle-smoke" in invowkfile or "visual-geometry-oracle" in invowkfile:
        findings.append("invowkfile.cue must not retain retired visual-geometry-oracle target")

    normalized_driver = " ".join(driver.replace("\\\n", " ").split())
    for term in (RUST_VISUAL_GEOMETRY_COMMAND, EDITOR_GLYPH_COMMAND):
        if term not in normalized_driver:
            findings.append(f"scripts/smoke-ui.sh is missing required command `{term}`")

    vg_case = _smoke_driver_case(driver, "visual-geometry")
    if "scripts/visual-geometry-smoke.py" in vg_case or "--oracle python" in vg_case:
        findings.append("smoke-ui.sh visual-geometry must not call the retired Python oracle")

    end_user_case = _smoke_driver_case(driver, "end-user")
    if "editor-glyph-live" not in end_user_case:
        findings.append("smoke-ui.sh end-user must include editor-glyph-live")
    return findings


def run_self_test() -> int:
    """Verify check_invowk and check_workflow catch drift and accept flexible formatting."""
    compact_invowkfile = "\n".join([
        'name: "smoke visual-geometry"',
        "./scripts/smoke-ui.sh visual-geometry",
        'name: "smoke editor-glyph-live"',
        "./scripts/smoke-ui.sh editor-glyph-live",
        'name: "smoke end-user"',
        "./scripts/smoke-ui.sh end-user",
    ])
    compact_driver = "\n".join([
        "    visual-geometry)",
        f"        {RUST_VISUAL_GEOMETRY_COMMAND}",
        "        ;;",
        "    editor-glyph-live)",
        f"        {EDITOR_GLYPH_COMMAND}",
        "        ;;",
        "    end-user)",
        "        for sub in editor-glyph-live; do true; done",
        "        ;;",
    ])
    valid_workflow_lines = [
        "on:",
        "  workflow_dispatch:",
        "  schedule:",
        "    matrix:",
        "      include:",
    ]
    for lane, (command, artifact_path) in EXPECTED_LANES.items():
        valid_workflow_lines.extend([
            f"        - lane: {lane}",
            f"          command: {command}",
            f"          artifact_path: {artifact_path}",
        ])
    valid_workflow_lines.extend([
        "    - name: Upload",
        "      if: always()",
        "      uses: actions/upload-artifact@v4",
    ])
    valid_workflow = "\n".join(valid_workflow_lines)

    for label, findings in (
        ("single-space CUE formatting", check_invowk(compact_invowkfile, compact_driver)),
        ("valid scheduled smoke workflow", check_workflow(valid_workflow)),
    ):
        if findings:
            print(f"self-test failed on {label}: {findings}", file=sys.stderr)
            return 1

    negative_cases = (
        (
            "missing smoke visual-geometry",
            check_invowk(compact_invowkfile.replace('name: "smoke visual-geometry"\n', ""), compact_driver),
            "smoke visual-geometry",
        ),
        (
            "word-boundary prefix xname:",
            check_invowk(compact_invowkfile.replace('name: "smoke visual-geometry"', 'xname: "smoke visual-geometry"'), compact_driver),
            "smoke visual-geometry",
        ),
        (
            "missing script_call",
            check_invowk(compact_invowkfile.replace("./scripts/smoke-ui.sh visual-geometry\n", ""), compact_driver),
            "./scripts/smoke-ui.sh visual-geometry",
        ),
        (
            "retired visual-geometry-oracle",
            check_invowk(f"{compact_invowkfile}\n# visual-geometry-oracle", compact_driver),
            "retired visual-geometry-oracle",
        ),
        (
            "drifted workflow lane",
            check_workflow(valid_workflow.replace("- lane: visual-geometry", "- lane: drifted-lane")),
            "missing lane: visual-geometry",
        ),
    )
    for label, findings, expected in negative_cases:
        if not any(expected in finding for finding in findings):
            print(f"self-test failed to catch {label}: {findings}", file=sys.stderr)
            return 1

    print("check-end-user-smoke-workflow self-test: ok")
    return 0


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="Run built-in unit self-tests alongside repository checks",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    if args.self_test and run_self_test() != 0:
        return 1
    if not WORKFLOW.is_file():
        print(f"missing {WORKFLOW}", file=sys.stderr)
        return 1
    if not INVOWKFILE.is_file():
        print(f"missing {INVOWKFILE}", file=sys.stderr)
        return 1
    if not SMOKE_DRIVER.is_file():
        print(f"missing {SMOKE_DRIVER}", file=sys.stderr)
        return 1
    workflow = WORKFLOW.read_text(encoding="utf-8")
    invowkfile = INVOWKFILE.read_text(encoding="utf-8")
    driver = SMOKE_DRIVER.read_text(encoding="utf-8")
    findings = [*check_workflow(workflow), *check_invowk(invowkfile, driver)]
    if findings:
        print("end-user smoke workflow drift detected:")
        for finding in findings:
            print(f"  - {finding}")
        return 1
    print("end-user smoke workflow matrix is current")
    return 0


if __name__ == "__main__":
    sys.exit(main())
