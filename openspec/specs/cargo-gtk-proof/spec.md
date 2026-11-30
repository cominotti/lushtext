## Purpose

Define the Rust `cargo gtk-proof` tool used for visual proof schemas,
compatibility corpus replay, artifact summaries, proof-policy checks, and the
default same-session live visual runner.

## Requirements

### Requirement: Cargo GTK proof tool exposes stable proof subcommands
The workspace SHALL provide a Rust cargo subcommand named `cargo-gtk-proof` whose binary can be invoked through cargo as `cargo gtk-proof`. The tool MUST provide documented subcommands for validating schemas, summarizing artifacts, replaying the compatibility corpus, enforcing proof policy, and executing live visual scenarios (`run`, `schema`, `summarize`, `corpus`, and `policy`). `cargo gtk-proof run` SHALL be the sole authoritative live visual proof runner for LushText visual-geometry proof on supported hosts without `--oracle python` or legacy `rust-staged` live labels.

#### Scenario: Help lists proof subcommands
- **WHEN** a developer runs `cargo gtk-proof --help`
- **THEN** the help output lists `run`, `schema`, `summarize`, `corpus`, and `policy` with default artifact and scenario paths, `RUN FLAGS`, `CORPUS FLAGS`, `POLICY FLAGS`, and tool metadata without Python-oracle flags

#### Scenario: Live runner reports real coverage only after execution
- **WHEN** a developer runs `cargo gtk-proof run` on a supported host with a valid scenario set
- **THEN** the command executes the live visual scenarios through the Rust runner
- **AND** it reports verified invariant IDs only for cases whose screenshots, readiness waits, comparisons, animation evidence, and warning scans passed

#### Scenario: Unsupported live runner does not claim coverage
- **WHEN** a developer runs `cargo gtk-proof run` on an unsupported host or with missing host tooling
- **THEN** the command exits with a stable unsupported-host or skipped status
- **AND** it writes bounded diagnostic artifacts
- **AND** it does not count any visual invariant as verified

### Requirement: Proof tool wording reflects post-parity Rust authority
`cargo-gtk-proof` docs, help text, artifacts, and specs SHALL describe Rust live visual proof as the sole authoritative live visual proof engine without live Python-oracle or staged-runner claims. They MUST NOT describe the Rust live runner as a future implementation slice, a staged non-coverage surface, or secondary to Python. Frozen corpus fixtures MAY retain historical fixture identifiers or serialized compatibility metadata only when documented as deterministic historical regression test data.

#### Scenario: Stale staged wording is removed
- **WHEN** maintainers search proof-tool docs, artifacts, and specs for staged-runner or live Python-oracle wording
- **THEN** no user-facing or canonical text claims a live Python oracle or staged Rust runner exists
- **AND** frozen corpus fixtures remain documented solely as deterministic regression test inputs

#### Scenario: Python path is explicitly diagnostic
- **WHEN** a developer inspects `cargo-gtk-proof` CLI flags, `Makefile` targets, or frozen corpus metadata after retiring the live Python runner
- **THEN** no `--oracle python` mode, `visual-geometry-smoke.py`, `visual_geometry_png.py`, or `visual-geometry-oracle-smoke` target exists
- **AND** historical Python-oracle compatibility data exists solely as frozen diagnostic fixtures in `fixtures/proof-corpus/`

### Requirement: Rust live runner owns bounded process orchestration
`cargo-gtk-proof` SHALL implement the live visual runner with isolated runtime/portal teardown waits, no Python oracle probing or execution, explicit `wait.ok` readiness checks, `Drop` cleanup on capture/child guards, verified PNG CRC/IHDR headers, single-pass crop comparisons, and clean `git status -z` diff detection.

#### Scenario: Live run uses isolated desktop state
- **WHEN** `cargo gtk-proof run` executes visual-geometry scenarios on a supported host
- **THEN** it creates isolated runtime, data, cache, config, D-Bus, and screenshot/session state for the run, cleans runtime dirs after portal unmount, and releases capture/child processes via `Drop` on early error
- **AND** it does not probe or require `/usr/bin/python3` for live execution

#### Scenario: Unsupported host writes non-proof evidence
- **WHEN** the host lacks required compositor, D-Bus, PipeWire, GStreamer, screenshot, image-decoding, or LushText binary support
- **THEN** the run exits with a stable skipped or unsupported-host status
- **AND** the summary records the missing capability
- **AND** no visual invariant is counted as verified

#### Scenario: Same-session capture is preserved
- **WHEN** a scenario declares paired before/after captures
- **THEN** the runner checks `wait.ok` on readiness waits and captures all compared screenshots from the same app process, compositor session, theme, renderer, scale factor, font configuration, fixture, and window size
- **AND** malformed or corrupt PNG chunks fail CRC/IHDR checks rather than silently producing bad pixels

