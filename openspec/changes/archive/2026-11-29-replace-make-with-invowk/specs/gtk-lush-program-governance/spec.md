# gtk-lush-program-governance Delta Specification

## MODIFIED Requirements

### Requirement: Vision document remains aligned with proof toolchain boundaries
`docs/next/gtk-lush.md` SHALL be updated in the same change to reflect the
actual Phase 4 result. It MUST distinguish proof family crates from the cargo
workspace tool, record whether Python remains only as an oracle or diagnostic
compatibility path, state that Rust owns default live visual proof after
parity, and keep adoption and dormant publication/upstreaming scope separate. `scripts/check-gtk-lush-policy.py` SHALL validate GTK Lush family package and crate lists against `scripts/tooling-pins.toml` (`[gtk_lush]`) rather than `Makefile`.

#### Scenario: Tool placement changes the vision document
- **WHEN** `cargo-gtk-proof` is added or promoted outside `crates/gtk-lush/`
- **THEN** `docs/next/gtk-lush.md` explains that placement
- **AND** the OpenSpec specs remain authoritative if the narrative and specs
  disagree

#### Scenario: Python retirement status is documented
- **WHEN** the phase ends
- **THEN** the vision document states whether the default visual-geometry runner path uses
  Rust, whether Python remains as a compatibility oracle or diagnostic helper,
  and what evidence justified the transition

#### Scenario: Adoption and dormant publication boundaries remain visible
- **WHEN** the vision document describes completed proof parity
- **THEN** it keeps second-consumer adoption, afternoon-adoption testing,
  publishing, repository split, and upstreaming distinct from proof parity
- **AND** it does not imply that proof parity alone makes GTK Lush
  ready for stable external dependency use
