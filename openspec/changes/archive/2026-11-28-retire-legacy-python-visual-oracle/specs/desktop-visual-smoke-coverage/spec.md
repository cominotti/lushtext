# Delta Specification: desktop-visual-smoke-coverage

## MODIFIED Requirements

### Requirement: End-user visual geometry smoke uses the extracted toolchain
The end-user visual-geometry smoke lane SHALL run LushText's visual invariants exclusively through `cargo gtk-proof run`. `cargo gtk-proof run` SHALL own schema validation, live same-session capture, pixel-anchor comparison, animation-frame proof, warning scans, policy-ready summaries, and bounded artifact generation without retaining `visual-geometry-oracle-smoke`, `scripts/visual-geometry-smoke.py`, or `--oracle python`. The scheduled/manual smoke workflow, `make visual-geometry-smoke` target, artifact directory, pass/fail/skip/unsupported-host semantics, and reviewable evidence layout MUST remain stable.

#### Scenario: Scheduled visual-geometry lane still uploads evidence
- **WHEN** the scheduled or manually dispatched end-user smoke workflow runs the visual-geometry matrix lane
- **THEN** it executes `make visual-geometry-smoke` backed by `cargo gtk-proof run`
- **AND** it uploads the documented bounded visual-geometry artifact root

#### Scenario: Unsupported host does not count as coverage
- **WHEN** the smoke host lacks required compositor, screenshot, D-Bus, PipeWire, GStreamer, image tooling, or LushText binary support
- **THEN** the lane reports a distinct skipped or unsupported status with bounded diagnostics
- **AND** proof policy and smoke summaries do not count the skipped invariant as verified

#### Scenario: Local command shape remains stable
- **WHEN** a developer runs `make visual-geometry-smoke` with existing artifact directory flags
- **THEN** the command invokes `cargo gtk-proof run` cleanly without Python-oracle fallback targets

### Requirement: Smoke artifacts remain bounded and schema-valid
Visual smoke artifacts produced through `cargo-gtk-proof` SHALL remain bounded, privacy-preserving, and schema-valid. They MUST include enough evidence for review: root summary, per-case summaries, scenario manifests, screenshots or generated fixtures, crop reports, animation reports when required, warning scans, environment details, skip/failure reasons, and Rust engine metadata (with optional historical parity metadata reserved only for frozen `fixtures/proof-corpus/` compatibility fixtures).

#### Scenario: Passing smoke has reviewable proof
- **WHEN** the visual-geometry smoke lane passes
- **THEN** the artifact root contains schema-valid summaries that identify verified invariant IDs, capture modes, rendered-anchor evidence, animation-frame evidence when required, warning-scan status, Rust engine metadata, and schema versions
- **AND** the terminal output points to artifact paths rather than embedding large screenshots or logs

#### Scenario: Failing smoke points to diagnosis
- **WHEN** a visual-geometry smoke case fails
- **THEN** the artifact root preserves the relevant scenario manifest, screenshots or frames, crops, comparison reports, geometry samples, warning scan, and failure reason
- **AND** none of those summaries expose user document text, note bodies, draft bodies, local-history contents, complete search results, or private persistence identifiers

#### Scenario: Parity smoke records oracle comparison
- **WHEN** maintainers inspect frozen `fixtures/proof-corpus/` historical parity fixtures alongside live smoke artifacts
- **THEN** frozen compatibility fixtures remain tested deterministically by `cargo gtk-proof corpus --parity` without implying live Python-oracle execution during `make visual-geometry-smoke`

### Requirement: Smoke workflow checks cover the new proof tool
Workflow and policy checks SHALL enforce that the end-user smoke workflow, `Makefile`, and proof-policy gates stay aligned with `cargo-gtk-proof` and forbid retired legacy Python visual-runner references (`visual-geometry-oracle-smoke`, `scripts/visual-geometry-smoke.py`, `scripts/visual_geometry_png.py`, and `--oracle python`).

#### Scenario: Smoke workflow matrix remains documented
- **WHEN** `make check-end-user-smoke-workflow` runs
- **THEN** it accepts the visual-geometry lane command only if it matches `make visual-geometry-smoke` or `cargo gtk-proof run`
- **AND** it fails if `visual-geometry-oracle-smoke`, `scripts/visual-geometry-smoke.py`, or `--oracle python` appears

#### Scenario: Local policy target matches smoke artifact shape
- **WHEN** `make check-visual-proof-policy` or `make check-smoke-proof` validates local visual-sensitive changes
- **THEN** `scripts/check-visual-proof-policy.py` delegates to `cargo-gtk-proof policy` reading the `cargo gtk-proof run` summary shape
- **AND** it rejects stale, missing, skipped, unsupported, or incomplete smoke evidence

#### Scenario: Workflow check preserves Python oracle discoverability
- **WHEN** `make check-end-user-smoke-workflow` inspects `Makefile`, `.github/workflows/end-user-smoke.yml`, and `scripts/check-end-user-smoke-workflow.py`
- **THEN** no `visual-geometry-oracle-smoke` target, `scripts/visual-geometry-smoke.py`, or `--oracle python` diagnostic alias exists, and `make visual-geometry-smoke` remains the sole default live lane
