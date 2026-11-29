# Delta Specification: gtk-lush-program-governance

## MODIFIED Requirements

### Requirement: Phase 4 proof extraction records governance conformance
The proof toolchain and parity phases SHALL record governance review entries before archive. The entries MUST cover the anti-framework constitution, the leaf-crate status of `gtk-lush-proof-harness` (and the later retirement decision for `gtk-lush-proof-spine` in `retire-gtk-lush-proof-spine`), the workspace-tool status of `cargo-gtk-proof`, Automation1 zero-drift evidence, visual proof compatibility evidence, Rust live-runner parity evidence, wrapper migration evidence, and the Phase 5 boundary that keeps publication and second-consumer work out of scope.

#### Scenario: Governance review blocks archive when missing
- **WHEN** the proof parity or retirement change is ready to archive
- **THEN** `crates/gtk-lush/GOVERNANCE.md` contains a dated review entry for `complete-gtk-lush-proof-parity` and `retire-gtk-lush-proof-spine`
- **AND** the entry names the verification gates, migration/parity evidence, wrapper migration status, and any constitution exceptions or states that no exceptions were taken

#### Scenario: Cargo tool is not a family exception
- **WHEN** governance describes `cargo-gtk-proof`
- **THEN** it identifies the tool as a workspace proof runner outside the GTK Lush family
- **AND** it does not record a family package-name or interdependency exception for the tool

#### Scenario: Phase 4 audit distinguishes staged and authoritative proof
- **WHEN** governance summarizes Phase 4 proof extraction
- **THEN** it distinguishes the earlier staged schema/corpus/policy extraction from this parity phase's live-runner and wrapper migration
- **AND** it states which Python paths remain available only as oracle or diagnostic compatibility
