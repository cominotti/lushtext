# Design

## Context

By the completion of `harden-persistence-v1-baseline-and-identity`, `harden-recovery-and-format-upgrade-safety`, and `harden-rename-migration-and-sidecar-atomicity`, LushText's persisted v1 JSON baseline spans 17 `KIND_*` envelopes in `crates/lushtext-services/src/persistence/json_format.rs` (including `KIND_RECENT_DOCUMENTS`, lossless SHA-256 `SidecarId` and `ContentSha256`, tagged `BackingFreshness`, `FileIdentity` sidecar/backup fields, and 2-phase `MigrationStage` + `Exhausted`).

Because every valid JSON document is valid CUE, declarative `.cue` schemas checked in CI verify writer invariants, closed tagged unions, regex-constrained digests, and open forward-compatible reader behavior without touching LushText's `serde_json` runtime.

## Goals / Non-Goals

**Goals:**
- Provide an independent declarative v1 CUE specification for all 17 `KIND_*` envelopes and fail CI on any schema/struct/fixture drift.
- Prove both closed writer strictness (rejecting stray fields, bad tags, or malformed SHA-256/IDs) and open reader forward-compatibility (accepting additive unknown fields).
- Pin `cue` cleanly in `scripts/tooling-pins.toml` via SHA-256 checksums without altering shipped Rust binaries, `Cargo.lock`, or `build-aux/dev.cominotti.lushtext.Flatpak.json`.

**Non-Goals:**
- Runtime CUE evaluation, `libcue`/`cue_rs` (cgo), WASM embedding, or custom CUE subset parsers in Rust.
- New top-level directories that churn `precommit-scope.py` / `check-fast-lane.py` allowlists.
- Fast-lane eligibility (explicitly not eligible due to edits to `invowkfile.cue`, `scripts/tooling-pins.toml`, `scripts/check-policy.sh`, and `.github/workflows/ci.yml`).

## Decisions

### D1. External CI-only CUE validation over Rust-emitted JSON
- **Choice:** Keep `serde_json` in 100% of LushText's shipped Rust crates and run the standalone `cue` CLI out-of-process in dev/CI against JSON emitted directly from production structs by a test-only exporter under `crates/lushtext-services/tests/`.
- **Rationale:** Zero startup/autosave latency overhead (keeps `B_INTERACT_US`/`B_SETTLE_US` and `responsiveness_budget.rs` completely untouched), zero Go GC/`SIGURG` handler/Miri conflicts inside the GTK4 process, zero `Cargo.lock` or `cargo-sources.json` churn, and zero Flatpak image growth.
- **Rejected alternatives:**
  - *Bundling `cue` subprocess or daemon inside Flatpak:* 100x–1000x slower per I/O than `serde_json`, adds Go SDK + ~25–40 MB to Flatpak, and introduces unification DoS/process lifecycle surface.
  - *`libcue` / `cue_rs` (`cgo` FFI) or WASM+FFI:* embeds Go runtime/signal handlers inside GTK4 (breaks Miri, adds experimental v0.2 FFI) or adds heavy WASM VM crates for zero runtime benefit.
  - *Custom Rust "CUE subset" parser:* loses real CUE unification/vetting while replacing battle-tested `serde_json`.

### D2. Schema location under `crates/lushtext-services/schemas/persistence/v1/`
- **Choice:** Store declarative `.cue` schema modules under `crates/lushtext-services/schemas/persistence/v1/` alongside `src/persistence/json_format.rs` and `tests/persistent_json_format.rs`.
- **Rationale:** Avoids introducing a new top-level repository directory (which `scripts/check-fast-lane.py` and `scripts/precommit-scope.py` forbid without allowlist updates), triggers `full` test scope automatically whenever schemas edit, and never compiles into shipped binaries or Meson/Flatpak install outputs.
- **Rejected alternatives:**
  - *Top-level `schemas/` directory:* unnecessary allowlist churn across tooling scripts.

