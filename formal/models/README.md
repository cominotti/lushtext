# Complementary Formal Concurrency Models (`stateright` + `loom`)

This standalone Cargo workspace hosts LushText's maintained complementary
concurrency and state-space verification lanes (Track B2,
[`docs/next/formal-verification-complementary-lanes.md`](../../docs/next/formal-verification-complementary-lanes.md)):

- `stateright-journal`: exhaustive `stateright 0.31.0` state-space and liveness
  checking directly over `lushtext_services::persistence::draft_service::journal_model`
  via the non-shipping `formal-models` feature (zero patch drift).
- `tasks-concurrency`: `stateright 0.31.0` GLib-priority / unwind-guard model
  and `loom 0.7.3` weak-memory interleaving checks over `crates/gtk-lush/tasks`.

It is excluded from the root `[workspace]` in `Cargo.toml` so `stateright` and
`loom` never enter the root `Cargo.lock`, `workspace-hack`, or Flatpak
`build-aux/cargo-sources.json`.

## Running

```sh
scripts/heavy.sh --envelope 16G -- invowk cmd formal stateright         # fast tier (<5 s)
scripts/heavy.sh --envelope 16G -- invowk cmd formal stateright --full  # + SingleWindowScope 8-step
scripts/heavy.sh --envelope 16G -- invowk cmd formal loom               # tasks-concurrency stateright + loom
```
