# Design: `optimize-precommit-and-policy-gates`

Timing: none (no timed path touched)
Axioms relied on: none (no GTK, Libadwaita, or GtkSourceView runtime behaviour touched)

## Context

See `proposal.md` for the measured baseline on clean `main` (`ceba44d3`, `LUSHTEXT_PRECOMMIT=1`: `check-policy.sh full` = `175.44 s` serial without Clippy; `agent-helpers` = `90.69 s`; `verify-local.sh pre-commit-docs` = `18.77 s` warm / `27.66 s` cold) and the non-Cargo repo-audit gap in `.github/workflows/ci.yml` `Lint`.

## Goals / Non-Goals

**Goals:**
- Separate live repository/toolchain-sync invariant checks (`repo`) from pure tooling script `--self-test` suites (`self-tests`) while preserving fail-closed detection.
- Close all suite parity gaps: add `agent-skills` to `full`, eliminate duplicate execution of agent-skill and filesystem-boundary checks, wire orphan checks, enforce symmetric parity, and close the 13 missing non-Cargo audits (+ 4 extracted repo audits) in CI `Lint`.
- Reduce `verify pre-commit-docs` to doc-relevant checks (`~3–5 s`), keep executable scripts and `*.py`/`*.sh`/`*.js`/`*.mjs` out of `docs-only`, and drop `check-fmt` from zero-`.rs` tiers.
- Speed up pure static read-only repo audits via bounded `LUSHTEXT_POLICY_JOBS=4` parallelism without destabilizing Cargo checks or timing-sensitive self-tests.

**Non-Goals:**
- No changes to Clippy invocation in `.githooks/pre-commit`, `.githooks/pre-push` smoke-proof semantics, `gate-trees.sh` tree integrity, or shipped Rust application code.

## Decisions

### D1. Deduplication, Symmetric Parity, Orphans, and CI `Lint` Closure (Option D)

1. **Deduplicate `agent-docs` + `agent-skills` inside `check-policy.sh`:**
   - Add `--no-nested-audits` to `scripts/check-agent-docs.sh`:
     - Default (`invowk cmd check agent-docs`, standalone): runs all steps identically (`AGENTS.md` Rules Index sync, `services::filesystem` refs, `openspec/config.yaml` path refs, `check-filesystem-boundary.sh`, `test-agent-topology.py`, `test-gtk-debug-config.py`, `test-validate-agent-skills.py`, `validate-agent-skills.py`).
     - With `--no-nested-audits` (passed inside aggregate `check-policy.sh` suites `repo`, `repo --ci`, `scripts`, `docs` where `filesystem-boundary` and `agent-skills` already run): runs `AGENTS.md` Rules Index sync, `services::filesystem` refs, and `openspec/config.yaml` path refs without repeating `check-filesystem-boundary.sh` or the 4 Python scripts.
2. **Add `agent-skills` to `repo` (`full`) and wire the two orphans:**
   - Include `agent-skills` (`test-agent-topology.py`, `test-gtk-debug-config.py`, `test-validate-agent-skills.py`, `validate-agent-skills.py`, `agent-topology.py validate`) in `repo` (and `scripts`/`docs`), so `agent-topology.py validate` runs on every `full` change.
   - Include the two verified-offline orphan `run_one` cases (`flatpak-identity-verifier` `0.20 s`, `release-helper` `0.28 s`) in `self-tests`, `scripts`, and `full` (when `self-tests` trigger).
