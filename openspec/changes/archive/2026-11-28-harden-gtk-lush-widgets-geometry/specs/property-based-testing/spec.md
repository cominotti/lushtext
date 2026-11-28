# Delta Specification: property-based-testing

## MODIFIED Requirements

### Requirement: Property Test Scope Boundary
The project SHALL keep GTK widget behavior, compositor-driven UI behavior, filesystem watcher timing, file chooser flows, and live session behavior outside the property lane, while hosting `gtk-lush-widgets` pure slice/scroll geometry property tests directly inside `crates/gtk-lush/widgets/tests/properties.rs` behind the `property-tests` feature.

#### Scenario: Candidate property requires GTK session state
- **WHEN** a proposed property test would need a live GTK widget, compositor, D-Bus session, or file chooser
- **THEN** the behavior remains covered by the widget harness or is first extracted into deterministic helper logic

#### Scenario: Slice geometry property tests live in gtk-lush-widgets
- **WHEN** `make test-prop` and `make proof-strength` run
- **THEN** `crates/gtk-lush/widgets/tests/properties.rs` covers `pub` functions (`viewport_slice`, `outer_scroll_request`, `classify_child_scroll`), `src/` `--lib` properties cover `pub(crate)` functions (`whole_pixel_band`, `band_floor`, `classify_child_scroll_in_frame`), and `scripts/proof-strength.py` uses `gtk-lush-widgets/property-tests`
