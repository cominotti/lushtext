## Context

LushText keeps `unsafe` code tightly constrained: `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` is the sole explicit-SIMD kernel allowlist entry in `.agents/rules/rust.md`, while `lushtext-model` and `lushtext-services` contain pure domain logic and GTK-free services. Existing Kani harnesses prove bounded pure decision cores (`openspec/specs/formal-verification-kani/spec.md`), and property/fuzz tests compare SIMD and scalar outputs, but none of those check dynamic pointer-aliasing or 1-byte out-of-bounds loads under an undefined-behavior interpreter: a temporary 1-byte OOB mutant (`BLOCK_READ = BLOCK + 1`) on 65 bytes passed `cargo test --release` silently while Miri caught it immediately.

**Kani:** none (no proven module touched).
**Axioms:** none (no GTK or toolkit contract touched).
**Timing:** none (no timed path touched). The only Rust change is a `#[cfg(miri)]` test in `health_avx2.rs`, which is never compiled into production or timed builds; all other edits are tooling, Invowk configuration, CI, and documentation.
**Budget exceptions:** none.

## Goals / Non-Goals

**Goals:**
- Catch dynamic undefined behavior (OOB pointer arithmetic/loads, uninitialized reads, Stacked/Tree Borrows aliasing violations) in `health_avx2.rs` and pure `lushtext-model` / `lushtext-services` units.
- Guarantee fail-closed execution: Miri never silently skips the AVX2 kernel or runs without required `miri` / `rust-src` components.
- Integrate cleanly with LushText's Invowk `formal` taxonomy, `with-memory-cap.sh`, `with-temp-scope.sh`, `check-policy.sh`, `precommit-scope.py`, and 30-minute CI timeout cap without introducing a second nightly toolchain.

**Non-Goals:**
- Running FFI or GTK4/Libadwaita/GtkSourceView code (`lushtext-ui`, `lushtext`, `crates/gtk-lush/*`) under Miri.
- Replacing Kani (`formal-verification-kani/spec.md` remains unchanged).
- Executing the $2^{24}$-triple exhaustive test (`kernel_equals_memchr_for_every_triple_at_every_seam`) under Miri.
- Adding a second nightly toolchain pin alongside `nightly-2026-08-21`.

## Decisions

### D1: Reuse `[rust].cranelift_toolchain` (`nightly-2026-08-21`) as `[rust].miri_toolchain`
- **Decision:** Add `[rust].miri_toolchain = "nightly-2026-08-21"` in `scripts/tooling-pins.toml`, matching `[rust].cranelift_toolchain`.
- **Rationale:** Both `scripts/run-miri.sh` and `.github/workflows/miri.yml` read the single pin from `scripts/tooling-pins.toml`, avoiding duplicate nightly downloads and cache bloat locally and in CI. The workspace compiles cleanly under `nightly-2026-08-21` Miri (PoC baseline `1.88s` on `health_avx2.rs`).
- **Alternatives rejected:**
  - *Reuse `[gtk_lush].public_api_toolchain` (`nightly-2026-06-01`):* rejected because `Option::map_or_default` fails to compile with `E0658` on `nightly-2026-06-01`.
  - *Pin a newer separate nightly:* rejected because maintaining two distinct moving nightlies doubles local toolchain storage and CI cache churn with no gain.

