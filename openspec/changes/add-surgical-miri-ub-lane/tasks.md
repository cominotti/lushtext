Kani: none (no proven module touched)
Timing: none (no timed path touched)
Tests: failing-first anti-false-green guard (`miri_executes_avx2_kernel_without_skipping` failing when `+avx2,+popcnt` is absent), failing-first 1-byte OOB mutant verification (`BLOCK_READ = BLOCK + 1` on 65 bytes passing `cargo test --release` and failing under Miri before reverting the mutant), and `scripts/run-miri.sh --self-test` offline guard checks.

## 1. Toolchain Pin and Surgical Miri Driver

- [ ] 1.1 Add `[rust].miri_toolchain = "nightly-2026-08-21"` in `scripts/tooling-pins.toml` reusing the existing `[rust].cranelift_toolchain` pin.
- [ ] 1.2 Write `scripts/run-miri.sh` with `--scope all|simd|model|services`, `--borrows stacked|tree|both`, `--target-dir DIR`, `--toolchain TC`, and `--self-test` (keeping default strict Miri isolation on `simd`/`model`, and passing `-Zmiri-disable-isolation` with explicit `--skip` filters for FFI/OS-syscall/scale tests on `services`).
- [ ] 1.3 Enforce fail-closed `miri` + `rust-src` component verification, `RUSTC_WRAPPER`/`CARGO_BUILD_RUSTC_WRAPPER` clearing, isolated `CARGO_TARGET_DIR` (default `target/miri`), `scripts/with-memory-cap.sh --preflight`, `scripts/with-temp-scope.sh`, and `scripts/with-memory-cap.sh` (default `MIRI_MEMORY_MAX=12G`, compatible with `scripts/heavy.sh --envelope 12G -- ...`).
- [ ] 1.4 Verify `scripts/run-miri.sh --self-test` fails first on missing mocks/guards and passes cleanly once implemented (`shellcheck` clean).

## 2. Anti-False-Green SIMD Guard and Failing-First Mutant Verification

- [ ] 2.1 Add `#[cfg(miri)] #[test] fn miri_executes_avx2_kernel_without_skipping()` in `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` asserting `count("\u{00A0}".as_bytes()) == Some((1, 0))` and seam cases (`65`, `66`, `130` bytes), where the `65`-byte case places a candidate lead byte (`\u{00A0}` / `0xC2 0xA0` or `\u{FEFF}` / `0xEF 0xBB 0xBF`) inside the first 64 bytes (and spanning bytes `63..65`) so `health_avx2::count_blocks` enters `hit_masks` and executes the `+2` `_mm256_loadu_si256` loads.
- [ ] 2.2 Confirm failing-first anti-false-green behavior: running `cargo +nightly-2026-08-21 miri test` on `miri_executes_avx2_kernel_without_skipping` without `-C target-feature=+avx2,+popcnt` fails immediately instead of silently skipping.
- [ ] 2.3 Confirm failing-first mutant detection in a scratch edit (reverted before committing): temporarily mutate `BLOCK_READ` to `BLOCK + 1` in `health_avx2.rs`, observe `cargo test --release` passes silently on the 65-byte seam while Miri enters `hit_masks` and traps the 1-byte out-of-bounds `+2` `_mm256_loadu_si256` read, then revert the mutant.
- [ ] 2.4 Run `scripts/run-miri.sh --scope simd --borrows both`, `--scope model --borrows both`, and `--scope services --borrows both` (verifying `-Zmiri-disable-isolation` and FFI/OS-syscall/scale `--skip` exclusions on `services`) and verify all selected scopes pass under both Stacked and Tree Borrows.

## 3. Invowk Formal Taxonomy, Policy Wiring, and CI Workflow

- [ ] 3.1 Teach `scripts/formal-evaluation.sh` to accept `--target <name>` and `INVOWK_FLAG_TARGET` / `FORMAL_EVAL_TARGET` (defaulting to `t1` only when invoked from Invowk via `INVOWK_CMD_NAME`, while bare `./scripts/formal-evaluation.sh` with no args/env still prints usage and exits `64`), and retire the redundant `formal-eval` mode from `scripts/mutants-bench-fuzz.sh`.
- [ ] 3.2 Update `invowkfile.cue`: add `MIRI_SCOPE`, `MIRI_BORROWS`, `MIRI_TARGET_DIR`, `MIRI_TOOLCHAIN`, and `MIRI_MEMORY_MAX` to `_env_allow_base`; add `formal miri` (`--scope`, `--borrows`, `--target-dir`, `--toolchain`, `depends_on` `rustup` and `cargo`), add `formal eval` and update `kani formal-eval` to both invoke `./scripts/formal-evaluation.sh` directly, and add `{name: "miri-lane", ...}` in `_policy_only_checks` (164 commands total).
- [ ] 3.3 Wire `miri-lane` (`run_shellcheck scripts/run-miri.sh` + `./scripts/run-miri.sh --self-test`) into `run_one`, `full)`, and `scripts)` in `scripts/check-policy.sh`, add both `scripts/formal-evaluation.sh` and `scripts/run-miri.sh` to `scripts/check-policy.sh`'s `invowkfile)` `run_shellcheck` list, and register `"scripts/run-miri.sh"` in `TOOLING_ONLY_SCRIPT_EXACT` in `scripts/precommit-scope.py`.
- [ ] 3.4 Add `.github/workflows/miri.yml` with `timeout-minutes: 30`, weekly `schedule`, `workflow_dispatch`, and path-filtered `pull_request`/`push` (`main`), reading `[rust].miri_toolchain` from `scripts/tooling-pins.toml` and running `invowk cmd formal miri`.

## 4. Documentation, Gates, and Signed Delivery

- [ ] 4.1 Update `.agents/rules/build.md`, `.agents/rules/testing.md`, `.agents/rules/verification-runs.md` (recording `invowk cmd formal miri` under `heavy.sh --envelope 12G` / `MIRI_MEMORY_MAX` in the `--envelope` lane table), `README.md`, and `docs/next/formal-verification.md` per `.agents/rules/documentation.md` (documenting `invowk cmd formal miri`, `invowk cmd formal eval`, `invowk cmd check miri-lane`, `[rust].miri_toolchain`, and `.github/workflows/miri.yml`, keeping Kani as the single formal tool).
- [ ] 4.2 Run local gates on the final tree: `invowk cmd check fmt`, `invowk cmd check invowkfile`, `invowk cmd check workflow-timeouts`, `invowk cmd check explicit-simd`, `invowk cmd check agent-docs`, `invowk cmd check policy`, and `scripts/heavy.sh --envelope 12G -- invowk cmd formal miri --scope all --borrows both` (or `invowk cmd formal miri --scope all --borrows both` directly outside `heavy.sh`), and commit with `git commit -S`.
- [ ] 4.3 Complete independent review, sync deltas into `openspec/specs/invowk-task-runner/spec.md` and `openspec/specs/surgical-miri-ub-lane/spec.md`, archive the change, run final `invowk cmd verify local` on the post-archive tree, and push once `pre-push` gates pass.
