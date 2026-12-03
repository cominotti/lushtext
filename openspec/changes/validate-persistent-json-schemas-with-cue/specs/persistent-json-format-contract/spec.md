## ADDED Requirements

### Requirement: Declarative CUE schemas lockstep-validate every persisted v1 JSON kind in CI
The project SHALL maintain declarative CUE v1 schemas covering every persisted `KIND_*` constant in `json_format.rs` with 1-to-1 parity. CI and `invowk cmd check json-schemas` SHALL run `cue vet` against Rust-serialized fixtures proving writer output satisfies closed v1 schemas, additive unknown fields satisfy open reader schemas, and invalid fixtures fail.

#### Scenario: Rust-serialized v1 fixtures satisfy closed CUE writer schemas
- **WHEN** the test-only exporter serializes minimal and maximal valid instances of all 17 `KIND_*` types, including `.jsonl` stream entries for `KIND_REPLACE_UNDO_STREAM_ENTRY`
- **THEN** `cue vet` accepts every writer fixture against its closed `#<Kind>V1` CUE schema with zero errors

#### Scenario: Forward-compatible unknown fields pass open reader validation
- **WHEN** valid v1 fixtures include additive unknown envelope or payload fields per the forward-compatibility contract
- **THEN** the open reader CUE schemas accept those fixtures while closed writer schemas continue rejecting undocumented writer fields

#### Scenario: Negative fixtures and schema-kind drift fail closed
- **WHEN** a fixture contains an undocumented writer field, wrong `kind` or `version`, malformed 64-hex `ContentSha256` or 32-hex `SidecarId`, invalid tagged enum variant, or `json_format.rs` adds a `KIND_*` without a matching CUE schema
- **THEN** `scripts/check-json-schemas.py` fails closed and names the mismatched kind or schema error

### Requirement: CUE validation tooling stays outside shipped binaries and uses pinned checksums
CUE schema validation SHALL run strictly as an external development and CI check using a checksum-pinned `cue` CLI declared in `scripts/tooling-pins.toml` and installed via `scripts/install-ci-tool.sh`. No CUE runtime, FFI binding, or Go/WASM dependency SHALL enter shipped Rust crates, `Cargo.lock`, or Flatpak packaging.

#### Scenario: Checksum-pinned cue install refuses tampered archives
- **WHEN** `scripts/install-ci-tool.sh` fetches or verifies the pinned `[tools.cue]` archive against `scripts/tooling-pins.toml`
- **THEN** a matching SHA-256 installs `cue` cleanly and verifies its multiline `cue version` output, while any tampered archive fails before extraction

#### Scenario: Shipped binary and Flatpak manifest carry zero CUE runtime dependencies
- **WHEN** CUE CI schema validation is wired into `invowkfile.cue`, `scripts/check-policy.sh`, and `.github/workflows/ci.yml`
- **THEN** `Cargo.toml`, `Cargo.lock`, `cargo-sources.json`, and `build-aux/dev.cominotti.lushtext.Flatpak.json` contain zero CUE, Go, or WASM dependencies
