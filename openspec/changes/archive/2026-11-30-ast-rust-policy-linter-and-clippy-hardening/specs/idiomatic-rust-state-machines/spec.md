## ADDED Requirements

### Requirement: Mutable state and tagged-union checks cover all mutable structs and GTK Lush crates
Idiomatic-state checks SHALL inspect all mutable structs regardless of suffix (excluding `*Evidence`/`*Snapshot`/`*Facts` DTOs and Kani models), resolve local `type` callback aliases in `imp.rs`, detect `KIND_*` tagged-union discriminants, cover `crates/gtk-lush/`, and ratchet non-DTO/non-ARIA `pub`/`pub(crate)` `Option<bool>` and `Result<bool, _>` boundaries.

#### Scenario: Non-State mutable bag and GTK Lush state pair are detected while D-Bus DTOs stay exempt
- **WHEN** a `*Runtime` struct holds four correlated `bool`/`Option` fields or a `crates/gtk-lush/` widget tracks state via correlated `Cell<bool>` flags, while `automation/mod.rs` keeps serialized `Option<bool>` wire fields
- **THEN** the AST policy linter ratchets the runtime and `gtk-lush` findings without flagging serialized automation DTOs