### D2: Surgical `--scope` partitioning (`all | simd | model | services`)
- **Decision:** `scripts/run-miri.sh` accepts `--scope all|simd|model|services` (default `all` or configurable via `MIRI_SCOPE`):
  - `simd`: runs `lushtext-services` `--lib` `editor_io::text_scans::health_avx2::tests` excluding `kernel_equals_memchr_for_every_triple_at_every_seam`, with `RUSTFLAGS="-C target-feature=+avx2,+popcnt"` and default strict Miri isolation enabled.
  - `model`: runs `lushtext-model` `--lib` under default strict Miri isolation.
  - `services`: runs pure GTK-free unit tests in `lushtext-services` `--lib` with `-Zmiri-disable-isolation` in `MIRIFLAGS` (so pure-Rust `tempfile`/`std::fs`/clock unit tests execute without hitting Miri's host-I/O isolation abort) combined with explicit `--skip` filters for tests that touch unsupported OS/FFI syscalls or multi-threaded host paths (such as `notify`/`inotify` watchers, `rustix` low-level syscalls/xattrs, and scale tests).
  - `all`: runs `simd`, `model`, and `services` sequentially.
- **Rationale:** Isolates Miri to pure Rust and explicit-SIMD targets that complete well within the 30-minute CI budget, keeps strict Miri isolation active on `simd` and `model`, permits host-tempdir service unit tests under `-Zmiri-disable-isolation` where needed, and keeps `lushtext-ui` / `lushtext` GTK C FFI out of Miri.
- **Alternatives rejected:**
  - *Workspace-wide `cargo miri test`:* rejected because GTK/GLib/Adwaita FFI fails immediately under Miri.
  - *Enabling `-Zmiri-disable-isolation` globally across `simd` and `model`:* rejected because pure `model` and `simd` tests need zero host I/O and benefit from strict isolation.
  - *Keeping strict isolation on `--scope services`:* rejected because `lushtext-services` unit tests rely heavily on `tempfile::TempDir` and `std::fs` fixtures that Miri's default isolation aborts on.
  - *Including `kernel_equals_memchr_for_every_triple_at_every_seam` in `simd`:* rejected because interpreting $3 \times 2^{24}$ buffered passes in Miri exceeds the 30-minute cap while adding no UB coverage beyond the seam boundary cases already tested.

### D3: Anti-false-green guard in `health_avx2.rs`
- **Decision:** Add `#[cfg(miri)] #[test] fn miri_executes_avx2_kernel_without_skipping()` in `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` asserting `count("\u{00A0}".as_bytes()) == Some((1, 0))` plus seam-boundary cases (`65`, `66`, `130` bytes) covering the `BLOCK_READ = 66` boundary. The `65`-byte seam case places a candidate lead byte (`\u{00A0}` / `0xC2 0xA0` or `\u{FEFF}` / `0xEF 0xBB 0xBF`) inside the first 64 bytes (and spanning bytes `63..65`) so `health_avx2::count_blocks` satisfies `leads(low) | leads(high) != 0`, enters `hit_masks`, and executes the `+2` `_mm256_loadu_si256` loads.
- **Rationale:** Without `RUSTFLAGS="-C target-feature=+avx2,+popcnt"`, Miri reports `is_x86_feature_detected!("avx2") == false` and existing tests skip silently (`if count(&[]).is_none() { return; }`). Furthermore, an all-ASCII 65-byte input skips `hit_masks` without executing the `+2` `_mm256_loadu_si256` loads, leaving a `BLOCK_READ = BLOCK + 1` off-by-one mutant undetected even under Miri. Placing a candidate lead byte inside `0..64` (spanning `63..65`) guarantees `hit_masks` executes and traps the 1-byte OOB read, while passing `RUSTFLAGS` dynamically inside `scripts/run-miri.sh` keeps `invowk cmd check explicit-simd` green and the shipped binary baseline x86-64.
- **Alternatives rejected:**
  - *Relying solely on `kernel_counts_typographic_and_seam_texts`:* rejected due to silent false-green skipping when `+avx2,+popcnt` is omitted.
  - *Testing a 65-byte all-ASCII buffer without a candidate lead inside `0..64`:* rejected because `count_blocks` skips `hit_masks` and never executes the `+2` `_mm256_loadu_si256` loads.
  - *Setting `target-feature` in `.cargo/config.toml`:* rejected because `scripts/check-explicit-simd.py` forbids build-time CPU flags in workspace config.

### D4: Stacked and Tree Borrows (`--borrows stacked|tree|both`)
- **Decision:** `scripts/run-miri.sh` accepts `--borrows stacked|tree|both`, running default Stacked Borrows for `stacked`, setting `-Zmiri-tree-borrows` in `MIRIFLAGS` for `tree`, and running both sequentially for `both`.
- **Rationale:** Stacked Borrows and Tree Borrows catch complementary raw-pointer provenance and aliasing violations in `unsafe` SIMD and pointer-manipulating code.
- **Alternatives rejected:**
  - *Stacked Borrows only:* rejected because Tree Borrows covers complementary deferred-protector and two-phase borrowing semantics.
  - *Tree Borrows only:* rejected because Stacked Borrows is Miri's default model and enforces stricter retag checks on raw-pointer arithmetic in `health_avx2.rs`.

### D5: Driver isolation, resource caps, `--envelope`, and offline `--self-test`
- **Decision:** `scripts/run-miri.sh`:
  - Checks `rustup component list --installed --toolchain "$toolchain"` fail-closed for both `miri` and `rust-src` before invoking Cargo.
  - Unsets `RUSTC_WRAPPER` and `CARGO_BUILD_RUSTC_WRAPPER` (matching Cranelift in `scripts/dev-tasks.sh`).
  - Isolates `CARGO_TARGET_DIR` (default `target/miri`, override via `--target-dir` or `MIRI_TARGET_DIR`).
  - Calls `scripts/with-memory-cap.sh --preflight`, wraps execution in `scripts/with-temp-scope.sh` and `scripts/with-memory-cap.sh` (default `MIRI_MEMORY_MAX=12G`).
  - Because `scripts/run-miri.sh` admits its own `with-memory-cap.sh` scope, running it inside bare `scripts/heavy.sh -- ...` fails with exit `2` (`.agents/rules/verification-runs.md`); wrapped invocations MUST use `scripts/heavy.sh --envelope 12G -- invowk cmd formal miri ...` (or run `invowk cmd formal miri ...` directly outside `heavy.sh`), documented in `.agents/rules/verification-runs.md`.
  - Provides `--self-test` verifying argument validation, toolchain pin parsing, `RUSTC_WRAPPER` clearing, and missing-component fail-closed behavior offline (without requiring `miri` to be installed on every machine running `check policy`).
- **Rationale:** Prevents `sccache` interference, target-dir pollution, `/tmp` leaks, and uncapped OOM kills on shared workstations while preserving `--envelope` compatibility and offline testability in `check-policy.sh`.
- **Alternatives rejected:**
  - *Inheriting `RUSTC_WRAPPER` / `sccache` or the shared `target/` directory:* rejected because `sccache` does not isolate Miri artifacts cleanly and shared `target/` causes incremental cache churn.
  - *Omitting `with-memory-cap.sh` inside `scripts/run-miri.sh` to run inside bare `heavy.sh --`:* rejected because direct `invowk cmd formal miri` and CI invocations must enforce the memory cap themselves, matching `test`, `mutants`, and `kani` under `--envelope`.

### D6: Cohesive `invowkfile.cue` formal taxonomy and policy wiring with zero duplication
- **Decision:**
  - Add `formal miri` (`category: "formal"`, flags `--scope`, `--borrows`, `--target-dir`, `--toolchain`, `depends_on.tools` `["rustup", "cargo"]`) -> `./scripts/run-miri.sh`.
  - Teach `scripts/formal-evaluation.sh` to accept `--target <name>` and `INVOWK_FLAG_TARGET` / `FORMAL_EVAL_TARGET` (defaulting to `t1` only when invoked from Invowk via `INVOWK_CMD_NAME`, while bare `./scripts/formal-evaluation.sh` with no args/env still prints usage and exits `64`).
  - Add `formal eval` (`category: "formal"`, flag `--target`) and update `kani formal-eval` in `invowkfile.cue` so BOTH route directly to `./scripts/formal-evaluation.sh`, retiring the redundant `formal-eval` mode (and its `--target` / `eval_target` forwarding) from `scripts/mutants-bench-fuzz.sh`.
  - Add `MIRI_SCOPE`, `MIRI_BORROWS`, `MIRI_TARGET_DIR`, `MIRI_TOOLCHAIN`, `MIRI_MEMORY_MAX` to `_env_allow_base`.
  - Add `{name: "miri-lane", ...}` to `_policy_only_checks` (`invowkfile.cue`), add `miri-lane` (`run_shellcheck scripts/run-miri.sh` + `./scripts/run-miri.sh --self-test`) to `run_one`, `full)`, and `scripts)` in `scripts/check-policy.sh`, add BOTH `scripts/formal-evaluation.sh` and `scripts/run-miri.sh` to `scripts/check-policy.sh`'s `invowkfile)` `run_shellcheck` list, and register `"scripts/run-miri.sh"` in `TOOLING_ONLY_SCRIPT_EXACT` in `scripts/precommit-scope.py`.
- **Rationale:** Satisfies `scripts/precommit-scope.py check-includes` (`full)` and `scripts)` suite parity and `TOOLING_ONLY_SCRIPT_EXACT` coverage), eliminates the redundant `formal-eval` wrapper in `mutants-bench-fuzz.sh`, brings `scripts/formal-evaluation.sh` under `check invowkfile` `shellcheck`, and moves `invowkfile.cue` cleanly from 161 to 164 commands passing `invowk validate` and `invowk audit --severity low`.
- **Alternatives rejected:**
  - *Keeping `formal-eval` inside `scripts/mutants-bench-fuzz.sh` as a trampoline:* rejected because routing both `formal eval` and `kani formal-eval` directly to `scripts/formal-evaluation.sh` removes redundant flag parsing and shell glue.
  - *Defaulting bare `./scripts/formal-evaluation.sh` (with no args/env) to `t1`:* rejected because direct script callers rely on bare invocation printing usage and exiting `64`.

### D7: Bounded `.github/workflows/miri.yml`
- **Decision:** Add `.github/workflows/miri.yml` with `timeout-minutes: 30`, weekly `schedule`, `workflow_dispatch`, and path-filtered `pull_request` / `push` (`main`) events (`crates/lushtext-model/**`, `crates/lushtext-services/**`, `scripts/run-miri.sh`, `scripts/tooling-pins.toml`, `.github/workflows/miri.yml`, `invowkfile.cue`, `Cargo.toml`, `Cargo.lock`). The job installs `invowk` via `./.github/actions/setup-tooling`, installs `[rust].miri_toolchain` with `miri` and `rust-src` components from `scripts/tooling-pins.toml`, and runs `invowk cmd formal miri`.
- **Rationale:** Keeps PR latency bounded to relevant crates/tooling while guaranteeing weekly full coverage within the 30-minute timeout budget enforced by `invowk cmd check workflow-timeouts`.
- **Alternatives rejected:**
  - *Running Miri unconditionally on every PR regardless of paths:* rejected to avoid unnecessary CI wait on GTK UI and documentation-only changes.
  - *Embedding Miri into `.github/workflows/kani.yml` or `ci.yml`:* rejected because a dedicated workflow isolates the `30`-minute timeout, weekly schedule, and nightly component setup cleanly.

## Risks / Trade-offs

- **Nightly component availability (`miri` + `rust-src` on `nightly-2026-08-21`):** Both components exist for `nightly-2026-08-21` (verified by the 1.88s PoC). If a future `cranelift_toolchain` bump lacks `miri`, `scripts/run-miri.sh` fails closed immediately with explicit remediation rather than producing a silent pass.
- **`lushtext-services` test runtime under Miri:** Some service unit tests perform filesystem or multi-threaded work that runs slowly under Miri's interpreter. Scoping `--scope services` to pure/fast unit tests (with explicit documented exclusions if needed) keeps the workflow safely under `timeout-minutes: 30`.
