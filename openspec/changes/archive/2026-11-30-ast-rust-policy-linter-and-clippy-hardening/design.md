# Design: AST Rust Policy Linter and Clippy Hardening

## Context
Five policy checks in `scripts/` inspect Rust source syntax via hand-written regexes (`2,032` lines total). Audit findings on `main` (`fb2717f0`) showed regexes miss file-local `type` aliases (`type Callback = Box<dyn Fn()>;`), non-`*State` mutable bags (`CompositionRuntime`, `imp.rs`), `Arc<AtomicU64>` generation counters, C-style `KIND_*` tagged unions, un-gated test seams, and `crates/gtk-lush/` family crates. Meanwhile `syn` `2.0.119` is already present in `Cargo.lock` (used by `workspace-hack` with `visit-mut`).

## Goals / Non-Goals
**Goals:**
- Eliminate all 6 `Option<Option<T>>` sites (plus `row_text/imp.rs`'s hidden `Option<CssAttributes>`) and promote 5 high-signal Clippy lints (`option_option`, `large_enum_variant`, `result_large_err`, `ref_option`, `unreachable`).
- Add one deterministic `syn` AST linter (`crates/lushtext-lint`) carrying self-tests and TOML-backed ratchets initialized to the post-Wave-1 baseline.
- Keep BOTH `invowk cmd check policy-docs` (`verify pre-commit-docs`) AND `invowk cmd check policy-scripts` (`verify pre-commit-tooling` / CI `Lint (Tooling-only)`) strictly zero-Cargo.

**Non-Goals:**
- Driving the newly discovered value-type, state-bag, or tagged-union ratchets to `0` in this change (Changes 3 and 4).
- Using compiler plugins (`dylint`) or non-Rust parsers (`semgrep`).
- Replacing the ~25 Python/shell scripts that audit Blueprint, Markdown, AppStream, Flatpak, or JSON files.

## Decisions

### D1. Dev-only `syn` AST linter (`crates/lushtext-lint`) over `dylint`, `semgrep`, or regex patches
- **Decision**: Add `crates/lushtext-lint` (`publish = false`, excluded from `crates/lushtext`'s dependency graph and Flatpak runtime) built with `syn = "2"` (`2.0.119`, already in `Cargo.lock`, using `visit-mut` / direct item traversal to avoid pulling extra features into `workspace-hack`) to run one deterministic AST pass across `crates/lushtext-{model,services,ui}/src` and `crates/gtk-lush/{signals,settle,tasks,viewport,widgets,proof-harness}/src`.
- **Rationale**: `syn` understands real Rust attributes (`#[cfg(test)]`, `#[cfg(kani)]`, `#[template_child]`, `#[property]`, `#[expect]`), file-local `type` aliases, and visibility qualifiers (`pub`/`pub(crate)`), eliminating regex backtracking and false negatives without adding external dependencies to `Cargo.lock` or `cargo-sources.json`.
- **Alternatives rejected**: `dylint` (couples to nightly/exact `rustc` ABI, breaking on GNOME SDK bumps); `semgrep` (external runtime); extending Python regexes (backtracking risk and 5x lexer duplication).

### D2. Clean division of labor: Clippy (HIR) vs `lushtext-lint` (AST)
- **Decision**: Use Clippy for everything requiring cross-module type resolution (`option_option`, `large_enum_variant`, `result_large_err`, `ref_option`, `unreachable`, `struct_excessive_bools`, `fn_params_excessive_bools`), and `lushtext-lint` for repository-specific structural, naming, visibility, path-bounded, and `Cell`/`RefCell` patterns that Clippy cannot express. Rule 8 (`Option<bool>` / `Result<bool, _>` in `pub`/`pub(crate)` boundaries) explicitly exempts serialized D-Bus `automation/mod.rs` snapshot DTOs, read-only `*Evidence` DTOs, and GTK tri-state `accessibility.rs` helpers.
- **Rationale**: `syn` is syntactic and does not resolve imported type aliases; pairing Clippy with `lushtext-lint` gives full coverage without duplicating `rustc`'s type checker or breaking D-Bus wire compatibility.
- **Alternatives rejected**: Re-implementing cross-crate type resolution inside `lushtext-lint`; banning `Option<bool>` on D-Bus snapshot DTOs.

### D3. Zero-Cargo preservation for `check policy-docs` AND `check policy-scripts`
- **Decision**: Wire `lushtext-lint` as a dedicated `invowk cmd check rust-ast-policy` target inside `invowkfile.cue`, `scripts/check-policy.sh full` (`invowk cmd check policy`), and `.github/workflows/ci.yml`'s `Lint` job — keeping BOTH `invowk cmd check policy-docs` (`verify pre-commit-docs`) AND `invowk cmd check policy-scripts` (`verify pre-commit-tooling` / CI `Lint (Tooling-only)`) strictly zero-Cargo. Do NOT add `crates/lushtext-lint/` to `SHARED_BUILD_PREFIXES` in `scripts/precommit-scope.py` (which only gates `gtk-lush` and `gtk-axioms` paths); `crates/lushtext-lint/**` is automatically `full` scope because it is outside `ALLOWED_DIRS`. Store `lushtext-lint` ratchets in `scripts/rust-ast-policy.toml` (and list/exempt any linter constants in `docs/thresholds.md` / `check-threshold-kinds.py`).
- **Rationale**: Preserves CI `Lint (Tooling-only)`'s `rustfmt`-only environment (`ci.yml:135-164`) and avoids falsely triggering `gtk-lush` / `gtk-axioms` lanes on linter edits.
- **Alternatives rejected**: Turning `check-idiomatic-state.py` et al. into `cargo run -p lushtext-lint` shims (would break `invowk cmd verify pre-commit-tooling` and `Lint (Tooling-only)`).

### D4. Layout-preserving 3-variant enums replacing all `Option<Option<T>>` sites
- **Decision**: Replace `Option<Option<T>>` with named 3-variant enums: `CanonicalCandidate` (`workspace_search.rs`), `CanonicalHashState` (`palette/index/paths.rs`, preserving `size_of::<CanonicalHashState>() == 16` and `32 B/dir` via `const` layout assertion), `LanguageGuessOutcome` (`load/admission.rs`), `CompactSurfaceWrite` (`geometry/policy.rs`), `CssAttributesState` (`row_text/imp.rs`), and `ProbeLookup` (`crates/gtk-axioms/src/probes/a102.rs`).
- **Rationale**: Makes the 3 distinct meanings compiler-enforced with niche-optimized layout identical to `Option<Option<T>>` and zero extra heap allocations or clones, unlocking `clippy::option_option = "deny"` and removing all 3 `option_option` entries from `scripts/lint-advisory-policy.toml`.
- **Alternatives rejected**: Flattening to `Option<T>` (conflates distinct states).

### D5. Per-wave `lushtext-lint` ratchet ownership (Wave 2 -> Wave 3 -> Wave 4)
- **Decision**: Initialize the 8 AST rule ceilings in `scripts/rust-ast-policy.toml` to post-Wave-1 baseline counts and assign explicit closure waves (while unit self-tests prove strict `0` detection on all 8 rules from day one):
  - **Strict `0` at Wave 2 launch**: Rule 2 (`imp.rs` `Box<dyn Fn>` with local alias resolution) and Rule 5 (un-gated `*_for_test` / `*FailureSeams`).
  - **Strict `0` in Wave 3 (`complete-domain-value-type-boundaries`)**: Rule 4 (boundary units/IDs/`Arc<AtomicU64>`/`*_lifetime`) and Rule 6 (non-wrapper `as_ptr() as usize`, allowing only `LushtextEditorPage::editor_id`, `store_key`, `widget_ptr_key`).
  - **Strict `0` in Wave 4 (`eliminate-remaining-state-bags-tagged-unions-and-c-isms`)**: Rule 1 (non-DTO mutable state bags), Rule 3 (`KIND_*` tagged unions), Rule 7 (`crates/gtk-lush/` state/sentinels), and Rule 8 (non-exempt `pub`/`pub(crate)` `Option<bool>`/`Result<bool, _>`).
- **Rationale**: Gives each sequential change a deterministic, non-overlapping closure target.
- **Alternatives rejected**: Setting all 8 ratchets to `0` in Wave 2 (would force unrelated Waves 3–4 refactors into the tooling PR).

## Budget Exceptions
None. `DirHashers::charge` remains `32` bytes/dir, verified by `const _: () = assert!(size_of::<CanonicalHashState>() == size_of::<Option<Option<PathHasher>>>())`.

## GTK Axiom Ledger
Relies on existing GTK4/Libadwaita adaptive shell reconciliation (`geometry/policy.rs`) and GtkSourceView search probe (`a102.rs`) axioms. Modifying `crates/gtk-axioms/src/probes/a102.rs` triggers `invowk cmd check gtk-axioms` and `invowk cmd gtk-axioms --include-slow 0`. No new toolkit assumptions introduced.

## Timing
Timing: none (zero-cost structural refactor: 3-variant enums replacing `Option<Option<T>>` with identical niche-optimized `size_of` layout and zero extra allocations/clones, plus dev-only `lushtext-lint` crate outside the shipped `lushtext` binary).