### D3. Closed writer schemas, open reader projections, `.jsonl`, and 1-to-1 `KIND_*` parity
- **Choice:**
  - Define common `#Envelope`, hex constraints (`ContentSha256 =~ "^[0-9a-f]{64}$"`, `SidecarId =~ "^[0-9a-f]{32}$"`), and closed disjunctions (`#BackingFreshness`, `#MigrationStage`, `#MigrationKindOutcome`) in `envelope.cue` + domain schema files.
  - Define strict closed `#<Kind>V1` schemas for writer output (catching stray/typo'd fields or unmodeled variants) alongside explicit open reader variants (`...` at envelope/payload boundaries) for forward-compatibility tests.
  - Export `KIND_REPLACE_UNDO_STREAM_ENTRY` as `.jsonl` so `cue vet` validates streaming NDJSON records line-by-line matching runtime format.
  - Enforce 1-to-1 parity between every `pub const KIND_*` in `crates/lushtext-services/src/persistence/json_format.rs` and the CUE schema registry inside `scripts/check-json-schemas.py` (with `--self-test` proving missing-kind and negative-fixture failure detection).

### D4. Checksum-pinned `[tools.cue]` in `scripts/tooling-pins.toml` & fail-closed CI wiring
- **Choice:** Pin `[tools.cue]` (`version`, `binary = "cue"`, `version_flag = "version"`, `version_prefix`, `url_x86_64`, `sha256_x86_64`, `url_aarch64`, `sha256_aarch64`) in `scripts/tooling-pins.toml`. Add a multiline-version mock test in `scripts/install-ci-tool.sh --self-test` because `cue version` prints multiple lines starting with `cue version v...`. Wire `invowk cmd check json-schemas` (fail-closed if `cue` is absent, printing `./scripts/install-ci-tool.sh cue`), integrate into `scripts/check-policy.sh` (`policy-repo`, gated by `LUSHTEXT_REQUIRE_CUE=1` in CI or automatic whenever `cue` is present locally while keeping `check-json-schemas` explicit), and update `.github/workflows/ci.yml` to install `cue` via `./.github/actions/setup-tooling` with `LUSHTEXT_REQUIRE_CUE: "1"`.

### D5. Architecture, Value Types, Policy Gates, Formal Verification, GTK Axioms & Timing
- **Layering & value types (`.agents/rules/rust.md`, `.agents/rules/workflow-convention.md`, `.agents/skills/rust-hex-arch/SKILL.md`, `scripts/rust-ast-policy.toml`):** Zero modifications to shipped `lushtext-model`, `lushtext-services/src`, or `lushtext-ui` crates. The test-only fixture exporter under `crates/lushtext-services/tests/` strictly constructs existing `lushtext_model::values` (`SidecarId`, `ContentSha256`, `FileIdentity`, `FileTimestamp`, `Bytes`, `SharedPath`, `SharedStr`) and existing domain structs; introduces zero primitive-unit boundary types, zero `bool`/`Option<bool>` seams, zero `services::filesystem` bypasses, zero new `docs/thresholds.md` cap constants, and keeps `scripts/check-json-schemas.py` purely read-only over serialized test fixtures (CQS). Verified by `invowk cmd check policy` (`check-hexagonal-boundaries.py`, `check-domain-value-types.py`, `check-error-contracts.py`, `check-idiomatic-state.py`, `check-arc-safety.py`, `check-python-hygiene.sh`).
- **Kani:** `Kani: none (no proven module touched)`.
- **GTK axioms:** `GTK axioms: none (no GTK code or toolkit behaviour touched)`.
- **Budget exceptions:** None.
- **Timing:** `Timing: none (no timed path touched)` — CI/dev schema validation and test-only fixture export only.

## Risks / Trade-offs

- **[`cue version` multiline output mismatch in `install-ci-tool.sh`]** `cue version` outputs multiple lines rather than one line like `ruff --version`. -> *Mitigation:* Verify prefix matching against multiline output in `scripts/install-ci-tool.sh --self-test` (or use `head -n1` inside `install-ci-tool.sh` only if shell quoting/status needs normalization).
- **[Developer environment missing `cue` binary]** Adding `cue` checks could surprise local runs without `cue` installed. -> *Mitigation:* Direct `invowk cmd check json-schemas` fails closed with actionable `./scripts/install-ci-tool.sh cue` guidance, while CI installs `cue` automatically via `setup-tooling` and enforces `LUSHTEXT_REQUIRE_CUE=1`.
- **[Future v2 format bumps]** Future format versions will evolve `json_format.rs`. -> *Mitigation:* Keep `schemas/persistence/v1/` immutable for v1 upgrade fixtures and add `schemas/persistence/v2/` alongside per-kind version dispatch from Change 1.
