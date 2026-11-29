# Delta Specification: automation-client-tools

## MODIFIED Requirements

### Requirement: Automation client captures live visual geometry repros
`scripts/lushtext-automation.py` SHALL provide a supported live visual-geometry capture command for same-user developers and agents. The command MUST collect bounded live Automation1 state, write reviewable artifacts, and generate a visual-geometry scenario manifest runnable directly via `cargo run -q -p cargo-gtk-proof -- run --scenario-dir ...` without exposing private user text or relying on portal screenshots as proof.

#### Scenario: Live capture writes bounded artifacts
- **WHEN** LushText is running and a developer invokes the live visual-geometry capture command
- **THEN** the command writes a bounded live snapshot, capture manifest, generated scenario file, command metadata, and skip or failure reason when applicable
- **AND** it does not embed document text, note bodies, draft bodies, local-history contents, complete search result text, or private persistence identifiers

#### Scenario: Generated scenario is runnable
- **WHEN** the live capture command succeeds
- **THEN** it prints or records the exact `cargo run -q -p cargo-gtk-proof -- run --scenario-dir ...` command needed to replay the generated case
- **AND** the generated scenario validates against the visual-geometry scenario loader before success is reported

#### Scenario: Overrides handle unknown live fields
- **WHEN** live state does not expose a required scenario value such as fixture kind, color scheme, word-wrap mode, or intended direction
- **THEN** the command accepts explicit override flags or records an actionable missing-field error
- **AND** it exits with a stable status instead of silently guessing

#### Scenario: Live capture distinguishes screenshot context from proof
- **WHEN** the command optionally captures a desktop screenshot for context
- **THEN** the result marks it as contextual evidence only
- **AND** the success status depends on Automation1 state and generated scenario validity, not on the screenshot containing the focused LushText window

### Requirement: Automation client accepts Rust visual proof envelopes
`scripts/lushtext-automation.py artifact-summary` SHALL summarize Rust-produced visual-geometry artifact summaries while preserving its stable result envelope, status vocabulary, exit-code classes, bounded evidence paths, optional frozen parity metadata, and privacy constraints without requiring live Python-oracle output.

#### Scenario: Rust visual summary is reported through the client envelope
- **WHEN** a developer runs `scripts/lushtext-automation.py artifact-summary` against a Rust-produced visual-geometry artifact root
- **THEN** the command returns the documented automation-client result envelope
- **AND** it reports scenario status, verified invariant IDs, engine metadata, schema versions, warning-scan status, skip or failure reason, and bounded evidence paths

#### Scenario: Python oracle summary remains diagnostic
- **WHEN** the automation client summarizes frozen compatibility fixtures in tests
- **THEN** any historical fixture metadata is kept distinguishable from authoritative live Rust proof without invoking legacy Python visual scripts

### Requirement: Client self-test covers proof boundary documentation
`make automation-client-self-test` SHALL cover the artifact-summary shape that Rust proof tooling must preserve, run without a live LushText D-Bus app, and validate the artifact-summary envelope (`ok`, `status`, `command`, `detail`, `data`) across representative Rust-produced success, failure, skipped, unsupported-host, and malformed-artifact envelopes without requiring live Python-oracle outputs.

#### Scenario: Self-test validates visual summary shape
- **WHEN** `make automation-client-self-test` runs
- **THEN** it validates at least one representative visual summary fixture through the automation client's artifact-summary path
- **AND** it proves the client keeps the documented `ok`, `status`, `command`, `detail`, and `data` envelope fields

#### Scenario: Future delegation must fail gracefully
- **WHEN** delegation to the Rust proof tool fails because the tool is missing, unsupported, or returns an unsupported schema
- **THEN** the client reports stable unsupported-host-tooling or artifact-error statuses
- **AND** it does not claim the summary passed

#### Scenario: Rust and Python fixtures stay distinguishable
- **WHEN** the self-test inspects historical fixture metadata alongside Rust-produced summaries
- **THEN** Rust engine metadata remains authoritative and historical fixtures never count as live Rust proof

### Requirement: Client documentation tracks proof-tool boundary
Automation documentation SHALL delineate operations owned by `scripts/lushtext-automation.py` (Automation1 inspection, readiness, actions, artifact summaries) from visual proof operations owned exclusively by `cargo-gtk-proof` (schemas, corpus, live runner, visual policy). The documentation drift check MUST fail (`make check-automation-docs`) when command names, flags, status names, result fields, exit-code classes, engine metadata, or delegation behavior changes without matching docs.

#### Scenario: Docs identify the right tool for visual proof
- **WHEN** users read automation and proof documentation
- **THEN** they see `scripts/lushtext-automation.py` for Automation1 inspection/summaries and `cargo gtk-proof` for schemas, corpus, live execution, and proof policy without legacy Python runner references

#### Scenario: Drift check catches boundary changes
- **WHEN** a proof boundary change renames a client command, flag, output field, status name, or delegation path
- **THEN** `make check-automation-docs` fails until docs and self-tests are updated

#### Scenario: Documentation preserves privacy boundaries
- **WHEN** docs describe Rust visual proof summaries and automation-client delegation
- **THEN** they state that artifact summaries expose bounded paths, counters, statuses, and safe metadata
- **AND** they state that document text, note bodies, draft bodies, local-history contents, complete search result text, raw image data, and private persistence identifiers remain excluded
