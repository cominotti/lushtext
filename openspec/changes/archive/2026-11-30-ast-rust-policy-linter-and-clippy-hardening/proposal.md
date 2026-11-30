# Proposal: AST Rust Policy Linter and Clippy Hardening

## Why
Five Python policy scripts (`check-idiomatic-state.py`, `check-domain-value-types.py`, `check-arc-safety.py`, `check-error-contracts.py`, `check-hexagonal-boundaries.py`) duplicate fragile regex/brace lexers (`2,032` lines total) that missed every major pattern found in our `main` (`fb2717f0`) audit: `type Callback = Box<dyn Fn()>;` aliases, `*Runtime` / `*Outcome` / `imp.rs` state bags, C-style `KIND_*` tagged unions, `Arc<AtomicU64>` / `*_lifetime` raw generations, un-gated `*FailureSeams`, `as_ptr() as usize` sprawl, and `crates/gtk-lush/` state machines. Meanwhile, 6 `Option<Option<T>>` sites remain, and algebraic-type safety lints (`option_option`, `large_enum_variant`, `result_large_err`, `ref_option`, `unreachable`) are not yet promoted in `[workspace.lints.clippy]`.

## Baseline
Measured on `main` (`fb2717f0`):
- **Duplicated Python Rust-regex gates**: 5 scripts totaling `2,032` lines (`check-idiomatic-state.py` 456, `check-domain-value-types.py` 333, `check-arc-safety.py` 432, `check-error-contracts.py` 373, `check-hexagonal-boundaries.py` 438) re-implementing `_scan_rust_delimiters` and `strip_cfg_test_items`; `invowk cmd check policy-scripts` (`verify pre-commit-tooling` and CI `Lint (Tooling-only)`) is explicitly zero-Cargo.
- **Unblocked Clippy lints**: `option_option` (6 `Option<Option<T>>` sites: `workspace_search.rs:226`, `palette/index/paths.rs:180,187`, `load/admission.rs:371`, `geometry/policy.rs:344`, `crates/gtk-axioms/src/probes/a102.rs:63`, plus hidden `type CssAttributes = Option<pango::AttrList>` in `row_text/imp.rs:41`; 3 `option_option` rules in `scripts/lint-advisory-policy.toml`), `large_enum_variant`, `result_large_err`, `ref_option`, and `unreachable` (`30` production `unreachable!()` sites / `46` across `--all-targets --all-features`, including `protected_fold.rs:556`) are not yet `deny` in `Cargo.toml`.
- **`Cargo.lock` dependency check**: `syn` `2.0.119` and `syn` `3.0.9` are already in `Cargo.lock` (`workspace-hack` already pulls `syn` `2` with `["extra-traits", "full", "visit-mut"]`); `gtk-lush-proof-spine` was retired (PR #154) and `gtk-axioms` lives at `crates/gtk-axioms/` (PR #150), leaving 6 crates in `crates/gtk-lush/`.

## What Changes
- **Clean all `Option<Option<T>>` sites and promote Clippy lints**:
  - Replace all 6 `Option<Option<T>>` signatures/fields (and `row_text/imp.rs`'s hidden `Option<CssAttributes>`) with explicit 3-variant enums (`CanonicalCandidate`, `CanonicalHashState`, `LanguageGuessOutcome`, `CompactSurfaceWrite`, `CssAttributesState`, `ProbeLookup`), preserving `32 B/dir` layout in `DirHashers`, and remove the 3 `option_option` entries from `scripts/lint-advisory-policy.toml`.
  - Measure exact `cargo clippy` baselines on `fb2717f0` and promote `option_option = "deny"`, `large_enum_variant = "deny"`, `result_large_err = "deny"`, `ref_option = "deny"`, and `unreachable = "deny"` (cleaning safe `unreachable!()` sites and placing narrow reasoned `#[expect(clippy::unreachable, reason = "...")]` on Kani-proved `protected_fold.rs:556` or invariant sites).
- **Add dev-only AST policy linter `crates/lushtext-lint` without breaking zero-Cargo scripts**:
  - Add `crates/lushtext-lint` (`publish = false`, zero dependency from `crates/lushtext` shipped binary, using `syn = "2"` `2.0.119` already in `Cargo.lock` with `visit-mut` or direct item walking so `workspace-hack` avoids gratuitous feature growth).
  - Run `lushtext-lint` via a dedicated `invowk cmd check rust-ast-policy` target wired into `invowk cmd check policy` (`scripts/check-policy.sh full` + `invowkfile.cue`) and CI's `Lint` job — keeping BOTH `invowk cmd check policy-docs` (`verify pre-commit-docs`) AND `invowk cmd check policy-scripts` (`verify pre-commit-tooling` / CI `Lint (Tooling-only)`) strictly zero-Cargo (`check-hexagonal-boundaries.py` retains `cargo metadata` crate-direction and 1,000-line checks; legacy Rust regex checks in the 5 Python scripts remain zero-Cargo or are retired only alongside explicit `check policy-scripts` alignment).
  - Enforce 8 new deterministic AST rules with TOML-backed ratchets (`scripts/rust-ast-policy.toml`, avoiding `check-threshold-kinds.py` collision or explicitly exempted/tracked in `docs/thresholds.md`) initialized to the post-Wave-1 baseline:
    1. Any mutable struct (`*Runtime`, `*Outcome`, `*Plan`, non-`#[template_child]` `imp.rs` fields; excluding `*Evidence`/`*Snapshot`/`*Facts` DTOs and Kani harnesses) with `>= 4` flag/`Option` fields.
    2. `imp.rs` `Box<dyn Fn...>` (`<= 2`) resolving file-local `type` aliases (`0` target after Wave 1's `info_bar` cleanup).
    3. C-style GObject tagged-union discriminants (`const KIND_*: u8/usize` or `kind: Cell<u8>`).
    4. Boundary domain value-type checks (`Arc<AtomicU64>` / `*_lifetime` generations plus unambiguous boundary unit/ID fields `*_bytes`, `*_chars`, `*_us`, `*_secs`, `*_ms`, `draft_id: String`, `snapshot_id: String` with explicit hot-loop/FFI/Kani allowlist).
    5. Test-only seams (`*_for_test`, `*FailureSeams`) forbidden outside `#[cfg(test)]` or `#[cfg(feature = "test-utils")]` (`0` target after Wave 1).
    6. Raw `as_ptr() as usize` restricted to approved identity wrappers/constructors (`LushtextEditorPage::editor_id`, `store_key`, `widget_ptr_key`).
    7. Extend idiomatic-state and sentinel checks to `crates/gtk-lush/{signals,settle,tasks,viewport,widgets,proof-harness}/src`.
    8. Ratchet `Option<bool>` and `Result<bool, _>` in `pub`/`pub(crate)` workflow/service/UI boundaries, explicitly exempting serialized D-Bus `automation/mod.rs` snapshot DTOs, read-only `*Evidence` DTOs, and GTK tri-state `accessibility.rs` helpers.

## Non-goals
- Migrating `crates/lushtext-model`, `lushtext-services`, or `lushtext-ui` boundary value types or lowering value-type / pointer-key ratchets to `0` (Change 3: `complete-domain-value-type-boundaries`).
- Refactoring the remaining `*Runtime` / `imp.rs` / `gtk-lush` state bags, tagged-union row objects, or `Option<bool>`/`Result<bool, _>` boundaries (Change 4: `eliminate-remaining-state-bags-tagged-unions-and-c-isms`).
- Rewriting the ~25 non-Rust policy scripts (`check-blueprint`, `check-flatpak-*`, `check-automation-docs`, `check-threshold-kinds`, `check-python-hygiene`, etc.) or adopting `dylint` / `semgrep`.

## User-visible impact
Zero runtime or user-visible change compared with `main`. Catches C-style state regressions, `Option<Option<T>>`, bloated enum variants, and test-code leaks deterministically before merge while preserving zero-Cargo `invowk cmd verify pre-commit-docs` and `invowk cmd verify pre-commit-tooling`.

## Capabilities

### New Capabilities
- `rust-ast-policy-linter`: The workspace provides a fast, deterministic `syn`-based Rust AST policy linter (`crates/lushtext-lint`) that enforces ratcheted state-machine, value-type, Arc-safety, error-contract, and test-seam rules inside `invowk cmd check policy` without adding Cargo builds to docs-only or tooling-only gates.

### Modified Capabilities
- `rust-linting-policy`: Promote `option_option`, `large_enum_variant`, `result_large_err`, `ref_option`, and `unreachable` to workspace-blocking Clippy lints after cleaning `Option<Option<T>>` sites.
- `idiomatic-rust-state-machines`: Expand idiomatic-state enforcement from `*State`/`*Session`/`*Progress` regexes to AST-level mutable structs (including `imp.rs`, `*Runtime`, `crates/gtk-lush/`), local `type` alias resolution, tagged-union discriminants, and exempted-DTO `pub`/`pub(crate)` `Option<bool>`/`Result<bool, _>` ratchets.
- `domain-value-types`: Expand boundary value-type checks from `editor_id`/`*_generation` regexes to AST-level `*_lifetime` / `AtomicU64` generations, boundary unit/ID suffixes, and approved `as_ptr() as usize` wrapper/constructor sites.

## Impact
- **Code & Tooling**: new `crates/lushtext-lint/`, `scripts/rust-ast-policy.toml`, root `Cargo.toml`, `workspace-hack` / `Cargo.lock` / `build-aux/cargo-sources.json` (verified via `cargo hakari` + `cargo deny`), `invowkfile.cue`, `scripts/check-policy.sh`, `.github/workflows/ci.yml`, `sonar-project.properties`, `scripts/lint-advisory-policy.toml`, `scripts/check-threshold-kinds.py` / `docs/thresholds.md`, and the 6 `Option<Option<T>>` cleanup files (`workspace_search.rs`, `palette/index/paths.rs`, `load/admission.rs`, `geometry/policy.rs`, `crates/gtk-axioms/src/probes/a102.rs`, `row_text/imp.rs`).
- **Docs**: `AGENTS.md`, `README.md`, `.agents/rules/{build,rust,testing}.md`, `docs/next/idiomatic-rust-hexagonal-programme.md`.
