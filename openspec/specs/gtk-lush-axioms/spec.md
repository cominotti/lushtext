# gtk-lush-axioms Specification

## Purpose
Keep every pinnable GTK axiom observable in isolation: a governed GTK Lush leaf crate with a catalogue, typed observations, one interactive and headless sample per axiom, a headless probe runner, CI, and a toolkit-update procedure that runs the probes first.

## Requirements

### Requirement: Axioms are catalogued in a governed GTK Lush family crate
`gtk-lush-axioms` SHALL live outside `crates/gtk-lush/` as a top-level workspace verification crate at `crates/gtk-axioms/`. It SHALL expose the catalogue of every ledger axiom (`AxiomId`, statement, dependents, optional probe returning `Observation` with verdict, measured values, and toolkit versions) and MAY depend on `gtk-lush-proof-harness` in `[dev-dependencies]` rather than conforming to family leaf-crate rules.

#### Scenario: A stock gtk-rs application runs a probe
- **WHEN** an application with GTK and Libadwaita initialized calls a probe function
- **THEN** the probe builds its own fixture, drives the main loop to a bounded end, closes the fixture, and returns an `Observation` with its verdict, measured values and toolkit versions

#### Scenario: A probe's control step fails
- **WHEN** a probe's fixture does not reach the state its axiom talks about
- **THEN** the verdict is fixture-invalid, not violated

#### Scenario: The family policy accepts the crate
- **WHEN** `make check-gtk-lush-policy` and `make gtk-lush-adoption-matrix` run
- **THEN** `gtk-lush-axioms` is treated as a top-level workspace verification crate like `cargo-gtk-proof` and excluded from `crates/gtk-lush/` family checks

### Requirement: Every pinnable axiom has one sample with an interactive and a headless mode
Each pinnable axiom SHALL register an interactive fixture UI and `--check` handler in one unified `sample` binary (`examples/sample.rs --axiom <id>`). By default it SHALL open an interactive window; with `--check` it SHALL refuse live desktops with exit `77`, run the probe, print one JSON `Observation`, and exit `0`/`1`/`2` (`Holds`/`Violated`/`FixtureInvalid`).

#### Scenario: A person watches an axiom
- **WHEN** a developer runs `make gtk-axiom-sample AXIOM=A9` on a desktop session
- **THEN** the unified sample binary opens the A9 interactive window with controls and measured values

#### Scenario: A machine checks an axiom
- **WHEN** a sample runs with `--check` under `make gtk-axiom-sample AXIOM=<id> CHECK=1`
- **THEN** it prints one JSON observation and exits with the code of its verdict

#### Scenario: A check is started on a live desktop
- **WHEN** a sample runs with `--check` outside the private headless session
- **THEN** it opens no window and exits 77

### Requirement: Probes run headless as one test binary and in CI
`crates/gtk-axioms/tests/axiom_probes.rs` (built on `gtk-lush-proof-harness`) SHALL run every catalogued probe in an isolated child process, print each observation, and fail unless the verdict is holds. For a version-qualified axiom, holds means it holds for the running toolkit's version range. `make gtk-axioms` SHALL pre-build `axiom_probes` outside `run_headless`, run `axiom_probes`, and smoke representative unified `sample` CLI modes (`--check`, custom flags, exit `77`) headless without executing all 115 probes twice, never against the developer's live desktop session. CI SHALL run `make gtk-axioms` on every pull request within the 30-minute job cap, once on the toolkit the shipped Flatpak runtime carries and once on the GNOME source floor's toolkit. The binary SHALL NOT run in lanes that have no headless compositor.

#### Scenario: A probe fails
- **WHEN** a probe's axiom does not hold
- **THEN** its test fails and prints every measured value and the toolkit versions, so the failure shows how the behaviour changed

#### Scenario: The non-widget lane runs
- **WHEN** `cargo nextest run --workspace` or `make gtk-lush-adoption-lab` runs
- **THEN** the probe binary is not executed

#### Scenario: Both supported toolkits are probed in CI
- **WHEN** a pull request runs CI after the Flatpak moved to GNOME 51
- **THEN** the `GTK Axioms` job runs `make gtk-axioms` in a `fedora:45` container (GTK 4.24), and the `GTK Axioms (GNOME 50 floor)` job runs it in a `fedora:44` container (GTK 4.22)
- **AND** the existing `GTK Axioms` check name keeps reporting, so branch protection needs no change

