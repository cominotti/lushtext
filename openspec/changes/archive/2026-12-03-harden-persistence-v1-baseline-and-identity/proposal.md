# Proposal

## Why

Before announcing LushText publicly, the v1 on-disk persistence baseline still has five structural weaknesses that become expensive to change once real users accumulate app data:
1. `crates/lushtext-model/src/persistence/sidecar_identity.rs:61-81` derives `sidecar_id`, `draft_id`, and `local-history` deduplication hashes (`local_history_service.rs:723`) from 64-bit FNV-1a over `path.to_string_lossy().as_bytes()`, causing non-UTF-8 paths to collide and making future hash upgrades break existing directories.
2. `crates/lushtext-model/src/persistence/draft.rs:167-232` persists `original_mtime_secs: Option<u64>` with whole-second resolution and a `u64::MAX` sentinel for `UnprovenLeftover`, which misses same-second external edits (`draft_service.rs:1903-1913`) and has no content-hash fallback for Flatpak Document Portal / FUSE remounts where `(dev, ino)` or `mtime` changes without content edits (`docs/next/formal-verification-next.md:266`).
3. `recent-documents.json` (`crates/lushtext-services/src/persistence/recent_documents.rs:143-154`, `format_upgrade/inventory.rs:71-73`) is the only app-owned JSON file without a `{ kind, version, data }` v1 envelope, and `load_recent_documents_async` (`ui/window/recent_documents_journal.rs`) lacks a re-entrancy guard (recorded finding `S7B-2` in `docs/next/persistent-format-hardening.md:316-330`).
4. `json_format::SUPPORTED_JSON_VERSION = 1` (`json_format.rs:16`) is a single global constant and `ConverterRegistry` (`format_upgrade/legacy/mod.rs:175-211`) only dispatches single-hop conversions directly to that global version, coupling all 16+ document kinds to one version number.
5. No inter-process lock guards `$XDG_DATA_HOME/lushtext` against two instances sharing one data directory (Kani K8 `second_writer_loses_draft` reproduces draft loss in 6–8 actions; deferred item N6 in `docs/next/formal-verification-next.md:160-166`).

## What Changes

- **BREAKING (pre-public baseline clean break):** Unify persisted identity and content hashing on SHA-256 (`sha2`, already in the workspace dependency tree):
  - `stable_path_hash` hashes lossless `path.as_os_str().as_encoded_bytes()` with SHA-256 (32-hex / 128-bit prefix) for `sidecar_id`, `draft_id`, and format-upgrade backup leaf names.
  - `LocalHistorySnapshotMeta` stores 64-hex `content_sha256` and deduplicates on `(byte_len, content_sha256)`.
  - `DocumentSidecarIdentity` gains optional advisory `last_file_identity: Option<PersistedFileIdentity>` (strictly informational for future manual relink, never used for blind auto-migration).
- **BREAKING (pre-public draft manifest v1 shape):** Replace `original_mtime_secs` and the `u64::MAX` sentinel in `DraftEntry` with an explicit tagged `BackingFreshness` schema (`verified` carrying subsecond `mtime_secs`, `mtime_nanos`, `byte_size`, optional `device`/`inode`, and bounded `backing_sha256`; `unknown_at_save`; `unproven_leftover`), resolved by a Kani-verified pure `freshness_policy`.
- **Envelope & per-kind versioning:** Add `KIND_RECENT_DOCUMENTS` (`dev.cominotti.lushtext.recent-documents`, `startup_critical = false`) so 100% of app-owned JSON files use the v1 envelope; replace the global version check with per-kind `supported_version(kind)` dispatch (all `1` at public baseline) and chained multi-step converter resolution (`v1 -> v2 -> ... -> latest`) in `ConverterRegistry`. Add the re-entrancy guard to `load_recent_documents_async` (`S7B-2`).
- **Single-instance data lock (N6):** Acquire a non-blocking advisory `flock(LOCK_EX | LOCK_NB)` on `AppDataLocation::InstanceLock` (`.instance.lock`, never unlinked on exit, `SweepCoverage::NotSwept`, `NotInventoried`) after GTK/D-Bus primary-instance ownership is established; refuse startup with a clear user-facing error if another process holds the lock.
- **Formal coverage:** Add Kani proofs for `draft::freshness_policy`, `local_history::retention_policy`, `ConverterRegistry` chain acyclicity/termination, and `instance_lock::policy` (alongside K8 negative witness).

