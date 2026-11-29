# Delta Specification: gtk-lush-adoption-validation

## MODIFIED Requirements

### Requirement: Adoption lab proves every functional GTK Lush crate as a real consumer
The project SHALL maintain `gtk-lush-adoption-lab` outside `crates/gtk-lush/` and LushText app code, exercising the 6 remaining functional family crates (`gtk-lush-signals`, `gtk-lush-settle`, `gtk-lush-tasks`, `gtk-lush-viewport`, `gtk-lush-widgets`, `gtk-lush-proof-harness`) after relocating `gtk-lush-axioms` and retiring `gtk-lush-proof-spine`. It MUST NOT host `axiom_probes` or depend on `gtk-lush-axioms`.

#### Scenario: Lab builds as a consumer
- **WHEN** the adoption-lab build target runs
- **THEN** the lab builds as a normal workspace consumer outside `crates/gtk-lush/` without pulling in `gtk-lush-axioms` or referencing `gtk-lush-proof-spine`
- **AND** it can depend on multiple GTK Lush crates without creating dependencies between those crates

#### Scenario: Every crate has a lab workflow
- **WHEN** maintainers inspect the adoption lab and adoption matrix
- **THEN** each remaining functional GTK Lush family crate has a named lab workflow using its public API in a realistic stock gtk-rs or Libadwaita context
- **AND** no workflow imports LushText application crates to satisfy GTK Lush behavior

#### Scenario: Lab UI covers state extremes
- **WHEN** the lab exposes interactive GTK surfaces
- **THEN** tests or proof evidence cover no required context, representative populated state, many or awkward items, and constrained geometry
- **AND** commands remain reachable, text remains readable, fixed headers or controls remain visible, and no unintended root-level scrollbars appear
