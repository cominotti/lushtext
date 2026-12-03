# Formal Verification — Next Candidates (after the Kani consolidation)

Status: **candidate list**, written on 2026-09-23 when
`consolidate-formal-verification-on-kani` closed. The programme record
[`formal-verification.md`](./formal-verification.md) owns phases, results,
axioms, and deferrals. The earlier ranking lives in
[`formal-verification-evolution.md`](./formal-verification-evolution.md); all
of its K1–K8 items are done. Nothing here is committed work until an OpenSpec
change adopts it.

## 1. What the consolidation established

- **One tool, and it checks the shipped code.** 27 Kani harnesses cover:
  - the viewport-slice geometry and request decisions (on whole pixels);
  - the `ViewportSliceBin` feedback loop (1–3 bins, envelope taken from the
    GTK axiom ledger);
  - the draft-journal decision core (S1–S4, and liveness L1 with a tight
    bound of k = 7);
  - the I/O-free `WriteProtocol`, `MoveProtocol` and `RenameProtocol` cores
    (crash atomicity and classification soundness).

  The lane takes about 40 minutes and runs in five CI shards from one table.
  (Since then: 74 harnesses in seven shards after N1/N2, and 92 in ten after
  `extend-closed-loop-geometry-verification`.)
- **Kani found real defects, not only confirmed designs.**
  - Model checking the journal found a draft-loss path: a lazy restore whose
    file vanished released the autosave hold, and the next autosave or Discard
    destroyed an unseen body.
  - The follow-up audit found two more: a failed set-aside copy released the
    hold, and a draft opened from the Data page was never marked dirty.
  - All three are fixed, each behind a failing-first widget test.
- **Dropping an axiom is a cheap way to learn what it buys.** Adding a second
  process to the journal machine (K8) produced two concrete loss traces within
  eight actions. That is how we know exactly what the single-instance
  assumption protects.
- **Residuals can be recorded honestly.** Two slice-bin counterexamples are
  outside the envelope real consumers reach. They are pinned as
  `should_panic` harnesses, with reachability evidence and a model-checked
  candidate fix, instead of being fixed blind or hidden.

## 2. OpenSpec changes carrying these candidates (proposed 2026-09-23)

