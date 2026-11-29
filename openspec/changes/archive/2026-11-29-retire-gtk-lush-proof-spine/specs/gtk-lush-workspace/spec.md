# Delta Specification: gtk-lush-workspace

## MODIFIED Requirements

### Requirement: Proof family crates integrate with workspace policy
The workspace SHALL maintain `gtk-lush-proof-harness` as a first-class GTK Lush family member wired into the root Cargo workspace, workspace dependencies, cargo-hakari, nextest, cargo-deny, MSRV verification, semver/public-API advisory lanes, family scaffolding checks, doctests, examples, README/CHANGELOG policy, and documentation policy, while `gtk-lush-proof-spine` is retired cleanly.

#### Scenario: Phase 4 proof crates build in family lanes
- **WHEN** the family build, lint, doc, doctest, example, MSRV, policy, and advisory API lanes run after retiring `gtk-lush-proof-spine`
- **THEN** `gtk-lush-proof-harness` remains included in the same family policy surface as the remaining GTK Lush crates
- **AND** no family crate depends on LushText or on another family crate

#### Scenario: LushText consumes proof crates through workspace paths
- **WHEN** LushText builds widget tests or `cargo-gtk-proof`
- **THEN** `gtk-lush-proof-harness` is consumed through a workspace path dependency
- **AND** no crates.io functional publication is required to build or test the app

### Requirement: GTK Lush package lists include proof crates
The workspace SHALL update curated GTK Lush package and crate lists (Makefile variables, CI jobs, policy scripts, cargo-hakari inputs, cargo-deny coverage, README family lists, public API advisory output, and any generated documentation or status tables) to include `gtk-lush-proof-harness` and reflect the retirement of `gtk-lush-proof-spine` without manual list drift.

#### Scenario: Makefile family variables are complete
- **WHEN** `make gtk-lush-doctests`, `make gtk-lush-examples`, `make gtk-lush-msrv`, and `make gtk-lush-api-advisory` run
- **THEN** `gtk-lush-proof-harness` is included by `GTK_LUSH_PACKAGES` and `gtk-lush-proof-spine` is absent across both `Makefile` and policy scripts
- **AND** the targets do not require maintainers to remember a second ad hoc proof-crate list

#### Scenario: Family README distinguishes crates and tools
- **WHEN** a developer reads `crates/gtk-lush/README.md`
- **THEN** it lists `gtk-lush-proof-harness` as a functional in-tree `0.0.0` family API and describes `cargo-gtk-proof` as a workspace proof tool outside the family