3. **Mechanical suite-parity & orphan checks in `scripts/precommit-scope.py::_invowk_policy_findings`:**
   - Require `invowkfile.cue` to expose `./scripts/check-policy.sh repo` and `./scripts/check-policy.sh self-tests` alongside `full`, `scripts`, and `docs`.
   - Parse both `repo()` and `self-tests()` suites (and update `_parse_run_suite_checks` cleanly in Phase 2 when `full)` delegates to `repo` + conditional `self-tests`), computing `full_universe = set(repo) | set(self_tests)`.
   - Keep `install-ci-tool.sh --self-test` inline in both `self-tests()` and `scripts()` (not in `run_one()` or `_policy_only_checks`). Keep `ui-template-contract` as the sole `scripts`-only pure-Python substitute for `blueprint`.
   - Enforce **symmetric parity**:
     - `full_universe - {"hakari", "rust-ast-policy", "visual-proof-policy", "blueprint"} == set(scripts) - {"ui-template-contract"}`
     - Fail in both directions whenever either side omits or adds an unaccounted check.
   - Enforce **zero orphan `run_one` cases**: every case in `scripts/check-policy.sh::run_one()` (except `*`) must belong to `full_universe` OR `{"ui-template-contract"}`, failing `check-includes` if any target is orphaned.
4. **Close the non-Cargo CI `Lint` parity gap cleanly:**
   - Keep all existing explicit steps in `.github/workflows/ci.yml` `Lint` (`invowkfile`, `fmt`, `Clippy`, `cargo check -p lushtext --bins --locked`, `filesystem-boundary`, `hexagonal-boundaries`, `domain-value-types`, `error-contracts`, `idiomatic-state`, `arc-safety`, `rust-ast-policy`, `agent-skills`, `workflow-timeouts`, `flatpak-ci-builds`, `explicit-simd`, `workflow-boundaries`, `python-hygiene`, `blueprint`, `gtk-lush-policy`, `gtk-lush matrix`, `gtk-axioms`, `session-hygiene`, `cargo-public-api-install`, `rustdoc`).
   - Install `nodejs` in `Lint`'s `dnf install` step (required fail-closed by `scripts/check-workflow-scripts.sh:35`).
   - Add **one** step `Additional repository policy audits` running `invowk cmd check policy-repo --ci`.
   - `scripts/check-policy.sh repo --ci` executes strictly the **17** live non-Cargo, non-Blueprint, non-systemd audits missing from `Lint`'s dedicated steps:
     1. `settings-writes`
     2. `font-zoom-registration`
     3. `signal-connections`
     4. `thresholds`
     5. `kill-point-gating`
     6. `terminology`
     7. `accessibility-policy`
     8. `automation-docs`
     9. `flatpak-permissions`
     10. `end-user-smoke-workflow`
     11. `agent-docs` (`--no-nested-audits`)
     12. `workflow-scripts`
     13. `precommit-scope` (`check-includes`)
     14. `build-cache-audit`
     15. `wait-for-audit`
     16. `fast-lane-audit`
     17. `responsiveness-policy-sync`
   - `hakari` stays local/optional (`cargo-hakari` is absent in the Fedora `Lint` container), and `automation-client` (`lushtext-automation.py self-test`) stays in `self-tests`.
   - Move `./scripts/run-widget-tests.sh --self-test` out of the per-shard `Widget Tests` matrix (`ci.yml:757`) into `Widget Shard Table` (`ubuntu-latest`), eliminating redundant per-shard self-test execution (trade-off: its self-test runs against Ubuntu coreutils/Python in CI rather than Fedora 45, while `temp-scope` still validates locally on Fedora/workstation when `self-tests` trigger).
5. **Documentation sync:**
   - Update `.agents/rules/build.md` (`~3–5 s` target for `verify pre-commit-docs`; fix `scripts/tooling-pins.toml` documented under `tooling-only` when enforced as `SHARED_BUILD_EXACT`; document `policy-repo` and `policy-self-tests`), `.agents/rules/testing.md:252` (no longer claims `end-user-smoke-workflow` runs under `policy-docs`), `.agents/rules/verification-runs.md:316` (no longer claims `check fmt` runs under `pre-commit-docs`), `invowkfile.cue:408,418`, and `.githooks/pre-commit:30,35`.

### D2. Separate Live Repository Invariant Audits (`repo`) from Pure Script Self-Tests (`self-tests`) (Option A)

