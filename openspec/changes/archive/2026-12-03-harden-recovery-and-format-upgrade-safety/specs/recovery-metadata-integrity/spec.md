# recovery-metadata-integrity Delta

## MODIFIED Requirements

### Requirement: App-owned recovery metadata is loaded with explicit integrity outcomes
App-owned recovery loaders SHALL classify missing, malformed, non-file, oversized, and transient unreadable states explicitly. Structural corruption is quarantined before replacement, while transient `Unreadable` states MUST leave live files untouched with replacement disallowed (`PreservedDefault`).

#### Scenario: Missing metadata uses a default without a warning
- **WHEN** an app-owned recovery metadata file does not exist
- **THEN** the loader returns the default value with no warning or quarantine action

#### Scenario: Malformed metadata returns diagnostics
- **WHEN** an app-owned recovery metadata file contains invalid JSON
- **THEN** the loader quarantines the broken bytes, returns a default value, and records a diagnostic allowing replacement

#### Scenario: Non-file metadata path is rejected
- **WHEN** an app-owned recovery metadata path resolves to a directory or non-regular file
- **THEN** the loader leaves the entry untouched and sets replacement disallowed

#### Scenario: Transient unreadable metadata never quarantines or allows overwrite
- **WHEN** inspecting or reading live metadata fails with a transient I/O error (`EMFILE`, `ENOMEM`, `EIO`, `EACCES`)
- **THEN** the loader keeps the live file in place without moving it to quarantine
- **AND** `replacement_allowed()` returns `false`, preventing callers such as workspace persistence from overwriting it with defaults

## ADDED Requirements

### Requirement: Recovery decision policy is verified with Kani and fault conformance
A pure recovery-policy decision core SHALL govern quarantine, preservation, and replacement eligibility, proved with Kani so `Unreadable`, `UnsupportedFileKind`, and `FutureVersion` never mutate live paths or allow replacement, and tested in lockstep under `backend_tap` I/O faults.

#### Scenario: Fault-injected recovery conformance preserves live files on transient I/O errors
- **WHEN** `backend_tap` injects read or stat failures while loading recovery metadata
- **THEN** the service preserves the on-disk file and matches the verified recovery policy
