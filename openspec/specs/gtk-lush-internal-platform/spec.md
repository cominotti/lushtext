# gtk-lush-internal-platform Specification

## Purpose

Define GTK Lush as a stable in-tree LushText platform, with explicit
stewardship rules for preserving local value while keeping publication,
repository graduation, and upstreaming as dormant tracks that require a later
approved proposal.

## Requirements

### Requirement: Internal platform is an explicit steady state
GTK Lush SHALL be allowed to remain a functional in-tree LushText platform
without publishing functional crates, preparing `0.1.0` releases, splitting a
repository, or moving LushText to published dependencies. This steady state
MUST preserve the anti-framework constitution, leaf-crate boundaries,
workspace path dependencies, and local verification gates that make the family
safe for LushText.

#### Scenario: Internal platform completion is reviewable
- **WHEN** this stabilization change reaches archive readiness
- **THEN** GTK Lush documentation and specs state that the current target is
  stable in-tree infrastructure for LushText
- **AND** no task prepares functional crates.io publication, repository split,
  or LushText dependency migration to published crates

#### Scenario: LushText keeps using path dependencies
- **WHEN** LushText builds against GTK Lush after this change
- **THEN** it uses workspace path dependencies for functional GTK Lush crates
- **AND** no crates.io functional publication is required for normal LushText
  development, testing, or release preparation

### Requirement: Future GTK Lush work is demand-driven
Future GTK Lush work SHALL be proposed only when it addresses current LushText
pain, keeps existing GTK Lush evidence and checks from drifting, materially
improves proof-tooling confidence, or responds to a real external adopter pull
signal. Work that exists only to continue an obsolete roadmap MUST NOT be
treated as sufficient justification.

#### Scenario: Proposed work names its demand signal
- **WHEN** a later GTK Lush change is proposed
- **THEN** its proposal names the LushText pain, evidence drift,
  proof-tooling improvement, or external adopter need that justifies the work
- **AND** review can reject the change when it only advances publication,
  repository split, or upstreaming by momentum

#### Scenario: Tiny fragmented follow-ups are avoided
- **WHEN** future GTK Lush planning starts
- **THEN** the proposal starts as one coherent phase-level change
- **AND** it splits only when implementation ownership, validation cost, or
  artifact clarity requires separate changes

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

### Requirement: Publication track requires explicit reopening
GTK Lush publication work SHALL require explicit reopening before it starts.
Functional publication, `0.1.0` release preparation, repository graduation,
and LushText migration to published GTK Lush dependencies require a later
explicit OpenSpec change with maintainer approval. That change MUST cite
current adoption evidence, refresh stale evidence, and perform
publication-specific release, docs.rs, semver, changelog, credential, and
repository-history tasks.

#### Scenario: Publication work is blocked by default
- **WHEN** a change attempts to publish functional GTK Lush crates, prepare
  `0.1.0`, split the repository, or move LushText to published GTK Lush
  dependencies
- **THEN** review requires a dedicated publication or graduation proposal
- **AND** the proposal records maintainer approval and refreshed adoption,
  semver, public-API, documentation, and release evidence

#### Scenario: Current internal work does not create external stability
- **WHEN** an internal-platform change edits GTK Lush crates or documentation
- **THEN** the crates remain pre-publication `0.0.0` workspace APIs
- **AND** docs do not promise external semver stability beyond the current
  workspace contract

### Requirement: Roadmap wording does not override current evidence
GTK Lush roadmap wording SHALL not override the current internal-platform
evidence. README, governance, archive-handoff, and local guidance MUST state
that the internal platform posture supersedes automatic execution of older
publication, graduation, or upstreaming plans. Historical roadmap material MAY
remain as context only when it is clearly marked as superseded by the current
steady-state decision.

#### Scenario: Stale next-step wording is removed
- **WHEN** this change updates GTK Lush documentation
- **THEN** it removes or rewrites language that says Phase 5b publication,
  repository graduation, or Phase 6 upstreaming is the automatic next step
- **AND** it preserves any useful publication gates as optional future-track
  requirements

#### Scenario: Agents see the current posture first
- **WHEN** an agent reads GTK Lush guidance after this change
- **THEN** the first actionable posture is LushText-first in-tree stewardship
- **AND** publication, repository split, and upstreaming appear only as
  reopened tracks requiring explicit approval and fresh evidence

### Requirement: Public-API advisory tools install reproducibly on the CI image
The advisory lane SHALL install `cargo-semver-checks` and `cargo-public-api` at pinned versions with `--locked` on the CI image's system libraries. When a pinned tool's own lockfile cannot build there, the lane MAY change only the named dependencies to pinned versions, from a checksum-verified crate, with every pin in the workflow `env`. An override SHALL fail the install once the tool's own lockfile no longer needs it.

#### Scenario: OpenSSL 4 image
- **WHEN** the advisory job runs on `fedora:45` with OpenSSL 4.0.3
- **THEN** `cargo-public-api` 0.52.0 installs with `openssl-sys` 0.9.118 instead of its locked 0.9.88, linking the image's libcurl
- **AND** the job generates a non-empty public-API snapshot for every GTK Lush crate

#### Scenario: Tampered or drifted source
- **WHEN** the downloaded crate's SHA-256 differs from the pinned checksum
- **OR** the lockfile update changes any lock entry other than the named override
- **THEN** the install step fails before building

#### Scenario: Override retired
- **WHEN** the pinned `cargo-public-api` crate's own lockfile already locks an `openssl-sys` at or above the override version
- **THEN** the install step fails and names the override to remove
- **AND** the pin is raised and the override and its env entries are removed in the same change
