# Design

## Context

See `proposal.md` for motivation and measured baselines. Before announcing LushText publicly, we want the on-disk v1 schema, path/content identity hashing, draft freshness token, and multi-process boundary frozen cleanly so later releases do not require painful migrations across user data directories.

All required cryptographic and OS primitives are already in the workspace dependency tree (`sha2` in `crates/lushtext-services/Cargo.toml:45` and `rustix` in `:41`), requiring zero third-party crate additions or Flatpak vendoring churn.

## Goals / Non-Goals

**Goals:**
- Eliminate non-UTF-8 hash collisions and weak 64-bit FNV-1a identifiers across `sidecar_identity.rs`, `draft_service`, `local_history_service`, and `format_upgrade/backup.rs`.
- Replace `original_mtime_secs` + `u64::MAX` in `DraftEntry` with an explicit, subsecond, content-digest-backed `BackingFreshness` schema evaluated by a Kani-proved pure policy.
- Put `recent-documents.json` under the v1 envelope and close `S7B-2` (`load_recent_documents_async` re-entrancy guard).
- Decouple per-kind format versions (`supported_version(kind)`) and enable multi-step `ConverterRegistry` chains (`v1 -> v2 -> v3`) verified acyclic.
- Close `N6` via an advisory `flock(LOCK_EX | LOCK_NB)` on `.instance.lock` acquired only after D-Bus primary ownership is established.

**Non-Goals:**
- Supporting pre-public FNV-1a or bare `original_mtime_secs` conversion in runtime readers (pre-public data is handled by existing clean-break recovery/quarantine).
- Reading files above `MAX_AUTOMATIC_DRAFT_BYTES` (64 MiB) to compute `backing_sha256`.
- Fixing `recovery_metadata` (`M-8`), `format_upgrade` (`M-5`..`M-10`), `migration_ledger` (`S5B-1`, `M-9`), or UI close/monitor bugs (covered in Changes 2–4).

## Decisions

### D1. Unified SHA-256 over lossless path bytes and typed digest values
- **Choice:** Move `sha2` to `lushtext-model` (`Cargo.toml`) so `lushtext_model::persistence::sidecar_identity` owns `stable_path_hash(path)` (first 16 bytes / 32 lowercase hex chars of SHA-256 over `path.as_os_str().as_encoded_bytes()`, returned as `SidecarId`) and `sha256_digest(bytes)` returning validated `ContentSha256` (64-hex newtype in `lushtext_model::values`, serialized transparently). `LocalHistorySnapshotMeta` renames `content_hash` to `content_sha256: ContentSha256` and deduplicates by `(byte_len: Bytes, content_sha256: ContentSha256)`. Pure `lushtext-model` APIs operate over borrowed slices and `SharedPath`/`SharedStr` without heap `Arc` cloning inside Kani-verified cores (Two-Zone Rust Rule).
- **Rationale:** 128-bit prefix for filenames keeps paths short (~32 chars) even with durable-write temp suffixes while giving $2^{64}$ collision resistance; hashing `as_encoded_bytes()` eliminates `to_string_lossy()` collisions on Linux, and `ContentSha256` + `Bytes` eliminate raw `String`/`u64` boundary fields flagged by `boundary_primitive_units`. Reusing `sha2` avoids adding `blake3` to `Cargo.lock` and `cargo-sources.json`.
- **Rejected alternatives:**
  - *Keep FNV-1a 64-bit:* birthday bound at $2^{32}$ and lossy UTF-8 collapses distinct paths.
  - *Full 64-hex `sidecar_id`:* unnecessarily lengthens paths inside deep `XDG_DATA_HOME` containers with durable temp names.