1. **Decouple embedded repository audits from `--self-test` targets:**
   The 5 live repository/toolchain-sync audits currently inside script self-tests become dedicated `run_one()` targets (kept internal to `scripts/check-policy.sh` rather than expanding `_policy_only_checks` in `invowkfile.cue`, so `invowkfile.cue` stays at `166` total commands via `check policy-repo` and `check policy-self-tests`):

   | Former host target | Extracted live repo/toolchain audit | New internal `run_one()` target | Remains in `policy-self-tests` |
   |---|---|---|---|
   | `agent-helpers` (`wait-for.sh`) | Repo scan for banned `pgrep -f`/`pkill -f` across `scripts/`, `invowkfile.cue`, `.githooks/`, `.github/`, `.agents/skills/` | `wait-for-audit` -> `./scripts/wait-for.sh --audit-repo` | Unit tests of `--pid`/`--name`/`--file`/`--timeout` |
   | `agent-helpers` (`check-fast-lane.py`) | Ensures `invowkfile.cue`, `.github/`, `kani_proofs*.rs`, `kani-shards.py` `ORACLES` stay off fast lane | `fast-lane-audit` -> `./scripts/check-fast-lane.py --audit-repo` | Fixture classification unit tests |
   | `build-cache-helpers` (`build-cache.sh`) | `build-cache.sh audit` over `invowkfile.cue`, `scripts/`, `.githooks/` | `build-cache-audit` -> `./scripts/build-cache.sh audit` | `build-cache.sh --self-test`, `mutants-mirror.py --self-test`, `test-address-space-runner.sh --self-test`, `run-mutants.sh --self-test` |
   | `responsiveness-lane` (`responsiveness-smoke-driver.py`) | Asserts `ATTACH_DEADLINE_US` agrees with `crates/lushtext-ui/src/ui/editor_page/load/policy.rs` | `responsiveness-policy-sync` -> `./scripts/responsiveness-smoke-driver.py check-policy-sync` | Fixture generator & synthetic driver `self-test` (`~11.3 s`) |
   | `precommit-scope` | Scans `.rs` `include_*!`/`build.rs`, `check_includes`, `_invowk_policy_findings` | `precommit-scope` -> `python3 -B ./scripts/precommit-scope.py check-includes` | `git-hooks-self-tests` -> `./scripts/test-git-hooks.sh` + `precommit-scope.py --self-test` |

   All other heavyweight script-only self-test suites (`agent-helpers`, `responsiveness-lane`, `temp-scope`, `build-cache-helpers`, `git-hooks-self-tests`, `flatpak-install-origin`, `flatpak-source-tree`, `rustc-frontend-threads`, `cargo-public-api-install`, `miri-lane`, `automation-client`, `flatpak-identity-verifier`, `release-helper`, plus inline `install-ci-tool.sh --self-test`) move into `self-tests`. Standalone `invowk cmd check precommit-scope` (`only precommit-scope`) keeps running `check-includes`, while `only git-hooks-self-tests` (and `policy-self-tests` / `policy-scripts`) runs `test-git-hooks.sh`.

2. **Canonical fail-closed trigger in `scripts/precommit-scope.py self-tests-needed-worktree [BASE]`:**
   - Exits `0` (run `self-tests`) whenever ANY path in `(BASE...HEAD ∪ git status --porcelain --untracked-files=all)` matches:
     - **Prefixes:** `scripts/`, `.githooks/`, `.github/`, `.agents/skills/*/scripts/` (regex `^\.agents/skills/[^/]+/scripts/`), `.claude/workflows/`, `build-aux/`
     - **Exact paths:** `invowkfile.cue`, `rust-toolchain.toml`, `ruff.toml`, `ty.toml`, `sonar-project.properties`
   - Also exits `0` fail-closed when `VERIFY_FORCE_FULL=1`, `LUSHTEXT_FORCE_SELF_TESTS=1`, `git` status/diff fails, or `BASE` (default `origin/main`) cannot be resolved.
   - Exits `1` ONLY when `BASE` resolves cleanly, git status/diff succeed, neither env force flag is set, and zero changed paths intersect the trigger set.
   - `check-policy.sh full` calls `self-tests-needed-worktree`: on exit `1`, runs `repo` only; on exit `0` or any other status, runs `repo` + `self-tests`.
