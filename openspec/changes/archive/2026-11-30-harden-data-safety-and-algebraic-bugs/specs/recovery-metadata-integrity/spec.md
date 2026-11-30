## ADDED Requirements

### Requirement: Recovery diagnostics derive replacement safety from preservation status
`RecoveryPreservation` SHALL distinguish replaceable quarantine moves (`CopiedToQuarantine`) from original-preserving copies (`CopiedKeepingOriginal`), and `RecoveryDiagnostic` SHALL expose `replacement_allowed(&self) -> bool` derived from `RecoveryPreservation` rather than a redundant public boolean field.

#### Scenario: In-place preservation and original-preserving copy never allow replacement
- **WHEN** a diagnostic records `RecoveryPreservation::PreservedInPlace` or `RecoveryPreservation::CopiedKeepingOriginal` (via `copy_into_quarantine`)
- **THEN** `replacement_allowed()` returns `false` and no caller can construct a contradictory `true` field

### Requirement: JSON envelope decoding avoids full AST clones and u32 version truncation
Envelope decoding in `json_format` SHALL take ownership of the `"data"` value without deep-cloning the parsed JSON tree, and unsupported-version diagnostics SHALL retain the full `u64` version number instead of clamping to `u32::MAX`.

#### Scenario: Future version above u32::MAX is preserved accurately
- **WHEN** recovery or format preflight reads an envelope declaring version `5_000_000_000`
- **THEN** the resulting unsupported-version diagnostic preserves `5_000_000_000` rather than substituting `u32::MAX`
