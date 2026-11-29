## ADDED Requirements

### Requirement: Format-upgrade test fault-injection seams never compile into production builds
`FormatApplyOptions`, `FormatApplyFailureSeams`, and their `"test seam"` fault-injection branches in `format_upgrade/apply.rs` SHALL be gated behind `#[cfg(test)]` so production binaries execute zero fault-injection branches.

#### Scenario: Release and production service builds exclude test fault seams
- **WHEN** `lushtext-services` builds without `#[cfg(test)]`
- **THEN** `FormatApplyFailureSeams` and `"test seam"` strings are absent from the compiled production module