#### Scenario: Local verify-local scopes axiom execution
- **WHEN** `make verify-local` runs on a branch touching `crates/gtk-axioms/`, `gtk-axiom-ledger.md`, or `scripts/run-gtk-axioms.sh`
- **THEN** it runs `make gtk-axioms GTK_LUSH_AXIOMS_INCLUDE_SLOW=0` without forcing that lane on unrelated LushText edits

### Requirement: A toolkit update runs the probes first
The documented procedure for any GTK or Libadwaita version change SHALL run `make gtk-axioms` before other work. A failing probe SHALL be handled as an axiom change under the ledger's rule, before any probe is edited. The procedure SHALL cover a change of the Flatpak manifest's runtime, of the development toolbox or CI container toolkit, and of the GNOME source floor. Before a new runtime is shipped, `make gtk-axioms-runtimes` SHALL check the samples against that runtime's SDK; its default SDK list SHALL include the floor's SDK, the shipped runtime's SDK and the nightly SDK.

#### Scenario: A GNOME SDK bump
- **WHEN** the GNOME SDK floor or the CI container's GTK version changes
- **THEN** `make gtk-axioms` runs, and every failing axiom's entry, dependent designs, and citing envelopes are reviewed before the bump is accepted

#### Scenario: The shipped runtime moves ahead of the floor
- **WHEN** the Flatpak manifest's `runtime-version` moves from 50 to 51 while the gtk-rs feature floor stays GNOME 50
- **THEN** `make gtk-axioms` runs on the GNOME 51 toolkit and on the GNOME 50 floor, and `make gtk-axioms-runtimes` checks `org.gnome.Sdk//51`, before the manifest change is accepted

### Requirement: Text, Pango and GtkSourceView probes keep structural verdicts
`gtk-lush-axioms` SHALL build `GtkTextView`, `GtkTextBuffer`, `Pango`, and `GtkSourceView` fixtures using custom in-process IM contexts and restored warning captures. It MAY depend on the `pango` and `sourceview5` workspace crates, and still SHALL NOT depend on any GTK Lush or LushText crate.

Structural axioms MUST decide their verdicts only from structural observations (positions, geometry, tag membership, signal and call counts, captured log messages, and buffer state), recording durations only as observation values. Explicitly designated empirical-cost axioms MAY assert documented ratio/bound checks in `recorder.axiom`, while non-Cairo runs of `probe_a111` MUST report `FixtureInvalid` naming the active renderer rather than vacuous `Holds`. A geometric comparison SHALL allow only the rounding that the observed fractional line positions explain, and SHALL record the values it compared.

A probe that needs an input method SHALL register its own probe `GtkIMContext` on the `gtk-im-module` extension point inside the probe's process, and SHALL select it only for its own view, through the view's `im-module` property, leaving the runner's `GTK_IM_MODULE` environment and the display's `gtk-im-module` setting unchanged. A probe that captures toolkit warnings SHALL restore the previous log handling before it returns.

A structural verdict whose fixture only reaches its state after a toolkit time limit, such as the context engine's 2000 ms cut-off, SHALL grow the fixture until the state is reached, up to a fixed length cap and a fixed wall-time budget. It SHALL NOT start an attempt that its recorded attempts predict would end past the wall-time budget. It SHALL NOT stop on one attempt's duration alone, because a toolkit's time check may let one call run past the limit before a later, longer fixture reaches it. It SHALL report `FixtureInvalid` rather than `Violated` when any of these bounds is reached first, with every attempt recorded, so that runner speed cannot flip a verdict and a toolkit that removed the limit cannot make the probe run unbounded.

#### Scenario: A layout-cost axiom is probed
- **WHEN** the A23 probe lays out paragraphs of increasing visible length
- **THEN** its verdict comes from the paragraph's geometry, and the per-character layout times appear only as recorded values

#### Scenario: A defect axiom captures a CRITICAL
- **WHEN** the A32 probe detaches a source map with an update tick pending
- **THEN** the probe captures the critical message as an observed value, the verdict holds while the critical is emitted, and the previous log handling is restored

#### Scenario: The input-method axiom is probed
- **WHEN** the A30 probe moves the caret, types, clicks and scrolls in a text view inside the probe's process
- **THEN** its probe input method counts surrounding-text requests and their lengths, and the runner's `GTK_IM_MODULE` and the display's `gtk-im-module` setting are unchanged afterwards

#### Scenario: A time-limited fixture runs on a fast runner
- **WHEN** the A29 probe's first line finishes analysis before the 2000 ms cut-off
- **THEN** the probe doubles the line and retries, and reports `FixtureInvalid` only if its cap is reached without the cut-off firing

