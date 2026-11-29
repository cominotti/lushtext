# Delta Specification: gtk-lush-workspace

## MODIFIED Requirements

### Requirement: Family workspace layout
The repository SHALL host family crates at `crates/gtk-lush/<member>` (`gtk-lush-<member>`), wired into the workspace, nextest, workspace lints, and cargo-deny. Family crates MUST stay runtime leaves (banning `lushtext-*`, `cargo-gtk-proof`, `gtk-lush-axioms`, `workspace-hack`, and sibling `gtk-lush-*` dependencies), and LushText consumes them via workspace path dependencies, while internal `publish = false` tools (`cargo-gtk-proof`, `gtk-lush-adoption-lab`) SHALL share `workspace-hack` to avoid duplicate rlib builds.

#### Scenario: Workspace integration
- **WHEN** `cargo hakari generate`, `make check`, and the non-widget test lane run after adding a family crate or updating tool dependencies
- **THEN** all pass with the family crate built, linted, and tested as a workspace member, unified dependency features across internal tools, and no `cargo hakari` drift

#### Scenario: Dependency direction enforced
- **WHEN** a family crate adds a dependency on `lushtext-*`, `cargo-gtk-proof`, `gtk-lush-axioms`, `workspace-hack`, or another `gtk-lush-*` crate
- **THEN** `make check-gtk-lush-policy` fails until the dependency is removed

#### Scenario: Makefile family lists stay synchronized
- **WHEN** `Makefile`'s `GTK_LUSH_PACKAGES` or `GTK_LUSH_CRATES` diverges from `crates/gtk-lush/*`, or an internal tool (`cargo-gtk-proof`, `gtk-lush-adoption-lab`, `crates/gtk-axioms`) drops `publish = false` or workspace metadata
- **THEN** `make check-gtk-lush-policy` fails naming the mismatched entries

### Requirement: CI lanes for the family
CI SHALL build, lint, doc, and test family crates in the existing GNOME container matrix, with CI `Lint` running `make check-fmt`, `make check-gtk-axioms`, `make check-session-hygiene`, `make check-cargo-public-api-install`, `make check-gtk-lush-policy`, `make gtk-lush-adoption-matrix`, and CI-scoped policy targets, and `Non-widget Tests` running `make check-visual-proof-policy`. CI SHALL include an MSRV verification job that builds the family at the declared `rust-version` and skips automatically when `GTK_LUSH_MSRV` equals `rust-toolchain.toml`, and a semver/public-API job (`cargo-semver-checks` plus a public-API snapshot) that runs on scheduled/manual triggers in advisory mode until the first real publication and blocking mode afterward. New CI tooling versions MUST be pinned alongside the existing tool pins.

#### Scenario: MSRV regression
- **WHEN** a family crate's declared `rust-version` (`GTK_LUSH_MSRV`) differs from `rust-toolchain.toml` and uses a language or library feature newer than its declared `rust-version`
- **THEN** the CI MSRV verification job runs automatically and fails
- **AND** when `GTK_LUSH_MSRV` equals `rust-toolchain.toml`, CI skips the duplicate container without disabling `make gtk-lush-msrv`

#### Scenario: Public API drift after publication
- **WHEN** a scheduled/manual advisory run checks public API snapshots while dormant, or a change alters a published family crate's public API without a matching version bump
- **THEN** the advisory job generates snapshots while dormant and the semver job fails in blocking mode once publication reopens

#### Scenario: CI Lint matches local policy gates
- **WHEN** a PR runs CI `Lint` and `Non-widget Tests`
- **THEN** widget test formatting (`make check-fmt`), `check-gtk-axioms`, `check-session-hygiene`, `check-cargo-public-api-install`, and `check-visual-proof-policy` all run, while `Non-widget Tests` does not re-run `make gtk-lush-adoption-lab` already covered by `nextest --workspace`

### Requirement: Workspace checks include adoption validation targets
The workspace SHALL expose deterministic adoption-validation targets for the maintained lab (`$(TEMP_SCOPE)`-wrapped), stock fixture checks, matrix completeness, doctests (`$(TEMP_SCOPE)`-wrapped), examples, and any adoption documentation drift checks introduced by the phase. These targets MUST be reachable from the phase verification ladder and MUST NOT require functional GTK Lush publication. `make gtk-lush-stock-fixtures` SHALL trigger in CI and `make verify-local` only when `crates/gtk-lush/settle/` or `fixtures/gtk-lush-adoption/stock-settle/` (or shared build config) changes, unless `VERIFY_ALL_GTK_LUSH=1` is set.

#### Scenario: Adoption targets are discoverable
- **WHEN** a developer runs `make help` or reads build documentation after the phase
- **THEN** the adoption-lab, stock-fixture, and matrix validation targets are listed or referenced with their purpose
- **AND** the targets distinguish permanent in-tree checks from the one-time unrelated-project spike evidence

#### Scenario: Verification ladder includes adoption checks
- **WHEN** the adoption-validation phase is ready to archive
- **THEN** verification includes `make check-gtk-lush-policy`, `make gtk-lush-doctests`, `make gtk-lush-examples`, `make gtk-lush-msrv`, `make gtk-lush-api-advisory`, adoption-lab checks, stock-fixture checks, matrix checks, and `make check`
- **AND** visual-sensitive work also includes the required visual-geometry proof lane

#### Scenario: Stock fixture checks scope to settle edits
- **WHEN** a change edits `crates/gtk-lush/settle/` or `fixtures/gtk-lush-adoption/stock-settle/` (or runs with `VERIFY_ALL_GTK_LUSH=1`)
- **THEN** `verify-local` and CI run `make gtk-lush-stock-fixtures`, while unrelated `gtk-lush` edits skip recompiling the standalone `stock-settle` workspace