### D2. Tagged `BackingFreshness` with promoted value types
- **Choice:** Promote `FileTimestamp` and `FileIdentity` from `lushtext_services::filesystem::types` into `lushtext_model::values` (re-exporting them in `services/filesystem/types.rs` and unifying/replacing `search_backup::TargetIdentity`). Replace `RawDraftEntry::original_mtime_secs` with `#[serde(tag = "kind", rename_all = "snake_case")] pub enum BackingFreshness`:
  - `Verified { mtime: FileTimestamp, byte_size: Bytes, #[serde(default, skip_serializing_if = "Option::is_none")] file_identity: Option<FileIdentity>, #[serde(default, skip_serializing_if = "Option::is_none")] backing_sha256: Option<ContentSha256> }`
  - `UnknownAtSave`
  - `UnprovenLeftover`
- **Pure `freshness_policy(recorded: &BackingFreshness, observed: ObservedBackingState)`:**
  1. `UnprovenLeftover` -> `Stale`.
  2. `Verified` where `observed` is missing -> `Unavailable`.
  3. `Verified` where `mtime`, `byte_size`, and (when both present) `file_identity` all match -> `Fresh` (zero content read!).
  4. `Verified` where `byte_size` differs -> `Stale` (zero content read!).
  5. `Verified` where `byte_size` matches, `mtime` or `file_identity` drifted, and `backing_sha256` is `Some`: worker computes bounded SHA-256 (`<= MAX_AUTOMATIC_DRAFT_BYTES`); `Fresh` iff digest matches, `Stale` otherwise.
  6. `Verified` with `backing_sha256: None` and drifted `mtime` -> `Stale` (conservative).
- **Rationale:** Eliminates `u64::MAX` magic sentinel and raw `u64`/`Option<u64>`/`String` units, catches same-second external edits, and survives Flatpak Document Portal `/run/user/$UID/doc/` remounts or harmless `touch` without false-stale losses.
- **Rejected alternatives:**
  - *Strict `(dev, ino)` equality alone:* causes false-stale skips across Flatpak portal/FUSE remounts and copy-save tools.
  - *Whole-second or nanosecond mtime without `backing_sha256`:* still triggers false-stale on `touch` / `git checkout` of identical bytes.

