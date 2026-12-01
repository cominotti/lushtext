# Proposal

## Why

LushText's `.githooks/pre-commit`, `scripts/check-policy.sh`, `scripts/verify-local.sh`, and `.github/workflows/ci.yml` suffer from severe serial self-test overhead, internal duplication, misleading `docs-only` timings, and CI policy parity gaps.

**Measured reproducible baseline (clean `main` at `ceba44d3`, `LUSHTEXT_PRECOMMIT=1`, serial timing via `./scripts/check-policy.sh only <name>` and `./scripts/verify-local.sh pre-commit-docs`):**
- `scripts/check-policy.sh full` (without Clippy): **175.44 s** serial.
  - `agent-helpers` alone takes **90.69 s** (51.7% of `full`, 53.6% of `scripts` at **169.15 s**), executing shellcheck plus 9 script `--self-test`s (including live `systemd-run --user` cgroup scopes and wall-clock `sleep`s in `scripts/with-memory-cap.sh`) on every unstamped Rust commit, `invowk cmd check`, `invowk cmd verify fast`, and `invowk cmd verify local` — including observed busy-host timing flakes blocking unrelated 1-file Rust UI commits.
  - Pure tooling/script self-test suites (`agent-helpers` 90.69 s, `responsiveness-lane` 11.30 s, `temp-scope` 7.00 s, `build-cache-helpers` 6.94 s, `flatpak-install-origin` 3.76 s, `test-git-hooks.sh` 3.34 s warm, `miri-lane` 0.75 s) account for ~70%+ of serial `check-policy.sh full` runtime even when zero scripts or tooling changed.
- `./scripts/verify-local.sh pre-commit-docs`: **18.77 s warm / 27.66 s cold** vs. the documented `~3 s` in `.agents/rules/build.md` (6x–9x slower), because it runs `check-fmt` (1.99 s), executes `agent-docs` + `agent-skills` + `filesystem-boundary` back-to-back (running 4 Python scripts twice and `check-filesystem-boundary.sh` twice), and includes 6 checks (`precommit-scope`, `invowkfile`, `workflow-timeouts`, `flatpak-ci-builds`, `end-user-smoke-workflow`, `gtk-axioms`) that read no `docs-only` input.
- **Parity gaps & defects:**
  - `check-policy.sh full` omits `agent-skills` (`scripts/agent-topology.py validate` never runs in `full`), and `scripts/precommit-scope.py` checks only `(full - 4) subset scripts`, not `scripts subset full`.
  - `.github/workflows/ci.yml` `lint` omits **13 non-Cargo, non-systemd live repo/code/doc audits** from `check-policy.sh full` (`settings-writes`, `font-zoom-registration`, `signal-connections`, `thresholds`, `kill-point-gating`, `terminology`, `accessibility-policy`, `automation-docs`, `flatpak-permissions`, `end-user-smoke-workflow`, `agent-docs`, `workflow-scripts`, `precommit-scope` `check-includes`), plus `hakari` (optional `cargo-hakari` absent in Fedora `Lint`) and `automation-client` (`self-tests`), even though `lint-docs` and `lint-tooling` enforce most of them.
  - `.github/workflows/ci.yml` `widget-tests` runs `./scripts/run-widget-tests.sh --self-test` (~7.00 s) redundantly on every matrix shard.
  - Two existing `check-policy.sh` / `invowkfile.cue` targets (`flatpak-identity-verifier` 0.20 s, `release-helper` 0.28 s) are orphans belonging to no aggregate suite or CI job.
  - Executable files and scripts (`.claude/workflows/**`, `.agents/skills/skill-policy.toml`, `.agents/skills/publish-release/scripts/**`, and any `.py`/`.sh`/`.js`/`.mjs` under `ALLOWED_DIRS`) currently match the `docs-only` allowlist in `scripts/precommit-scope.py`.
  - `.agents/rules/build.md` documents `scripts/tooling-pins.toml` as `tooling-only`, whereas `scripts/precommit-scope.py` enforces it as `SHARED_BUILD_EXACT` (`full`), and `verify-local.sh` treats dirty worktrees asymmetrically between `docs-only` and `tooling-only`.

## What Changes

1. **Deduplication, Symmetric Parity, Orphan Resolution & CI `lint` Gap Closure (Option D):**
   - Remove duplicate execution of `test-agent-topology.py`, `test-gtk-debug-config.py`, `test-validate-agent-skills.py`, `validate-agent-skills.py`, and `check-filesystem-boundary.sh` when `agent-docs` and `agent-skills` run in the same policy suite (via `scripts/check-agent-docs.sh --no-nested-audits`, preserving full standalone behavior for `invowk cmd check agent-docs`).
   - Add `agent-skills` (`agent-topology.py validate`) to `check-policy.sh full`, integrate `flatpak-identity-verifier` and `release-helper` into `policy-self-tests` (and `scripts`/`full` when self-tests run), and enforce symmetric `full` <-> `scripts` parity plus zero orphan `run_one` cases in `scripts/precommit-scope.py check-includes`.
   - Expose `invowk cmd check policy-repo --ci` and run it as one additional step in `.github/workflows/ci.yml` `lint` (installing `nodejs` in the Fedora `lint` container for `workflow-scripts`) so all 13 previously missing pure repo/code/doc audits plus the 4 extracted repo audits (**17 checks total**) run on every `full` PR without duplicating existing Cargo/Blueprint CI steps or running host systemd probes (`hakari` remains local/optional and `automation-client` stays in `policy-self-tests`).
   - Move `./scripts/run-widget-tests.sh --self-test` out of the per-shard `widget-tests` matrix in `.github/workflows/ci.yml` so it runs once per CI workflow (`widget-shards`).
   - Fix rule documentation drift in `.agents/rules/build.md`, `.agents/rules/testing.md`, and `.agents/rules/verification-runs.md`.

