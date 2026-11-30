## ADDED Requirements

### Requirement: Save line-ending policies exclude Mixed at the type level
Encoding state and formatting overrides SHALL separate `SaveLineEnding` (`Lf`, `Crlf`, `Cr`) with a total `separator()` method from `DetectedLineEnding` (`Uniform(SaveLineEnding)`, `Mixed`).

#### Scenario: Mixed line endings cannot configure a save policy
- **WHEN** `DocumentEncodingState::save_line_ending` or `FormattingOverrides::line_ending` is constructed
- **THEN** only `Lf`, `Crlf`, or `Cr` variants are accepted by the type system

### Requirement: EditorConfig tab-width clamping avoids truncating usize-to-u32 casts
`editorconfig` resolution SHALL convert `tab_width` using saturating/checked `u32::try_from` before clamping to `1..=12`, and merge inherited overrides without per-field `resolved_*` booleans.

#### Scenario: Large tab_width value clamps to maximum 12 instead of wrapping to 1
- **WHEN** an `.editorconfig` fixture provides an oversized `tab_width` such as `2^32`
- **THEN** resolution clamps it to `12` rather than truncating to `0` and clamping up to `1`
