# stateright evaluation over shared journal_model.rs (Track B2)

**Status: disposable evaluation model, not a maintained property.** It exists
only as evidence for `evaluate-complementary-verification-lanes` (Track B2),
whose report is
[`docs/next/formal-verification-complementary-lanes.md`](../../../docs/next/formal-verification-complementary-lanes.md).
Kani remains LushText's single maintained formal tool
(`openspec/specs/formal-verification-kani/spec.md`). No build, test, lint,
policy, audit, or CI gate reads this directory, and no production crate depends
on it.

## How it works

Unlike `../stateright/`, which maintained a 752-line `src/env.rs` port, this
standalone Cargo package (`[workspace]` empty, `publish = false`, listed in root
`Cargo.toml` `exclude`, `.cargo/config.toml` ->
`../../../build/formal-evaluation/target-stateright-shared`) drives the **real**
`lushtext_services::persistence::draft_service::{journal_core, journal_model}`
directly.

To keep zero `crates/` diff on the branch, `scripts/formal-evaluation.sh b2-shared`
creates a detached scratch worktree at `HEAD`, applies
`journal_model_pub.patch` inside that scratch worktree only (exposing
`journal_model` items as `pub` under `test-utils`, adding `Clone`/`Debug`/`Hash`/`PartialEq`/`Eq`
derives, and keeping local `K3Scope`/`TwoWindowScope` definitions in `src/`),
builds and runs the model checks, and removes the scratch worktree on exit.