3. **Why `agent-helpers` stays local-blocking whenever `self-tests` run:**
   - `scripts/with-memory-cap.sh:1575` and `scripts/heavy.sh` skip live `systemd-run --user` / cgroup v2 / envelope probes when no systemd user manager runs (true on all GitHub Actions containers). Local execution on script/tooling changes is the sole enforcement of live cgroup bounds.
4. **Invowk task runner integration:**
   - Add `check policy-repo` (with optional bool `--ci`) and `check policy-self-tests` in `invowkfile.cue` (`164 -> 166` commands total).
   - Add `"LUSHTEXT_POLICY_JOBS"` and `"LUSHTEXT_FORCE_SELF_TESTS"` to `_env_allow_base`.

### D3. Tighten `docs-only` and `tooling-only` Pre-Commit Tiers (Option E)

1. **Move executable files out of `docs-only` across ALL `ALLOWED_DIRS`:**
   - Update `scripts/precommit-scope.py::allowlisted()` to reject `.claude/workflows/**`, `.agents/skills/skill-policy.toml`, any `.agents/skills/*/scripts/**`, AND any `*.py`, `*.sh`, `*.js`, or `*.mjs` path anywhere under `ALLOWED_DIRS` (`docs/`, `openspec/`, `.claude/`, `.agents/`).
   - Route `.claude/workflows/programme-change.js`, `.claude/workflows/programme-change.test.mjs` (covered by `workflow-scripts` via `.claude/workflows/` rule in `_invowk_policy_findings`), and `.agents/skills/skill-policy.toml` (manifest covered by `agent-skills`) into `TOOLING_ONLY` (`TOOLING_ONLY_CONFIG_EXACT` / explicit workflow allowlist).
   - Keep **all** `.agents/skills/*/scripts/**` (both `gtk-agentic-debugging/scripts/**` and `publish-release/scripts/**`, which has no unit test harness in `scripts/`) excluded from both `docs-only` and `tooling-only` (`full`, consistent with `scripts/release.sh` staying in `full`).
2. **Mechanical zero-`.rs` guard & drop `check-fmt` from zero-`.rs` tiers:**
   - Add an invariant to `scripts/precommit-scope.py check-includes` verifying no `*.rs` path matches `allowlisted()` or `tooling_allowlisted()` (testing tracked files and synthetic fixtures).
   - Remove `./scripts/dev-tasks.sh check-fmt` from `scripts/verify-local.sh` `run_pre_commit_docs()` and `run_pre_commit_tooling()` (fixing partial-staging `check-fmt` false failures and saving `1.99 s`). Update `.github/workflows/ci.yml` `Lint (Tooling-only)` to install `dtolnay/rust-toolchain@1.98.0` without `components: rustfmt` (still providing `cargo` for `check-hexagonal-boundaries.py` `cargo metadata` and `check-explicit-simd.py` `cargo tree`).
3. **Trim non-doc checks from `check-policy.sh docs` while protecting `.agents/rules/*.md` headings:**
   - Remove the 6 verified zero-doc-input checks (`precommit-scope`, `invowkfile`, `workflow-timeouts`, `flatpak-ci-builds`, `end-user-smoke-workflow`, `gtk-axioms`) plus `python-hygiene` (safe now that no `*.py` can match `allowlisted()`) from `check-policy.sh docs`.
   - **Retain `workflow-scripts` in `docs`** alongside `thresholds`, `agent-docs --no-nested-audits`, `agent-skills`, `terminology`, `filesystem-boundary`, `accessibility-policy`, `automation-docs`, `workflow-boundaries`, `gtk-lush-policy`, and `gtk-lush-adoption-matrix`, because `scripts/check-workflow-scripts.sh:117-156` verifies every `.agents/rules/*.md` heading referenced by `.claude/workflows/*.js` (catching broken heading renames in `docs-only` commits/PRs, with `node` pre-installed on `ubuntu-latest`).