2. **Split Repository Invariant Audits (`policy-repo`) from Tooling Self-Tests (`policy-self-tests`) (Option A):**
   - Extract the 5 live repository/toolchain-sync audits currently embedded inside `--self-test` scripts into `policy-repo`: `scripts/wait-for.sh --audit-repo` (`pgrep -f`/`pkill -f` scan), `scripts/responsiveness-smoke-driver.py check-policy-sync` (`ATTACH_DEADLINE_US` sync with `load/policy.rs`), `scripts/check-fast-lane.py --audit-repo` (`kani_proofs*.rs` + `ORACLES`), `scripts/build-cache.sh audit`, and `scripts/precommit-scope.py check-includes`.
   - Split `scripts/check-policy.sh` into `repo` (all live repository/code/doc/toolchain-sync audits), `self-tests` (pure script self-test suites, `test-git-hooks.sh`, `agent-helpers`, `flatpak-identity-verifier`, `release-helper`, `install-ci-tool`), `full` (always runs `repo`, plus `self-tests` fail-closed via `precommit-scope.py self-tests-needed-worktree`), `scripts`, `docs`, and `only`.
   - Add `invowk cmd check policy-repo` and `invowk cmd check policy-self-tests` (total 166 commands in `invowkfile.cue`), triggering `self-tests` fail-closed whenever `origin/main...HEAD` or the working tree touches `scripts/**`, `.githooks/**`, `.github/**`, `.agents/skills/*/scripts/**`, `.claude/workflows/**`, `build-aux/**`, `invowkfile.cue`, `rust-toolchain.toml`, `ruff.toml`, `ty.toml`, or `sonar-project.properties`, or when `VERIFY_FORCE_FULL=1`, `LUSHTEXT_FORCE_SELF_TESTS=1`, or git/base-ref resolution fails.
   - Keep `agent-helpers` live `systemd-run --user` checks locally blocking whenever `self-tests` trigger (because CI runners skip live cgroup probes without a systemd user manager).

3. **Tighten `docs-only` & `tooling-only` Pre-Commit Tiers (Option E):**
   - Exclude executable scripts and skill manifests (`.claude/workflows/**`, `.agents/skills/skill-policy.toml`, all `.agents/skills/*/scripts/**`, and any `*.py`/`*.sh`/`*.js`/`*.mjs` under `ALLOWED_DIRS`) from `docs-only`. Route `.claude/workflows/programme-change.{js,test.mjs}` and `.agents/skills/skill-policy.toml` into `TOOLING_ONLY` while keeping all `.agents/skills/*/scripts/**` (including `gtk-agentic-debugging/scripts/**` and `publish-release/scripts/**`, which has no unit harness in `scripts`) in `full`.
   - Add a mechanical zero-`.rs` check in `scripts/precommit-scope.py check-includes` proving neither `docs-only` nor `tooling-only` admits any `.rs` path, and drop `invowk cmd check fmt` from `verify pre-commit-docs` and `verify pre-commit-tooling` (and `components: rustfmt` from CI `lint-tooling`, retaining Rust `1.98.0` for `cargo metadata`/`cargo tree`).
   - Trim the 6 zero-doc-input checks (`precommit-scope`, `invowkfile`, `workflow-timeouts`, `flatpak-ci-builds`, `end-user-smoke-workflow`, `gtk-axioms`) plus `python-hygiene` (safe now that no `.py` can enter `docs-only`) from `check-policy.sh docs`, while **retaining** `workflow-scripts` (which validates `.agents/rules/*.md` headings cited by `.claude/workflows/*.js`) alongside `thresholds`, `agent-docs` (`--no-nested-audits`), `agent-skills`, `terminology`, `filesystem-boundary`, `accessibility-policy`, `automation-docs`, `workflow-boundaries`, `gtk-lush-policy`, and `gtk-lush-adoption-matrix`.
   - Align dirty-worktree handling in `scripts/verify-local.sh` so dirty `docs-only` without `--change` short-circuits to `verify pre-commit-docs` (matching `tooling-only`), while `--change` invokes `gate-trees.sh record` directly (failing closed on dirty worktrees without falling back to full Cargo tests).

