## ADDED Requirements

### Requirement: Algebraic option-and-enum hygiene lints are blocking workspace-wide
`[workspace.lints.clippy]` SHALL set `option_option = "deny"`, `large_enum_variant = "deny"`, `result_large_err = "deny"`, `ref_option = "deny"`, and `unreachable = "deny"`, with narrow reasoned `#[expect]` only on verified invariant sites and zero `option_option` advisories in `scripts/lint-advisory-policy.toml`.

#### Scenario: Nested Option<Option<T>> fails workspace Clippy
- **WHEN** any crate declares an `Option<Option<T>>` field or return type
- **THEN** `invowk cmd check` fails on `clippy::option_option` instead of allowing it via `lint-advisory-policy.toml`

#### Scenario: Oversized enum variants are caught automatically
- **WHEN** a new algebraic enum adds a large unboxed payload variant violating `large_enum_variant` or `result_large_err`
- **THEN** `invowk cmd check` fails until the oversized payload is boxed per the Two-Zone Rust Rule
