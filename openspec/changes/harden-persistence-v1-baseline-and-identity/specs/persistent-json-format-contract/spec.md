# persistent-json-format-contract Delta

## MODIFIED Requirements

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

## ADDED Requirements

### Requirement: Persisted path and snapshot identifiers use lossless SHA-256 hashing
The system SHALL derive deterministic `sidecar_id`, `draft_id`, and upgrade backup leaf identifiers via SHA-256 (128-bit lowercase hex prefix) over lossless path bytes (`as_os_str().as_encoded_bytes()`), replacing 64-bit FNV-1a over lossy UTF-8 strings.

#### Scenario: Non-UTF-8 distinct paths never collide
- **WHEN** two distinct non-UTF-8 byte paths are hashed for sidecar or draft identities
- **THEN** `stable_path_hash` produces distinct SHA-256-derived identifiers rather than collapsing lossy replacement characters
