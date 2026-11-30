## Why

LushText verifies pure invariants with Kani and tests scalar/SIMD equivalence with property and fuzz tests, yet dynamic undefined behavior (aliasing violations under Stacked/Tree Borrows and off-by-one raw pointer loads) in `unsafe` SIMD code and pure Rust crates is not checked by a runtime UB interpreter:

1. **Measured PoC baseline:** Running `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` under Miri (`nightly-2026-08-21` with `RUSTFLAGS="-C target-feature=+avx2,+popcnt"`) executes `kernel_is_selected_on_every_cpu_with_avx2_and_popcnt` and `kernel_counts_typographic_and_seam_texts` in **1.88s**.
2. **Silent false-green hazard:** Under default Miri flags (without `-C target-feature=+avx2,+popcnt`), runtime CPU detection reports AVX2/POPCNT unavailable (`health_avx2::count` returns `None`), causing `kernel_counts_typographic_and_seam_texts` to print `skipped` and pass `0` kernel assertions silently.
3. **Real UB detection gap:** A 1-byte out-of-bounds mutant (`BLOCK_READ = BLOCK + 1` instead of `BLOCK + 2`) on a 65-byte input passed `cargo test --release` silently without faulting, whereas Miri immediately trapped the out-of-bounds `_mm256_loadu_si256` read.
4. **Cohesive formal taxonomy:** Reusing the already-pinned `nightly-2026-08-21` (`[rust].cranelift_toolchain`) avoids downloading or drifting a second nightly toolchain, while adding `formal miri`, `formal eval` (sharing `scripts/formal-evaluation.sh` with `kani formal-eval`), and `check miri-lane` aligns Invowk's `formal` category cleanly.

## What Changes

- **Toolchain pin reuse (`scripts/tooling-pins.toml`):** Add `[rust].miri_toolchain = "nightly-2026-08-21"`, reusing the already-pinned Cranelift nightly rather than introducing a second nightly pin.
- **Dedicated Miri driver (`scripts/run-miri.sh`):** Add a `shellcheck`-clean driver supporting `--scope all|simd|model|services`, `--borrows stacked|tree|both`, `--target-dir DIR`, `--toolchain TC`, and `--self-test`. The driver validates `miri` and `rust-src` components fail-closed, unsets `RUSTC_WRAPPER` and `CARGO_BUILD_RUSTC_WRAPPER`, isolates `CARGO_TARGET_DIR` (default `target/miri`), and enforces `scripts/with-memory-cap.sh --preflight`, `scripts/with-temp-scope.sh`, and `scripts/with-memory-cap.sh`.
- **Anti-false-green SIMD guard (`crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs`):** Add `#[cfg(miri)] #[test] fn miri_executes_avx2_kernel_without_skipping()` asserting `count("\u{00A0}".as_bytes()) == Some((1, 0))` and seam-boundary cases (`65`, `66`, `130` bytes) where the `65`-byte case places a candidate lead byte (`\u{00A0}` / `0xC2 0xA0` or `\u{FEFF}` / `0xEF 0xBB 0xBF`) inside the first 64 bytes (and spanning bytes `63..65`) so `health_avx2::count_blocks` enters `hit_masks` and executes the `+2` `_mm256_loadu_si256` loads, failing immediately if run without `-C target-feature=+avx2,+popcnt` instead of silently skipping.
- **Cohesive `invowkfile.cue` formal taxonomy and policy wiring:**
  - Add `formal miri` (`--scope`, `--borrows`, `--target-dir`, `--toolchain`) with `depends_on` (`rustup`, `cargo`) invoking `./scripts/run-miri.sh`.
  - Add `formal eval` (`--target`) and update `kani formal-eval` to both route directly to `./scripts/formal-evaluation.sh`, retiring the redundant `formal-eval` mode from `scripts/mutants-bench-fuzz.sh` while teaching `scripts/formal-evaluation.sh` to accept `--target <name>` and `INVOWK_FLAG_TARGET` / `FORMAL_EVAL_TARGET` (defaulting to `t1` only when invoked from Invowk via `INVOWK_CMD_NAME`, while bare `./scripts/formal-evaluation.sh` with no args/env still prints usage and exits `64`).
  - Add `check miri-lane` via `_policy_only_checks`, wired into `scripts/check-policy.sh` (`shellcheck` + `scripts/run-miri.sh --self-test`) in both `full` and `scripts` suites, add `scripts/formal-evaluation.sh` and `scripts/run-miri.sh` to `scripts/check-policy.sh`'s `invowkfile)` `run_shellcheck` list, and register `scripts/run-miri.sh` in `TOOLING_ONLY_SCRIPT_EXACT` in `scripts/precommit-scope.py`.
  - Allow Miri override variables (`MIRI_SCOPE`, `MIRI_BORROWS`, `MIRI_TARGET_DIR`, `MIRI_TOOLCHAIN`, `MIRI_MEMORY_MAX`) in `_env_allow_base`.