## Capabilities

### New Capabilities
- `single-instance-data-lock`: Protect app-owned persistence under `$XDG_DATA_HOME/lushtext` with an exclusive advisory data-directory lock acquired after D-Bus single-instance activation so two processes never mutate drafts, manifests, or sidecars concurrently.

### Modified Capabilities
- `persistent-json-format-contract`: Extend the public v1 JSON envelope contract to all app-owned JSON files (including `recent-documents.json`), switch to per-kind version validation and chained multi-step converters, and standardize persisted path/content hashes on SHA-256 over lossless path bytes.
- `draft-restore-validation`: Replace whole-second mtime and the `u64::MAX` sentinel with subsecond `BackingFreshness` (size, mtime nanoseconds, optional dev/inode, and bounded SHA-256 fallback) validated by a pure, Kani-verified freshness policy.
- `local-history`: Standardize snapshot deduplication on `(byte_len, content_sha256)`, add optional advisory `last_file_identity` metadata to document identities, and verify retention/merge policies with Kani.
- `recent-open-popover`: Persist `recent-documents.json` inside the `KIND_RECENT_DOCUMENTS` v1 envelope and guard `load_recent_documents_async` against concurrent re-entrant loads (`S7B-2`).

## Non-goals

- Implementing SQLite storage or changing plain UTF-8 `.draft` / `.txt` / `.body` content formats.
- Fixing `recovery_metadata` (`M-8`), `format_upgrade` (`M-5`, `M-6`, `M-7`, `M-10`), `migration_ledger` (`S5B-1`, `M-9`), or UI close/monitor bugs (`S5B-2`, `S5B-3`, `S5B-4`, `M-11`), which belong to Changes 2–4.
- Implementing cross-folder "Move to Folder…" or manual orphan relink UI (Change 5).
- Adding a read-only multi-instance viewer mode when `.instance.lock` is held.

## User-Visible Impact

- **Pre-public clean break:** Pre-public FNV-1a-keyed sidecars/drafts, pre-public `drafts/manifest.json` entries using `original_mtime_secs`, and bare `recent-documents.json` files are treated under the existing clean-break recovery policy (quarantined/preserved in `recovery-quarantine/` or `drafts/set-aside/` before resetting to the public v1 baseline) rather than carrying permanent pre-public converters.
- **No silent same-second draft clobbering or Flatpak portal false-stale skips:** Same-second external edits are detected accurately, and harmless `mtime` or portal `(dev, ino)` changes with identical content SHA-256 restore cleanly instead of spuriously tripping stale-draft retirement.
- **Safe multi-instance refusal:** Launching a second LushText binary against an already-locked data directory exits cleanly with an explicit explanation instead of corrupting drafts.

## Impact

- Crates: `lushtext-model` (`Cargo.toml`, `persistence/sidecar_identity.rs`, `persistence/draft.rs`, `persistence/local_history.rs`), `lushtext-services` (`persistence/json_format.rs`, `persistence/app_data_layout.rs`, `persistence/app_data_leftovers.rs`, `persistence/format_upgrade/`, `persistence/recent_documents.rs`, `persistence/draft_service.rs`, `persistence/local_history_service.rs`, `persistence/instance_lock.rs`, `instrumentation/conformance/`), `lushtext-ui` (`app.rs`, `ui/window/recent_documents_journal.rs`).
- Verification: `scripts/kani-shards.py`, `crates/lushtext-services/tests/persistent_json_format.rs`, `crates/lushtext/tests/integration/`, `crates/lushtext/tests/widget/`.
- Documentation: `AGENTS.md`, `README.md`, `docs/next/persistent-format-hardening.md`, `docs/next/formal-verification.md`, `docs/next/formal-verification-next.md`.
