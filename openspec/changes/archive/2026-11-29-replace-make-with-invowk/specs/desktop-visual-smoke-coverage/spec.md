# desktop-visual-smoke-coverage Delta Specification

## MODIFIED Requirements

### Requirement: Scheduled End-User Smoke Includes Automation Lane
The scheduled and manually dispatched end-user smoke workflow SHALL run the
D-Bus automation smoke lane alongside the existing host-sensitive visual,
crash-recovery, portal/sandbox, accessibility, and performance smoke lanes.

#### Scenario: Automation lane is present in scheduled smoke matrix
- **WHEN** maintainers inspect the end-user smoke workflow
- **THEN** the smoke-lanes matrix includes an `automation` lane
- **AND** that lane runs `invowk cmd smoke automation --artifact-dir build/smoke`
- **AND** it uploads `build/smoke/automation` as the lane artifact path

#### Scenario: Automation lane preserves artifacts on failure
- **WHEN** the scheduled automation smoke lane fails or skips
- **THEN** the workflow still attempts to upload the automation artifact
  directory
- **AND** the uploaded artifacts include the scenario manifest, summary, warning
  scan, D-Bus/action/catalog/readiness artifacts, logs, and failure or skip
  reason when those files were produced

#### Scenario: Automation lane remains host-sensitive rather than PR-required
- **WHEN** pull-request CI runs the default required checks
- **THEN** the scheduled automation smoke lane is not required as a blocking PR
  check
- **AND** maintainers can still run it through the scheduled/manual end-user
  smoke workflow

#### Scenario: Documentation names automation scheduled coverage
- **WHEN** maintainers read end-user coverage or automation documentation
- **THEN** it identifies `invowk cmd smoke automation` as a scheduled/manual real-process
  D-Bus lane
- **AND** it explains that unsupported compositor, D-Bus, or host-tooling
  environments must report clear skip or failure artifacts instead of false
  passes

### Requirement: End-user visual geometry smoke uses the extracted toolchain
The end-user visual-geometry smoke lane SHALL run LushText's visual invariants exclusively through `cargo gtk-proof run`. `cargo gtk-proof run` SHALL own schema validation, live same-session capture, pixel-anchor comparison, animation-frame proof, warning scans, policy-ready summaries, and bounded artifact generation without retaining `visual-geometry-oracle-smoke`, `scripts/visual-geometry-smoke.py`, or `--oracle python`. The scheduled/manual smoke workflow, `invowk cmd smoke visual-geometry` command, artifact directory, pass/fail/skip/unsupported-host semantics, and reviewable evidence layout MUST remain stable.

#### Scenario: Scheduled visual-geometry lane still uploads evidence
- **WHEN** the scheduled or manually dispatched end-user smoke workflow runs the visual-geometry matrix lane
- **THEN** it executes `invowk cmd smoke visual-geometry --artifact-dir build/smoke` backed by `cargo gtk-proof run`
- **AND** it uploads the documented bounded visual-geometry artifact root

#### Scenario: Unsupported host does not count as coverage
- **WHEN** the smoke host lacks required compositor, screenshot, D-Bus, PipeWire, GStreamer, image tooling, or LushText binary support
- **THEN** the lane reports a distinct skipped or unsupported status with bounded diagnostics
- **AND** proof policy and smoke summaries do not count the skipped invariant as verified

#### Scenario: Local command shape remains stable
- **WHEN** a developer runs `invowk cmd smoke visual-geometry` with `--artifact-dir` (and optional `--base-ref`) flags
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
- **THEN** frozen compatibility fixtures remain tested deterministically by `cargo gtk-proof corpus --parity` without implying live Python-oracle execution during `invowk cmd smoke visual-geometry`

### Requirement: Smoke workflow checks cover the new proof tool
Workflow and policy checks SHALL enforce that the end-user smoke workflow, `invowkfile.cue`, `scripts/smoke-ui.sh`, and proof-policy gates stay aligned with `cargo-gtk-proof` and forbid retired legacy Python visual-runner references (`visual-geometry-oracle-smoke`, `scripts/visual-geometry-smoke.py`, `scripts/visual_geometry_png.py`, and `--oracle python`).

#### Scenario: Smoke workflow matrix remains documented
- **WHEN** `invowk cmd check end-user-smoke-workflow` runs
- **THEN** it accepts the visual-geometry lane command only if it matches `invowk cmd smoke visual-geometry --artifact-dir build/smoke`
- **AND** it verifies all matrix lanes against `invowkfile.cue` and fails if `visual-geometry-oracle-smoke`, `scripts/visual-geometry-smoke.py`, or `--oracle python` appears

#### Scenario: Local policy target matches smoke artifact shape
- **WHEN** `invowk cmd check visual-proof-policy` or `invowk cmd check smoke-proof` validates local visual-sensitive changes
- **THEN** `scripts/check-visual-proof-policy.py` delegates to `cargo-gtk-proof policy` reading the `cargo gtk-proof run` summary shape
- **AND** it rejects stale, missing, skipped, unsupported, or incomplete smoke evidence

#### Scenario: Workflow check preserves Python oracle discoverability
- **WHEN** `invowk cmd check end-user-smoke-workflow` inspects `invowkfile.cue`, `scripts/smoke-ui.sh`, `.github/workflows/end-user-smoke.yml`, and `scripts/check-end-user-smoke-workflow.py`
- **THEN** no `visual-geometry-oracle-smoke` command, `scripts/visual-geometry-smoke.py`, or `--oracle python` diagnostic alias exists, and `invowk cmd smoke visual-geometry` remains the sole default live lane
