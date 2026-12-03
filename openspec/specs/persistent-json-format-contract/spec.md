# persistent-json-format-contract Specification

## Purpose
Define the public app-owned JSON format contract so long-lived LushText metadata uses explicit versioned envelopes, unsupported pre-public shapes are preserved safely, and future storage changes stay deliberate.

## Requirements

### Requirement: Long-lived app-owned JSON uses a versioned envelope
The system SHALL persist every long-lived app-owned JSON document, including `recent-documents.json`, as a pretty JSON envelope with `kind`, per-kind integer `version`, and `data`. Ordinary runtime loaders MUST validate both `kind` and that kind's supported version before decoding `data`.

#### Scenario: Save a v1 JSON document
- **WHEN** the system saves a long-lived app-owned JSON document
- **THEN** the written JSON contains a stable `kind` field identifying the document class
- **AND** it contains that kind's supported integer `version`
- **AND** it contains the document payload under `data`

#### Scenario: Load a matching v1 JSON document
- **WHEN** the system loads a JSON document whose `kind` matches the requested metadata class and whose `version` equals that kind's supported version
- **THEN** it deserializes the `data` payload into that metadata class
- **AND** unknown envelope or payload fields do not prevent loading when the supported schema can otherwise be read

#### Scenario: Save and load recent documents with a v1 envelope
- **WHEN** LushText saves or loads `recent-documents.json`
- **THEN** it wraps entries in the `dev.cominotti.lushtext.recent-documents` v1 envelope
- **AND** a corrupt or bare pre-public `recent-documents.json` still recovers cleanly without blocking startup

### Requirement: Runtime JSON loading is a clean break from pre-public bare shapes
The system SHALL NOT include permanent old-format readers in ordinary runtime metadata loaders. A bare JSON value, wrong-kind envelope, unsupported future version, or otherwise unsupported shape MUST be treated as unsupported metadata by normal readers rather than migrated by ordinary app startup. Supported older versioned envelopes MAY be parsed only by the sealed format-upgrade workflow before normal metadata consumers run.

#### Scenario: Bare old JSON is unsupported at runtime
- **WHEN** a long-lived JSON metadata path contains a pre-public bare JSON value instead of a supported envelope
- **THEN** the runtime reports an unsupported-format recovery diagnostic
- **AND** it does not parse the bare value as a compatibility format

#### Scenario: Wrong document kind is unsupported
- **WHEN** a JSON metadata path contains an envelope whose `kind` does not match the loader's requested metadata class
- **THEN** the runtime reports an unsupported-format recovery diagnostic
- **AND** it does not deserialize that payload into the requested model

#### Scenario: Unsupported future version is preserved
- **WHEN** a JSON metadata path contains an envelope with a recognized kind but a version newer than this binary supports
- **THEN** the runtime reports an unsupported-version recovery diagnostic
- **AND** it does not overwrite the original metadata until preservation has succeeded or replacement is explicitly disallowed
- **AND** the format-upgrade workflow does not offer a downgrade conversion for that file

#### Scenario: Supported older version is parsed only by upgrade workflow
- **WHEN** a long-lived JSON metadata path contains a recognized kind with an older version for which this binary has a tested converter
- **THEN** ordinary latest-format readers still reject it as unsupported-version if it reaches them unconverted
- **AND** only the sealed format-upgrade workflow may deserialize it as an upgrade input

### Requirement: Unsupported JSON is preserved before replacement
The system SHALL preserve unsupported, malformed, wrong-kind, or unsupported-version JSON metadata before writing a latest-format replacement for the same logical state. If preservation cannot be completed, the system MUST leave the original metadata untouched and MUST report that replacement is unsafe.

#### Scenario: Unsupported old JSON is quarantined before reset
- **WHEN** a metadata file contains unsupported pre-public JSON and the app needs to continue with default latest-format state
- **THEN** the original metadata is moved or copied into app-owned quarantine storage first
- **AND** only then may the app write a latest-format replacement

