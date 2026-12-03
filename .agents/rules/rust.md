---
description: Rust coding conventions for lushtext
paths:
  - "**/*.rs"
  - "openspec/changes/**/*.md"
  - "openspec/specs/**/*.md"
---

# Rust Conventions

## Crate Structure

- All dependencies declared in the repository-root `[workspace.dependencies]`, consumed with `{ workspace = true }`.
- LushText application crates and internal workspace tools (`cargo-gtk-proof`, `gtk-lush-adoption-lab`) depend on `workspace-hack` for cargo-hakari; GTK Lush family leaf crates (`crates/gtk-lush/*`) and `crates/gtk-axioms` stay free of `workspace-hack`.
- License header `// SPDX-License-Identifier: GPL-3.0-or-later` on LushText
  application `.rs` files. GTK Lush family crates under `crates/gtk-lush/`
  are dual-licensed with `// SPDX-License-Identifier: MIT OR Apache-2.0`.
- LushText may consume in-tree GTK Lush internal-platform crates
  (`gtk-lush-signals`, `gtk-lush-settle`, `gtk-lush-tasks`,
  `gtk-lush-viewport`, `gtk-lush-widgets`, and
  `gtk-lush-proof-harness`) through workspace path dependencies;
  `gtk-lush-axioms` (`crates/gtk-axioms/`, `publish = false`) is a workspace
  verification crate outside `crates/gtk-lush/` that owns its own
  `axiom_probes` runner. GTK Lush
  family crates must remain leaf crates and must not depend on LushText or on
  each other at runtime.

## GTK/GLib Imports

- Use `libadwaita` (not `adw`) in all imports — there is no crate alias.
- For `imp()` method: import `glib::subclass::prelude::ObjectSubclassIsExt`.
- For GtkSourceView extension methods on Buffer, View, annotation providers, annotations, and other source-view objects: import `sourceview5::prelude::*`.
- Prefer `gtk4::prelude::*` for general GTK widget methods.
- In `imp.rs` files: use `libadwaita::subclass::prelude::*` (re-exports the full chain).

## Version Alignment

