# Delta Specification: visual-geometry-invariants

## MODIFIED Requirements

### Requirement: Rust live runner preserves same-session pixel oracle
The visual invariant system SHALL require the Rust live runner to preserve the same-session screenshot-derived pixel oracle before it marks rendered-effect coverage as verified. The runner MUST compare protected regions only across captures from the same process, compositor session, renderer, theme, scale factor, fixture, font configuration, and window size, and it MUST evaluate declared masks and screenshot-derived pixel anchors directly as the sole authoritative pixel oracle.

#### Scenario: Protected regions remain exact
- **WHEN** the Rust runner compares a protected header, status, or chrome crop across paired captures
- **THEN** all unmasked pixels in that protected region match exactly
- **AND** any nonzero difference fails the case with crop, mask, detector, and comparison artifacts

#### Scenario: Rendered anchor drift fails despite stable app geometry
- **WHEN** Automation1 geometry reports a stable rendered-effect crop
- **AND** screenshot-derived anchors for the native, CSS, or compositor-rendered effect drift outside the manifest tolerance
- **THEN** the Rust runner fails the invariant
- **AND** the report records both app-owned geometry and screenshot-derived anchor rows

#### Scenario: Cross-session evidence cannot prove exact equality
- **WHEN** Rust receives screenshots or summaries from different launches or compositor sessions
- **THEN** it refuses to count exact protected-region equality or rendered-anchor proof from those artifacts
- **AND** it may only report bounded diagnostics or unsupported evidence

### Requirement: Rust proof tool preserves invariant migration gates
The visual geometry invariant system SHALL enforce `cargo-gtk-proof` as the sole authoritative live visual proof engine, retiring the legacy Python visual runner (`scripts/visual-geometry-smoke.py`, `scripts/visual_geometry_png.py`, `--oracle python`) while preserving all existing invariant semantics: same-session capture, protected-region comparison, masks, allowed-changing regions, screenshot-derived rendered anchors, app-vs-rendered diagnostics, final geometry stability waits, warning scans, skip reasons, bounded artifacts, and animation-frame stream proof. Frozen `fixtures/proof-corpus/` cases SHALL remain covered deterministically by `cargo gtk-proof corpus` without invoking Python.

#### Scenario: Rust and Python retirement is corpus-gated
- **WHEN** the frozen compatibility corpus is replayed
- **THEN** `cargo gtk-proof corpus` deterministically verifies all pure PNG/status fixtures and representative live-result fixtures without invoking Python scripts
- **AND** the Rust corpus records compared and failed counts

#### Scenario: Runner migration does not weaken pixel oracle
- **WHEN** a rendered-effect invariant is evaluated by the Rust runner
- **THEN** screenshot-derived pixel anchors remain the pass/fail oracle
- **AND** app-owned geometry is used only to bound crops and explain failures

#### Scenario: Rust engine becomes authoritative after parity
- **WHEN** live visual proof runs via `cargo gtk-proof run`
- **THEN** default visual proof summaries identify the Rust engine as the sole authoritative live engine without `--oracle python`
- **AND** frozen `fixtures/proof-corpus/` compatibility fixtures remain documented solely as deterministic regression test inputs

### Requirement: Visual scenario schema descriptors are versioned and published
Visual geometry scenario manifests and generated artifacts SHALL have versioned schema descriptors published in `crates/cargo-gtk-proof/schemas/*.schema.json` and linked from visual proof documentation. The descriptors MUST cover scenario manifests, expanded cases, summary files, comparison reports, animation reports, proof-policy metadata, parity reports, and result envelopes, with unit tests verifying 1-to-1 sync with `DocumentKind` in `model.rs` (excluding `GenericVersioned`).

#### Scenario: Scenario schema validates current manifests
- **WHEN** schema validation runs over `scripts/visual-geometry-scenarios`
- **THEN** every current manifest validates against the supported schema
- **AND** validation failure names the manifest path, schema version, missing or malformed field, and stable status

