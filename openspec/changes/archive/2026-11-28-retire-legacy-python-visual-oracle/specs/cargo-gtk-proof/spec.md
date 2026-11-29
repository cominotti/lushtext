# Delta Specification: cargo-gtk-proof

## REMOVED Requirements

### Requirement: Rust live runner preserves explicit Python oracle parity
**Reason**: The legacy Python visual runner (`scripts/visual-geometry-smoke.py`, `scripts/visual_geometry_png.py`) no longer supports newer scenario types (`workspace-tree-reveal`, `first-frame-shell`, `tab-strip-overflow`, `all-tabs-popover`) and `cargo-gtk-proof` is the sole authoritative visual proof runner.
**Migration**: Frozen compatibility corpus fixtures (`fixtures/proof-corpus/*/case.json`) remain covered by `cargo gtk-proof corpus` regression tests without executing Python.

## MODIFIED Requirements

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
