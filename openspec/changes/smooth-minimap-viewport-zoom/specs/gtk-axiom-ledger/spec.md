# Spec Delta: gtk-axiom-ledger

## ADDED Requirements

### Requirement: Transparent source-map slider and non-targetable indicator overlay are ledger axioms
The ledger SHALL record **A141**, pinned by an isolated `gtk-lush-axioms` probe (`probe_a141`) and unified `sample --axiom A141` entry across host and supported GNOME SDK runtimes, proving transparent slider styling keeps `GtkSourceMapSlider` allocated and interactive while a non-targetable `DrawingArea` sibling with `measure-overlay=false` paints without altering `GtkOverlay` width.

#### Scenario: Transparent slider preserves allocation and pointer scrubbing while overlay sibling stays transparent to input
- **WHEN** `invowk cmd gtk-axioms sample --axiom A141 --check` and `invowk cmd check gtk-axioms` run
- **THEN** `.minimap-view slider` with `background-color: transparent` and `border: 1px solid transparent` emits zero A103 allocation/snapshot warnings, forwards click/drag events through a `can-target=false` `DrawingArea` sibling to adjust `source_view.vadjustment`, and leaves `GtkOverlay` measured width unchanged (`measure-overlay=false`)

#### Scenario: Toolkit update breaks transparent slider hit-testing or overlay measurement
- **WHEN** `probe_a141` fails after a GTK or GtkSourceView update
- **THEN** the change is reviewed against **A141** and overlay viewport indicator design before any probe is edited
