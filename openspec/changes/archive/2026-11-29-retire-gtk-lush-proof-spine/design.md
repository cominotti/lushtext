# Design: Retire `gtk-lush-proof-spine` (All-or-Nothing Cleanup)

## Context

`gtk-lush-proof-spine` (485 LOC + 62 LOC example) has zero production trait implementors: `ui/automation.rs` ignores it, `lushtext-model/src/automation/mod.rs` uses 4 `to_proof_*` helpers strictly in `#[cfg(test)]`, and `cargo-gtk-proof` uses only `ArtifactEnvelope` and `ProofStatus` (2 of 16 public items). Under `GOVERNANCE.md:114-121` and `gtk-lush-stewardship`, unused crates should be retired cleanly rather than carried indefinitely.

## Decisions

### 1. Inline `ArtifactEnvelope` & `ProofStatus` into `cargo-gtk-proof` and delete `proof-spine` completely
- **Decision**: Move `ArtifactEnvelope` and `ProofStatus` directly into `crates/cargo-gtk-proof/src/model.rs` (or `envelope.rs`), preserving the exact nested `version: VersionInfo` JSON wire serialization (`ok`, `status`, `command`, `detail`, `version: { schema_version, interface_version, tool_version }`, `data`) and aligning cleanly with `ArtifactEnvelopeShape` (`model.rs:1284`). Delete `crates/gtk-lush/proof-spine/` and delete all 6 `pub` `to_proof_*` helpers (`to_proof_event`, `to_proof_status`, `to_proof_result`, `to_proof_snapshot`, `to_proof_rect`, `to_proof_surface`) + private `fn proof_status` + 5 `#[cfg(test)]` functions (`:1648-2010`) in `crates/lushtext-model/src/automation/mod.rs`. Update `docs/thresholds.md:176-180` (`CURRENT_SCHEMA_VERSION = 1`).
- **Rationale**: All-or-nothing retirement removes 100% of family-crate maintenance overhead (README, CHANGELOG, policy, adoption-lab page, matrix row, API advisory snapshot) without breaking any production behavior or `Automation1` contract.
- **Rejected alternatives**:
  - *Shrinking `proof-spine` halfway (keeping only `ArtifactEnvelope` + `ProofStatus` in `crates/gtk-lush/proof-spine`)*: **rejected** because keeping a 100-LOC family crate still pays full family-policy, MSRV, advisory, and adoption-matrix overhead for a single internal consumer (`cargo-gtk-proof`).

### 2. Preserve `Automation1` D-Bus and `lushtext-automation.py` contracts untouched
- **Decision**: Keep `crates/lushtext-ui/src/ui/automation.rs`, `lushtext_model::automation::{AutomationSnapshot, ReadinessResult, WorkflowEvent}`, and `scripts/lushtext-automation.py` unmodified.
- **Rationale**: `Automation1` already owns its canonical D-Bus types directly without `proof-spine`.

## Budget Exceptions & Ledger Axioms

- **Budget exceptions**: none.
- **Ledger axioms**: none.

## Timing

Timing: none (zero-cost structural refactor: removes an unused workspace crate and inlines two envelope types into `cargo-gtk-proof`).

## Governance & Constitution Checklist

- Explicitly exercises the archiving policy in `crates/gtk-lush/GOVERNANCE.md:114-121` rather than keeping an unconsumed abstraction inside `crates/gtk-lush/`.

## Risks / Trade-offs

- **Risk**: `Automation1` or `cargo-gtk-proof` JSON envelope wire drift when moving `ArtifactEnvelope` and `ProofStatus`. **Mitigation**: Keep exact `#[serde(rename_all = "kebab-case")]` and field names; verify against existing `cargo-gtk-proof` schema/corpus tests and `make automation-client-self-test` + `make check-automation-docs`.
