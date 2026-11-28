# Delta Specification: gtk-lush-workspace

## MODIFIED Requirements

### Requirement: Cargo proof tool is a workspace tool outside the family
The workspace SHALL host verification and proof tools (`cargo-gtk-proof` at `crates/cargo-gtk-proof/` and `gtk-lush-axioms` at `crates/gtk-axioms/`) outside `crates/gtk-lush/`. Both tools MAY depend on `gtk-lush-*` crates as normal consumers and SHALL NOT be checked as family leaf crates or pull `libadwaita-devel`/`gtksourceview5-devel` into family-only CI lanes.

#### Scenario: Tool package is not checked as a family member
- **WHEN** `make check-gtk-lush-policy` scans `crates/gtk-lush/`
- **THEN** it does not require `cargo-gtk-proof` or `axioms` inside `crates/gtk-lush/`
- **AND** it does not apply family README, license, leaf-crate, `GTK_LUSH_PACKAGES`, or package-name checks to them

#### Scenario: Tool still participates in workspace checks
- **WHEN** `make check`, `cargo clippy --workspace --all-targets`, and `cargo doc --workspace --no-deps` run
- **THEN** `cargo-gtk-proof` and `gtk-lush-axioms` build, lint, test, and document as workspace members
- **AND** dependency policy gates cover any new crates they use
