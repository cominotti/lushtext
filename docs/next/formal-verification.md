# Formal Verification — Programme Record

Status: **active**. Phase 0 is **complete** (OpenSpec change
`formal-verification-phase-0`, implemented and archived 2026-09-23 as
`openspec/changes/archive/2026-09-23-formal-verification-phase-0`). Phases 1–5
and the K5, K7, and K8 candidates of
[`formal-verification-evolution.md`](./formal-verification-evolution.md) were
carried by the OpenSpec change `consolidate-formal-verification-on-kani`
(2026-09-23), and each phase below records its posture and every proof result.
Decided by the maintainer on 2026-09-23. `extend-closed-loop-geometry-verification`
(2026-09-25) extended phase 3 (two-bin requests, the A7/A8 envelope revisited
against real consumers, the adaptive-shell breakpoint loop, and both in-Kani
unbounded attempts); later persistence/formal hardening expanded the Kani shard
table to `245` harnesses across `44` shards (`39` oracle-covered modules, plus `9`
harnesses and `4` imported modules in explicit no-oracle lists in
`scripts/kani-shards.py`).

## 1. Motivation

The goal is correctness of the program as a whole. That means data safety
first, and also the geometry work that consumed months of troubleshooting in
2026 and led to GTK Lush. A proof only closes one of the two gaps a bug can
come from:

```
   The real world (GTK, Mutter, the filesystem, the user)
          │  ◄── gap A: "is our model of the environment right?"
          ▼
   Specification
          │  ◄── gap B: "does the code meet the spec?"   ← a proof closes this
          ▼
   Rust code
```

Most LushText geometry bugs came from gap A:

- d8e57861 — GtkListView realizes at most about 200 rows.
- 129a7e61 — a geometry settle was forwarded as a request.
- ecf2c791 — content-box versus border-box frames.
- the reverted `child − published` attempt — GtkListBase drops a pending
  `scroll_to` on any `value-changed`.

Only 78af12c7's resting-bin request was code violating its own spec.

The programme therefore does two things:

1. It turns gap A into an explicit, finite **axiom ledger**, and pins every
   axiom against real GTK.
2. It models the environment as an **adversarial envelope**: "the child may
   move its value by up to k whenever geometry changes", not "the child
   behaves the way we believe". A model built on believed behaviour proves the
   bug correct. Checked against an envelope, 129a7e61 fails in two steps.

## 2. Tool: Kani primary, plus surgical Miri and promoted Track B2 lanes (updated 2026-12-02)

**Current decision.** Kani remains the programme's primary maintained verifier
for bit-precise Rust harnesses, supplemented by the surgical Miri UB lane
(`invowk cmd formal miri`) and the promoted Track B2 `stateright` / `loom`
lanes (`formal/models/`, `.github/workflows/formal-concurrency.yml`,
`invowk cmd check formal-models-policy`, `invowk cmd formal stateright`,
`invowk cmd formal loom`).
The testing stack the project already runs covers the rest: proptest, cargo-fuzz,
and the headless widget harness, whose probes pin the GTK axioms.

Why one tool:

- Every extra tool costs a toolchain, a CI lane, version upkeep, a skill, and
  a mental model. For a single maintainer, that fixed cost outweighed the
  marginal fit of a per-target "best tool".
- Kani is the only candidate that needs **no bridge to the code**. A model in
  another specification language re-expresses the system, and every such
  model then needs its own bridge back to Rust.

How Kani covers each target:

| Target | With Kani |
|---|---|
| Pure geometry and policy functions | harnesses over the real functions |
| ViewportSliceBin closed loop | Rust step model calling the real functions; the child is `kani::any()` constrained by `kani::assume` (the adversarial envelope); N bins, k steps |
| Draft journal interleavings and crashes | pure Rust journal decision core that production drives; each step is a nondeterministic action, including `Crash` |
| Durable-write crash atomicity | I/O-free Rust core that production drives. The protocol is finite, so exploring every event sequence is a **complete** proof, not merely a bounded one |

What this gives up:

- Unbounded proofs. The draft journal is checked for small scopes, for example
  up to 3 ids, 3 generations, and 8 actions. This relies on the small-scope
  hypothesis, and crash-consistency studies find most bugs within 3
  operations.
- Unbounded liveness. It becomes bounded liveness: L1 reads "clean within k
  steps".
- Collection-heavy models. They must use fixed arrays instead of `HashMap` or
  `Vec`.

Kani runs no real threads. That does not matter here, because interleavings
are modelled as nondeterministic choice in a sequential model.

**Lean is dormant.** An unbounded claim is first attempted inside Kani, twice:
with Kani's loop contracts or the equivalent one-step inductive harness (an
arbitrary state assumed to satisfy the invariant, one step, the invariant
asserted after it, with a base case and a cover that the assumed invariant is
satisfiable), and with a compositional argument (small harnesses plus a
written proof note that extends a bounded proof to any size). Lean, or any
other tool, is re-discussed only if **both** attempts fail **and** an
unbounded claim is actually needed (for example "any number of bins" as
evidence for publishing GTK Lush), and only by a recorded maintainer decision.
A recorded maintainer decision may authorise a time-boxed, disposable
evaluation of another tool before the claim is needed; it records both Kani
attempts next to the other tool's result, never targets a claim a Kani
attempt already verified, and adopts nothing unless both attempts failed and
the claim is needed.
`extend-closed-loop-geometry-verification` made both attempts for the slice
loop (phase 3): loop contracts failed on resources, and the compositional
argument carried the claim within stated per-bin bounds, so no other tool is
proposed. No other specification language is planned.

Tool facts as of September 2026:

- Kani 0.68 pins its own nightly, independent of this workspace's toolchain
  pin. In the phase-0 spike, `cargo kani -p gtk-lush-widgets` compiled next to
  the 1.96 pin in 31 s.
- Kani function contracts and loop contracts are still experimental.
- Loop contracts in the pinned Kani 0.68.0 (checked 2026-09-25 against its
  `docs/src/reference/experimental/loop-contracts.md` at tag `kani-0.68.0` and
  by compiling harnesses with the installed 0.68.0 / CBMC 6.11.0): they need
  `-Z loop-contracts` on the command line and
  `#![feature(stmt_expr_attributes, proc_macro_hygiene)]` on the crate (under
  `cfg_attr(kani, ...)`), and provide `#[kani::loop_invariant(..)]`,
  `#[kani::loop_decreases(..)]` (integer measures only; struct-field
  projections and multi-dimensional measures are known-broken, as is combining
  it with `loop_modifies`), `#[kani::loop_modifies(..)]`, and `on_entry(..)` /
  `prev(..)`, on `while`, `loop`, and `for` over ranges, arrays, slices, and
  common iterator adaptors (not `while let`). Loop modifies are inferred by
  alias analysis. A shard enables the flag through its `kani_flags` entry in
  `scripts/kani-shards.py`, which no other shard receives.
- Harnesses live in GTK-free code behind `#[cfg(kani)]`.

**Measured on 2026-09-24.** The OpenSpec change
`evaluate-quint-and-tlaplus-empirically` compared Quint and TLA+ with Kani
on three of this project's own targets, and on nine exploration ideas (E1–E9). The
record is
[`formal-verification-quint-vs-tlaplus.md`](./formal-verification-quint-vs-tlaplus.md).

- **Kani stays the only maintained formal tool.**
- **TLA+ with TLC** is the recorded tool for the disposable N6 design sketch,
  if that trigger ever fires.
- **Quint is not adopted,** and cannot replace Kani.
- **A narrow exception to the Kani-only rule** lets the disposable evaluation
  models stay in `formal/evaluation/`. They sit outside every gate, and no
  claim here rests on them (maintainer decision D7, option A).

**Measured on 2026-11-15: Verus.** The OpenSpec change
`evaluate-verus-for-unbounded-proofs` (merged as `11769e02`, PR #107, and
archived 2026-11-15) measured the Verus deductive verifier
(release `0.2026.11.02.8bf68ee`, rustc 1.99.1, Z3 4.16.0; re-verified on the
rolling `0.2026.11.05.31e44e6`) on claims Kani holds only for bounded scopes.
The record is
[`formal-verification-verus.md`](./formal-verification-verus.md).

- **V1 (calibration) reproduced every known answer** of
  `clamped_preview_width` in about 1 s, including a proved witness against
  the known-false one-third form and a Kani-rejected mutant caught on the
  named postcondition.
- **The copy-plus-drift bridge works**: the copy's 9,036-line decision table
  matches production at the copy commit and at `origin/main` `cfee0c48`, and
  two deliberate one-line changes fail it.
- **In place, Verus verified the real `journal_core` decisions** (37
  functions, 15.7 s) after a small rewrite, at the cost of a `vstd`
  dependency tied to each weekly Verus release and a second rustc.
- **Kani-first:** the one-step inductive harness for S1–S4 and one owning
  window per id, at the lane's two-window scope, was **not proved within its
  3 h budget**. After three rounds of strengthening (31 conjuncts), its base
  case passes and the invariant is satisfiable, but three actions still
  break four conjuncts. No compositional argument applies, because the ids
  and windows share the lane, the manifest and cleanup. Its counterexamples
  found a 10-action trace beyond the 8-action bound in which the model loses
  accepted work. Production cannot take it, so it is a model
  over-approximation (F1), not a defect.
- **V2 (the unbounded journal invariant in Verus) was not completed** (it
  stopped after scoping), and V3 was not attempted.
- **Decision (maintainer, 2026-11-15): keep Kani alone** (design D7 option
  (a), as the record recommended). The evaluation is closed without V2 and
  without a Kani follow-up (option (a′) not chosen). It is revisited only on
  a named trigger (option (c)), by finishing the Kani inductive step first;
  the triggers are in the deferral inventory. The models stay in
  `formal/evaluation/verus/` as disposable evidence.

**Measured on 2026-12-01: Complementary Verification Lanes (Phase B).** Phase B
of `evaluate-complementary-verification-lanes` measured three complementary
lanes outside CBMC without touching `crates/` or `.github/`. The decision
record is [`formal-verification-complementary-lanes.md`](./formal-verification-complementary-lanes.md).

- **Track B1 (ESBMC `v8.8` over Kani `0.68.0` GOTO binaries): Reject/Defer.**
  `esbmc --binary` requires `--function <mangled>` and
  `--ignore-property-class reachability_check --ignore-property-class cover`,
  matches 7/8 `widgets-geometry` and 2/3 `core-replace-protocol` harnesses,
  but **fails calibration** by timing out (`180 s` cap) on
  `slice_covers_the_visible_intersection_on_whole_pixels` (`183.1 s`) and
  `an_apply_run_keeps_every_target_recoverable` (`183.0 s`, `7,176 MiB` —
  `>30 min` / ~42% RAM unbounded), and hits 180 s / `14,336 MiB` ceilings on
  `minimap` and `replace/stream` probes (`settings_write_batch` `--k-induction`
  passed in `7.0 s` / `329 MiB`).
- **Track B2 (`stateright-shared` + `tasks-concurrency`): Adopted (`adopt-stateright-and-tasks-concurrency-lanes`, 2026-12-02).**
  Initially evaluated inside an ephemeral detached scratch worktree (`0.4 s` L1,
  `0.1 s` K8, `3.4 s` `TwoWindowScope`, `171.5 s` `SingleWindowScope`) and
  subsequently promoted to the standalone excluded workspace `formal/models/`
  (`stateright-journal` via the non-shipping `lushtext-services` feature
  `formal-models`, and `tasks-concurrency` using `stateright 0.31.0` + `loom 0.7.3`
  over `gtk-lush-tasks`). Under `invowk cmd formal stateright --full` (4 bounded
  workers, `16G` scope, peak `4,822 MiB`) and `invowk cmd formal loom` (`621 MiB`),
  `stateright-journal` verifies L1 6-fail/7-hold (`0.319 s` / `0.334 s`),
  `K3Scope` K8 (`0.596 s`), `TwoWindowScope` (`2.685 s`, `3,317,157` unique states),
  and `SingleWindowScope` (`230.772 s`, `287,640,515` unique states), and
  `tasks-concurrency` checks all clean and mutant `stateright` (`0.001 s`–`0.008 s`)
  and `loom` (`0.14 s`) concurrency protocols. `.github/workflows/formal-concurrency.yml`
  runs the fast tier on path-filtered PRs/pushes and `--full` weekly/manually.
- **Track B3 (ASan/LSan on C/FFI boundaries): Adopt-in-follow-up (local /
  nightly).** With `nightly-2026-08-21` `-Z sanitizer=address`,
  `scripts/heavy.sh --mem 16G` (no `RLIMIT_AS`), and minimal DSO suppressions
  (`formal/evaluation/asan/lsan.supp`: `libfontconfig.so`, `libglib-2.0.so`)
  scoped solely to the test binary, OOB/UAF calibration probes fail as
  expected (`0.1 s`) and all three GTK/GLib C/FFI probes pass (`0.1 s`–`4.3 s`,
  `13`–`318 MiB` RSS).

## 3. Phases

**Final lane run (2026-09-23, `make kani`, all five shards, Kani 0.68.0 /
CBMC 6.11.0, this toolbox): 27 harnesses, 0 failures, 40 min 29 s wall**
(the lane has since grown to 74 harnesses in seven shards; see N2 in phase 2)
(while other lanes shared the machine). Per shard: widgets-geometry 9
harnesses; widgets-slice-loop-rest 3 (longest `slice_loop_rests_with_three_bins`
310.1 s); widgets-slice-loop-requests 6 (longest
`slice_loop_honours_a_request_with_two_bins` 369.5 s);
core-journal-and-write 8 (longest `journal_invariants_hold_under_crashes`
470.4 s); core-second-writer 1 (532.7 s). The per-phase tables below give
each harness's own time.


### Phase 0 — Fix what the reading found (`formal-verification-phase-0`)

Writing the subsystems down as state machines surfaced these defects:

1. **Draft journal wedge.** A crash between a new file-backed body write and
   the single post-batch manifest commit leaves an ambiguous body. Every later
   update then fails as `Partial`, and the body is never offered.
2. **ViewportSliceBin drops a request.** A request suppressed by
   `reconfigure_shift` is erased by the settle write-back instead of being
   deferred. This is latent in the sidebar and reachable with variable-height
   rows.
3. **Local-history copy fallback.** Migration falls back to a copy on any
   rename error, including after a rename that took effect.
4. **Leftover temp files.** Durable-write leftovers are never swept.
5. **Bare relative paths.** The parent of a bare relative path is `""`, so
   `openat("")` fails.
6. **Stale drafts deleted.** Stale file-backed drafts are deleted without
   confirmation.

Exit: every defect is fixed, each with a test that failed before its fix.

**Status: complete (2026-09-23).** Each defect's failing-first test:

1. Wedge: `unregistered_path_hash_body_is_attributed_from_session_and_journal_stays_trusted`,
   `unattributable_path_hash_body_is_set_aside_and_journal_stays_trusted`
   (integration, failed with `Partial`), and the widget test
   `test_new_file_backed_drafts_are_registered_before_their_first_body_write`
   (failed: "written without a registered entry"). Fixed by write-ahead
   registration of file-backed ids (with an additive, non-authoritative
   fallback while the journal is untrusted), session-hash attribution
   (entries rebuilt with `UNPROVEN_BACKING_MTIME_SECS`), and
   `drafts/set-aside/` for unattributable bodies.
2. Swallowed request: `gtk_lush_adoption::test_adoption_slice_bin_honours_a_request_made_while_the_child_reconfigures`
   (synthetic `GtkScrollable`; neither the sidebar nor a variable-height
   `GtkListView` reached the case — `reconfigure_shift` stayed 0). Fixed by
   `classify_child_scroll` → `ChildScrollDecision::Defer`, which holds the
   child's value for one re-allocation.
3. Copy fallback: `move_path_tree_parent_sync_failure_after_rename_fails_retryably_without_copy`.
   Fixed by `filesystem::write::is_cross_device` (`EXDEV` only).
4. Leftovers: `saving_a_document_clears_its_own_stale_leftovers` plus the
   `filesystem::leftovers` predicate tests. Startup sweep of app-data
   directories off GTK; same-target sweep after workspace writes.
5. Bare relative path: `atomic_write_to_bare_relative_name_syncs_current_directory`
   and `missing_ancestors_of_a_relative_path_stop_before_the_empty_prefix`.
   Fixed by `parent_or_current`.
6. Stale drafts: `stale_file_draft_is_preserved_as_periodic_local_history_snapshot`
   and `stale_draft_for_file_outside_local_history_policy_is_set_aside`
   (integration); the alert's Show in Local History action is covered by
   `test_startup_restore_skips_stale_file_backed_draft_once` and
   `test_lazily_opened_stale_draft_is_kept_in_local_history_before_retirement`.

### Phase 1 — GTK axiom ledger

This phase writes a normative ledger of the GTK behaviour that the
ViewportSliceBin and adaptive-geometry designs depend on. Each entry is pinned
by an isolated widget probe.

**Status: complete (K2, 2026-09-23).** The ledger, A1–A13 with statements,
dependent designs, and pinning status, now lives at
[`.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md`](../../.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md)
and is no longer duplicated here. Isolated probes pinned the four previously
unpinned axioms against real GTK 4.22 (first in LushText's widget binary; since
`extract-gtk-lush-axiom-samples`, 2026-09-24, in the GTK Lush family crate
`gtk-lush-axioms`, which added probes for A1, A2, A3, A4, A6, and A7, one
interactive/`--check` sample per probe, `make gtk-axioms` in CI, and
`make check-gtk-axioms` keeping ledger and crate in agreement; the four moved
probes measured identical values before and after the move):

- A5 `test_axiom_a5_zero_height_allocation_rewrites_the_hosts_adjustment` —
  a zero-height `GtkListView` rewrote a published value of 1200 to 34 and the
  page from 300 to 0, emitting `value-changed`.
- A9 `test_axiom_a9_value_changed_drops_a_pending_scroll_to` — a
  `scroll_to(200)` alone reaches the row; a 10px `set_value` before the next
  allocation leaves the list at the nudge.
- A11 `test_axiom_a11_adjustments_clamp_and_skip_unchanged_values`.
- A13 `test_axiom_a13_an_in_layout_scroll_does_not_schedule_a_relayout` — the
  same outer move re-allocates a re-slicing widget from an idle, and does not
  from inside its `size_allocate`.