#### Scenario: Preservation failure blocks replacement
- **WHEN** unsupported JSON cannot be quarantined or otherwise preserved
- **THEN** the app does not overwrite the original metadata with a default latest-format file
- **AND** the recovery diagnostic marks replacement as unsafe

### Requirement: App-owned format upgrades stay sealed from ordinary readers
The project SHALL keep format upgrades sealed in a dedicated service supporting per-kind target versions and chained multi-step converters (`v1 -> v2 -> ... -> latest`) verified acyclic and terminating, separate from latest-format runtime readers.

#### Scenario: Upgrade workflow writes latest envelopes
- **WHEN** the format-upgrade service converts a supported older versioned document
- **THEN** it runs inside the sealed upgrade service rather than ordinary runtime readers
- **AND** the written output uses the target kind's latest envelope and schema

#### Scenario: Converter coverage is explicit per version step
- **WHEN** a future release introduces a format version bump for one document kind
- **THEN** that kind's target version advances independently and only tested step converters run in sequence

#### Scenario: Current v1 baseline is a no-op
- **WHEN** app-owned metadata is already at each kind's latest v1 envelope
- **THEN** the format-upgrade scan reports current status and performs no rewrites

#### Scenario: Chained multi-step converter upgrades through intermediate versions
- **WHEN** a kind advances from v1 to v3 with `v1 -> v2` and `v2 -> v3` converters registered
- **THEN** the registry resolves the acyclic step path deterministically and produces a valid v3 envelope

### Requirement: JSON format fixtures define the public contract
The project SHALL maintain deterministic fixture coverage for the public JSON format contract. Fixtures MUST cover valid latest-format documents, missing optional fields, unknown fields, malformed inputs, unsupported old-shape inputs, wrong-kind inputs, unsupported versions, oversized metadata where applicable, and supported older-version conversion fixtures when such converters exist.

#### Scenario: Valid fixture proves stable shape
- **WHEN** a valid v1 fixture is loaded in tests
- **THEN** it produces the expected domain value
- **AND** re-saving that value preserves the envelope contract

#### Scenario: Unsupported old-shape fixture stays unsupported
- **WHEN** an unsupported pre-public JSON fixture is loaded by runtime tests
- **THEN** the loader returns a recovery diagnostic rather than a migrated domain value
- **AND** the fixture is preserved before replacement is allowed

### Requirement: SQLite remains a future index or cache only
The system SHALL NOT introduce SQLite as the source of truth for this JSON hardening change. SQLite MAY be reconsidered later only for index or cache workloads that need cross-document querying, global notes or history views, persistent file indexing, sync metadata, or similarly database-shaped behavior.

#### Scenario: Current JSON state remains source of truth
- **WHEN** the JSON hardening change is implemented
- **THEN** long-lived app-owned state remains persisted as pretty JSON or plain text bodies as appropriate
- **AND** no SQLite runtime dependency is required

#### Scenario: Future SQLite use is index-shaped
- **WHEN** a later feature needs global querying across many records
- **THEN** SQLite may be proposed as an index or cache layer
- **AND** that later proposal must define how it preserves inspectable source-of-truth data or intentionally replaces it

### Requirement: Persisted path and snapshot identifiers use lossless SHA-256 hashing
The system SHALL derive deterministic `sidecar_id`, `draft_id`, and upgrade backup leaf identifiers via SHA-256 (128-bit lowercase hex prefix) over lossless path bytes (`as_os_str().as_encoded_bytes()`), replacing 64-bit FNV-1a over lossy UTF-8 strings.

#### Scenario: Non-UTF-8 distinct paths never collide
- **WHEN** two distinct non-UTF-8 byte paths are hashed for sidecar or draft identities
- **THEN** `stable_path_hash` produces distinct SHA-256-derived identifiers rather than collapsing lossy replacement characters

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