### D3. Advisory `last_file_identity` in `DocumentSidecarIdentity`
- **Choice:** Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub last_file_identity: Option<FileIdentity>` (using promoted `lushtext_model::values::FileIdentity`) to `DocumentSidecarIdentity`.
- **Rationale:** Gives Change 5's manual orphan-relink UI a zero-cost workspace match hint after external `mv` without duplicating identity structs across crates, while preserving the strict invariant that `canonical_path` alone is authoritative and inodes are **never** used for automatic migration (preventing inode-reuse data leakage).

### D4. Per-kind JSON versioning and acyclic chained `ConverterRegistry`
- **Choice:** Replace global `SUPPORTED_JSON_VERSION` equality with `pub const fn supported_version(kind: &str) -> Option<u32>` (returning `Some(1)` for all 17 registered kinds including `KIND_RECENT_DOCUMENTS`). `ConverterRegistry::convert_to_latest` performs BFS/step-chain traversal from `from_version` to `supported_version(kind)`, capped by registry length with cycle/non-increasing-version refusal returned via typed `thiserror::Error` variants.
- **Rejected alternatives:** Single-hop `from_version -> latest` converters require $O(N)$ redundant converters per format bump.

### D5. `recent-documents.json` envelope + `S7B-2` re-entrancy guard
- **Choice:** Register `KIND_RECENT_DOCUMENTS` (`startup_critical = false`) in `json_format`, `format_upgrade/diagnostics.rs`, `format_upgrade/inventory.rs`, and `recent_documents.rs` (`load_enveloped_json_or_default` / `save_enveloped_json_path`). In `ui/window/recent_documents_journal.rs`, guard `load_recent_documents_async` by matching the existing algebraic `RecentDocumentsLoadPhase::Loading` state so an already-loading phase returns immediately without resetting `removed_while_loading`.

### D6. Single-instance `flock` on `.instance.lock` behind filesystem boundary (`N6`)
- **Choice:** Add `AppDataLocation::InstanceLock` (`.instance.lock`, `AppDataKind::File`, `SweepCoverage::NotSwept`, `InventoryDecision::NotInventoried`). Route OS locking strictly through the driven filesystem adapter `lushtext_services::filesystem::{sys, lock}` calling `rustix::fs::flock(LOCK_EX | LOCK_NB)`, exposed to `lushtext_services::persistence::instance_lock` as an RAII `InstanceLockGuard` with typed `InstanceLockError` (never calling `rustix::fs::flock` directly from `persistence/` or `ui/`). In `app.rs::startup()` (which GLib runs **only** for the primary instance after `GApplication` D-Bus registration/handoff — never in a secondary CLI/desktop activation process that delegates to the primary), acquire `InstanceLockGuard` and hold it inside `LushtextApplication`'s `imp` until process exit (never unlinking `.instance.lock`). If locked (`InstanceLockError::AlreadyLocked`), surface a clear error dialog/stderr message and exit non-zero before creating windows or touching persistence files.
- **Rejected alternatives:**
  - *Acquiring lock in `main()` before `app.run()`:* breaks desktop/CLI file opens forwarding over D-Bus to an already running primary window.
  - *Calling `rustix` directly inside `persistence/`:* violates `scripts/check-filesystem-boundary.sh`.
  - *Unlinking `.instance.lock` on shutdown:* creates a classic POSIX race where two processes acquire locks on different inodes for the same path.

### D7. Formal verification, policy gates & GTK axioms
- **Kani:** Add shard `core-persistence-policies` (`gate="pull-request"` if total runner time < 15 min, else `scheduled` until measured by two CI dispatches) covering `Arc`-free pure cores:
  - `draft::freshness_policy` (all decision properties above);
  - `local_history::retention_policy` (per-doc/global caps, `(Bytes, ContentSha256)` dedup, collision merge);
  - `format_upgrade::legacy` chained `ConverterRegistry` termination/acyclicity;
  - `instance_lock::policy` (single-writer admission vs K8 negative witness kept in `core-second-writer`).
- **Hexagonal & AST policy gates:** Verified by `invowk cmd check policy` (`check-hexagonal-boundaries.py`, `check-filesystem-boundary.sh`, `check-error-contracts.py`, `check-thresholds`, `rust-ast-policy`). Any new `Kind:` constant (`HELD_INSTANCE_LOCK` if needed or bounded hash cap) checks `docs/thresholds.md` inventory.
- **GTK axioms:** Relies on GIO/GLib `GApplication` single-instance primary `startup()` vs remote activation handoff (standard GLib `G_APPLICATION_HANDLES_OPEN` contract; no new GTK layout axiom added).
- **Budget exceptions:** None.

### D8. Timing Scope & Verdict Class
- **Timing:** `Verdict class: non-inferiority` (touches document save/draft-capture worker path by computing bounded SHA-256 for draft-eligible files `<= MAX_AUTOMATIC_DRAFT_BYTES`, and startup path by one non-blocking `flock` syscall).
- **Pre-registered metrics & noise bands (`scripts/measure.sh`):**
  - Primary metrics: `startup_window_ready_us` (band `<= +2,000 us`, within `B_SETTLE_US`), `draft_autosave_worker_us` / `document_save_worker_us` (band `<= +5%` or `+1,500 us` over `main` median across `small`/`medium` fixtures). All hashing runs off the GTK main thread.

## Risks / Trade-offs

- **[Pre-public data break]** Existing pre-public developer/tester `drafts/manifest.json`, FNV-1a sidecar dirs, and bare `recent-documents.json` will trigger clean-break quarantine/set-aside rather than silent migration. -> *Mitigation:* Explicit in `proposal.md` and release notes; `drafts/set-aside/` preserves any unrestorable draft text durably.
- **[Test suites referencing `LUSHTEXT_DATA_DIR`]** Multiple widget tests in one process share `json_store::data_dir()` only sequentially or use distinct tempdirs. -> *Mitigation:* Widget/integration tests that do not go through `LushtextApplication::startup()` are unaffected unless exercising `app.rs` startup directly; multi-process `flock` tests spawn a child process against a shared tempdir.