#### Scenario: A toolkit no longer reaches the time limit
- **WHEN** the A29 probe runs against a toolkit whose context engine never logs the cut-off, and its recorded attempts predict that the next attempt would end past the 60 s wall budget before the length cap is reached
- **THEN** the probe does not start that attempt, reports `FixtureInvalid` with every attempt's length and duration, and the run ends within the budget

#### Scenario: One attempt runs past the limit before the cut-off fires
- **WHEN** the A29 probe runs on the GNOME 51 toolkit, where a 32,768-character attempt runs 6.57 s without the cut-off and the 65,536-character attempt then cuts off at 2.0 s
- **THEN** the probe continues to the 65,536-character attempt and the verdict holds

#### Scenario: The last character of a paragraph sits on a fractional line position
- **WHEN** the A23 probe runs with a font whose display lines start at fractional positions, and the last character's bottom edge rounds one pixel past the paragraph height
- **THEN** the verdict holds when the last character's display line is the paragraph's last one and the overshoot is within the recorded rounding, and is violated otherwise

#### Scenario: Non-Cairo renderer does not return vacuous Holds in A111
- **WHEN** `probe_a111` runs under a renderer other than `GskCairoRenderer`
- **THEN** it reports `FixtureInvalid` naming the active renderer rather than `Verdict::Holds`

### Requirement: Long-line probes stay inside the pull-request probe budget
The added long-line probes SHALL use the smallest fixture sizes that exhibit their structure. The change that adds them SHALL record the added runtime of `make gtk-axioms`. A probe whose fixture must run for seconds, such as the context-engine cut-off, SHALL be marked slow in its catalogue entry if the pull-request `GTK Axioms` job would otherwise approach its `timeout-minutes`; the timeout SHALL NOT be raised instead. The runner SHALL skip slow probes unless an explicit include switch is set, and SHALL report each skipped probe by id. A slow probe SHALL still run in `make gtk-axioms` locally and in a nightly CI job. `make check-gtk-axioms` SHALL reject a slow entry whose ledger row does not say where it runs.

#### Scenario: The probe job stays under its cap
- **WHEN** CI runs `make gtk-axioms` on a pull request after A23–A36 are added
- **THEN** the job finishes within its existing `timeout-minutes` (20 at the time of writing), and its recorded duration is in the change's evidence

#### Scenario: A slow probe is skipped on pull requests
- **WHEN** a probe is marked slow
- **THEN** the pull-request job reports it as skipped by design, and the nightly lane runs it and records its observation

### Requirement: The SDK runtimes lane runs a chosen subset and reports what a sandbox cannot run
`scripts/run-gtk-axioms.sh runtimes` SHALL accept `--only <ids>` and invoke the unified `sample` binary (`--axiom <id> --check`) for only the named samples in each SDK. An unknown id SHALL fail the run. Inside an SDK sandbox, the runtimes mode SHALL set `GTK_LUSH_AXIOMS_SANDBOX=1`. A sample whose fixture needs the compositor's RemoteDesktop or the session bus SHALL read that variable before connecting, print its skip line (`skipped (needs RemoteDesktop): <id>` or `skipped (needs a session bus): <id>`) and exit 0. The lane SHALL count those skip lines as results, as it counts slow skips. The host lane and CI SHALL NOT set `GTK_LUSH_AXIOMS_SANDBOX`, so missing RemoteDesktop/bus still reports `fixture-invalid` there. After each SDK, the lane SHALL print one summary line per sample, with its id, its verdict or skip reason, and the toolkit versions the sample printed. The lane SHALL exit non-zero if any sample in any SDK neither holds nor is skipped by one of these rules.

#### Scenario: Re-testing only the affected samples
- **WHEN** `scripts/run-gtk-axioms.sh runtimes --only A28,A79 org.gnome.Sdk//master` runs
- **THEN** only A28 and A79 are checked through the unified `sample` binary in that SDK, and the run expects exactly two results

#### Scenario: A RemoteDesktop sample inside an SDK sandbox
- **WHEN** the runtimes mode runs the A59 sample in `org.gnome.Sdk//51`
- **THEN** the sample prints `skipped (needs RemoteDesktop): A59`, exits 0, and the summary lists it as skipped, not as fixture-invalid

#### Scenario: The same sample on the host
- **WHEN** `make gtk-axioms` runs the A59 sample under a host compositor without RemoteDesktop
- **THEN** it reports `fixture-invalid` and the lane fails

#### Scenario: The shipped runtime's SDK passes
- **WHEN** `make gtk-axioms-runtimes` runs against `org.gnome.Sdk//51` on a host where every sample holds on the GNOME 51 toolkit
- **THEN** that SDK's summary has no violated or fixture-invalid sample