The new probes also measured two behaviours the ledger did not record
(2026-09-24, GTK 4.22.5 and the GNOME 50 SDK's 4.22.2):

- **A1's cap is 205, not 202.** `GtkListView` realized rows 0–204 both at rest
  and in a viewport needing 294 rows; the ledger's "200 + 2" was imprecise. The
  first host `set_value` past the realized rows is also not followed: the list
  keeps its old anchor and maps no row until the next `value-changed`.
  Recorded, not asserted, because no design relies on it.
- **A7's alignment is not confined to `[0, 1]`.** After a host `set_value`, the
  list re-derived its value along `value = anchor − align × page` with
  align −4.42, so a 100 px page change moved it 442 px. That contradicts A8's
  "a settle is bounded by the correction that caused it" as a GTK guarantee:
  A8 stays an envelope assumption of the slice-bin model, to be revisited by
  `extend-closed-loop-geometry-verification`, whose A14–A18 probes are written
  in `gtk-lush-axioms`.
- **GTK 4.24 changed the host-`set_value` half of A7 and A20**
  (`adopt-gnome-51`, 2026-11-10). On GTK 4.24.1 a host `set_value` anchors the
  list at the published value with alignment 0, so a page change keeps the
  value (1360 at pages 300/250/200/150; A20's rows 40 and 150, plain or
  re-announced, all alignment 0); the `scroll_to` half is unchanged (6534 →
  6622, alignment 0.887). Both axioms are now version-qualified (GTK < 4.24
  keeps the stray anchor; the GNOME 50 floor still has it, re-measured with
  `make gtk-axioms-runtimes` against `org.gnome.Sdk//50`). The slice-loop
  envelope already covers 4.24: its stray anchor ranges over `[0, content]`
  and its re-derived value over `[-MAX_CONTENT, 2·MAX_CONTENT]`, both of which
  contain "the published value, unchanged", and the `scroll_to` assumptions
  (anchor inside the view, alignment 0 for an upward request) measured the
  same on both toolkits. No assumption was widened, so only the citations
  changed and `widgets-geometry` was rerun once as a sanity check (11 harnesses
  verified, 5.95 min, 1.7 GiB peak, 2026-11-10).

A8 is backed by the phase-0 instrumentation (39 requests, 0 settles, no
`Defer` across 48 tests) and recorded as not isolable by a probe; A12 records
why it is not pinned. A10 was rewritten from measurement on 2026-09-25 and now
has its own probe: its old statement ("off-screen rows stay realized but
unmapped") hid that a `GtkListView` also **maps** rows wholly outside its own
allocation, so rendered-row tests intersect mapped rows with the viewport. The
same change pinned A19 (a `GtkViewport` notifies `page-size` only after
allocating its child) and A20 (a host `set_value` leaves the list's anchor
outside `[0, 1]` until the value is re-announced after allocation).
Phase 4's multi-window journal (`verify-multi-window-draft-journal`) added A21:
`gtk_window_destroy` emits the application's `window-removed` before it returns
but does not dispose a window another strong reference keeps alive, so a
window leaves the process draft journal on `window-removed`, and dispose's
leave is an idempotent second path.

`probe-long-line-toolkit-costs` (2026-10-11, C0 of the long-line programme,
`docs/next/long-line-documents.md`) grew the ledger from A22 to **A36**, its first
text-layout, text-buffer, input-method, accessibility and GtkSourceView entries
(GTK 4.22.5, Adw 1.9.3, Pango 1.57.1, GtkSourceView 5.20.0). `gtk-lush-axioms`
gained `pango` and `sourceview5`, text fixtures (paragraph builder, text and
source views, a log-capture guard that keeps deliberately provoked CRITICALs out
of the lane, a probe `GtkIMContext` selected through the view's `im-module`),
twelve probes and samples (A23–A34), and a `slow` catalogue marker with the
`GTK_LUSH_AXIOMS_INCLUDE_SLOW` switch (the PR job sets it to 0, local
`make gtk-axioms` and the nightly responsiveness workflow to 1). No probe is
slow today: A29 reaches the context engine's 2000 ms cut-off at 32,768
characters of synthetic minified markup, so it takes about 8 s, and
`make gtk-axioms` went from 62 s to about 92 s. Verdicts stay structural; every
duration is a recorded value. Two rows are unpinned by design: A35 (AT-SPI
offsets over invisible text; GtkTextView's accessible text is reachable only
through an AT-SPI bus, which the runner does not start) is evidenced by the
responsiveness lane's AT variant, and A36 (btree segment merge) is cost-only,
evidenced by the lane's `install` group. Two probes corrected the design they
came from: **A33** — GtkSourceView's `SearchSettings:visible-only` defaults to
true, so both search paths skip invisible text by default; only with it off does
the non-regex path see hidden text while the regex path still does not — and
**A29**, whose cut-off comes at tens of thousands of characters of dense markup,
not near two million. A32 is the first **defect axiom**: "holds" means the
`GtkSourceMap` detach CRITICAL is still present, and a probe that turns violated
after a toolkit update is reviewed as an axiom change.

The same change then added **A37** while fixing a pre-existing blocker its lane
reproduced (`Trying to snapshot GtkGizmo … without a current allocation`, the
editor scrollbar's trough): a line invalidation made inside a frame, or just
before one that input started, is validated inside `gtk_text_view_paint` unless
the view is allocated in that frame's layout, so the scroll adjustments change
after the scrollbars were allocated. Its probe counts adjustment emissions
inside the paint phase (24 typing, 10 tagging, 0 and 0 with the view's
allocation queued before the paint); LushText's
`ui/editor_page/frame_validation.rs` relies on the last of those. On
2026-10-14 (`explain-a37-residual`) the entry grew a third route found by the
lane's one-off residual: a default-style property change (a margin; its setter
invalidates every line and queues nothing) — 24 emissions inside the paint, 0
with the allocation queued on the property's `notify`.

The same change added the first Kani harnesses over a **budget** rather than a
geometry or journal policy: `model/responsiveness_budget/kani_proofs.rs` proves
the stall classification against the watchdog's lower and upper bounds over
every `u64` quadruple, its monotonicity in the lateness, histogram bucket range
and monotonicity, and nearest-rank percentile bounds and monotonicity over
slices of up to four samples (five harnesses, about 24 s of local CBMC, all
covers satisfied). They joined the scheduled `core-second-writer` shard (two dispatched runs,
38181384069 and 38182511805, re-measured it at 6.44 and 6.42 min and 2.68 GiB,
inside its recorded 6.6 min / 2.7 GiB), and the module has a proof-strength
oracle entry.

`bound-window-construction-dispatch` (C4, 2026-10-15) added **A38–A41**, the
first GIO axioms: the keyfile GSettings backend replaces and `fsync`s the
settings file on the calling thread once per `set_*`, an equal value included
(A38); `delay()`/`apply()` writes many keys in one replacement (A39); the
keyfile backend takes no lock (source-cited, since observing it needs one
GObject on two threads, which safe gtk-rs and GTK Lush's `forbid(unsafe_code)`
refuse), and a second backend object over the same file stays stale until its
file monitor reloads (A40); `changed` reaches a peer inside `set_*`, before
the rewrite, and a delayed instance's `apply()` does not re-notify it (A41).
Their probes run against a private keyfile backend inside the probe's temp
scope, never the process's default backend. A40 decided the settings writer's
flush path (GTK idle, not a worker).

It also added two Kani harnesses. `split_view_restore_plan_matches_the_pre_plan_restore`
(`ui/window/geometry/policy/kani_proofs.rs`, shard `core-geometry-policies`,
4.5 s local) proves the split-view restore plan equal to a transcription of the
pre-plan migration and restores for every `i32` width and stored-fact
combination (what is persisted is the settings writer's: the adapter hands it
the values the pre-plan code wrote, and its change-only filter drops those the
store holds).
`a_flush_never_drops_the_latest_value_or_re_emits_a_persisted_one`
(`model/settings_write_batch/kani_proofs.rs`, shard `core-second-writer`,
1.4 s local; the shard measured 3.2 min and 2.64 GiB peak under
`KANI_MEMORY_MAX=16G`) proves the settings writer's per-key machine over six
arbitrary operations. Fitting it took two redesigns, recorded because the
first attempt is what drove the workstation to 59.6 GB: a harness over the
whole batch (a `BTreeMap`, then a sorted `Vec`, then an unsorted one) ran
CBMC out of a 12 GiB cap at two keys and two steps, while the per-key machine,
which the batch only looks up, needs no allocation in the model. The harness
then found a real defect: a value written back to the old one while a flush
was in flight was dropped as equal to the stale persisted value; the machine
now compares with the in-flight value first (unit test
`writing_back_the_old_value_during_a_flush_is_kept`).

`first-frame-window-shell` (C4b, 2026-10-28) added **A46–A50**, the window
presentation axioms its staged composition rests on: a toplevel's first realize
in a process pays a one-time cost that later ones do not (A46, magnitudes
recorded, never a verdict; in an application-less minimal `AdwWindow` it is
about 0.2 ms, far below the ~10 ms LushText's first realize measured, so most of
that is not this floor); `present` measures nothing and an invisible subtree is
neither measured, allocated nor mapped by the first frame (A47; its CSS half is
source-cited); a subtree revealed or parented in a mapped window is measured in
the next frame's layout phase (A48); a concealed vertical-slide revealer measures
a visible child at full width and an invisible one not at all (A49); and
`AdwBreakpointBin` applies a breakpoint matching on its first allocation after
map before allocating the child, while a later switch, including a breakpoint
added after map, goes through a one-frame snapshot swap (A50). No Kani harness
was added: the composition policy is a finite stage order an exhaustive unit
test enumerates (design D3), and the breakpoint-loop model
(`ui/window/geometry/kani_proofs.rs`) is unchanged because the breakpoints are
still installed before map. Writing the probes found three fixture defects and
no axiom change: the A47 recorder disconnected from a frame clock its window's
destruction had already disposed (GLib criticals), A49 counted re-measures
against GTK's measure cache, and A50's added-after-map case stopped waiting
before the swap frame.

`shorten-window-content-fill-in` (C4c, 2026-10-29) added **A51**: realizing a
toplevel schedules a frame whose `GDK_PRIORITY_REDRAW` paint source runs ahead
of default-idle sources; on the still unmapped surface it emits `after-paint`,
is never presented, and, with no presentation timings, paces the next frame one
`FRAME_INTERVAL` (16,667 µs) later; realizing and presenting in one dispatch
runs no such frame. The composition's merged realize-and-present dispatch cites
it, and the first frame is now measured on the mapped window. No Kani harness
was added, for the same reason as C4b (a finite stage order, enumerated by unit
tests); no envelope cites it.

`long-line-protected-view` (C2, axioms landed 2026-10-30) added **A59–A66**,
its provisional P1–P8 (C6 `bound-post-open-settle` holds A67–A73): a
capture-phase press claim keeps a text view's own click and drag gestures from
running (A59; the touchscreen half is not pinned, the private session cannot
inject touch); a non-editable view gives its input method no focus-in and no key
filtering (A60); a stopped `move-cursor` holds under caret browsing (A61,
extends A34); the AT-SPI text and caret-write costs of a folded paragraph (A62,
lane-pinned like A35); a text view's one drop target, its refusal when
non-editable unless a tag is editable, and its removal (A63); stopped key-binding
signals and a captured Shift+F10 guard a non-editable source view, per-instance
action enablement does not, and GtkSourceView's Ctrl+Shift+A `change-number`
binding is shadowed by GtkTextView's unselect (A64); a tail inserted hidden is
never laid out, at 13–17 ms per MiB of insert (A65); and chunk-read cost by
iterator positioning, flat only for one byte-positioned iterator advanced below
`MAX_LINEAR_SCAN` (A66, which moved Protected View's edit-growth capture off a
declared envelope). A59–A61 and A64 are the first probes driven by real input,
through the private compositor's RemoteDesktop interface. None was falsified,
and no Kani harness or envelope cites them yet.

`stop-expander-bind-time-child-scans` (2026-11-26) added **A135** (`a135_tree_expander_queries_expandability_on_every_bind`, probed headless against GTK 4.22.2 / Adw 1.9.0, 4.24.1 / 1.10.0, and 4.25.2 / 1.11.0): `GtkTreeExpander::update_for_list_row` re-evaluates `gtk_tree_list_row_is_expandable` on every bind, rebind, `hide-expander` change, and non-`expanded`/`item` row notify (including `notify::children` after collapse), while `GtkTreeListModel` caches only negative emptiness (`node->empty = TRUE`), discarding probe stores created for collapsed rows. Its disposition of hypotheses **H1–H5** (`design.md` / `evidence/baseline.md`): H1 (bind/rebind scans for collapsed `Some(false)`/`None` directories), H2 (collapse follow-up scan via `notify::children`), H3 (orphan `dir_stores` entries during in-flight probe scans), H4 (orphan `child_store_paths`/`child_store_refs`/`child_scan_flights` registrations outliving stores), and H5 (process-wide scan-admission competition) were all **confirmed** on baseline (`207` bind scans, `467` after scroll round-trip, `+2` on collapse, `dir_stores.len() = 301`, `registered_child_stores = 409–414`, `process_scan_task_high_water = 4`, scroll `Busy = true`) and **eliminated** by deferring registration and `populate_child_store` to `workspace_section/materialization_execution.rs`'s `Priority::HIGH` drain (`scan_submissions = 1`, `dir_stores.len() = 1`, `registered_child_stores = 1`, `process_scan_task_high_water = 1`, `Busy = false` across bind and scroll, `+0` on collapse). No Kani harness was added: `ui/sidebar/policy.rs::materialization_disposition` is a 4-boolean exhaustive decision table pinned by a 16-case unit test and `mutants-diff` (8 mutants generated over `ui/sidebar/policy.rs`: 6 caught, 2 unviable, 0 missed).

`fix/sidebar-header-collapse-watch-and-a114` (D20/R4, 2026-11-26) added **A114** (`a114_a_tree_list_row_object_nothing_references_is_replaced`, probed headless on the host GTK 4.24.1 / Adw 1.10.0 and across `org.gnome.Sdk//50` GTK 4.22.2 / Adw 1.9.0, `//51` GTK 4.24.1 / Adw 1.10.0, and `//master` GTK 4.25.2 / Adw 1.11.0; all four report `far_row(died,fresh_is_same_node,dead_handler_reached,fresh_expanded,fresh_died,node_kept_expansion) = true,true,false,true,true,true`): `GtkTreeListModel` keeps no `GtkTreeListRow` object for a node nothing references, so once every reference drops, the object is finalized and the next `get_item` hands out a new `GtkTreeListRow` without the dead object's handlers while the node keeps its expansion. In `ui/sidebar/`, `folder_execution::set_row_expanded_and_record` now calls `record_row_expansion_transition` and `refresh_workspace_watch_row` directly (both idempotent with `notify::expanded`) across `folder_execution.rs` (`collapse_folders`, `expand_folders`, `toggle_folders`, `restore_folder_model_state`), `reveal_execution.rs` (expanding ancestors and rolling back failed reveals), and `reorder_execution.rs` (defensive drag-hover collapse), and `row_factory.rs` installs `watch::install_expanded_watch_hook` at factory bind, pinned by `workspace_tree_virtualization::test_the_folder_header_collapses_every_root`. No Kani harness was added (no proven module touched).

`perf/sidebar-expansion-cap-kept-refill-and-a118` (2026-11-26) added **A118** (`a118_removing_bound_rows_replaces_their_row_widgets`, probed headless on the host GTK 4.24.1 / Adw 1.10.0 and across `org.gnome.Sdk//50` GTK 4.22.2 / Adw 1.9.0 and `//51` GTK 4.24.1 / Adw 1.10.0, where it holds: `after=0` `16`/`64`/`256` `(16,16)`/`(52,64)`/`(0,204)` `survivors=0`, `after=400` `(16,16)`/`(64,64)`/`(204,204)` `survivors=0`, unbound `8000..=8204` `(0,0)`, unmapped `(64,64)`; `org.gnome.Sdk//master` preview GTK 4.25.2 / Adw 1.11.0 reports `violated` with `(0,0)`/`(0,12)`/`(0,204)` for `after=0` and `(0,0)` for `after=400`, `survivors=16/64/204`, because GTK 4.25 reuses removed row widgets for entering rows): on a mapped `GtkListView` over a `GtkTreeListModel`, removing bound rows destroys their row widgets inside `items-changed` and creates fresh ones for entering rows without reusing a removed list item, while removing unbound rows destroys and creates none. In `crates/lushtext-services/src/file_tree.rs`, `plan_directory_reconciliation` computes `kept_at = kept_run_offset(...)` (pinned by unit tests and `keeping_the_kept_run_reaches_the_desired_rows` proptest; `make mutants-diff` over `crates/lushtext-services/src/file_tree.rs`: 8 mutants tested in 5m: 7 caught, 1 unviable, 0 missed), and `ui/sidebar/workspace_section/scan_execution.rs` preserves `kept_at` rows in place while pacing D10 empty-store warm-up and P2 kept-run refills in `FIRST_BATCH_ROWS` (32) batches, pinned by `workspace_tree_virtualization::test_expanding_a_directory_brings_at_most_one_unit_into_the_band_per_frame` and `workspace_tree_virtualization::test_refilling_around_a_kept_subset_preserves_kept_widgets_and_paces_new_rows`. No Kani harness was added (no proven module touched).

### Phase 2 — Kani lane

- Add a `make kani` target, and an optional CI job using
  `model-checking/kani-github-action`.
- Write harnesses for:
  - no panic for any `f64`: the `f64::clamp` min > max case in
    `slice_geometry.rs:80` and the i32 clamp in `imp.rs`;
  - exact landing, `t + d == child` bit for bit;
  - band ≤ visible height;
  - band never zero while content exceeds the viewport;
  - the invariants of `editor_memory`, the fit functions in `minimap/policy.rs`,
    `window/geometry/policy.rs`, and the width-preset clamps.
- Also: `clamped_preview_width` violates its "≤ 1/3" rule when the available
  width is below 3·MIN. Either state that in its spec or fix it.

Exit: harnesses run in CI or a documented lane, and their counterexamples are
triaged.

**Status: K1 landed (2026-09-23, `consolidate-formal-verification-on-kani`).**
`#[cfg(kani)] mod kani_proofs` in `gtk-lush-widgets`, run by `make kani`
(pinned `KANI_VERSION=0.68.0`) and by the scheduled/manual
`.github/workflows/kani.yml`. `cfg(kani)` is a declared expected cfg in the
workspace lints. Results, Kani 0.68.0 / CBMC 6.11.0, this toolbox:

| Harness | Domain | Result | Time |
|---|---|---|---|
| `no_input_panics` | any `f64`, all three decisions | PROVED | 0.35 s |
| `whole_pixel_band_stays_inside_the_widget` | any `f64` slice, any `i32` height (the bin's `i32::clamp`) | PROVED | 0.42 s |
| `slice_lies_inside_content_on_whole_pixels` | `i32` pixels, overscan 0..=4096 | PROVED | 29.3 s |
| `slice_covers_the_visible_intersection_on_whole_pixels` | `i32` pixels, overscan 0..=4096 | PROVED | 176.9 s |
| `slice_containment_fails_for_general_f64` | finite `f64` | `should_panic`: counterexample found, as documented | 0.63 s |
| `resting_bin_never_requests` | any `f64` | PROVED | 0.33 s |
| `requests_are_at_least_epsilon` | any `f64` | PROVED | 0.08 s |
| `request_lands_exactly_on_whole_pixels` | `i32` pixels, `u16` shift | PROVED | 5.07 s |
| `request_landing_fails_for_general_f64` | any `f64` | `should_panic`: counterexample found, as documented | 0.12 s |

Whole lane: 9 harnesses, 0 failures, 4 min 11 s wall including the crate's
GTK dependency build. The two general-`f64` harnesses are **kept** as
`should_panic` counterexamples rather than removed, so a future rustdoc claim of
a broader domain has to confront them. The rustdoc of `viewport_slice`,
`classify_child_scroll`, and `outer_scroll_request` and the
`gtk-lush-viewport-slice` spec now state the whole-pixel domain; behaviour is
unchanged (design D3). The lane grew past one CI job's 30-minute cap once
phases 3–5 landed, so `scripts/kani-shards.py` now owns a five-shard table
(`widgets-geometry`, `widgets-slice-loop-rest`, `widgets-slice-loop-requests`,
`core-journal-and-write`, `core-second-writer`): `make kani` runs every shard,
`kani.yml` runs one per matrix job, and `make check-kani-shards` (in
`make check-policy`) fails when a harness matches no shard or several. The shard
times on GitHub runners are measured, and `widgets-geometry` is in the
pull-request gate (below, `harden-kani-lane-and-draft-token`). The editor-memory, minimap, window-geometry, and
`clamped_preview_width` harnesses listed above were not part of this change;
they landed in `extend-kani-to-pure-policies` (N2, below).

**Runner budgets and the pull-request gate (2026-09-23,
`harden-kani-lane-and-draft-token`).** `make kani KANI_MEASURE=<json>`
(`scripts/kani-shards.py run --measure`) records each shard's `cargo kani` wall
time, the peak resident memory of its largest descendant (per-child `wait4`
rusage), and every harness's `Verification Time:`; `kani.yml` always runs in
that mode, writes a job-summary table, and uploads one `kani-measure-<shard>`
artifact. Five `workflow_dispatch` runs on `ubuntu-latest` (4 vCPU, 16 GB,
Fedora 44 container), Kani 0.68.0:

- A `35920992670`: cold Kani install cache;
- B `35923346671`: warm install cache;
- C `35925626107`: warm install, `target/kani` cache added (cold);
- D `35927734943`: warm install, warm `target/kani` cache;
- E `35930757261`: the final run, warm install cache, `target/kani` cache
  removed (the shipped configuration).

| Shard | Gate | Wall A / B / C / D / E (min) | Peak A / B / C / D / E (GiB) | Job, longest (min) | Recorded budget |
|---|---|---|---|---|---|
| `widgets-geometry` | pull-request | 8.16 / 7.62 / 6.45 / 7.41 / 7.70 | 1.74 / 1.69 / 1.70 / 0.11 / 1.70 | 9.96 | 8.2 min, 1.8 GiB |
| `widgets-slice-loop-rest` | scheduled | 14.60 / 13.01 / 14.69 / 9.86 / 16.14 | 1.73 / 1.69 / 1.69 / 1.26 / 1.69 | 17.53 | 16.2 min, 1.8 GiB |
| `widgets-slice-loop-requests` | scheduled | 14.82 / 15.10 / 16.02 / 14.22 / 16.71 | 1.73 / 1.69 / 1.69 / 1.21 / 1.70 | 17.96 | 16.8 min, 1.8 GiB |
| `core-journal-and-write` | scheduled | 19.40 / 20.81 / 19.67 / 14.47 / 13.17 | 8.27 / 8.26 / 8.27 / 8.26 / 8.27 | 22.20 | 20.9 min, 8.3 GiB |
| `core-second-writer` | scheduled | 16.53 / 16.30 / 17.28 / 13.90 / 13.05 | 8.81 / 8.81 / 8.80 / 8.78 / 8.80 | 18.78 | 17.3 min, 8.9 GiB |

- The recorded budget in the shard table is the largest figure across the five
  runs, rounded up. The task asked for the larger of A and B; C and E only
  raise it (`widgets-slice-loop-rest`, `widgets-slice-loop-requests`,
  `core-second-writer`), so the table is at least that conservative.
- Every shard fits the margins that `make check-kani-shards` now enforces:
  25 minutes and 12 GiB per shard, and 15 minutes for a `pull-request` shard.
  **No shard was split, no solver changed, and no bound reduced** (the design's
  fit order was not needed). The job adds about 1.5–2 minutes around the shard
  (container, `dnf`, caches); the longest job, 22.2 minutes, is inside the
  30-minute cap.
- The peak is the Kani compiler's (about 1.7 GiB building GTK dependencies) for
  the widget shards and CBMC's for the core shards. With a warm target cache
  (run D) nothing is compiled, so the widget peaks drop to CBMC's own.
- The runner's CBMC is about 1.8x slower than the toolbox: the longest
  harness, `journal_invariants_hold_under_crashes`, took 835 s in run A against
  487 s locally, and `slice_covers_the_visible_intersection_on_whole_pixels`
  328 s against 177 s. Run-to-run CBMC variance on the runner is about ±1.5
  minutes per shard, which is why a single run is not a budget.
- **Kani install cache: adopted.** Keyed `kani-<KANI_VERSION>-fedora-44`; it
  holds `cargo-kani`, `kani`, `~/.kani`, and the nightly `cargo kani setup`
  installs through rustup (the bundle links to it). About 379 MB. Cold, the
  install took 19–22 s plus a 9 s save; warm, an 8 s restore and no install.
  The gain is small because `kani-verifier` downloads a prebuilt bundle rather
  than building from source; the cache is kept because it is version-keyed,
  small, and removes two network downloads from every job.
- **`target/kani` cache: rejected.** The five per-shard caches totalled about
  650 MB (90–189 MB each), inside the 5 GB limit, but a warm cache cut the
  `widgets-geometry` build share from 1.17–1.57 minutes to 0.18: a saving under
  1.5 minutes, below the 3 minutes the design required, and smaller than the
  runner's CBMC variance (the warm job D took 8.80 minutes against the
  cold-cache jobs' 7.61–9.96). The step was removed and its cache entries
  deleted.
- **Pull-request gate.** `kani.yml` now also runs on `pull_request` and on
  pushes to `main`, and those events run only the `pull-request` shards
  (`github-outputs` emits them as `pr-shards`): `widgets-geometry`, 9 harnesses.
  On pull request #41 only that job ran (run `35930740981`: 7.66-minute shard,
  9.18-minute job), while the dispatched run E still ran all five shards.
  `Kani Proof Harnesses (widgets-geometry)` is a **required check**
  (maintainer decision, 2026-09-23). `main` had no branch protection and no
  ruleset before this. The repository ruleset `main: Kani geometry proofs
  required` (id `23911547`) targets the default branch and has one rule: that
  status check must pass, and only the GitHub Actions app (integration
  `15368`) can report it. Repository admins bypass it, so direct pushes to
  `main` and release pushes keep working; in practice it gates pull requests.
  Deleting the ruleset undoes this. Failing
  first: on pull request #41, a scratch commit (never merged, then dropped from
  the branch) widened `viewport_slice`'s clamp by one pixel, and the
  pull-request run `35929586005` ran only `widgets-geometry` and failed it,
  with `slice_lies_inside_content_on_whole_pixels` reporting the counterexample
  `slice.top + slice.height <= content.max(0.0)`.
- **Harness modules are verification code.** A harness module must be named
  `kani_proofs.rs` and declared `#[cfg(kani)] mod kani_proofs;`.
  `.cargo/mutants.toml` excludes `crates/**/kani_proofs.rs`: `make mutants-list`
  had listed 171 mutants in the two harness modules (138 in
  `draft_service/kani_proofs.rs`, 33 in `write_protocol/kani_proofs.rs`), which
  no test build compiles, plus 1 in `draft_service/fixture.rs`, now excluded
  like its filesystem sibling. The scope went from 6,001 to 5,829 mutants,
  exactly 172, with no other file's count changing. `make
  check-workflow-boundaries` skips a gated `kani_proofs.rs` in its
  decision-logic and role-home rules and fails an ungated or orphaned one, so
  harnesses over `ui/**/policy.rs` (N2) need no ledger entry.

**The pure geometry and budget policies (2026-09-24,
`extend-kani-to-pure-policies`, N2).** Harnesses over five GTK-free policies,
each a `kani_proofs.rs` child of the checked module (so it reaches private
helpers without widening them), in two new shards. Local times are from the
final full-lane run (`make kani`, Kani 0.68.0 / CBMC 6.11.0, this toolbox, one
shard at a time); the runner budgets follow the table.

| Module | Harness | Domain | Result | Local time |
|---|---|---|---|---|
| `model/editor_memory` | `estimate_is_bookkeeping_when_evicted_and_floored_by_file_size_otherwise` | every `u64`, `Option<u64>`, `bool` | PROVED | 0.08 s |
| | `budget_never_selects_protected_or_bookkeeping_pages` | three pages, distinct ids in `0..3`, every `u64` | PROVED | 40.8 s |
| | `budget_selects_least_recently_used_first` | same | PROVED | 55.7 s |
| | `budget_stops_at_the_lower_watermark` | same | PROVED | 38.2 s |
| | `budget_outcome_matches_the_projected_total` (covers `WithinBudget`, `Converged`, `NoProgress`) | same | PROVED | 212.7 s |
| | `within_budget_selects_nothing` | same | PROVED | 34.8 s |
| | `ledger_totals_match_a_recomputation` | three upserts/removes on ids `{0, 1}`, every `u64` | PROVED | 40.1 s (262.7 s before the per-step full scan was replaced by the transitive `saturating_total` link) |
| | `ledger_crossing_flag_is_exact` | same | PROVED | 0.6 s |
| `ui/editor_page/minimap/policy` | `native_slider_fit_never_panics`, `marker_fit_never_panics`, `projected_fit_never_panics`, `native_slider_estimate_never_panics` | any `f64` and `i32` | PROVED | 0.2 / 1.1 / 1.5 / 5.1 s |
| | `min_height_expansion_never_panics_inside_its_band` | finite band and span, any `f64` minimum | PROVED | 98.5 s |
| | `min_height_expansion_panics_on_an_inverted_band` | finite, `lower > upper` | `should_panic`, as documented | 1.4 s |
| | `marker_bounds_stay_in_content_for_finite_f64` | finite `f64` | PROVED | 3.0 s |
| | `projected_fit_rejects_a_span_outside_the_band` | finite `f64` | PROVED | 4.0 s |
| | `projected_bounds_stay_in_content_on_whole_pixels` | integers, magnitude ≤ 2^20, minimum ≤ 2^16 | PROVED | 27.0 s |
| | `native_slider_stays_in_the_source_map_on_whole_pixels` | same | PROVED | 143.9 s |
| | `min_height_expansion_reaches_the_minimum_on_small_whole_pixels` | integers, magnitude ≤ 2^8, minimum ≤ 2^6 | PROVED | 93.8 s |
| | `projected_containment_fails_for_general_f64`, `native_slider_containment_fails_for_general_f64`, `marker_min_height_fails_for_general_f64` | fractional, magnitude ≤ 2^20 | `should_panic`, as documented | 6.8 / 7.3 / 4.6 s |
| `ui/window/geometry/policy` | `focus_mode_renders_no_secondary_surface`, `layout_never_renders_an_unrequested_surface`, `compact_layout_renders_at_most_one_surface`, `wide_layout_renders_every_requested_surface`, `sheet_presentation_matches_the_breakpoint` (covers sheet and pane) | every `i32` width, preset, intent | PROVED | 0.1–0.2 s each |
| | `breakpoint_is_monotone_and_bounded` | workspace width in [0, 440] sp | PROVED | 0.2 s |
| | `pane_shares_are_positive`, `shell_policy_never_panics` | every `i32` width, preset, intent | PROVED | 0.9 / 0.6 s |
| `ui/sidebar/width_preset` | `clamp_matches_the_spec_formula_and_bounds`, `clamp_is_monotone_in_window_width`, `percent_is_the_hint_fraction`, `index_round_trips`, `fraction_round_trips` | every preset, `i32`, `u32` | PROVED | 0.3 / 0.3 / 0.02 / 0.03 / 0.03 s |
| | `from_fraction_picks_the_nearest_preset` | every `f64` (nearness for magnitude ≤ 2) | PROVED after the fix | 8.1 s |
| `ui/markdown_preview/policy` | `preview_width_respects_the_floor`, `preview_width_is_at_most_a_third_above_three_sp`, `preview_width_is_the_floor_below_three_sp` (covers the floor winning), `preview_width_keeps_an_in_band_preference`, `preview_width_is_monotone_in_preference` | every `i32` preferred and available width | PROVED | under 0.2 s each |
| | `preview_width_is_not_always_a_third` | same | `should_panic`, as documented | 0.03 s |

Every `kani::cover!` was satisfied, so no proof is vacuous. Findings, each
triaged like a failing test:

- **Defect, fixed failing-first: a non-finite stored sidebar width meant
  `Large`.** `from_fraction_picks_the_nearest_preset` failed on the unchanged
  code (the `DEFAULT` assertion, and Kani's NaN-on-subtraction checks); the
  unit test `non_finite_stored_fraction_resolves_to_default` failed with NaN →
  `Large`. `from_fraction` now returns `Comfy` for any non-finite value (the
  key has no schema range, and GVariant text parses `nan` and `inf`).
- **Defect, fixed failing-first: the native-slider fit returned an infinite
  height.** `native_slider_fit_never_panics` found a raw slider and a source map
  both `f64::MAX` tall whose clamped edges were finite but whose difference
  overflowed; `native_slider_fit_never_returns_an_infinite_height` reproduced it
  (`height: inf`), and two finiteness guards fixed it. `make visual-geometry-smoke`
  passed (80 cases).
- **Precondition, recorded:** `expanded_to_min_height` panics in `f64::clamp` on
  an inverted band. Both callers exclude that, so it is proved on its
  precondition and the panic is kept as a `should_panic` harness; the spec and
  rustdoc say so.
- **The preview "≤ 1/3" rule keeps its floor (design D5).** The scratch proof of
  the unconditional rule failed with `preferred = 1073741824, available = 0`
  (counted as 1 sp, width 1). The rule is stated in `adaptive-editor-geometry`
  with its 3 sp exception, and `preview_width_is_not_always_a_third` pins it.
- **Tractability, by restructuring rather than by weakening:**
  - the budget harnesses did not finish in 20 minutes through
    `sort_unstable_by_key`'s pivot recursion, so selection now takes the
    least-recently-used remaining page per step (same prefix, pinned against a
    sorting reference by `least_recently_used_loop_selects_the_sorted_prefix`);
  - a second insert into the ledger's `BTreeMap` exhausted 20 GiB, so the
    accounting moved into a private `ResidencyTotals` value the ledger drives,
    proved over a fixed-array record set that displaces records as the map
    does (the map is trusted).
- **A bound reduced, stated with the property it weakens:** the minimum-height
  guarantee did not finish in 30 minutes at 2^20 (nor 15 at 2^12), through a
  fit or on the helper, so it is proved on `expanded_to_min_height` at 2^8 /
  2^6 and sampled to 2^20 by the unit test
  `expanded_to_min_height_reaches_the_minimum_on_whole_pixels`. Containment
  keeps the 2^20 domain.
- **Whole pixels at the policy boundary (maintainer decisions, design D8 and
  D9).** The preview clamp, the width presets, the shell geometry, and the
  local-history viewer share became integer-only; the split-view fraction is
  formed once in `geometry::execution::split_fraction`, unit-tested finite and
  in (0, 1]. The preview harnesses fell from up to 12 minutes each (CaDiCaL on
  the `f64` multiply and floor) to under a second, and `from_fraction` from
  82 s to 8 s. The suspected `3k → k - 1` flooring of the old preview form was
  unreachable for `i32` (the in-band harness had proved the `f64` form), and
  the comparison form of `from_fraction` agrees with the nearest-delta form
  everywhere except that form's own `f64::EPSILON` tie band, where it had
  said `Comfy` (`tests/properties/width_preset.rs`). The geometry and budget
  policy modules deny `clippy::float_arithmetic`, and rule 10 of
  `make check-workflow-boundaries` fails a listed module or a new geometry
  `policy.rs` without the deny — proved failing first on the real tree.
- **The whole-pixel enforcement, hardened (design D10).** An adversarial review
  found that both layers could be walked past: a reasoned `expect` on an
  `impl`, an inline `mod`, or a `mod x;` line; a child file's own inner
  `expect`; a `cfg_attr` or group-level (`restriction`) lowering; a module-level
  inner `allow`, which Clippy's `allow_attributes` ignores (re-verified with a
  scratch crate; the simplify pass had wrongly dropped rule 10's scan for it);
  float arithmetic by method call (`mul_add`, `powi`, `sqrt`, `midpoint`, …),
  which `float_arithmetic` does not see; and a deny that counted inside a block
  comment. Six of the seven modules now **forbid**
  `clippy::float_arithmetic` and `clippy::disallowed_methods` (the root
  `clippy.toml` lists the float methods, allowed workspace-wide), which rustc
  lets nothing beneath lower. The minimap keeps the pair as `deny` with a
  recorded ceiling of **10** admitted functions. Rule 10 now reads
  comment-stripped code, scans child files, rejects every lint-lowering
  attribute but a function-level `expect`, and checks the convention's table
  against its own list; all 25 escape fixtures are findings, 20 of which the
  previous rule passed. Three exceptions were removed, each against a dense
  equivalence test with the replaced `f64` form: `format_bytes` (integer
  tenths, ties to even; identical below 2^53 bytes), the minimap's wide-editor
  ratio (`map * 5 > editor`; identical for every `i32` pair), and
  `MinimapMarkerBounds::height` (the subtraction moved to its one cairo
  caller). Focus Mode's `readable_column_margin`, an unlisted whole-pixel
  decision, moved into `ui/window/focus_mode/policy.rs` on Pango units
  (identical for every `i32` input). The minimap's marker lane widths stay
  fractional and admitted; making them whole-pixel would change what is drawn,
  so it is recorded as a maintainer option. No harnessed function changed.
  **Option taken (2026-09-25, `integer-minimap-marker-lanes`):**
  `marker_lane_width` and `marker_lane_x` now return whole pixels, rounded to
  the nearest pixel (8 / 7 / 5 / 4 px lanes on the 8 px strip, at most 0.44 px
  from the fractional edges), with the one `f64` conversion at the cairo call
  in `projection_execution.rs`; both admissions are gone and the minimap's
  ceiling is **8**.

Mutation scope (`make mutants-list`, 5,919 → 5,919 mutants): `ui/markdown_preview/policy.rs`
177 → 188, a **gain from zero** (the clamp had 0 mutants in
`ui/window/preview.rs`); `ui/window/geometry/policy.rs` 81 → 66, because the
integer shares replaced the `f64` fraction arithmetic and its dead
rebased-properties floor, and the properties quarter became a divisor
(`width / 4`) instead of a percentage; `model/editor_memory.rs` 43 → 50, from the selection
loop and `ResidencyTotals`; `ui/editor_page/minimap/policy.rs` 412 → 411 (the
defect guards added some, and `gtk_f64_to_milli` moved into the minimap's
coordination adapter); `ui/window/local_history/policy.rs` 92 → 92. No
`kani_proofs.rs` mutant is listed. A focused run (`scripts/run-mutants.sh full`
with `MUTANTS_RE` over `ui/window/geometry/policy.rs`, `model/editor_memory.rs`,
the two preview-width functions, `fit_native_slider_to_source_map_bounds`, and
`parent_relative_dialog_axis_size`) left **0 missed**: 235 caught, 16 unviable.
It first needed a pre-existing blocker fixed: `cargo-mutants` builds
`--package lushtext-core`, and the `persistent_json_format` integration test
uses the `test-utils`-gated filesystem fixture, so the unmutated baseline did
not compile; that target now declares `required-features = ["test-utils"]`,
which workspace test runs still satisfy.

**Runner budgets.** Four `workflow_dispatch` runs of `kani.yml`: `36052583128`
(A) and `36054671084` (B) on the first form of the change, `36059814296` (C) and
`36061831286` (D) on the final, whole-pixel form.

| Shard | Harnesses | Gate | Wall A / B / C / D (min) | Peak (GiB) | Recorded budget | Local |
|---|---|---|---|---|---|---|
| `core-memory-policy` | 8 | scheduled | 14.86 / 16.15 / 13.05 / 15.05 | 8.9–8.91 | 16.2 min, 9.0 GiB (all four; the harnesses did not change) | 11.1 min, 8.91 GiB |
| `core-geometry-policies` | 34 | **pull-request** | 15.15 / 15.73 / 13.51 / 12.49 | 2.17–2.18 | 13.6 min, 2.2 GiB (C and D; the rewrite changed its harnesses) | 7.45 min, 2.35 GiB |

- One shard was projected over the 25-minute margin from the first local times
  and the runner's 1.8x factor, so the design's split came first: the memory
  harnesses (dominated by the ledger and the outcome harness) and everything
  else.
- `core-geometry-policies` measured 13.6 minutes at most on the final form, within
  the 15-minute pull-request margin, so it joins `widgets-geometry` in the
  pull-request gate (design D7). It was not a required check at first; on
  2026-09-25 the maintainer approved making it one, and the ruleset
  `main: Kani geometry proofs required` (id `23911547`, integration `15368`,
  admins bypass) now requires **both** `Kani Proof Harnesses (widgets-geometry)`
  and `Kani Proof Harnesses (core-geometry-policies)`.
- Runs C and D also re-measured the older shards on the runner.
  `core-journal-and-write` reached 21.12 minutes (recorded 20.9) and
  `core-second-writer` 17.39 (recorded 17.3), with no change to their
  harnesses: runner variance, as the phase-2 note on ±1.5 minutes predicts.
  Their recorded budgets were raised to 21.2 and 17.4 minutes, and their
  `measured_in` now names all seven runs.
- Local full lane (`make kani`, all seven shards, one heavy job at a time):
  74 harnesses, 0 failures, about 66 minutes.

### Phase 3 — ViewportSliceBin closed-loop model (Kani)

This is a state-machine model:

- **State:** outer value, and per bin the origin, content height, inset,
  published offset, child value, anchor, pending intent, and pending delta.
- **Step:** it calls the real `viewport_slice` and `outer_scroll_request`,
  with the child as an adversarial envelope drawn from the ledger.
- **Scope:** N ∈ {1, 2, 3} bins, integer abstraction (sound because
  allocations are integer and `f64` add/sub is exact below 2^53).
- **Properties:**
  - fixed point at rest within 2 frames;
  - no oscillation for any N;
  - request fidelity, including outer clamping, rounding, and the band-height
    jump when t crosses 0;
  - liveness: every request is honoured or clamped;
  - render fidelity.
- Also: the concurrent-request double-count across bins.

Candidate follow-on: the adaptive-shell breakpoint loop in
`window/geometry/policy.rs`.

**Status: complete (K4, 2026-09-23, `consolidate-formal-verification-on-kani`).**
The step model is `slice_loop` in `crates/gtk-lush/widgets/src/kani_proofs.rs`.
Each allocation calls the real `viewport_slice`, `whole_pixel_band`, and
`classify_child_scroll` in the order `ViewportSliceBin::size_allocate` does,
and applies the bin's own publish / learn-inset / write-back / defer / request
bookkeeping. The child is `kani::any()` restricted only by `kani::assume`
clauses citing ledger axioms (A4–A13). No widget code changed. Results, Kani
0.68.0 / CBMC 6.11.0, this toolbox:

| Harness | Scope | Result | Time |
|---|---|---|---|
| `slice_loop_rests_with_one_bin` | N=1, no input | PROVED: fixed point within two allocations, no oscillation, drawn row = intended | 37.5 s |
| `slice_loop_rests_with_two_bins` | N=2 | PROVED | 154.9 s |
| `slice_loop_rests_with_three_bins` | N=3 | PROVED | 328.7 s |
| `slice_loop_honours_a_request_with_one_bin` | N=1, one request | PROVED: lands where the re-slice republishes the child's value, or clamps at an end, within two frames | 87.8 s |
| `slice_loop_honours_a_request_with_two_bins` | N=2 | PROVED | 366.3 s |
| `slice_loop_learning_frame_request_beyond_the_inset_is_honoured` | first allocation, divergence > inset + 1 | PROVED | 35.6 s |
| `slice_loop_learning_frame_request_within_the_inset_is_erased` | first allocation, divergence ≤ inset | `should_panic`: counterexample, the recorded learning-frame residual | 13.3 s |
| `slice_loop_one_reconfiguring_allocation_leaves_the_outer_alone` | one allocation with a geometry correction and a settle within it | PROVED | 17.2 s |
| `slice_loop_two_reconfiguring_allocations_can_move_the_outer` | two consecutive such allocations | `should_panic`: counterexample, a new residual | 18.8 s |

Envelope assumptions narrower than the ledger, recorded as the ledger requires:
the child's content height does not depend on the outer position or on which
rows are realized (A12 holds only approximately; drift is modelled as a
reconfiguring child); a settle happens only in an allocation whose geometry
the child corrected (A7) and never exceeds that correction (A8); a settle does
not survive into a stable-geometry frame (A8, modelled literally: a held settle
re-anchors on the published offset); only a bin whose band is non-zero can
request (A5). Integer abstraction as above; the landing lemma it relies on is
`request_lands_exactly_on_whole_pixels` (phase 2).

**Both residuals are decided: recorded, not fixed** (design D6). Each is a
real counterexample of the model, and neither is reachable through any real
consumer, so no failing-first widget test can be written for either:

- *Learning-frame residual.* A request applied in the very first allocation,
  within the inset the bin is learning, is indistinguishable there from the
  learning-frame settle (~3px measured on a `navigation-sidebar` list) and is
  erased (A9). Forwarding it instead would scroll `child - viewport_top`
  (~58px) and hide the header on first show. Reachability evidence: the phase-0
  instrumentation of 48 widget tests saw 39 requests, **0 settles and no
  `Defer`**, and no request in a learning frame; ledger A8 records that the
  discriminator cannot be isolated by a probe. Kept as the `should_panic`
  harness above, which fails the day a change makes the case honoured or
  widens it.
- *Two consecutive reconfiguring allocations* (found by K4). Two allocations
  that each correct the child's geometry and each settle within their own
  correction can add up to a divergence larger than the second correction;
  the bin then classifies it as a request and scrolls the chrome above the
  bin away. Reachability evidence: a settle needs the child to re-estimate
  its content height, and both real consumers (the LushText workspace tree
  and the GTK Lush adoption lab) use uniform single-line rows, whose estimate
  never corrects; the phase-0 instrumentation saw no settle at all.
  **Candidate fix, evaluated in the model only:** while a held divergence
  exists and the geometry is still moving, bound the settle by
  `shift + |held − published|` rather than `shift`. With that change the model
  proves `slice_loop_two_reconfiguring_allocations_can_move_the_outer`
  (63.0 s) and keeps the one-bin rest, request, learning-frame, and
  one-reconfigure harnesses proved. It widens what is deferred, so a genuine
  request made while a settle is held would wait one more allocation; that
  trade-off and a real-GTK failing-first test are what adopting it needs.

**Extended by `extend-closed-loop-geometry-verification` (2026-09-25).** The
two items this phase left open are closed, the A7/A8 settle envelope was
revisited against real consumers, and both in-Kani attempts at an unbounded
claim were made. Kani 0.68.0 / CBMC 6.11.0, this toolbox, times per harness
from one `cargo kani` run of the final model while other lanes shared the
machine. The anchor model made the slice-loop shards slower, so they are split
into six (`widgets-slice-loop-rest`, `-rest-three`, `-requests`,
`-requests-two`, `-pairs`, `-unbounded`) to stay inside the runner margins.
Measured on `ubuntu-latest` in dispatched runs 36136602024 and 36139028016
(max of the two, minutes / peak GiB): rest 11.8 / 1.7, rest-three 13.2 / 1.7,
requests 7.1 / 1.7, requests-two 14.8 / 1.7, pairs 14.7 / 2.0, unbounded
14.4 / 1.7, `core-shell-geometry` 10.9 / 2.6; every older shard stayed inside
its recorded figure (`core-journal-and-write` 20.4, `core-geometry-policies`
13.4). Local times per harness:

| Harness | Scope | Result | Time |
|---|---|---|---|
| `slice_loop_two_simultaneous_requests_do_not_add_up` | N=2, both bins request in one frame (A4, A5) | counterexample on the pre-fix model (outer at the sum); PROVED with anchored forwarding | 442 s |
| `slice_loop_viewport_resize_leaves_the_outer_alone` | N=1, rest, then any viewport height 40–200 px | PROVED | 61 s |
| `slice_loop_forwarding_a_published_anchor_settle_moves_the_outer` | the same on the pre-fix bin | `should_panic`: the outer jumps | 100 s |
| `slice_loop_request_coinciding_with_a_resize_is_erased` | a request in the frame of a resize | `should_panic`: the recorded residual | 42 s |
| `slice_bin_allocation_touches_only_its_own_bin` | L1, L2 | PROVED | 35 s |
| `slice_bin_decision_depends_only_on_its_own_inputs` | L3 | PROVED | 89 s |
| `slice_bin_rests_from_any_origin` | L4, up to 400 px above and below | PROVED | 37 s |
| `slice_bin_rests_after_any_outer_jump` | L4 | PROVED | 55 s |
| `slice_bin_honours_a_request_from_any_origin` | L4 | PROVED | 250 s |
| `slice_loop_rests_with_{one,two,three}_bins` | as K4, on the anchor model | PROVED | 67 / 339 / 577 s |
| `slice_loop_honours_a_request_with_{one,two}_bin(s)` | as K4 | PROVED | 170 / 617 s |
| `slice_loop_learning_frame_*`, `slice_loop_{one,two}_reconfiguring_*` | as K4 | unchanged (proof / `should_panic` residuals) | 40 / 19, 15 / 27 s |

**Two bins requesting in one frame (N4, second half).** Predicted by code
reading and confirmed by Kani on the pre-fix model: every bin measures its
request against the same pre-move outer value, and each idle added its delta to
the value the previous bin's idle had already moved, so the outer landed at
`outer₀ + d_A + d_B`. Concrete playback: viewport 40, bin contents 90 and 84,
outer 147; bin 0 asks for value 1 (δ −126), bin 1 for 8 (δ −9); the outer landed
at 12 = 147 − 126 − 9 instead of bin 1's 138. Failing first in real GTK:
`gtk_lush_adoption::test_adoption_two_slice_bins_requesting_in_one_turn_do_not_add_up`
(two bins with the boundary mid-viewport, `scroll_to` in both lists in one turn:
the outer settled at 6855 and the second list's row was off screen). The fix
(design D2), model-checked first: the first request of a batch records the outer
value it was measured against and the idle sets `anchor + pending`. Within-bin
accumulation is unchanged. With it the harness is a proof and every earlier
slice-loop harness kept its result on that model (two-bin 284 s; one/two/three-bin
rest 54/192/515 s; one/two-bin request 109/474 s; learning-frame 39/19 s;
reconfiguring 27/26 s). LushText path: `scan_execution.rs` calls
`select_and_scroll_to` from a per-section timeout, so two sections refreshed in
one turn can each request; no existing test-utils surface drives two sections'
refreshes into one turn without a new seam, so the adoption-lab fixture (a real
GTK Lush consumer) is the reproduction (task 2.4).

**The A7/A8 settle envelope, revisited.** The A7 probe had measured 4.42 px of
value per pixel of page change after a host move, contradicting A8's "a settle
is bounded by the correction that caused it", which K4 used as an envelope.
Instrumenting the 118 slice-bin widget tests headless (every allocation's
published offset, the child's value, the page and upper before and after the
child's allocation, and the decision) gave 1 115 allocations, 39 requests, 217
child-corrected allocations whose every divergence lay within the correction,
and **no page change at a non-zero offset in the whole suite**: the A7
amplification needs a host page change after a host move, which the suite never
made. Targeted experiments made it: after any outer scroll of 100–7000 px, a
600 → 450 px viewport moved the adoption-lab list's value by ≈ 25 % of the
offset (−6 … −1760 px), a maximize after a 3000 px scroll moved it +4664 px, and a
CSS inset change mid-content moved it −79 px for a 24 px correction; in
LushText's sidebar a 665 → 400 px change after a 9000 px scroll moved it 9 px.
The bin forwarded each as a request, so the outer scroller jumped. **Verdict:
reachable in real consumers**, through the bin's own page changes: its publish
is a host move whose `value-changed` the list sees before it is allocated at the
new value, which leaves the anchor stray (A20, pinned by a probe), and a later
page-only change re-derives the value along it while `reconfigure_shift` is zero.

The model was widened to what GTK does where it matters: the child carries an
explicit anchor (A7), stray after a publish (A20), and a stray anchor
re-derives the value **anywhere** in the child's range once the page differs
from the one it was set at; the A8 bound applies only to the child's own
estimate correction. One narrowing is recorded: an anchor inside the view
(after a request or a post-allocation announcement) is assumed to keep the
value on a page change, where GTK moves it by up to the page change times an
alignment in `[0, 1]`. A first form modelled that move exactly
(`P − (P − v₀) × page / page₀`); its symbolic division tripled the slice-loop
times (the two-bin request harness took 61 minutes) and three harnesses then
failed only on that interplay, so the frames after such a page change are the
model's claims, not GTK's (the padded clipped-row widget test forwards −7 px of
it after a reveal near the header, and comes to rest).
On the pre-fix classification the widened model finds the jump
(`slice_loop_forwarding_a_published_anchor_settle_moves_the_outer`, kept as a
`should_panic` counterexample). Failing first in real GTK:
`gtk_lush_adoption::test_adoption_slice_bin_keeps_the_outer_still_when_the_viewport_height_changes`
(3000 → 2256 at a 450 px viewport) and, in LushText,
`workspace_tree_virtualization::test_a_sidebar_height_change_after_scrolling_keeps_the_scroll_position`.
The fix, model-checked first
(`slice_loop_viewport_resize_leaves_the_outer_alone`): the bin re-announces the
value after the child's allocation whenever its publish moved it (A20: the list
then anchors inside its view; this alone left a +5 px drift), and the
crate-private `classify_child_scroll_in_frame` writes back, never forwards, a
divergence after an emitting publish (A9: no request can follow it) or after a
page/upper change the bin made under an anchor it set. The public
`classify_child_scroll` contract is unchanged. **New residual, pinned**
(`slice_loop_request_coinciding_with_a_resize_is_erased`, `should_panic`): a
child request applied in the very allocation of such a page change is erased.
Reachability: it needs a `scroll_to` in the exact frame of a window resize after
an outer scroll; no test or user flow was found that does it. Candidate fix if
it matters: re-anchor before the child's allocation instead, which needs the
list's own rows to be realized at the new value first.

Two more defects surfaced on the way, each failing first:

- **A request in a scrolled-past bin was a no-op.** The band never shrank at the
  bottom edge, so a bin the viewport had left still showed its child a full
  viewport of its last rows, and `scroll_to` of one of them asked for nothing.
  Rendered-row tests had hidden it by counting realized rows; A10 was wrong
  (mapped does not mean drawn; now pinned by a probe), and last-row assertions
  now intersect mapped rows with the viewport (`drawn_labels`). Failing first:
  `workspace_tree_virtualization::test_two_sections_each_above_the_cap_render_completely`
  (hardened) and
  `gtk_lush_adoption::test_adoption_slice_bin_honours_a_request_in_a_bin_scrolled_past`.
  Fix: the band is what shows at both edges, one pixel plus the learned inset at
  the nearest edge when nothing does (never zero, A5), and a full viewport's band
  until a non-zero page has revealed the inset (otherwise an off-screen bin
  learned its inset one pixel per frame). **Residual:** the one row covering that
  pixel — GTK's `scroll_to` treats a row that covers its whole view as already
  visible. It is GTK scroll logic, outside the model's adversarial child, so it
  is recorded here and in the widget CHANGELOG rather than pinned by a harness.
- **A late re-slice on an outer page change.** `GtkViewport` delivers
  `notify::page-size` after allocating its child (A19, pinned by a probe), so
  the bin's `queue_allocate` from that handler was pending while the frame was
  drawn (`Trying to snapshot GtkLushViewportSliceBin ... without a current
  allocation` on maximize in `workspace_tree_virtualization`). The bin now
  re-slices from an idle.

- **A snapshot without a current allocation on maximize.** Maximizing and
  unmaximizing a LushText window with the sidebar scrolled printed `Trying to
  snapshot GtkBox ... without a current allocation` for the sidebar's
  `sections_box` (found by the A7/A8 experiments; the window's own
  allocation-time writes were ruled out by elimination). A re-slice reaches the
  bin through `gtk_widget_ensure_allocate`, because its ancestors keep their
  sizes; the new band moves the list's anchor, the list rebinds rows, and their
  resize leaves ancestors GTK only walked through marked until the next layout
  pass, while `AdwBreakpointBin` snapshots its child inside its own allocation
  when its breakpoint changes. Failing first:
  `workspace_tree_virtualization::test_maximize_round_trip_while_scrolled_keeps_the_sidebar_allocated`.
  Fix: a re-slice marks the ancestor chain for allocation (to the outer
  scroller inside layout, to the root outside), and the bin allocates its child
  once more after a re-announcement or write-back, so it returns with the child
  allocated.

**Unbounded attempt 1: loop contracts — failed on resources.**
`slice_loop_rest_persists_for_any_number_of_frames` (`while kani::any()` over
resting frames, invariant "the rested model is unchanged") and
`slice_loop_spaced_requests_stay_honoured_for_any_number_of_requests` (body:
one admissible request plus two resting frames; invariant: the rest set R — at
rest, the child and the published offset on the band top, the inset learned, the
anchor inside the view — plus `on_entry` equalities for the geometry) compiled
under `-Z loop-contracts` with the crate features above. Kani accepted both
contracts; CBMC did not finish either:

- rest persists, whole-struct invariant (`model == rested`): after 20 s of
  symbolic execution, 8 109 VCCs (517 after simplification) and 502 s of SSA
  conversion, "CBMC appears to have run out of memory";
- rest persists, field-wise invariant (to avoid the derived comparison's own
  loop): 7 502 VCCs (517 after simplification), then "Solver ran out of memory
  during propositional reduction" under a 25 GB address-space cap;
- spaced requests: symbolic execution had not finished after 80 minutes.

The inductive step havocs the whole model, so the encoded body of `frame` is
the fully symbolic step (arbitrary geometry, anchors, and the anchor division)
rather than the constrained one the bounded harnesses see. Stronger invariants
constraining every field, `loop_modifies` restricted to the bins, or a smaller
per-bin domain are the untried workarounds. The two harnesses are not in the
lane (a failing harness cannot be), and no claim rests on them. Their text, for
rerunning the attempt:

```rust
#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_rest_persists_for_any_number_of_frames() {
    let mut model = slice_loop::Loop::<1>::any();
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    kani::assume(model.at_rest());
    let (outer, child, published) = (model.outer, model.bins[0].child, model.bins[0].published);
    #[kani::loop_invariant(
        !model.bins[0].needs_allocation && !model.bins[0].idle_scheduled
            && model.bins[0].deferred.is_none() && model.outer == outer
            && model.bins[0].child == child && model.bins[0].published == published
    )]
    while kani::any::<bool>() {
        model.frame(slice_loop::resting_child);
    }
    assert!(model.outer == outer && model.bins[0].child == child);
}
```

(the spaced-requests form wraps one admissible request and two resting frames
in the same `while kani::any()`, with the rest set R and `on_entry` equalities
for the viewport, content, and inset as the invariant.)

**Unbounded attempt 2: bin independence — the claim carried within bounds.**
The argument (design D9), with the harnesses it rests on. Content heights are
fixed (the A12 envelope), and every step is the model's, so the claims hold on
its per-bin domain: content 0–400 px, inset 0–10 px, viewport 40–200 px, up to
400 px of other content above and below a bin (L4), whole pixels.

- **L1, frame locality** (`slice_bin_allocation_touches_only_its_own_bin`):
  allocating bin `i` changes no other bin and not the outer value, from any
  state two bins reach in a frame with reconfiguring children.
- **L2, single writer** (same harness, ghost `outer_writes`): only the
  forwarding idle writes the outer value.
- **L3, locality of the decision**
  (`slice_bin_decision_depends_only_on_its_own_inputs`): bin 1's allocation is
  a function of its own state, its viewport top (`outer − origin`), and the
  viewport height; a model whose other bin differs and whose outer differs by
  the same amount as the origin gives bin 1 the same state (its request anchor,
  an absolute outer value, shifted by exactly that amount).
- **L4, one bin anywhere** (`slice_bin_rests_from_any_origin`,
  `slice_bin_rests_after_any_outer_jump`,
  `slice_bin_honours_a_request_from_any_origin`): one bin at any origin in any
  outer range rests within two frames without moving the outer, rests again
  within two frames at an arbitrary jumped outer value, and honours a request.
- **L5, simultaneous requests** (`slice_loop_two_simultaneous_requests_do_not_add_up`):
  two requests in one frame end at the last applied one. With anchored idles
  every forwarding idle of a frame performs an absolute `set_value(anchor +
  delta)` from the same anchor, so k simultaneous requests reduce to the last
  applied one by induction over the FIFO idles.

**Composition.** With no request, no idle runs (a bin forwards only on a
divergence, and by L4 a resting bin has none), so by L2 the outer value is
constant; by L1 and L3 each bin then evolves exactly as a one-bin loop with a
constant viewport top, which L4 covers: **any number of bins rests within two
frames and never oscillates**. A request, or a user scroll, is an outer jump
for every other bin (L1–L3), which L4 covers again; the requester's own outcome
is L4's request harness, and several requests in one frame reduce to the last
by L5. **Not covered:** the recorded residuals (learning frame, two consecutive
reconfiguring allocations, a request coinciding with a resize, the off-screen
edge row); geometry outside the per-bin domain; and an outer jump that arrives
while a bin is still settling (L4 jumps from rest; the bounded two- and
three-bin harnesses cover interleavings only at their own size). The claim is
"any number of bins within the per-bin bounds", not "any geometry".

**Second `child.allocate` pass (`harden-gtk-lush-widgets-geometry`).** Auditing
`ViewportSliceBin::size_allocate`'s second `child.allocate` pass (`Loop::allocate`
with `second_alloc_guarded`, verified against `second_alloc_guarded = false` via
`slice_loop_one_reconfiguring_second_alloc_unguarded_moves_outer` and
`slice_loop_one_reconfiguring_second_alloc_request_is_honoured`) caught two
bugs in the second pass:

1. **Pre-fix missing frame guard:** releasing `self.allocating` before the second
   `child.allocate` routed a child reconfigure settle (`reaction.second_settle`)
   through `child_adjustment_moved` with `reconfigure_shift = 0.0`, letting
   one reconfiguring allocation move the outer scroller (Kani counterexample in
   18.54 s; failing-first GTK widget test
   `gtk_lush_adoption::test_adoption_slice_bin_second_allocate_reconfigure_settle_does_not_scroll_outer`).
   Keeping `self.allocating` true across the second pass and routing any
   `!inset_changed && !inset_changed_2` change through
   `classify_child_scroll_in_frame` fixes it.
2. **Combined pass-1 + pass-2 shrink bound (`slice_loop_one_reconfiguring_allocation_leaves_the_outer_alone`):**
   after adding Pass 2 to the model, Kani found a second counterexample in
   35.59 s (`viewport = 62`, `content = 139`, `outer = 93`, `published = 69`,
   Pass 1 `upper_correction = -10`, Pass 2 `second_upper_correction = -10`,
   `second_settle = -10`, `settled_2 = 57`): Pass 1's `Settle` write-back
   clamped `vadjustment.value` to `upper_1 - page = 67`, Pass 2 shifted `57`,
   and comparing `|57 - 69| = 12` against `reconfigure_shift_2 = 10` alone
   forwarded `-12` as a request because `published` (`69`) predated Pass 1's
   shrink. Passing `reconfigure_shift + reconfigure_shift_2` into Pass 2's
   `classify_child_scroll_in_frame` and modelling GTK `Adjustment::set_value`
   clamping on `Settle` write-backs verified `widgets-geometry` (11/11, 4.57 min,
   1.34 GiB peak RSS) and all six `widgets-slice-loop-*` shards locally:
   `widgets-slice-loop-requests` (9/9, 16.61 min, 1.58 GiB peak RSS),
   `widgets-slice-loop-rest` (2/2, 6.67 min verification, 1711 MiB envelope peak),
   `widgets-slice-loop-rest-three` (1/1, 9.05 min verification, 1720 MiB envelope peak),
   `widgets-slice-loop-requests-two` (1/1, 9.92 min verification, 2508 MiB envelope peak),
   `widgets-slice-loop-pairs` (3/3, 18.49 min verification, 3088 MiB envelope peak),
   and `widgets-slice-loop-unbounded` (6/6, 8.68 min verification, 2080 MiB envelope peak);
   dispatched CI runs `46166266999` and `46166269918` passed five of the six
   (`13.2`–`22.3` min) while `widgets-slice-loop-pairs` hit the 30 min job cap
   and was split into `widgets-slice-loop-pairs` (`2` harnesses) and
   `widgets-slice-loop-pairs-two` (`slice_bin_decision_depends_only_on_its_own_inputs`),
   both carrying `PENDING DISPATCH (owed by harden-gtk-lush-widgets-geometry)` in
   `scripts/kani-shards.py` for CI re-measurement.


#### The adaptive-shell breakpoint loop (N3)

The shell's second closed loop — allocated width → derived layout →
properties breakpoint threshold and Adwaita breakpoint state → rendered
surfaces → allocated width — now has a Kani step model,
`crates/lushtext-core/src/ui/window/geometry/kani_proofs.rs`
(`extend-closed-loop-geometry-verification`, design D4/D5). It drives
production logic: the reconciliation decision `sync_secondary_surfaces` and
`sync_properties_breakpoint` used to make and apply in one place is now the
pure `plan_shell_reconciliation(RenderedShellState, AdaptiveShellLayout,
installed_threshold) -> ShellReconciliation` in `geometry/policy.rs`
(integer-only, no toolkit imports; `execution.rs` applies its writes in the old
order, and focus restoration stays there). Five characterization tests written
before the move, plus an exhaustive check of the plan against the
pre-extraction branches over 14 976 combinations, and the 80 shell-geometry
widget tests pinned it as behaviour-preserving; `cargo mutants` on `policy.rs`:
80 mutants, 69 caught, 11 unviable, 0 missed (66 predate the plan; the matrix's
old 81 was the `f64` form). The model calls the real
`derive_adaptive_shell_layout` and `plan_shell_reconciliation`, mirrors
`size_allocate`, the settle completion, and the notify handlers for
`layout-name`, workspace `show-sidebar`, and `collapsed`, and restricts Adwaita
only by clauses citing the new axioms A14–A18 (all pinned by probes):

- A14: `max-width: N sp` holds iff the allocated width in px ≤ N × s,
  inclusive, s = `gtk-xft-dpi` / 98304 from {1, 1.25, 1.5, 2};
- A15: `set_condition` does nothing synchronously; conditions are
  re-evaluated in the allocation it schedules;
- A16: setters apply inside the bin's allocation, after its child's; unapply
  restores the add-time value; a direct switch between two breakpoints setting
  one property runs unapply-old, one write of the new value, apply-new (never
  the add-time value in between);
- A17: `show-sidebar` and `collapsed` never change the toplevel width;
- A18: the window minimum is its `width-request` (640 px) and only the
  last-added matching breakpoint applies (LushText adds properties, workspace,
  then the Open-button one).

Local run, Kani 0.68.0 / CBMC 6.11.0, one CBMC at a time: 474 s wall, peak
2.65 GiB.

| Harness | Domain | Result | Time |
|---|---|---|---|
| `shell_loop_settles_at_a_stable_width` | widths 640–2560 px, every preset, intent, and compact slot, s ∈ {1, 1.25, 1.5, 2}, cached threshold 0–4096, arbitrary start, 3 allocations and a settle | PROVED: fixed point, and one more allocation changes nothing | 48.7 s |
| `shell_loop_sweep_does_not_flap` | 3 monotone widths either way from rest, 4 allocations | PROVED | 82.5 s |
| `shell_loop_preserves_requested_visibility` | compact width then wide, from rest | PROVED | 39.0 s |
| `shell_loop_layout_agrees_with_policy_at_rest` | as settles | PROVED | 43.5 s |
| `shell_loop_allocation_never_persists` | from rest, one allocation | PROVED: the settings-write ghost stays 0 | 12.5 s |
| `shell_loop_workspace_collapses_with_its_breakpoint` | as settles | PROVED | 31.0 s |
| `shell_loop_layout_is_stable_under_its_own_compact_slot` | step lemma | PROVED | 0.7 s |
| `shell_loop_layout_setter_flaps` | the pre-fix properties setter | `should_panic`: flaps | 145.0 s |
| `shell_loop_open_button_breakpoint_uncollapsed_the_workspace` | the pre-fix Open-button breakpoint | `should_panic`: uncollapses | 31.9 s |

Every required `kani::cover!` is reached: pane↔sheet transition, compact slot
handed to properties, collapsed workspace, threshold reinstall (and the
Open-button breakpoint current). Two counterexamples, both reachable in real
GTK, were fixed failing-first:

1. **The properties layout setter flapped.** Under text scale (the
   `(T, T·s]` px band), and at scale 1 when the workspace breakpoint took over
   and the setter's add-time `pane` was restored, one allocation changed
   `layout-name` twice. Failing first:
   `shell_geometry::test_large_text_breakpoint_never_flips_the_pane_to_the_sheet`
   (Large Text, 1500 px). Fix: the properties breakpoint has no setter; its
   `apply`/`unapply` signals run `sync_secondary_surfaces`, so the plan is the
   only writer.
2. **The Open-button breakpoint uncollapsed the workspace** at text scale ≥ 1.6
   at the narrowest windows (A18: only the last-added matching breakpoint
   applies). Failing first:
   `shell_geometry::test_doubled_text_scale_keeps_the_workspace_collapsed_at_the_minimum_width`
   (scale 2, 700 px, then switching 2.0 → 1.5 → 2.0 at a fixed width). Fix: the
   Open-button breakpoint also sets `collapsed = true` (every width matching
   400 sp matches 860 sp).

Not fixed, recorded in the deferral inventory: the policy still compares px
against sp, so it and the breakpoint conditions agree only at text scale 1; with
fix 1 this no longer affects the loop.

### Phase 4 — Draft journal model (Kani)

A pure Rust journal state machine, checked with Kani, covers two or three ids of mixed kind, generations up to
about 3, and about 18 actions, including Crash and Startup. Invariants:

- **S1 acceptance durability:** an accepted generation stays recoverable
  until discard, save, or a stale file.
- **S2 cleanup safety:** a delete happens only under the lock and guard, with
  the id not in the manifest, the inode matching, the inventory complete, and
  no write in flight.
- **S3 delete ordering:** delete intent never coexists with a present body
  and a missing manifest entry.
- **S4 trust:** a trusted manifest means the last reconciliation was complete.
- **L1 liveness:** without I/O faults, an open dirty editor eventually
  becomes clean. This is false before phase 0, because of the wedge.

The state machine is the journal's decision core, extracted out of the service
and GTK coordination and used by them, so the harness checks production logic.
It is not a separate model. L1 becomes bounded: "clean within k steps".

Known unmodelled assumption: one process per data directory (A6). The "one
window" half was dropped by `verify-multi-window-draft-journal`; see the
multi-window subsection below.

**Status: complete (K3, 2026-09-23, `consolidate-formal-verification-on-kani`).**
The decision core is `crates/lushtext-core/src/services/draft_service/journal_core.rs`
(a service-level home, because `draft_service` drives it too). Every decision
site of the service and of `ui/window/drafts/` routes through it: body
ownership, the body-write decision, registration, delete-while-pending
preservation, the serialized deletion steps, startup stale retirement, the six
unapplied-restore dispositions, orphan-cleanup eligibility, and commit
authority. A body write takes the `RegisteredDraft` token that only
registration mints; insert-only commits run inside the one manifest command;
`services/draft_service/set_aside.rs` owns the set-aside bytes.

The harness `services/draft_service/kani_proofs.rs` drives the **real** core
over a model disk with 3 ids, content ids for up to 3 edits (so 3 generations
per id), and 8 nondeterministic actions after the first startup — Edit,
Register, WriteBody, Commit, Save, Discard, DeletionStep, Inspect,
ExecCleanup, RestoreApply, ExternalMtime, Crash, Startup — with an I/O fault
possible on every step (`unwind(9)`). Results, Kani 0.68.0 / CBMC 6.11.0:

| Harness | Property | Result | Time |
|---|---|---|---|
| `journal_invariants_hold_under_crashes` | S1–S4 after every step | PROVED | 487 s (about 8 GB) |
| `a_dirty_editor_becomes_clean_without_faults` | L1 at k = 7 | PROVED | 57 s |
| `a_dirty_editor_may_need_seven_steps` | L1 at k = 6 | `should_panic`: counterexample, so k = 7 is tight | 53.2 s |

L1's bound is 7, not the design's 6: a pending restore that turns out stale
(1), its preserve / delete-body / remove-entry retirement (3), then register,
write, and commit (3).

What the harness found, all fixed failing-first:

- a model bug in `RemoveEntry` trust, fixed in the model;
- **a real loss path:** an `Unavailable` restore (the file vanished before a
  lazy restore resolved) released the autosave hold without keeping the body,
  so the next autosave, or a Discard, destroyed a body the user never saw.
  S1 counterexample: Startup → RestoreApply(Unavailable) → Discard →
  DeletionStep. It now keeps a set-aside copy; widget test
  `test_an_unavailable_restore_keeps_the_unshown_draft_before_autosave_replaces_it`.

The data-safety audit of the refactor then found two more, both fixed
failing-first:

- **the production hold did not match the proved model:** when the set-aside
  copy of an unrestored body failed, production released the restore hold
  anyway, so the next autosave replaced the only copy. The hold now stays and
  the periodic autosave tick retries the copy (`unrestored_copy_retries` in
  `DraftEvidence`; since `apply-verification-altitude-redesigns` group 3 only
  the 5 s timer retries, with exponential backoff capped at 12 ticks, one
  minute: `policy::unrestored_copy_retry_delay_ticks`, the due tick and
  failure count of each retry in the evidence; the hold itself is untouched,
  and delaying a retry only removes attempts, so S1–S4 are unaffected and
  Kani is not rerun); widget test
  `test_a_failed_set_aside_copy_keeps_autosave_off_the_unshown_draft`;
- **a preserved draft opened from `Preferences > Data` was never draft-dirty**
  (the bounded install suspends the handlers that mark it), so deleting its
  set-aside copy before typing left it in no draft at all. It is now marked and
  scheduled; `test_data_page_opens_a_preserved_draft_in_a_new_untitled_tab_and_keeps_it`.

Known unmodelled assumption: one process per data directory (A6); K8 below
drops it.

**Token closed (2026-09-23, `harden-kani-lane-and-draft-token`).** The
`RegisteredDraft` token no longer has a production bypass: both
`draft_service::fixture` (its `write_body`) and `services::filesystem::fixture`
(whose writers could put bytes at `drafts/<id>.draft` directly) compile only
under `#[cfg(any(test, feature = "test-utils"))]`, `property-tests` implies
`test-utils`, and every benchmark command passes `--features test-utils`.
`make check-filesystem-boundary` checks both gates and that `test-utils` is
neither a default feature nor enabled by any shipping build (the `lushtext`
`[dependencies]`, `build-aux/cargo.sh`, the Flatpak manifest, Snap, Meson), with
a self-test; CI's lint job checks the shipped binary with default features
(`cargo check -p lushtext --bins --locked`), because the all-features Clippy
gate cannot see a production caller. Failing first: the rule failed on the
ungated tree, and a scratch call to `draft_service::fixture::write_body` in
`ui/window/drafts/journal.rs` compiled before the gate and after it failed with
``error[E0433]: cannot find `fixture` in `draft_service` ``. The deferral
inventory entry for `write_body` is closed.

