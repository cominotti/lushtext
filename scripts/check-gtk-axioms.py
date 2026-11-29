#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Keep the GTK axiom ledger and the gtk-lush-axioms crate in agreement.
#
# The ledger markdown is normative; the crate makes each belief observable.
# This check fails when they drift: a ledger id with no catalogue entry (or
# the reverse), a probed entry without its sample or whose probe is named for
# another id, a sample naming an unknown axiom, a ledger row that claims a
# probe the catalogue does not have (or omits one it has), a row missing its
# "Verified against" or "Sample" cell, a "Pinned by" cell naming another
# axiom's `gtk_lush_axioms::probe_aNN`, a "Pinned by" cell that still names
# the retired LushText-hosted probes (`gtk_axioms::`), or a slow catalogue
# entry whose row does not say where it runs (`**slow**` and the nightly
# workflow), or a row marked slow for an entry that is not.

from __future__ import annotations

import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[1]
LEDGER = REPO_ROOT / ".agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md"
CRATE = REPO_ROOT / "crates/gtk-axioms"
CATALOGUE = CRATE / "src/catalogue.rs"
EXAMPLES = CRATE / "examples"
SAMPLE_MAIN = EXAMPLES / "sample.rs"
SAMPLE_DIR = EXAMPLES / "sample"
SAMPLE_REGISTRY = SAMPLE_DIR / "registry.rs"
SAMPLE_SUPPORT = EXAMPLES / "support/mod.rs"

REQUIRED_COLUMNS = ("Id", "Axiom", "Dependent designs", "Pinned by", "Verified against", "Sample")
RETIRED_PROBE_PREFIX = "gtk_axioms::"
PROBE_MARKER = "**probe**"
NO_SAMPLE_MARKER = "—"
SLOW_MARKER = "**slow**"
SLOW_RUNS_WHERE = "nightly"
BOUND_LIBRARIES = {"gtk": "GTK", "sourceview": "GtkSourceView"}


@dataclass(frozen=True)
class LedgerRow:
    number: int
    axiom: str
    pinned_by: str
    verified_against: str
    sample: str


@dataclass(frozen=True)
class CatalogueEntry:
    number: int
    name: str
    probe: str | None
    slow: bool = False
    # (library, "major.minor") of a version-qualified entry, e.g. ("GTK", "4.24").
    bound: tuple[str, str] | None = None


@dataclass(frozen=True)
class SampleRegistration:
    number: int
    name: str
    flags: str
    mode: str | None


def parse_ledger(text: str, errors: list[str]) -> dict[int, LedgerRow]:
    rows: dict[int, LedgerRow] = {}
    header: list[str] | None = None
    for line in text.splitlines():
        stripped = line.strip()
        if not stripped.startswith("|"):
            continue
        cells = [cell.strip() for cell in stripped.strip("|").split("|")]
        if header is None:
            if cells and cells[0] == "Id":
                header = cells
                missing = [column for column in REQUIRED_COLUMNS if column not in header]
                if missing:
                    errors.append(f"ledger table is missing column(s): {', '.join(missing)}")
                    return rows
            continue
        if set("".join(cells)) <= set("-: "):
            continue
        match = re.fullmatch(r"A(\d+)", cells[0])
        if not match:
            continue
        number = int(match.group(1))
        if len(cells) != len(header):
            errors.append(f"A{number}: ledger row has {len(cells)} cells, header has {len(header)}")
            continue
        by_column = dict(zip(header, cells))
        if number in rows:
            errors.append(f"A{number}: ledger lists the id twice")
        rows[number] = LedgerRow(
            number=number,
            axiom=by_column["Axiom"],
            pinned_by=by_column["Pinned by"],
            verified_against=by_column["Verified against"],
            sample=by_column["Sample"],
        )
    if header is None:
        errors.append("ledger has no axiom table (a header row starting with `| Id |`)")
    return rows


