# property-based-testing Specification

## Purpose
Define LushText's property-based testing lane so generated-input coverage, runtime bounds, regression persistence, documentation, and GTK/session boundaries stay explicit and reviewable.

## Requirements

### Requirement: Property Test Dependency and Target
The project SHALL provide a `proptest` lane using the `property-tests` Cargo feature across configured pure crates (including `gtk-lush-settle`) so generated property suites stay excluded from default non-widget and mutation test runs and execute only under `make test-prop` / `make test-prop-deep`.

#### Scenario: Default tests exclude property target
- **WHEN** a developer runs the standard non-widget test command without enabling `property-tests`
- **THEN** neither workspace property targets nor `gtk-lush-settle` property tests are compiled or executed

#### Scenario: Property target is explicitly enabled
- **WHEN** a developer runs `make test-prop` (`CARGO_TEST_PROP` plus `--lib` for `gtk-lush-settle`)
- **THEN** the command enables `property-tests` and executes both workspace `--test properties` targets and `gtk-lush-settle` `--lib` property tests

### Requirement: Bounded Property Runtime
The project SHALL bound property-test runtime with explicit case counts, input
sizes, shrink limits, and timeouts suitable for CI feedback.

#### Scenario: Pull request property run uses modest case counts
- **WHEN** property tests run in the pull-request CI lane
- **THEN** each property test uses a documented modest case count rather than an unbounded or default-deep generated-input run

#### Scenario: Generated input domains are bounded
- **WHEN** a property strategy generates strings, paths, vectors, Markdown fragments, or replacement lists
- **THEN** the strategy constrains size and shape so the property lane remains predictable

#### Scenario: Deeper run is opt-in
- **WHEN** maintainers want higher property-test case counts
- **THEN** they run a scheduled, manual, or explicitly configured deep property lane instead of increasing the default pull-request cost

### Requirement: Regression Persistence
The project SHALL preserve minimized failing property cases in a reproducible
form so generated failures become durable regression inputs.

#### Scenario: Property failure is minimized
- **WHEN** `proptest` finds and shrinks a failing input
- **THEN** the minimized failure is persisted or otherwise documented so the same case can be rerun

#### Scenario: Regression case remains reviewable
- **WHEN** a persisted property regression file is added or changed
- **THEN** the file location and purpose are documented for maintainers reviewing the change

### Requirement: Initial Property Coverage
The project SHALL add initial property tests for pure deterministic LushText
logic where useful invariants can be stated independently of GTK widgets,
watcher timing, or live filesystem sessions.

#### Scenario: Inline footnote invariants are covered
- **WHEN** generated Markdown snippets include bounded inline-footnote-like syntax
- **THEN** property tests verify that protected regions remain unchanged and generated labels do not collide with existing labels

#### Scenario: Search replacement invariants are covered
- **WHEN** generated replacement lists target bounded lines and ranges
- **THEN** property tests verify ordering, clipping, and no-panic behavior for deterministic replacement helpers

#### Scenario: Path rebasing invariants are covered
- **WHEN** generated old roots, new roots, and candidate paths are evaluated
- **THEN** property tests verify that only paths under the old root are rebased

#### Scenario: Palette ordering invariants are covered
- **WHEN** generated scored results are merged and truncated
- **THEN** property tests verify descending score order, max limits, and stable tie handling

#### Scenario: Encoding and sidecar invariants are covered
- **WHEN** generated encodings, line endings, or sidecar identity inputs are evaluated
- **THEN** property tests verify deterministic identifiers, separators, and hash behavior

### Requirement: Round-Trip Property Coverage
The project SHALL extend the property-test lane with bounded round-trip
properties for deterministic save-formatting, session persistence models, draft
persistence models, and Replace All undo behavior.

#### Scenario: EditorConfig save formatting is idempotent
- **WHEN** generated bounded text is formatted with generated
  `trim_trailing_whitespace` and `insert_final_newline` overrides
- **THEN** applying the same save-formatting overrides a second time produces
  byte-identical text to the first formatted result

#### Scenario: Session models serialize and deserialize stably
- **WHEN** generated bounded `SessionData` and `SessionTab` values are serialized
  to JSON and deserialized
- **THEN** the deserialized values preserve tab paths, draft IDs, cursor and
  scroll positions, pinned state, and active-tab index values

#### Scenario: Draft models serialize and deserialize stably
- **WHEN** generated bounded `DraftManifest` and `DraftEntry` values are
  serialized to JSON and deserialized
- **THEN** the deserialized values preserve draft IDs, optional original paths,
  original mtimes, saved timestamps, and entry ordering