**Token carried by type (2026-11-18, `apply-verification-altitude-redesigns`
group 5).** The asynchronous autosave and close pipelines no longer check for
the token at run time. A `DirtyDraftCandidate` holds none; the registration
step turns it into a `WritableDraftCandidate` (candidate plus its
`RegisteredDraft`) only through `DirtyDraftCandidate::into_writable`, which
refuses a token minted for another id, and only when
`journal_core::may_write_after_registration` admits it. The pipelines take only
`WritableDraftCandidate`, so both "recovery metadata was not registered"
branches in the body-write workers are gone, and a refused candidate's id is
reported and kept draft-dirty as before. The synchronous close flush in
`journal.rs` keeps its local `Option<RegisteredDraft>`: no stage boundary lies
between its registration and its write. `journal_core.rs`, `model/draft.rs`
and the token's minting surface are unchanged and the token is still not
`Clone`, so no harness input moved (Kani: none).

#### K8 — dropping axiom A6

**Status: complete; decision: accept with documentation, no lock in this
change.** `a_second_writer_breaks_the_journal_invariants` adds a second
LushText process with its own editors and in-memory journal over the same
disk (`step_as`). With 8 actions after both startups (1017.5 s, about 18 GB,
17 min wall) Kani fails two checks, each decoded by concrete playback:

