# format-upgrade-workflow Delta

## MODIFIED Requirements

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

## ADDED Requirements

### Requirement: Upgrade planning and staged apply protocol are Kani-verified
Pure `format_upgrade::plan` and staged `Guarded` apply decision cores SHALL be verified with Kani and `backend_tap` fault conformance so non-empty diagnostics never look clean, `FutureVersion` never offers conversion, dependent bodies pair with manifests, and uncopied bytes are never deleted.

#### Scenario: Conformance and Kani enforce guarded backup-before-write invariants
- **WHEN** `backend_tap` injects write failures or concurrent same-second target edits during Convert or Start Fresh
- **THEN** every affected file's original bytes remain in backup or untouched on disk and the outcome matches the verified protocol