4. **Align dirty `docs-only` handling in `scripts/verify-local.sh`:**
   - Inside `docs-only)`, remove the `[[ -z "$(git status --porcelain=v1 --untracked-files=all)" ]]` guard when `-z "$change_name"` so dirty `docs-only` branches without `--change` short-circuit to `run_pre_commit_docs` (matching `tooling-only)`). When `-n "$change_name"`, invoke `./scripts/gate-trees.sh record . --change "$change_name" --gate 'invowk cmd verify pre-commit-docs' -- ./scripts/verify-local.sh pre-commit-docs` directly so `gate-trees.sh` fails closed on dirty worktrees without falling back to `run_fast`.

### D4. Bounded Read-Only Parallelism in `scripts/check-policy.sh` (Option B)

1. **Worker cap & Cargo/self-test isolation:**
   - Default `LUSHTEXT_POLICY_JOBS=4` (validated positive integer; `LUSHTEXT_POLICY_JOBS=1` runs strictly serially; never uses `nproc` per `parallel-agent-work.md`).
   - Only pure read-only static repo audits (which run `rg`/`python3`/`node` without invoking `cargo` or mutating `target/` or host cgroups) run in the bounded `J=4` worker pool inside `repo`, `repo --ci`, `scripts`, and `docs`.
   - **Strictly serialized Cargo/Blueprint group** (run serially before or after the pool so zero `cargo` metadata/tree/build invocations overlap on `target/`): `rust-ast-policy`, `hakari`, `visual-proof-policy`, `hexagonal-boundaries`, `explicit-simd`, `agent-skills` (`agent-topology.py` invokes `cargo metadata`), and `blueprint`.
   - **Strictly serialized execution** for all `self-tests` (`agent-helpers`, `temp-scope`, `responsiveness-lane`, `build-cache-helpers`, etc.) because wall-clock `sleep` assertions and `systemd-run --user` probes flake under parallel load.
2. **Deterministic logging & temp-file hygiene:**
   - Allocate one temp dir per invocation via `mktemp -d "${TMPDIR:-/tmp}/lushtext-policy-$$-XXXXXX"` with coordinator `EXIT`/`INT`/`TERM` traps removing it cleanly.
   - Write each check's stdout/stderr to `<tmpdir>/<idx>.log` and exit code to `<tmpdir>/<idx>.rc`, throttle active PIDs to `LUSHTEXT_POLICY_JOBS`, replay logs sequentially in index order, and exit non-zero if any check failed.

### D5. Rejected Alternatives

- **Reusing `.git/lushtext-precommit-check-stamp` inside `verify-local.sh` (Option C):** Rejected. Would cause `gate-trees.sh record` to write `result=pass` on a skipped gate, mask flaky failures recorded on `HEAD^{tree}`, and leak `LUSHTEXT_PRECOMMIT=1` Cargo self-test skips.
- **Removing Clippy from `.githooks/pre-commit` (Option F):** Rejected. Warm incremental Clippy is fast and already skipped in `0.05 s` by `stamp-valid`; removing it lets uncompilable Rust commits stack and leaves `invowk cmd check` / `verify fast` / `verify local` unchanged.
- **Unconditionally wrapping `.githooks/pre-commit` in `scripts/heavy.sh`:** Rejected. `with-memory-cap.sh:1865` refuses to run uncapped outside CI when `systemd-run --user` is absent, breaking non-systemd contributors and containers.
- **Moving `agent-helpers` to CI-only:** Rejected. CI containers lack a systemd user manager, causing `with-memory-cap.sh` and `heavy.sh` to skip all live cgroup/envelope probes there.

## Risks / Trade-offs