- **S1, accepted work lost.** Both processes restored the same draft id.
  Process A edits it, writes its body, and commits (accepted); A crashes;
  process B, whose tab still shows the older restore, discards the draft and
  its deletion steps remove the body A had just committed. Trace: Startup(A),
  Startup(B), A Edit, A Register, A WriteBody, A Commit, A Crash, B Discard,
  B DeletionStep.
- **A body written without an entry.** B edits and registers the id; A
  discards it and its deletion removes the shared manifest entry; B then
  writes its body with the token its own registration minted. Trace:
  Startup(A), Startup(B), B Edit, A Discard, B Register, A DeletionStep,
  B ExternalMtime, B RestoreApply, A DeletionStep, B WriteBody.

Both need **two processes with the same draft id open over one data
directory**. Production does not create that: LushText is a unique
`GApplication`, so a second launch in the same session forwards its files to
the running instance and exits; a Flatpak and a host build use different data
directories. It takes two separate D-Bus sessions of one user sharing a home
(two graphical logins, or a nested or remote session) running LushText at
once. That is documented here and in the deferral inventory rather than fixed
blind; an inter-process data-directory lock (`flock` on a lock file in the
data directory, with a read-only or refuse-to-start second instance) is the
follow-up change to open if that use is ever reported. The harness stays as a
`should_panic` pin, run at 6 actions after both startups (500.8 s, about
9 GB, which a CI runner holds; the body-without-entry counterexample is still
found): the day it passes, A6 is no longer needed and this record changes.

#### Multi-window — two windows of one process (`verify-multi-window-draft-journal`)

**Status: complete (2026-09-25).** The journal model now names its two kinds of
actor. A **window** holds its editors, manifest copy and authority, restore
holds, tombstones, in-flight journal work, and cleanup candidates. A
**process** holds one or two windows plus what production makes process-wide:
the manifest write lock and target guard (every model action runs under both),
and the draft journal coordinator. Processes share only the disk; K8 is two
processes of one window each. Each step swaps the acting process and window
into slot 0, so no access inside a step has a symbolic array index.

**The extended single-window model (design D2).** Before any second window,
the model gained the **journal lane** (a registration → write → commit pass,
a deletion, and a cleanup inspect/execute each hold it), **missing-body entry
removal** in cleanup (revalidated by fingerprint against the persisted
manifest), **one untitled id** (no registration; a reconciling commit rebuilds
its entry), a window's manifest copy refreshed from every commit it accepts,
and `Open` / `CloseWindow` / `OpenWindow`. Commit now accepts whatever its
generation carried, as production does, instead of also requiring the body to
still be the one written (only the lane guarantees that). It **proved** with
no single-window counterexample, so task 1.3 was not needed.

**What the two-window baseline found.** Against production as it stood (lane,
startup restore, cleanup scheduling, duplicate-path detection, and every
manifest copy per window), Kani failed "a body was written without an entry"
within six actions after the first startup (321 s, 14.6 GB). Concrete playback
decodes it as:

1. the previous session left an entry for file id 0 with no body; window A's
   startup restores the tab, and A's trusted copy lists the entry;
2. A edits id 0;
3. window B opens and runs its own startup restore;
4. B's orphan cleanup inspects: the entry has no body, so it is a
   missing-body candidate, and B holds only **its own** lane;
5. A's autosave pass starts: A's copy lists the entry and is trusted, so
   `registration_required` is false and A gets the body-write token directly;
6. B's cleanup executes and removes the entry, from disk and from B's copy
   only;
7. A writes the body: a body no entry describes (a crash here leaves an
   unregistered body; A's later commit re-adds the entry).

Reproduced failing-first by
`multi_window_drafts::test_a_stale_manifest_copy_never_skips_registration_after_another_windows_cleanup`
("window A wrote a body no manifest entry describes", on the shipped tree).
The widget suite reproduced four more failing-first, each a hypothesis of the
proposal or of design D6, with two windows over one `GApplication`:

- `test_one_windows_cleanup_keeps_another_windows_registered_entry` — B's
  cleanup retired the entry A's write-ahead registration had just added,
  before A's body write;
- `test_one_windows_cleanup_keeps_another_windows_uncommitted_untitled_body`
  — A's cleanup deleted the untitled body B had written and not yet committed,
  and B's commit then accepted a draft whose body was gone;
- `test_a_second_window_does_not_restore_the_session_again` — a second window
  restored the session's draft-backed tab again;
- `test_the_same_file_opened_in_two_windows_keeps_one_editor` — a second
  window opened its own editor for a file (and draft id) another window had
  open;
- `test_a_session_save_from_one_window_keeps_the_other_windows_tabs` (D6) — a
  session save from one window dropped the other window's untitled tab, so
  the next startup would never offer that draft.

**The fix: one journal per application** (`ui/window/drafts/admission.rs`,
`ProcessDraftJournal`). One journal lane for every window's registration,
body-write pass, deletion, and cleanup pass (`journal_core::journal_lane_admission`;
a window finding it held marks itself pending and is woken from an idle when it
frees); every commit, authority change, additive registration, and cleanup
removal mirrored into every window's manifest copy; cleanup inspecting the
persisted manifest under its lock (`inspect_orphan_cleanup_against_persisted`)
and scheduled by one window; once-per-application startup restore
(`journal_core::startup_restore`, a later window starts empty with the
application's copy); an open of a file another window has open presents that
window (`journal_core::draft_open_decision`), with a claim backstop that holds
a second editor's autosave, restore, and deletion (`window_may_journal_draft`);
session saves and reconciliations carrying every window's tabs with one
application-wide ordering. The model's `process_journal` scope calls the same
`journal_core` functions. A window leaves the journal on the application's
`window-removed` (GTK axiom **A21**: `gtk_window_destroy` removes the window at
once but disposes it only at the last unref), and keeps the lane while its own
journal work is in flight; the data-safety audit found that case failing-first
(`test_a_window_destroyed_mid_pass_holds_the_lane_until_the_pass_ends`). Once
it has left, a window that is still alive runs no journal work: every journal
decision fails closed (it cannot take the lane, claims no draft id, and owns no
orphan cleanup), so a pending tick or cleanup follow-up cannot run outside the
lane.

**Result:** `journal_invariants_hold_across_two_windows` (2 ids — one
file-backed, one untitled — × 2 windows of one process, 3 edits, 8 actions
after the first startup (7 in the lane, see below), a fault possible on every
step, window opens and closes, crashes and restarts) **PROVED** S1–S4 plus one
owning window per draft id. See the table below.

Local figures (Kani 0.68.0 / CBMC 6.11.0, one toolbox, `make kani KANI_MEASURE=…`;
runner figures below come from dispatched `kani.yml` runs 36172512752 and 36180356173):

| Harness | Bounds | Result | Time | Peak |
|---|---|---|---|---|
| `journal_invariants_hold_under_crashes` | 1 window; 2 file-backed + 1 untitled id; 8 actions | PROVED (no single-window counterexample) | 344 s | < 5 GB |
| `a_dirty_editor_becomes_clean_without_faults` | L1 at k = 7, after the lane drains (≤ 3 steps, asserted) | PROVED | 311 s | 4.7 GB |
| `a_dirty_editor_may_need_seven_steps` | L1 at k = 6 | `should_panic`: k = 7 still tight | 318 s | 4.7 GB |
| `journal_invariants_hold_across_two_windows` | 2 windows × 1 file-backed + 1 untitled id; 7 actions | PROVED | 306 s | 2.5 GB |
| the same at **8** actions (design D5's bound) | local only | PROVED | 647 s | 15.3 GB (kissat: 1724 s, 3.1 GB) |
| baseline scope (per-window coordinator), 6 actions | not in the lane | FAILS: a body written without an entry | 321 s | 14.6 GB (kissat: 923 s, 2.3 GB) |
| `a_second_writer_breaks_the_journal_invariants` (K8) | 2 processes × 1 window, 3 file-backed ids, 6 actions | `should_panic`, unchanged | 194 s (was 500.8 s) | 2.6 GB |

**Bound reduction, recorded (the small-scope hypothesis).** Design D5 asked for
eight actions. Eight proved, but at 15.3 GB with the default solver (over the
12 GiB runner margin) and 1724 s with kissat (over the 25-minute margin);
minisat was slower still, and a single harness cannot be split. The lane runs
**seven** actions; the claim is S1–S4 plus one owning window per id for every
seven-action sequence, and the eight-action proof stands as a local result.
The baseline counterexample needs six actions, so it is not pinned as a
`should_panic` harness (it would cost 14.6 GB or 15 minutes for a defect every
failing-first widget test above already pins); `TwoWindowBaselineScope` stays
in the model so the trace can be re-run.

**The model got cheaper, not weaker.** Adding the lane first took the
single-window harness from 487 s / 8 GB to 2691 s / 22 GB. CBMC spent most of
it in symbolic execution of iterator chains and of an S1 check that nested two
symbolic-bound loops. Plain index loops, an S1 check that is one mask test over
the union of every holder's ancestor set (equivalent by construction: a content
is recoverable exactly when some holder's ancestor set contains it), and scope
branches folded at compile time brought it to 344 s at the same bounds, and K8
from 500.8 s to 194 s.

**Shards.** The new harness is the `core-multi-window` shard. The two L1
harnesses moved out of `core-journal-and-write` into a new
`core-journal-liveness` shard, because the lane made them too slow to share it
(split before any other fit, per `.agents/rules/build.md`). Runner budgets (max of the two runs): `core-journal-and-write` 10.2 min /
2.6 GiB (was 21.2 min / 8.3 GiB), `core-journal-liveness` 14.5 min / 4.8 GiB,
`core-second-writer` 6.6 min / 2.7 GiB (was 17.4 min / 8.9 GiB),
`core-multi-window` 8.0 min / 2.7 GiB; every shard of both runs passed.

### Phase 5 — Crash-atomicity of durable_write (Kani)

The I/O-free `WriteProtocol` core covers states S0–S6, the copy fallback, and
`rename_durable` over a volatile/durable disk abstraction. A thin shell
executes each action through `sys::`. Kani explores every event and crash
sequence of the finite protocol.

POSIX axioms:

- A1: `rename` is atomic.
- A2: `fsync(file)` persists data and metadata.
- A3: `fsync(dir)` persists the namespace.
- A4: sticky fsync errors.
- A5: `O_EXCL` is atomic.
- A6: a single process.
- A7: a cross-directory rename is one transaction.

Theorems:

1. **Crash atomicity:** after any crash the target is old or new, never
   partial.
2. **Classification soundness:** `BeforeRename` implies the old content is
   visible. This breaks under the NFS axiom, which is known.
3. **Mode non-widening.**
4. **Guarded-delete safety,** assuming unique inodes. Dropping that
   assumption exposes the inode ABA gap.

**Status: complete (K6, 2026-09-23, `consolidate-formal-verification-on-kani`),
built on the K7 split of `copy_durable` (keeps its source) and `move_durable`
(removes it only after the destination is durable).** The core is
`crates/lushtext-core/src/services/filesystem/write_protocol.rs`:
`WriteProtocol`, `MoveProtocol`, and `RenameProtocol`, each
`step(outcome) -> next action`. `services/durable_write.rs` is now only the
shell loop, one backend call per action with its outcome fed back unchanged;
streaming closures stay in the shell. The existing durable-write unit and
fault-injection tests, plus three new characterization tests (content,
rename, and probe failure), are the shell's evidence.

The harnesses (`write_protocol/kani_proofs.rs`) drive the **real** core
against a `cfg(kani)` disk abstraction — one destination name, its previous
inode, and the temp inode — with POSIX crash semantics: unsynced bytes, and
metadata applied after the last sync, may be anything after a crash (A2), and
a rename whose directory was not synced may or may not survive (A1, A3). Every
backend outcome is `kani::any()` (including `AlreadyExists` for temp creation,
A5), and a crash may land before any step. Results, Kani 0.68.0 / CBMC 6.11.0:

| Harness | Property | Result | Time |
|---|---|---|---|
| `a_crash_never_tears_the_destination` | theorem 1, plus mode non-widening (theorem 3) and metadata-before-final-sync at every step | PROVED | 2.27 s |
| `every_classification_describes_the_destination` | theorem 2: `BeforeRename` ⇒ old visible, `AfterRename` ⇒ new visible, success ⇒ new durable; a failed write leaves a temp only when its removal failed | PROVED | 3.45 s |
| `skipping_the_temp_sync_tears_the_destination` | the same with a shell that answers `SyncTemp` without syncing | `should_panic`: torn-destination counterexample | 2.11 s |
| `a_move_removes_its_source_only_after_the_copy_is_durable` | move safety | PROVED | 0.06 s |
| `a_completed_rename_synced_every_directory_it_mutated` | `rename_durable` syncs both parents across directories | PROVED | 0.06 s |
| `every_rename_classification_describes_the_namespace` (`rust-1-100-adoption`, 2026-11-14) | the rename terminal's class: `BeforeRename` ⇒ nothing moved, `AfterRename` ⇒ the rename took effect and a directory sync failed, success ⇒ moved with every mutated parent synced; the no-replace fallback keys on it | PROVED | 0.18 s |

`kani::cover!` checks confirm the proved branches are reachable (a successful
write, a failed directory sync, a failed temp removal, a post-crash new
destination, a completed move, a completed cross-directory rename). Theorem 4,
guarded-delete safety, is not a property of this core: orphan-cleanup deletion
is S2 of phase 4. A4 (sticky fsync errors) needs no modelling, because every
failed sync already ends the protocol.

### K5 — Deterministic kill points in the crash-recovery smoke

**Status: complete.** `services/kill_point.rs::reach`, behind the smoke-only
`crash-kill-points` feature, aborts the real process inside
`draft-body-before-commit`, `durable-renamed-before-dirsync`, and
`stale-preserved-before-retire`. `make crash-recovery-smoke` builds that binary
into `target/crash-kill-points` and runs one scenario per window, each
relaunching the ordinary binary and requiring no lost work: all three passed
(2026-09-23, `assertions/kill-points.json`). A fresh release build contains no
kill-point code (`strings target/release/lushtext` finds neither
`LUSHTEXT_KILL_AT` nor the abort message; the feature binary finds both), and
no Meson, Flatpak, or Snap build passes the feature.

Since `apply-verification-altitude-redesigns` (group 6) the release check is
automated: the crash smoke reads the ordinary binary, and
`target/release/lushtext` when one is built, and fails before any scenario on
either kill-point marker (`assertions/no-kill-points.json`).
`make check-kill-point-gating` (in `make check-policy`) keeps the feature
gating only `kill_point::reach`, so the victim launches run the ordinary binary
plus kill points; every launch records its role (`seed`, `victim`,
`relaunch`) and binary, and `seed` and `relaunch` always run the ordinary one.

### Step 8a — Set-aside retention (`bound-draft-set-aside-retention`)

**Status: complete (2026-09-24).** N10's set-aside size bound, decided as
**surface, never auto-delete**: a soft bound (100 bodies or 256 MiB) makes one
status notice due, which points to `app.review-preserved-drafts`; only the
user's confirmed per-row Delete or "Delete All Preserved Drafts…" removes a
body. The pure core is `services/draft_service/set_aside_retention.rs`
(`bound_status`, `notice_due`, `may_delete`), and its
harnesses sit in `set_aside_retention/kani_proofs.rs`, over four bodies with
arbitrary fingerprints, listing, and change facts, and an arbitrary decision:

| Harness | Property | Result | Time |
|---|---|---|---|
| `set_aside_retention_deletes_only_confirmed_bodies` | R1 no decision, no deletion; R2 only confirmed fingerprints; R3 never a changed or unlisted body | PROVED | 1.9 s |
| `set_aside_retention_bound_and_notice_never_plan_a_deletion` | R4 bound and notice are total, and feed no plan | PROVED | 0.2 s |
| `set_aside_retention_deleting_every_body_breaks_r2` (`should_panic`) | a decision that deletes whatever the user decided breaks R2 | fails as expected | 1.1 s |

A first draft of the model kept the plan's `Vec` and a cloned confirmed set;
its main harness ran past 14 minutes. The shipped core borrows the confirmed
slice and the harnesses check the per-body `may_delete` over fixed arrays,
which the service applies to each body immediately before removing it, for the
per-row Delete as well as the bulk one (both go through
`set_aside::delete_confirmed`); its composition over every confirmed body is
covered by the proptest mirror of R1–R3 (which a deliberately broken decision
fails). A separate `deletion_plan` over a pre-read slice was removed because
nothing executed it. The E1 fix in the same change added
K9 (`journal_set_aside_keeps_every_body_it_reports_kept`, 3.1 s) and its
`should_panic` twin (3.0 s), recorded in the deferral inventory. All five join
the `core-journal-and-write` shard (by its `journal_` and
`set_aside_retention::kani_proofs::` filters). Local shard run
(`make kani KANI_SHARD=core-journal-and-write`, 2026-09-24, this toolbox):
13 harnesses, 0 failures, 9.71 min wall, 8.31 GiB peak; the five new
harnesses add about 8 s, so the recorded CI budget (20.9 min) stands. The same change fixed, failing-first, the pre-existing
listing defect: `set_aside::list` stopped after 256 directory entries before
sorting, so past 256 bodies it showed an arbitrary subset as the newest.

### Proof strength (N9) — `measure-proof-strength-with-mutation`

**Status: measured and triaged (2026-10-10).** Every Kani-checked module was
mutated with cargo-mutants and each mutant was run against two oracles: the
module's Kani harnesses (`scripts/proof-strength.py`, oracle table `ORACLES`
in `scripts/kani-shards.py`) and the ordinary test suite with property tests
(the cargo-mutants tests arm). How to run it is in
[`docs/mutation-testing.md`](../mutation-testing.md), "Proof strength".

- **Tools:** Kani 0.68.0 (CBMC 6.11.0), cargo-mutants 27.0.0; tests arm with
  `--features lushtext-core/property-tests`, nextest, one job.
- **Revisions.** Results are keyed by the revision they were measured at. A
  module is reported at the last revision whose *shipped* source matches the
  branch tip: `report` compares the module text with its top-level
  `#[cfg(test)] mod … { … }` blocks removed, because cargo-mutants never
  mutates test code, so a test added afterwards changes no mutant. Both arms
  of a module always come from the same revision. The revisions are
  `848f94f8` (the base), `3c9fe91e`, `90507beb`, `c9c8ce55`, and `71fc2e3a`,
  as listed per row; each later one exists because a harness was added after
  the earlier run. (The runs used the same commits before the branch was
  rebased onto `e15c0795`; the rebase changed no checked module, so the hashes
  here are the rebased ones.)
- **Scope.** Each module's own mutants only. The 35–36 whole-scope
  field-deletion mutants that a name filter also returns (the "floor") are
  dropped and reported. For the two mixed modules, the oracle is scoped to the
  functions the harnesses were written for, and the rest is reported as
  "outside scope", not as survivors (`minimap/policy.rs` 228,
  `markdown_preview/policy.rs` 183).

Joined per-module table (`target/proof-strength/report.sh`, which runs
`proof-strength.py report --module-rev …`):

| Module (revision) | Mutants | Floor | Outside scope | Unviable (Kani / tests) | Tests-only kills | Kani-only kills (should_panic) | Both | Either | Vacuity kills | Kani timeouts | Kani survivors |
|---|---|---|---|---|---|---|---|---|---|---|---|
| `gtk-lush/widgets/src/slice_geometry.rs` (`c9c8ce55`) | 33 | n/a | 0 | 1 / 1 | 1 | 0 (0) | 31 | 32 | 0 | 1 | 0 |
| `gtk-lush/widgets/src/scroll_request.rs` (`c9c8ce55`) | 31 | n/a | 0 | 2 / 2 | 0 | 0 (0) | 27 | 27 | 0 | 0 | 2 |
| `services/draft_service/journal_core.rs` (`71fc2e3a`) | 51 | 36 | 0 | 18 / 18 | 0 | 1 (0) | 32 | 33 | 0 | 0 | 0 |
| `services/draft_service/set_aside_retention.rs` (`3c9fe91e`) | 40 | 36 | 0 | 2 / 2 | 7 | 4 (0) | 27 | 38 | 0 | 0 | 7 |
| `services/filesystem/write_protocol.rs` (`3c9fe91e`) | 34 | 36 | 0 | 6 / 15 | 0 | 10 (4) | 18 | 28 | 0 | 0 | 0 |
| `model/editor_memory.rs` (`90507beb`) | 50 | 36 | 0 | 5 / 7 | 10 | 7 (0) | 25 | 42 | 0 | 0 | 13 |
| `ui/window/geometry/policy.rs` (`848f94f8`) | 80 | 36 | 0 | 10 / 10 | 35 | 0 (0) | 35 | 70 | 4 | 0 | 31 |
| `ui/sidebar/width_preset.rs` (`848f94f8`) | 36 | n/a | 0 | 2 / 2 | 1 | 6 (0) | 25 | 32 | 0 | 0 | 3 |
| `ui/editor_page/minimap/policy.rs` (`848f94f8`) | 178 | 36 | 228 | 4 / 4 | 71 | 0 (0) | 102 | 173 | 3 | 7 | 62 |
| `ui/markdown_preview/policy.rs` (`848f94f8`) | 5 | 35 | 183 | 0 / 0 | 0 | 0 (0) | 5 | 5 | 0 | 0 | 0 |

Reading the table:

- **Unviable.** A mutant no harness reaches is skipped without a Kani
  compile; when the tests arm shows it does not build, it counts as unviable,
  not as a survivor (`run_deletion -> Default::default()`, the
  `UserDecision::clone` and `PropertiesPresentation::from_layout_name`
  `Default` mutants). `write_protocol`'s 15 vs 6 is the reverse: nine
  `match guard ok with true/false` mutants of `WriteProtocol::step` do not
  build under the tests arm's lints but do under Kani, which kills all nine
  (four through `should_panic` harnesses), so they appear as Kani-only kills.
- **Kani adds.** Kani-only kills: 28 across five modules (`write_protocol`
  10, `editor_memory` 7, `width_preset` 6, `set_aside_retention` 4,
  `journal_core` 1). Tests-only kills: 125, of which 106 are in the two GTK
  geometry/minimap policies, where the harnesses state finiteness,
  containment, monotonicity and bounds rather than the figures; the module
  that is all decision table (`journal_core`) and the I/O-free protocol
  (`write_protocol`) have no tests-only kill at all.
- **Nothing viable survives both arms at the branch tip.** Every mutant the
  joined report shows as missed by both arms is killed by a test or harness
  added in this change (below), or excluded as equivalent.
- **Cost (local, one CBMC at a time).** Kani-arm verification time per module:
  `slice_geometry` 44 min, `scroll_request` 11 min, `write_protocol` 8 min,
  `set_aside_retention` 8 min, `editor_memory` 2.0 h, `journal_core` 5 min
  (after its decision-table harness; about 20 min per survivor before it),
  geometry policy 2.7 h, minimap 2.3 h, width presets 6 min, preview 0.4 min,
  plus one `cargo kani` compile per mutant. Peak CBMC memory 3.9 GiB
  (`editor_memory`). Tests arm: 3–9 min per module, 37 min for the minimap
  policy.

#### Harnesses and assertions added (triage class "add harness/assertion")

| Commit | Shard | Kills |
|---|---|---|
| `f627a87f` | `core-journal-and-write` | `write_protocol` harnesses assert the temp-name retry bound and the success/completion classification (six `MoveProtocol` and temp-attempt survivors); `set_aside_retention_deletes_only_confirmed_bodies` gains the converse of R2 (`may_delete -> false`); new `set_aside_retention_notice_follows_the_bound_and_its_rate_limit` proves `bound_status` and `notice_due` correct, not only total |
| `c499bab4` | `core-journal-and-write` | the rate-limit harness bounded from 1121 s to 12.7 s: the bound is still checked for every `u64`; the rate limit for totals below 2^16 (scaled by 2^16) plus `u64::MAX` edge cases, where the `u128` widening matters (stated in its doc comment) |
| `90507beb` | `core-memory-policy` | the estimate harness asserts the documented budget, low-water, and bookkeeping figures, whose constant mutants every parametric harness let through |
| `c9c8ce55` | `widgets-geometry` | `whole_pixel_band_keeps_a_whole_pixel_slice` (3.9 s) and `requests_are_classified_by_the_documented_rules` (53.5 s): containment alone held for a (0, 0) band and bounded only requests |
| `71fc2e3a` | `core-journal-and-write` | `journal_decisions_follow_their_documented_rules` (0.35 s): every `journal_core` decision against its documented rule for every input. The crash harnesses abstract away which body a decision protects, so `ownership`'s and `BodyFacts::from_window_view`'s `\|\|` with `&&` survived all six journal harnesses at about 20 minutes each; the second is also missed by the tests arm |

Tests added where **both** arms missed (`7f90aad6`, `792c97b6`, each verified
killed with cargo-mutants): `EditorResidencyLedger::contains -> true`,
`snapshot -> vec![]`, `is_empty -> true`; `classify_child_scroll` at exactly
`ADJUSTMENT_EPSILON` (`<` with `<=`, `>` with `>=`; the harnesses are on whole
pixels, where no divergence equals 0.5); `fit_native_slider_to_source_map_bounds`'s
`!upper.is_finite()` guard (`||` with `&&` at `:498`, a map whose `y` and
height are finite but whose sum overflows); `WorkspaceSidebarWidthPreset::label`.

#### Defects found

- **Real defect, fixed failing-first (`6f8a1145`):** workspace-search walker
  threads took their visited-file counts from one `fetch_add` but published
  them with a plain `store` in scheduling order, so the "Searching X files"
  progress count could move backwards (seen as an intermittent
  `progress_counter_tracks_all_visited_files` failure in the tests arm: left 1,
  right 250). The first fix published with `fetch_max`; the simplification
  pass then removed the second counter instead: the caller's counter is now
  the walkers' shared counter, so its one `fetch_add` per file cannot move
  backwards and there is nothing left to publish out of order. No defect was
  found in a Kani-checked module itself.
- **Lane defects, fixed:** the tests arm of the GTK Lush widget modules failed
  its baseline because cargo rejects `--features lushtext-core/property-tests`
  for a build that does not select `lushtext-core` (`bfc3e626`); unreached
  mutants were reported as survivors (`3c9fe91e`).

#### Equivalent mutants (excluded, `.cargo/mutants.toml`)

`fit_native_slider_to_source_map_bounds`'s `||` with `&&` at `:490:9` and
`:491:9`: the later finite-sum guard rejects exactly the maps they let
through. One `exclude_re` each, verified against the tool list (`792c97b6`).
The checks themselves are not redundant under Kani: the simplification pass
tried deleting them, and `native_slider_fit_never_panics` failed on the NaN
that `-inf + inf` then computes, so they stay and the exclusions with them.

#### Accepted gaps (Kani survivors and timeouts the tests arm kills)

Every remaining Kani survivor and timeout (110 + 8) is killed by the tests
arm: the behaviour is **constrained by tests, not a proved property**. By
cluster:

- `set_aside_retention::SetAsideTotals::is_truncated` (7): no harness reaches
  it; it only words the Data page's summary row, and R1–R4 are about deletion.
- `editor_memory::EditorResidencyLedger` accessors (`remove -> None`,
  `reconcile`, `contains`, `total_bytes`, `protected_bytes`, `len`,
  `is_empty`; 10 left after the tests above): the Kani model trusts the
  ledger's `BTreeMap` and checks the incremental totals against a
  recomputation, as recorded in phase 2.
- `ui/window/geometry/policy.rs` (31): the `PropertiesPresentation` layout
  names and the two breakpoint condition strings (GTK-facing text whose
  meaning is Adwaita's parse, pinned by widget and unit tests);
  `ShellReconciliation::is_settled` (the shell-loop harnesses use their own
  fixed-point test); and the width figures the harnesses state only as
  monotone or bounded (`dual_sidebar_window_width_for_center` 12,
  `desired_properties_width_sp` 2, `properties_inner_split_width`,
  `effective_workspace_sidebar_width_sp`, `workspace_consumes_width_for_intent`
  2, `secondary_surface_requested_for_intent` 2, one `derive_adaptive_shell_layout`
  guard). The four vacuity kills here and three in the minimap show the covers
  doing their job.
- `ui/sidebar/width_preset.rs` (`min_width_sp -> 1`): the clamp harness states
  the bound relative to whatever minimum the preset declares; the figure is
  pinned by tests.
- `ui/editor_page/minimap/policy.rs` (62 survivors, 7 timeouts):
  `native_slider_estimate_from_inputs` (27 + 1 timeout) has only the no-panic
  harness; the fit functions' input-rejection guard chains
  (`fit_projected_bounds` 11, `fit_marker_bounds` 10 — retired with its
  three harnesses by `bin-minimap-markers-per-row`, see "Minimap marker row
  binning" below —
  `fit_native_slider_to_source_map_bounds` 13 + 4 timeouts) are redundant for
  the proved properties (finite, inside the content band) because a later
  guard or the clamp still holds them, so only the tests' exact `None` cases
  see the difference; `expanded_to_min_height`'s two `/ with *` timeouts.
- `slice_geometry.rs:92:40` (`* with +` in `viewport_slice`): the `ci`
  harness `slice_covers_the_visible_intersection_on_whole_pixels` times out
  at three times its baseline. The `local` slice-loop tier was **not run** for
  it (up to about 65 minutes); the timeout is the design's limit and the
  tests arm kills it. The widgets' `local` tier was not run at all: the `ci`
  tier left only this timeout and the two sub-pixel `classify_child_scroll`
  boundaries, which no whole-pixel slice-loop harness can reach.

#### Runner budgets after the new harnesses

Every shard was re-measured by two dispatched `kani.yml` runs on this branch
(38087161968 and 38088387193; Kani 0.68.0, `ubuntu-latest`). The two changed
shards: `widgets-geometry` 7.43 / 8.32 min, 1.7 GiB, recorded **8.4 min**
(still well inside the 15-minute pull-request margin);
`core-journal-and-write` 10.21 / 11.94 min, 2.5 GiB, recorded **12.0 min**.
`core-memory-policy` (assertions only) measured 9.45 / 7.68 min, 3.9 GiB,
inside its recorded 16.2 min / 9.0 GiB. Runner variance raised five unchanged
shards past their figures, and each now records the larger value:
`core-journal-liveness` 15.2, `core-multi-window` 8.4,
`widgets-slice-loop-pairs` 16.1, `widgets-slice-loop-requests-two` 15.2,
`widgets-slice-loop-requests` 7.6 minutes. Every shard stays under the
25-minute and 12 GiB margins (`make check-kani-shards`).

#### Lane placement (design D6, task 5)

**Local only; no workflow.** The `ci` tier alone measured about 4 hours of
Kani time locally (`slice_geometry`, `scroll_request`, `write_protocol`,
`set_aside_retention`, the minimap and preview policies, width presets, and
the `ci` half of the shell policy, plus a compile per mutant), which at the
roughly 1.8× runner slowdown measured for the Kani shards in phase 2 is about
7 hours on runners: more than twenty 25-minute shards per dispatch, for a
measurement, not a gate. `make proof-strength` stays local, resumable, and
sharded (`PROOF_STRENGTH_SHARD`).

Next candidates after the Kani consolidation are ranked in
[`formal-verification-next.md`](./formal-verification-next.md).

### Document scale policy (`document-scale-policy`, C1 of the long-line programme)

Four harness groups over three new pure `model/` modules, each a child
`kani_proofs.rs` declared `#[cfg(kani)]`, over the production code:

| Group | Module / harness file | Domain | Harnesses |
| --- | --- | --- | --- |
| 1. Boundary (`boundary_`) | `model/paragraph_boundary/kani_proofs.rs` | every valid UTF-8 string of ≤ 8 bytes (symbolic bytes, `from_utf8` assumed), any scalar-boundary start, any budget; `unwind(10)` | `boundary_break_is_a_scalar_boundary_after_a_delimiter`, `boundary_slice_end_is_safe_and_advances`, `boundary_slice_end_is_the_reference_choice`, `boundary_agrees_with_the_reference_rule`, `boundary_line_length_excludes_its_delimiter`, `should_panic` `boundary_newline_only_slicer_disagrees` |
| 2. Profile (`profile_`) | same file | ≤ 6 bytes (weakened from the designed 8 (the design's 8 bytes did not fit: a `String`-built text and growing `Vec`s exhausted the 16 GiB lane cap, and with fixed buffers 6 bytes peak at 7 GiB, so 8 would break the shard's 12 GiB budget)) over {`a`, `é`, `\r`, `\n`, U+2028, U+2029, U+0085} built from symbol indices, ≤ 3 slices at any scalar boundaries (empty included), thresholds ≤ 8, offset cap ≤ 2, `r_batch` 1–3; `unwind(10)` | `profile_is_independent_of_slicing`, `profile_matches_the_specification`, `should_panic` `profile_slices_without_carry_disagree` |
| 3. Watch (`watch_`) | `model/paragraph_profile_watch/kani_proofs.rs` | an **inductive step** over a model of the buffer's **history-dependent lines** (ledger A42: an insertion splits only its own text, a deletion joins the lines whose starts it removes): any buffer of ≤ 2 symbols from {`a`, `\r`, `\n`, U+2029} with any line-start subset after delimiters (a superset of the reachable ones), any watch state and high-waters ≤ 16 satisfying the invariant, one edit inserting ≤ 2 symbols at any offset or deleting ≤ 2, `r_batch` 1–2, `v_batch` ≤ 16; fixed-capacity arrays, `unwind(8)`, CaDiCaL. **Weakened from the design** (≤ 4 start symbols, ≤ 3 replayed edits, `unwind(12)`): one replayed edit already took 14 minutes and 9 GiB, so the replay was replaced by induction, which covers every edit sequence but only buffers of ≤ 2 symbols before an edit. Deleting the text between `\r` and `\n` needs three symbols (its cover was unsatisfiable in the 2-symbol step), so a fixed-shape harness proves that one deletion over `\r`, any symbol, `\n` with any line structure and related state | `watch_step_preserves_the_invariant`, `watch_reads_are_bounded`, `watch_delete_between_cr_and_lf_preserves_the_invariant`, `should_panic` `watch_fast_path_without_a_carried_bound_is_unsound` |
| 4. Scale (`scale_`) | `model/document_scale/kani_proofs.rs` | every `u64` profile component, unbounded, no loops | `scale_is_monotone`, `scale_protected_view_is_upward_closed`, `scale_join_is_a_meet_on_presentation_features`, `scale_of_a_profile_join_is_the_join_of_scales`, `scale_byte_tiers_match_the_tier_reference` (against `byte_tier_reference`, the independent tier table; it compared with the frozen `retired_byte_tiers` transcription of `FileSizeCheck` until `power-of-two-thresholds` changed the tiers), `should_panic` `scale_save_without_join_reenables_a_feature` |

Beyond the 8-byte boundary/profile domain the evidence is the property tests in
`crates/lushtext-core/tests/properties/paragraph_boundary.rs`, which compare
paragraph splits and slice ends with `pango::find_paragraph_boundary` and check
slice independence with the production configuration on long strings.

**Design-time findings.**

- *The uncarried fast-path bound* (the draft watch skipped the density
  recompute when `worst_batch_chars + inserted ≤ V_batch` without carrying the
  bound): **stands**. Two fast keystrokes can cross `V_batch` unseen; the shipped
  watch carries `density_bound`, and `watch_fast_path_without_a_carried_bound_is_unsound`
  pins the retired form (Kani finds the crossing).
- *The line-span delete trigger* (deciding the slow path by
  `start.line() != end.line()` misses a density rise when the text between `\r`
  and `\n` is deleted): **withdrawn at apply time.** A headless probe showed that
  `GtkTextBuffer` lines depend on edit history (now ledger A42): deleting the
  text between `\r` and `\n` removes no line, so with the buffer's own lines the
  line-span and line-count tests agree and a `should_panic` harness would have no
  counterexample. The finding came from modelling the buffer with Pango's rule
  over the whole text, which is right only for text inserted whole; the watch
  model now plays the history-dependent rule.

**Tractability notes.** The transcription of the retired `'\n'`-only slicer
first used the library's `str::rfind`/`str::find`, and CBMC took **26 minutes**
(1,547 s) for that one `should_panic` harness; rewritten as byte loops (`'\n'`
is one ASCII byte that never occurs inside a multibyte scalar, so the result is
identical) it verifies in **158 s**. Likewise the harnesses count scalars with a
per-byte lead-byte loop instead of `chars().count()`, whose chunked library
implementation CBMC could not unwind within the bound; the watch core's
`char_count` is a lead-byte count for the same reason.

**Shard budgets.** Six shards, all gated `scheduled`. Local `make kani`
(Kani 0.68.0, 2026-10-20, wall time including the compile, peak RSS):
`core-document-scale` 5.6 min / 2.7 GiB (the scale group plus three boundary
harnesses), `core-paragraph-boundary` 14.8 min / 3.7 GiB (the slice-choice and
reference-rule harnesses, split off by the fit order), `core-paragraph-profile`
9.8 min / 8.3 GiB (the profile group plus the CR/LF deletion harness, 388 s).
The three general watch harnesses took 652-779 s each and together with the
profile group 38 local minutes, past the 25-minute margin, so each has its own
shard: `core-profile-watch-step`, `core-profile-watch-reads`,
`core-profile-watch-unsound`. Runner budgets from the dispatched `kani.yml`
runs 39440638502 and 39446126819 (max of the two, rounded up; every shard
within 25 minutes and 12 GiB):

| Shard | Run 1 | Run 2 | Recorded |
| --- | --- | --- | --- |
| `core-document-scale` | 8.14 min / 2.67 GiB | 6.51 / 2.67 | 8.2 min / 2.7 GiB |
| `core-paragraph-boundary` | 20.83 / 3.73 | 21.82 / 3.73 | 21.9 / 3.8 |
| `core-paragraph-profile` | 14.62 / 8.27 | 13.21 / 8.27 | 14.7 / 8.3 |
| `core-profile-watch-step` | 17.50 / 10.34 | 19.39 / 10.34 | 19.4 / 10.4 |
| `core-profile-watch-reads` | 17.09 / 10.33 | 18.40 / 10.33 | 18.4 / 10.4 |
| `core-profile-watch-unsound` | 19.48 / 10.35 | 17.78 / 10.35 | 19.5 / 10.4 |

`core-document-scale` was measured before the `join` rewrite that removed the
splice's unkillable mutants (same harnesses; 5.6 local minutes before and
after). No bound was weakened for the budget: the split alone fit.

**`bound-post-open-settle` (C6, 2026-10-30).** A new shard,
`core-post-open-settle` (gate `scheduled`), holds eight allocation-free
harnesses: the two-budget slice-end decision (`model/buffer_replacement/
kani_proofs.rs`: exact coverage, both budgets unless a single over-budget
paragraph, the longest admissible prefix, a `should_panic` pin that the byte
budget alone exceeds `V_SLICE`, and the density routing) and the paced-restyle
plan and settle predicate (`ui/editor_page/load/policy/kani_proofs.rs`: exact
coverage, visible paragraphs first then the alternation, `V_SLICE` per range
unless one paragraph, and every settle clause), over at most six paragraphs
with symbolic lengths and budgets. The text scanner that produces the lengths
stays pinned by C1's harnesses (review R15). Local `make kani`: 10.6 min /
1.69 GiB peak, every harness SUCCESSFUL; the slowest are the restyle
`V_SLICE` bound (254 s) and slice coverage (247 s). Runner figures: 14.21 and 13.88 min / 1.75 GiB in the two dispatched
`kani.yml` runs (runs `42169248534` and `42172535348`, `close-protected-install-proof-strength`,
2026-11-06), recorded as 14.3 min / 1.8 GiB; the provisional local figure is
gone. Two later dispatches on the same change's final form (runs
`42281883363` and `42291228680`) measured 17.20 and 16.13 min, so the record
was raised to 17.2 min / 1.8 GiB. `DocumentScale` gained a
language input (`SyntaxLanguage`); `scale_is_monotone` and the two join
harnesses are now stated over every language, and
`scale_is_monotone_in_the_language_threshold` is new (shard
`core-document-scale`).

**Proof strength (6K.4, measured 2026-10-28/29).** Each module was mutated and
run against both oracles of `scripts/proof-strength.py`: the Kani arm with every
tier (`--tier all`, cheapest harness first), sharded three ways with one
disposable worktree per shard and one admitted 16 GiB scope each, and the tests
arm (cargo-mutants with `--features lushtext-core/property-tests`) unsharded.

- **Tools and revision.** Kani 0.68.0, cargo-mutants 27.0.0. Both arms ran at
  `2fcc4968`, which the rebases onto `main` turned into `64a789f2`; the shipped
  source of the three modules is identical at the branch tip (only their
  `#[cfg(test)]` modules changed since), so the results stand for the tip.
  `boundary_newline_only_slicer_disagrees` is listed in `NOT_ORACLE_HARNESSES`:
  it checks a transcription inside the harness file, not the shipped function.
- **Cost.** Kani-arm verification time, summed over mutants: `document_scale`
  0.3 h, `paragraph_boundary` 15.5 h, `paragraph_profile_watch` 21.8 h (its
  harnesses take 11–13 minutes each on the baseline); peak CBMC memory 11.7 GiB.
  Three shards ran concurrently, about 15 hours of wall time.

Joined table (`proof-strength.py report`, the excluded equivalent mutants below
already removed):

| Module (revision) | Mutants | Floor | Unviable (Kani / tests) | Tests-only kills | Kani-only kills | Both | Either | Vacuity kills | Kani timeouts | Kani survivors |
|---|---|---|---|---|---|---|---|---|---|---|
| `model/document_scale.rs` (`2fcc4968`) | 164 | 38 | 13 / 13 | 76 | 0 | 75 | 151 | 3 | 0 | 73 |
| `model/paragraph_boundary.rs` (`2fcc4968`) | 97 | 38 | 6 / 6 | 2 | 0 | 78 | 80 | 0 | 0 | 13 |
| `model/paragraph_profile_watch.rs` (`2fcc4968`) | 52 | 38 | 6 / 6 | 11 | 0 | 29 | 40 | 0 | 16 | 1 |

**Missed by both arms: 17, all killed by tests added afterwards** (`0466df82`,
unit tests in each module's own test module, which change no mutant):
`ProfileSummary::max` `>` with `<` or `==` (6; only the scale group's
`scale_of_a_profile_join_is_the_join_of_scales` uses it, and it is outside the
boundary oracle), `ProfileConfig::window` `>` with `==` (a window past the ring
capacity), `ParagraphLengthFold::paragraphs` and `longest_paragraph_chars` (4),
the watch's `char_count` `&` with `|`/`^` (2; the tests never typed a
multibyte scalar), `window_range`'s two clamps `>` with `==` (2; unreachable
from a consistent buffer, pinned directly), and `complete`'s head length
`start − first + 1` (2; a window whose first line is not 0 with an inner
paragraph). Re-running `make mutants-smoke` at the branch tip (2026-10-29)
confirms the kills: `paragraph_boundary.rs` 108 mutants, 91 caught, 6
unviable, 11 missed; `paragraph_profile_watch.rs` 57, 46 caught, 6 unviable,
5 missed. Every miss is one of the equivalent mutants below (the smoke runs with
`--no-config`, so it does not apply their exclusions).