### Requirement: Rust live runner protects artifact privacy and resource budgets
`cargo-gtk-proof` SHALL keep live-runner artifacts bounded and privacy-preserving, rejecting forbidden private field names case-insensitively (`noteBody`, `documentText`, `DRAFT_BODY`), capping sizes, guarding artifact-root resets, and avoiding permanently empty log files or overly broad warning allowlists.

#### Scenario: Terminal output stays bounded
- **WHEN** a run passes, fails, skips, or reports unsupported host tooling
- **THEN** stdout and stderr identify status, high-level detail, and relative evidence paths
- **AND** they do not embed raw screenshots, image bytes, full logs, document text, note bodies, draft bodies, local-history contents, complete search results, or private persistence identifiers

#### Scenario: Artifact root reset is guarded
- **WHEN** the runner prepares an output artifact directory
- **THEN** it refuses to recursively clear unsafe roots such as `/`, the home directory, the repository root, or an empty path
- **AND** it only resets the intended bounded artifact root for the current run

#### Scenario: Mixed-case private keys and portal warnings are handled strictly
- **WHEN** an Automation1 snapshot contains `noteBody` or `DRAFT_BODY`, or logs emit a non-allowlisted GTK warning containing `"portal"`
- **THEN** the privacy filter rejects the mixed-case private key and the warning scanner only allows explicitly cataloged portal substrings (`"xdg-desktop-portal"`, `"portal helper"`)

### Requirement: Tool validates versioned scenario and artifact descriptors
`cargo-gtk-proof` SHALL own its `ArtifactEnvelope` and `ProofStatus` result-envelope types directly and publish and validate versioned machine-readable schema descriptors for visual scenario manifests, expanded cases, comparison reports, animation reports, root summaries, proof-policy metadata, and artifact-summary result envelopes. The tool MUST reject unsupported schema versions and malformed required fields with stable diagnostics.

#### Scenario: Valid scenario schema is accepted
- **WHEN** a scenario manifest declares a supported schema version and includes required fields such as scenario identity, case matrix, capture steps, readiness predicates, protected regions, allowed-changing regions, and pixel anchors when required
- **THEN** schema validation succeeds
- **AND** the expanded case output records the schema/tool versions used

#### Scenario: Unsupported schema version fails clearly
- **WHEN** a manifest, summary, or policy file declares an unsupported schema version
- **THEN** the tool rejects it with `ProofStatus::UnsupportedSchemaVersion` owned by `cargo-gtk-proof`
- **AND** it preserves the offending file path without claiming proof coverage

### Requirement: Tool preserves visual-geometry compatibility boundaries
`cargo-gtk-proof` SHALL implement the Rust visual proof surface: versioned schemas, bounded result envelopes, pure PNG crop/diff/anchor primitives, frozen corpus regression replay, proof-policy evaluation, same-session runner orchestration, Automation1 readiness/action integration, warning scans, and animation-frame stream proof without maintaining a parallel Python live runner.

#### Scenario: Pure PNG corpus is replayed
- **WHEN** the compatibility corpus contains exact comparison, masked comparison, pixel-anchor, minimap-detector, and drift regression cases
- **THEN** the Rust tool produces the expected pass/fail decision for those bounded fixtures
- **AND** the corpus command reports compared and failed counts in a stable result envelope

#### Scenario: Rendered pixel oracle is preserved in Rust
- **WHEN** the Rust live runner evaluates native toolkit-rendered, CSS-rendered, or compositor-rendered effects
- **THEN** screenshot-derived pixel anchors remain the pass/fail oracle for rendered effects
- **AND** app-owned geometry alone cannot satisfy the invariant
- **AND** the report identifies any app-vs-rendered disagreement with bounded crop and detector artifacts

#### Scenario: Python compatibility path is explicit
- **WHEN** maintainers verify historical compatibility fixtures via `cargo gtk-proof corpus`
- **THEN** Rust replays all frozen corpus cases deterministically without invoking Python scripts

### Requirement: Tool preserves animation proof policy semantics
`cargo-gtk-proof` SHALL preserve the policy semantics that make animation
proof meaningful while moving live capture to Rust. Rust live execution and
policy self-tests MUST reject final-settle-only evidence, missing stream mode,
missing mapped intermediate PNG evidence, stale frame/sample pairing, missing
anchors, and rendered pixel drift hidden by app geometry.

#### Scenario: Intermediate animation evidence remains required by policy
- **WHEN** an animation-frame invariant is declared in a proof summary
- **THEN** Rust policy rejects the summary unless at least one evaluated frame
  maps to an intermediate transition phase inside the declared skew bound