- **New repo audit forgotten inside `self-tests`:** If a future script `--self-test` embeds another repo-wide scan and sits only in `self-tests`, pure Rust diffs skip it until tooling changes → **Mitigation:** document the `repo` vs `self-tests` boundary in `.agents/rules/testing.md` and `build.md`, keep repo audits separate from script unit self-tests, and enforce zero orphan `run_one` cases in `precommit-scope.py`.
- **`Widget Shard Table` runs `run-widget-tests.sh --self-test` on Ubuntu vs. Fedora 45:** Moving `--self-test` out of matrix shards avoids N× duplication in `ci.yml` → **Mitigation:** `scripts/run-widget-tests.sh --self-test` uses standard bash/python/util-linux tools (`setsid`, `stat`, `tee`, `awk`), and Fedora/workstation runs execute it via `temp-scope` whenever `scripts/` changes.
- **Bounded parallelism load in multi-agent runs:** Fixed `LUSHTEXT_POLICY_JOBS=4` only applies to lightweight read-only audits (`rg`/Python), never Cargo or `systemd-run`.

## Measured Before / After Verification (Clean Tree)

| Check / Gate | Before (`ceba44d3`) | After (Branch) | Speedup / Notes |
|---|---:|---:|---|
| `./scripts/verify-local.sh pre-commit-docs` | `18.77 s` warm / `27.66 s` cold | **`3.15 s`** | **6.0×–8.8× faster** (`check-fmt` & 7 non-doc checks removed; deduped; `J=4`) |
| `scripts/check-policy.sh repo` (`LUSHTEXT_POLICY_JOBS=1`) | — (new split) | `43.53 s` | Option A alone saves ~`131.9 s` vs `175.44 s` baseline |
| `scripts/check-policy.sh repo` (`LUSHTEXT_POLICY_JOBS=4`) | `175.44 s` (`full`, no Clippy) | **`16.67 s`** | **10.5× faster** (`-158.77 s` per unstamped Rust commit / `check` / `verify fast` / `verify local`) |
| `scripts/check-policy.sh repo --ci` (`J=4`) | Omitted in CI `Lint` | **`5.35 s`** | Closes all 13 missing non-Cargo/non-systemd checks + 4 extracted audits |
| `scripts/check-policy.sh scripts` (`J=4`) | `169.15 s` | `148.85 s` | Retains local `agent-helpers` live `systemd-run --user` probes (`90.69 s`) |

## Quality-Floor Preservation Table

| Rule / Spec Surface | Existing Invariant | Why the Floor Holds |
|---|---|---|
| `.agents/rules/build.md` | Fast policy audits, Clippy on Rust diffs, CI parity, `tooling-pins.toml` classification | Every repo/code/doc invariant still runs on every commit (`repo`), `self-tests` fail closed on any tooling/CI/toolchain diff, `full` gains `agent-skills`, and CI `Lint` gains all 17 non-Cargo/non-systemd checks missing from dedicated steps. Fixing `build.md:167` aligns docs with `SHARED_BUILD_EXACT`. |
| `.agents/rules/testing.md` | Self-tests cover hooks/scripts, live systemd probes remain verified, temp dirs cleaned on `EXIT`/`INT`/`TERM` | `agent-helpers` stays locally blocking on all tooling/CI diffs (the only host with `systemd-run --user`), `check-policy.sh` cleans `mktemp -d` on `EXIT`/`INT`/`TERM`, and `testing.md:252` is updated alongside removing `end-user-smoke-workflow` from `policy-docs`. |
| `.agents/rules/parallel-agent-work.md` & `verification-runs.md` | `gate-trees.sh` records exact clean-tree gates without fabricating passes; memory-sized parallelism (never `nproc`) | No stamp reuse in `verify-local.sh`, no fabricated `gate-trees.log` entries, `docs-only` with `--change` uses `gate-trees.sh record` directly (failing closed if dirty), `verification-runs.md:316` reflects dropping `check-fmt` from `pre-commit-docs`, and policy parallelism is fixed at `J=4` on non-Cargo static audits only. |