**Equivalent, excluded** (`.cargo/mutants.toml`, each with its reason): in
`paragraph_boundary.rs`, the budget-floor loop's `>` at `:161:22` (`>=`, `<`,
`==` pick the same break, because break ends are scalar boundaries), the ties
of `ProfileConfig::window`, `ProfileSummary::max` and the fold's two
high-waters (`>` with `>=`), and the zeroed density ring's fill branch
(`ring_len < window` with `>` or `==`); in `paragraph_profile_watch.rs`, `max`,
`window_range`'s three `>` with `>=`, and `inner_lengths` reading the run when
`end_line == start_line` (a run that adds no line has no delimiter, ledger A42).

**Accepted gaps (Kani survivors and timeouts the tests arm kills).**

- `document_scale.rs` (73): the reduced-features vocabulary and wording
  (`ReducedFeatures` mask, membership and presentation helpers and
  `ScaleFeature::is_presentation` 37,
  `describe`/`primary_reason`/`label`/`because`/`join_list`/`capitalize` 19),
  the `LocalHistoryAvailability` predicates (6), `DocumentScale::allows` (1),
  `S_SYNTAX`'s `1024 * 1024` (2; the byte-tier harness compares with the
  retired 10 MB tiers, where syntax moved on purpose), and the six threshold
  comparisons of `for_profile` (`>` with `>=`) plus two `!` deletions (8). The
  scale harnesses state monotonicity, upward closure, the meet law and the
  retired byte tiers, not the exact paragraph thresholds or the notice text;
  the unit tests pin each threshold at `t` and `t + 1`. The three vacuity
  kills (`has_reason -> false`, `allows -> true/false`) show the covers doing
  their job.
- `paragraph_boundary.rs` (13): the 11 missed-by-both above, before their
  tests, plus `ParagraphLengthFold::worst_batch_chars` (2), which no boundary
  harness reads and the profile tests pin.
- `paragraph_profile_watch.rs` (16 timeouts, 1 survivor): the general watch
  harnesses take 11–13 minutes, so a mutant that slows the step past three
  times that times out; 10 are killed by the tests arm and 6 are the
  missed-by-both above. The survivor, `inner_lengths -> empty()`, is outside
  the inductive domain: a step inserts at most two symbols, so an inner line
  (between two delimiters of the run) is always empty and contributes 0 either
  way; the unit tests with longer runs kill it. This is the recorded weakening
  of the watch domain, not a new one.

No harness or assertion was added, so no shard was re-measured.

### Protected View fold (`long-line-protected-view`, C2 of the long-line programme)

One pure module, `model/protected_fold.rs`, with its harnesses in
`model/protected_fold/kani_proofs.rs` (design D12, ids H1–H2s), over the
production `fold_step`/`fold_finish`, `FoldRange::locate`,
`FoldLocation::column_of` and `fold_byte_offset`.

**Design-time findings, both fixed before any code (task 2.10).**

- *The first draft's "fold when the window would overflow" rule* (each
  paragraph shown at `min(len, N_visible)`, folded to `N_dense` only when adding
  it would push the running window over `V_batch`) is unsound. Hand-found
  counterexample: `V_batch = 10`, `R_batch = 2`, `N_dense = 5`, `N_visible = 8`,
  two 8-character paragraphs show 8 + 5 = 13 > 10. The windowed rule shows
  5 + 5. Pinned by the unit test `the_overflow_rule_counterexample_is_fixed`
  against a frozen copy of the superseded rule.
- *The excess-budget defect* (adversarial review, 2026-10-29): the second
  draft capped every paragraph at `N_dense + E`, `E = V_batch − R_batch ·
  N_dense`. With C0's values `E = 0`, so every paragraph over 250 characters was
  folded whatever its neighbours held. The windowed rule folds only members of
  over-budget windows; `the_excess_budget_defect_is_fixed` pins a 251-character
  paragraph in an under-budget window staying whole (the frozen superseded rule
  folds it).

**Kani counterexamples.** One, expected: task 2.7 ran H1 against a fold with
`length_cap` alone (before `density_cap` existed); Kani failed H1's window
assertion in 206 s. `density_bound_fails_without_the_density_fold` (H1x) keeps
that counterexample as a `should_panic` harness. No harness of the shipped fold
produced a counterexample.

**Tractability (fit order: split first).** The designed forms did not finish:

| Form | Outcome | Fix |
| --- | --- | --- |
| H1 monolithic (every window's visible sum asserted over the run), symbolic `r_fold`, `u128` sums | > 24 min | split H1 into the stream facts (every paragraph shows at most its capped count; every member of an over-budget window shows at most `n_dense`) and the general window lemma H1w; per-`r_fold` instances; `u64` sums under a new precondition `r_fold · head_cap ≤ u64::MAX`; under `cfg(kani)` the window sum is added up from the ring (production keeps the O(1) running sum, pinned equal by `running_sum_equals_direct_sum` and the property tests) |
| H2 with symbolic `r_fold` | 1,177 s | per-`r_fold` instances and the changes above |
| H2s sequential (whole run, then a second run from the split) | > 27 min | lockstep comparison of the two runs |
| H2b with three `chars()` passes over 8 symbolic bytes | CBMC out of its 14 GiB address space | lead-byte counting in the harness, and `fold_byte_offset` itself became a lead-byte scan (no decoding) |

No proof bound was reduced: the domains are the design's (up to 6 paragraphs of
arbitrary `u64` length, `r_fold` 1–3, every accepted threshold tuple, every
valid UTF-8 string of ≤ 8 bytes, every `u64` column). The threshold domain
gained one precondition, `r_fold · head_cap ≤ u64::MAX` (production: 224 ·
15,000).

**Shards.** `core-protected-fold` (H1 ×3, H1w, H1c, H1x; `pull-request`),
`core-protected-fold-shape` (H2 ×3; `scheduled`) and
`core-protected-fold-mapping` (H2b, H2c, H2s ×3; `scheduled`). Local
`make kani KANI_MEASURE` (Kani 0.68.0, 2026-10-30), two runs each, the larger
kept: `core-protected-fold` 3.77 and 6.88 min / 1.45 GiB (H1 r1/r2/r3 up to
37 / 60 / 301 s, H1w 1.9 s, H1x 0.6 s, H1c 0.04 s); the scheduled harnesses
14.42 and 17.28 min / 1.51 GiB as one group (H2 r1/r2/r3 up to 62 / 70 / 597 s,
H2s r1/r2/r3 up to 36 / 54 / 361 s, H2b 32 s, H2c 0.4 s), split into two
shards because H2 alone is about 12 minutes. CBMC's time for the `r_fold = 3`
instances varied by up to 2.2× between runs on the same tree. **Runner
figures** (runs `42169248534` and `42172535348`, 2026-11-06, max of the two):
`core-protected-fold` 9.24 / 8.68 min → 9.3 min / 1.7 GiB (`pull-request`,
inside the 15-minute margin; raised to 12.4 min by the later runs
`42281883363` and `42291228680`, 10.40 / 12.32 min, still inside it), `core-protected-fold-shape` 22.78 / 20.67 min →
22.8 min / 1.7 GiB (the closest shard to the 25-minute margin),
`core-protected-fold-mapping` 8.19 / 11.64 min → 11.7 min / 1.7 GiB. They
replace the local figures above.

**Proof strength (task 2.9, 2026-10-30/31; Kani 0.68.0, cargo-mutants 27.0.0,
`--tier ci`, Kani arm sharded 2 ways).**

| Revision | Mutants | Unviable | Kani kills (`should_panic`) | Vacuity | Kani survivors |
| --- | --- | --- | --- | --- | --- |
| `f8f1bf5f` | 118 | 18 | 86 (2) | 0 | 14 |
| `e78db80c` | 110 | 17 | 81 (2) | 2 | 7 |

Triage of `f8f1bf5f`'s 14, all closed in `e78db80c`:
- `A28_SAFE_CHARS`'s expression (`/`→`%`, `/`→`*`, `*`→`+`): H1c now asserts the
  constant is exactly the `int32` overflow bound at the largest zoom.
- `FoldState::paragraphs` (→ 0, → 1): the harnesses' fold run asserts it, and
  `thresholds()`.
- `fold_finish`'s shortness test and `next_index - 1` (`<`→`<=`, `&&`→`||`,
  `>`→`>=`, `-`→`+`, `-`→`/`): equivalent (a held tail over budget implies the
  last full window was). Removed by simplifying the state to `dense_until` and
  dropping the test, not excluded.
- `min_u64` `<`→`<=`: equivalent (a tie returns the same value); excluded in
  `.cargo/mutants.toml`.
- `window_capped_sum`'s production form (→ 0, → 1) and `plan_folds` (→ `vec![]`):
  not compiled under Kani (`cfg(not(kani))`) or not called by a harness; the
  tests arm kills them.

