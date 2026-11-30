## ADDED Requirements

### Requirement: Complementary Phase B verification evaluations are recorded without adoption
The project MAY host disposable Phase B evaluation tracks (ESBMC, `stateright` over `journal_model`, `stateright`/`loom` over `gtk-lush-tasks`, and ASan/LSan C/FFI probes) under `formal/evaluation/` and `scripts/formal-evaluation.sh`. Each track SHALL record calibration or failing-first checks and empirical metrics in a decision record, add zero production dependencies or CI gates, and adopt nothing unless a separate change amends the Kani-only rule.

#### Scenario: Evaluation artifacts stay disposable and isolated from gates
- **WHEN** Phase B evaluation packages (`formal/evaluation/stateright-shared/`, `formal/evaluation/tasks-concurrency/`), `formal/evaluation/asan/lsan.supp`, and `scripts/formal-evaluation.sh` targets (`esbmc-*`, `b2-*`, `asan-probe`) exist
- **THEN** standalone Cargo packages declare an empty `[workspace]` table and appear in the root `Cargo.toml` `exclude` list
- **AND** `invowk cmd check`, `invowk cmd check policy`, `invowk cmd test`, `invowk cmd kani`, `cargo deny`, `cargo hakari verify`, and CI workflows pass unchanged without Phase B tools installed

#### Scenario: Tracks record empirical metrics and calibration or failing-first checks
- **WHEN** a Phase B evaluation track runs or triggers its fail-closed abort rule
- **THEN** `docs/next/formal-verification-complementary-lanes.md` records measured wall time, peak RSS, and state or interleaving counts (or exact GOTO and version diagnostics on an ESBMC abort), alongside calibration against known Kani answers or failing-first checks (including `SlotGuard` drop checks and a deliberate 1-byte C/FFI heap OOB/UAF caught by ASan)

#### Scenario: Kani remains the single maintained formal tool
- **WHEN** the Phase B evaluation change completes
- **THEN** Kani stays the only maintained formal verification tool in `crates/**` and CI workflows
- **AND** any recommendation to adopt ESBMC, `stateright`, `loom`, or ASan/LSan is deferred to a separate OpenSpec change
