# Delta Specification: dbus-automation-spine

## REMOVED Requirements

### Requirement: Automation1 adopts reusable proof spine without public drift
**Reason**: `gtk-lush-proof-spine` has been retired (`retire-gtk-lush-proof-spine`) because `ui/automation.rs` never adopted its traits and `lushtext-model` only contained test-only `to_proof_*` glue.
**Migration**: `lushtext_model::automation` and `ui/automation.rs` own the canonical Automation1 readiness, workflow-event, and snapshot types directly while preserving the full D-Bus contract.

### Requirement: Automation documentation proves spine migration
**Reason**: `gtk-lush-proof-spine` has been retired (`retire-gtk-lush-proof-spine`), so automation docs no longer describe a `gtk-lush-proof-spine` backing layer.
**Migration**: Automation docs document `lushtext_model::automation` as owning the canonical Automation1 types directly, and `make check-automation-docs` plus `make automation-client-self-test` continue to enforce drift checks.

## MODIFIED Requirements

### Requirement: Automation snapshot mapping remains bounded
The Automation1 adapter SHALL map LushText app state into bounded Automation1 snapshot objects without broadening the exposed data surface. Snapshot serialization MUST remain bounded to documented diagnostics and MUST preserve existing redaction or omission behavior for private state. For workflows that expose a typed evidence surface, the adapter SHALL project snapshot fields from that evidence surface rather than independently re-deriving the same state from widgets, and the externally visible snapshot contract MUST remain unchanged by that projection.

#### Scenario: Visual geometry fields remain safe
- **WHEN** a visual proof tool reads an Automation1 snapshot after layout settles
- **THEN** it can access documented safe surface names, rectangles, visibility, allocation sizes, scroll anchors, scale factor, and readiness detail
- **AND** it cannot access arbitrary widget pointers, document contents, note bodies, draft bodies, local-history contents, or private persistence IDs

#### Scenario: Snapshot field meanings do not change
- **WHEN** a smoke test compares representative pre-migration and post-migration snapshots for the same app state
- **THEN** fields such as active tab metadata, visible surfaces, search state, minimap state, preview state, workflow readiness, and recent notifications retain their documented meanings
- **AND** any intentionally additive field is optional for older clients

#### Scenario: Migrated workflow state is projected, not re-derived
- **WHEN** a workflow exposes a typed evidence surface and an automation snapshot reports that workflow's state
- **THEN** the adapter reads the evidence surface and projects the documented snapshot fields from it
- **AND** it does not maintain a second independent derivation of the same state from widget properties

#### Scenario: Projection does not widen the external surface
- **WHEN** an evidence surface exposes internal fields that are not part of the documented automation contract
- **THEN** those fields are not serialized into the snapshot
- **AND** existing redaction and omission behavior for private state is preserved

#### Scenario: Evidence-to-snapshot drift is detected
- **WHEN** an evidence surface gains, removes, or renames a field that a snapshot projects
- **THEN** `make check-automation-docs` fails until the automation documentation is updated
- **AND** the failure names both the evidence field and the affected snapshot field

## ADDED Requirements

### Requirement: Automation1 owns canonical readiness and snapshot types without D-Bus drift
LushText's Automation1 implementation SHALL own its canonical readiness, workflow-event, and snapshot types directly in `lushtext_model::automation` and `ui/automation.rs` without `gtk-lush-proof-spine`. It MUST preserve the documented bus name, object path, interface name, methods, properties, signals, readiness predicates, snapshot field meanings, workflow-event semantics, action catalog behavior, status vocabulary, and privacy boundaries.

#### Scenario: D-Bus introspection diff is stable
- **WHEN** Automation1 introspection is compared before and after retiring `gtk-lush-proof-spine`
- **THEN** existing public members and signatures are unchanged
- **AND** any additive member or field is documented in `docs/automation.md`, `docs/automation-reference.md`, the action catalog reference where relevant, and automation client self-tests

#### Scenario: Existing readiness clients still work
- **WHEN** an existing client waits for `idle`, `visual-geometry-settled`, or another documented predicate through Automation1
- **THEN** the readiness result uses the same predicate name and semantic meaning
- **AND** unknown predicates still fail explicitly rather than falling back to broad idle waits

### Requirement: Automation documentation drift checks remain enforced
Automation documentation and drift checks (`make check-automation-docs` and `make automation-client-self-test`) SHALL remain enforced and explain that `lushtext_model::automation` owns the canonical Automation1 readiness, workflow-event, and snapshot types directly.

#### Scenario: Drift check catches undocumented adapter changes
- **WHEN** an Automation1 adapter or model change alters an exposed action, D-Bus member, snapshot field, readiness predicate, scenario helper flag, status name, or stability classification
- **THEN** `make check-automation-docs` fails until the documentation and client self-test coverage are updated