Triage of `e78db80c`'s 7 survivors and 2 vacuity results: every one is in a
function only H2 (the fold shape and exact-specification harness) checks
directly — `window_is_over_budget` (`>`→`>=`; → `true`, vacuity),
`dense_visible` → 0, `density_cap` → 0, and `emit_oldest`'s `paragraph <
dense_until` and `visible < length` (`<`→`<=`, one of them vacuity) — and H2's
instances were all in the `local` tier, so the `ci`-tier run never ran H2. H2
`r_fold = 1` (62 s) is now `ci`; each of these mutants breaks H2's equality
with the specification or its positive-tail assertion. Plus the two
`cfg(not(kani))`/test-wrapper survivors above. **Remaining:** re-running these
six mutants with H2 r1 in the `ci` list (stopped while waiting for memory;
about 15 minutes).

Tests arm (`e78db80c`, interrupted at 76 of 110 by the session coordinator for
holding the shared lock): 55 caught, 12 unviable, 9 missed, all nine in the
`cfg(kani)` form of `window_capped_sum`, which no test build compiles and the
Kani arm kills. **Remaining:** the last 34 mutants of the tests arm (resumable
from `target/proof-strength/results/e78db80c…/tests/`), in pieces of at most
about 20 minutes.

### Protected View policy (`long-line-protected-view`, C2, 2026-10-31)

`ui/editor_page/protected_view/policy.rs` is proved by eight harnesses in
`policy/kani_proofs.rs` (design D12): H3 (no mutating action is admitted),
H3m (monotone entry and the entry undo), the `should_panic` pins H3x
(eviction reload re-deriving) and H3u (entry undo after a load entry), H4n
(navigation), H4f (find batches) and the `should_panic` pin H4x (a record
built without admission). Two outcomes differ from the design:

- **H4 (the inspector tiling) is not a harness.** With a symbolic width, and
  again at the production width `N_INSPECT`, CBMC did not finish it within the
  20-minute cap: every check of the tiling is a 64-bit division, which CBMC
  bit-blasts. Its statement is carried by the property test
  `inspector_windows_tile_over_the_whole_range` (any `u64` length, the
  production width and widths 1 to `N_INSPECT`, random index and column) and
  the exhaustive unit test `inspector_windows_tile_for_every_small_width`
  (widths 1–7, lengths up to 40).
- **H4n runs at the production width.** Its first form (symbolic width, the
  window re-derived with `inspector_window`) ran past 71 minutes; its second
  (compared with a second `inspector_window_containing` call, which asked CBMC
  to prove two dividers equivalent) timed out at 20. The shipped form checks
  the window `navigation_target` returns by its defining properties (start
  `index · n`, 1 to `n` characters, full unless it ends the paragraph,
  contains the clamped column), by multiplication by the constant width only:
  784 s. Other widths are an exhaustive unit test.

Shards, both `scheduled`: `core-protected-view` (H3, H3m, H3x, H3u, H4f,
H4x), local 1.09 min / 3.34 GiB, runner 3.39 / 3.53 min → 3.6 min / 3.4 GiB;
`core-protected-view-navigation` (H4n), local 13.26 min / 1.41 GiB, runner
1.96 / 2.52 min → 2.6 min / 1.7 GiB (runs `42169248534` and `42172535348`, 2026-11-06; H4n verifies in about 1 s on the runner since
`power-of-two-thresholds` set `N_INSPECT` to 512, which turns its one division
by the constant width into a shift; the local 784 s predates that).
No counterexample was found. Proof strength for the module has not run yet.

### Sliced protected install (`sliced-protected-install`, C3 of the long-line programme, 2026-11-02)

`model/protected_install.rs` is the GTK-free planner that cuts a protected
body into visible slices, one head per folded paragraph and hidden-tail slices
of at most `tail_slice_bytes`; `ProtectedInstallLimits::for_settle_budget`
derives that size from `B_SETTLE_US` (256 KiB, the cap, binds in production).
Shard `core-protected-install` (`protected_install/kani_proofs.rs`):

- **K7** (`protected_clear_plan_covers_the_buffer_once`) the clear plan over
  up to 4 recorded ranges of 0..=15 bytes and a clear budget of 4..=7: each
  paragraph's ranges deleted from its first, each once, every turn maximal and
  within the budget unless one range alone exceeds it. (Revised from "from the
  end": ledger A76 measured a backwards clear's per-range cost growing with
  the text before the range.)
- **K8b** (`one_paragraph_fold_shows_its_head_cap`): C2's real
  `fold_step`/`fold_finish` fold a lone paragraph of any `u64` length, with
  density parameters that cannot bind on one paragraph, to exactly
  `min(length, head_cap)` visible characters, the fold the planner's
  giant-paragraph harness and property tests build directly. It found a
  harness overflow (`2 * n_dense` for `n_dense` near `u64::MAX`), fixed with
  `checked_mul`.
- **K10** (`settle_budget_derivation_fits_and_never_overflows`) over every
  `u64` input: no panic or overflow, an `Ok` within
  `MIN_TAIL_SLICE_BYTES..=MAX_SLICE_BYTES` and accepted by
  `ProtectedInstallLimits::new` (so it composes with the planner's per-slice
  bound). That an `Ok` fits the budget with its margin and is the largest that
  does (or the cap), and `Err` exactly when the minimum does not fit, is
  **property-tested** over every magnitude of `u64`
  (`settle_budget_derivation_fits_and_is_the_largest`, 4,096 cases): stated in
  the harness, CBMC's 128-bit multiplications and divisions by symbolic
  divisors did not finish in 20 minutes. Production calls it with constants,
  pinned by a unit test.
- **K11** (`unrounded_tail_end_splits_a_scalar`, `should_panic`): the same
  stepper with the rounding removed ends a tail slice inside a scalar; the
  covers report it reached inside a 3- and a 4-byte scalar (and, with the
  12-byte domain, a 2-byte one). Domain: one undelimited 12-byte paragraph of
  one 2-, 3- or 4-byte scalar, `head_cap` 1..=3, tail budget 4..=7, the first
  two slices. It pins the guard from the other side: K3's property (below)
  fails if production stops rounding, and this fails if the stepper stops
  honouring its rounding argument.

**Proved by one-step induction: the whole-plan properties K1–K6, K8 and K9**
(`close-protected-install-proof-strength`, 2026-11-06, merged as PR #86,
`main` `55966a83`, and archived 2026-11-06,
`openspec/changes/archive/2026-11-06-close-protected-install-proof-strength/`;
progress, exact bytes,
no slice end inside a scalar or a CRLF, homogeneity, the per-slice bounds,
`last_of_tail`, the visible/hidden switch at the head's end, and the
slice-count bound). Shards `core-protected-install-step` and
`core-protected-install-step-visible`, harnesses `step_*` in
`protected_install/kani_proofs.rs`.

- **Domain** (planner rustdoc, harness docs and the `main-thread-responsiveness`
  spec say the same): every document of **at most 8 bytes** of whole scalars
  of `a`, `é`, `€`, `𝄞`, `\r`, `\n` and U+2029 (so `\r\n` too); every fold
  plan of up to two ranges in strictly increasing paragraph order with
  `head_chars` 0..=3 (a superset of C2's plans; K8b proves C2's fold of a lone
  paragraph); tail budgets 4..=7; visible budgets of 1..=8 bytes with 1..=3
  characters or none; every well-formed cursor over them.
- **`well_formed(document, ranges, cursor)`** (design D2): the offset is a safe
  point (a char boundary not between `\r` and `\n`); `paragraph` counts the
  delimiters wholly before it; the ranges before `next_range` are behind the
  cursor, or are the folded paragraph being finished in `InTail`/`AtDelimiter`,
  and the rest ahead of it; `ParagraphStart` is at a paragraph start or the
  text's end, `InTail` lies in the content of the folded paragraph
  `ranges[next_range − 1]` at or after its head's end, and `AtDelimiter` is at
  that paragraph's content end. The `next_range − 1` clauses make a hidden-tail
  slice provably part of a *folded* paragraph's tail. The predicate reads the
  text through per-point `u8` tables the harness builds in one pass with its
  own delimiter scanner, independent of `next_paragraph_break` and
  `first_delimiter_in`.
- **The induction.** `step_initial_cursor_is_well_formed`: the initial cursor
  is well-formed for every document and plan, and a well-formed cursor at the
  text's end plans nothing (K2's `None`). `step_head_ends_at_the_fold_point`,
  `step_hidden_tail_slices_are_safe_and_bounded`,
  `step_hidden_tail_end_continues_into_a_visible_slice` (the planner's
  `continue` when an `InTail` cursor sits on the delimiter) and
  `step_visible_slices_hold_whole_unfolded_paragraphs` (from `ParagraphStart`
  and from `AtDelimiter`): one call of the production `plan_protected_install`
  from any well-formed cursor with text left returns a slice whose end is safe
  (K3), which is homogeneous (a head or tail slice holds no delimiter byte and
  lies in the folded paragraph `ranges[next_range − 1]`; a visible slice ends at
  a paragraph start or the end and holds no paragraph at or after the next
  fold: K4), meets its bound (a tail slice `≤ B`, and `≥ B − 3` unless
  `last_of_tail`; a visible slice within both budgets unless it is exactly one
  unit, which `PacedSlice::admit` always admits: K5, from which K9 follows),
  sets `last_of_tail` exactly at the tail's end and leaves the next tail slice
  at a non-delimiter (K4, K6), ends a head at the `head_chars`-th scalar or the
  content end (K8), and leaves a well-formed cursor at `slice.end` (K2). Each
  step advances the offset (K1) except an empty head, which moves the phase
  from `ParagraphStart` to `InTail`; `(offset, phase rank)` decreases
  lexicographically, so every plan terminates. Every plan of the domain is a
  chain of proved steps from offset 0 to the text's end, so the properties
  hold for every slice of every plan, not for a sample. The covers report every
  tail rounding (by 1, 2 and 3 bytes), a tail of exactly one budget,
  `last_of_tail` at a delimiter and at the end, the `continue` path, an empty
  head, a visible slice cut by the byte budget, by the character budget and
  before a fold, and a `\r\n` straddling a budget.
- **Failing first** (a scratch worktree, not committed; `.claude/handoffs/
  close-protected-install-proof-strength/failing-first-final.log`): with
  `plan_protected_install` routed through `plan_with(…, unrounded)`, the
  hidden-tail harness fails on K3 (`self.document.safe[slice.end]`, 111 s);
  with `visible_slice`'s next-fold stop removed, the visible harness fails on
  the next-fold clause (`last < fold || (last == fold && ends_at_start)`) and
  on `well_formed` after the step (277 s). The first, rescanning form of the
  predicate failed the same way (606 s and 580 s).
- **Cost and form** (Kani 0.68.0, CBMC 6.11.0, one CBMC at a time under
  `scripts/with-memory-cap.sh --address-space 16G`, `taskset -c 8-23`, load
  0.9–1.3): the first form rescanned the text for every symbolic offset
  (`paragraph_of`, `content_end` loops) and took 80 / 221 / 720 / 607 s and up
  to 6.2 GiB (initial / head / hidden tail with its `continue` / visible),
  27 minutes together. The table form, with the hidden-tail step split in two,
  takes 66 / 110 / 132 / 262 / 335 s (initial / head / tail slice /
  `continue` / visible) and at most 4.5 GiB, 15.2 minutes together, still over
  the 15-minute local budget for one shard, so the visible step has a shard of
  its own. With `u64` tables the same form took 125–399 s and 7.1 GiB.
- **Domain choice (design D4).** 10 bytes (unwind 12) was tried once per
  harness and **not adopted**: the initial harness took 167 s / 4.6 GiB, the
  head 178 s / 5.9 GiB, and the tail slice 241 s / 6.3 GiB, over the 6 GiB
  per-harness limit; the run was stopped there (`domain-10.log`). The bound is
  8 bytes.
- **No counterexample** on the shipped planner; no defect found.

**Proof strength (C3 task 3.11, 2026-11-05/06; revision `0ed33ccd`, Kani
0.68.0, CBMC 6.11.0, cargo-mutants 27.0.0, `--tier all`).** Both oracles of
`scripts/proof-strength.py` over `model/protected_install.rs`: the Kani arm
with every harness of the module (the four of `core-protected-install` and
the five `step_*`), the tests arm with cargo-mutants over the workspace
(`--features lushtext-core/property-tests`). The Kani arm ran one CBMC at a
time to 74 of 143 mutants, then as three shards of `--shard k/3`, each under
`with-memory-cap.sh 16G` (the per-mutant results are kept, so the split does
not change them); each `step_*` mutant run peaks at about 4.6 GiB.

| Revision | Mutants | Floor | Unviable (Kani / tests) | Kani kills (`should_panic`) | Tests kills | Both | Either | Vacuity | Kani timeouts | Kani survivors |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `0ed33ccd` | 143 | 41 | 5 / 5 | 96 (0) | 108 | 94 | 110 | 2 | 0 | 40 |

No timeout, so nothing was re-run. The tests arm above is the run at
`0ed33ccd`; the unit tests the triage added (`b2054697` and the change's last
commit) were re-checked with cargo-mutants on the 30 mutants it had missed
(`retest-tests-arm*.log` in the handoff directory): it now kills 25 of them. The other five are the three equivalent mutants
below and `first_delimiter_in`'s `index < to` → `<=` (353:17) and
`visible_slice`'s `next_start > content_end` → `>=` (516:23), which the Kani
arm kills. Of the 143, the three equivalent mutants are the only ones neither
oracle kills.

Triage of the 40 Kani survivors (each exactly one class; no survivor showed
the planner breaking its contract, so no defect was fixed):

| Mutants | Class | Reason |
| --- | --- | --- |
| `PROTECTED_TAIL_SLICE_BYTES`, `PROTECTED_CLEAR_SLICE_BYTES` (`*`→`+`, 2) | accepted gap | production constants; the harnesses take symbolic limits. A unit test pins each (tests kill both). |
| `PROTECTED_TAIL_SCAN_BYTES` (`*`→`+`, `*`→`/` at both operators, 4) | accepted gap | the executor's scan window; no harness reads it. Unit test added (`b2054697`). |
| `paragraph_content_end` (→ `Ok(0)`, → `Ok(1)`, the `window_end == len` guard → `true`/`false` and `==`→`!=`, the resume `+`→`-`/`*`; 7) | accepted gap | an executor-facing helper outside the planner's Kani domain; no oracle harness calls it. Unit test added (`b2054697`). |
| `hidden_tail_requires_slicing` (→ `true`/`false`, `>`→`==`/`<`/`>=`; 5) | accepted gap | the executor's direct-or-sliced choice, outside the planner. Unit test added (`b2054697`). |
| `ProtectedInstallLimits::for_settle_budget` (`/`→`%`, `*`→`+`/`/` twice, the final `<`→`<=`; 6) | accepted gap | K10 proves the derivation panic-free and admissible, not its exact value; the unit test pinning 256 KiB kills all six. |
| `for_settle_budget`'s `candidate < cap` → `<=` (1) | equivalent | at `candidate == cap` both forms return `cap`. |
| `ProtectedInstallCursor::offset` (→ 0, → 1), `in_tail` (→ `true`/`false`; 4) | accepted gap | accessors the executor reads; the harnesses read the fields. Unit test added (`b2054697`). |
| `round_down_to_safe_boundary` `end > floor` → `>=`, `end < len` → `<=`, `bytes[end] == b'\n'` → `!=`, `end - 1` → `end / 1` (4) | equivalent (in the planner) | its only call is a hidden-tail slice with `candidate < len` (so `end < len` throughout), starting at a scalar boundary `floor` (so the loop stops there either way), over a window `first_delimiter_in` found free of `\r` (so the `\r\n` clause is always false). The helper's own contract is pinned by the unit test `the_tail_rounding_stops_at_its_floor_and_never_splits_a_scalar_or_a_crlf`, which kills all four. |
| `first_delimiter_in`'s `memchr3` skip (`+=`→`-=`/`*=`, 2) | accepted gap | `#[cfg(not(kani))]`; Kani checks the byte loop. Tests kill both. |
| `first_delimiter_in` U+2029 test `&&`→`||` (1) | accepted gap | the proofs' alphabet has no scalar sharing U+2029's `E2 80` prefix (U+2028 is `E2 80 A8`). Unit test added (`only_u2029_among_the_e2_80_scalars_is_a_paragraph_delimiter`). Review decision: the Kani alphabet is not widened (one more symbolic scalar at a domain whose 10-byte form already exceeded 6 GiB); the property tests' generator draws U+2028 as content instead, and both planner properties fail with the mutant applied. |
| `visible_slice`'s `at_delimiter` initialiser `==`→`!=` and `slice.paragraphs() > 0` → `>= 0` (2) | equivalent | `at_delimiter` is read only before the first paragraph is admitted, when `paragraphs() == 0` already blocks the break; and `plan_with` sends a `ParagraphStart` cursor at the next folded paragraph to the head arm, so the first iteration never breaks either way. |
| `visible_slice`'s second `&&`→`||` and the paragraph length's `next_start - end` → `+` (2) | add harness/assertion | both produced valid but shorter visible slices (one paragraph per slice; a unit's bytes overcounted), and the step harnesses proved only K5's upper bounds. `check_visible` now also asserts that a visible slice stopping before the text's end and before the next fold could not take its next unit, as the ordinary slicer cuts; both mutants were re-run under it (each applied by hand in a scratch worktree exactly as cargo-mutants applies it) and are killed on that assertion (501:58 in 91 s, 509:32 in 364 s, `step_visible_slices_hold_whole_unfolded_paragraphs`; `triage-kill.log` in the handoff directory). |

The two vacuity results (`for_settle_budget`'s `candidate < cap` guard →
`false` and `<`→`==`) make the derivation return the cap for every cost that
does not hit it exactly, so K10's `bytes < MAX_SLICE_BYTES` cover becomes
unsatisfiable while every assertion still holds; the tests kill both.

**History: the whole-plan attempt** (`sliced-protected-install`, 2026-11-02).
Written as C3's design D5 asked, over every document of a few bytes run
through the whole planner, these properties did not fit CBMC on the reference
workstation in any domain tried (runs `kani-3` … `kani-7` in
`.claude/handoffs/c3/`); the step harnesses replace them:

| Domain | Fold in front of the planner | Result |
|---|---|---|
| documents ≤ 10 bytes, giant paragraph ≤ 10 bytes | C2's real `fold_step`, symbolic thresholds | K1 still in symbolic execution after 10 min at 7 GB |
| documents ≤ 6 bytes | C2's real `fold_step` | K1 out of memory (16 GiB) in propositional reduction, 241 s |
| documents ≤ 6 bytes | any well-formed plan (a superset of C2's) | K1 out of memory (16 GiB), 230 s |
| documents ≤ 4 bytes, unwind 6 | any well-formed plan | K1 fails its unwinding assertion (more slices than the bound), 389 s |
| giant paragraph ≤ 6 bytes, unwind 10 | its fold built directly | K8 out of memory (16 GiB), 635 s |

The property tests (`tests/properties/protected_install.rs`: many paragraphs
of every delimiter and scalar length, C2's fold plans at small thresholds,
small and production budgets, and multi-megabyte tails) still assert every
property beyond the Kani domain: K1 progress and termination; K2 exact bytes;
K3; K4 and `last_of_tail`; both halves of K5; K6; K8 with every tail byte
hidden and `head_chars + tail_chars` equal to the paragraph's characters; K9
with `step = B − 3`. K8's "the head holds exactly `N_visible` characters" is
not asserted there, because C2's density rule may shorten a head on a dense
document; K8b proves C2's fold of a lone paragraph, where that rule does not
bind. The widget tests' byte-identity checks cover the executor over every
fixture shape.

**K9's bound, failing first (task 3.6).** The naive `⌈len / B⌉ + 1` cannot hold
for any planner that keeps slices within `B` and on scalar boundaries: a tail
of 4-byte scalars with `B = 5` takes one scalar per slice, 9 slices for a
36-byte tail against `⌈36 / 5⌉ = 8`. The unit test
`the_slice_count_bound_uses_the_rounded_step` pins that counterexample; the
property tests state the bound with `step = B − 3`.

**Runner figures** (`close-protected-install-proof-strength`, 2026-11-06).
Two `workflow_dispatch` runs of `kani.yml` on the change branch at
`0ed33ccd` (`main` `d59a1256` merged, so `power-of-two-thresholds` is
included), one after the other: `42169248534` and `42172535348`, every shard
exit 0. Each pending record took the larger of the two, rounded up to 0.1
(`core-protected-install` 8.7 min / 8.0 GiB, `core-protected-install-step`
17.9 min / 4.5 GiB, `core-protected-install-step-visible` 10.6 min / 4.6 GiB;
the C2, C6 and settle-evidence records in their sections). Every other shard
was checked against both runs: `widgets-geometry` (8.4 → 9.2 min),
`core-second-writer` (6.6 → 7.2 min), `core-geometry-policies` (13.6 → 14.3
min, 2.2 → 2.4 GiB; `pull-request`, inside 15 minutes) and
`core-document-scale` (8.2 → 10.2 min) were raised; none was lowered.
`core-paragraph-profile` peaked at 8.27 GiB in both runs, inside its 8.3 GiB
figure (`power-of-two-thresholds` had measured 8.8 GiB locally), and took
14.63 / 14.27 min against 14.7: it stands. No shard broke a margin, so none was
split; the closest are `core-protected-fold-shape` (22.8 of 25 min) and the
watch shards (10.4 of 12 GiB). **No shard is pending dispatch.** Locally
(`make kani KANI_MEASURE`, `0ed33ccd`, load 3.4–6.0 while another workload
ran, so not an idle figure): `core-protected-install-step` 16.34 min / 4.40
GiB, `core-protected-install-step-visible` 7.15 min / 4.18 GiB,
`core-protected-install` 5.25 min / 7.72 GiB (its four harnesses unchanged by
the narrowed filter).

| shard | run 42169248534 (exit / min / GiB) | run 42172535348 (exit / min / GiB) |
|---|---|---|
| `core-document-scale` | 0 / 10.15 / 2.67 | 0 / 8.97 / 2.67 |
| `core-geometry-policies` | 0 / 13.42 / 2.35 | 0 / 14.23 / 2.31 |
| `core-journal-and-write` | 0 / 7.51 / 2.54 | 0 / 9.44 / 2.54 |
| `core-journal-liveness` | 0 / 14.49 / 4.71 | 0 / 14.04 / 4.7 |
| `core-memory-policy` | 0 / 10.25 / 3.9 | 0 / 7.57 / 3.9 |
| `core-multi-window` | 0 / 7.95 / 2.53 | 0 / 7.65 / 2.53 |
| `core-paragraph-boundary` | 0 / 12.33 / 3.68 | 0 / 16.15 / 3.68 |
| `core-paragraph-profile` | 0 / 14.63 / 8.27 | 0 / 14.27 / 8.27 |
| `core-post-open-settle` | 0 / 14.21 / 1.75 | 0 / 13.88 / 1.75 |
| `core-profile-watch-reads` | 0 / 15.53 / 10.34 | 0 / 14.92 / 10.34 |
| `core-profile-watch-step` | 0 / 17.21 / 10.36 | 0 / 15.22 / 10.35 |
| `core-profile-watch-unsound` | 0 / 15.14 / 10.35 | 0 / 16.65 / 10.35 |
| `core-protected-fold` | 0 / 9.24 / 1.63 | 0 / 8.68 / 1.63 |
| `core-protected-fold-mapping` | 0 / 8.19 / 1.63 | 0 / 11.64 / 1.63 |
| `core-protected-fold-shape` | 0 / 22.78 / 1.63 | 0 / 20.67 / 1.62 |
| `core-protected-install` | 0 / 6.1 / 7.94 | 0 / 8.7 / 7.94 |
| `core-protected-install-step` | 0 / 12.89 / 4.42 | 0 / 17.85 / 4.43 |
| `core-protected-install-step-visible` | 0 / 10.52 / 4.51 | 0 / 7.49 / 4.51 |
| `core-protected-view` | 0 / 3.39 / 3.37 | 0 / 3.53 / 3.36 |
| `core-protected-view-navigation` | 0 / 1.96 / 1.63 | 0 / 2.52 / 1.63 |
| `core-second-writer` | 0 / 6.27 / 2.63 | 0 / 7.16 / 2.65 |
| `core-shell-geometry` | 0 / 10.26 / 2.56 | 0 / 10.43 / 2.56 |
| `widgets-geometry` | 0 / 9.14 / 1.62 | 0 / 6.35 / 1.63 |
| `widgets-slice-loop-pairs` | 0 / 12.09 / 1.93 | 0 / 14.87 / 1.93 |
| `widgets-slice-loop-requests` | 0 / 11.18 / 1.63 | 0 / 13.56 / 1.63 |
| `widgets-slice-loop-requests-two` | 0 / 13.63 / 1.62 | 0 / 14.67 / 1.63 |
| `widgets-slice-loop-rest` | 0 / 9.59 / 1.63 | 0 / 10.61 / 1.63 |
| `widgets-slice-loop-rest-three` | 0 / 11.62 / 1.63 | 0 / 13.03 / 1.63 |
| `widgets-slice-loop-unbounded` | 0 / 12.6 / 1.63 | 0 / 12.6 / 1.63 |

**Final form** (stage 4 review, 2026-11-06). The maximality assertion in
`check_visible` (added after proof strength, `d38bf2db`) changed both step
shards' harnesses after the two runs above, so two more sequential
`workflow_dispatch` runs measured the final branch at `83507a3b`:
`42281883363` and `42291228680`, every shard exit 0. The step shards take the
largest of all four runs: `core-protected-install-step` stays 17.9 min /
4.5 GiB (14.78 / 17.46 min), `core-protected-install-step-visible` rises to
11.9 min / 4.6 GiB (9.73 / 11.88 min). Every other shard was checked again and
raised where these runs exceeded its record, none lowered:
`widgets-slice-loop-rest-three` 13.2 → 15.3, `widgets-slice-loop-requests`
13.6 → 14.0, `widgets-slice-loop-requests-two` 15.2 → 15.3,
`core-second-writer` 7.2 → 7.4, `core-multi-window` 8.4 → 8.9,
`core-geometry-policies` 14.3 → 14.6 (`pull-request`, inside 15 minutes),
`core-post-open-settle` 14.3 → 17.2 and `core-protected-fold` 9.3 → 12.4
(`pull-request`, inside 15 minutes) min. No margin broke, so nothing was
split; `core-paragraph-profile` peaked at 8.27 GiB again, inside 8.3. Locally,
at `83507a3b`, `make kani KANI_SHARD=core-protected-install-step` verified its
four harnesses (load 0.74 before, 3.34 after; a pass/fail run, not a figure).

| shard | run 42281883363 (exit / min / GiB) | run 42291228680 (exit / min / GiB) |
|---|---|---|
| `core-document-scale` | 0 / 8.43 / 2.67 | 0 / 8.52 / 2.67 |
| `core-geometry-policies` | 0 / 14.53 / 2.33 | 0 / 10.08 / 2.35 |
| `core-journal-and-write` | 0 / 9.28 / 2.54 | 0 / 10.75 / 2.54 |
| `core-journal-liveness` | 0 / 15.08 / 4.7 | 0 / 14.63 / 4.7 |
| `core-memory-policy` | 0 / 10.49 / 3.91 | 0 / 9.75 / 3.9 |
| `core-multi-window` | 0 / 8.82 / 2.53 | 0 / 7.72 / 2.53 |
| `core-paragraph-boundary` | 0 / 15.85 / 3.68 | 0 / 12.0 / 3.68 |
| `core-paragraph-profile` | 0 / 13.68 / 8.27 | 0 / 13.13 / 8.27 |
| `core-post-open-settle` | 0 / 17.2 / 1.73 | 0 / 16.13 / 1.74 |
| `core-profile-watch-reads` | 0 / 18.13 / 10.34 | 0 / 12.94 / 10.34 |
| `core-profile-watch-step` | 0 / 12.26 / 10.35 | 0 / 15.41 / 10.35 |
| `core-profile-watch-unsound` | 0 / 16.19 / 10.35 | 0 / 15.82 / 10.35 |
| `core-protected-fold` | 0 / 10.4 / 1.62 | 0 / 12.32 / 1.63 |
| `core-protected-fold-mapping` | 0 / 10.24 / 1.63 | 0 / 10.18 / 1.63 |
| `core-protected-fold-shape` | 0 / 20.58 / 1.63 | 0 / 22.41 / 1.62 |
| `core-protected-install` | 0 / 7.43 / 7.94 | 0 / 8.41 / 7.94 |
| `core-protected-install-step` | 0 / 14.78 / 4.22 | 0 / 17.46 / 4.02 |
| `core-protected-install-step-visible` | 0 / 9.73 / 4.51 | 0 / 11.88 / 4.54 |
| `core-protected-view` | 0 / 2.36 / 3.37 | 0 / 2.27 / 3.37 |
| `core-protected-view-navigation` | 0 / 2.46 / 1.63 | 0 / 2.56 / 1.63 |
| `core-second-writer` | 0 / 6.96 / 2.65 | 0 / 7.39 / 2.63 |
| `core-shell-geometry` | 0 / 10.22 / 2.56 | 0 / 10.63 / 2.56 |
| `widgets-geometry` | 0 / 7.37 / 1.63 | 0 / 7.02 / 1.63 |
| `widgets-slice-loop-pairs` | 0 / 13.27 / 1.93 | 0 / 12.08 / 1.93 |
| `widgets-slice-loop-requests` | 0 / 11.11 / 1.63 | 0 / 13.95 / 1.63 |
| `widgets-slice-loop-requests-two` | 0 / 15.11 / 1.63 | 0 / 15.21 / 1.63 |
| `widgets-slice-loop-rest` | 0 / 7.02 / 1.63 | 0 / 9.79 / 1.63 |
| `widgets-slice-loop-rest-three` | 0 / 15.21 / 1.62 | 0 / 14.13 / 1.63 |
| `widgets-slice-loop-unbounded` | 0 / 13.32 / 1.63 | 0 / 10.4 / 1.63 |

### List budget B5, `rows_within` (`drill-down-palette-categories`, 2026-11-07)

`core-list-budget` gained three harnesses for `model::list_budget::rows_within`,
the equal-charge prefix the palette's category view sizes its ranking with:
`rows_within_a_zero_charge_bounds_nothing` (every `u64` limit),
`rows_within_agrees_with_the_budget` (every limit and charge, results of at most
four rows, equal to the `charge`-byte offers a `RetainedBudget` retains) and
`rows_within_is_the_largest_fitting_prefix` (the closed form
`r * charge <= limit < (r + 1) * charge`, checked arithmetic). **Bound reduced,
recorded here and in the harness:** the closed form with a symbolic 64-bit
charge did not finish, over every `u64` (CBMC killed after 16 minutes), under
`limit < 2^32, charge < 2^16` (12 minutes), nor as the bare equality with
`limit / charge` (15 minutes); it is checked for **every `u64` limit at seven
concrete charges** (1, 2, 3, 36, 4,096, 2^32 + 1, `u64::MAX`), 1.87 s. The
property it weakens is the closed form for a symbolic charge; the agreement
harness keeps a symbolic charge, and the unit and property tests cover random
pairs. The concrete-charge run found an overflow in the harness's own
`rows + 1` at charge 1 and `limit = u64::MAX` (not in `rows_within`), fixed with
a checked add. Nine harnesses, 0.16 min locally with the build cached.
**Measured in CI (archive, 2026-11-07):** PR #89's pull-request run
`42372071326` took 1.83 min and 1.63 GiB for the nine harnesses (per-harness
verification 0.02–1.93 s, `rows_within_is_the_largest_fitting_prefix` the
widest), inside the 2.8 min / 1.7 GiB record, which stands (raise, never
lower); the shard owes no dispatch.

### List budget G1, R1, R2 (`lighten-notes-browser-rows`, 2026-11-14)

`core-list-budget` gained three harnesses for the pure planning behind the
notes browser's and palette's sliced row retirement and staged first publish:
`growth_reaches_every_row_in_at_most_eight_steps` (G1, every `u32` length:
`next_growth` from `staged_first_rows` grows strictly, stays within the length,
reaches it in at most eight steps), `the_unheld_ranges_keep_every_held_row`
(R1, the allocation-free core `for_each_unheld_range` over every `u32` length
and zero to two strictly ascending held rows; the first version over
`unheld_ranges` ran CBMC out of a 14 GiB cap on the standard library's sort and
a growing `Vec`, so the filter, sort and dedup are covered by property tests
instead) and `a_retirement_unit_removes_at_most_its_rows` (R2). Twelve
harnesses, 16 s and 1.5 GiB locally (R1 4.7 s); the shard's CI record is
re-measured by the PR run. **Proof strength** (both arms, `model/list_budget.rs`):
51 mutants, 47 caught. Tests only: seven `unheld_ranges` mutants no harness
reaches by design, and four `next_growth` mutants the Kani arm classifies as
vacuity (G1's cover became unreachable). **Survivors, triaged equivalent:**
four `<` to `<=` mutants at boundaries where both branches give the same value
(`unheld_ranges`' filter at a held position equal to the length, which the core
turns into the whole-list range anyway; `staged_first_rows` at
`LIST_FIRST_ROWS`; `next_growth` at a step reaching `LIST_GROWTH_BAND_ROWS` and
at a capped value equal to the length). No assertion or harness added.

### List budget and geometry policy shard re-split (`bound-lists-by-budget-not-count`, 2026-11-07)

`core-list-budget` (the list-budget admission and turn-continuation harnesses,
gated `pull-request`) has its two CI runs, both pull-request runs of PR #87:
`42322273437` (2.76 min, 1.63 GiB) and `42331071390` (2.53 min, 1.63 GiB). The
record keeps the larger, 2.8 min / 1.7 GiB rounded up, and no longer owes a
dispatch.

The same run `42331071390` took **16.57 minutes** for `core-geometry-policies`
(recorded 14.6, pull-request margin 15), with harnesses unchanged since the
record. Its earlier runs on the same 37 harnesses:

| run | event | shard min | peak GiB |
|---|---|---|---|
| `42331071390` | pull_request | 16.57 | 2.33 |
| `42322273437` | pull_request | 11.42 | 2.35 |
| `42299562304` | push | 14.17 | 2.36 |
| `42296940734` | pull_request | 9.21 | 2.34 |
| `42291228680` | workflow_dispatch | 10.08 | 2.35 |
| `42282249377` | pull_request | 14.12 | 2.33 |
| `42281883363` | workflow_dispatch | 14.53 | 2.33 |
| `42172535348` | workflow_dispatch | 14.23 | 2.31 |
| `42172264843` | push | 14.53 | 2.33 |
| `42169248534` | workflow_dispatch | 13.42 | 2.35 |
| `41995267728` | pull_request | 15.87 | 2.32 |

**Decision: re-split, keep the pull-request gate.** The spread (9.21–16.57)
is the runner's ordinary variance, and 15.87 had already happened once, so a
second run could not show 16.57 to be a one-off: the record takes the larger
figure, which breaks the margin. Gating the shard `scheduled` would leave the
required check `Kani Proof Harnesses (core-geometry-policies)` (ruleset
`23911547`) unreported on pull requests, and would stop proving the shell,
sidebar, preview and minimap policies before merge, so the shard was split
(design D3: split first). The name and 33 harnesses stay in
`core-geometry-policies`; the three widest minimap fits
(`min_height_expansion_never_panics_inside_its_band`,
`min_height_expansion_reaches_the_minimum_on_small_whole_pixels`,
`native_slider_stays_in_the_source_map_on_whole_pixels`, 9.1 of the 12.8 CBMC
minutes in the slowest run) plus the fast
`min_height_expansion_panics_on_an_inverted_band` form `core-minimap-fit`,
also gated `pull-request`.

The split figures are derived from runner data, not a developer machine: each
part's `Verification Time:` lines in the two slowest runs, plus that run's
whole non-verification time (build and CBMC start-up, 3.81 and 3.54 min),
counted in full for each part because each job builds on its own.

| shard | from `42331071390` | from `41995267728` | recorded |
|---|---|---|---|
| `core-geometry-policies` | 7.50 min | 7.04 min | 7.5 min, 2.4 GiB |
| `core-minimap-fit` | 12.88 min | 12.37 min | 12.9 min, 2.4 GiB |

Peak memory is the unsplit shard's (2.36 GiB at most), which bounds each part.
`core-minimap-fit` is not a required check; adding it to ruleset `23911547` is
the maintainer's decision. A dispatched `kani.yml` run on the split form
replaces these derived figures with measured ones, raising either if exceeded
(deferral inventory).

**Measured on the split form (2026-11-07, archive of
`bound-notes-browser-by-budget`).** Two CI runs ran both shards on the split
form, read from each job's `Kani shard …` summary line:

| shard | `42333476867` (push, `e4ec2624`) | `42352722531` (PR #88) | recorded |
|---|---|---|---|
| `core-geometry-policies` | 6.63 min, 2.32 GiB (job 7m47s) | 5.70 min, 2.38 GiB (job 6m53s) | 7.5 min, 2.4 GiB (unchanged) |
| `core-minimap-fit` | 8.46 min, 2.17 GiB (job 9m54s) | 8.42 min, 2.17 GiB (job 9m46s) | 12.9 min, 2.4 GiB (unchanged) |

Both shards measured inside their derived figures, so the records keep them
(raise, never lower) and `measured_in` now names both runs as well. Decision:
the derived figures come from the slowest runner seen on these harnesses
(16.57 min unsplit), and two faster runs cannot show that runner will not
come back; lowering `core-minimap-fit` to 8.5 min would only hide the margin
the re-split bought. The deferral is discharged: the split form is measured.

**Required checks and the verification-runs rule (2026-11-14, maintainer
decision).** Ruleset `23911547` now requires five checks on `main`: the
`widgets-geometry`, `core-geometry-policies` and `core-minimap-fit` Kani shards,
and the `GTK Axioms` and `GTK Axioms (GNOME 50 floor)` jobs of `ci.yml` (both
were green on every recent run; the GNOME 50 job is the only check of the
version-qualified axioms on the source floor). The same day,
`.agents/rules/verification-runs.md` made the run policy permanent: a change
runs locally only the Kani shards whose harness inputs it edits (pull-request
shards otherwise left to CI, a scheduled shard once after the final code,
detached), proof strength only for new or changed harnesses, and timing
campaigns in four interleaved rounds on the affected cases.

**`core-minimap-fit` as a required check (2026-11-12, archive of
`retest-upstream-fixes-on-nightly`).** `core-minimap-fit` is now a required
check of ruleset `23911547`. PR #92's run `43144457562` showed its job at
16m39s, over the 15-minute pull-request margin if that margin were read on the
job. It is not: the margin, like the 16.57 min that forced the re-split, is the
shard's measured time (the `Kani shard …` summary line that `check` compares
against `ci_minutes`). Read from each job's summary line, its per-harness
`Verification Time:` lines and its step times:

| run | event | shard (measured) | CBMC verification | job | `Install system dependencies` |
|---|---|---|---|---|---|
| `42333476867` | push (`e4ec2624`) | 8.46 min, 2.17 GiB | 6.36 min | 9m54s | |
| `42352722531` | PR #88 | 8.42 min, 2.17 GiB | 6.36 min | 9m46s | |
| `43105455931` | PR #91 | 10.03 min, 2.19 GiB | 7.66 min | 11m22s | |
| `43144457562` | PR #92 | 10.93 min, 2.32 GiB | 8.23 min | 16m39s | 5m03s (38 s in the same run's `core-geometry-policies` job) |

**Decision: the record stands at 12.9 min / 2.4 GiB, and the shard is not
re-split.** Every measurement is inside the figure derived from the slowest
runner seen on these harnesses (12.88 min), so raise-never-lower changes
nothing, and 10.93 min leaves 4.07 min to the pull-request margin. PR #92's
extra five minutes were a slow `dnf` mirror in one job's dependency step,
outside the shard: a re-split would add a required check name to the ruleset
and a second container setup to every pull request without shortening that
step, which every half would still run. The per-harness times did rise
(the slowest harness 139 → 166 → 184 s across the four runs, on unchanged
harnesses), within the runner variance the re-split already records
(9.21–16.57 min for the unsplit shard); if a run measures the shard above
12.9 min, the figure is raised and, above 15 min, the shard is re-split then
(design D3), keeping the name `core-minimap-fit` on one half so the required
check keeps reporting. `MINIMAP_FIT_MEASURED_IN` in `scripts/kani-shards.py`
names both new runs.

### Minimap marker row binning (`bin-minimap-markers-per-row`, 2026-11-07)

`fit_marker_bounds`, `MarkerProjectionSpace` and their three harnesses
(`marker_fit_never_panics`, `marker_bounds_stay_in_content_for_finite_f64`,
`marker_min_height_fails_for_general_f64`) are **retired**: the minimap now
bins markers per strip pixel row with integer policy (`marker_row_groups`,
`mark_row_groups`, `marker_row_runs`, `expanded_run`, `push_expanded_run`),
proved by eleven `marker_rows_*` harnesses in a new shard,
`core-minimap-binning` (split off rather than added to
`core-geometry-policies`, whose pull-request margin it would break; gated
`scheduled` with derived figures, 12.0 min / 12.0 GiB, until a dispatched run
measures it). The proof-strength oracle names them and the five functions.

| Harness | Local seconds |
| --- | --- |
| `marker_rows_groups_partition_the_band_{one_row,two_rows,three_rows}` | 0.43, 0.85, 1.83 |
| `marker_rows_walk_is_sound_complete_and_bounded_{one_row,two_rows,three_rows}` | 1.50, 61.6, 108.19 |
| `marker_rows_runs_stay_in_the_band_at_the_minimum_height_{one_row,two_rows,three_rows}` | 1.84, 4.29, 142.19 |
| `marker_rows_expansion_stays_in_the_band_on_whole_pixels` | 28.47 |
| `marker_rows_merge_keeps_runs_disjoint_and_ordered` | 3.94 |

Shard runs (local, 2026-11-07, `make kani KANI_MEASURE`):
`core-minimap-binning` 6.31 min, peak 11.64 GiB; `core-geometry-policies`
2.33 min, 2.61 GiB (30 harnesses, the three retired ones gone);
`core-minimap-fit` 5.55 min, 2.29 GiB. The CI figures of the last two stand
(raise, never lower).

**Reduced bound (fit order step 3), recorded here and in the harness doc.**
The end-to-end harnesses prove bands of one to three rows: at four rows the
walker and the run builder exhausted the 14 GiB address-space cap in CBMC's
propositional reduction. `marker_rows_expansion_*` proves the run growth on
every whole-pixel band up to 2^20 with minimum heights up to 2^16, and
`marker_rows_merge_*` proves the merge of two runs on bands up to 16 rows.
Solver-cost findings on the way: a symbolic band start exhausted the cap at
one row (the grouping is translation-invariant; the harness fixes the start),
as did a symbolic `Vec` capacity (the policy sizes the group vector from the
table's length) and, at three rows, `i64` arithmetic in the run builder (now
`i32`, saturating).

### Replace All protocol and stream (`stream-replace-all`, 2026-11-17)

**Status: merged (PR #103, `main` `ea30711f`) and archived 2026-11-18
(`openspec/changes/archive/2026-11-18-stream-replace-all/`); runner budgets
measured.**
Two shards. Their budgets come from two dispatched `kani.yml` runs on
`86bbcdb4` (task 3.3b, 2026-11-18), the larger of the two, rounded up to
0.1:

| Shard | Run 44330495557 | Run 44338924357 | Record | Gate |
| --- | --- | --- | --- | --- |
| `core-replace-protocol` | 2.75 min, 1.70 GiB | 2.31 min, 1.70 GiB | 2.8 min, 1.7 GiB | `pull-request` (fits the 15-minute gate, design D11) |
| `core-replace-stream` | 3.79 min, 3.43 GiB | 4.71 min, 3.43 GiB | 4.8 min, 3.5 GiB | `scheduled` |

Per harness on the runner: `an_apply_run_keeps_every_target_recoverable`
18.5 / 17.0 s, `undo_writes_only_to_a_file_holding_the_replaced_bytes`
0.72 / 0.64 s, `shrink_removes_the_entry_before_the_body` 0.07 / 0.06 s;
`utf8_seams_do_not_depend_on_the_chunk_size` 120.0 / 156.3 s,
`the_byte_scan_matches_core_from_utf8` 5.7 / 7.2 s. Both runs measured
every shard; the eleven figures they exceeded were raised and none was
lowered (`STREAM_REPLACE_RAISED_IN`): peaks of `core-geometry-policies`
(2.6 GiB), `core-list-budget` (1.8), `core-minimap-fit` (2.5),
`core-post-open-settle` (2.0), `core-protected-fold-mapping` and
`core-protected-fold-shape` (1.8); minutes of `core-paragraph-profile`
(15.1), `core-profile-watch-reads` (19.5), `core-protected-view` (3.7) and
`core-shell-geometry` (11.2); and both figures of `core-protected-fold`
(12.9 min, 1.8 GiB). Every figure stays inside the margins
(`make check-kani-shards`). The measurement artifacts are in
`.claude/handoffs/stream-replace-all/kani-dispatch/`.

- `core-replace-protocol` (`replace/protocol/kani_proofs.rs`, 3 harnesses):
  the per-file apply protocol P0–P6 and the undo protocol U0–U3 of the
  I/O-free `replace/protocol.rs`, composed with an abstract durable write
  that assumes the write-protocol theorems (a failed write is `BeforeRename`
  and leaves the previous bytes). 3/3 verified locally on `23ef433a`
  (0.34 min, 1.59 GiB). Its first run found a counterexample: a cancelled
  file whose entry removal fails keeps its entry and body. The protocol was
  right (never an entry without its body, the target keeps its bytes), so
  the contract and the harness changed, and a cover pins that path. The
  final run on the final protocol inputs (stage 3, snapshot `fe8c3205`)
  verified 3/3 in 1.66 min at 1.66 GiB (per harness 13.1 s, 0.47 s,
  0.05 s), the local figure in the shard table until the dispatches. The
  mutation check that reorders cleanup so a body goes before its entry
  fails `an_apply_run_keeps_every_target_recoverable` at "a body is removed
  only after its entry" (task 3.2a, the change's `failing-first.log`).
  `make proof-strength` of `replace/protocol.rs`, Kani arm (on `fe8c3205`):
  16 mutants, 8 unviable, 3 killed, 5 survivors. Two were real gaps, the
  re-arm of an Undo in a later launch (design D6) dropped after an entry
  that restores nothing, or never taken; the unit test
  `undo_in_a_later_launch_rearms_the_manifest_for_this_launch` now kills
  both. Three are equivalent for safety: re-arming on every file or every
  entry (the guard `journal.armed` or `rearm_needed` forced) only repeats an
  idempotent manifest write, so no safety harness can tell them apart. The
  tests arm (on `ab547a86`: 16 mutants, 8 unviable, 5 caught) missed the same
  three. They are not left standing: the protocol's own unit tests
  `a_run_prepares_and_arms_the_journal_once` and
  `a_later_launch_undo_rearms_the_manifest_once` count the arm and re-arm
  actions (one per run, one per later-launch Undo, none otherwise), and each
  of the three, applied by hand, fails one of them (stage 3 continuation,
  2026-11-18; `.claude/handoffs/stream-replace-all/stage3-protocol-mutant-*.log`).
- `core-replace-stream` (`replace/stream/utf8/kani_proofs.rs`, 2 harnesses):
  the stream's UTF-8 seams (8 arbitrary bytes, chunks 1–4) and the
  `cfg(kani)` byte scan against `core::str::from_utf8` (4 bytes).
  `make proof-strength` of `replace/stream/utf8.rs` (2026-11-18): 36 mutants
  in each arm, none unviable. The Kani arm (on `ab547a86`) kills 35; its one
  survivor is `validate_utf8` → `Ok(())` in the `cfg(not(kani))` `simdutf8`
  path, which Kani never compiles, and the tests arm kills it
  (`the_byte_scan_matches_simdutf8`). The tests arm (on `de4b8e8c`) kills 35;
  its one miss is the same mutation of the `cfg(kani)` wrapper, which the
  tests never compile, and the Kani arm kills it. Every mutant is killed by
  one arm, which is the split the design expected.

**Reduced bound (fit order step 3), recorded here and in the harness doc.**
The engine's line logic is not Kani-proved. Every harness form that ran the
engine was stopped in CBMC's symbolic execution while still growing: the
four-byte forms past the 12 GiB runner margin, and a concrete-shape ladder
down to one run over 2 symbolic bytes with one fixed edit and no sinks past
8 GiB (8.47 GiB at 3.4 min). The probes are tabulated in the change's design
D11, "Kani memory". Only the four-byte forms
were measured past the margin. That the ladder and the no-sink run (stopped
just past 8 GiB, at 8.0–8.5 GiB) would not fit is an extrapolation from their growth. Step 2
of the fit order (another solver) did not apply, because every probe was
still in symbolic execution. The trace is dominated by slice-index and
`copy_from_slice` failure paths and `memcmp`: 18,630 inlined slice-index
failure paths for a 2-byte source. That is consistent with nested loop
unrolling at the ladder's `unwind(6)`, about twice what a 2-byte source
needs, and no probe lowered the unwind bound to the domain's need. The cost
is the engine under CBMC, not the harness's sinks or comparisons.

The line logic's split independence is instead checked exhaustively over
two bounded domains by a unit test: every source of at most 4 characters
over `a`, `b`, `\r`, `\n`, `é` with every edit set of at most two edits
over small tables (a recorded line `aé` among them, so a seam cuts a
character inside a targeted line), and every source of at most 3 symbols
over those plus the bytes `0x80`, `0xC3`, `0xFF` with every single edit,
where a source that is not UTF-8 must never be replaced. Both run every
chunk size and two output limits, and a coverage guard fails if a case the
retired harness covered is never reached. It takes 17.6 s in a debug build.
A property test samples larger inputs against the reference builder.

What this weakens:
- the property holds for the enumerated domain and is sampled beyond it,
  not proved for every byte value;
- "an invalid source is never replaced at any chunk size" was a property of
  the retired whole-engine harness over arbitrary bytes. It is now the
  carry's proof composed with the engine by reading the code, plus the unit
  test's bounded invalid-byte domain (a mutant that skips the carry's final
  check fails it).

The seam harness's whole-source verdict over 8 bytes is the byte scan's,
whose equality with `core::str::from_utf8` is proved only up to 4 bytes. The
carry's own calls stay within 4 bytes there.

**What `apply-verification-altitude-redesigns` and
`verify-shell-conformance-against-proven-cores` build on once this merges.**
Both wait for it because of `durable_write` overlap; the facts are:

- `services/durable_write.rs`, `services/filesystem/write_protocol.rs` and
  their Kani shards are **unchanged** by this branch (`git diff` against
  `main` is empty for both; the change's design D3 forbids touching them).
  The durable-rename classification of #105 (`RenameClass`) reached the
  branch through its merges, and Replace All consumes it only through
  `DurableWriteError`.
- New boundary surface they must carry along:
  - `filesystem/write.rs`: `atomic_replace_workspace_file_stream(path,
    label, producer)`, the streaming counterpart of
    `atomic_replace_workspace_file` (resolved target identity, then the
    target's own leftover sweep); Replace All's pass B and Undo call it with
    `WriteLabel::REPLACE`, and pass A writes bodies with
    `atomic_replace_stream(…, WriteLabel::REPLACE_UNDO_BODY)`.
  - `filesystem/types.rs`: the new label `REPLACE_UNDO_BODY`
    (`"replace-undo-body"`); `WriteLabel::KNOWN` grows from 10 to 11, and the
    temp-name and leftover tests list it. Group 4 of
    `apply-verification-altitude-redesigns` (entry points taking
    `WriteLabel`) gains these call sites.
  - `filesystem/leftovers.rs`: `is_journal_owned_leftover`, keyed on the
    manifest's recorded `(pid, launch_nonce)` pair and that pair differing
    from the current launch's, plus a bounded per-parent sweep used by
    recovery, undo and discard (design D9).
  - `services/kill_point.rs`: four `KillWindow`s
    (`replace-body-before-entry`, `replace-entry-before-target-rename`,
    `replace-target-renamed-before-finish`,
    `replace-undo-before-target-rename`) and the occurrence ordinal of
    `LUSHTEXT_KILL_AT` (`name@label#n`).
  - `services/search_backup.rs`: stream entries plus raw bodies under
    `replace-backup-journal/bodies/`, shrink-only journal paths, and a
    manifest carrying `pid` and `launch_nonce`.
  - `services/content_search/replace/protocol.rs`: the I/O-free
    `ReplaceFileProtocol` / `ReplaceUndoProtocol` in the `step(outcome) ->
    action` style; a conformance lane that drives shells against proven
    cores should treat them as one more proven core and their shells
    (`replace/apply.rs`, `replace/undo.rs`) as one more shell.
- **Group 1 of `apply-verification-altitude-redesigns` (2026-11-18)** gives
  the conformance change its single tap site. `services/protocol_drive.rs`
  holds the `Protocol` trait (`Action`, `Outcome`, `End`, `end`, `advance`)
  and the one loop `drive`, outside both Kani oracle modules, which stay
  byte-identical. Six shells run through it: `atomic_write_stream_with_metadata`,
  `run_rename_protocol` and `move_durable` (`durable_write.rs`, over
  `WriteProtocol`, `RenameProtocol`, `MoveProtocol`), the Replace All apply
  and undo shells (`replace/apply.rs`, `replace/undo.rs`, over
  `ReplaceFileProtocol` and `ReplaceUndoProtocol`), and the journal shrink
  (`search_backup.rs`, a private `ShrinkRun` over `shrink_step`). Every action
  and outcome of every shell passes the one `execute(action)` call in
  `drive`, so a tap there observes each run and can inject a crash before or
  after an action; typed fault injection (a faithful `Fail` with its
  `last_error`) stays with the conformance change, because only a shell's
  `execute` arm builds it. A nested durable write (a move's `Copy`) is a
  nested `drive` on the same thread. No fallback was needed: the Replace
  apply closure kept its arms. The group also fixed a pre-existing shrink
  defect its characterization test found: the orphan-body cleanup removed a
  body whose entry the shrink had failed to remove, leaving that entry
  referencing a missing body; the shrink now keeps it. The stage-4 review
  closed the rest of that defect class: an unlisted entry the bounded or
  failed entry scan never reached kept its entry while the cleanup deleted
  its body, so the orphan-body cleanup now removes a body only when its entry
  file is confirmed missing (design, "Review (stage 4, 2026-11-18)").

### Phase 6 — Shell conformance against the proven cores (`verify-shell-conformance-against-proven-cores`, 2026-11-26)

**Posture (2026-11-26, implementation complete, awaiting `kani.yml` dispatch).**
Both halves (write shell and draft service, plus the journal `Fault` domain
widening to `None | BeforeEffect | AfterEffect`), Kani re-runs, and final
`make proof-strength` runs are complete on the post-Onda-2 layout
(`crates/lushtext-services/` and `crates/lushtext-core/`); the two scheduled
`kani.yml` dispatches run on GitHub after push.

- **Shared environment models (D1).** The Kani environments moved out of the
  harness files into
  `crates/lushtext-services/src/filesystem/write_protocol/disk_model.rs`
  (`Disk`, `MoveDisk`, `RenameNamespace`) and
  `crates/lushtext-services/src/draft_service/journal_model.rs` (the journal
  model, with its in-model choices behind a `Choices` trait; `KaniChoices` is
  exactly the former `kani::any()` / `kani::assume`). Both modules are
  verification code: excluded from the mutation scope, listed in
  `NOT_ORACLE_MODULES`, and compiled only under `cfg(kani)`, `cfg(test)`, and
  (the disk model) `test-utils`.
- **The conformance tap (D3).**
  `crates/lushtext-services/src/filesystem/backend_tap.rs` (with `active.rs`)
  is a per-invocation, thread-local seam with two sites: the action site in
  `protocol_drive::drive` (every action and fed-back outcome of the six
  shells, with nested runs, before-action hooks, and crashes by
  `resume_unwind`) and the call site in `sys.rs` (every fallible backend
  primitive; a test pins the list). The six durable-write hooks are now
  one-entry plans; their setters kept their names and semantics. Outside
  `test` and `test-utils` every entry point is an inline no-op.
- **Write-shell conformance (D4).**
  `crates/lushtext-services/src/conformance/write_shell.rs` runs a real
  durable-write primitive under the tap and replays the trace through the cores
  and the shared disk model, checking after every action the fed outcome
  against the calls' results, the pinned per-action call table, the destination
  against `visible()`, the temp against `linked`, temp mode non-widening, and
  stray entries; after a crash, the live crash view and that every leftover is a
  temp a later launch sweeps. The deterministic enumeration covers 322 cases
  (8 primitives × 2 destination states × every action's calls × Fail /
  AlreadyExists / CrossDevice, crash before and after every action, a failed
  temp removal on every failure path, 1..8 taken temp names) in about 0.05 s;
  `crates/lushtext-core/tests/properties/shell_conformance_write.rs` adds modes,
  payload sizes, and two injections per run (`0.06 s` measured vs 10 s D12
  budget). **Findings: none.** The enumeration was shown to fail on a scratch,
  never-committed shell mutant (`RemoveTemp` removing nothing fails on case 1).
- **Draft-service lockstep conformance & `Fault` widening (D5, D6, D7).**
  `crates/lushtext-services/src/conformance/draft_service.rs` drives a
  single-window session lockstep against `Journal<SingleWindowScope, 3, 1, 1>`
  over `INITIAL_LAYOUT_BITS = 8` previous-session layouts, projecting real disk
  manifest entries (including `UNPROVEN_BACKING_MTIME_SECS`), bodies, explicit
  whole-second file mtimes, set-aside `preserved` bitsets (`keep_copy`/`move_in`
  only, never local-history snapshots), authority, unknown-file failure, and
  `parse_durable_temp_name` leftover counts. `journal_model.rs` replaced
  `fault: bool` with `Fault { None, BeforeEffect, AfterEffect }`, adding
  unconfirmed manifest/body/set-aside tracking and crash keep/revert flags;
  `conformance/draft_service.rs` exercises `FaultDomain::Full` (`BeforeEffect`,
  `AfterEffect` via `SyncDir` on manifest/body/`set-aside`, and `At(k)`).
  `crates/lushtext-core/tests/properties/shell_conformance_drafts.rs` runs 64
  enabled-indexed scripts up to 16 ops (`PROPTEST_DEEP_CASES=512` runs up to
  32 ops) with `max_shrink_iters = 256` and `max_shrink_time = 45_000` ms.
  - **Reach & mutant calibration (D2).** `draft_conformance_strategy_reaches_every_journal_stage`
    (64 fixed-seed cases over the model, `0.00 s` vs 2 s D12 budget) reached
    `total_steps = 676` (`startup = 103`, `write_body = 17`, `commit = 10`,
    `deletion_step = 94`, `restore_apply = 63`, `exec_cleanup = 21`,
    `crash = 38`), asserting floors `startup >= 64`, `write_body >= 12`,
    `commit >= 6`, `deletion_step >= 50`, `restore_apply >= 35`,
    `exec_cleanup >= 10`. On scratch, never-committed mutants,
    `preserve_stale_draft_body` skipping `set_aside::keep_copy` was caught at
    case 2 (`0.151 s`) and `remove_manifest_entry` leaving the entry on disk at
    case 14 (`0.241 s`); shrink persistence round-tripped inside 0.241 s.
  - **D12 property budgets (2026-11-26, `heavy.sh`).** Under `/proc/loadavg`
    `0.43 -> 0.88`: `make test-prop` finished in `12.686 s` (individual test
    run times: `write_shell` `0.06 s` vs 10 s, `drafts` `0.10 s` vs 30 s,
    `reach` `0.00 s` vs 2 s); `make test-prop-deep PROPTEST_DEEP_CASES=512` (up
    to 32 ops) finished in `7.942 s`.
  - **Named domain restrictions.**
    1. *Joint revert of unconfirmed manifest commits:* in `journal_model.rs`,
       `manifest_unconfirmed` holds one bit for `manifest.json` with a single
       `confirmed_entry` rollback snapshot, so several consecutive unconfirmed
       manifest writes revert together to the last confirmed snapshot on crash
       rather than independently (stated in `kani_proofs.rs`).
    2. *`Oversized` restore skipping:* generated conformance scripts write tiny
       payloads (`<= 16` bytes), so `RestoreEnding::Oversized` is outside the
       property target and covered by `draft_service` unit tests.
    3. *In-process crash keep branch:* in-process conformance drivers cannot
       simulate disk rollback on crash (`ScriptChoices` takes the kept branch;
       crash-revert combinations are covered by Kani).
    4. *`L1` liveness bound:* `LIVENESS_STEPS = 7` and `a_dirty_editor_may_need_seven_steps`
       (`k - 1 = 6`) both remain valid under widened `Fault`; no D6 fallback
       exclusion was needed.
- **Findings (all shell/coordination/model-fidelity, 0 core defects):**
  1. **Shell/D6 (expected by design):** `set_aside::place` counted a copy whose
     directory sync failed (`AfterRename`) as kept, so a stale body could be
     unlinked durably and the copy lost on crash. Fixed failing-first (`AfterRename`
     on a copy returns `Err`; retries with same bytes sync the directory first);
     Kani exhibit `an_unconfirmed_set_aside_copy_loses_accepted_work`
     (`#[kani::should_panic]`, `5.46 s`, `S1`) pins the retired rule under
     `BrokenSetAsideCopyScope`.
  2. **Shell/service:** `recovery_metadata::preserve_original` quarantined live
     `manifest.json` on transient `RecoveryProblem::Unreadable` I/O errors,
     wiping the manifest during `execute_orphan_cleanup` and emptying it in
     `run_manifest_command`. Fixed failing-first
     (`unreadable_existing_metadata_file_is_preserved_in_place_without_quarantine`)
     to return `RecoveryPreservation::PreservedInPlace`.
  3. **Shell/service:** `draft_service::register_draft_entries` ignored
     `!current.replacement_allowed()` on its initial `load_manifest_recovering`
     before `PreserveThenWrite` (`set_aside::keep_copy`). Fixed failing-first
     (`registration_does_not_skip_preservation_when_initial_manifest_read_fails`).
  4. **Shell/service:** `draft_service::run_manifest_command` fell through to
     `Additive` fallback even when `inventory.completeness == Complete` and
     `save_manifest_locked` failed (`SyncDir` / `AfterEffect`), retrying a second
     write and returning `Ok(Additive)` with a `RegisteredDraft` token. Fixed
     failing-first
     (`registration_does_not_retry_as_additive_when_complete_manifest_save_fails`).
  5. **Shell/UI (`S1`/`S3`):** When `Startup` fails reconciliation (`!trusted`),
     leaving an unattributable file-backed body on disk without a manifest
     entry, `Open` followed by `Save`/`Discard` called
     `LushtextWindow::delete_draft_by_id`, which emitted `DeleteBody`
     (`delete_draft_file`) because `BodyFacts::from_window_view(false, false)`
     reported `BodyOwner::Nothing`, silently destroying the unattributable
     recovery body. Fixed failing-first in `ui/window/drafts/journal.rs`
     (`test_delete_draft_by_id_preserves_unattributable_file_backed_body_when_unregistered`
     in widget tests) and `journal_model.rs` (`Action::Save | Action::Discard`).
  6. **Shell/service (`S1`):** `draft_service::register_draft_entries`
     (`run_manifest_command` `InsertOnly`) skipped unattributable bodies not
     yet in `persisted`, then inserted the new entry into `candidate` before
     `recoverable_draft_inventory_with_candidate`, preventing `set_aside::move_in`
     and letting `WriteBody` overwrite the pre-existing unattributable body.
     Fixed failing-first
     (`registration_sets_aside_existing_unattributable_file_backed_body_before_writing`).
  7. **Shell/service (`S1`):** `recoverable_draft_inventory_with_candidate`
     logged a warning without incrementing `ambiguous_bodies` when
     `set_aside::keep_copy` failed for a session-attributed `UNPROVEN_BACKING_MTIME_SECS`
     entry, allowing `Complete`/`Trusted` commits without a preserved copy.
     Fixed failing-first
     (`update_manifest_is_not_complete_when_attributed_body_set_aside_copy_fails`).
  8. **Shell/UI (`S4`/`S1`):** Found by `PROPTEST_DEEP_CASES=512` (32-op scripts):
     when `execute_orphan_cleanup` fails its manifest write (`SyncDir`
     `AfterEffect`), missing-body entries can already be removed from disk
     while the window kept its stale manifest copy and `TRUSTED` authority,
     letting the next `WriteBody` write without `RegisterFirst`. Fixed
     failing-first in `journal_model.rs` (`exec_cleanup` revokes trust),
     `ui/window/drafts/policy.rs` (`orphan_cleanup_manifest_write_failure_revokes_authority`),
     and `ui/window/drafts/cleanup_journal.rs`, with lockstep regression test
     `exec_cleanup_after_effect_revokes_trust_and_forces_reregistration`.
- **Proof strength on final code (task 9.3, `heavy.sh --envelope 16G`).**
  - `crates/lushtext-services/src/filesystem/write_protocol.rs`: `34` mutants,
    floor `51`, `6 / 6` unviable, `28` killed by both arms (`0` Kani-only, `0`
    tests-only, `28` either, `0` Kani survivors, `0` vacuity, `0` timeouts;
    wall `16m01s`). Conformance tests now kill the 10 former Kani-only mutants
    in the tests arm too.
  - `crates/lushtext-services/src/draft_service/journal_core.rs` (sharded `0/2`
    and `1/2`): `51` mutants, floor `51`, `18 / 18` unviable, `1` Kani-only,
    `32` both, `33` either, `0` Kani survivors, `0` vacuity, `0` timeouts
    (wall `25m46s` + `9m15s`). Identical kill strength to `71fc2e3a`; shared
    environment models weakened neither proof.
- **Replace survivors (D8).** Mutants 649, 689, and 691 of
  `replace/apply.rs::process_file` have tests through the tap's before-action
  hook at `ReplaceFile`/`WriteBody`
  (`a_same_size_change_before_the_body_write_is_caught_by_pass_a`,
  `a_cancel_before_a_body_write_that_fails_early_cancels_the_run`).
- **Kani on final code (`heavy.sh --envelope 16G`, task 9.1) and two `kani.yml`
  CI dispatches (task 9.4).** All harnesses verified with 0 failures and all
  `kani::cover!` satisfied (except
  `skipping_the_temp_sync_tears_the_destination`'s expected `0 of 1`). In the
  initial dispatch on `af0368da` (`45863627881`), 33/34 shards passed while the
  combined two-harness `core-journal-liveness` job hit the 30-minute cap
  (`30m05s`), so commit `43f228fc` split `core-journal-liveness` into two
  1-harness scheduled shards (`core-journal-liveness` and
  `core-journal-liveness-bound`, keeping `LIVENESS_STEPS = 7`). Two sequential
  `kani.yml` dispatches on `43f228fc` (`45870574779` and `45876967219`) both
  passed `36/36` jobs, and `scripts/kani-shards.py` records the max of the two
  (`SHELL_CONFORMANCE_MEASURED_IN`, zero `PENDING DISPATCH` remaining):
  - `core-journal-and-write` (`15/15`): local `10m25s` (`7272 MiB`); CI runs
    `17.63m / 4.51 GiB` (`45870574779`) and `21.85m / 4.51 GiB` (`45876967219`)
    -> recorded **`21.9m / 4.6 GiB`**. `journal_invariants_hold_under_crashes`
    rose locally from `309.72 s` to **`589.41 s`** (CI max `1151.47 s`, due to
    widened `Fault`, unconfirmed bits, `Crash` keep/revert flags, and
    `reconcile_unregistered_bodies`), new `should_panic` exhibit
    `an_unconfirmed_set_aside_copy_loses_accepted_work` `5.46 s` (CI `12.54 s`).
  - `core-journal-liveness` (`1/1`: `a_dirty_editor_becomes_clean_without_faults`,
    `LIVENESS_STEPS = 7`): local `486.39 s` (+66.3% over `292.41 s`); CI runs
    `14.49m / 7.37 GiB` and `15.78m / 7.37 GiB` -> recorded **`15.8m / 7.4 GiB`**
    (CI max `858.79 s`).
  - `core-journal-liveness-bound` (`1/1`: `a_dirty_editor_may_need_seven_steps`,
    `LIVENESS_STEPS = 7`): local `423.44 s` (+61.5% over `262.12 s`); CI runs
    `11.28m / 6.72 GiB` and `12.91m / 6.73 GiB` -> recorded **`13.0m / 6.8 GiB`**
    (CI max `705.72 s`). Combined pair pre-split ran `15m14s` (`8934 MiB`) locally.
  - `core-second-writer` (`1` service + `6` model harnesses): local `3m39s`
    (`4823 MiB`); `a_second_writer_breaks_the_journal_invariants` `198.52 s` (CI
    max `352.42 s`); CI runs `7.19m / 4.18 GiB` and `7.51m / 4.18 GiB` ->
    recorded **`7.6m / 4.2 GiB`**.
  - `core-multi-window` (`1/1`): local `5m54s` (`6835 MiB`);
    `journal_invariants_hold_across_two_windows` `350.71 s` (+34.8% over
    `260.12 s`, CI max `674.52 s`); CI runs `12.74m / 3.90 GiB` and
    `11.89m / 3.90 GiB` -> recorded **`12.8m / 3.9 GiB`**.

### Phase 7 — Expanded Kani coverage, multi-window claim/cleanup unification, Miri UB lane, and Replace All / Local History conformance (2026-11-30)

Phase A delivered three coordinated OpenSpec changes alongside the Phase B evaluation record:

1. **Kani coverage & multi-window claim/cleanup unification (`expand-kani-coverage-and-multi-window-admission`):**
   - Added `held_input/kani_proofs.rs` (5 harnesses, `core-held-input`), extracted `Arc`-free `single_flight/core.rs` + `kani_proofs.rs` (2 harnesses, `core-single-flight`, keeping `check-arc-safety` `arc_in_policy_or_kani=0`), added `gtk-lush-settle/src/kani_proofs.rs` (2 harnesses) + `gtk-lush-viewport/src/kani_proofs.rs` (4 harnesses) into `gtk-lush-primitives`, and moved draft-id claim resolution (`DraftClaimOwner` / `resolve_draft_claim`) and orphan-cleanup ownership (`CleanupOwnerState` / `resolve_cleanup_owner`) into `journal_core.rs` consumed by both `journal_model.rs` and `ui/window/drafts/admission.rs` (lazy short-circuit on `has_editor_for_draft_id`, preserving `Timing: none`).
   - **`proof-strength --tier ci` triage across the 4 new oracle modules (`0` Kani survivors):**
     `single_flight/core.rs` (`0` survivors), `gtk-lush/settle/src/lib.rs` (`0` survivors), `document/held_input.rs` (`9deedc85`, 8 initial survivors killed by asserting `HELD_TEXT_CAP_BYTES == 4096`, `char_count()`, `take()`, `RefuseNotice::should_notify()`, and the full `removal_disposition` truth table: `45 Both / 46 Either / 0 survivors`), and `gtk-lush/viewport/src/lib.rs` (`9deedc85`, `31 Both / 31 Either / 0 survivors` with the two strictly equivalent mutants `RestPause::finish -> ()` and `rests_at_lower` `|| -> &&` needed against Kani `inf - inf` `--nan-check` documented in `.cargo/mutants.toml`).
   - **Dual `kani.yml` CI dispatches (`46542730544` & `46542736615`, all `41/41` jobs passed):**
     updated `scripts/kani-shards.py` (`39` shards, `219` harnesses, `507.0` total CI runner-min, zero `PENDING DISPATCH`):
     `core-held-input` `1.7m / 1.0 GiB` (`1.56 / 1.61m`),
     `core-single-flight` `2.1m / 1.0 GiB` (`1.33 / 2.05m`),
     `gtk-lush-primitives` `1.8m / 1.7 GiB` (`1.54 / 1.75m`),
     `core-journal-and-write` `23.8m / 4.6 GiB` (`23.76 / 17.46m`),
     `core-multi-window` `13.3m / 4.4 GiB` (`13.29 / 11.05m`),
     `core-replace-protocol` `1.82 / 1.39m` at `0.95 GiB` (within recorded `2.8m / 1.7 GiB`); older shards whose runs rose (`widgets-slice-loop-rest-three` `17.6m`, `-requests-two` `23.0m`, `-pairs` `25.0m`, `-pairs-two` `9.3m`, `core-journal-liveness` `17.7m / 7.5 GiB`, `core-second-writer` `8.7m`, `core-post-open-settle` `17.6m`, `core-paragraph-profile` `8.9 GiB`, `core-shell-geometry` `15.3m / 3.8 GiB`) were raised, never lowered.

2. **Surgical Miri UB lane (`add-surgical-miri-ub-lane`):**
   - Pinned `miri_toolchain = "nightly-2026-08-21"` in `scripts/tooling-pins.toml`; added `scripts/run-miri.sh` (`--scope all|simd|model|services`, `--borrows stacked|tree|both`, clears `RUSTC_WRAPPER`, `12G` memory cap via `heavy.sh --envelope 12G`); wired `invowk cmd formal miri`, `invowk cmd formal eval`, `invowk cmd check miri-lane`, and `.github/workflows/miri.yml`.
   - Verified `health_avx2.rs` `miri_executes_avx2_kernel_without_skipping` fails without `+avx2,+popcnt`, catches a temporary 1-byte `BLOCK_READ` OOB mutant (that passes `--release` silently) at line 119, and passes `--scope all --borrows both` (`simd` 3, `model` 319, `services` 96 under both Stacked and Tree Borrows; `1119 MiB` envelope peak).

3. **Shell conformance extension (`extend-shell-conformance-replace-and-history`):**
   - Extracted shared `replace/protocol/env_model.rs` (3 Kani harnesses verified at exact `14`/`10`/`4` bounds) and implemented `conformance/replace_shell.rs` + `shell_conformance_replace.rs` (`1.01 s` at 512 cases) and `conformance/local_history.rs` + `local_history_service/caps.rs` + `shell_conformance_local_history.rs` (`1.38 s` at 512 cases; default 64-case `shell_conformance_*` suite `0.14 s`).
   - Discovered and fixed failing-first **four real shell defects** in `local_history_service.rs`: (a) `trim_document_to_retention` deleting `.txt` bodies before `save_document_index` persisted `index.json`; (b) `capture_snapshot_for_identity_at_locked` overwriting unreadable `PreservedDefault` indices; (c) `migrate_loaded_document` direct-rename leaving dangling entries & `move_path_tree` clobbering merged `target_dir/index.json` from stale `loaded_documents`; (d) `migrate_loaded_document` skipping `load_document_for_identity_recovering` / `PreservedDefault` fail-closed guards on target merges while `load_all_documents_from_base` quarantined target indices read-eagerly instead of peeking read-only (`note_storage::peek_json_file`). Caught all 4 scratch mutant calibrations in `0.05 s`–`0.40 s`.
   - Hardened `scripts/formal-evaluation.sh` and `.agents/rules/{verification-runs,parallel-agent-work}.md` so every `esbmc`, `java` (TLC/Apalache/Quint), `verus`, `z3`, `stateright`, `loom`, and ASan probe runs inside `scripts/heavy.sh`, enforces bounded `-Xmx` (`<= 3/4` of cap) / worker concurrency (`1..4`) and explicit `esbmc --memlimit` + `--timeout`, and cleans empty `lushtext.slice` units in `with-memory-cap.sh --self-test`.

## 4. Deferral inventory

- **Shell-conformance scope deferrals (`verify-shell-conformance-against-proven-cores`):**
  - *GTK drafts coordination (`ui/window/drafts/journal.rs`, `cleanup_journal.rs`):*
    deferred out of the service conformance driver because driving live GTK
    window tabs and GLib timers requires the widget harness and visual/a11y
    smokes; single-scenario widget/policy tests (including the two fixes
    landed in Phase 6) cover the paths. Reopen if a coordination defect escapes
    service conformance's contract boundary.
  - *Fuzz conformance mode:* deferred (`libFuzzer` corpus replay is not wired
    over `conformance::draft_service` or `write_shell`); `make test-prop-deep`
    provides 512 × 32-op coverage in `7.9 s`. Reopen if deep proptest saturates
    or a regression warrants coverage-guided script mutation.
  - *Two-window service conformance property:* deferred; `draft_service` itself
    holds no window state, and `TwoWindowScope` / K8 + `multi_window_drafts`
    widget tests already cover the process-wide coordinator. Reopen if process
    journal ownership moves into `lushtext-services`.
  - ~~*Replace All lockstep conformance driver (`replace/protocol.rs`):* deferred;
    `replace/apply.rs` and `replace/tests.rs` already exercise `Protocol`
    under `backend_tap` hooks (including the three killed process-file
    survivors). Reopen when `replace/apply.rs` scheduling or undo protocol
    changes materially.~~ **Closed 2026-11-30** by
    `extend-shell-conformance-replace-and-history`: shared environment model in
    `replace/protocol/env_model.rs`, lockstep driver in
    `conformance/replace_shell.rs`, and `shell_conformance_replace.rs` property
    suite (`invowk cmd test prop`).
  - *Mid-call draft crashes (K5) and power-loss semantics:* deferred to Kani
    (`journal_model` / `disk_model`) and `make crash-recovery-smoke` (real
    `SIGKILL`), because in-process tests cannot crash inside `manifest.lock`
    without poisoning or roll back unsynced directory renames on disk. Reopen
    only with out-of-process crash-harness tooling.

- ~~**Three `replace/apply.rs::process_file` mutation survivors, for
  `verify-shell-conformance-against-proven-cores`**~~ **Tests added
  2026-11-18** by that change (Phase 6): two tests through the conformance
  tap's before-action hook, one per mechanism below; the mutation-run
  evidence is recorded in `docs/mutation-testing.md`. Original entry: (recorded 2026-11-18 by
  the `apply-verification-altitude-redesigns` review). Pre-existing on
  `main`, surfaced by that change's re-indentation, none equivalent, so none
  is excluded: 649 (`||` to `&&` in the pass-A facts check, a same-size
  change reported under pass B's skip reason), 689 (`||` to `&&`) and 691
  (delete `!`) in the cancelled test (a cancel raised after the stream's last
  check reported as `NoChange` or `Failed`). Each needs code between two
  actions of one file's protocol, which no seam reaches and a new
  `*_for_test` setter may not add. A before-action tap in `protocol_drive::drive`
  kills all three: modify the target same-size before `WriteBody` (649);
  raise cancel and break the bodies directory before `WriteBody` (689, 691).
  The two other survivors of that group (690, 725) are killed by tests on
  existing seams.

- ~~`sliced-protected-install` (C3): the planner's whole-plan properties
  K1–K6, K8 and K9 are property-tested, not Kani-proved.~~ **Closed
  2026-11-06** by `close-protected-install-proof-strength` (PR #86, `main`
  `55966a83`, archived 2026-11-06): one-step harnesses
  over a symbolic, well-formed `ProtectedInstallCursor` prove them for every
  plan of the 8-byte document domain (section "Sliced protected install"
  above); proof strength (C3 task 3.11) measured with them. The whole-plan
  harness file is kept at
  `.claude/handoffs/c3/kani_proofs-whole-plan-harnesses.rs` as history.
- Multi-process safety of the draft journal and the target guard (axiom A6) —
  **inter-process lock implemented in `harden-persistence-v1-baseline-and-identity`**.
  K8 showed two concrete losses when two processes open the same draft over one
  data directory (phase 4, K8; the negative proof remains as the regression pin if
  the lock were bypassed). `services/persistence/instance_lock.rs` and
  `filesystem/lock.rs` now acquire an exclusive `.instance.lock` advisory `flock`
  guard post-D-Bus-primary in `app.rs::startup()`, proved by
  `persistence::instance_lock::policy::kani_proofs` in `core-persistence-policies`
  and verified by `tests/integration/instance_lock.rs` + `tests/widget/app.rs`. The
  target guard and the draft journal coordinator remain process-local under that
  single-writer data-directory invariant (one journal per application since
  `verify-multi-window-draft-journal`, which made cleanup gating, startup
  restore, and duplicate-path detection per application instead of per window).
- `verify-multi-window-draft-journal`: a window **destroyed without its close
  flow** while it holds the journal lane keeps the lane until its in-flight
  work completes (A21); if its last reference drops first, dispose releases
  the lane while that worker may still be writing. Every production close goes
  through the close flow, which waits for the lane to drain, so this needs a
  programmatic `destroy()` of a window with journal work in flight.
- NFS rename-retransmit misclassification (`BeforeRename` while the new bytes
  are live).
- suid/sgid are cleared by `fchown` after `fchmod`. This is documented as
  best-effort.
- The target guard is not prefix-aware: a directory rename can race a save
  inside it. That causes a leak, not a loss.
- Inode ABA in orphan cleanup. It compares only the inode, and is mitigated by
  the manifest reload.
- A failed body delete is never re-queued, so the discarded draft resurrects
  after restart. This is documented as intentional.
- An untitled draft absent from `session.json` is registered but never offered.
- Stale file-backed drafts are preserved as `Periodic` local-history snapshots
  (phase 0). Those snapshots remain subject to ordinary retention; exempting
  them would need an index format change. The byte-identical copy phase 0 also
  keeps in `drafts/set-aside/` is never pruned, so retention costs the
  browsable version, not the content. `services/draft_service/set_aside.rs`
  owns those bytes and `Preferences > Data` lists them with Open and Delete
  (K7), plus a summary row and a confirmed Delete All (step 8a); local
  history stays a separate copy rather than a zero-copy view,
  because a view needs a local-history index change. **Resolved 2026-09-24
  (step 8a) as "soft bound, no automatic deletion":** past 100 bodies or
  256 MiB the user is asked, once per launch, to review the area; nothing is
  deleted without a confirmed decision, and which bodies were opened is not
  recorded (no new persisted file).
- Phase 0 audit: the workspace same-target leftover sweep trusts the local
  clock against a file server's mtime. Across hosts sharing a workspace with
  ≥24 h clock skew, another host's in-flight temp for the same target could
  look stale; that host's rename then fails `BeforeRename` with its target
  intact (no loss). Multi-host workspaces sit outside the single-process
  axiom (A6).
- Slice-bin residuals, **decided by K4 and recorded, not fixed** (phase 3
  above): a request within the inset in the learning frame is erased, and two
  consecutive reconfiguring allocations with settles can be forwarded as an
  unrequested scroll. Both are Kani counterexamples kept as `should_panic`
  harnesses; neither is reachable through a real consumer (0 settles across
  the phase-0 instrumentation; uniform rows in both consumers). The second has
  a model-checked candidate fix. Revisit when a consumer with variable-height
  rows adopts `ViewportSliceBin`, starting from a failing real-GTK test.
- Phase 0: a lineage index repaired from snapshot files derives each
  timestamp from the snapshot id (capture time), so a preserved stale draft's
  `saved_at_secs` stamp does not survive an index repair.
- Phase 0: ~~the startup leftover sweep skips the legacy folder-note sidecar
  directory kept for older releases~~ **fixed (2026-11-18, group 2 of
  `apply-verification-altitude-redesigns`)**: the app-data layout
  (`services/app_data_layout.rs`) marks that directory `SweptLast`, so the
  sweep visits it after the lineages, with whatever budget remains; every
  other directory keeps its order and share of the budget. Still open: a pass
  over a directory larger than its budget may leave leftovers for a later
  pass.
- **Fixed (2026-09-24, `bound-draft-set-aside-retention`): the set-aside
  copy of a newer body was skipped.** The Quint vs TLA+ evaluation found it
  (E1): the real `draft_service`, driven against a Rust abstract disk model.
  - **Where:** `preserve_stale_draft_body` keeps an unapplied restore's body
    under `set_aside::keep_copy(id, entry.saved_at_secs)`, and `keep_copy`
    treated an existing `{id}.{stamp}.draft` as already kept.
  - **The failure:** a crash falls between a body write and its manifest
    commit, so the body on disk is newer than its entry's stamp. A second
    unapplied restore then reported `SetAside` without copying it, and
    released the hold. Autosave could then replace the only copy.
  - **Why the proofs missed it:** S1 does not flag it, because that body was
    never committed, and the journal model keeps preserved content as a set,
    so it never modelled set-aside naming.
  - **The fix:** a name counts as kept only when it holds a byte-identical
    copy; a different body takes the next free `-{n}` name, and neither is
    overwritten. The decision is the pure `journal_core::set_aside_name_step`,
    which `set_aside::place` drives.
  - **Evidence:** two failing-first `draft_service` tests
    (`set_aside_copy_of_a_changed_body_under_the_same_stamp_keeps_both` and
    `unapplied_restore_keeps_an_uncommitted_newer_body_under_the_same_stamp`,
    the promoted reproduction). A new Kani harness, K9
    (`journal_set_aside_keeps_every_body_it_reports_kept`), checks over an
    abstract set-aside area for one id, 2 stamps, 3 names per stamp, and 4
    `keep_copy` calls with arbitrary contents that every body reported kept
    is in the area and no kept body is replaced (about 3 s). Its
    `should_panic` twin (`journal_set_aside_stamp_only_naming_loses_a_newer_body`)
    shows the stamp-only rule breaks K9. Both run in the
    `core-journal-and-write` shard. The evaluation's
    `formal/evaluation/stateright/tests/e1_findings.rs` now asserts the fixed
    behaviour, and its seed-12 weighted Quint Connect run replays 1000 traces
    with no divergence.
- `bound-draft-set-aside-retention` hardening candidate: `set_aside::place`
  (dedupe by bytes) and `set_aside::delete_confirmed` (fingerprint check,
  then removal) do not hold the stable target write guard across their
  check-then-act windows. Every deletion re-checks the fingerprint the user
  confirmed, so no confirmed-other body is removed, but the window between
  that re-check and the removal is unguarded. No failing sequence is known;
  take it up with a design for acquiring the guard inside `place()`.
- ~~`verify-multi-window-draft-journal` follow-up: the per-application
  journal's claim resolution and cleanup-ownership decisions live in
  `ui/window/drafts/admission.rs`. The Kani multi-window model re-states them
  in the harness instead of calling production. Moving them into
  `journal_core` would make the two-window harness check the shipped
  decisions, as it already does for the journal decisions. It needs the
  harness adapted and `core-multi-window` re-measured.~~ **Closed 2026-11-30**
  by `expand-kani-coverage-and-multi-window-admission`: `journal_core` now owns
  `DraftClaimOwner` / `resolve_draft_claim` and `CleanupOwnerState` /
  `resolve_cleanup_owner`, driven by both `ui/window/drafts/admission.rs` and
  `journal_model.rs`, and re-measured across CI runs `46542730544` and
  `46542736615`.
- Slice-bin residuals added by `extend-closed-loop-geometry-verification`
  (phase 3): a child request applied in the very allocation in which a window
  resize changes the band, after an outer scroll, is written back and erased
  (pinned `should_panic`); and the one row covering the one-pixel band an
  off-screen bin keeps cannot be revealed by `scroll_to`, because GTK treats a
  row that covers its whole view as visible (outside the model; recorded in the
  widgets CHANGELOG). The earlier "simultaneous requests from two bins" gap is
  closed (anchored forwarding, proved).
- The adaptive-shell policy compares the window's px width against whole-sp
  thresholds, so under text scaling it and Adwaita's `max-width: N sp`
  conditions (A14) agree only at scale 1. Since the properties breakpoint lost
  its setter (phase 3, N3) this no longer makes the loop flap; converting the
  width to sp is the open text-scale follow-up.
- ~~`cargo-gtk-proof` has no sidebar or slice-bin scenario. The screenshot lane
  is waiting on a `reveal-workspace-path` automation action.~~ **Closed
  2026-10-10 by `add-sidebar-visual-proof-scenario`.** The window action
  `win.reveal-workspace-path` expands a path's ancestors through the sidebar's
  admitted scans, selects the row, and scrolls it through the list's own
  `scroll_to`, so the slice bin's forwarding is what moves the outer scroller;
  it settles on the new read-only `ViewportSliceBin::outer_request_pending()`
  rather than on elapsed frames. The `workspace-tree-reveal` scenario runs it
  past the realized cap, two directories deep, in a second workspace, and at
  rest, and the `workspace-tree-rendered-row-anchors` invariant (Rust policy and
  Python mirror) requires the proof for slice-bin, slice-geometry,
  scroll-request, workspace-section list-host, and reveal edits. The two
  recorded slice-bin residuals above are untouched: each case issues one
  request at a time, by design. The reveal depends on one new GTK axiom, A22
  (a `GtkTreeListRow` expands synchronously), probed in `gtk-lush-axioms`.
- Proof strength (N9, `measure-proof-strength-with-mutation`): 110 Kani
  survivors and 8 Kani timeouts are accepted as **constrained by tests, not
  proved**; the tests arm kills every one. The clusters and reasons are in the
  "Proof strength (N9)" section above. The largest are the minimap's
  `native_slider_estimate_from_inputs` (no-panic harness only) and fit-guard
  chains, the shell policy's width figures (proved monotone and bounded, not
  equal to their formula), and the editor-memory ledger accessors (the Kani
  model trusts the `BTreeMap`). Strengthening any of them is a harness
  addition in its owning shard, re-measured against that shard's budget.
- Proof strength: the widgets' `local` slice-loop oracle tier was not run, and
  `slice_geometry.rs:92:40` (`* with +` in `viewport_slice`) is a Kani timeout
  at three times its `ci` harness's baseline (killed by the tests arm). Run it
  with `make proof-strength PROOF_STRENGTH_MODULE=crates/gtk-lush/widgets/src/slice_geometry.rs`
  when a long local window is available.
- Proof strength: should `slice_geometry.rs` and `scroll_request.rs` join the
  default `examine_globs`, so ordinary pull-request mutation covers them? A
  GTK Lush scope decision (`gtk-lush-stewardship`), left open; and whether
  the `ci` tier should run on the weekly Kani schedule, left open because it
  needs more than twenty 25-minute shards.
- Geometry policy re-split (2026-11-07): `core-geometry-policies` (7.5 min)
  and `core-minimap-fit` (12.9 min) hold figures derived from the per-harness
  times of runs `42331071390` and `41995267728`. **Measured 2026-11-07** by
  runs `42333476867` and `42352722531` on the split form (6.63 and 8.46 min
  at most), inside both figures, which stand (see "List budget and geometry
  policy shard re-split"). `core-minimap-fit` has since joined the required
  checks of ruleset `23911547`; runs `43105455931` and `43144457562` (10.03 and
  10.93 min) measured it inside its figure, which stands (2026-11-12, "`core-minimap-fit`
  as a required check").
- `evaluate-verus-for-unbounded-proofs` (2026-11-15): the Kani one-step
  inductive harness for the journal's S1–S4 and one owning window per id, at
  the lane's two-window scope, stopped after its third round of
  strengthening with six (action, conjunct) pairs open, across three actions
  and four conjuncts: ExecCleanup and DeletionStep and Commit against R3d,
  DeletionStep against R2c, and Commit against R2b and R2h
  (`formal-verification-verus.md` §4.1). The harness, its 31 conjuncts and
  the diagnosis harnesses are in `formal/evaluation/verus/kani-step.patch`
  against `85758eaf`. The maintainer chose not to carry it (2026-11-15:
  option (a), not (a′)), so no follow-up change is queued. Finishing it is
  the first step on any of the revisit triggers below; carrying it into the
  lane would then be its own change, whose runner cost is part of its
  evidence.
- The same attempt's model fix **F1**: the journal model lets `Register` run
  again while a written body awaits its commit, which production's autosave
  pass cannot do (`ui/window/drafts/autosave_execution.rs` writes each
  candidate once and commits before `finish_autosave_pipeline` frees the
  lane). With that over-approximation, ten actions after startup lose
  accepted work of an untitled id (§4.2 of the Verus record); the maintained
  harness stops at 8 and cannot reach it. Not carried (maintainer decision
  2026-11-15); a later change that carries the inductive step decides
  whether the maintained model takes F1.
- V2 and V3 of the Verus evaluation (an unbounded journal invariant over any
  number of ids and windows, and L1 from every reachable state) were closed
  unattempted by the maintainer's decision of 2026-11-15 (close without V2);
  no trigger needs them. They reopen only through option (c) of that
  record's decision, on one of its **revisit triggers**: the two-window
  journal needing more than its lane's 7 actions, a third window or a second
  process kind, or GTK Lush publication needing a claim outside the per-bin
  domain. On a trigger, the Kani inductive step above (with F1) is finished
  first, and Verus is reopened with V2 only if that fails.
- `stream-replace-all`: the Replace All stream engine's line logic is checked
  by a bounded exhaustive unit test, not Kani (section "Replace All protocol
  and stream" above). One engine run over 2 symbolic bytes was already past
  8 GiB and still growing when stopped, and no engine form tried fitted the
  12 GiB runner margin. The first probe to try on a reopen is cheap: the
  2-byte ladder harness at a per-domain unwind (`unwind(3)`, or a per-loop
  bound through the shard's `kani_flags`). The ladder ran at `unwind(6)`, and
  its trace's call counts fit nested loop unrolling. The candidate follow-up
  if that does not fit is an altitude change, not a bigger budget: split the
  line logic into a byte-step line cursor whose chunked loop is a fold over
  single steps, so split independence holds by construction and Kani proves
  the one-step machine. It is not queued; it becomes worth a change if the
  engine's line handling changes again.
- `harden-persistence-v1-baseline-and-identity`: added shard
  `core-persistence-policies` (`7` harnesses across
  `persistence::draft::kani_proofs`, `persistence::local_history::kani_proofs`,
  `persistence::format_upgrade::legacy::kani_proofs`, and
  `persistence::instance_lock::policy::kani_proofs`: local verification `7.9 s` CBMC,
  `1.6 GiB` peak RSS; CI runs `1.37m / 0.95 GiB` and `1.80m / 0.95 GiB` -> recorded
  **`1.9m / 1.0 GiB`**) and registered their four Kani mutation oracles in
  `scripts/kani-shards.py`.
- `adopt-stateright-and-tasks-concurrency-lanes`: promoted Track B2 model
  checking under standalone `formal/models/` (`stateright-journal` and
  `tasks-concurrency`, gated by `.github/workflows/formal-concurrency.yml` running
  `invowk cmd check formal-models-policy`, `invowk cmd formal stateright` /
  `--full`, and `invowk cmd formal loom`).
- `harden-recovery-and-format-upgrade-safety`: added shard
  `core-recovery-and-upgrade` (`5` harnesses across
  `lushtext_services::persistence::recovery_metadata::policy::kani_proofs` and
  `persistence::format_upgrade::plan::policy::kani_proofs`: local verification
  `0.52 s` CBMC, `1.38 GiB` peak RSS; CI runs `1.57m / 0.95 GiB` and
  `1.23m / 0.95 GiB` -> recorded **`1.6m / 1.0 GiB`**) and registered
  their Kani mutation oracles in `scripts/kani-shards.py`.
- `harden-rename-migration-and-sidecar-atomicity`: added shard
  `core-migration-protocol` (`7` harnesses in
  `lushtext_model::persistence::migration_ledger::protocol::kani_proofs`, `6` in
  `ORACLES` plus the `should_panic` regression
  `unconditional_pre_rename_promotion_strands_sidecars_on_pre_rename_crash` in
  `NOT_ORACLE_HARNESSES`; CI runs `1.71m / 0.95 GiB` and `1.40m / 0.95 GiB` ->
  recorded **`1.8m / 1.0 GiB`**).
- `close-residual-ui-data-safety-gaps`: added shard
  `core-sidebar-close-policy` (`3` harnesses across
  `lushtext_ui::ui::sidebar::policy::kani_proofs` close-decision proofs and
  `lushtext_model::persistence::note::kani_proofs`: local verification `78.2 s`
  CBMC, `4.5 GiB` peak RSS; CI runs `4.18m / 4.19 GiB` and `5.17m / 4.19 GiB` ->
  recorded **`5.2m / 4.2 GiB`**) and registered their oracles in
  `scripts/kani-shards.py`.
- `move-files-and-relink-orphaned-sidecars`: added shard `core-move-and-relink`
  (`4` harnesses across `lushtext_model::persistence::orphan_relink::policy::kani_proofs`
  and `lushtext_ui::ui::sidebar::policy::kani_proofs::move_target_refuses_roots_cycles_collisions_and_cross_device_dirs`;
  CI runs `2.14m / 1.69 GiB` and `2.68m / 1.69 GiB` -> recorded **`2.7m / 1.7 GiB`**)
  and registered their Kani mutation oracles in `scripts/kani-shards.py`.
- **Dual `kani.yml` CI dispatches for the persistence hardening series (`47130592617` and `47130601504` on `90646f28`, all `46/46` jobs passed each):**
  updated `scripts/kani-shards.py` (`44` shards, `245` harnesses, `527.8` total CI runner-min, zero `PENDING DISPATCH` remaining): all five new shards recorded at the max of the two runs rounded up to `0.1`, and older shards whose measured minutes rose (`widgets-geometry` `9.6m`, `widgets-slice-loop-rest` `13.7m`, `widgets-slice-loop-pairs-two` `9.5m`, `core-journal-liveness-bound` `17.6m`, `core-replace-stream` `5.0m`, `core-held-input` `2.8m`, `gtk-lush-primitives` `2.4m`) were raised, never lowered. Also validated all `10` new/modified oracle modules via `PROOF_STRENGTH_TIER=ci invowk cmd kani proof-strength` above the `50.0%` floor.
- `smooth-minimap-viewport-zoom`: added pure integer / fixed-point Q24 viewport-indicator policy and 15 Kani harnesses (`14` positive harnesses in `ORACLES["crates/lushtext-model/src/document/minimap_viewport.rs"]` including `minimap_viewport_interpolation_monotone_two_times`, plus `#[kani::should_panic]` negative rounding oracle `minimap_viewport_broken_negative_shift_rounding_overshoots` in `NOT_ORACLE_HARNESSES`) to `SHARDS["core-geometry-policies"]` via `extra_packages` (`lushtext-model`, `44` shards / `270` total harnesses): proves no-panic, `0 -> 0` and positive-margin rescaling bounds in `predict_scaled_source_map_bottom_margin`, hysteresis symmetry in `should_apply_bottom_margin_update`, `scale_subline_half_up` bounds, raw-input clamping order preservation in `minimap_viewport_clamp_preserves_band_order`, whole-pixel `project_viewport_band_from_lines` containment, non-panicking bit-shift Q8/Q24 `ease_out_q24` monotonicity and sign-magnitude `round_half_up_q24` overshoot freedom, symbolic-factor `Interpolating` bounds containment and two-time monotonicity, `ZoomTransitionArmed`/`Held` preservation across `LayoutSync` and `ZoomOrReflow` settlement, `DirectScroll`/reduced-motion immediate snap, non-starving retarget, tick lifecycle passthrough, and `kani::cover!` branch reachability. Local shard verification passed (`0` failures, peak `2,630 MiB`); `PROOF_STRENGTH_TIER=ci invowk cmd kani proof-strength --module crates/lushtext-model/src/document/minimap_viewport.rs` killed `127/130` viable non-equivalent mutants (`3` unviable, `3` vacuity, `3` equivalent `<`/`<=` boundary survivors, `0` timeouts; CI shard timing update follows dual PR Kani runs).
