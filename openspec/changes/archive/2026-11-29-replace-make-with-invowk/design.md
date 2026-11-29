# Design: Replace Makefile with Invowk (`replace-make-with-invowk`)

## Context

LushText uses a 1,958-line root `Makefile` defining **162 unique targets** (161 non-`help`), raw uppercase environment overrides (`SMOKE_ARTIFACT_DIR`, `WIDGET_SHARD`, `GATE_TREES_CHANGE`, `KANI_SHARD`, `VERIFY_RUN_SMOKES`), duplicated tool/crate version constants across `Makefile`, `.github/workflows/*.yml`, `scripts/kani-shards.py`, and `scripts/check-gtk-lush-policy.py`, and implicit environment inheritance across **14 GitHub Actions workflows** plus local hooks. Change 1 (`scope-verify-and-python-sonar-parity`, PR #156) introduced `scripts/tooling-pins.toml` (`url_x86_64`, `sha256_x86_64`, `url_aarch64`, `sha256_aarch64`) and `scripts/install-ci-tool.sh` for SHA-256-pinned `ruff` and `ty`. Invowk `0.19.0` (`invowk --version` -> `invowk version 0.19.0 ...`) supports CUE-validated hierarchical subcommands, typed flags (`INVOWK_FLAG_*`), explicit host environment allowlists (`env_inherit_mode: "allow"` with exact `^[A-Za-z_][A-Za-z0-9_]*$` identifiers), runnable parent commands alongside child subcommands, `invowk validate`, and `invowk audit --severity medium`.

Verdict class: **Timing: none** — this change modifies build orchestration, CI workflows, scripts, hooks, and documentation only; zero production Rust source or runtime GTK/UI event paths are changed.

## Goals / Non-Goals

### Goals
- Remove root `Makefile` completely and express all **161 non-`help`** Make targets as hierarchical subcommands and typed flags in `invowkfile.cue`.
- Centralize all external binary release archive downloads & SHA-256 digests (`[tools.invowk]`, `[tools.ruff]`, `[tools.ty]`), Rust toolchain pins (`[rust]`), and GTK Lush family lists (`[gtk_lush]`) in `scripts/tooling-pins.toml`.
- Guarantee `invowk validate ./invowkfile.cue` and `invowk audit --severity medium ./invowkfile.cue` pass with zero findings by declaring explicit `env_inherit_mode: "allow"` allowlists (exact POSIX variable names only, excluding credentials from shared lists) and placing multi-line shell logic in `shellcheck`-clean `scripts/*.sh` drivers.
- Migrate every `Makefile`-reading static check, `build-cache.sh`, `check-kill-point-gating.sh`, `.githooks/*`, `scripts/gate-trees.sh`, `.claude/workflows/programme-change.js`, `sonar-project.properties`, all **14** GitHub Actions workflows (plus Fedora 45 container `curl`/`tar`/`gzip`/`python3` prerequisites for `setup-tooling`), and active docs fail-closed.

### Non-Goals
- Replacing `scripts/tooling-pins.toml` release-tarball SHA-256 verification with a Go toolchain build fallback.
- Modifying Rust test coverage, Kani shard predicates, GTK axiom assertions, smoke thresholds, or Ruleset `23911547` required check names.
- Rewriting historical OpenSpec archive records (`openspec/changes/archive/**`), historical changelogs under `docs/next/`, or `docs/memorials/`.
- Replacing CI OS/Flatpak/Snap containers with Invowk's container runtime; CI workflows invoke `invowk cmd ...` on `native` runtime inside those runners after bootstrapping `invowk` via `./.github/actions/setup-tooling`.

## Decisions

### 1. CUE Structure, Runtime Isolation, and Typed Flags (`invowkfile.cue`)

- Declare `invowk_version: ">=0.19.0"` at root.
- Define CUE hidden helpers (`_plat_linux: [{name: "linux"}]`, `_env_allow`, `_rt_native`, `_rt_sonar`) so every command explicitly declares `env_inherit_mode: "allow"`.
  - `_env_allow` enumerates exact POSIX identifier names (no wildcards — Invowk schema rejects globs in `env_inherit_allow`), covering Cargo/Rustup/CC/GTK/Wayland/D-Bus/XDG/Git/SSH/CI vars plus exact LushText workflow vars (`SMOKE_ARTIFACT_DIR`, `SMOKE_PROOF_BASE_REF`, `SMOKE_PARALLEL`, `SMOKE_TARGET_DIR`, `SMOKE_PROFILE_DEBUG`, `GATE_TREES_CHANGE`, `VERIFY_RUN_SMOKES`, `VERIFY_FORCE_FULL`, `VERIFY_ALL_GTK_LUSH`, `LUSHTEXT_BUILD_CACHE`, `LUSHTEXT_PRECOMMIT`, `LUSHTEXT_REQUIRE_PYTHON_TOOLS`, `LUSHTEXT_ALLOW_NON_HEAVY`, `LUSHTEXT_HEAVY_ENVELOPE`, `LUSHTEXT_HEAVY_HELD`, `LUSHTEXT_RUSTC_FRONTEND_THREADS`, `LUSHTEXT_RUSTC_FRONTEND_ROOT`, `LUSHTEXT_TEST_ADDRESS_SPACE`, `LUSHTEXT_BUILDER_DIAGNOSTICS_PROVIDER`, `LUSHTEXT_BUILDER_DIAGNOSTICS_REQUIRED`, `LUSHTEXT_SKIP_PRECOMMIT_STAMP`, `LUSHTEXT_HANDOFF_DIR`, `LUSHTEXT_TEST_ISOLATION`, `LUSHTEXT_RELEASE_REPO_ROOT`, `LUSHTEXT_FLATPAK_SOURCE_URL`, `LUSHTEXT_FLATHUB_SOURCE_URL`, `BLUEPRINT_COMPILER`, `WIDGET_PARALLEL`, `WIDGET_PARALLEL_JOBS`, `WIDGET_BUILD_JOBS`, `WIDGET_SHARD`, `WIDGET_MEASURE`, `WIDGET_BUILD_MEMORY_MAX`, `WIDGET_SHARD_MEMORY_MAX`, `KANI_SHARD`, `KANI_TARGET_DIR`, `KANI_MEASURE`, `KANI_MEMORY_MAX`, `KANI_BUILD_JOBS`, `GTK_LUSH_MSRV`, `GTK_LUSH_PUBLIC_API_TOOLCHAIN`, `GTK_LUSH_PUBLIC_API_OUT_DIR`, `GTK_LUSH_AXIOMS_INCLUDE_SLOW`, `GTK_AXIOMS_ONLY`, `GTK_AXIOMS_RUNTIMES`, `AXIOM`, `CHECK`, `PKG`, `FILTER`, `CRANELIFT_TOOLCHAIN`, `CARGO_FUZZ`, `PROPTEST_DEEP_CASES`, `PROOF_STRENGTH_MODULE`, `PROOF_STRENGTH_MEMORY_MAX`, `PROOF_STRENGTH_TIER`, `PROOF_STRENGTH_SHARD`, `PROOF_STRENGTH_ARM`, `FORMAL_EVAL_TARGET`, `FORMAL_EVAL_TIMEOUT`, `FORMAL_EVAL_MEM_MB`, `FORMAL_EVAL_DIR`, `FORMAL_EVAL_T2_DEPTHS`, `FORMAL_EVAL_WORKERS`, `FORMAL_EVAL_HEAVY_MEM`, `FORMAL_EVAL_OBLIGATION`, `VERUS_RELEASE`, `VERUS_DRIFT_REV`, `FORMAT_UPGRADE_TEST_HOME`, `FORMAT_UPGRADE_TEST_VERSION`, `COMMAND_PALETTE_NOTES_MANUAL_HOME`, `COMMAND_PALETTE_NOTES_QUERY`, `PERFORMANCE_SMOKE_GROUP`, `RESPONSIVENESS_BUILD_JOBS`, `RESPONSIVENESS_TIER`, `RESPONSIVENESS_CASES`, `BENCH_REPORT_OUT_DIR`, `MUTANTS_LOCAL_JOBS`, `MUTANTS_LOCAL_TEST_THREADS`, `MUTANTS_LOCAL_BUILD_JOBS`, `MUTANTS_MEMORY_MAX`, `MUTANTS_PROFILE_DEBUG`, `FLATPAK_REMOTE`, `FLATPAK_REMOTE_URL`, `FLATPAK_STATE_DIR`, `FLATPAK_BUILD_DIR`, `FLATPAK_SOURCE_DIR`, `COMINOTTI_FLATPAK_COMMIT`, `COMINOTTI_FLATPAK_PUBLIC_KEY`, `COMINOTTI_FLATPAK_GPG_KEY`, `COMINOTTI_FLATPAK_GPG_HOMEDIR`, `COMINOTTI_FLATPAK_SKIP_BUILD`, `COMINOTTI_FLATPAK_OUT_DIR`, `COMINOTTI_FLATPAK_VERIFY_INSTALL`, `COMINOTTI_FLATPAK_PAGES_MAX_FILE_BYTES`, `COMINOTTI_FLATPAK_PAGES_MAX_FILES`, `COMINOTTI_FLATPAK_PAGES_LARGEST_COUNT`, `FLATHUB_MANIFEST_OUT_DIR`, `FLATHUB_MANIFEST_COMMIT`, `FLATHUB_VERIFICATION_TOKEN`, `INCLUDE_FLATPAK`, `RESET_GSETTINGS`, `ALLOW_RUNNING`, `ASSUME_YES`, `LUSHTEXT_CLEAR_APP_ID`, `LUSHTEXT_CLEAR_ALLOW_RUNNING`, `LUSHTEXT_CLEAR_ASSUME_YES`, `LUSHTEXT_CLEAR_INCLUDE_FLATPAK`, `LUSHTEXT_CLEAR_RESET_GSETTINGS`, `FUZZ_TARGETS`, `FUZZ_OPERATION_TARGET`, `FUZZ_SMOKE_RUNS`, `FUZZ_SMOKE_SECONDS`, `FUZZ_SMOKE_MAX_LEN`, `UPDATE_DEPS_COOLDOWN_TOOLCHAIN`, `UPDATE_DEPS_COOLDOWN_AGE`, `VERSION`, `TYPE`, `DRY_RUN`, `RELEASE_NOTES_FILE`, `YES`, `PRERELEASE`, `PROMOTE`, `ARGS`, `SONAR_HOST_URL`, `SONAR_PROJECT_KEY`, `SONAR_BRANCH`, `SONAR_PULL_REQUEST`, `SONAR_PAGE_SIZE`, `SONAR_EXPECTED_REVISION`, `SONAR_WAIT_SECONDS`, `SONAR_POLL_INTERVAL`, `SONAR_USER_HOME`).
  - `_env_allow` explicitly **omits** `SONAR_TOKEN` and private signing secrets such as `COMINOTTI_PRIVATE_KEY_B64`; only `sonar local` uses `_rt_sonar` with `SONAR_TOKEN` added explicitly (`COMINOTTI_FLATPAK_PUBLIC_KEY` and `COMINOTTI_FLATPAK_GPG_KEY` are public `.gpg` paths / key IDs, not private keys).
- **Avoid reserved flags:** `invowkfile_schema.cue` reserves `help`/`h` and `version`. All version-accepting commands (`release`, `flathub manifest`, `cominotti-flatpak repo`) use `--release-version` (never `--version`).
- **Avoid mutually-exclusive duplicate bool flags:** `smoke ui` defines a single `--serial` boolean flag (`bool`, default `"false"`) matching `test widget [--serial]`, plus `--parallel` omitted since parallel (`SMOKE_PARALLEL=1`) is the default.
- Typed flags (`INVOWK_FLAG_*`) take precedence in driver scripts over fallback environment variables.

#### Complete 162-Target Makefile -> Invowk Migration Table (161 Non-`help` Targets + Native `invowk cmd` Help)

1. **Build, Run, Format & Clean (6 targets):**
   - `build` -> `invowk cmd build`
   - `build-debug` -> `invowk cmd build debug`
   - `build-fast` -> `invowk cmd build fast`
   - `run` -> `invowk cmd run`
   - `fmt` -> `invowk cmd fmt`
   - `clean` -> `invowk cmd clean`
2. **Primary Checks, Verify & Pre-commit (10 targets):**
   - `check` -> `invowk cmd check`
   - `check-fmt` -> `invowk cmd check fmt`
   - `check-clippy` -> `invowk cmd check clippy`
   - `clippy-pkg` -> `invowk cmd check clippy-pkg [--pkg PKG]`
   - `check-pkg` -> `invowk cmd check pkg [--pkg PKG]`
   - `pre-commit` -> `invowk cmd verify pre-commit`
   - `pre-commit-docs` -> `invowk cmd verify pre-commit-docs`
   - `pre-commit-tooling` -> `invowk cmd verify pre-commit-tooling`
   - `verify-local-fast` -> `invowk cmd verify fast [--change C]`
   - `verify-local` -> `invowk cmd verify local [--change C] [--base-ref R] [--force-full] [--run-smokes auto|all|none] [--all-gtk-lush]`
3. **Policy Suites & Every Individual Policy Check (45 targets + `check invowkfile`):**
   - `check-policy` -> `invowk cmd check policy` (also validates `invowkfile.cue`)
   - `check-policy-scripts` -> `invowk cmd check policy-scripts`
   - `check-policy-docs` -> `invowk cmd check policy-docs`
   - New helper: `invowk cmd check invowkfile` (`invowk validate` + `invowk audit --severity medium`)
   - All individual `check-*` / self-test targets map 1-to-1 under `invowk cmd check ...`:
     - `check-filesystem-boundary` -> `check filesystem-boundary`
     - `check-hexagonal-boundaries` -> `check hexagonal-boundaries`
     - `check-domain-value-types` -> `check domain-value-types`
     - `check-error-contracts` -> `check error-contracts`
     - `check-idiomatic-state` -> `check idiomatic-state`
     - `check-arc-safety` -> `check arc-safety`
     - `check-temp-scope` -> `check temp-scope`
     - `check-rustc-frontend-threads` -> `check rustc-frontend-threads`
     - `check-build-cache-helpers` -> `check build-cache-helpers`
     - `check-precommit-scope` -> `check precommit-scope`
     - `check-python-hygiene` -> `check python-hygiene [--base-ref R]`
     - `check-hakari` -> `check hakari`
     - `check-session-hygiene` -> `check session-hygiene`
     - `check-cargo-public-api-install` -> `check cargo-public-api-install`
     - `check-settings-writes` -> `check settings-writes`
     - `check-font-zoom-registration` -> `check font-zoom-registration`
     - `check-signal-connections` -> `check signal-connections`
     - `check-thresholds` -> `check thresholds`
     - `check-responsiveness-lane` -> `check responsiveness-lane`
     - `check-kani-shards` -> `check kani-shards`
     - `check-widget-shards` -> `check widget-shards`
     - `check-gtk-axioms` -> `check gtk-axioms`
     - `check-blueprint` -> `check blueprint`
     - `check-ui-template-contract` -> `check ui-template-contract`
     - `check-automation-docs` -> `check automation-docs`
     - `check-flatpak-permissions` -> `check flatpak-permissions`
     - `check-end-user-smoke-workflow` -> `check end-user-smoke-workflow`
     - `check-workflow-timeouts` -> `check workflow-timeouts`
     - `check-flatpak-ci-builds` -> `check flatpak-ci-builds`
     - `check-explicit-simd` -> `check explicit-simd`
     - `check-workflow-boundaries` -> `check workflow-boundaries`
     - `check-accessibility-policy` -> `check accessibility-policy`
     - `check-visual-proof-policy` -> `check visual-proof-policy`
     - `check-smoke-proof` -> `check smoke-proof [--artifact-dir D] [--base-ref R]`
     - `check-gtk-lush-policy` -> `check gtk-lush-policy`
     - `automation-client-self-test` -> `check automation-client`
     - `check-terminology` -> `check terminology`
     - `check-kill-point-gating` -> `check kill-point-gating`
     - `check-workflow-scripts` -> `check workflow-scripts`
     - `check-agent-docs` -> `check agent-docs`
     - `check-agent-skills` -> `check agent-skills`
     - `check-agent-helpers` -> `check agent-helpers`
4. **Tests (12 targets):**
   - `test` -> `invowk cmd test [--filter F] [--serial]`
   - `test-unit` -> `invowk cmd test unit [--filter F]`
   - `test-int` -> `invowk cmd test int [--filter F]`
   - `test-pkg` -> `invowk cmd test pkg [--pkg PKG] [--filter F]`
   - `test-fast` -> `invowk cmd test fast [--pkg PKG] [--filter F]`
   - `test-prop` -> `invowk cmd test prop`
   - `test-prop-deep` -> `invowk cmd test prop-deep [--cases N]`
   - `test-widget` -> `invowk cmd test widget [--serial] [--filter F]`
   - `test-widget-headless` -> `invowk cmd test widget-headless [--serial] [--filter F]`
   - `test-widget-shard` -> `invowk cmd test widget-shard [--shard S] [--measure JSON]`
   - `test-search-retirement-release` -> `invowk cmd test search-retirement-release`
   - `test-workspace-row-states` -> `invowk cmd test workspace-row-states`
5. **UI, Responsiveness & End-User Smokes (16 targets):**
   - `smoke-read-faults-build` -> `invowk cmd smoke read-faults-build`
   - `composition-hold-build` -> `invowk cmd smoke composition-hold-build`
   - `responsiveness-build` -> `invowk cmd smoke responsiveness-build [--jobs N]`
   - `smoke-ui` -> `invowk cmd smoke ui [--artifact-dir D] [--base-ref R] [--change C] [--serial]`
   - `accessibility-smoke` -> `invowk cmd smoke accessibility [--artifact-dir D] [--base-ref R]`
   - `visual-smoke` -> `invowk cmd smoke visual [--artifact-dir D] [--base-ref R]`
   - `visual-geometry-smoke` -> `invowk cmd smoke visual-geometry [--artifact-dir D] [--base-ref R]`
   - `automation-smoke` -> `invowk cmd smoke automation [--artifact-dir D]`
   - `builder-diagnostics-smoke` -> `invowk cmd smoke builder-diagnostics [--artifact-dir D]`
   - `command-palette-notes-smoke` -> `invowk cmd smoke command-palette-notes [--artifact-dir D] [--query Q]`
   - `editor-glyph-live-smoke` -> `invowk cmd smoke editor-glyph-live [--artifact-dir D]`
   - `crash-recovery-smoke` -> `invowk cmd smoke crash-recovery [--artifact-dir D]`
   - `portal-sandbox-smoke` -> `invowk cmd smoke portal-sandbox [--artifact-dir D]`
   - `performance-smoke` -> `invowk cmd smoke performance [--artifact-dir D] [--group G]`
   - `responsiveness-smoke` -> `invowk cmd smoke responsiveness [--artifact-dir D] [--tier quick|full] [--cases LIST]`
   - `end-user-smoke` -> `invowk cmd smoke end-user [--artifact-dir D] [--base-ref R]`
6. **Kani & Formal Verification (4 remaining targets, `check-kani-shards` above):**
   - `kani` -> `invowk cmd kani [--shard S] [--target-dir D] [--measure JSON] [--build-jobs N]`
   - `proof-strength` -> `invowk cmd kani proof-strength [--module M] [--tier T] [--shard S] [--arm A]`
   - `proof-strength-list` -> `invowk cmd kani proof-strength-list [--module M] [--tier T]`
   - `formal-evaluation` -> `invowk cmd kani formal-eval [--target T]`
7. **GTK Lush & GTK Axioms (13 targets):**
   - `gtk-lush-adoption-matrix` -> `invowk cmd gtk-lush matrix`
   - `gtk-lush-adoption-lab` -> `invowk cmd gtk-lush adoption-lab`
   - `gtk-lush-stock-fixtures` -> `invowk cmd gtk-lush stock-fixtures`
   - `check-gtk-lush-adoption` -> `invowk cmd gtk-lush adoption`
   - `gtk-lush-doctests` -> `invowk cmd gtk-lush doctests`
   - `gtk-lush-examples` -> `invowk cmd gtk-lush examples`
   - `gtk-lush-msrv` -> `invowk cmd gtk-lush msrv [--msrv V]`
   - `gtk-lush-semver-advisory` -> `invowk cmd gtk-lush semver-advisory`
   - `gtk-lush-public-api-advisory` -> `invowk cmd gtk-lush public-api-advisory [--toolchain T] [--out-dir D]`
   - `gtk-lush-api-advisory` -> `invowk cmd gtk-lush api-advisory`
   - `gtk-axioms` -> `invowk cmd gtk-axioms [--include-slow]`
   - `gtk-axiom-sample` -> `invowk cmd gtk-axioms sample [--axiom ID] [--check]`
   - `gtk-axioms-runtimes` -> `invowk cmd gtk-axioms runtimes [--only L] [--runtimes L]`
8. **Blueprint, Meson, Cache, Mutants, Bench, Fuzz (19 targets):**
   - `blueprint-generate` -> `invowk cmd blueprint generate`
   - `lint-blueprint` -> `invowk cmd blueprint lint`
   - `meson-build` -> `invowk cmd meson build`
   - `meson-test` -> `invowk cmd meson test`
   - `build-cache-prune` -> `invowk cmd cache prune [--dry-run]`
   - `build-cache-status` -> `invowk cmd cache status`
   - `mutants-smoke` -> `invowk cmd mutants smoke`
   - `mutants-diff` -> `invowk cmd mutants diff [--base-ref R]`
   - `mutants-full` -> `invowk cmd mutants full`
   - `mutants-list` -> `invowk cmd mutants list`
   - `bench` -> `invowk cmd bench`
   - `bench-report` -> `invowk cmd bench report [--out-dir D]`
   - `bench-report-full` -> `invowk cmd bench report-full [--out-dir D]`
   - `bench-baseline` -> `invowk cmd bench baseline`
   - `bench-compare` -> `invowk cmd bench compare`
   - `fuzz-list` -> `invowk cmd fuzz list`
   - `fuzz-corpus-replay` -> `invowk cmd fuzz corpus-replay`
   - `fuzz-smoke` -> `invowk cmd fuzz smoke`
   - `fuzz-operation-smoke` -> `invowk cmd fuzz operation-smoke`
9. **Flatpak, Flathub, Cominotti Flatpak, Snap, Release, Sonar, Advisory, Dev Tools (36 remaining targets; `help` superseded by native `invowk cmd`):**
   - `flatpak-deps` -> `invowk cmd flatpak deps [--remote R] [--remote-url U]`
   - `flatpak` -> `invowk cmd flatpak build`
   - `flatpak-install` -> `invowk cmd flatpak install`
   - `verify-flatpak-identity` -> `invowk cmd flatpak verify-identity`
   - `cargo-sources` -> `invowk cmd flatpak cargo-sources`
   - `test-flatpak-identity-verifier` -> `invowk cmd check flatpak-identity-verifier`
   - `check-flatpak-source-tree` -> `invowk cmd check flatpak-source-tree`
   - `test-flatpak-install-origin` -> `invowk cmd check flatpak-install-origin`
   - `flathub-manifest` -> `invowk cmd flathub manifest [--commit C] [--out-dir D] [--release-version V]`
   - `verify-flathub-manifest` -> `invowk cmd flathub verify [--out-dir D]`
   - `verify-flathub-domain` -> `invowk cmd flathub verify-domain [--token T]`
   - `test-flathub-manifest` -> `invowk cmd flathub test-manifest`
   - `cominotti-flatpak-repo` -> `invowk cmd cominotti-flatpak repo [--commit C] [--out-dir D] [--release-version V]`
   - `verify-cominotti-flatpak-repo` -> `invowk cmd cominotti-flatpak verify`
   - `verify-cominotti-pages-limits` -> `invowk cmd cominotti-flatpak limits`
   - `cominotti-flatpak-smoke` -> `invowk cmd cominotti-flatpak smoke`
   - `test-cominotti-flatpak-repo` -> `invowk cmd cominotti-flatpak test`
   - `snap` -> `invowk cmd snap build`
   - `snap-smoke` -> `invowk cmd snap smoke`
   - `verify-snap-identity` -> `invowk cmd snap verify-identity [--args S]`
   - `snap-store-readiness` -> `invowk cmd snap readiness`
   - `release` -> `invowk cmd release [--release-version V] [--dry-run] [--release-notes-file F] [--yes]`
   - `release-bump` -> `invowk cmd release bump [--type major|minor|patch] [--dry-run] [--prerelease alpha|beta|rc] [--promote] [--release-notes-file F] [--yes]`
   - `test-release-helper` -> `invowk cmd check release-helper`
   - `sonar-local` -> `invowk cmd sonar local`
   - `lint-advisory` -> `invowk cmd lint advisory`
   - `dev-tools` -> `invowk cmd dev tools`
   - `install-git-hooks` -> `invowk cmd dev install-hooks`
   - `refresh-dock-icon` -> `invowk cmd dev refresh-icon`
   - `clear-lushtext-xdg` -> `invowk cmd dev clear-xdg [--yes] [--dry-run]`
   - `update-deps-cooldown` -> `invowk cmd dev update-deps-cooldown [--toolchain T] [--age A]`
   - `test-dev-desktop-staging` -> `invowk cmd dev test-desktop-staging`
   - `run-format-upgrade-manual-test` / `run-format-upgrade-newer-manual-test` / `run-format-upgrade-older-manual-test` -> `invowk cmd dev manual-format-upgrade [--mode older|newer]` (`--mode` defaults to `"newer"`, covering all 3 targets)
   - `run-command-palette-notes-manual-test` -> `invowk cmd dev manual-palette-notes [--home D] [--query Q]`

### 2. Driver Scripts, `build-cache.sh audit`, and `crash-kill-points` Isolation

- Multi-line workflow orchestration lives in executable, `shellcheck`-clean bash drivers under `scripts/`: `check-python-hygiene.sh`, `check-policy.sh`, `verify-local.sh`, `smoke-ui.sh`, `smoke-kill-points-build.sh`, `check-smoke-proof.sh`, `test-tasks.sh`, `gtk-lush-tasks.sh`, `flatpak-tasks.sh`, `mutants-bench-fuzz.sh`, `dev-tasks.sh`.
- **`scripts/smoke-kill-points-build.sh`**: the SOLE site passing `--features crash-kill-points`. `scripts/check-kill-point-gating.sh` checks `scripts/smoke-kill-points-build.sh` instead of `Makefile` and updates its `--self-test` fixtures accordingly.
- **`scripts/build-cache.sh audit`**:
  - Replaces `[ -f Makefile ] && echo Makefile` with an explicit fail-closed check requiring `"$repo/invowkfile.cue"` (`found=1` if missing) and scanning `invowkfile.cue`, `scripts/`, and `.githooks/`.
  - Parses `invowkfile.cue` using `python3` + `invowk` JSON (`cue`/structured parse or `invowk` inspection, never Makefile colon matching!) to assert zero `CARGO_INCREMENTAL` assignments in shared-build-dir commands (`build`, `build debug`, `run`, `test*`, `check clippy`, `check clippy-pkg`, `check pkg`, `check`, `verify *`).
  - Expands `SHARED_BUILD_SCRIPTS` to cover ALL scripts executing shared-build-dir Cargo commands: `scripts/run-widget-tests.sh`, `scripts/widget-shards.py`, `scripts/verify-local.sh`, `scripts/check-policy.sh`, `scripts/smoke-ui.sh`, `scripts/test-tasks.sh`, `scripts/dev-tasks.sh`.

### 3. Single Source of Truth in `scripts/tooling-pins.toml` and `.github/actions/setup-tooling`

- `scripts/tooling-pins.toml` schema:
  - `[tools.invowk]`: `version = "0.19.0"`, `binary = "invowk"`, `version_flag = "--version"`, `version_prefix = "invowk version 0.19.0"`, `url_x86_64 = "https://github.com/invowk/invowk/releases/download/v0.19.0/invowk_0.19.0_linux_amd64.tar.gz"`, `sha256_x86_64 = "69253a4e6c68142d5a0095be9dbbdfaad873bfd6f12da9bebfbbce05c8a8a4a8"`, `url_aarch64 = "https://github.com/invowk/invowk/releases/download/v0.19.0/invowk_0.19.0_linux_arm64.tar.gz"`, `sha256_aarch64 = "de9862e2680d52b72e927d2f925ae1ca8ba2d02350d0d49a1b2121d18fc971f9"`.
  - `[rust]`: `kani_version = "0.68.0"`, `cargo_nextest_version = "0.9.151"`, `cargo_deny_version = "0.19.8"`, `cranelift_toolchain = "nightly-2026-08-21"`, `update_deps_cooldown_toolchain = "1.100.0"`, `update_deps_cooldown_age = "7 days"`.
  - `[gtk_lush]`: `packages = ["gtk-lush-signals", "gtk-lush-settle", "gtk-lush-tasks", "gtk-lush-viewport", "gtk-lush-widgets", "gtk-lush-proof-harness"]`, `crates = ["crates/gtk-lush/signals", "crates/gtk-lush/settle", "crates/gtk-lush/tasks", "crates/gtk-lush/viewport", "crates/gtk-lush/widgets", "crates/gtk-lush/proof-harness"]`, `adoption_lab_package = "gtk-lush-adoption-lab"`, `stock_fixtures = ["fixtures/gtk-lush-adoption/stock-settle"]`, `msrv = "1.98.0"`, `public_api_toolchain = "nightly-2026-06-01"`.
- **`scripts/precommit-scope.py` classification of `scripts/tooling-pins.toml`:** Because `scripts/tooling-pins.toml` now owns `[rust]` and `[gtk_lush]`, it MUST be moved **out** of `TOOLING_ONLY_CONFIG_EXACT` and **into** `SHARED_BUILD_EXACT` and `STOCK_FIXTURES_EXACT` so pinning changes to `kani_version`, `cargo_deny_version`, `gtk_lush.*`, etc. never misclassify as `tooling-only` and skip Cargo/Kani/GTK-Lush jobs.
- **Container prerequisites:** `sonarqube.yml`, `fuzz-smoke.yml`, `kani.yml`, and any Fedora 45 job running `./.github/actions/setup-tooling` ensure `curl`, `tar`, `gzip`, and `python3` are installed before calling `setup-tooling`.

### 4. Fail-Closed Migration Across Scripts, Hooks, Workflows, and Rust Helpers

- `scripts/check-gtk-lush-policy.py`: read `[gtk_lush]` from `scripts/tooling-pins.toml` via `tomllib`.
- `scripts/kani-shards.py`: read `[rust].kani_version` from `scripts/tooling-pins.toml` via `tomllib`.
- `scripts/check-session-hygiene.py`: scan `invowkfile.cue` script blocks (no fail-open skip when `Makefile` is absent).
- `scripts/wait-for.sh`: grep `invowkfile.cue` alongside `scripts/`, `.githooks/`, `.github/`, `.agents/skills` without `2>/dev/null` hiding missing files.
- `scripts/compare-blueprint-visuals.sh`, `scripts/agent-topology.py`, `scripts/check-fast-lane.py`, `scripts/check-end-user-smoke-workflow.py`, `scripts/check-accessibility-policy.py`, `scripts/flatpak-install-origin.sh`, `scripts/test-flatpak-install-origin.sh`, `scripts/test-flatpak-identity-verifier.sh`, `scripts/release.sh`, `crates/cargo-gtk-proof/src/policy.rs`: update every file reference, command check, error hint, and test expectation from `Makefile` / `make ...` to `invowkfile.cue` / `invowk cmd ...`.
- Canonical `scripts/gate-trees.sh` gate strings:
  - `'invowk cmd check'`
  - `'invowk cmd test'`
  - `'invowk cmd verify pre-commit-docs'`
  - `'invowk cmd verify pre-commit-tooling'`
  - `'invowk cmd smoke accessibility'`
  - `'invowk cmd smoke visual'`
  - `'invowk cmd smoke visual-geometry'`
- Updated in lockstep with `.claude/workflows/programme-change.js`, `.claude/workflows/programme-change.test.mjs`, `scripts/verify-local.sh`, `scripts/smoke-ui.sh`, and `sonar-project.properties` (`Makefile` -> `invowkfile.cue`).

### 5. Pre-Merge Coordination for Deleting `Makefile`

Check `.claude/handoffs/IMPL-SLOTS/` before taking `MERGE-LOCK`; hand back if any concurrent implementation slot expects `Makefile`.
