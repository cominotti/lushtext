## ADDED Requirements

### Requirement: Session plan decoding fails closed on invalid serialized fields
`Plan::decode` in `gtk-lush-proof-harness` SHALL reject unknown `stage` tokens, malformed `system_bus` strings, and boolean fields not equal to `"0"` or `"1"` with an explicit error instead of falling back silently.

#### Scenario: Unknown stage or malformed bus value fails decoding
- **WHEN** `Plan::decode` receives `stage=invalid` or `system_bus=bad` or `expect_dirty=true`
- **THEN** it returns `Err` naming the invalid field rather than defaulting to `Stage::Session`, `SystemBus::Host`, or `false`