#### Scenario: Replace All undo restores original bytes
- **WHEN** generated bounded file contents receive generated Replace All
  replacements and the resulting undo backup is immediately applied
- **THEN** every non-diverged file restored by undo matches its original bytes
  exactly
- **AND** the undo outcome leaves no remaining backup entries for successfully
  restored files

### Requirement: Property Test Documentation
The project SHALL document how property tests relate to example tests, mutation
tests, widget tests, benchmarks, and dependency-policy checks.

#### Scenario: Developer reads property testing docs
- **WHEN** a developer opens the property-testing documentation
- **THEN** they can see how to run the property lane, how case counts are chosen, how failures are reproduced, and which code is intentionally out of scope

#### Scenario: Build rules mention property testing
- **WHEN** an agent or maintainer reads the project build rules
- **THEN** the property-test command and mutation-lane separation are documented alongside the other test gates

### Requirement: Expanded Property Documentation
The project SHALL document the expanded round-trip property coverage and the
deterministic tempdir service-property boundary.

#### Scenario: Developer reviews property scope
- **WHEN** a developer reads property-testing documentation or agent build rules
- **THEN** the documentation lists the added round-trip coverage areas and
  explains that bounded tempdir-backed service properties are allowed only for
  deterministic non-GTK workflows

### Requirement: Property Test Scope Boundary
The project SHALL keep GTK widget behavior, compositor-driven UI behavior, filesystem watcher timing, file chooser flows, and live session behavior outside the property lane, while hosting `gtk-lush-widgets` pure slice/scroll geometry property tests directly inside `crates/gtk-lush/widgets/tests/properties.rs` behind the `property-tests` feature.

#### Scenario: Candidate property requires GTK session state
- **WHEN** a proposed property test would need a live GTK widget, compositor, D-Bus session, or file chooser
- **THEN** the behavior remains covered by the widget harness or is first extracted into deterministic helper logic

#### Scenario: Slice geometry property tests live in gtk-lush-widgets
- **WHEN** `make test-prop` and `make proof-strength` run
- **THEN** `crates/gtk-lush/widgets/tests/properties.rs` covers `pub` functions (`viewport_slice`, `outer_scroll_request`, `classify_child_scroll`), `src/` `--lib` properties cover `pub(crate)` functions (`whole_pixel_band`, `band_floor`, `classify_child_scroll_in_frame`), and `scripts/proof-strength.py` uses `gtk-lush-widgets/property-tests`

### Requirement: Deterministic Property Scope
The property-test lane SHALL permit tiny deterministic tempdir-backed service
properties while continuing to exclude GTK widgets, live sessions, and
environment-dependent workflows.

#### Scenario: Tempdir-backed service property is deterministic
- **WHEN** a property needs real files to exercise production service behavior
- **THEN** the property uses bounded temporary directories, tiny files, and
  deterministic inputs
- **AND** it does not start GTK, watchers, file choosers, D-Bus, portals, or a
  compositor

#### Scenario: Broad workflow remains out of scope
- **WHEN** a proposed generated-input test depends on widget construction,
  watcher timing, file chooser behavior, portal state, or live session restore
- **THEN** the behavior remains covered by widget/integration/fuzzing tests or is
  first extracted into deterministic helper logic

### Requirement: Model-based conformance properties
The property lane SHALL host conformance properties that generate bounded
operation scripts and run them against real non-GTK shells over tiny
temporary directories, in lockstep with a proven core and its model. Each
operation SHALL choose among the model's enabled actions, so that every
script is valid and proptest's own shrinking applies. Each property SHALL
declare its script bound, case count, shrink budget, and reach floors. No
state-machine testing dependency SHALL be added.

#### Scenario: A failing script shrinks to a minimal sequence
- **WHEN** a conformance property fails
- **THEN** proptest shrinks the operation script by removing and simplifying operations, every candidate remains a valid script, and the minimized script is written to the property regression file and promoted to a deterministic test before the fix

#### Scenario: Generated scripts reach the protocol
- **WHEN** the reach test interprets the drafts property's strategy over the journal model, at its default case count with a fixed seed
- **THEN** the counts of body writes, commits, deletion steps, restores, cleanups, and startups each meet their recorded floor

#### Scenario: The pull-request lane stays within budget
- **WHEN** `make test-prop` runs with the default case count
- **THEN** each conformance property completes within its recorded budget, and higher counts run only through `make test-prop-deep`

#### Scenario: Conformance properties stay off GTK
- **WHEN** a conformance property runs
- **THEN** it constructs no GTK widget, starts no watcher, and uses no D-Bus, portal, or compositor
