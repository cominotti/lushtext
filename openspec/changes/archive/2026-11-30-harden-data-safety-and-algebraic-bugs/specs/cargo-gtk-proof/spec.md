## ADDED Requirements

### Requirement: Child process exit classification and log-reader lifecycle avoid paired booleans
`cargo-gtk-proof` SHALL represent command termination with an algebraic `ProcessExit` enum (`Exited`, `TerminatedBySignal`, `TimedOut`) instead of paired `(exit_code: Option<i32>, timed_out: bool)` fields, and SHALL group `LoggedChild` reader handles into `Option<ChildLogReaders>`.

#### Scenario: Timed-out child outcome cannot report normal exit without timeout state
- **WHEN** `wait_or_kill` kills a timed-out helper child
- **THEN** it returns `ProcessExit::TimedOut` rather than an uncoupled `(Option<i32>, bool)` tuple