- **AND** final-settle-only evidence is not counted as animation proof

#### Scenario: Rust runner records timestamp-correlated stream proof
- **WHEN** a live visual scenario declares animation-frame proof
- **THEN** the Rust runner captures a bounded screenshot stream during the
  action
- **AND** it records timestamped Automation1 geometry samples for the same
  window
- **AND** it writes per-frame pass/fail rows, mapped sample timestamps,
  intermediate-frame counts, maximum skew, required anchor results, and bounded
  failure artifacts

#### Scenario: Animation negative cases are stable
- **WHEN** the Rust proof-policy self-tests run
- **THEN** stale frame/sample pairing, missing stream mode, missing mapped
  intermediate PNG, missing required anchors, rendered drift hidden by app
  geometry, and final-settle-only fixtures fail with stable statuses
- **AND** no raw image data is embedded in terminal output

### Requirement: Compatibility corpus preserves Python oracle parity
`cargo-gtk-proof` SHALL retain its frozen compatibility corpus (`DocumentKind::ParityReport`, `parity-report.schema.json`) as deterministic Rust-only regression tests. The corpus MUST cover checked-in status fixtures, pure PNG comparison/detector fixtures, and representative live-result fixtures for passing, failing, skipped, unsupported-host, missing-manifest, malformed-artifact, missing-anchor, rendered-anchor drift, warning-scan failure, stale frame/sample pairing, final-settle-only, and passing animation cases.

#### Scenario: Corpus parity reports drift
- **WHEN** any frozen compatibility corpus fixture fails its expected Rust decision, status, or artifact contract
- **THEN** `cargo gtk-proof corpus` reports the failing fixture case identity and diagnostic path

#### Scenario: Corpus records replay metadata
- **WHEN** a corpus replay completes
- **THEN** the result envelope records the corpus root, Rust tool metadata, schema version, compared count, failed count, and check details
- **AND** this metadata is available to proof-policy checks and CI logs

#### Scenario: Negative corpus cases stay deterministic
- **WHEN** corpus replay evaluates malformed, warning-scan, rendered-drift, stale-frame, missing-anchor, and final-settle-only fixtures
- **THEN** each fixture produces the documented failure status
- **AND** the replay remains independent of live compositor availability

### Requirement: Proof policy is Rust-authoritative
`crates/cargo-gtk-proof/src/policy.rs` SHALL be the single source of truth for visual-sensitive detection, `--query-required`, `--check-paths`, invariant mapping, fingerprint matching, artifact validation, and negative self-tests. The Rust policy MUST preserve visual-sensitive file detection, required invariant mapping, fingerprint matching, artifact-summary validation, negative self-tests, status vocabulary, and unsupported-host semantics. `scripts/check-visual-proof-policy.py` SHALL be a thin delegating shim (retaining `LUSHTEXT_PRECOMMIT=1` support), and MUST NOT mask Rust policy failures.

#### Scenario: Negative self-tests still fail
- **WHEN** the Rust proof-policy self-tests run
- **THEN** cases for final-settle-only evidence, missing stream mode, no mapped intermediate PNG, stale frame/sample pairing, missing required anchors, rendered pixel drift hidden by app geometry, stale fingerprints, missing summaries, and unsupported-host overclaiming all fail with stable statuses

#### Scenario: Sensitive change requires current proof
- **WHEN** a local diff touches visual-sensitive paths
- **THEN** the Rust policy requires a current passing visual-geometry summary whose fingerprint matches the diff and whose verified invariant IDs cover the required rendered and animation invariants
- **AND** skipped or unsupported-host summaries do not satisfy the policy

#### Scenario: Compatibility wrapper cannot mask Rust policy failure
- **WHEN** `scripts/check-visual-proof-policy.py` delegates to `cargo-gtk-proof policy` and Rust rejects the provided evidence or fails to launch
- **THEN** the wrapper exits nonzero fail-closed with the documented policy status preserving the Rust evidence path and bounded failure detail

### Requirement: Existing LushText visual commands remain stable
LushText visual proof wrappers (`make visual-geometry-smoke`, `make smoke-ui`, `make check-visual-proof-policy`, `make check-smoke-proof`) SHALL remain functional and delegate exclusively to `cargo-gtk-proof` without legacy `visual-geometry-oracle-smoke` Python aliases. Wrappers MUST preserve documented flags, default artifact locations, result envelopes, and exit-code classes.

#### Scenario: Visual geometry smoke target uses Rust by default
- **WHEN** `make visual-geometry-smoke` runs
- **THEN** it invokes `cargo gtk-proof run`, writes the documented bounded artifact directory shape, and records the Rust engine metadata

