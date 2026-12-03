# Proposal

## Why

Five confirmed data-safety findings in `docs/next/persistent-format-hardening.md:137-191` remain open in `recovery_metadata` and `format_upgrade`:
1. **M-8 (`recovery_metadata.rs:595-602, 861-870`):** `RecoveryProblem::Unreadable` (`EMFILE`, `ENOMEM`, `EIO`, `EACCES`) routes through `default_after_problem` identically to structural corruption, quarantining the live file and permitting empty-state overwrite (`workspaces.json` can be emptied by a transient I/O error).
2. **M-5 (`format_upgrade/plan.rs:16-19, 121-183`):** `FormatPlan` discards `inventory.diagnostics`, so `requires_startup_decision()` returns `false` when a sidecar directory is unreadable or replaced by a file (`FormatClassification` is never produced for unscanned children), letting startup silently hide user data.
3. **M-6 (`format_upgrade/apply.rs:335-345`):** A mid-loop `?` on `atomic_replace` discards `converted_count`, `failures`, and `backup_manifest`, leaving users with a bare I/O error and no path to the preserved backup manifest.
4. **M-7 (`format_upgrade/backup.rs:540-585`):** `Start Fresh` re-checks `ensure_regular_file_unchanged` (using whole-second timestamps) and deletes the live file without holding `TargetWriteGuard`, allowing bytes written in the same second between backup copy and unlink to be deleted uncopied.
5. **M-10 (`format_upgrade/plan.rs:88-90`):** `FormatPlanGroupKind::Guarded` promises group protection but only enforces it during backup, not by validating/converting all group items before the first disk replacement write.

Neither `recovery_metadata` nor `format_upgrade` has Kani proofs or `backend_tap` conformance tests over its decision core yet.

## What Changes

- **Close M-8 (`recovery_metadata`):** Separate transient/environmental `Unreadable` errors from structural corruption in a pure `recovery_metadata::policy::decide_recovery_action`; for `Unreadable`, `UnsupportedFileKind`, and `FutureVersion`, never quarantine/move the live file and always set `replacement_allowed() == false` (`PreservedDefault`).
- **Close M-5 (`format_upgrade/plan.rs` + UI):** Carry `inventory.diagnostics` onto `FormatPlan`, expose explicit diagnostic state in startup preflight and `Preferences > Data`, and prevent silent "verified current" status when scan diagnostics exist.
- **Close M-6 (`format_upgrade/apply.rs` + UI):** Eliminate the mid-loop `?` in `apply_convert_impl` so partial conversion returns `FormatApplyOutcome` with `backup_manifest` (including its app-data-relative path), `converted_count`, and per-item `failures`, rendered in the re-presented UI dialog and `Preferences > Data`.
- **Close M-7 (`format_upgrade/backup.rs`):** Hold `TargetWriteGuard` across `ensure_regular_file_unchanged` (using subsecond `FileTimestamp` + `FileIdentity`) -> backup copy -> removal during `Start Fresh` and backup capture.
- **Close M-10 (`format_upgrade/apply.rs`):** Pre-convert and validate all members of a `Guarded` group in memory *after* backups succeed and *before* the first replacement write, documenting OS mid-group crash recovery via the durable backup + next-launch gate.
- **Formal & conformance coverage:** Add Kani proofs in new shard `core-recovery-and-upgrade` for `recovery_metadata::policy` and `format_upgrade::plan`/staged apply protocol, plus `conformance/recovery_metadata` and `conformance/format_upgrade` under `backend_tap` I/O faults.

## Capabilities

### New Capabilities
- *(none)*

### Modified Capabilities
- `recovery-metadata-integrity`: Never quarantine or allow replacement on transient `RecoveryProblem::Unreadable` errors (`M-8`), and verify recovery policy decisions with Kani and fault-injected conformance tests.
- `format-upgrade-workflow`: Preserve inventory scan diagnostics on `FormatPlan` (`M-5`), preserve backup manifest pointers on partial `Convert` errors (`M-6`), guard `Start Fresh` check-copy-remove with `TargetWriteGuard` + subsecond identity (`M-7`), and stage `Guarded` conversions before writing (`M-10`).

## Non-goals

- Changing JSON envelope schemas or path hashing (done in Change 1).
- Fixing rename-migration ledger races (`S5B-1`, `M-9`), file-monitor re-arming (`S5B-2`), bookmark merge locks (`S5B-3`), or sidebar close safety (`S5B-4`), which belong to Changes 3–4.
- Introducing multi-file OS filesystem transactions (not available on POSIX); crash recovery mid-upgrade relies on durable pre-backups + next-launch gate re-fire.

## User-Visible Impact

- Transient read hiccups (`EMFILE`/`EIO`) never empty live `workspaces.json` or hide sidecars behind false defaults.
- Unreadable metadata directories surface a clear advisory/blocking diagnostic in startup and `Preferences > Data` instead of falsely showing "Verified current".
- Partial `Convert` failures tell the user where their durable backup manifest lives so nothing looks lost.

## Impact

- Crates: `lushtext-services` (`persistence/recovery_metadata.rs` + `recovery_metadata/policy.rs`, `persistence/format_upgrade/{plan.rs,apply.rs,backup.rs,inventory.rs}`, `instrumentation/conformance/`), `lushtext-ui` (`ui/window/startup_data.rs` / preflight dialog, `ui/preferences/data_page.rs`).
- Verification: `scripts/kani-shards.py` (`core-recovery-and-upgrade`), `crates/lushtext-services/tests/properties/`, `crates/lushtext/tests/integration/`, `crates/lushtext/tests/widget/`.
- Documentation: `AGENTS.md`, `docs/next/persistent-format-hardening.md` (close `M-5`, `M-6`, `M-7`, `M-8`, `M-10`), `docs/next/formal-verification.md`.
