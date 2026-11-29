## ADDED Requirements

### Requirement: CompletionRun groups active completion timestamps under one Option
`gtk-lush-tasks` SHALL model `COMPLETION_RUN` as `Option<ActiveCompletionRun>` bundling `delivered`, `started`, and `last_delivered_at` so idle state cannot carry orphaned delivery counts.

#### Scenario: Idle task delivery carries no stale delivery count
- **WHEN** no sustained completion run is active in `gtk-lush-tasks`
- **THEN** `COMPLETION_RUN` is `None` rather than `delivered: 0, started: None`