#### Scenario: Artifact schema validates generated summaries
- **WHEN** a visual-geometry run completes and `cargo test -p cargo-gtk-proof` runs
- **THEN** root summaries, case summaries, comparison reports, animation reports, and skip summaries validate against their supported schemas
- **AND** unsupported schema versions do not count as verified proof
- **AND** unit tests verify the 12 `schemas/*.schema.json` descriptors match `DocumentKind` in `model.rs`

### Requirement: Visual summaries keep engine and compatibility metadata
Visual geometry summaries SHALL identify the Rust engine that produced them (`cargo-gtk-proof`), the tool version, schema versions, scenario source, artifact root, proof-policy fingerprint when available, compatibility-corpus status, and optional frozen parity metadata in historical `fixtures/proof-corpus/` fixtures. Summaries without required Rust engine and schema metadata MUST NOT satisfy visual proof policy.

#### Scenario: Agent can tell which engine produced proof
- **WHEN** a developer or agent reads a visual root summary
- **THEN** it can identify the authoritative Rust runner metadata (`cargo-gtk-proof`) alongside schema and tool versions used for policy validation
- **AND** frozen `fixtures/proof-corpus/` historical fixtures remain clearly separated from live proof

#### Scenario: Policy rejects stale engine metadata
- **WHEN** a summary lacks required Rust engine or schema metadata
- **THEN** proof policy rejects it as incomplete
- **AND** the failure points to the summary path and missing metadata class

#### Scenario: Parity metadata explains wrapper migration
- **WHEN** maintainers inspect historical migration records or frozen `fixtures/proof-corpus/` fixtures
- **THEN** `cargo gtk-proof corpus --parity` validates those deterministic compatibility fixtures without maintaining or invoking a live Python runner

### Requirement: Visual proof policy requires sidebar row proof for slice-sensitive changes
The Rust-authoritative visual proof policy (`crates/cargo-gtk-proof/src/policy.rs`) SHALL require a passing `workspace-tree-rendered-row-anchors` proof for changes to `ViewportSliceBin`, `slice_geometry`, `scroll_request`, the workspace section host, reveal coordination, `workspace-section.blp`/`.ui`, and reveal manifests. `scripts/check-visual-proof-policy.py` SHALL delegate to it, with Rust self-tests covering both required and non-required paths.

#### Scenario: A slice-bin change without sidebar proof is rejected
- **WHEN** a local change edits `crates/gtk-lush/widgets/src/scroll_request.rs` and no matching sidebar proof artifact exists
- **THEN** `make check-visual-proof-policy` (or `make check-smoke-proof`) fails and names `workspace-tree-rendered-row-anchors`

#### Scenario: An unrelated change is not burdened
- **WHEN** a local change edits only `crates/lushtext-services/src/` (such as `draft_service`)
- **THEN** the policy does not require the sidebar invariant

### Requirement: Visual proof policy excludes widget tests and preserves digests across commits
`crates/cargo-gtk-proof/src/policy.rs` (invoked directly or via the thin `scripts/check-visual-proof-policy.py` shim) SHALL exclude `crates/lushtext/tests/widget/` from visual-sensitive smoke triggers and SHALL compute `changed_files` as the union of `base_ref...HEAD` and working-tree status when a base ref is supplied so digests stay identical across staging and commit.

#### Scenario: Widget test edits do not trigger visual-geometry-smoke
- **WHEN** a change modifies `crates/lushtext/tests/widget/window.rs` alone
- **THEN** `cargo-gtk-proof`'s `is_visual_sensitive` predicate returns false and Rust self-tests assert it without maintaining a duplicate Python predicate copy

#### Scenario: Visual digest survives commit under base-ref
- **WHEN** `visual-geometry-smoke` runs with `--base-ref origin/main` on dirty UI edits and those edits are then committed cleanly
- **THEN** `cargo run -q -p cargo-gtk-proof -- policy --base-ref origin/main` passes against the same summary without re-running Mutter