All gtk-rs crates must be from the same release series. Current versions:
- `gtk4 = 0.11`, `gdk4 = 0.11`, `sourceview5 = 0.11`
- `libadwaita = 0.9`
- `glib = 0.22`, `gio = 0.22`, `pango = 0.22`
- `glib-build-tools = 0.22`
- Platform feature floor: GNOME 50 (`gtk4` `gnome_50` / GTK 4.22, Libadwaita 1.9, GLib/GIO 2.88, GtkSourceView feature `v5_18`, plus the binding's `gtk_v4_18`, without which sourceview5 ≥ 0.11.2 does not implement `gtk::Accessible` on `View`). The shipped runtime is GNOME 51 (GTK 4.24, Libadwaita 1.10, GtkSourceView 5.22); do not enable `v4_24` / `v1_10` / `v5_22` features while the floor is supported.

Mixing versions (e.g. glib 0.21 with gtk4 0.11) causes "multiple versions of crate glib" errors.

## GObject Subclassing

Every custom widget: `mod.rs` (public wrapper + `glib::wrapper!`) + `imp.rs` (private struct + trait impls).

- Register child widget types with `ensure_type()` in `class_init()`, before template parsing.
- The required trait chain for `AdwApplicationWindow` is `ObjectSubclass` → `ObjectImpl` → `WidgetImpl` → `WindowImpl` → `ApplicationWindowImpl` → `AdwApplicationWindowImpl`.
- Use `connect_notify_local()` (not `connect_notify()`) for signal closures capturing GTK widgets — GTK types are not `Send`.
- GTK initialization order: CSS/Display access requires GTK to be initialized. Load CSS in `startup()`, not before `app.run()`.

## Dark Mode

GtkSourceView has its own theming separate from GTK CSS. Always:
1. Query `libadwaita::StyleManager::is_dark()` to pick `"Adwaita"` vs `"Adwaita-dark"`.
2. Connect to `connect_dark_notify()` for runtime changes.
3. Store long-lived settings/style-manager handler registrations in
   `gtk_lush_signals::SignalBag` so editor tabs disconnect them on teardown.

## Background I/O

Use `gtk_lush_tasks::spawn_blocking_then(state, work, then)` for any I/O that may
block, never pass GTK objects directly across threads, and keep workflow
freshness checks explicit at the call site. The contract (thread guards, the
concurrency cap, completion priority) is in `AGENTS.md`, "Async I/O Pattern".

## GTK Main-Loop Timing

Use `gtk_lush_settle::{Debounce, SettleBurst, SupersedingTimer}` for GTK
main-loop timers where latest-generation semantics are the whole contract,
reading `is_armed()` instead of duplicating armed-state flags beside `Debounce`
or `SupersedingTimer`.
Keep domain generations and worker freshness tokens explicit when they protect
durable writes, undo journals, file loads, or cross-thread result ownership.

## GTK Main-Thread Snapshot Boundaries

GTK text buffers must only be read on the GTK main thread, but whole-buffer
copies can still freeze the UI when they happen in one callback. Reuse
`ui::buffer_snapshot` for editor text snapshots that feed saves, draft
autosave, encoding analysis, preview flows, or optional marker scans.

- Small, already-admitted buffers may use `snapshot_buffer_text_direct()` and
  immediately move the result into the workflow's guarded worker handoff.
- Unknown, grown-in-memory, or large buffers must use
  `snapshot_buffer_text_async()` or an explicit paused/limited state. Chunked
  capture owns independently allocated UTF-8 chunks; any whole-body coalescing,
  transformation, and final destruction must happen on a worker under the same
  admission guard rather than returning one large `String` to GTK.
- A typed payload permit must span capture, worker handoff, transformation,
  persistence, terminal freshness, and rejected/stale disposal. Compact latest
  intent may wait for admission, but document-sized text may not.
- Guarded transfer wrappers must make illegal ownership states unrepresentable:
  the compact (non-body) case holds a body-free type (for example
  `PreloadedDraftSkip` / `FileDraftRestoreSkip`) instead of re-wrapping the full
  body-carrying enum, and service results whose document-sized field is always
  empty on one side of the boundary split into metadata plus separately owned
  content (`LoadMetadata` + `DisposalOwned<String>`). Consumers must not need
  `unreachable!` arms or emptiness `debug_assert!`s to reject states the types
  should not represent.
- Bounded loading loops that reserve construction bytes against an admission
  budget release each per-item reservation through a scope-owned mechanism
  (see `with_construction_charge` in `services/palette/notes.rs`), not through
  manual release calls that every new early exit must remember.
- Worker results that mutate UI state must carry a generation counter and a
  weak editor/window identity check. Reject results when the editor was closed,
  switched paths, edited again, or superseded by a newer request.
- Optional UI hints such as Markdown preview rendering and minimap long-line
  markers may skip or pause for large buffers; do not trade editor
  responsiveness for secondary decoration.
- Save As canonical bookkeeping must not call canonicalization on the GTK
  thread after the chooser returns. Use the background save result immediately
  for UI identity and schedule any follow-up canonical refresh through
  `spawn_blocking_then`, applying it only while the editor is still mounted and
  still owns the same path.

## Workflow Vocabulary And Boundaries

A workflow is the reader's entry point: one user-initiated operation with ordered
stages that crosses the adapter boundary into coordination and pure policy —
Ctrl+S, workspace search, draft recovery. The workflow and its domain vocabulary
are what a reader must learn first; the coordination machinery below is the tier a
workflow reaches into, not the entry point.

The convention itself — roles, role homes, seam value objects, policy purity and
placement, evidence surfaces, intent-first naming, and re-derived measured cells —
is normative in
[`.agents/rules/workflow-convention.md`](./workflow-convention.md), with the
per-workflow status in `docs/workflow-readability-matrix.md` and the procedure in
the `lushtext-workflow` skill. Read the rule before restructuring a workflow; it also
holds cross-cutting eligibility, the seam value-object rule, the
`#[expect(clippy::too_many_arguments)]` exemption for domain catalog
construction, and the whole-pixel geometry policy rule with its table of
protected modules.

## Coordination Vocabulary

This is the implementation tier a workflow reaches into, beneath the workflow and
domain vocabulary above. Read it after you know which workflow you are in; it
answers "how is this stage bounded", not "what is this workflow". The
bounded-work programme reuses a small set of coordination concepts, so learn
these names once instead of re-deriving each subsystem's bookkeeping:

- **Admission** — a gate that decides whether new work may start against a
  bounded budget, reserving weight up front and releasing it on completion or
  rejection. The disposal lane (`ui::plain_disposal`) admits guarded payloads;
  palette ledgers admit construction/scratch bytes. Admission is *reserve then
  settle*, never fire-and-forget.
- **Budget** — the ceiling an admission gate protects (byte limits, retained
  weight, queue depth). A budget is a policy value near its owner, not a global
  constant dump; crossing it yields a typed truncation/rejection, never a panic.
- **Coordinator** — a one-active/one-latest single-flight owner
  (`services::single_flight::SingleFlightCoordinator`, aliased per workflow):
  it starts at most one request, keeps only the newest superseding request, and
  hands out a `FlightCancellation` token. Consume the shared coordinator; do not
  re-implement submit/finish/supersede generation logic per workflow.
- **Ledger** — O(1) running accounting for a bounded build/mutation
  (`FileIndexBuildLedger`, `NoteSourceAdmission`, `FileIndexMutationLedger`):
  it charges on reserve, releases on scope exit, and tracks peak/high-water
  evidence. Release scratch through a scope-owned guard (`with_charge` /
  `try_with_charge` in `services::palette::charge_scope`), not per-exit calls.
- **Retirement** — the deferred, off-GTK destruction of a large owned payload
  through the disposal lane (`DisposalOwned<T>` reaching a terminal worker), so
  freeing document-sized memory never blocks the GTK main thread.
- **Continuation** — a bounded resumable loop that reserves per-item weight and
  yields between chunks (draft/orphan durable continuation, chunked buffer
  install/clear), releasing each reservation through a scope-owned mechanism.
- **Generation counter** — a monotonic `u64`/`u32` freshness token that a
  worker result must match before it may mutate UI state. Advance it on every
  new request; reject a completion whose generation is stale, whose editor was
  closed, or whose path/identity changed. Coordinators own the request
  generation; workflows keep their own edit/path/analysis generations explicit
  where durable writes or cross-thread ownership depend on them.

## Filesystem Boundary

Production code must use `services::filesystem` for file reads, metadata,
canonical identity, traversal, mutation, sidecar helpers, and durable writes.
Call sites should read in LushText terms, such as
`filesystem::read::text`, `filesystem::metadata::exists`,
`filesystem::metadata::path_status`, `filesystem::metadata::file_facts`,
`filesystem::tree::scan_directory`, `filesystem::mutate::remove_file_if_exists`,
and `filesystem::write::atomic_replace`. Use `exists` or `path_status` for
presence/kind checks so callers do not pay for canonicalization, file length, or
mtime conversion they do not use. Reserve `file_facts` for workflows that
actually need canonical identity, byte size, or modification time.

Approved raw filesystem exceptions are limited to:

- `services::filesystem::sys` for the private descriptor and platform backend.
- `services::filesystem::fixture` for test and benchmark setup/assertions.
- Documented, read-only engine adapters with an audit allowlist. Today this is
  limited to the content-search query path, whose walker/searcher stack may own
  traversal, ignore/glob filtering, binary detection, and streaming reads. Its
  command side must still route Replace All writes, undo journals, cleanup, and
  persistence through `services::filesystem`.

Do not import the private durable implementation from callers. The public
durability surface is `services::filesystem::write`, including
`atomic_replace`, `atomic_replace_stream`, `rename_durable`,
`copy_durable` (keeps its source), `move_durable` (removes the source only
after the destination is durable), `create_dir_durable`, `sync_parent_dir`, and
`TargetWriteGuard`.

Tests and benches should use `services::filesystem::fixture` helpers such as
`write_text`, `write_bytes`, `create_dir_all`, `create_sparse_file`,
`symlink`, `set_mode`, and `assert_text`. This keeps examples readable while
preserving the boundary.

Run `./scripts/check-filesystem-boundary.sh` after filesystem-sensitive changes
or before completing work that touches file I/O, persistence, tests, benches,
rules, or skills. A clean run means no disallowed raw filesystem examples remain
outside the approved backend and fixture modules.

The app-data layout has one owner, `services/app_data_layout.rs`: every file
and directory under the data home is an `AppDataLocation`, spelled only there.
A service resolves its paths through `AppDataLayout` (its public helpers, such
as `drafts_dir` or `bookmarks_dir`, delegate to it) and never re-spells a name
as a `const` or literal. A new location is a new variant, which the startup
leftover sweep (`sweep`: swept, swept last, or covered by its parent) and the
format-upgrade inventory (scanned, covered by another scan, or exempt with a
reason) must each decide in their exhaustive `match` before it compiles.
Every persistent v1 JSON envelope (`18` `KIND_*` constants in `json_format.rs`),
persisted v1 struct, and `SidecarId` format also stays in lockstep across
`crates/lushtext-services/schemas/persistence/v1/*.cue`,
`scripts/check-json-schemas.py`, `tests/fixtures/persistent_json/`, and any
hand-crafted JSON fixtures built by smoke scripts, verified with
`invowk cmd check json-schemas`.

Durable atomic writes on Linux require the full ordered filesystem contract:
probe metadata, create the temp file with safe permissions, write and flush
content, apply required metadata, call `sync_all()` on the temp file after those
metadata mutations, `rename()`, then sync the parent directory so ext4, XFS, and
Btrfs cannot lose the renamed directory entry across power loss. Use
`services::filesystem::write::create_dir_durable()` for single-directory
creation that must be durable, and `sync_parent_dir()` only when an existing
durable workflow explicitly needs to seal a namespace mutation.

Prefer the shared `services::filesystem::write::atomic_replace` (or
`atomic_replace_stream` when you need streaming serialization) over hand-rolling
temp-file-then-rename. The shared boundary guarantees these things every
persistence caller must inherit and must not silently drop:

- **Identity-metadata preservation.** Because the rename installs a brand-new
  inode, an overwrite would otherwise reset the destination's permissions,
  ownership, ACLs, and xattrs. The helper copies that metadata onto the temp file
  before the final temp sync and rename (standard `0o777` bits are preserved
  exactly; ownership, ACLs/xattrs, and the setuid/setgid/sticky bits are
  best-effort — the kernel intentionally clears setuid/setgid on a content
  rewrite). New files keep default permissions. Copy fallback uses source
  metadata, not destination metadata. Do not reintroduce a raw `File::create` +
  `rename` that loses this.
- **Stable target coordination.** Editor save, Save As, Replace All, and undo
  must acquire the resolved target guard before reading or writing file bytes.
  Do not coordinate on the destination inode; atomic rename replaces that inode.
  Symlink paths and canonical target paths must share one guard, and acquiring
  the guard must not require opening the destination read-write.
- **Honest failure classification.** `DurableWriteError::BeforeRename` means the
  previous bytes are intact (report as an unwritten/failed save and keep the
  document modified); `DurableWriteError::AfterRename` means the new bytes are on
  disk but the directory `fsync` did not complete (surface a distinct
  "durability unconfirmed" warning, never a generic lost-save). The editor maps
  these to `EditorSaveError::WriteTemp` and
  `EditorSaveError::DurabilityUnconfirmed`. Never swallow an `fsync` error into
  a silent success.

Draft orphan-body cleanup has an additional cross-operation identity contract.
Inspection records the candidate inode; execution reloads the latest trusted
manifest, acquires the same stable `TargetWriteGuard` used by atomic replacement,
then rechecks inode before deletion. Manifest serialization alone is insufficient:
an autosave may finish replacing the body before it acquires the manifest lock.
Never delete a planned orphan body using only its path or draft ID.

Never set `autoexpand = true` on `GtkTreeListModel`.

When save-time policy rewrites buffer text (for example EditorConfig
`trim_trailing_whitespace` or `insert_final_newline`), the saved bytes and live
buffer must agree before the buffer is marked clean. Either mirror the saved
text back into the buffer after a successful write or keep the buffer modified;
do not show a clean tab whose visible text differs from disk.

## Error and Literal Ownership

Cross-boundary error types must name the workflow or domain they report for:
prefer `EditorLoadError`, `EditorSaveError`, `WorkspaceWatchError`,
`DraftReadError`, or `ProofValidationError` over bare names such as
`Error`, `LoadError`, `SaveError`, `ValidationError`, or mechanism-only names
when the type is public, `pub(crate)`, re-exported, service-facing, UI-facing,
or shared across crates. Private helper errors can stay short only when the
owning module and function already make the failing workflow obvious.

Numeric literals that define user-visible behavior, persistence limits,
file-size thresholds, retry budgets, debounce/timeout windows, UI geometry,
schema or protocol limits, or resource caps belong in named typed constants or
small policy values near the workflow, service, model, UI module, or tool that
owns the decision. Do not create a generic constants dump just because two
numbers match; share a constant only when the same policy is intentionally
shared. Inline literals remain fine for `0`/`1`, indexes, simple arithmetic
identities, obvious counters, narrow fixture data, and tests that do not mirror
production policy.

### Thresholds are powers of two, rounded the conservative way

A new threshold, budget, cap, slice size, or window (bytes, characters,
paragraphs, rows, counts) is a power of two (2, 4, 8, …, 1024, 64 KiB,
1 MiB, …). Its rustdoc names its **kind** and the rounding that kind requires:

- **Cap** (an *internal resource* cap: at most N per dispatch, per document,
  or per resource; a measured point where a budget breaks, and nothing a user
  can observe depends on it): round **down** to the power of two at or below
  the measured or derived value. A smaller internal cap only does the same work
  in more, smaller steps, so the budget guarantee holds.
- **Presentation cap** (a cap on what the user sees or gets: results, rows,
  notes, markers, entries listed, files a bulk action processes, characters
  shown or announced, and the size or length at which a feature turns off):
  round **up** to the power of two at or above its intended value (for an
  existing constant, its former value, recorded in the inventory), provided the resource bound it protects (memory, per-turn GTK
  time against `B_interact` 8 ms or `B_settle` 16 ms, worker memory) still
  holds **by measurement**. If the measurement says it does not hold, the cap
  keeps its intended exact value as a recorded exception with that
  measurement. A presentation cap is never rounded down. The test: a cap is a
  presentation cap if rounding it down can hide, skip, truncate or drop
  anything a user could observe. **User experience first: when in doubt, it is
  a presentation cap.** Its inventory row records the former value as
  `up from <value>`, which is what `invowk cmd check thresholds` compares against.
  A fixed layout shape (the context lines of an excerpt, the sample lines of
  a peek) is `out: presentation`, not a cap; a count that cuts a list is a
  presentation cap.
- **Coverage window** (must span a whole toolkit unit for a proof to hold, e.g.
  the paragraphs GTK validates in one 2000 px batch): round **up**, never
  down. A window that is too small silently breaks the proof.
- **Policy tier** (user-visible size tiers, retention): a power of two chosen
  to align with neighbouring limits for the same concern, shown in IEC units
  (`MiB`, `G_FORMAT_SIZE_IEC_UNITS`). A tier at which a feature turns off is
  also a presentation cap: it rounds up, never down.
- **External fact** (GTK's 2000 px validation batch, the `GtkListView`
  realized-row cap, Pango's overflow length, the 120 Hz frame): kept exact and
  cited from the GTK axiom ledger. These describe the toolkit or physics, not
  a choice; constants *derived* from them follow the rules above.

Time budgets already follow this (`B_interact` 8 ms, `B_settle` 16 ms). A
value that cannot be a power of two without a measured, user-visible loss (more
text folded, highlighting off for common files, a slower total) or without
breaking its measured bound is an **exception**: keep the exact value and
record the measurement and the reason beside the constant. Prefer a power of
two because it states the margin honestly (a measured 22,000 under load is not
that precise), and because division and modulo by it are shifts and masks that
Kani and CBMC verify cheaply.

Four more kinds complete the set:

- **Retention tier** (snapshots, recents, search history kept) and **retry
  budget** (attempts before a failure is reported): round **up**. A smaller
  retention tier prunes data the user already has; a smaller retry budget
  reports a transient failure it was sized for. A raised retention tier must
  still load in full through every bounded read of its store: raise the read
  bound with it, as a coverage window, and test the worst-case store.
- **Derived** (a quotient, product or sum of other constants): never rounded;
  its inputs follow the rules. When a derived value is something the user sees
  (the characters a dense paragraph shows in Protected View), a change of its
  inputs must not lower it below its former value without a measurement and a
  recorded reason.
- **Measurement record** (a measured value that decides nothing): exact.

Accessible-text and announcement lengths are presentation caps (characters
announced): they round up, and are never below the longest string the app
ships (a unit test pins it).

Corpus counts (the share of real files that would lose a feature at the power
of two below) remain the evidence that a presentation cap must not fall; they
no longer decide whether a cap may be rounded down, because a presentation cap
never is.

Every integer constant of the production crates has a row in
`docs/thresholds.md`, and `invowk cmd check thresholds` (in `invowk cmd check policy`)
fails on an unlisted constant, a stale row, a value mismatch, an in-scope
non-power-of-two that is neither derived, an external fact, a measurement
record nor a recorded exception, a presentation cap whose value is not the
power of two at or above its recorded former value (or that former value, as
an exception), and a missing or disagreeing rustdoc `Kind:` line. A new
threshold therefore lands with its row and its
`Kind: <kind>; …` line; `scripts/check-threshold-kinds.py --write` adds the
row for review. Out-of-scope constants (geometry, percentages, priorities,
codes, time, factors, rates, structural counts, presentation shapes,
identifiers, tool data) name their class as `out: <class>`.

## Mutable State on GObject Structs

- Use `Cell<T>` for `Copy` types (e.g., `Cell<Option<u64>>`, `Cell<u32>`). No borrow overhead, no panic risk from overlapping borrows.
- Use `RefCell<T>` for non-`Copy` types (e.g., `RefCell<Option<PathBuf>>`, `RefCell<Option<String>>`).
- Both default correctly via `#[derive(Default)]` on the imp struct (`Cell<Option<T>>` defaults to `Cell::new(None)`).

## Lint Suppression

- Prefer `#[expect(lint, reason = "...")]` over `#[allow(lint)]` when suppressing a lint for a known reason (e.g., using a deprecated API that has no replacement yet). `#[expect]` is self-policing: it causes a compile error if the lint no longer fires, so stale suppressions are caught automatically. The reason must name the local GTK, generated-code, test, benchmark, or ownership invariant.
- Reserve `#[allow(lint)]` only for cases where the lint may or may not fire depending on configuration or feature flags.
- The workspace Clippy table is curated lint-by-lint after cleanup. Broad groups such as `clippy::restriction`, `clippy::pedantic`, `clippy::nursery`, and `clippy::cargo` are advisory discovery inputs only; do not enable them wholesale as blocking policy.
- The Clippy lints `manual_option_zip`, `manual_pop_if`, `manual_noop_waker`, `manual_midpoint`, `unchecked_time_subtraction`, `decimal_literal_representation`, `case_sensitive_file_extension_comparisons`, `significant_drop_tightening`, `needless_collect`, `redundant_clone`, `derive_partial_eq_without_eq`, `wildcard_imports`, and `debug_assert_with_mut_call` are denied in the workspace lint table. Prefer the standard helpers those lints point to instead of hand-rolled equivalents. In particular, execute mutations before `debug_assert!` and assert only the captured result so release builds cannot elide required state changes.
- Clippy no longer has `from_iter_instead_of_collect`, so it is not in the workspace table. A removed lint left in `[workspace.lints.clippy]` prints `renamed_and_removed_lints`, which ignores `-D warnings`; delete the entry rather than letting the warning ride. Write `Result::is_ok_and` rather than `.ok().is_some_and(..)` on a `Result`: Clippy 1.99 rejects the latter, so the next toolchain bump would otherwise start red.
- `invowk cmd lint advisory` runs broad Clippy, selected design-smell Clippy, selected numeric Clippy, and selected rustc probes. Every current category is classified in `scripts/lint-advisory-policy.toml` as `blocking_candidate`, `must_stay_zero`, `accepted_advisory`, `generated_code_noise`, or `resolved_policy_exception`; refresh that policy only after fixing, promoting, or intentionally classifying new output.
- The root `clippy.toml` holds three policies. The first is the whole-pixel `disallowed-methods` list (float methods that do arithmetic by call — `mul_add`, `powi`, `powf`, `sqrt`, `div_euclid`, `rem_euclid`, `recip`, `hypot`, `midpoint` — for `f64` and `f32`, each with a reason). It is not a global ban: `[workspace.lints.clippy]` sets `disallowed_methods = "allow"`, and only the whole-pixel policy modules raise it (`#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]`, or `deny`), with the module list held path-aware by rule 10 of `invowk cmd check workflow-boundaries` and the "Whole-pixel geometry policy" table in `workflow-convention.md`. The second is the explicit-SIMD `disallowed-macros` list (`std::is_x86_feature_detected`, `std::arch::is_aarch64_feature_detected`), which is **not** allowed workspace-wide: it stays at Clippy's default `warn`, so `-D warnings` makes it blocking everywhere (see "Explicit SIMD" below). The third is `max-struct-bools = 3` (paired with `struct_excessive_bools = "deny"` and `cast_possible_wrap = "deny"` in `Cargo.toml`): keep runtime lifecycle state in algebraic `enum` phases (`RefCell<Phase>` / `Cell<Phase>`), and reserve `#[expect(clippy::struct_excessive_bools, reason = "...")]` strictly for pure read-only `*Evidence`/`*Snapshot`/`*Facts`/`*Presentation` DTOs, orthogonal policy masks, and Kani models. Path-sensitive rules such as filesystem-boundary ownership stay in `scripts/check-filesystem-boundary.sh` and `scripts/check-idiomatic-state.py` (`invowk cmd check idiomatic-state`, in `invowk cmd check policy`: `imp.rs <= 500` prod lines and `<= 2` `Box<dyn Fn>` slots, no `>= 4`-field mutable state bags, no `reset_*_state` functions, and `-1` sentinels isolated at FFI wrappers annotated with `// ffi-sentinel:`).

## Explicit SIMD

Byte scans over text reach SIMD through libraries first: the `memchr` crate
(SSE2 baseline, AVX2 chosen at run time on x86-64, NEON on aarch64) and the
standard library (`str::chars().count()` is word-at-a-time). Keep a scalar
reference beside every accelerated scan, pin the two together with property
tests and the `editor_bytes` fuzz target, and put the fast path behind
`cfg(not(kani))` in any module a Kani harness compiles
(`services/editor_io/text_scans.rs` and `model/paragraph_boundary.rs` are the
patterns). Land a rewrite only on an interleaved benchmark verdict.

A **hand-written** SIMD kernel is admitted only when all of these hold
(`simd-line-scans` design D6):

1. The loop is ours and is still measured hot **after** its library-based
   rewrite: at least 10 % of the enclosing workflow's cost (for example
   `load_text_file`) on a realistic fixture, on the interleaved bench.
2. It is `#[target_feature(enable = "avx2")]` (or the relevant x86-64 level)
   behind `is_x86_feature_detected!` dispatch, cached once; the fallback is the
   library-based path, and both are measured (the fallback with detection
   forced off).
3. NEON parity is decided explicitly: a NEON kernel measured on aarch64
   hardware, or aarch64 stays on the library path and the row says NEON is
   unmeasured. SWAR `u64` is not a NEON substitute (it regressed, 0.88x, on
   typographic text in the SIMD exploration).
4. Its `unsafe` call site carries a `SAFETY` comment, it is pinned to the scalar
   reference by property tests and fuzzing, and in a Kani-checked module it sits
   behind `cfg(not(kani))`.
5. No build-time CPU requirement: no `target-cpu` / `target-feature` in Cargo,
   toolchain, Meson, Flatpak or Snap configuration; the shipped binary runs on
   baseline x86-64.

Two mechanical gates hold the policy:

- `scripts/check-explicit-simd.py` (`invowk cmd check explicit-simd`, in
  `invowk cmd check policy`) fails on `#[target_feature`, `std::arch`, `core::arch`
  or a feature-detection macro in a `crates/` file no row below names, on a
  build-time CPU flag, on a SIMD-dispatch crate (`multiversion`, `pulp`,
  `fearless_simd`) in `Cargo.lock` that no row names, and on `memchr` resolved
  for the shipped `lushtext` binary (`cargo tree`, normal and build edges, so a
  dev-dependency cannot mask it) without its `std` feature (without it
  `memchr` cannot detect AVX2 and silently runs SSE2). CI's lint job runs it.
  A row exempts its whole file; review holds that the SIMD in it is the named
  function. `--self-test` plants one violation of each kind.
- Clippy `disallowed-macros` names both detection macros; an admitted kernel's
  dispatch site carries `#[expect(clippy::disallowed_macros, reason = "...")]`
  citing its row.

### Explicit-SIMD kernel allowlist

One kernel is admitted: the typographic file-health scan, which still
measured 19.3 % of `load_text_file` after its `memchr3` rewrite and landed on
its interleaved verdict (`avx2-health-scan-kernel`).

| File | Function | Measurement | NEON | Dispatch crate |
| --- | --- | --- | --- | --- |
| `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` | `count` (the 64-byte AVX2 block kernel `count_blocks` behind `is_x86_feature_detected!("avx2")` and `("popcnt")`; fallback `text_scans::count_health_characters_memchr`) | `docs/benchmarks/transient-file-load.md#avx2-file-health-kernel` | unmeasured (no aarch64 host); aarch64 uses `memchr`'s NEON `memchr3` | none |

## Modern Rust Idioms

Use `if let` chains with `&&` / `&& let` (Edition 2024) as the preferred pattern for multi-condition guards that combine option unwrapping with boolean checks:

```rust
// Preferred: if-let chain
if let Some(obj) = obj_weak.upgrade()
    && let Some(ref cb) = *obj.imp().callback.borrow()
{
    cb();
}

// Avoid: nested if-let
if let Some(obj) = obj_weak.upgrade() {
    if let Some(ref cb) = *obj.imp().callback.borrow() {
        cb();
    }
}
```

Also use `if let` match guards when a match arm needs both the matched value and a short fallible guard:

```rust
match encoding {
    DocumentEncoding::Utf8 if let Ok(text) = simdutf8::basic::from_utf8(bytes) => {
        text.to_string()
    }
    _ => fallback_decode(bytes),
}
```

Prefer the new standard-library helpers when they make intent clearer:

- Use `std::assert_matches` or `std::debug_assert_matches` in tests when a pattern assertion benefits from clearer failure output. Import the macro explicitly in each module; it is not in the prelude.
- Use `slice.array_windows::<N>()` over `slice.windows(N)` when the window width is fixed and every element is indexed.
- Use `Atomic*::try_update` / `Atomic*::update` instead of hand-written compare-exchange loops when the closure expresses the complete state transition clearly.
- Use `Peekable::next_if_eq`, `next_if`, `next_if_map`, or `next_if_map_mut` instead of manual `peek()` + `next()` pairs.
- Use `Vec::push_mut` / `insert_mut` only when the caller immediately needs a mutable reference to the inserted value; plain `push` remains clearer otherwise.
- Use `cfg_select!` for expression-level or tightly grouped cfg choices. Keep item-level `#[cfg]` when separate Unix/non-Unix implementations are already clearer.

Use the `core::range` value types only when they reduce real range-moving friction in named byte-span values. Range syntax still produces the legacy `std::ops` range types today, so do not mechanically rewrite every `std::ops::Range<usize>` import. Keep legacy ranges for proptest strategies, third-party APIs, and APIs meant to accept ordinary range syntax; prefer `impl RangeBounds<usize>` for new caller-facing range inputs.

When mapping a `Path::file_name()` or `Path::extension()` result, write
`.and_then(OsStr::to_str)` (with `use std::ffi::OsStr;`) rather than
`.and_then(|name| name.to_str())`. This one is worth knowing because **a clean
`invowk cmd check` does not catch the closure form**: clippy's
`redundant_closure_for_method_calls` cannot fire on it, because the closure
parameter needs an auto-ref adjustment (`&&OsStr` -> `&OsStr`), so the closure
reaches `main` through a green lint gate and SonarQube reports it there as
`rust:S1612`. Note also that Sonar's suggested fix names `Path::to_str`, which
does **not** compile for these receivers: both methods return `Option<&OsStr>`,
so the method reference is `OsStr::to_str`. When fixing one instance, grep the
file for the rest — this smell arrives in clusters, and a partial fix just
re-opens the finding.

## Domain Value Types & "No Newtype Soup" Boundary

Zero-cost `#[repr(transparent)]`, `Copy`, `const fn` domain value types live in
`lushtext_model::values`:

- **Units (`values/units.rs`)**: `Bytes(u64)`, `Sp(i32)`, `Micros(u64)`,
  `CharCount(u64)`, `LineIndex(u32)`, `LineNumber(NonZeroU64)`, and `TabWidth`
  (`1..=12`, validated on `try_new` and `Deserialize`) with saturating/checked
  arithmetic and compile-time `size_of` layout assertions (`const _: () =
  assert!(...)`).
- **Timestamps (`values/timestamps.rs`)**: `UnixSecs(u64)`, `UnixMillis(u64)`,
  and `MonotonicMicros(i64)` with checked/saturating elapsed math and
  `#[serde(transparent)]`.
- **Generations & IDs (`values/generations.rs`, `values/ids.rs`)**: generated via
  `define_generation!` (monotonic `.next()` via `wrapping_add(1)`) and
  `define_id!` (`EditorId`, `DraftId`, `SnapshotId`, `StoreKey`, `WidgetPtrKey`,
  etc.), with `#[serde(transparent)]` and
  `#[cfg_attr(kani, derive(kani::Arbitrary))]`. Use `ui::{store_key,
  widget_ptr_key}` and `page.editor_id()` instead of raw `as_ptr() as usize`.
- **Policy & RAII guards**: prefer domain enums (`LossyEncodingPolicy`) and
  drop-safe RAII guards (`FileIndexMutationBatch`, `ui::ReentrancyGuard`,
  `TabProjectionBatchGuard`) over raw boolean flags, `Option<bool>`/`Result<bool, _>`
  boundary returns, `Option<Option<T>>`, `KIND_*` tagged unions, or flat
  mutable `Option`/`bool` state bags.

**No newtype soup rule:** apply unit/generation/ID wrappers strictly at
module/workflow boundaries (`seams.rs`, `policy.rs`, state structs, and
unit-carrying threshold constants in `docs/thresholds.md`), leaving local loop
indices (`usize`), slice indexing, and single-function temporaries as primitives.
`scripts/check-domain-value-types.py` and `crates/lushtext-lint`
(`scripts/rust-ast-policy.toml` strict `0` across all 8 rules via `invowk cmd
check rust-ast-policy`, in `invowk cmd check policy`) gate both layout
assertions and AST/boundary usage.

## Two-Zone Rust Rule (Hot / Kani / Arena vs Cold / Orchestration)

LushText separates performance-critical / formally verified Rust from cold UI orchestration:

- **Hot / Kani / Arena zone** (`lushtext-model` proven modules, `ui/**/policy.rs`, `services/editor_io/text_scans/`, `services/palette/index/`, `services/palette/fuzzy`, `services/search/content_search` inner loops): keep strict zero-cost semantics — slices, borrowed views, `Copy` value types, `FileOrdinal(u32)` / `usize` indices, and pinned cache layouts. Zero `Arc` in `ui/**/policy.rs` or Kani-checked cores (except documented non-Kani attachments such as `DocumentProfile::fold_plan`), and zero `Box<dyn>` inside hot ranking/scan loops.
- **Cold / Orchestration / UI zone** (`ui/**` shells/widgets, dialogs, async workers):
  - Prefer concrete parameter types (`&Path` / `SharedPath`) over needless `<P: AsRef<Path>>` monomorphization.
  - Prefer `SharedPath(Arc<Path>)` / `SharedStr(Arc<str>)` / `SharedPaths` (`lushtext-model::values::shared`, isolated from Kani) for cheap `O(1)` cloning of bounded immutable paths, IDs, and labels across GTK closures and `spawn_blocking_then` handoffs — never double-indirected `Arc<PathBuf>`.
  - Document-sized payloads shared with workers (`String`, `Vec<u8>`, `FileIndex`, note/preview snapshots) **must** wrap `Arc<DisposalOwned<T>>` (`ui::plain_disposal`), never naked `Arc<String>` or `Arc<Vec<u8>>`.
  - Box large, rarely populated cold optional/enum state (`Option<Box<T>>`), and convert cold UI generic `<F: Fn*>` helpers to `Box<dyn Fn...>` or thin `<= 8`-line `impl Fn*` facades calling non-generic `fn *_inner(..., Box<dyn Fn...>)` (`<= 25` cold UI generic `Fn` signatures).
  - Enforced by `scripts/check-arc-safety.py` (`invowk cmd check arc-safety`, in `invowk cmd check policy`).

## Error Handling

- Services and cross-module UI boundaries return domain-named `thiserror::Error` enums per workflow/domain (per "Error and Literal Ownership" above), never `anyhow::Result` or `Result<_, String>` (`scripts/check-error-contracts.py` and `scripts/check-hexagonal-boundaries.py` enforce this in `invowk cmd check policy`). Preserve underlying causes via `#[source]` / `#[from]` where lossless so callers and logs keep structured context without error-string matching or downcasting.
- For file I/O: try the operation and handle errors; avoid preflight existence checks that race with the operation.
- In GTK signal handlers: log errors with `tracing::error!`, don't panic.

## File Size Limit

**Target limit: keep production `.rs` files under roughly 1000 lines when practical.** `#[cfg(test)]` modules are excluded from this count — co-located tests are encouraged and should not trigger file splits.

Existing over-limit files are accepted refactor debt. When you touch one substantially, prefer extracting helpers or sibling modules that reduce responsibility count and local complexity instead of letting the file grow unchecked.

When production code approaches 1000 lines:
1. **Split by responsibility.** Extract cohesive groups of functions into new modules. For UI widgets, the `mod.rs` / `imp.rs` split already helps — if `mod.rs` grows, extract helpers (e.g., `actions.rs`, `dialogs.rs`). For services, split by sub-domain.
2. **Never split mid-impl block.** Keep all trait impls for a type in one file. Split by extracting private helper functions into sibling modules, then calling them from the main impl.
3. **Prefer vertical, not horizontal splitting.** A 900-line file with one clear responsibility is better than 3 files that constantly cross-reference each other.
4. **Split GTK adapters by workflow before inventing new abstraction layers.** If a widget starts mixing unrelated flows (actions, notifications, persistence, search runtime, focus recovery), prefer sibling modules under the widget folder over new traits or faux-manager types.
5. **Promote repeated field bundles into named value objects or state groupings.** Where the bundle lands depends on what it means. A domain-concept bundle — real domain vocabulary shared across several workflows — belongs in `model/`. A workflow seam bundle (identity, freshness, or intent values crossing that one workflow's boundaries, for example query text + toggle state) is reified beside its workflow per the seam value-object rule; never place a module in `model/` merely to obtain tooling reach. See the seam value-object section of `.agents/rules/workflow-convention.md`. If an `imp` struct accumulates unrelated timers/counters/maps, group them into small helper structs with clear workflow ownership.

## Testing

- Unit tests: `#[cfg(test)]` inside service modules, no GTK dependency.
- Integration tests: `crates/lushtext/tests/integration.rs` with `#[path]` split pattern.
- Widget tests: one file per feature under `crates/lushtext/tests/widget/`; `crates/lushtext/build.rs` generates the registry that `tests/widget.rs` includes, so a new file needs no `mod` line (but must join a CI shard). They run under the headless harness (`testing.md`).
- Use `TestContext` for filesystem isolation (tempdir + simulated XDG dirs).
- Use `services::filesystem::fixture` helpers for file setup and assertions in tests and benches.
- Run `cargo hakari generate` after adding/removing dependencies.
