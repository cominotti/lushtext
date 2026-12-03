# Change Proposal: Validate Persistent JSON Schemas with CUE in CI

## Why

1. [`crates/lushtext-services/src/persistence/json_format.rs`](../../crates/lushtext-services/src/persistence/json_format.rs) defines 17 long-lived app-owned `KIND_*` JSON document contracts (once Change 1 adds `KIND_RECENT_DOCUMENTS` and Changes 1–3 freeze the v1 baseline: SHA-256 `SidecarId`/`ContentSha256`, tagged `BackingFreshness`, `FileIdentity` in sidecars/backups, and 2-phase `MigrationStage` + `Exhausted`).
2. Today, schema conformance is verified solely by Rust unit/roundtrip tests (`crates/lushtext-services/tests/persistent_json_format.rs`), with no independent declarative schema specification outside Rust `serde` derives. Meanwhile, `scripts/tooling-pins.toml` and `.github/workflows/ci.yml` do not pin or execute `cue` (`command -v cue` is absent locally and in CI).
3. Validating Rust-serialized JSON fixtures against closed declarative CUE v1 schemas in CI catches undocumented fields, enum/tag drift, digest format regressions, and unmapped `KIND_*` constants before merge — with **zero** runtime latency, **zero** Go/FFI/WASM risk in the GTK4 process, and **zero** Flatpak/binary footprint.

## Execution Order / Dependencies

This change runs **after**:
- `harden-persistence-v1-baseline-and-identity`
- `harden-recovery-and-format-upgrade-safety`
- `harden-rename-migration-and-sidecar-atomicity`

Staging it after those three changes freezes all 17 `v1` schemas once without intermediate churn.

## What Changes

- Pin `[tools.cue]` (`x86_64` and `aarch64` tarballs + SHA-256 checksums) in `scripts/tooling-pins.toml` for `scripts/install-ci-tool.sh` and `.github/actions/setup-tooling`.
- Add declarative CUE v1 schemas under `crates/lushtext-services/schemas/persistence/v1/` (`envelope.cue` + domain schema files covering `#Envelope`, strict closed `#<Kind>V1` writer schemas, open reader forward-compat variants, regexes for `ContentSha256` and `SidecarId`, and closed tagged unions `#BackingFreshness`, `#MigrationStage`, `#MigrationKindOutcome`).
- Add a test-only fixture exporter under `crates/lushtext-services/tests/` serializing minimal and maximal valid v1 instances of all 17 kinds (including `.jsonl` for `KIND_REPLACE_UNDO_STREAM_ENTRY`), additive unknown-field reader instances, and negative corpus cases directly from production Rust structs.
- Add `scripts/check-json-schemas.py` (`--self-test` and `--ci` / `LUSHTEXT_REQUIRE_CUE=1`) verifying 1-to-1 `KIND_*` parity against `json_format.rs` and running `cue vet` over all exported positive, forward-compat, and negative fixtures.
- Wire `invowk cmd check json-schemas` in `invowkfile.cue`, integrate it into `scripts/check-policy.sh` (`policy-repo`), and enable `cue` installation + `LUSHTEXT_REQUIRE_CUE=1` in `.github/workflows/ci.yml`.

## Capabilities

### Modified Capabilities
- `persistent-json-format-contract`: Add CI/dev declarative CUE v1 schema parity checks over Rust-serialized fixtures (`ADDED` requirements only; zero overlap with `harden-persistence-v1-baseline-and-identity`).

*(No brand-new capability is added, so no placeholder Purpose is required.)*

## Non-goals

- Replacing JSON with CUE in LushText's runtime persistence, D-Bus automation, or user settings.
- Embedding `cue`, `libcue`/`cue_rs` (`cgo`), WASM, or a custom CUE subset parser into shipped Rust crates, Flatpak, or Snap packages.
- Modifying `build-aux/dev.cominotti.lushtext.Flatpak.json`, `Cargo.lock`, or `cargo-sources.json`.
- Qualifying for the fast lane (explicitly ineligible because it edits `invowkfile.cue`, `scripts/tooling-pins.toml`, `scripts/check-policy.sh`, and `.github/workflows/ci.yml`).

## User-visible impact

None for LushText end users (zero change to shipped binaries, runtime I/O, or Flatpak size). For contributors, any drift between persisted Rust models and declarative v1 JSON contracts fails deterministically in CI.
