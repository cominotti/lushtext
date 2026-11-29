## ADDED Requirements

### Requirement: Boundary value-type enforcement covers unit suffixes, atomic generations, and pointer keys
Policy checks SHALL detect untyped `*_lifetime` or `Arc<AtomicU64>` generations, raw `*_bytes`/`*_chars`/`*_us`/`*_secs`/`*_ms` boundary fields, raw `draft_id`/`snapshot_id: String` fields, and un-wrapped `as_ptr() as usize` casts outside approved identity wrappers and UI constructor helpers (`editor_id`, `store_key`, `widget_ptr_key`), subject to an explicit hot-loop/FFI/Kani allowlist.

#### Scenario: Unwrapped boundary byte field or raw pointer cast fails AST audit
- **WHEN** a workflow boundary struct outside the allowlist declares a raw `*_bytes: u64` field or casts `as_ptr() as usize` outside an approved constructor
- **THEN** the AST policy audit reports the violation against its active ratchet