- **CI workflow (`.github/workflows/miri.yml`):** Add a `timeout-minutes: 30` workflow triggered on weekly `schedule`, `workflow_dispatch`, and path-filtered `pull_request` / `push` to `main`, bootstrapping `invowk` and `[rust].miri_toolchain` from `scripts/tooling-pins.toml` and running `invowk cmd formal miri`.
- **Documentation:** Update `.agents/rules/build.md`, `.agents/rules/testing.md`, `.agents/rules/verification-runs.md` (recording `heavy.sh --envelope 12G` for `invowk cmd formal miri`), `README.md`, and `docs/next/formal-verification.md` per `.agents/rules/documentation.md`.

### Non-goals

- **No FFI or GTK execution under Miri:** `lushtext-ui`, `lushtext`, and `crates/gtk-lush/*` link GTK4/Libadwaita/GtkSourceView C libraries and remain outside Miri scope.
- **No replacement of Kani:** Kani remains LushText's single maintained formal verification tool (`openspec/specs/formal-verification-kani/spec.md` is unchanged); Miri serves strictly as a dynamic undefined-behavior interpreter for `unsafe` SIMD and pure Rust units.
- **No exhaustive $2^{24}$ triple brute-force under Miri:** `kernel_equals_memchr_for_every_triple_at_every_seam` stays excluded from Miri's `simd` test filter so Miri runs remain fast and fit within the 30-minute CI budget.
- **No second nightly toolchain pin:** Do not introduce another nightly version alongside `nightly-2026-08-21`.

### Gate effect

- Additive only: `check miri-lane` extends `scripts/check-policy.sh` (`full` and `scripts` suites) and `.github/workflows/miri.yml` adds a surgical UB lane without narrowing, removing, or weakening any existing gate.

## Capabilities

### New Capabilities
- `surgical-miri-ub-lane`: Provide a surgical, fail-closed Miri undefined-behavior verification lane covering the unsafe AVX2 file-health kernel (with an anti-false-green guard) and pure GTK-free model/services unit scopes under Stacked and Tree Borrows.

### Modified Capabilities
- `invowk-task-runner`: Add `formal miri`, `formal eval` (sharing `scripts/formal-evaluation.sh`), and `check miri-lane` (increasing total tasks from 161 to 164), extend `_env_allow_base` with Miri environment overrides, and add `[rust].miri_toolchain = "nightly-2026-08-21"` in `scripts/tooling-pins.toml`.

## Impact

- **User-visible impact:** None (zero loss compared with `main`; developer/CI tooling and `#[cfg(miri)]` test guard only, with no change to shipped editor behavior or dependencies).
- **Files touched (planned):** `scripts/tooling-pins.toml`, `scripts/run-miri.sh`, `scripts/formal-evaluation.sh`, `scripts/mutants-bench-fuzz.sh`, `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs`, `invowkfile.cue`, `scripts/check-policy.sh`, `scripts/precommit-scope.py`, `.github/workflows/miri.yml`, `.agents/rules/build.md`, `.agents/rules/testing.md`, `.agents/rules/verification-runs.md`, `README.md`, `docs/next/formal-verification.md`, `openspec/specs/invowk-task-runner/spec.md`, `openspec/specs/surgical-miri-ub-lane/spec.md`.