def parse_catalogue(text: str, errors: list[str]) -> dict[int, CatalogueEntry]:
    entries: dict[int, CatalogueEntry] = {}
    for block in text.split("Axiom {")[1:]:
        id_match = re.search(r"id:\s*AxiomId::new\((\d+)\)", block)
        name_match = re.search(r'name:\s*"([a-z0-9_]+)"', block)
        probe_match = re.search(r"probe:\s*(None|Some\(\s*probes::(probe_a\d+)\s*\))", block)
        slow_match = re.search(r"slow:\s*(true|false)", block)
        bound_match = re.search(
            r"version_bound:\s*Some\(\s*(?:crate::version::)?VersionBound::(gtk|sourceview)\(\s*(\d+),\s*(\d+),\s*\d+\s*\)\s*\)",
            block,
        )
        if not (id_match and name_match and probe_match):
            continue
        number = int(id_match.group(1))
        if number in entries:
            errors.append(f"A{number}: the catalogue lists the id twice")
        entries[number] = CatalogueEntry(
            number=number,
            name=name_match.group(1),
            probe=probe_match.group(2),
            slow=bool(slow_match and slow_match.group(1) == "true"),
            bound=(
                (BOUND_LIBRARIES[bound_match.group(1)], f"{bound_match.group(2)}.{bound_match.group(3)}")
                if bound_match
                else None
            ),
        )
        if re.search(r"version_bound:\s*Some", block) and not bound_match:
            errors.append(f"A{number}: version_bound must name VersionBound::gtk or ::sourceview(major, minor, micro)")
    if not entries:
        errors.append("no catalogue entries found in crates/gtk-axioms/src/catalogue.rs")
    return entries


def parse_sample_registry(text: str, errors: list[str]) -> dict[int, SampleRegistration]:
    registrations: dict[int, SampleRegistration] = {}
    for block in text.split("SampleEntry {")[1:]:
        id_match = re.search(r"id:\s*(\d+)\s*,", block)
        name_match = re.search(r'name:\s*"([a-z0-9_]+)"', block)
        flags_match = re.search(r"flags:\s*&([^,\n]+),", block)
        mode_match = re.search(r"mode:\s*(None|Some\(\s*([^)\s]+)\s*\))", block)
        if not (id_match and name_match and flags_match and mode_match):
            continue
        number = int(id_match.group(1))
        if number in registrations:
            errors.append(f"A{number}: sample registry lists the id twice")
        registrations[number] = SampleRegistration(
            number=number,
            name=name_match.group(1),
            flags=flags_match.group(1).strip(),
            mode=mode_match.group(2),
        )
    if not registrations:
        errors.append("no sample registrations found in crates/gtk-axioms/examples/sample/registry.rs")
    return registrations


def check(
    ledger_text: str,
    catalogue_text: str,
    registry_text: str,
    loose_example_stems: set[str] | None = None,
) -> list[str]:
    errors: list[str] = []
    rows = parse_ledger(ledger_text, errors)
    entries = parse_catalogue(catalogue_text, errors)
    samples = parse_sample_registry(registry_text, errors)
    if not rows or not entries:
        return errors

    for stem in sorted(loose_example_stems or ()):
        if re.fullmatch(r"a\d+_[a-z0-9_]+", stem):
            errors.append(f"standalone examples/{stem}.rs must be registered in examples/sample/ instead")

    for number in sorted(set(rows) - set(entries)):
        errors.append(f"A{number}: ledger id has no gtk-lush-axioms catalogue entry")
    for number in sorted(set(entries) - set(rows)):
        errors.append(f"A{number}: catalogue entry has no ledger row")

    for number, reg in sorted(samples.items()):
        entry = entries.get(number)
        if entry is None:
            errors.append(f"A{number}: sample registry entry {reg.name!r} names no catalogued axiom")
            continue
        if reg.name != entry.name:
            errors.append(
                f"A{number}: sample registry name {reg.name!r} does not match catalogue name {entry.name!r}"
            )
        if entry.probe is None:
            errors.append(f"A{number}: sample registry entry {reg.name!r} has no probe in catalogue")

    for number, entry in sorted(entries.items()):
        prefix = f"a{number:02d}_"
        if not entry.name.startswith(prefix):
            errors.append(f"A{number}: catalogue name {entry.name!r} must start with {prefix!r}")
        # rustc already rejects a catalogue probe that does not exist, so the
        # name check is enough to keep `probe_aNN` in step with the id.
        if entry.probe is not None:
            expected_probe = f"probe_a{number:02d}"
            if entry.probe != expected_probe:
                errors.append(f"A{number}: catalogue probe {entry.probe} must be {expected_probe}")
            if number not in samples:
                errors.append(f"A{number}: probed entry has no sample registration in examples/sample/registry.rs")
        row = rows.get(number)
        if row is None:
            continue
        claims_probe = PROBE_MARKER in row.pinned_by
        if claims_probe and entry.probe is None:
            errors.append(f"A{number}: ledger row is pinned by a probe the catalogue does not have")
        if entry.probe is not None and not claims_probe:
            errors.append(f"A{number}: catalogue has a probe but the ledger row does not say {PROBE_MARKER}")
        # The ledger cell names the probe a reader runs: it must be this
        # row's own (A67-A73 once named the probes fifteen ids lower).
        own_probe = f"probe_a{number:02d}"
        for named in sorted(set(re.findall(r"gtk_lush_axioms::(probe_a\d+)", row.pinned_by))):
            if named != own_probe:
                errors.append(f"A{number}: Pinned by names gtk_lush_axioms::{named}, not this row's {own_probe}")
        if RETIRED_PROBE_PREFIX in row.pinned_by:
            errors.append(f"A{number}: Pinned by still names the retired `{RETIRED_PROBE_PREFIX}` probes")
        marked_slow = SLOW_MARKER in row.pinned_by
        if entry.slow and not (marked_slow and SLOW_RUNS_WHERE in row.pinned_by):
            errors.append(
                f"A{number}: a slow entry's Pinned by must say {SLOW_MARKER} and where it runs ({SLOW_RUNS_WHERE})"
            )
        if marked_slow and not entry.slow:
            errors.append(f"A{number}: ledger row says {SLOW_MARKER} but the catalogue entry is not slow")
        if entry.bound is not None:
            library, release = entry.bound
            for relation in ("<", "≥"):
                stated = f"{library} {relation} {release}"
                if stated not in row.axiom:
                    errors.append(f"A{number}: a version-qualified row's Axiom must state both ranges, missing `{stated}`")
        if not row.verified_against:
            errors.append(f"A{number}: Verified against is empty")
        if entry.probe is not None:
            expected_sample = f"`sample --axiom A{number}`"
            if expected_sample not in row.sample:
                errors.append(f"A{number}: Sample must name {expected_sample}")
        elif not row.sample.startswith(NO_SAMPLE_MARKER) or len(row.sample) <= len(NO_SAMPLE_MARKER):
            errors.append(f"A{number}: an unprobed row's Sample must be `{NO_SAMPLE_MARKER}` with a reason")
    return errors


