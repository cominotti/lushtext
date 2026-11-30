# rust-ast-policy-linter Specification

## Purpose

Enforce deterministic AST-based Rust structural and idiom policies across LushText workspace crates via `crates/lushtext-lint` without entering shipped builds or zero-Cargo gates.

## Requirements

### Requirement: AST Rust policy linter enforces structural rules deterministically
The workspace SHALL provide a dev-only `crates/lushtext-lint` crate (`publish = false`, absent from `crates/lushtext`'s runtime graph) using `syn` to audit production Rust sources via `invowk cmd check rust-ast-policy` inside `invowk cmd check policy`, keeping `policy-docs` and `policy-scripts` zero-Cargo.

#### Scenario: Linter pass stays decoupled from shipped binary, docs-only, and tooling-only gates
- **WHEN** `crates/lushtext` builds for release or `invowk cmd verify pre-commit-docs` / `invowk cmd verify pre-commit-tooling` runs
- **THEN** `lushtext-lint` is absent from `crates/lushtext`'s dependency graph and neither zero-Cargo gate invokes Cargo

### Requirement: AST linter closes regex blind spots with TOML-ratcheted ceilings
`lushtext-lint` SHALL enforce TOML-ratcheted rules (`scripts/rust-ast-policy.toml`) covering mutable structs with `>= 4` flag/`Option` fields, `imp.rs` `Box<dyn Fn...>` resolving local aliases, `KIND_*` tags, boundary unit/ID/`Arc<AtomicU64>` fields, un-gated test seams, non-wrapper `as_ptr() as usize`, `crates/gtk-lush/` state/sentinels, and non-DTO `pub`/`pub(crate)` `Option<bool>`/`Result<bool, _>`.

#### Scenario: File-local callback alias and runtime state bag fail the AST self-test
- **WHEN** a fixture `imp.rs` hides three `Box<dyn Fn()>` fields behind a `type Callback` alias or a `*Runtime` struct holds four `bool`/`Option` fields
- **THEN** `lushtext-lint` unit self-tests fail naming the rule, file, and symbol