#### Scenario: Compatibility alias preserves Python diagnostics
- **WHEN** maintainers search `Makefile` and `scripts/check-end-user-smoke-workflow.py` after retiring the legacy `visual-geometry-oracle-smoke` compatibility alias
- **THEN** `visual-geometry-oracle-smoke` is absent, `make visual-geometry-smoke` is the single supported live visual-geometry smoke entrypoint, and historical Python diagnostic comparisons remain confined to `cargo gtk-proof corpus --parity`

#### Scenario: Proof policy target has Rust parity evidence
- **WHEN** `cargo gtk-proof policy --self-test` and `make check-visual-proof-policy` run
- **THEN** `check-visual-proof-policy.py` delegates directly to `cargo-gtk-proof policy` with zero duplicate Python predicate code

### Requirement: Tool supports the workspace-tree-reveal scenario type

`cargo-gtk-proof` SHALL accept scenario manifests with `scenario_type` `workspace-tree-reveal`. Schema validation SHALL require a non-empty `matrix.fixture_kinds` drawn from `beyond-cap`, `nested-beyond-cap`, `two-workspaces`, and `already-visible`, and SHALL reject any other kind. The live runner SHALL prepare each case in its isolated data directory by generating the fixture folder tree (at least 300 entries in the revealed directory for every kind except `already-visible`, so the case crosses GTK's 200-row realized cap) and writing `workspaces.json` in the versioned workspace-state envelope, wait for `workspace-refresh-complete` before the before-capture, use `reveal-workspace-path` with the fixture's target path as the primary action, and wait for `workspace-path-revealed` and `visual-geometry-settled` before the after-capture. Fixture file names SHALL be synthetic and SHALL NOT appear in any artifact beyond the case's own fixture directory.

The runner SHALL evaluate these relationship assertions from the after-snapshot: `revealed-row-inside-sidebar-viewport`, `neighbour-rows-contiguous` (the revealed row and its neighbours tile at one constant pitch: each row starts where the previous ends plus the rows' common CSS margin, with zero logical pixels of tolerance), `revealed-row-at-rest` (two snapshots taken after readiness report identical reveal surfaces), and, for `already-visible`, `outer-scroll-unchanged` and `section-header-unchanged` between before and after snapshots. An unsupported fixture kind, a missing reveal surface, or a reveal status other than `revealed` SHALL fail the case with a named reason.

#### Scenario: A valid reveal manifest expands into cases
- **WHEN** `cargo gtk-proof schema` validates, and the scenario loader expands, a `workspace-tree-reveal` manifest with two sizes, two color schemes, and three fixture kinds
- **THEN** it expands twelve cases with stable case IDs and reports the manifest valid

#### Scenario: An unknown fixture kind is rejected
- **WHEN** the manifest lists fixture kind `huge`
- **THEN** validation fails and names the unsupported fixture kind

#### Scenario: A failed reveal fails the case
- **WHEN** the application reports reveal status `unsettled` for a case
- **THEN** the case fails with a reason naming the reveal status, and its artifacts are still written

#### Scenario: Gapped neighbour rows fail the relationship
- **WHEN** a replayed after-snapshot places a neighbour row one pixel below the end of the previous row
- **THEN** `neighbour-rows-contiguous` fails and names both rectangles

### Requirement: Live runner starts its session through the helper
The `cargo-gtk-proof` live runner SHALL start its session bus, compositor, PipeWire and WirePlumber only through the `gtk-lush-proof-harness` session library, in the `screencast` profile. It SHALL report a `SESSION-HYGIENE:` verdict as a failed case and SHALL NOT count any invariant from that case as verified.

#### Scenario: A live case runs
- **WHEN** `cargo gtk-proof run` executes a visual-geometry case
- **THEN** the case's runtime report names the helper and its profile instead of `dbus-run-session`, and the case's artifacts include the helper's hygiene report

#### Scenario: A dirty session fails the case
- **WHEN** the helper reports a violation for a case's session
- **THEN** the case's status is failed with `failure_status: session-hygiene`, and the run's summary counts it

### Requirement: Child process exit classification and log-reader lifecycle avoid paired booleans
`cargo-gtk-proof` SHALL represent command termination with an algebraic `ProcessExit` enum (`Exited`, `TerminatedBySignal`, `TimedOut`) instead of paired `(exit_code: Option<i32>, timed_out: bool)` fields, and SHALL group `LoggedChild` reader handles into `Option<ChildLogReaders>`.

#### Scenario: Timed-out child outcome cannot report normal exit without timeout state
- **WHEN** `wait_or_kill` kills a timed-out helper child
- **THEN** it returns `ProcessExit::TimedOut` rather than an uncoupled `(Option<i32>, bool)` tuple
