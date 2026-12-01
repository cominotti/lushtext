# surgical-miri-ub-lane Specification

## Purpose
Provide a surgical, fail-closed Miri undefined-behavior verification lane covering the unsafe AVX2 file-health kernel (with an anti-false-green guard) and pure GTK-free model/services unit scopes under Stacked and Tree Borrows.

## ADDED Requirements

### Requirement: Surgical Miri driver executes bounded scopes fail-closed
`scripts/run-miri.sh` SHALL default to `[rust].miri_toolchain` (`nightly-2026-08-21`) in `scripts/tooling-pins.toml`, verify `miri` and `rust-src` components fail-closed, unset `RUSTC_WRAPPER` and `CARGO_BUILD_RUSTC_WRAPPER`, isolate `CARGO_TARGET_DIR` (default `target/miri`), wrap runs in `scripts/with-memory-cap.sh` and `scripts/with-temp-scope.sh`, and support `--scope all|simd|model|services`, `--borrows stacked|tree|both`, `--target-dir`, `--toolchain`, and `--self-test`.

#### Scenario: Missing miri or rust-src component fails closed
- **WHEN** `scripts/run-miri.sh` runs against a toolchain missing `miri` or `rust-src`
- **THEN** it exits non-zero before invoking `cargo miri` and prints the exact `rustup component add miri rust-src --toolchain <tc>` remediation command

#### Scenario: Pure model and services scopes exclude GTK and FFI
- **WHEN** `scripts/run-miri.sh` runs `--scope model` or `--scope services`
- **THEN** `--scope model` runs `lushtext-model --lib` under strict Miri isolation and `--scope services` runs GTK-free `lushtext-services --lib` tests with `-Zmiri-disable-isolation` and explicit FFI/OS-syscall/scale `--skip` filters, keeping `lushtext-ui` and `lushtext` out of Miri scope

#### Scenario: Driver isolates target directory, wrappers, temp scope, and memory cap
- **WHEN** `scripts/run-miri.sh` executes any verification scope
- **THEN** it runs `scripts/with-memory-cap.sh --preflight`, wraps execution in `scripts/with-temp-scope.sh` and `scripts/with-memory-cap.sh`, unsets `RUSTC_WRAPPER` and `CARGO_BUILD_RUSTC_WRAPPER`, and targets `target/miri` or `--target-dir`

### Requirement: AVX2 file-health kernel enforces an anti-false-green Miri guard
`crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` SHALL add `#[cfg(miri)]` `miri_executes_avx2_kernel_without_skipping` asserting `count("\u{00A0}".as_bytes()) == Some((1, 0))` and seam cases (`65`, `66`, `130` bytes) placing a candidate lead (`\u{00A0}` or `\u{FEFF}`) inside the first 64 bytes spanning `63..65` to enter `hit_masks`, while `simd` passes `RUSTFLAGS="-C target-feature=+avx2,+popcnt"` and skips the `2^24` test.

#### Scenario: Missing AVX2 target feature fails instead of silently skipping
- **WHEN** `cargo miri test` executes `health_avx2::tests::miri_executes_avx2_kernel_without_skipping` without `-C target-feature=+avx2,+popcnt`
- **THEN** `count("\u{00A0}".as_bytes())` returns `None` and the assertion fails immediately instead of passing a silent skip

#### Scenario: SIMD scope exercises kernel seams and catches off-by-one OOB loads
- **WHEN** `scripts/run-miri.sh --scope simd` runs with `RUSTFLAGS="-C target-feature=+avx2,+popcnt"`
- **THEN** `miri_executes_avx2_kernel_without_skipping` (with its 65-byte seam placing a candidate lead byte `\u{00A0}` / `0xC2 0xA0` or `\u{FEFF}` / `0xEF 0xBB 0xBF` inside the first 64 bytes spanning bytes `63..65` so `health_avx2::count_blocks` enters `hit_masks` and executes the `+2` `_mm256_loadu_si256` loads) and `kernel_counts_typographic_and_seam_texts` pass, the `2^24`-triple test is skipped, and `BLOCK_READ = BLOCK + 1` on 65 bytes is trapped immediately

### Requirement: Miri lane verifies both Stacked Borrows and Tree Borrows
`scripts/run-miri.sh` SHALL support `--borrows stacked|tree|both`, running Stacked Borrows by default for `stacked`, passing `-Zmiri-tree-borrows` in `MIRIFLAGS` for `tree`, and executing both models sequentially when `--borrows both` is selected.

#### Scenario: Stacked and Tree Borrows execute cleanly on supported scopes
- **WHEN** `invowk cmd formal miri --scope simd --borrows both` or `--scope all --borrows both` executes
- **THEN** each selected scope runs once under Stacked Borrows and once with `-Zmiri-tree-borrows`, failing if either aliasing model detects undefined behavior

### Requirement: Bounded Miri CI workflow and local policy check guard regressions
`.github/workflows/miri.yml` SHALL declare `timeout-minutes: 30`, run weekly `schedule`, `workflow_dispatch`, and path-filtered `pull_request` and `push` (`main`) events using `scripts/tooling-pins.toml` and `invowk cmd formal miri`, while `scripts/check-policy.sh` SHALL run `miri-lane` (`shellcheck` plus `scripts/run-miri.sh --self-test`) in both `full` and `scripts` suites with `scripts/run-miri.sh` in `TOOLING_ONLY_SCRIPT_EXACT`.

#### Scenario: Path-filtered and scheduled CI workflow stays within 30-minute timeout
- **WHEN** `.github/workflows/miri.yml` triggers on weekly `schedule`, `workflow_dispatch`, or a `pull_request`/`push` to `main` matching `lushtext-model`, `lushtext-services`, or Miri tooling paths
- **THEN** `invowk cmd check workflow-timeouts` confirms `timeout-minutes: 30` and the workflow runs `invowk cmd formal miri` with `[rust].miri_toolchain`

#### Scenario: Policy self-test and pre-commit scope cover scripts/run-miri.sh
- **WHEN** `invowk cmd check miri-lane`, `invowk cmd check policy`, `invowk cmd check policy-scripts`, or `scripts/precommit-scope.py check-includes` runs
- **THEN** `scripts/check-policy.sh` runs `shellcheck` and `scripts/run-miri.sh --self-test` in both `full` and `scripts` suites, and `scripts/precommit-scope.py` classifies `scripts/run-miri.sh` in `TOOLING_ONLY_SCRIPT_EXACT`
