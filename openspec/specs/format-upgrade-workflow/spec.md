# format-upgrade-workflow Specification

## Purpose
Define the user-facing, app-owned metadata format upgrade workflow so supported older data is discovered before normal startup consumers run, converted only through sealed upgrade code, and preserved safely before replacement.

## Requirements

### Requirement: Startup preflight inventories app-owned metadata before restore
Startup preflight SHALL inventory known app-owned metadata under bounded limits before normal restore runs, carrying any `inventory.diagnostics` onto `FormatPlan` so unreadable or blocked metadata roots surface an explicit startup/Data warning instead of passing silently.

#### Scenario: Current metadata continues startup without a gate
- **WHEN** preflight finds only current or missing metadata and zero scan diagnostics
- **THEN** startup proceeds directly to normal workspace, session, and draft restore

#### Scenario: Upgradeable critical metadata gates startup before restore
- **WHEN** preflight finds supported older startup-critical metadata
- **THEN** startup presents the format gate before normal consumers rewrite or quarantine that metadata

#### Scenario: Preflight is bounded and app-data scoped
- **WHEN** preflight scans app data
- **THEN** it visits only bounded app-data locations and obeys entry and byte ceilings

#### Scenario: Unreadable or blocked metadata root surfaces plan diagnostics
- **WHEN** a metadata sidecar directory is unreadable or replaced by a non-directory entry during inventory
- **THEN** `FormatPlan` retains those `inventory.diagnostics` and surfaces an explicit warning instead of reporting clean current state

### Requirement: Upgrade decisions use safest user-facing defaults
The system SHALL present user choices based on the preflight plan. Supported older metadata SHALL offer Convert as the primary action. Future or newer metadata SHALL NOT offer Convert and SHALL default to Quit as the safest action. Start Fresh SHALL preserve affected data before writing replacement latest-format state.

#### Scenario: Supported older metadata offers conversion
- **WHEN** the preflight plan contains one or more upgradeable items and no future-version blocker
- **THEN** the startup dialog offers Convert, Start Fresh, and Quit
- **AND** Convert is the primary action

#### Scenario: Future metadata cannot be converted by an older app
- **WHEN** the preflight plan contains metadata created by a newer LushText format than this binary supports
- **THEN** the startup dialog offers Quit and Start Fresh
- **AND** it does not offer Convert or any downgrade action

#### Scenario: Start Fresh preserves data first
- **WHEN** the user chooses Start Fresh for upgradeable or future metadata
- **THEN** the system preserves the affected metadata through a backup or quarantine record before any latest-format default is written
- **AND** startup continues only after preservation succeeds or the user chooses to quit

#### Scenario: Unsupported old data stays in recovery
- **WHEN** preflight finds older, pre-public, or wrong-shape metadata without a tested converter path
- **THEN** the startup format gate does not offer Convert or Start Fresh for that metadata
- **AND** existing recovery/quarantine/default handling remains responsible for preserving it

#### Scenario: Failed conversion remains retryable
- **WHEN** the user chooses Convert and at least one required upgrade item fails before completion
- **THEN** the original or backed-up metadata remains available
- **AND** the user can retry conversion or quit without silently continuing on empty/defaulted state

### Requirement: Old-format intelligence is sealed outside normal runtime readers
The system SHALL keep legacy payload structs, old-version parsers, and old-to-latest conversion logic inside a dedicated GTK-free format-upgrade service. Ordinary latest-format model types, recovery loaders, workspace/session/draft services, and UI adapters MUST NOT carry permanent old-format deserialization branches.

#### Scenario: Normal reader rejects unconverted older metadata
- **WHEN** an ordinary latest-format metadata reader encounters an older supported version that was not converted by the format-upgrade workflow
- **THEN** it reports an unsupported-version recovery diagnostic
- **AND** it does not deserialize the older payload through a compatibility branch

#### Scenario: Converter chain is compartmentalized
- **WHEN** a future LushText release introduces a v2 or later metadata format
- **THEN** older payload structs and converter functions are added only under the format-upgrade service's legacy area
- **AND** normal domain models and service readers continue to represent only the latest format

#### Scenario: Upgrade planning is query-shaped
- **WHEN** the UI requests a format scan or upgrade plan
- **THEN** the service returns plain Rust inventory and plan values without mutating app data
- **AND** filesystem writes occur only in the explicit apply command

### Requirement: Format upgrades preserve previous bytes before writing latest state
Before writing latest state, conversion SHALL back up every actionable item, stage all `Guarded` group conversions in memory before touching disk, and return partial `Convert` outcomes containing the durable backup manifest path and failures rather than discarding them. `Start Fresh` SHALL hold `TargetWriteGuard` across check, copy, and removal.

#### Scenario: Conversion backs up before first replacement write
- **WHEN** the user confirms Convert
- **THEN** each affected metadata item is backed up before any replacement write begins
- **AND** a backup failure blocks replacement writes

#### Scenario: Latest writes use durable envelopes
- **WHEN** conversion writes an upgraded metadata file
- **THEN** it writes a valid latest envelope through the durable filesystem boundary