4. **Bounded Read-Only Parallelism in `scripts/check-policy.sh` (Option B):**
   - Run independent pure read-only static repo audits with a fixed default worker cap (`LUSHTEXT_POLICY_JOBS=4`, never `nproc`), capturing per-job logs under a trap-cleaned `mktemp -d` directory for deterministic ordered replay.
   - Keep Cargo-invoking checks (`rust-ast-policy`, `hakari`, `visual-proof-policy`, `hexagonal-boundaries`, `explicit-simd`, `agent-skills`, and `blueprint`) and timing/systemd `policy-self-tests` strictly serialized/isolated to avoid `target/` lock contention, memory spikes across parallel agent slots, and busy-host timing flakes.

## Capabilities

### New Capabilities
- `policy-audit-orchestration`: Orchestrate repository invariant audits and tooling script self-tests in `scripts/check-policy.sh` with zero duplication, fail-closed self-test scoping, bounded read-only parallelism, and symmetric parity across local hooks, `verify local`, and CI `lint`.

### Modified Capabilities
- `change-delivery-flow`: Omit `check-fmt` from zero-`.rs` `pre-commit-docs` and `pre-commit-tooling` tiers, tighten `docs-only` script exclusions and `docs` policy checks, align dirty `docs-only` short-circuiting in `verify-local`, drop `rustfmt` from CI `lint-tooling`, close the CI `lint` repo-audit parity gap, and stop repeating `run-widget-tests.sh --self-test` per shard.
- `invowk-task-runner`: Expose `check policy-repo` (with `--ci`) and `check policy-self-tests` (updating command count from 164 to 166), allow non-secret `LUSHTEXT_POLICY_JOBS` and `LUSHTEXT_FORCE_SELF_TESTS` in `_env_allow_base`, and extend `precommit-scope.py check-includes` with zero-`.rs`, symmetric suite parity, and zero-orphan invariants.

## Non-goals

- Removing Clippy from `.githooks/pre-commit` (warm incremental Clippy is fast and already skipped in 0.05 s by `stamp-valid`; `check-policy.sh` is the 175 s bottleneck).
- Trusting `.git/lushtext-precommit-check-stamp` inside `scripts/verify-local.sh` or letting `LUSHTEXT_PRECOMMIT=1` write `check` stamps / `gate-trees.log` records (would corrupt `gate-trees.sh` tree evidence, mask flakes, and leak `LUSHTEXT_PRECOMMIT=1` Cargo self-test skips).
- Unconditionally wrapping `.githooks/pre-commit` inside `scripts/heavy.sh` (breaks non-systemd contributors/containers because `with-memory-cap.sh` refuses to run uncapped outside CI).
- Moving `agent-helpers` to CI-only (CI runners have no `systemd-run --user`, so `with-memory-cap.sh` and `heavy.sh` skip live cgroup probes there).
- Removing the Rust `1.98.0` toolchain from CI `lint-tooling` (`check-hexagonal-boundaries.py` invokes `cargo metadata` and `check-explicit-simd.py` invokes `cargo tree`).
- Modifying shipped application Rust code, GTK widgets, runtime responsiveness budgets, or `.githooks/pre-push` smoke-proof semantics.

## Impact

- **Affected systems:** `.githooks/pre-commit`, `scripts/check-policy.sh`, `scripts/precommit-scope.py`, `scripts/verify-local.sh`, `scripts/check-agent-docs.sh`, `scripts/wait-for.sh`, `scripts/responsiveness-smoke-driver.py`, `scripts/check-fast-lane.py`, `scripts/test-git-hooks.sh`, `invowkfile.cue`, `.github/workflows/ci.yml`, `.agents/rules/build.md`, `.agents/rules/testing.md`, `.agents/rules/verification-runs.md`.
- **User-visible (app) impact:** None (no application runtime or UI code changes).
- **Contributor & agent impact (loss vs. `main`):**
  - Positive: expected `check-policy.sh full` time on pure Rust/UI diffs drops from **175.44 s** to **~12–20 s** (~155 s saved per unstamped Rust commit, `invowk cmd check`, `verify fast`, and `verify local`), eliminating busy-host `with-memory-cap.sh` self-test flakes during app development; expected `verify pre-commit-docs` drops from **18.77–27.66 s** to **~3–5 s** and stops failing on `check-fmt` during partial staging; CI `lint` gains 15 previously unexecuted repo/code/doc audits on `full` PRs.
  - Explicit trade-off / loss vs. `main`: On pure Rust/UI diffs that touch zero tooling/CI/toolchain paths, pure tooling script `--self-test` suites (including `agent-helpers` systemd probes) do not re-run until a tooling/CI/toolchain path changes, `origin/main` is unresolvable, `VERIFY_FORCE_FULL=1` or `LUSHTEXT_FORCE_SELF_TESTS=1` is set, or `invowk cmd check policy-self-tests` / `check policy-scripts` is run directly. Host kernel/systemd regressions unrelated to any repo diff are therefore detected on the next tooling/CI/toolchain change or explicit `policy-self-tests` run rather than on every app commit.
