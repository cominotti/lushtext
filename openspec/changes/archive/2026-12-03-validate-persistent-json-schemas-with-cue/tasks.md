# Tasks

**Kani:** `Kani: none (no proven module touched)`
**Timing:** `Timing: none (no timed path touched)` — CI/dev schema validation tooling and test-only fixture export only.

*(Run after `harden-persistence-v1-baseline-and-identity`, `harden-recovery-and-format-upgrade-safety`, and `harden-rename-migration-and-sidecar-atomicity` freeze the v1 JSON shapes.)*

## 1. Phase 1 — Failing-first tests & pinned `cue` tooling (`scripts/tooling-pins.toml`)

- [x] 1.1 Add failing-first tests: (a) multiline version-prefix & `[tools.cue]` pin check in `scripts/install-ci-tool.sh --self-test` (fails before `[tools.cue]` is pinned); (b) `scripts/check-json-schemas.py --self-test` asserting detection of an unmapped `KIND_*` constant in `json_format.rs`, a stray undocumented writer field, an invalid 64-hex `ContentSha256` / 32-hex `SidecarId`, an invalid tagged enum variant, and a wrong envelope `version` (fails before `check-json-schemas.py` and `.cue` schemas exist).
- [x] 1.2 Pin `[tools.cue]` (`version`, `binary = "cue"`, `version_flag = "version"`, `version_prefix`, `url_x86_64`, `sha256_x86_64`, `url_aarch64`, `sha256_aarch64`) in `scripts/tooling-pins.toml` and ensure `scripts/install-ci-tool.sh --self-test` + `./scripts/install-ci-tool.sh cue` pass cleanly.

## 2. Phase 2 — Declarative CUE v1 schemas & Rust fixture exporter

- [x] 2.1 Author declarative v1 schemas under `crates/lushtext-services/schemas/persistence/v1/` (`envelope.cue` + per-domain `.cue` files) covering all 17 `KIND_*` envelopes with closed writer `#<Kind>V1` definitions, open reader forward-compat variants, `ContentSha256`/`SidecarId` hex regexes, and closed `#BackingFreshness` / `#MigrationStage` / `#MigrationKindOutcome` disjunctions.
- [x] 2.2 Add a test-only fixture exporter under `crates/lushtext-services/tests/` (zero shipped-binary footprint, using production `lushtext_model::values` structs directly) that emits minimal & maximal valid v1 instances of all 17 kinds (including `.jsonl` stream entries for `KIND_REPLACE_UNDO_STREAM_ENTRY`), additive unknown-field reader fixtures, and negative corpus fixtures; verify `cargo test -p lushtext-services persistent_json_format`.
- [x] 2.3 Implement `scripts/check-json-schemas.py` (1-to-1 `KIND_*` parity check against `crates/lushtext-services/src/persistence/json_format.rs`, `cue vet` over exported valid/open/negative fixtures, `--self-test`, and `--ci` / `LUSHTEXT_REQUIRE_CUE=1` fail-closed enforcement); verify `python3 -B scripts/check-json-schemas.py --self-test` and `python3 -B scripts/check-json-schemas.py` pass.

## 3. Phase 3 — Invowk, Policy, CI Wiring, Documentation, and Review

- [x] 3.1 Wire `invowk cmd check json-schemas` in `invowkfile.cue`, integrate into `scripts/check-policy.sh` (`policy-repo` with `LUSHTEXT_REQUIRE_CUE=1`), and update `.github/workflows/ci.yml` to install `cue` via `./.github/actions/setup-tooling` and set `LUSHTEXT_REQUIRE_CUE: "1"`; verify `invowk cmd check invowkfile`, `invowk cmd check json-schemas`, and `scripts/precommit-scope.py --self-test` pass.
- [x] 3.2 Update `AGENTS.md`, `.agents/rules/build.md`, and `docs/next/persistent-format-hardening.md` (documenting CUE CI schema validation and confirming zero changes to `Cargo.toml`/`Cargo.lock`/`build-aux/dev.cominotti.lushtext.Flatpak.json`).
- [x] 3.3 Run `invowk cmd check policy` (`check-hexagonal-boundaries.py`, `check-domain-value-types.py`, `check-error-contracts.py`, `check-idiomatic-state.py`, `check-arc-safety.py`, `check-python-hygiene.sh`), `invowk cmd check`, and `invowk cmd test` inside `scripts/heavy.sh`; complete independent code review (including `rust-hex-arch` lens confirming zero shipped-crate contamination), create signed commits (`git commit -S`), push after `pre-push` passes, and watch live PR CI (`gh run watch`) because `.github/workflows/ci.yml` changed.