#### Scenario: Dependent upgrades avoid unsafe partial state
- **WHEN** a `Guarded` plan group converts dependent items such as session and draft manifest
- **THEN** all items in the group are converted and validated in memory before any disk replacement write runs

#### Scenario: Partial conversion failure exposes the backup manifest path
- **WHEN** a replacement write fails mid-conversion after backups completed
- **THEN** `Convert` returns the partial outcome carrying `converted_count`, `failures`, and the durable backup manifest path to the UI

#### Scenario: Start Fresh guards check-copy-remove atomically against concurrent edits
- **WHEN** `Start Fresh` inspects, copies, and removes an affected item
- **THEN** `TargetWriteGuard` plus subsecond `FileTimestamp` and `FileIdentity` span the entire check-copy-remove sequence

### Requirement: Preferences exposes a Data page for status and retry
`Preferences > Data` SHALL display format status, scan diagnostics, manual rescan, retryable upgrades, and backup manifest paths on partial failures, suppressing the verified-current indicator whenever diagnostics or partial failures exist.

#### Scenario: Current data shows a quiet status
- **WHEN** the user opens `Preferences > Data` with only latest metadata and zero scan diagnostics
- **THEN** the page shows a quiet current status with the verified-current affordance

#### Scenario: Manual rescan gives visible verification feedback
- **WHEN** the user activates manual rescan
- **THEN** the row shows active verification feedback for at least one short dwell before returning to the final state

#### Scenario: Upgradeable data can be converted from Preferences
- **WHEN** manual scan finds upgradeable metadata
- **THEN** the page exposes a grouped summary and Convert action

#### Scenario: Future data has no Convert control
- **WHEN** manual scan finds future-version metadata
- **THEN** no Convert action is available and verified-current stays hidden

#### Scenario: Many details scroll without hiding commands
- **WHEN** many metadata items or long paths exist
- **THEN** only the detail region scrolls while actions stay reachable

#### Scenario: Failure status remains actionable
- **WHEN** a conversion partially fails or scan diagnostics exist
- **THEN** `Preferences > Data` displays the failure and durable backup manifest path with Retry available and hides verified-current

### Requirement: Format-upgrade behavior has layered deterministic coverage
The project SHALL cover the format-upgrade workflow with deterministic tests at the lowest practical level, plus widget coverage for startup and Preferences behavior. Test coverage MUST include no-op current v1 behavior, supported older conversion fixtures once a newer format exists, future-version refusal, backup-before-write ordering, failure retry, generated malformed input classification, and constrained UI states.

#### Scenario: Service tests cover inventory and planning
- **WHEN** service tests run against missing, current, upgradeable, future-version, unsupported-old, damaged, and unsafe metadata fixtures
- **THEN** each fixture produces the expected inventory classification and plan action
- **AND** scan and plan tests prove no app-data writes occur

#### Scenario: Conversion tests prove preservation ordering
- **WHEN** deterministic failure seams simulate backup failure, write failure, or dependent-item failure
- **THEN** tests prove original data remains available
- **AND** latest replacement files are written only after preservation succeeds

#### Scenario: Widget tests cover startup gate decisions
- **WHEN** the widget harness launches with seeded upgradeable, future-version, and failed-conversion app data
- **THEN** the startup dialog shows the correct actions before normal restore consumes affected metadata
- **AND** successful conversion continues startup while failed conversion remains retryable

#### Scenario: Widget tests cover Preferences Data state extremes
- **WHEN** widget tests exercise `Preferences > Data`
- **THEN** they cover empty/current state, representative upgradeable state, many or awkward items, failed conversion state, future-version state, and constrained geometry
- **AND** command reachability, readable empty states, item-region-only scrolling, and preserved dialog actions are asserted

#### Scenario: Generated inputs cannot crash classification
- **WHEN** bounded generated JSON values or malformed bytes are passed to format inventory classification
- **THEN** the classifier returns a current, upgradeable, future-version, unsupported, damaged, or unsafe result
- **AND** it does not panic or write app data

### Requirement: Format-upgrade test fault-injection seams never compile into production builds
`FormatApplyOptions`, `FormatApplyFailureSeams`, and their `"test seam"` fault-injection branches in `format_upgrade/apply.rs` SHALL be gated behind `#[cfg(test)]` so production binaries execute zero fault-injection branches.

#### Scenario: Release and production service builds exclude test fault seams
- **WHEN** `lushtext-services` builds without `#[cfg(test)]`
- **THEN** `FormatApplyFailureSeams` and `"test seam"` strings are absent from the compiled production module

### Requirement: Upgrade planning and staged apply protocol are Kani-verified
Pure `format_upgrade::plan` and staged `Guarded` apply decision cores SHALL be verified with Kani and `backend_tap` fault conformance so non-empty diagnostics never look clean, `FutureVersion` never offers conversion, dependent bodies pair with manifests, and uncopied bytes are never deleted.

#### Scenario: Conformance and Kani enforce guarded backup-before-write invariants
- **WHEN** `backend_tap` injects write failures or concurrent same-second target edits during Convert or Start Fresh
- **THEN** every affected file's original bytes remain in backup or untouched on disk and the outcome matches the verified protocol
