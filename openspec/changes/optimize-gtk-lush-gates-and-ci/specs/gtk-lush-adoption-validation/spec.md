# Delta Specification: gtk-lush-adoption-validation

## MODIFIED Requirements

### Requirement: Adoption matrix is the reviewable source of truth
The project SHALL maintain a crate-by-crate GTK Lush adoption matrix in `docs/gtk-lush-adoption/matrix.toml` listing every functional family crate, the adoption-lab workflow that uses it, the single-crate example or fixture paths on disk that prove isolated adoption, the relevant tests or proof evidence, adoption friction status, API review decision, and follow-up issue or task when friction remains. `make gtk-lush-adoption-matrix` MUST verify that every referenced `standalone_example` and `stock_fixtures` path exists on disk, verify `rust-version.workspace` and `lints.workspace` on `gtk-lush-adoption-lab`, and include a `--self-test`.

#### Scenario: Matrix covers all functional crates
- **WHEN** the adoption matrix check runs
- **THEN** it fails if any functional GTK Lush crate is missing from the matrix
- **AND** it fails if a crate row lacks workflow, evidence, friction, or API decision fields, or cites a nonexistent `standalone_example` or fixture path

#### Scenario: Matrix and implementation stay synchronized
- **WHEN** a GTK Lush crate is added, removed, renamed, or has its lab workflow or example path changed
- **THEN** the matrix is updated in the same change
- **AND** policy tooling (`scripts/check-gtk-lush-adoption.py`, passing `--self-test`) or review rejects stale matrix entries and paths
