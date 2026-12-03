# single-instance-data-lock Specification

## Purpose

Defines the non-blocking exclusive advisory lock (`.instance.lock`) held by the primary LushText instance over its data directory so concurrent processes without D-Bus handoff fail closed without corrupting shared drafts, ledgers, or sidecars.

## Requirements

### Requirement: Primary instance holds an exclusive advisory data-directory lock
After GTK single-instance D-Bus activation confirms primary ownership, the application SHALL acquire a non-blocking exclusive advisory lock on `.instance.lock` in the data directory and hold it for the rest of the process lifetime without unlinking it on exit.

#### Scenario: Primary instance acquires the data lock once
- **WHEN** LushText starts as the primary instance for an unlocked data directory
- **THEN** it opens `.instance.lock` and acquires `LOCK_EX | LOCK_NB` before initializing persistence workflows
- **AND** shutting down releases the file descriptor without unlinking `.instance.lock`

#### Scenario: Secondary D-Bus activation forwards without locking
- **WHEN** a user activates LushText while the primary instance owns the same D-Bus application ID
- **THEN** GTK hands the activation off to the primary instance over D-Bus without failing on `.instance.lock`

### Requirement: Second process against a locked data directory refuses safely
When a process becomes primary on its own D-Bus scope or isolated environment and finds `.instance.lock` held by another live process, it SHALL refuse startup with a clear error diagnostic and non-zero exit status without writing any app data.

#### Scenario: Competing process fails closed without mutating app data
- **WHEN** a second LushText process cannot acquire `.instance.lock` on an already-locked data directory
- **THEN** it logs and surfaces an explicit data-directory-in-use error and exits non-zero
- **AND** existing drafts, manifests, session files, and sidecars remain untouched

### Requirement: Data lockfile stays outside sweep and upgrade inventory
The `.instance.lock` file SHALL be modeled as a distinct `AppDataLocation` excluded from startup leftover deletion and format-upgrade inventory, and its admission policy SHALL be verified with Kani alongside the multi-process negative witness.

#### Scenario: Lockfile survives startup sweeps and format scans
- **WHEN** startup leftover cleanup or format-upgrade inventory inspects the data directory
- **THEN** `.instance.lock` is neither deleted as a leftover nor reported as damaged format metadata