DISPATCH_CALL = re.compile(r"support::dispatch\(\s*registry::SAMPLES\s*\)")
DISPATCH_GUARDED = re.compile(
    r"pub fn dispatch\(entries: &\[SampleEntry\]\) -> ExitCode \{\s*"
    r"if let Some\(code\) = run_control_child_if_requested\(\)\s*\{\s*return code;\s*\}.*"
    r"extract_axiom_arg\(&arguments\).*classify_sample_args\(&rest,\s*entry\.flags\)",
    re.S,
)


def check_sample_guards(
    support: str,
    sample_main: str,
    registry_text: str,
    submodule_sources: dict[str, str],
) -> list[str]:
    """The unified sample never opens a window for `--help` or an unknown argument.

    `support::dispatch` must handle nested control children and classify the
    command line before anything touches GTK, `examples/sample.rs` must only
    delegate to `support::dispatch`, and every submodule reading custom mode
    flags must declare `FLAGS: SampleFlags` and be registered with those flags
    and `mode: Some(...)` in `examples/sample/registry.rs`.
    """
    errors: list[str] = []
    if not DISPATCH_GUARDED.search(support):
        errors.append(
            "examples/support/mod.rs: `dispatch` must run `run_control_child_if_requested`, "
            "`extract_axiom_arg`, and `classify_sample_args` before GTK starts"
        )
    if not DISPATCH_CALL.search(sample_main):
        errors.append("examples/sample.rs must delegate to `support::dispatch(registry::SAMPLES)`")
    if "std::env::args" in sample_main:
        errors.append("examples/sample.rs must not read `std::env::args` directly")

    registry_errors: list[str] = []
    registrations = parse_sample_registry(registry_text, registry_errors)
    errors.extend(registry_errors)
    by_mod = {f"a{number}": reg for number, reg in registrations.items()}

    for stem, text in sorted(submodule_sources.items()):
        if stem == "registry":
            continue
        reads_flags = "FLAGS" in text or "run_mode" in text or "std::env::args" in text
        if "std::env::args" in text:
            errors.append(f"examples/sample/{stem}.rs must read passed `args`, not `std::env::args`")
        if reads_flags:
            if "pub(super) const FLAGS: SampleFlags" not in text:
                errors.append(f"examples/sample/{stem}.rs must declare `pub(super) const FLAGS: SampleFlags`")
            if "pub(crate) fn run_mode(" not in text and "pub(super) fn run_mode(" not in text:
                errors.append(f"examples/sample/{stem}.rs must declare `run_mode`")
            reg = by_mod.get(stem)
            if reg is None:
                errors.append(f"examples/sample/{stem}.rs has no entry in registry.rs")
            else:
                if reg.flags != f"{stem}::FLAGS":
                    errors.append(f"A{reg.number}: registry entry must wire `flags: &{stem}::FLAGS`")
                if reg.mode != f"{stem}::run_mode":
                    errors.append(f"A{reg.number}: registry entry must wire `mode: Some({stem}::run_mode)`")
    return errors


