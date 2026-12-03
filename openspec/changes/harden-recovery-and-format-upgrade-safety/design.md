# Design

## Context

See `proposal.md` for verified code sites (`M-5`, `M-6`, `M-7`, `M-8`, `M-10` in `docs/next/persistent-format-hardening.md`). Change 1 already supplies per-kind version dispatch, chained `ConverterRegistry`, and `FileTimestamp` + `FileIdentity`. This change hardens the recovery and upgrade state machines and adds formal verification over both.

## Goals / Non-Goals

**Goals:**
- Ensure transient I/O errors (`M-8`) never quarantine or permit overwriting live metadata.
- Propagate scan diagnostics through `FormatPlan` (`M-5`), preserve partial `Convert` backup manifest locations (`M-6`), close the `Start Fresh` TOCTOU window (`M-7`), and validate/stage `Guarded` conversions before writing (`M-10`).
- Prove pure policy invariants with Kani (`core-recovery-and-upgrade`) and shell compliance with `backend_tap` conformance drivers.

**Non-Goals:**
- Changing JSON wire formats (Change 1) or rename-ledger protocols (Change 3).
- Adding multi-file OS transactions (not available on POSIX); crash safety rests on durable pre-backups + next-launch gate re-fire.

## Decisions

### D1. Pure `recovery_metadata::policy::decide_recovery_action` with algebraic `RecoveryDisposition` (`M-8`)
- **Choice:** Extract `decide_recovery_action(problem, preservation_outcome) -> RecoveryDisposition` into a pure, `Arc`-free submodule `recovery_metadata/policy.rs`, returning an algebraic struct/enum bundle (`quarantine: ShouldQuarantine`, `load_outcome: RecoveryLoadOutcome`, `replacement: ReplacementPermission`) with zero boolean/Option-bool pairs at the boundary. Map `RecoveryProblem::Unreadable`, `UnsupportedFileKind`, and `FutureVersion` to `ShouldQuarantine::No` (keeping the live path intact), `RecoveryLoadOutcome::PreservedDefault`, and `ReplacementPermission::Forbidden`. Only `Malformed`, `UnsupportedFormat`, `UnsupportedVersion` (older), and `Oversized` enter quarantine; even then `ReplacementPermission::Allowed` holds iff quarantine succeeded by moving (`Quarantined`) or durable copy (`CopiedToQuarantine`), never `PreservedInPlace` or `CopiedKeepingOriginal`.
- **Rationale:** Separates transient OS limits (`EMFILE`/`ENOMEM`/`EIO`) from damaged file bytes so `workspaces.json` and sidecars are never erased by an I/O blip.
- **Rejected alternatives:**
  - *Retrying reads blindly inside `load_enveloped_json`:* still fails open if `EMFILE` persists; keeping `PreservedDefault` makes refusal structural.

### D2. Carrying `inventory.diagnostics` on `FormatPlan` (`M-5`)
- **Choice:** Add `pub diagnostics: Vec<FormatInventoryDiagnostic>` to `FormatPlan` in `format_upgrade/plan.rs`. Update `FormatPlan::has_no_action()` / `is_clean()` so non-empty `diagnostics` prevents silent clean status. Startup gate surfaces a non-blocking or blocking advisory banner/summary row (depending on severity/location) and `Preferences > Data` renders an explicit warning group hiding the verified-current indicator.
- **Rationale:** Structural propagation avoids re-scanning and guarantees `build_plan` cannot discard scan failures.

### D3. Returning `PartialConvertOutcome` instead of mid-loop `?` (`M-6`) and staged `Guarded` writes (`M-10`)
- **Choice:** Change `apply_convert_impl` (`format_upgrade/apply.rs`) to:
  1. Complete backups and write `backup_manifest` durably first (`BackupSession::finish` returns `FormatBackupResult { manifest, manifest_relative_path }`).
  2. For each `FormatPlanGroup`, compute all converted byte buffers in memory (`convert_item`) *before* calling `atomic_replace` on any item in a `Guarded` group (`M-10`). If any member conversion fails, skip replacement writes for that entire group and record `failures`.
  3. On `atomic_replace` error during the write phase, record the failure in `failures` and still return `Ok(FormatApplyOutcome { ..., backup_manifest_path, failures })` instead of returning `Err(...)` via `?` (`M-6`).
  4. UI (`ui/window/startup_data.rs` and `ui/preferences/data_page.rs`) displays `backup_manifest_path` alongside `converted_count` and `failures` with a Retry button.
- **Rejected alternatives:**
  - *Embedding `backup_manifest_path` inside `FormatApplyError`:* splits normal `failures` handling from `?` error handling; unifying inside `FormatApplyOutcome` gives the UI one consistent model.

### D4. `TargetWriteGuard` + promoted value types across `Start Fresh` (`M-7`)
- **Choice:** Acquire `TargetWriteGuard::acquire(&item.absolute_path)` before `ensure_regular_file_unchanged` in `format_upgrade/backup.rs`, reuse promoted `lushtext_model::values::{Bytes, FileTimestamp, FileIdentity}` inside `FileFacts` / `FormatItemFileFacts` (`SharedPath` / `SharedStr` across boundaries; zero primitive-unit fields), copy into the backup session, and remove the original *while still holding the guard* (releasing on drop).
- **Rejected alternatives:**
  - *Checking `mtime` in whole seconds without a guard:* leaves an unbounded same-second race where user/background writes after inventory are deleted uncopied.

### D5. Formal Verification, Policy Gates & Timing
- **Kani:** New shard `core-recovery-and-upgrade` proving `Arc`-free pure cores:
  - `recovery_metadata::policy`: exhaustive case check over all `(RecoveryProblem, PreservationAttempt)` pairs returning `RecoveryDisposition` (`Unreadable` => zero mutation + `ReplacementPermission::Forbidden`).
  - `format_upgrade::plan` + `staged_apply_protocol`: non-empty `diagnostics` => `!plan.is_clean()`; `FutureVersion` => never `ConvertToLatest`; `StartFreshOnly` on `Session`/`DraftManifest` always pairs `DraftBody` (and `ReplaceUndo*` pairs `ReplaceUndoBody`); `Guarded` group conversion errors prevent any disk write in that group; `apply` error never drops backup manifest handle.
- **Hexagonal & AST policy gates:** Typed `thiserror::Error` variants across service/UI seams, `SharedPath`/`SharedStr` across boundaries, and zero violations under `invowk cmd check policy` (`check-hexagonal-boundaries.py`, `check-error-contracts.py`, `check-thresholds`, `rust-ast-policy`). Check `docs/thresholds.md` if any new bounded-scan/backup cap constant is introduced.
- **Conformance:** `conformance/recovery_metadata.rs` and `conformance/format_upgrade.rs` driving real services against `backend_tap` (`EMFILE`/`EIO`, mid-convert fault, concurrent write during Start Fresh).
- **GTK axioms:** Relies on existing `AdwPreferencesPage` / `AdwAlertDialog` presentation contracts; no new toolkit axiom required.
- **Budget exceptions:** None.
- **Timing:** `Timing: none (no timed path touched)` — startup inventory on clean v1 metadata adds zero extra I/O (`diagnostics` is empty `Vec` copy; `FileIdentity` comes from the same `stat` already called in `file_facts`).

## Risks / Trade-offs

- **[Adverse scan error on startup]** Showing scan diagnostics on `FormatPlan` could annoy a user with an intentional unreadable chmod-000 dir inside app data. -> *Mitigation:* Surface as an explicit diagnostic row with clear path and cause rather than trapping startup when no actionable v0/v2 files exist, while never claiming "Verified current".
