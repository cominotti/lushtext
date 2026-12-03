# formal-verification-kani Delta

## MODIFIED Requirements

### Requirement: Complementary Phase B verification evaluations are recorded without adoption
Kani SHALL remain the primary formal verifier under `crates/**`, while empirical Track B2 (`stateright` over `journal_model` and `stateright`/`loom` over `gtk-lush-tasks`) is promoted to `formal/models/` per the 2026-12-01 record; ESBMC (`formal/evaluation/`) and ASan probes remain non-adopted.

#### Scenario: Evaluation artifacts stay disposable and isolated from gates
- **WHEN** Phase B evaluation artifacts (`formal/evaluation/esbmc/`, `formal/evaluation/asan/lsan.supp`) remain in the repository
- **THEN** they stay excluded from the root Cargo workspace, `cargo hakari verify`, and blocking PR gates

#### Scenario: Tracks record empirical metrics and calibration or failing-first checks
- **WHEN** Phase B or promoted Track B2 lanes run calibration checks
- **THEN** `docs/next/formal-verification-complementary-lanes.md` and `docs/next/formal-verification.md` record measured wall time, peak RSS, and calibration outcomes

#### Scenario: Kani remains the single maintained formal tool
- **WHEN** evaluating any non-Track-B2 tool such as ESBMC, Verus, Quint, or Lean
- **THEN** Kani stays the sole primary verifier in `crates/**` until an empirical decision record proves otherwise

#### Scenario: Promoted Track B2 lanes run alongside primary Kani gates
- **WHEN** `invowk cmd formal stateright` or `invowk cmd formal loom` runs against `formal/models/`
- **THEN** it complements (never weakens or replaces) all existing Kani shards and `proof-strength` mutation gates
