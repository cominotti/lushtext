# Delta Specification: gtk-lush-proof-spine

## REMOVED Requirements

### Requirement: Proof spine crate is GTK-free and independently adoptable
**Reason**: Zero production consumers implement `gtk-lush-proof-spine` traits (`crates/lushtext-ui/src/ui/automation.rs` does not import the crate, `lushtext-model` conversions are test-only, and `cargo-gtk-proof` only uses `ArtifactEnvelope` and `ProofStatus`). Deliberately retired per `GOVERNANCE.md` archiving policy.
**Migration**: Inline `ArtifactEnvelope` and `ProofStatus` into `crates/cargo-gtk-proof/src/` and remove the unused family crate.

### Requirement: Spine defines versioned readiness predicates and blockers
**Reason**: Readiness predicates and blocker summaries are owned directly by `lushtext_model::automation` and `ui/automation.rs` without `proof-spine` traits.
**Migration**: Keep `lushtext_model::automation` readiness types intact and delete unused `proof-spine` wrappers.

### Requirement: Spine defines bounded snapshot envelopes
**Reason**: Snapshot envelopes are serialized directly by `lushtext_model::automation` with zero runtime `proof-spine` callers.
**Migration**: Keep `lushtext_model::automation` snapshot serialization intact and remove `to_proof_snapshot` test glue.

### Requirement: Spine defines workflow events
**Reason**: Workflow events are serialized directly by `lushtext_model::automation` with zero runtime `proof-spine` callers.
**Migration**: Keep `lushtext_model::automation` workflow events intact and remove `to_proof_event` test glue.

### Requirement: Spine defines artifact result envelopes
**Reason**: Only `cargo-gtk-proof` consumes `ArtifactEnvelope` and `ProofStatus`.
**Migration**: Inline `ArtifactEnvelope` and `ProofStatus` directly into `crates/cargo-gtk-proof/src/`.

### Requirement: LushText Automation1 adapts to the proof spine without D-Bus drift
**Reason**: `ui/automation.rs` never adopted `proof-spine` traits and `to_proof_*` helpers exist only in `#[cfg(test)]`.
**Migration**: Preserve the documented `Automation1` D-Bus contract and `make check-automation-docs` unchanged while deleting dead `to_proof_*` conversions.