| Order | Change | Carries | Depends on |
|---|---|---|---|
| 1 | `harden-kani-lane-and-draft-token` (**implemented 2026-09-23**) | N1 (measure the shards on runners, geometry shard in the PR gate) and N5 (both fixture modules gated). **Done**; figures in the programme record, phase 2 | — |
| 2 | `extend-kani-to-pure-policies` (**implemented 2026-09-24**) | N2. `clamped_preview_width` keeps its floor, and the exception is stated in the spec. The sidebar-width `NaN` bug is fixed failing-first. **Done**; results, the second defect it found (an infinite native-slider height), and the three new shards are in the programme record, phase 2 | 1 |
| 3 | `verify-multi-window-draft-journal` (**implemented 2026-09-25**) | N4, first half: window actors against process actors in the journal machine. **Done**; the two-window harness, its counterexamples, and the per-application journal coordinator that fixes them are in the programme record, phase 4 | 1 |
| 4 | `extend-closed-loop-geometry-verification` (**implemented 2026-09-25**) | **Done**; results in the programme record, phase 3. N4, second half (two bins requesting in one frame), N3 (breakpoint loop, axioms A14–A18), and the two in-Kani attempts at unbounded claims: loop contracts and bin independence | 1 |
| 5 | `measure-proof-strength-with-mutation` (**implemented 2026-10-10**) | N9. The harness-file mutant exclusion is owned by change 1. **Done**; the per-module table, triage, and lane decision are in the programme record, "Proof strength (N9)" | 1 |
| 6 | `bound-draft-set-aside-retention` | Fix first: the E1 set-aside naming defect (a body counts as kept only under a byte-identical copy; Kani K9). Then N10 set-aside retention: no automatic deletion, a soft bound that asks for review, and the 256-entry listing bug fixed | — |
| 7 | `add-sidebar-visual-proof-scenario` (**implemented 2026-10-10**) | N10 sidebar proof: the `reveal-workspace-path` action and the rendered-row pixel check. **Done**: `win.reveal-workspace-path`, the `workspace-path-revealed` readiness predicate, `ViewportSliceBin::outer_request_pending()`, and the `workspace-tree-reveal` scenario type with the `workspace-tree-rendered-row-anchors` invariant (programme record, §4) | — |
| 8 | `apply-verification-altitude-redesigns` (**merged 2026-11-18, PR #117, `main` `8d4f5d7b`; archived 2026-11-18** as `openspec/changes/archive/2026-11-18-apply-verification-altitude-redesigns/`) | N8, as six groups that can be applied one at a time. **Done**: all six groups applied (the `Protocol` driver, one app-data layout owner, the unrestored-copy backoff, `WriteLabel` down to the temp name, the writable draft-candidate type, explicit smoke-binary roles); status per group under N8 | 1, 6 |
| 9 | `verify-shell-conformance-against-proven-cores` (**implemented 2026-11-26**) | N11: the imperative shells checked against the Kani-proven cores used as oracles. **Done**: shared environment models, conformance tap, write-shell enumeration and property, Replace survivor tests, draft-service lockstep driver (`FaultDomain::Full`), widened `Fault` model + Kani exhibit, final Kani and `make proof-strength` runs (`write_protocol` 28/28, `journal_core` 33/33), and 8 shell/UI/reconciliation findings fixed failing-first; the GTK drafts coordination is deferred, not covered (programme record, Phase 6) | 1, 3 |
| 10 | `expand-kani-coverage-and-multi-window-admission` (**implemented 2026-11-30**) | `held_input`, `single_flight/core`, `gtk-lush-{settle,viewport}` Kani coverage (`core-held-input`, `core-single-flight`, `gtk-lush-primitives`), `journal_core` claim/cleanup unification consumed by `journal_model.rs` and `ui/window/drafts/admission.rs`, `0` Kani survivors across all 4 oracle modules, dual `kani.yml` CI runs (`41/41`) | 3, 9 |
| 11 | `add-surgical-miri-ub-lane` (**implemented 2026-11-30**) | Pinned `nightly-2026-08-21` Miri UB lane (`scripts/run-miri.sh`, `invowk cmd formal miri`, `.github/workflows/miri.yml`) verifying `health_avx2.rs` AVX2 kernel + pure `lushtext-model`/`lushtext-services` scopes under Stacked and Tree Borrows | — |
| 12 | `extend-shell-conformance-replace-and-history` (**implemented 2026-11-30**) | Shared `replace/protocol/env_model.rs`, lockstep `replace_shell` and `local_history` conformance drivers (`512`-case properties + mutant calibrations), four failing-first `local_history_service.rs` fixes | 9 |
| — | `evaluate-complementary-verification-lanes` (**Phase B implemented 2026-12-01**) | Empirical evaluation of ESBMC (`v8.8`) on Kani `0.68.0` GOTO binaries (Track B1), `stateright` over shared `journal_model.rs` plus `stateright`+`loom` over `gtk-lush-tasks` (Track B2), and ASan/LSan on GTK/GLib C/FFI boundaries (Track B3). Evaluation only. **Recorded**: [`formal-verification-complementary-lanes.md`](./formal-verification-complementary-lanes.md) — **Reject/Defer** ESBMC (calibration timeouts); **Adopt-in-follow-up** `stateright-shared`, `tasks-concurrency` (promoted by `adopt-stateright-and-tasks-concurrency-lanes`), and optional/nightly ASan/LSan probes | — |
| 13 | `adopt-stateright-and-tasks-concurrency-lanes` (**implemented 2026-12-02**) | Promotes Track B2 out of `formal/evaluation/` into an isolated excluded workspace `formal/models/` (`stateright-journal` via non-shipping `lushtext-services` feature `formal-models` + `tasks-concurrency` over `gtk-lush-tasks`), bounded `invowk cmd formal stateright` (`--full`) and `invowk cmd formal loom`, `.github/workflows/formal-concurrency.yml`, and non-shipping `formal-models` policy gates | — |
| — | Desktop exploration: Aeneas + Lean 4 (**recorded 2026-12-01, not adopted**) | Assessment of `Charon` + `Aeneas` + `Lean 4` (`v4.36.0`) and four PoC sketches (`Utf8Carry`, `SettingsWriteBatch`, `clamped_preview_width`, `protected_install` vs. Draft Journal V2) against Kani, Verus, and Phase B lanes. Exploration only (no OpenSpec change). **Recorded**: [`formal-verification-aeneas-exploration.md`](./formal-verification-aeneas-exploration.md) — keep Kani alone; revisit Aeneas only as a disposable spike if an unbounded proof of a pure integer/slice algorithm is needed without `vstd` | — |
| — | `evaluate-verus-for-unbounded-proofs` (**implemented 2026-11-15**; merged as `11769e02` (PR #107) and archived 2026-11-15) | The Verus deductive verifier on claims Kani holds only for bounded scopes, after the two Kani-first attempts. Evaluation only. **Done**: [`formal-verification-verus.md`](./formal-verification-verus.md) recommended keeping Kani alone, which the maintainer accepted on 2026-11-15, closing the evaluation without V2 and without a Kani follow-up; V1 reproduced its known answers, the Kani inductive step was not proved within budget, and V2 was not completed | — |
| — | `evaluate-quint-and-tlaplus-empirically` (**implemented 2026-09-24**) | An empirical Quint vs TLA+ comparison, with open exploration. Evaluation only. **Done**: [`formal-verification-quint-vs-tlaplus.md`](./formal-verification-quint-vs-tlaplus.md) decided Kani only for maintained properties, TLA+ with TLC for the disposable N6 sketch, and no Quint; its E1 run found a set-aside defect, fixed first in change 6 | — |

Only N7 (slice-bin residuals) waits for a trigger (a variable-height consumer);
N6 (inter-process lock) landed in `harden-persistence-v1-baseline-and-identity`.

Lean is re-discussed only if **both** in-Kani attempts in change 4 fail **and**
an unbounded claim is actually needed, by a recorded maintainer decision. Change
4 made both: the compositional attempt succeeded within stated bounds, so
Lean stays dormant. The gate in full is in "Dormant: Lean" below.

## 3. Ranked candidates, in order of value

### N1. Measure the Kani lane on real runners, then promote a fast shard to the PR gate

**Done** by `harden-kani-lane-and-draft-token` (2026-09-23). Every shard is
measured on `ubuntu-latest` and fits its margins without a split or a bound
change; `widgets-geometry` runs on every pull request and push to `main`. The
per-shard table, the run ids, and both cache verdicts are in
[`formal-verification.md`](./formal-verification.md), phase 2. What follows is
the candidate as it was ranked.

Nobody has timed the shards on GitHub runners yet. `core-second-writer` and
`core-journal-and-write` peak around 9 GB, which is close to a standard
runner's memory.

1. Dispatch `kani.yml` and record wall time and peak memory for each shard.
2. Tune the bounds or split a shard if one is near a limit.
3. Consider caching `~/.kani` and the Kani target directory.
4. Promote `widgets-geometry` (about 4 minutes locally) to the pull-request
   gate, so the geometry proofs block regressions instead of trailing them
   weekly.

This is cheap, and it turns proofs from periodic evidence into a guard.

### N2. Extend Kani to the other pure geometry and budget policies

**Done (2026-09-24, `extend-kani-to-pure-policies`).** Results in the programme record, phase 2.

These were listed in phase 2 but were outside this change:

- the `editor_memory` budget and hysteresis;
- the fit functions in `minimap/policy.rs`;
- `window/geometry/policy.rs`;
- the width-preset clamps;
- `clamped_preview_width`, which is known to violate its "≤ 1/3" rule below
  3·MIN, so that rule needs to be either stated or fixed.

These functions have the same shape as the proven slice geometry (pure, and
arithmetic on whole pixels), so harness cost is low. The minimap and shell
geometry had their own history of visual bugs.

### N3. Model-check the adaptive-shell breakpoint loop

**Done** (`extend-closed-loop-geometry-verification`, 2026-09-25): the pure
`plan_shell_reconciliation`, a Kani step model citing A14–A18, and two
failing-first fixes (the properties layout setter flapped; the Open-button
breakpoint uncollapsed the workspace at large text scales). Programme record,
phase 3.

The breakpoint loop runs: allocated width → layout → breakpoint → allocated
width. It is the second closed feedback loop in the shell, and the programme
record already names it as the natural follow-on to K4. The pattern is the
K4 one: the real pure policy, Adwaita as a ledger-cited envelope, and three
properties to prove (fixed point, no flapping, requested visibility
preserved). It may need new ledger axioms for `AdwBreakpoint` and
`AdwOverlaySplitView` allocation behaviour, each pinned by a probe.

### N4. Close the two remaining single-process gaps inside one process

K8 is about two processes. Two narrower cases need no inter-process lock:

- **Multi-window.** **Done** (`verify-multi-window-draft-journal`): Kani
  found the per-window journal lane, per-window startup restore and cleanup,
  and per-window duplicate-path detection unsafe with two windows of one
  process; failing-first multi-window widget tests reproduced each, and one
  journal coordinator per application fixes them (proved). What follows was
  the candidate as ranked: cleanup gating is per window. Widget tests create
  several windows, and a future "new window" action would make this
  reachable. Add a second window to the journal machine, in the same process
  with a shared target guard, and fix whatever it finds.
- **Simultaneous requests from two bins.** **Done**
  (`extend-closed-loop-geometry-verification`): Kani confirmed the double
  count, a failing-first adoption-lab test reproduced it, and anchored
  forwarding fixed it (proved).

### N5. Make the draft-registration token airtight

**Done** by `harden-kani-lane-and-draft-token` (2026-09-23): both
`draft_service::fixture` and `filesystem::fixture` compile only under
`cfg(test)` or `test-utils`, `make check-filesystem-boundary` keeps them gated
and `test-utils` out of every shipping build, and CI's lint job checks the
shipped binary with default features. What follows is the candidate as it was
ranked.

`draft_service::fixture::write_body` bypasses `RegisteredDraft` and is
compiled into every build. Gate it behind a `test-utils` or bench feature, as
the rest of the test surface is. After that, "no body without an entry" is
enforced by the compiler everywhere, not only by convention.

### N6. An inter-process data-directory lock

**Done** by `harden-persistence-v1-baseline-and-identity`: `filesystem::lock` and
`persistence::instance_lock` acquire a non-blocking exclusive `flock(LOCK_EX |
LOCK_NB)` on `.instance.lock` (`AppDataLocation::InstanceLock`, `NotSwept`,
`NotInventoried`) inside `app.rs::startup()` after D-Bus primary ownership,
failing closed with a non-zero exit before any persistence read/write or window
creation while sharing one in-process handle across multi-application widget
tests targeting the same `data_dir`. Pure admission policy is Kani-proved in
`persistence::instance_lock::policy::kani_proofs` (`core-persistence-policies`). K8's
`should_panic` harness in `journal_core` stays as the negative pin demonstrating
why OS-level `.instance.lock` mutual exclusion is required.

### N7. Fix the slice-bin residuals when a variable-height consumer arrives

The candidate fix for the two-reconfigure residual is already model-checked:
bound a settle by `shift + |held − published|` while a divergence is held. The
trigger is the first `ViewportSliceBin` adopter with variable-height rows.
Its first step is a failing real-GTK test, then the fix, and then the residual
harness becomes a proof. Until then there is nothing to do, which is correct.

### N8. The remaining altitude proposals from the two `/simplify` passes

**Done** by `apply-verification-altitude-redesigns` (2026-11-18; merged as PR
#117, `main` `8d4f5d7b`, and archived the same day); every group is listed
below with its status.

Each is a redesign that this change left out on purpose:

- a common `Protocol` trait for the write, move and rename loops;
- one owner for the app-data directory layout;
- backoff for retries of the unrestored copy;
- passing `WriteLabel` into `temp_name::format`;
- separate types for registered and unregistered candidates;
- reusing the kill-point binary across smoke roles.

Take them up when a change touches that area anyway, not as a campaign.

`apply-verification-altitude-redesigns` (row 8) took all six, as groups
applied one at a time; none is left deferred:

- group 1, the `Protocol` trait: **done** (2026-11-18).
  `services/protocol_drive.rs` holds the trait and the one `drive` loop; the
  write, move and rename shells and the Replace All apply, undo and
  journal-shrink shells run through it, and a source check fails a shell that
  steps its core in a loop of its own.
- group 4, `WriteLabel` down to the temp name: **done** (2026-11-18). The
  durable write, copy, move and `temp_name::format` take `WriteLabel`, so a
  temp tag is always a known label; `kill_point::reach` keeps a string key,
  because the draft windows narrow on a draft id.
- group 2, one owner for the app-data layout: **done** (2026-11-18).
  `services/app_data_layout.rs` names every location once; the sweep and the
  format-upgrade inventory decide each in an exhaustive `match`, and the
  legacy folder-note sidecar directory is swept, last.
- group 3, bounded backoff for unrestored-copy retries: **done**
  (2026-11-18). Only the 5 s timer retries a failed set-aside copy, at ticks
  1, 3, 7, 15, 27 after the first failure and then every 12 (one minute);
  the hold is unchanged.
- group 5, registered and unregistered draft candidates as distinct types:
  **done** (2026-11-18). The pipelines take only `WritableDraftCandidate`,
  made by `DirtyDraftCandidate::into_writable`, so the token reaches the
  asynchronous body writes by type and the two run-time "not registered"
  branches are gone.
- group 6, explicit smoke-binary roles: **done** (2026-11-18). The crash
  smoke's launches are `seed`, `victim` or `relaunch`, and only the victim
  runs the kill-point binary; `make check-kill-point-gating` keeps the feature
  gating only `kill_point::reach`, and the lane fails when the ordinary or
  release binary carries a kill-point marker.

### N9. Use proofs as mutation killers

**Done** by `measure-proof-strength-with-mutation` (2026-10-10); see
[`formal-verification.md`](./formal-verification.md), "Proof strength (N9)".
Ten Kani-checked modules were mutated and every mutant run against the
harnesses and against the tests (with property tests). The kill rates showed
two kinds of module. Where the code is a decision table or an I/O-free
protocol (`journal_core`, `write_protocol`, `set_aside_retention`,
`editor_memory`), Kani kills things the tests miss (28 Kani-only kills), and
the tests' 17 kills Kani misses are all in code no harness reaches (the
editor-memory ledger accessors and the set-aside truncation flag); the survivors there pointed at
properties a harness stated too loosely (relative bounds, a trusted map,
which body a decision protects), and four harness changes closed them. Where
the code is GTK-facing geometry (the shell, minimap, and slice policies), the
harnesses prove shape (finite, contained, monotone, bounded) and the tests
pin figures, so 125 mutants are killed by tests alone and the remaining Kani
survivors are accepted as constrained by tests. Nothing viable survives both
arms. The lane found one real defect outside the checked modules (workspace
search progress could move backwards), fixed failing-first. It stays local:
its `ci` tier alone is about seven runner hours. What follows is the candidate
as it was ranked.

Run `cargo-mutants` over the Kani-covered modules (`slice_geometry`,
`scroll_request`, `journal_core`, `write_protocol`) with the harnesses as the
test oracle. The result measures how much of each module the proofs pin: a
surviving mutant marks a behaviour no harness constrains. It also connects the
existing mutation lane to the new one.

### N10. Smaller hygiene items

- ~~Put a size bound or retention policy on `drafts/set-aside/`.~~ **Done
  2026-09-24 (`bound-draft-set-aside-retention`, step 8a):** a soft bound
  surfaces a review notice and `Preferences > Data` gained a summary row and a
  confirmed "Delete All Preserved Drafts…"; nothing is deleted automatically,
  and Kani R1–R4 check the bulk-deletion decision.
- ~~Add a sidebar and slice-bin scenario to `cargo-gtk-proof`. It is blocked on
  a `reveal-workspace-path` automation action.~~ **Done 2026-10-10
  (`add-sidebar-visual-proof-scenario`):** `win.reveal-workspace-path` drives the
  real expansion, selection, and forwarded `scroll_to`; the `workspace-tree-reveal`
  scenario proves the drawn row content against the reported row at
  zero delta (invariant `workspace-tree-rendered-row-anchors`), and slice-bin
  edits now require that proof.
- Freshness precision for drafts (a nanosecond or file-identity token) needs
  a manifest format bump, so wait for one.

### N11. Check the shells against the proven cores (**done 2026-11-26** by `verify-shell-conformance-against-proven-cores`)

Kani proves the pure cores: `journal_core`, `WriteProtocol`, `MoveProtocol`,
`RenameProtocol`, and the slice-bin decisions. It does not prove the
imperative shells that drive them:

- the GTK drafts coordination (`ui/window/drafts/journal.rs`,
  `cleanup_journal.rs`) — **deferred, not covered by the service driver**
  (covered by single-scenario widget/policy tests and the two S1/S3/S4 guards
  landed in Phase 6);
- the durable-write shell loop running against the real filesystem (**done**,
  322-case enumeration + generated `shell_conformance_write` property);
- the draft-service shell over a tempdir (**done**, `conformance/draft_service.rs`
  + `shell_conformance_drafts`, `FaultDomain::Full`, 512 × 32-op deep check).

A model-based test closes the chain. Random operation sequences, including
"crash means stop and reload", drive the real `draft_service` and write
shell over a tempdir. The **proven core is the oracle**, so no parallel spec
is needed. Kani shows the core is safe, and conformance shows the shell obeys
the core.

This came out of evaluating Quint Connect: this project gets the same
spec-to-implementation conformance with no second language, because its
oracle is production code that is already proved.

The 2026-09-24 evaluation (E1) sharpened this. Driving the real
`draft_service` over a tempdir, against the Rust abstract disk model in
`formal/evaluation/stateright/src/env.rs` (which calls the real
`journal_core`), found a real set-aside defect that the proven core alone
could not show: the core correctly answered "preserve", and the service
effect was wrong. An oracle made only of the core's decisions would miss that
class of defect. N11 should adopt the abstract disk model as its oracle.

### Tool criteria recorded on 2026-09-23, measured on 2026-09-24

The 2026-09-23 judgements were opinions. The 2026-09-24 evaluation
([`formal-verification-quint-vs-tlaplus.md`](./formal-verification-quint-vs-tlaplus.md))
measured them on T1 (the durable write), T2 (the two-process journal), and T3
(an N6 lock sketch).

- **TLA+ (TLC): confirmed, as the disposable N6 design-sketch tool only.**
  - It checked every T3 liveness verdict in about 1 s and every safety
    verdict in 2–17 s, and distinguished weak from strong fairness.
  - TLAPS proved the lock's at-most-one-writer invariant unbounded in 0.4 s.
  - On T2 it was the only external route that reproduced K8 faster than Kani:
    about 252 s at 6 actions, but with 24 cores, about 12.3 GiB, and a
    hand-written `VIEW`. With one worker it did not finish in 30 minutes.
  - The final core stays Kani-checked Rust.
- **Quint: rejected, including as a Kani replacement.**
  - It matched TLA+ on T1 and T3 and read better (E7).
  - Its toolchain gave a silent false green: exit 0 with the latest Apalache.
  - Its simulator silently keeps unassigned variables.
  - Its TLC translation has no `VIEW` and timed out on T2 at 6 actions
    (131.6 M states). Its Apalache path ran out of heap while inlining T2.
  - Quint Connect worked, but the defect it surfaced came from the Rust
    abstract disk model it drove, which N11 can use without Quint.
- **Scale: `stateright` — confirmed, and it beat Kani.**
  - It ran on the real `journal_core`, with no second language.
  - It explored the one-process journal at 8 actions in 49.5 s / 1.1 GiB
    (Kani: 487 s / about 8 GB), and K8 at 6 in 73 s / 2.3 GiB (Kani:
    500.8 s / about 9 GB).
  - Adopting it as a maintained lane needs its own change.
- **Verus** (measured 2026-11-15,
  [`formal-verification-verus.md`](./formal-verification-verus.md)):
  **usable, not recommended.**
  - V1 reproduced every known answer of `clamped_preview_width` in about
    1 s, and in place it verified the real `journal_core` decisions (37
    functions, 15.7 s).
  - The bridge is either a copy checked by drift tables, or in-place
    annotation with a `vstd` dependency tied to each weekly release and a
    second rustc (1.99.1 against the workspace's 1.98.0).
  - The unbounded journal invariant (V2) was not completed, so no measured
    evidence shows it carrying the claim that would justify it.
  - Maintainer decision (2026-11-15): Kani alone; closed without V2, and
    revisited only on the triggers the record names.
- **Complementary Verification Lanes (Phase B)** (measured 2026-12-01,
  [`formal-verification-complementary-lanes.md`](./formal-verification-complementary-lanes.md)):
  - **ESBMC (`v8.8`) over Kani `0.68.0` GOTO binaries (Track B1): Reject/Defer.**
    Calibration harnesses (`slice_covers_the_visible_intersection_on_whole_pixels`,
    `an_apply_run_keeps_every_target_recoverable`) and CBMC-ceiling loop targets
    timed out at 180 s or hit the 14 GiB RSS watchdog where CBMC 6.11.0 succeeds.
  - **`stateright-shared` + `tasks-concurrency` (Track B2): Adopted (`adopt-stateright-and-tasks-concurrency-lanes`, 2026-12-02).**
    Promoted from `formal/evaluation/` to the standalone excluded workspace
    `formal/models/` (`stateright-journal` via non-shipping `lushtext-services`
    feature `formal-models`, and `tasks-concurrency` over `gtk-lush-tasks` using
    `stateright 0.31.0` + `loom 0.7.3`) with `invowk cmd formal stateright`
    (`--full`), `invowk cmd formal loom`, and `.github/workflows/formal-concurrency.yml`.
  - **ASan/LSan on C/FFI boundaries (Track B3): Adopt-in-follow-up (local /
    nightly).** Catches heap OOB/UAF probes and runs targeted GTK/GLib C/FFI
    tests cleanly under `nightly-2026-08-21` without `RLIMIT_AS` using minimal
    DSO suppressions (`libfontconfig.so`, `libglib-2.0.so`).
- **Bend 2** (HigherOrderCO, September 2026): evaluated, and **not
  applicable**.
  - It verifies only Bend programs and cannot check Rust.
  - Its README says it is young and that its compiler is "99% AI-written and
    not fully audited".
  - The one transferable idea, `LAWS.bend` (declared laws that the compiler
    demands a proof of on every edit), is what Kani harnesses in the PR gate
    already provide.

### Dormant: Lean

Lean is re-discussed only if **both** in-Kani attempts at an unbounded claim
fail — Kani loop contracts or the equivalent one-step inductive harness (with
its base case and a cover that the assumed invariant is satisfiable), and a
compositional argument (small harnesses plus a written proof note) — **and**
an unbounded claim is actually needed, for example "any number of bins" as
evidence if GTK Lush publication reopens (`docs/next/gtk-lush.md`), and then
only by a recorded maintainer decision. The same gate holds for any other
tool. A maintainer-authorised, time-boxed evaluation may measure a tool
before the claim is needed, as `evaluate-verus-for-unbounded-proofs` did; it
records both Kani attempts next to the tool's result, targets only what no
Kani attempt verified, and adopts nothing unless both attempts failed and
the claim is needed.
For the slice loop, `extend-closed-loop-geometry-verification` made both
attempts: loop contracts failed on resources (programme record, phase 3), and
the bin-independence argument carried "any number of bins rests and does not
oscillate" within stated per-bin bounds. Lean therefore stays dormant.

## 4. Suggested order

```
N1 ✓ measured, geometry shard PR-gated ─► N2 ✓ more pure policies ─► N3 breakpoint loop
N5 ✓ token airtight ─► N4 ✓ multi-window + ✓ two-bin requests
N9 mutation × proofs (done 2026-10-10)
N11 ✓ shell conformance against proven cores (done 2026-11-26; GTK drafts coordination deferred); N6 ✓ (`harden-persistence-v1-baseline-and-identity`); N7 only on its trigger; N8 ✓, N10 ✓
```

N1 and N5 landed together in `harden-kani-lane-and-draft-token`, and N2
landed in `extend-kani-to-pure-policies`, so the next step on this line is N3
(the adaptive-shell breakpoint loop, carried by
`extend-closed-loop-geometry-verification`), which builds on the shell-layout
harnesses N2 added in `ui/window/geometry/policy/kani_proofs.rs`.
