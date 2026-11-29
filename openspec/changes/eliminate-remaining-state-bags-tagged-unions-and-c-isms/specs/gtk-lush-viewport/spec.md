## ADDED Requirements

### Requirement: RestPause relies on single-ownership Move/Drop without an active flag
`RestPause` in `gtk-lush-viewport` SHALL rely on Rust move semantics (`finish(self)` delegating to `Drop`) rather than maintaining a C-style `active: bool` double-release guard.

#### Scenario: Finishing RestPause explicitly releases pause depth exactly once
- **WHEN** a caller calls `pause.finish()`
- **THEN** `pause_depth` decrements once via `Drop` with no `active: bool` runtime flag