def load_tree() -> tuple[str, str, str, set[str]]:
    return (
        LEDGER.read_text(encoding="utf-8"),
        CATALOGUE.read_text(encoding="utf-8"),
        SAMPLE_REGISTRY.read_text(encoding="utf-8"),
        {path.stem for path in EXAMPLES.glob("*.rs") if path.name != "sample.rs"},
    )


# --- self-test -------------------------------------------------------------

GOOD_LEDGER = """
| Id | Axiom | Dependent designs | Pinned by | Verified against | Sample |
|---|---|---|---|---|---|
| A1 | one | d | **probe**: `gtk_lush_axioms::probe_a01` | GTK 4.22.5 / Adw 1.9.3 (host) | `sample --axiom A1` |
| A2 | two | d | **not pinned**: approximate | GTK 4.22.5 / Adw 1.9.3 (host) | — only approximately true |
| A109 | one-oh-nine | d | **probe**: `gtk_lush_axioms::probe_a109` | GTK 4.24.1 / Adw 1.10.0 (host) | `sample --axiom A109` |
"""

GOOD_CATALOGUE = """
    Axiom {
        id: AxiomId::new(1),
        name: "a01_one",
        probe: Some(probes::probe_a01),
    },
    Axiom {
        id: AxiomId::new(2),
        name: "a02_two",
        probe: None,
    },
    Axiom {
        id: AxiomId::new(109),
        name: "a109_one_oh_nine",
        probe: Some(probes::probe_a109),
    },
"""

GOOD_REGISTRY = """
    SampleEntry {
        id: 1,
        name: "a01_one",
        flags: &SampleFlags::NONE,
        build: a01_a11::a01::build,
        mode: None,
    },
    SampleEntry {
        id: 109,
        name: "a109_one_oh_nine",
        flags: &SampleFlags::NONE,
        build: a87_a111::a109::build,
        mode: None,
    },
"""


