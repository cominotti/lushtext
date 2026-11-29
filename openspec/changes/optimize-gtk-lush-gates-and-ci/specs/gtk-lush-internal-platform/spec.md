# Delta Specification: gtk-lush-internal-platform

## MODIFIED Requirements

### Requirement: Baseline evidence remains maintained
GTK Lush baseline evidence SHALL remain maintained for internal platform health. The adoption lab, adoption matrix, stock fixture, API review, specialist notes, public-API advisory output, doctests, examples, policy checks, and proof tooling are the baseline evidence set. Evidence MUST be updated when matching APIs, examples, fixtures, lab workflows, proof schemas, or policy checks change. Dormant-track advisory jobs MAY run on schedule/manual dispatch while `make check-cargo-public-api-install` stays active in `make check-policy` and CI `Lint`.

#### Scenario: API change updates evidence
- **WHEN** a functional GTK Lush API, example, fixture, or lab workflow changes
- **THEN** the adoption matrix, examples, doctests, public-API advisory snapshots, and affected adoption evidence are updated in the same change
- **AND** GTK Lush policy and adoption checks pass before archive

#### Scenario: Baseline checks stay local
- **WHEN** maintainers run the GTK Lush internal-platform verification lane
- **THEN** it uses local workspace checks (`$(TEMP_SCOPE)`-isolated for doctests and lab tests) and committed bounded evidence
- **AND** it does not require crates.io publication, network access, external project checkout retention, or private user content
