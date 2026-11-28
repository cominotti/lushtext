# Delta Specification: gtk-lush-proof-harness

## MODIFIED Requirements

### Requirement: Harness runs each widget test in a subprocess
The proof harness SHALL run each selected widget test in a fresh child process inside the headless session using `own_executable()` (resilient to ` (deleted)` rebuilds). It MUST support list mode, `--exact`, accurate flag-value `--skip`/filter parsing, bounded retries, explicit failure/signal/`77`/`93` diagnostics, and loud bounded flake reporting.

#### Scenario: Selected test failure is isolated
- **WHEN** one selected widget test panics, dies by signal, or exits with `77`/`93`/failure
- **THEN** spawn error, signal death, `77`, and `93` abort retries immediately with distinct diagnostics while ordinary test failures obey bounded retries and remaining tests still run

#### Scenario: Retry pass is reported as flaky
- **WHEN** a child test fails on the first attempt and passes on a later allowed attempt
- **THEN** the overall run may succeed
- **AND** stderr includes a bounded flake summary produced by `run_selected_tests` that names affected tests without GTK warning keywords

#### Scenario: Filter and value flags parse unambiguously
- **WHEN** callers pass `--test-threads 1`, `--format=terse`, test names such as `terse`, or `--skip` with `--exact`
- **THEN** option values are not misclassified as positional name filters and `--exact` applies cleanly

### Requirement: Harness wait helpers preserve GTK main-loop semantics
`gtk-lush-proof-harness` SHALL provide documented wait helpers for immediate drain, delay-then-drain, and `wait_until` polling. `wait_until` MUST evaluate its predicate initially (including `Duration::ZERO`), drain ready sources on each poll (`completion_priority()` and lower idles), and re-evaluate its predicate after the final drain before timing out.

#### Scenario: Background idle completion is observed
- **WHEN** a test schedules a GLib idle or `gtk-lush-tasks` completion and calls `wait_until`
- **THEN** the wait helper dispatches ready sources and re-checks the predicate after the final flush before panicking
- **AND** `Duration::ZERO` succeeds when the predicate already holds

#### Scenario: Wait timeout is actionable
- **WHEN** a `wait_until` predicate remains false after the final post-deadline flush
- **THEN** the helper panics at the caller location naming the configured duration without blocking indefinitely

### Requirement: Widget-test window presentation is a single shared helper
Widget tests SHALL present test windows through one shared presentation helper that waits for allocation/realization and drains main-loop work. LushText's widget suite SHALL own that helper in `crates/lushtext/tests/widget/common.rs`; `gtk-lush-proof-harness` SHALL NOT keep duplicate dead helpers (`present_window`, `apply_headless_child_environment`) with zero callers.

#### Scenario: All widget-test modules share one presentation path
- **WHEN** a widget-test module needs a presented, realized window
- **THEN** it calls `crate::common::present_window`
- **AND** no divergent `present_window` remains in `gtk-lush-proof-harness`

#### Scenario: Presentation waits on realization, not on luck
- **WHEN** the shared helper presents a window under the headless harness
- **THEN** it waits on an allocation/realization predicate with a generous async budget before returning
- **AND** a loaded machine delays completion without flaking the caller

#### Scenario: Documentation matches the helper's real home
- **WHEN** widget-wiring rules and `gtk-lush-proof-harness` docs describe test helpers
- **THEN** the named module actually exports the helper and dead unused exports are absent