def self_test() -> int:
    cases: list[tuple[str, dict[str, object], str]] = [
        ("a ledger without the new columns", {"ledger": GOOD_LEDGER.replace(" Verified against | Sample |", "").replace("|---|---|---|---|---|---|", "|---|---|---|---|")}, "missing column"),
        ("a ledger id with no catalogue entry", {"ledger": GOOD_LEDGER + "| A3 | three | d | **evidence** | GTK 4.22.5 | — none |\n"}, "A3: ledger id has no gtk-lush-axioms catalogue entry"),
        ("a catalogue entry with no ledger row", {"catalogue": GOOD_CATALOGUE + '    Axiom {\n        id: AxiomId::new(3),\n        name: "a03_three",\n        probe: None,\n    },\n'}, "A3: catalogue entry has no ledger row"),
        ("a probed entry with no sample registration", {"registry": GOOD_REGISTRY.replace('id: 1,\n        name: "a01_one",', 'id: 999,\n        name: "a999_other",')}, "A1: probed entry has no sample registration"),
        ("a 3-digit probed entry with no sample registration", {"registry": GOOD_REGISTRY.split("SampleEntry {")[0] + "SampleEntry {" + GOOD_REGISTRY.split("SampleEntry {")[1]}, "A109: probed entry has no sample registration"),
        ("a sample registration naming an unknown 2-digit axiom", {"registry": GOOD_REGISTRY + '    SampleEntry {\n        id: 9,\n        name: "a09_ghost",\n        flags: &SampleFlags::NONE,\n        build: x,\n        mode: None,\n    },\n'}, "A9: sample registry entry 'a09_ghost' names no catalogued axiom"),
        ("a sample registration naming an unknown 3-digit axiom", {"registry": GOOD_REGISTRY + '    SampleEntry {\n        id: 119,\n        name: "a119_ghost",\n        flags: &SampleFlags::NONE,\n        build: x,\n        mode: None,\n    },\n'}, "A119: sample registry entry 'a119_ghost' names no catalogued axiom"),
        ("an orphaned standalone 3-digit example file", {"loose": {"a109_ghost"}}, "standalone examples/a109_ghost.rs"),
        ("a ledger probe the catalogue lacks", {"catalogue": GOOD_CATALOGUE.replace("Some(probes::probe_a01)", "None")}, "A1: ledger row is pinned by a probe the catalogue does not have"),
        ("a catalogue probe the ledger omits", {"ledger": GOOD_LEDGER.replace("**probe**: `gtk_lush_axioms::probe_a01`", "indirectly")}, "does not say **probe**"),
        ("a Pinned by cell naming the retired probes", {"ledger": GOOD_LEDGER.replace("`gtk_lush_axioms::probe_a01`", "`gtk_axioms::test_axiom_a1`")}, "retired `gtk_axioms::` probes"),
        ("a Pinned by cell naming another axiom's probe", {"ledger": GOOD_LEDGER.replace("**probe**: `gtk_lush_axioms::probe_a01`", "**probe**: `gtk_lush_axioms::probe_a02`")}, "A1: Pinned by names gtk_lush_axioms::probe_a02, not this row's probe_a01"),
        ("a probe named for another axiom", {"catalogue": GOOD_CATALOGUE.replace("Some(probes::probe_a01)", "Some(probes::probe_a02)")}, "catalogue probe probe_a02 must be probe_a01"),
        ("an empty Verified against cell", {"ledger": GOOD_LEDGER.replace("GTK 4.22.5 / Adw 1.9.3 (host) | `sample", " | `sample")}, "A1: Verified against is empty"),
        ("a probed row whose Sample is wrong", {"ledger": GOOD_LEDGER.replace("`sample --axiom A1`", "`sample --axiom A99`")}, "A1: Sample must name `sample --axiom A1`"),
        ("a 3-digit probed row whose Sample is wrong", {"ledger": GOOD_LEDGER.replace("`sample --axiom A109`", "`sample --axiom A110`")}, "A109: Sample must name `sample --axiom A109`"),
        ("an unprobed row without a reason", {"ledger": GOOD_LEDGER.replace("— only approximately true", "—")}, "A2: an unprobed row's Sample must be"),
        ("a slow entry whose row does not say where it runs", {"catalogue": GOOD_CATALOGUE.replace('name: "a01_one",', 'name: "a01_one",\n        slow: true,')}, "A1: a slow entry's Pinned by must say **slow**"),
        ("a version-qualified row missing a range", {"catalogue": GOOD_CATALOGUE.replace('name: "a01_one",', 'name: "a01_one",\n        version_bound: Some(VersionBound::gtk(4, 24, 0)),'), "ledger": GOOD_LEDGER.replace("| A1 | one |", "| A1 | GTK ≥ 4.24: one |")}, "A1: a version-qualified row's Axiom must state both ranges, missing `GTK < 4.24`"),
        ("an unparseable version bound", {"catalogue": GOOD_CATALOGUE.replace('name: "a01_one",', 'name: "a01_one",\n        version_bound: Some(BOUND),')}, "A1: version_bound must name"),
        ("a slow row for an entry that is not slow", {"ledger": GOOD_LEDGER.replace("**probe**: `gtk_lush_axioms::probe_a01`", "**probe**: `gtk_lush_axioms::probe_a01`, **slow**: nightly only")}, "A1: ledger row says **slow** but the catalogue entry is not slow"),
    ]
    slow_ledger = GOOD_LEDGER.replace(
        "**probe**: `gtk_lush_axioms::probe_a01`",
        "**probe**: `gtk_lush_axioms::probe_a01`, **slow**: runs in local `invowk cmd gtk-axioms` and the nightly workflow",
    )
    slow_catalogue = GOOD_CATALOGUE.replace('name: "a01_one",', 'name: "a01_one",\n        slow: true,')
    baseline = check(GOOD_LEDGER, GOOD_CATALOGUE, GOOD_REGISTRY)
    failures: list[str] = []
    if baseline:
        failures.append(f"the good fixture must pass, saw: {baseline}")
    bounded_baseline = check(
        GOOD_LEDGER.replace("| A1 | one |", "| A1 | GTK < 4.24: one; GTK ≥ 4.24: two |"),
        GOOD_CATALOGUE.replace('name: "a01_one",', 'name: "a01_one",\n        version_bound: Some(crate::version::VersionBound::gtk(4, 24, 0)),'),
        GOOD_REGISTRY,
    )
    if bounded_baseline:
        failures.append(f"a version-qualified row stating both ranges must pass, saw: {bounded_baseline}")
    slow_baseline = check(slow_ledger, slow_catalogue, GOOD_REGISTRY)
    if slow_baseline:
        failures.append(f"a slow entry whose row says where it runs must pass, saw: {slow_baseline}")
    for label, overrides, expected in cases:
        errors = check(
            str(overrides.get("ledger", GOOD_LEDGER)),
            str(overrides.get("catalogue", GOOD_CATALOGUE)),
            str(overrides.get("registry", GOOD_REGISTRY)),
            overrides.get("loose"),  # type: ignore[arg-type]
        )
        if not any(expected in error for error in errors):
            failures.append(f"{label}: expected an error containing {expected!r}, saw {errors}")
    guarded_support = (
        "pub fn dispatch(entries: &[SampleEntry]) -> ExitCode {\n"
        "    if let Some(code) = run_control_child_if_requested() { return code; }\n"
        "    let _ = extract_axiom_arg(&arguments);\n"
        "    match classify_sample_args(&rest, entry.flags) { _ => ExitCode::SUCCESS }\n"
        "}"
    )
    guarded_main = "fn main() -> ExitCode { support::dispatch(registry::SAMPLES) }"
    guarded_registry = 'SampleEntry {\n    id: 69,\n    name: "a69_x",\n    flags: &a69::FLAGS,\n    build: a69::build,\n    mode: Some(a69::run_mode),\n},'
    guarded_submodules = {
        "a01_a11": "pub(crate) fn build() {}",
        "a69": "pub(super) const FLAGS: SampleFlags = SampleFlags { modes: &[], options: &[] };\npub(crate) fn run_mode(_args: &[String]) -> ExitCode { ExitCode::SUCCESS }",
    }
    if check_sample_guards(guarded_support, guarded_main, guarded_registry, guarded_submodules):
        failures.append("guarded unified samples must pass")
    guard_cases = [
        ("an unguarded dispatcher", "pub fn dispatch(entries: &[SampleEntry]) -> ExitCode { ExitCode::SUCCESS }", guarded_main, guarded_registry, guarded_submodules, "`dispatch` must run"),
        ("sample.rs reading env args directly", guarded_support, "fn main() -> ExitCode { let _ = std::env::args(); support::dispatch(registry::SAMPLES) }", guarded_registry, guarded_submodules, "must not read `std::env::args`"),
        ("sample.rs not calling dispatch", guarded_support, "fn main() -> ExitCode { ExitCode::SUCCESS }", guarded_registry, guarded_submodules, "must delegate to `support::dispatch"),
        ("custom submodule reading env::args directly", guarded_support, guarded_main, guarded_registry, {"a69": "pub(super) const FLAGS: SampleFlags = ...;\npub(crate) fn run_mode() { let _ = std::env::args(); }"}, "must read passed `args`, not `std::env::args`"),
        ("custom submodule missing FLAGS", guarded_support, guarded_main, guarded_registry, {"a69": "pub(crate) fn run_mode() {}"}, "must declare `pub(super) const FLAGS: SampleFlags`"),
    ]
    for label, support, smain, reg, subs, expected in guard_cases:
        errors = check_sample_guards(support, smain, reg, subs)
        if not any(expected in error for error in errors):
            failures.append(f"{label}: expected an error containing {expected!r}, saw {errors}")
    if failures:
        print("check-gtk-axioms self-test failed:", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print(f"check-gtk-axioms self-test passed ({len(cases)} failure cases).")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="run the checker's own tests")
    arguments = parser.parse_args()
    if arguments.self_test:
        return self_test()
    errors = check(*load_tree())
    errors += check_sample_guards(
        SAMPLE_SUPPORT.read_text(encoding="utf-8"),
        SAMPLE_MAIN.read_text(encoding="utf-8"),
        SAMPLE_REGISTRY.read_text(encoding="utf-8"),
        {path.stem: path.read_text(encoding="utf-8") for path in SAMPLE_DIR.glob("*.rs")},
    )
    if errors:
        print("GTK axiom ledger check failed:", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1
    print("GTK axiom ledger and gtk-lush-axioms agree.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
