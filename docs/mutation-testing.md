# Mutation Testing

LushText uses `cargo-mutants` to measure whether deterministic tests actually
fail when production behavior changes. It is a companion gate: it does not
replace `cargo nextest`, GTK widget tests, benchmarks, formatting, Clippy, or
dependency-policy checks. Property testing is another companion gate for
generated input invariants; it does not replace mutation testing either.

## Scope

The default scope is configured in `.cargo/mutants.toml`, and membership is
decided by **convention, not by directory**. The `examine_globs` list covers:

- Domain model code under `crates/lushtext-model/src/**`
- Service code under `crates/lushtext-services/src/**`
- Pure workflow policy modules matching
  `crates/lushtext-ui/src/ui/**/policy.rs`
- Pure GTK Lush widget geometry/scroll-decision modules in
  `crates/gtk-lush/widgets/src/slice_geometry.rs` and
  `crates/gtk-lush/widgets/src/scroll_request.rs`

The `policy.rs` glob is a naming convention: a workflow's pure decision logic
lives in a `policy.rs` beside the workflow it serves, so that logic keeps
mutation coverage wherever its owning workflow lives and no new entry is needed
here when a workflow migrates. The precondition is purity — a `policy.rs` must
contain no `gtk4`, `glib`, `gio`, `libadwaita`, or `sourceview5` import.
`invowk cmd check workflow-boundaries` enforces three things: policy purity, that
every `policy.rs` in the crate is reachable from the glob list, and — because
membership is decided by *name* — that no GTK-free `ui/` module sits outside the
convention holding decision logic under some other name while every command
exits 0. **No hand-listed UI file entries remain.** The last one,
`ui/markdown_preview/inline_footnotes.rs`, retired when that module became the
Markdown preview workflow's `ui/markdown_preview/policy.rs`.

When pure policy relocates, the change must prove mutation parity: run
`invowk cmd mutants diff` for the relocated logic and record the before/after
generated and killed mutant counts. A relocation that stops generating mutants
is a coverage regression, not an acceptable consequence of the move.

Do not add broad GTK widget modules to the default mutation scope. GTK adapters
stay out of scope because they are not policy modules, not because they sit
under `ui/`. Widget construction, signal wiring, focus behavior, dialogs, file
choosers, and live allocation behavior belong in
`scripts/run-widget-tests.sh`, where the harness owns Mutter, D-Bus, renderer
settings, retries, and warning filtering.

### Harness code is excluded, measured from the tool

Kani harness modules are verification code: each is declared
`#[cfg(kani)] mod kani_proofs;`, so the test builds cargo-mutants runs never
compile it and every mutant in it would be reported as missed.
`exclude_globs` removes `crates/**/kani_proofs.rs` and
`crates/**/kani_proofs/**` by name. The exclusion is proved from the tool, not
from the config: at `848f94f8` (`measure-proof-strength-with-mutation`),
`cargo mutants --list --workspace` gives **6,378** mutants with both globs
removed from a copy of the config and **5,972** with them, a drop of exactly
the **406** harness-file mutants (297 in `services/draft_service/kani_proofs.rs`,
56 in `model/editor_memory/kani_proofs.rs`, 33 in
`services/filesystem/write_protocol/kani_proofs.rs`, 20 in
`services/draft_service/set_aside_retention/kani_proofs.rs`; the `ui/**`
harnesses sit outside `examine_globs` already). No listed name contains
`kani_proofs`, and every production file's count is identical in both lists.
The directory glob matches nothing yet (it removes 0); it keeps a harness
module's future child files out of scope, and `invowk cmd check kani-shards` requires
every `kani_proofs/` directory to sit beside the `cfg(kani)`-gated
`kani_proofs.rs` that declares it (rule 9 of `invowk cmd check workflow-boundaries`
checks that gate).

## Local Setup

Install the tools once:

```sh
cargo install --locked cargo-mutants --version 27.0.0
curl -LsSf "https://get.nexte.st/0.9.151/linux" | tar zxf - -C "${CARGO_HOME:-$HOME/.cargo}/bin"
```

The wrapper checks for both binaries before running.

## Commands

Use the `invowkfile.cue` targets for day-to-day work:

```sh
invowk cmd mutants smoke
invowk cmd mutants diff
invowk cmd mutants full
invowk cmd mutants list
```

Those call `scripts/run-mutants.sh` in **mirror mode** (`MUTANTS_MIRROR=1`),
which centralizes flags and safety checks. On a workstation shared by agents,
start them as `scripts/heavy.sh --envelope 36G -- invowk cmd mutants smoke` (the
envelope equals `MUTANTS_MEMORY_MAX`): the run's memory scope is then
admitted against the envelope, and `heavy.sh --mem none` is refused at once
(`.agents/rules/verification-runs.md`, "Shared-machine agent work"). Useful environment overrides:

```sh
MUTANTS_TIMEOUT=600 invowk cmd mutants full
MUTANTS_SMOKE_FILE=crates/lushtext-model/src/document_scale.rs invowk cmd mutants smoke
MUTANTS_BASE=origin/main invowk cmd mutants diff
MUTANTS_LOCAL_JOBS=1 MUTANTS_SHARD=0/4 invowk cmd mutants full   # one slot running one shard
MUTANTS_LOCAL_JOBS=2 MUTANTS_TEST_THREADS=3 MUTANTS_BUILD_JOBS=3 invowk cmd mutants full   # override local parallelism
```

### Mirror slots

A local run never mutates the checkout and never copies it to a scratch
directory. It syncs the checkout's tracked and untracked, non-ignored files,
uncommitted edits included, into **slots** under the build cache root
(`scripts/build-cache.sh root`, by default `~/.cache/lushtext-build`):
`mutants/slot-1`, `slot-2`, `slot-3` (`MUTANTS_POOL_SIZE`). Each slot has its
own `src/`, `build/` and `target/`, and runs `cargo mutants --in-place` from
`src/`. The sync rewrites only files whose bytes differ, so a warm slot
rebuilds just the workspace members that changed and no dependency; the slot's
first use is a cold build. A file an interrupted run left mutated in a slot is
restored by the next sync. Copy mode used to cold-build every scratch copy
(5.2 GB written each) into a new `~/.cache/cargo-build/<hash>` directory that
nothing deleted.

- **Slots.** The pool is shared by every checkout on the host. A run takes up
  to `MUTANTS_LOCAL_JOBS` (default 3) free slots without waiting; if none is
  free it exits **75** and names each holder's PID and checkout. Retry later,
  or with `MUTANTS_LOCAL_JOBS=1`. Runs from different checkouts in one slot
  simply resync. A slot whose `build/` plus `target/` grew past
  `MUTANTS_SLOT_MAX_GIB` (default 24) is emptied first.
- **Sharding, not jobs.** cargo-mutants refuses `--in-place` together with
  `--jobs`, so N slots run `--shard 0/N` … `--shard N-1/N` side by side, and
  their reports are merged into the checkout's `mutants.out` (previous report
  in `mutants.out.old`). Each slot's logs and diffs are under `log/slot-<k>/`
  and `diff/slot-<k>/`, with one `baseline.log` per slot. `MUTANTS_SHARD` works
  only with one slot.
- **Exit status.** A failure status of any slot wins; otherwise 3 if any mutant
  timed out, else 2 if any was missed, else 0, as cargo-mutants itself decides.
- **No sccache churn.** Slots compile workspace crates without the compiler
  cache (`RUSTC_WORKSPACE_WRAPPER=<root>/mutants/rustc-passthrough.sh`), so a
  mutant never enters the shared sccache. They keep incremental compilation,
  in their own build dirs: without it a mutant's build took 2.2x as long
  (design D3 of `reduce-build-disk-writes`). `MUTANTS_SLOT_INCREMENTAL=0`
  turns it off for a run.

`invowk cmd mutants smoke` is the fast sanity check for tool installation, config parsing,
and timeout behavior. It runs its one file with `--no-config`, so the
`exclude_re` entries do not apply. On its default file it therefore reports
the two `markdown_chunked_cap` mutants in the `cfg(not(test-utils))` arm as
missed: the workspace test build never compiles that arm, and every
config-driven lane excludes the pair. `invowk cmd mutants diff` creates a diff against `origin/main` when
no diff file is supplied and filters mutants to changed hunks. `invowk cmd mutants full`
runs the configured deterministic scope and can be sharded with `MUTANTS_SHARD`.
`mutants-list` prints the configured candidates without running tests.

### Proof strength (Kani as the oracle)

cargo-mutants can only use `cargo test` or nextest as its oracle, so the
Kani-checked modules have a second lane, `scripts/proof-strength.py`, which
applies each mutant itself and runs the module's Kani harnesses against it.
The mutant-to-harness table is `ORACLES` in `scripts/kani-shards.py`, beside
the shard table, and `invowk cmd check kani-shards` checks it.

```sh
invowk cmd kani proof-strength-list                                   # population, floor, harness order; verifies nothing
invowk cmd kani proof-strength                                        # every oracle module, both arms, then the report
invowk cmd kani proof-strength --module crates/lushtext-services/src/filesystem/write_protocol.rs
invowk cmd kani proof-strength --tier ci                 # the cheap harnesses only
invowk cmd kani proof-strength --arm kani PROOF_STRENGTH_SHARD=0/4
./scripts/proof-strength.py report --markdown build/proof-strength.md
./scripts/proof-strength.py report --module-rev <module>=<rev>  # a module measured at an earlier revision
./scripts/proof-strength.py clean                          # remove the disposable worktree
```

- **Isolation.** Every mutant is applied in the disposable detached worktree
  `<checkout-cache>/proof-strength/wt`, in the build cache root
  (`scripts/build-cache.sh checkout-path` names `<checkout-cache>`), at the
  committed revision (`--rev`, default `HEAD`), never in the developer tree,
  so uncommitted edits are neither mutated nor checked. Commit first to
  measure them. Both arms' build directories are pinned inside it, so nothing
  is written into the snapshotted checkout but the results.
- **Population.** Both arms list through the repository config with
  `examine_globs` narrowed to the one module, so the calibrated `exclude_re`
  entries apply and the whole-scope field-deletion floor (reported separately,
  from a `--re` listing through the unmodified config, and `n/a` when that
  listing reaches none of the module's own mutants, so cargo-mutants alone
  decides default-scope membership) is not run. An oracle may be scoped to named functions
  (`functions` in `ORACLES`) when its harnesses cover only part of a large
  module; the rest is counted as outside the oracle, not as survivors.
- **Kani arm.** Harnesses run cheapest first and stop at the first failure;
  cheap harnesses share one `cargo kani` invocation. Each harness has a
  timeout of three times its baseline seconds (at least a minute). A harness
  whose baseline symbol table does not name the mutated function is skipped,
  because its program is unchanged (never for a constant or a `const fn`).
  Classes: killed (with `should_panic` kills flagged), vacuity (a baseline
  cover became unsatisfiable), timeout, unviable, and survived. Only killed
  counts as a kill.
- **Tests arm.** cargo-mutants over the same module with
  `lushtext-ui/property-tests` and `gtk-lush-widgets/property-tests` enabled
  (the default lane omits them, but the property suites are the tests-side
  counterpart of the proofs), run
  `--in-place` inside the clean worktree, serially and without `--jobs`
  (cargo-mutants refuses it with `--in-place`), with
  `target/tests-build`/`target/tests` pinned in the worktree (incremental, as
  in the slots), workspace crates out of sccache, and each test process
  under the per-test address-space limit. An interrupted mutant is discarded by
  the next run's `git checkout --force`.
  `report` joins the arms on the mutant name and refuses to join across
  revisions or cargo-mutants versions.
- **Resume.** One JSON result per mutant under
  `target/proof-strength/results/<rev>/`; a restart with the same revision and
  oracle entry skips finished mutants. A `ci`-tier survivor is re-opened by an
  `all`-tier run, which runs only the harnesses it has not met. `PROOF_STRENGTH_TIER=ci`
  is the default in both `invowkfile.cue` and `scripts/proof-strength.py`; passing
  `--tier all` over modules with `local`-tier harnesses in the Kani arm without
  `--shard` is refused unless `PROOF_STRENGTH_ALLOW_UNSHARDED_LOCAL=1` is set
  (for single-purpose unsharded runs).
- **Cost.** The Kani arm runs one CBMC at a time and never overlaps the tests
  arm. The `local` tier (the slice-loop, shell-loop, editor-memory, and
  journal harnesses) can cost tens of minutes per surviving mutant and stays
  local-only. Before each Kani run and each tests arm the driver waits for
  14 GiB of available memory, and it caps each Kani run at 12 GiB of address
  space (`PROOF_STRENGTH_MIN_AVAILABLE_GIB`, `PROOF_STRENGTH_MEMORY_LIMIT_GIB`).
  `invowk cmd kani proof-strength` runs the whole driver inside one 16G capped scope
  (`PROOF_STRENGTH_MEMORY_MAX`), and the tests arm builds with 4 jobs and runs
  nextest on 2 threads (`PROOF_STRENGTH_TESTS_BUILD_JOBS`,
  `PROOF_STRENGTH_TESTS_THREADS`): at 8 and 8 its `property-tests` build
  outgrew a 12G cap. The Kani arm is serial within one run; to use the
  host-wide budget, run shards of it in parallel, each with its own worktree:
  `PROOF_STRENGTH_ARM=kani PROOF_STRENGTH_SHARD=1/3
  PROOF_STRENGTH_WORKTREE="$(scripts/build-cache.sh checkout-path)/proof-strength/wt1" invowk cmd kani proof-strength`,
  and likewise `2/3` and `3/3`. Run the tests arm once, unsharded: its
  cargo-mutants output directory is shared. A relative
  `PROOF_STRENGTH_WORKTREE` resolves against the current directory (the
  repository root under `invowk`), so `target/proof-strength/wt1` would put a
  Kani build tree back into the snapshotted checkout; point it at the cache as
  above. The driver only reuses or removes a worktree it created (one under
  `<checkout-cache>/proof-strength/` or `target/proof-strength/`, or one
  carrying its marker in the worktree's git directory); it refuses any other
  checkout rather than
  force-checking it out. Shared state files (`baseline.json`, `report.json`,
  the derived configs) are replaced whole, so a parallel shard never reads a
  half-written one.
- **Earlier revisions.** `--module-rev MODULE=REV` reports a module from the
  results of an earlier revision when its shipped source is unchanged since:
  the check ignores top-level `#[cfg(test)] mod … { … }` blocks, because
  cargo-mutants never mutates test code. Any other edit refuses the join, so
  re-measure both arms.
- **Placement.** Local only, decided from the first measurement
  (2026-10-10): the `ci` tier alone is about 4 hours of local Kani time,
  about 7 runner hours, more than twenty 25-minute shards per dispatch. The
  per-module figures, the triage of every survivor, and the harnesses it led
  to are in "Proof strength (N9)" in `docs/next/formal-verification.md`.

## Local Parallelism

cargo-mutants is serial by default — one mutant builds and tests at a time.
The local Invowk commands (`invowk cmd mutants smoke`, `invowk cmd mutants diff`, `invowk cmd mutants full`)
run the whole pass inside one memory-capped scope (`MUTANTS_MEMORY_MAX`,
default `36G`, no swap, through `scripts/with-memory-cap.sh`, admitted into the
host-wide `user-lushtext-heavy.slice` under the user manager's `user.slice`), so memory, not the core count, sets their
parallelism. Each cargo-mutants job is a full cargo build plus its own nextest
processes, so the defaults are:

- `MUTANTS_LOCAL_JOBS=3` — three mutants at a time;
- `MUTANTS_LOCAL_BUILD_JOBS=4` — bounds each job's build via `CARGO_BUILD_JOBS`;
- `MUTANTS_LOCAL_TEST_THREADS=4` — bounds each job's nextest.

These fit the 36G scope and the 16-core affinity. On 2026-10-20 runs at 6–8
build jobs and 8–12 test threads inside a 12G cap were OOM-killed. A mutant
whose test was OOM-killed reads as **caught**, so a run whose scope hit its cap
is discarded and rerun at the defaults. Override a knob inline for one measured
run, never as a new default.

**Per-test address-space limit.** A runaway mutant is now stopped alone, before
it reaches the scope cap. Every test process runs through a Cargo target runner,
`scripts/test-address-space-runner.sh`, which sets `RLIMIT_AS` to
`LUSHTEXT_TEST_ADDRESS_SPACE` (`4G` by default, set in `scripts/mutants-bench-fuzz.sh` from
the measurement in
`openspec/changes/archive/2026-11-15-reduce-build-disk-writes/evidence/address-space.md`: twice
the smallest power-of-two GiB at which the unmutated baselines pass) and execs
the test. rustc, the linker, build scripts, nextest and cargo-mutants are not
limited; the proof-strength tests arm uses the same runner. The unmutated
baseline runs under the limit first, so a limit too small for the real tests
stops the run before any mutant.

After the run, `mutants.out/address-space-caught.txt` lists every caught mutant
whose log shows an allocation failure (`memory allocation of N bytes failed`,
GLib's `failed to allocate N bytes`, `failed to spawn thread`, `Cannot
allocate memory` / `ENOMEM` / `os error 12`), and the run prints the count.
**Triage each one.** The mutant is still caught: the unmutated code passes under
the same limit, so unbounded growth is a behaviour change the tests detected.
But, as for any kill that is not an assertion, confirm the test that failed
would also have caught a bounded version of the defect; if only the limit
caught it, tighten the test (the progress check in the paragraph below is the
pattern). A run with such mutants is not discarded.

**A test loop that cannot fail on lack of progress is a memory hazard under
mutation.** The thread counts were not the whole cause of those kills. Per-test
peak RSS on the unmutated tree is at most 171 MB (all 2,185 non-widget tests
measured one at a time under `/usr/bin/time`; the largest is
`search_backup::tests::incremental_journal_over_the_retained_memory_cap_is_inactive`).
But two `document-scale-policy` test helpers, `breaks` in
`model/paragraph_boundary.rs` and `breaks_of` in
`model/paragraph_profile_watch.rs`, collected paragraph breaks in a
`while let Some(..) = next_paragraph_break(..)` loop that pushed before checking
that the break advanced. A mutant whose break does not advance
(`next_start: index + 1` with `index * 1`) turned eight tests into unbounded
`Vec` growth: at least 2.1 GB each in 8.5 s under a 3 GiB address-space
limit, which matches the 4.5 GB test process killed at 12:35 during a
`paragraph_boundary.rs` mutation run without one. Each helper now
asserts progress first, and the same eight tests fail in 0.02 s at 33 MB. A
test loop that collects while it walks the code under test must check that it
advances before it stores anything.

CI deliberately does not use this. The mutation workflow calls
`scripts/run-mutants.sh` directly and leaves `MUTANTS_JOBS` unset, so the small
sharded runners keep cargo-mutants' serial default; cross-machine fan-out there
comes from `MUTANTS_SHARD`, not local jobs.

The wrapper intentionally does not pass `--features property-tests`. The
dedicated property target runs through `invowk cmd test prop` so generated cases do
not multiply by every mutant.

## In-Place Safety

CI uses `--in-place` because the checkout is disposable and a separate nextest
baseline has already passed. Local runs through the `invowkfile.cue` are in place in a
mirror slot, never in the checkout (above). If you call
`scripts/run-mutants.sh` directly without `MUTANTS_MIRROR=1` and set
`MUTANTS_IN_PLACE=1` outside CI, it mutates the checkout itself and refuses to
run unless the worktree, index, and untracked-file set are clean.

Use a clean checkout or a disposable worktree for local in-place experiments:

```sh
git worktree add ../lushtext-mutants HEAD
cd ../lushtext-mutants
MUTANTS_IN_PLACE=1 MUTANTS_BASELINE_SKIP=1 ./scripts/run-mutants.sh full
```

## CI Behavior

The mutation workflow has two lanes:

- Pull requests run non-widget `cargo nextest run --workspace`, generate a full
  history diff against the PR base, then run changed-code mutation with
  `--baseline=skip`.
- Scheduled and manual runs first prove the same non-widget baseline, then run
  the configured full scope in shards. The full-scope lane starts report-only
  so survivor backlog is visible without blocking unrelated work.

Every mutation job uploads `mutants.out` when it exists. Those directories are
ignored locally because they contain generated diffs, logs, and JSON outcome
data.

The mutation workflow also intentionally omits `lushtext-ui/property-tests`.
The separate CI property-test job proves generated-input invariants without
folding that cost into cargo-mutants.

## Initial Calibration

The first local full-scope calibration on June 1, 2026 ran all four shards with
`cargo-mutants 27.0.0` and `MUTANTS_BASELINE_SKIP=1`. The pre-adjustment scope
selected 1,518 mutants and finished with:

| Shard | Total | Caught | Missed | Unviable | Timed out |
|-------|-------|--------|--------|----------|-----------|
| `0/4` | 380 | 205 | 142 | 33 | 0 |
| `1/4` | 380 | 210 | 127 | 43 | 0 |
| `2/4` | 380 | 144 | 189 | 47 | 0 |
| `3/4` | 378 | 165 | 189 | 24 | 0 |
| **Total** | **1,518** | **724** | **647** | **147** | **0** |

The largest missed clusters were:

| File | Missed mutants | Ratchet direction |
|------|----------------|-------------------|
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` (then `ui/editor_page/minimap.rs`) | 215 | Geometry and marker-color helper assertions |
| `crates/lushtext-services/src/editor_io.rs` | 74 | Lossy preview, line ending, file health, and encoding-analysis assertions |
| `crates/lushtext-ui/src/ui/markdown_preview/policy.rs` (then `ui/markdown_preview/inline_footnotes.rs`) | 49 | Scan-plan, delimiter, escape, and lowered-output tests |
| `crates/lushtext-services/src/file_tree.rs` | 8 | Bounded-scan telemetry assertions: `examined_entries`, `peak_retained_entries`, `peak_retained_bytes`, and `error` on the published `DirectoryScan` |
| `crates/lushtext-services/src/draft_service.rs` | 5 | Orphan-cleanup continuation assertions: `retained`, `failures`, `next_manifest_offset`, and `directory_wrapped` on the published plan and outcome |
| `crates/lushtext-services/src/palette/index.rs` | 26 | Index construction, root interning, recursion cap, and path filtering tests |
| `crates/lushtext-model/src/encoding.rs` | 24 | Table tests for IDs, labels, BOM policy, display, and mode parsing |
| `crates/lushtext-services/src/local_history_service.rs` | 23 | Availability, snapshot lifecycle, and pruning tests |
| `crates/lushtext-services/src/bookmark_service.rs` | 23 | Sidecar delete, move, root matching, and list-workspace tests |
| `crates/lushtext-services/src/notifications.rs` | 20 | Progress, expiry, dismiss, and inline-view reducer tests |

Calibration also found that `crates/lushtext-ui/src/ui/window/tabs.rs`
produced 40 missed mutants dominated by `LushtextWindow::...` GTK adapter
methods. That file was removed from the default mutation scope rather than
excluded by a broad pattern; tab behavior stays in the widget harness until
smaller pure tab policy helpers are extracted. After that correction,
`scripts/run-mutants.sh list` reported 1,431 configured mutants.

The calibration **comment** recording that decision has since been retired from
`.cargo/mutants.toml`. It named a file the current `examine_globs` never selects
— `ui/window/tabs.rs` was neither a `policy.rs` nor a hand-listed entry — so it
documented a decision the configuration was not implementing, and a reader could
not tell it from a live exclusion. The ratchet record above is the durable home
for the finding; the configuration no longer restates it.

**And the premise has since been overtaken, which is the better outcome.**
`ui/window/tabs.rs` no longer exists: slot 7b migrated `WFR-TAB-STRIP` into
`ui/window/tab_strip/`, and the *"smaller pure tab policy helpers"* that
paragraph was waiting for are now `ui/window/tab_strip/policy.rs` — the
pinned-segment invariant and every target-eligibility, move-bound, label, and
status-message rule that follows from it. The convention reaches it by name:
**46 mutants generated, 46 caught, 0 survivors**, a gain from zero. The GTK
adapter methods that dominated the 40 missed mutants are in `close_execution.rs`
and `surfaces.rs`, which are correctly outside the scope for not being policy
modules — not by exclusion, but because the scope is decided by name.

On June 2, 2026, the minimap cluster was ratcheted separately. The
non-widget-only focused slice for the then-live
`crates/lushtext-ui/src/ui/editor_page/minimap.rs` moved from 215 missed
mutants to 86 after adding deterministic tests for minimap policy constants,
availability priority, wrapped-layout size policy, line-budget scanning,
long-line warning lines, marker bounds, lane widths, lane positioning, and the
light/dark marker palette. The remaining 86 survivors were classified as:

- `LushtextEditorPage::...` GTK adapter methods already covered by the widget
  harness for visibility, settings, marker counts, search/bookmark/modified
  markers, long-line toggles, Focus Mode, and too-large feedback.
- Mapped `GtkSourceMap` geometry and Cairo drawing functions whose observable
  contracts are asserted by widget projection tests, while their pure math and
  color helpers remain in the mutation scope.
- Five equivalent `fit_marker_bounds` exact-boundary mutants that produce the
  same final clamped marker bounds or mutate unreachable post-clamp states.
  (History: `fit_marker_bounds` was retired by `bin-minimap-markers-per-row`.
  The integer marker row binning that replaced it carries three equivalent
  exclusions, all in `expanded_run`, the integer twin of
  `expanded_to_min_height`, excluded for the same reasons; its changed-code
  run, 63 mutants, killed every other one after a test pinning that adjacent
  rows coalesce before growing. That run also found the minimap policy's three
  line-anchored entries stale since before the change and re-keyed them.)

Those minimap leftovers were captured as narrow documented exclusions in
`.cargo/mutants.toml`.

**Superseded on August 28, 2026 by the minimap workflow migration.** The history
above is kept because it is the ratchet's own record, but the configuration it
describes no longer exists, and two of its statements had already stopped being
true before the migration read them:

- The hand-listed `examine_globs` entry naming `ui/editor_page/minimap.rs`
  **retired** rather than moving. It was a path-keyed scope entry that existed
  only because pre-convention pure logic sat outside a naming convention; the
  migration extracted that logic into
  `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs`, which the default
  scope reaches through `ui/**/policy.rs`. The GTK adapter beside it is now
  legitimately out of scope for not being a policy module — the first and second
  bullets above describe exactly the adapter and drawing mutants that
  retirement removes from the lane.
- **Slot 7a brought six modules into the convention, and four of them were never
  on the census's relocation candidate list.** `ui/window/print/policy.rs` (3
  mutants), `ui/search_bar/policy.rs` (36), `ui/window/notifications/policy.rs`
  (11), and `ui/window/encoding/policy.rs` (32) are all **gain from zero**: their
  rows were recorded as owning `none` pure policy, the decisions were interleaved
  with GTK calls, and none of it had mutation coverage. Configured total
  **5,216 → 5,381**: **+82** from those four, **+81** from the `adaptive_shell`
  rename, and **+2** net from the preview module — it gained 12 when the facade
  migration moved this workflow's fuzz and property entry points into it, and 10
  of those 12 are excluded (below). Pure mutation-scoped policy modules
  **11 → 17**.
- **"Unkillable by construction" is a distinct exclusion reason from
  "equivalent", and slot 7a needed it for the first time.** Ten of the preview
  module's twelve gained mutants sit in items behind
  `#[cfg(any(feature = "property-tests", feature = "fuzzing"))]`. The default lane
  deliberately runs with neither feature, so that code is **not compiled** and no
  mutation of it can change any test result. Listing them without excluding them
  reports permanent survivors no test could ever kill, which is worse than noise:
  it makes the ratchet's survivor count meaningless for that file. Exclusions for
  this reason must say so explicitly rather than borrowing the word "equivalent",
  because the remedy is different — an equivalence is re-triaged when constants
  move, whereas this one is re-triaged only if the lane's feature set changes.
- **Aggregate mutant counts hide mixed findings; enumerate before concluding.**
  That same "+12" contained two unrelated things. Ten were the accounting artifact
  above. The other two belonged to `inline_footnote_limited_plan`, which is **real
  production policy with three production callers** and had been filed under the
  module's "Fuzzing and property-test entry points" banner — whose comment
  asserted that fuzz and property tests were its only callers. Its survivor
  (`delete field source_bytes`) was a genuine untested production contract: the
  function exists to publish the refused source size next to the limit, and
  nothing asserted it. Fixed by relocating the function above the banner,
  correcting the banner comment, and adding
  `the_inline_footnote_limited_plan_reports_the_source_size_it_refused`. The
  finding is only visible from the per-mutant list; the file-level total looked
  like one uniform gain.
- **Retiring an exclusion beats narrowing one, and an extraction made for
  exclusion granularity can make the exclusion unnecessary.** Slot 7a extracted
  `properties_inner_split_width` purely so a non-binding-floor equivalence could be
  excluded at function granularity instead of swallowing an observable neighbour.
  A later run then surfaced a *different* operator on the same function — whole-body
  replacement with `-1.0`, which the operator-specific exclusion did not name — and
  it survived for the same reason: every mutation of that width is invisible
  *through its caller*, because the floor it feeds is non-binding and a mutated
  width only makes the floor less binding. Rather than widen the exclusion (which
  would have swallowed `replace - with /`, a killable mutant), the extracted
  function was given a **direct contract test**. A named pure function has a
  contract of its own, and asserting it killed all five mutants at once. The
  exclusion was deleted. Prefer this: a justified exclusion must be re-justified
  every time either constant moves, whereas a contract test fails on its own.
- **`scripts/run-mutants.sh diff <path>` used to silently substitute a different
  scope when `<path>` did not exist.** `ensure_diff_file` treats a missing file as
  a request to *create* one from `git diff origin/main...` — a **three-dot** range,
  which the rules already warn working-tree edits are invisible to. So a typo, or
  a diff whose generating command did not run, did not fail: the run proceeded
  against an unrelated scope and reported a clean-looking summary. Slot 7a hit this
  and nearly recorded the result as its verification; the only reason it was
  caught is that the survivor named a file (`ui/sidebar/policy.rs`) that was not in
  the intended set. **Closed in slot 7a:** an explicitly passed diff path must now
  exist and be non-empty, and a hunkless diff fails instead of exiting 0. The
  generating behavior remains for the *default* path, so the discipline still
  applies there: **`test -s` the diff file before invoking the runner, and check
  that the survivor paths belong to the files you scoped.** A mutation summary is
  only evidence about the diff it actually consumed.
- **`MUTANTS_RE` does not filter every mutant class, so a focused run's summary
  line is not a statement about the functions you named.** Measured on the pinned
  cargo-mutants 27.0.0: `--re zzz_no_such_symbol_zzz` — a regex matching nothing —
  still selects **35** mutants, which is exactly the number of
  `delete field <field> from struct <T> expression` mutants in the configured
  scope. That operator class is included unconditionally. The arithmetic closes
  exactly and is worth reproducing before trusting a focused figure:
  `--re properties_inner_split_width` selected **40** (35 + its 5), and
  `--re 'inline_footnote_limited_plan|properties_inner_split_width'` selected
  **41** rather than 42, because one of `inline_footnote_limited_plan`'s two
  mutants *is* a `delete field` mutant already inside the 35.
  **Consequence:** a focused run that reports "13 missed" may have zero survivors
  in the functions you scoped. Always filter `mutants.out/missed.txt` by the
  **file paths you intended** rather than reading the summary line — the same
  discipline the diff-path trap above already requires. This is the third
  scope-silently-differs-from-intent trap in this lane; treat any mutation figure
  as evidence only about the mutant list you verified, not about the command you
  believed you ran.
- **A `--in-diff` caveat worth knowing before scoping a run.** A **rename appears
  in a diff as a whole-file delete plus a whole-file add**, so `--in-diff` over a
  diff that contains a renamed file mutates that file's *pre-existing* logic too.
  Slot 7a's first attempt measured 347 mutants where the newly-in-scope figure was
  160; rescoping the diff to only the newly-written modules reproduced 160 exactly.
  Scope the diff to the files whose *logic* changed, not the files whose *paths*
  changed. Note the qualifier: with git's rename **detection on**, a pure rename
  produces no content hunks at all, so this trap needs a rename *plus* content
  changes in the same file — which is exactly what a role-assigning migration
  produces. In slot 7a's case the preview module had both, and only **12** of its
  187 mutants were genuinely new logic.
- The hand-listed entry naming `ui/markdown_preview/inline_footnotes.rs`
  retired on the same precedent when that module became
  `ui/markdown_preview/policy.rs`. Unlike the minimap case this was a **rename
  rather than an extraction**, so the entry *did* select the file beforehand and
  the relocation is a **parity claim rather than a gain from zero** — but the
  module's final count is **not** that parity figure, and conflating the two
  produced a published error worth recording. Measured from
  `scripts/run-mutants.sh list`: the module generated **175** mutants before the
  rename and **175** immediately after, then **gained 12** when the facade
  migration moved this workflow's fuzz and property entry points into it, ending
  at **187**. Report them separately: **175 relocated, 12 gained**. A
  "175 before, 175 after" claim was published from the pre-gain measurement and
  was false by the time it shipped.

  **Verify a re-key by direct measurement, not by an unchanged total.** The
  unchanged-total argument is valid only while nothing else about the file
  changes, which is precisely the assumption that failed here. The six calibrated
  entries were instead confirmed by removing them and re-listing: **210** mutants
  without them, **187** with, so all six match real generated mutants and suppress
  **23** between them.

  **An `exclude_re` entry with no function anchor can swallow a killed mutant.**
  Slot 7a's documented equivalence for the properties-fraction floor was first
  written against the enclosing `effective_properties_fraction`, where its `.*`
  matched **two** `- with +` mutants: the intended non-binding-floor one *and* the
  `remaining_fraction` subtraction one line above, which is observable and is
  killed. Measured 78 without the entry, 76 with — two suppressed, not one. The
  fix was to extract `properties_inner_split_width` so the entry anchors on a
  function containing exactly the one mutant it is justified for: now **81**
  without, **80** with.
- The 14 minimap `exclude_re` entries naming **66 methods** were reduced to
  **4 entries naming 0 methods**, all of them re-verified against a mutant the
  tool actually generates. Of the retired ones, **seven named method names had
  zero definitions anywhere in the tree** — `apply_minimap_width_from_settings`,
  `wrapped_minimap_layout_exceeds_budget`,
  `buffer_has_line_exceeding_char_budget`, `collect_long_line_warnings`,
  `line_top_in_strip`, `line_bottom_in_strip`, `buffer_y_to_strip_y` — and
  **four entries were anchored to a literal `line:column`** (`minimap.rs:2046:55`,
  `:2047:21`, `:2054:16`, `:2058:19`) that source edits had long since moved, so
  they matched **no generated mutant**, while the four mutants they were written
  for still existed and were therefore unprotected.
- The third bullet above says "five equivalent `fit_marker_bounds` mutants", and
  the four entries that encoded that claim are now **deleted rather than
  re-keyed**. Their recorded reason — "the same final clamped bounds after the
  minimum-height expansion settles" — stopped describing the mutants they matched
  once that expansion was extracted into a shared `expanded_to_min_height` helper,
  which is where the two surviving boundary claims now live, one mutant each. The
  extraction was the response to a real constraint: scoping the equivalence claim
  to either caller would have swallowed mutants the run had **caught**, in those
  functions' unrelated reject-outside and non-empty guards, and broadening a
  gate's reach is a weakening rather than a re-key.
- **All 12 survivors from the migration's first full run were triaged to zero.**
  Nine were killed by tests — three of them on a predicate that had come out of
  the GTK adapter with no unit assertion at all — and the remaining shapes were
  removed by the extraction above, which also exposed a `.min(upper - lower)` cap
  as dead code and deleted a survivor outright rather than documenting it as
  equivalent. Final scope for the file: **412 generated / 406 caught / 0 missed /
  6 unviable**.

The lesson generalized into `openspec/specs/mutation-testing/spec.md`: an
`exclude_re` entry anchored to a `line:column` or to a symbol name is re-verified
against a real generated mutant whenever its file is touched, and an entry
matching nothing is deleted rather than carried. A stale exclusion is not inert —
it is a recorded equivalence claim that no longer protects the mutant it names.

After the remaining model, service, palette, search, persistence, and
Markdown-footnote survivors were ratcheted with focused deterministic tests,
the June 2, 2026 full-scope sharded run selected 1,313 configured mutants and
finished cleanly:

| Shard | Total | Caught | Missed | Unviable | Timed out |
|-------|-------|--------|--------|----------|-----------|
| `0/4` | 329 | 299 | 0 | 30 | 0 |
| `1/4` | 329 | 292 | 0 | 37 | 0 |
| `2/4` | 328 | 281 | 0 | 47 | 0 |
| `3/4` | 327 | 311 | 0 | 16 | 0 |
| **Total** | **1,313** | **1,183** | **0** | **130** | **0** |

The scheduled/manual full-scope lane can be ratcheted from report-only to a
blocking gate once the CI runtime budget is accepted.

## Triage Policy

Start from `mutants.out/outcomes.json`, then inspect the per-mutant log and diff.
Classify each survivor:

- **Missed behavior:** add or tighten a deterministic test. Prefer unit tests
  near model and service code. For GTK behavior, move pure decision logic behind
  a deterministic helper before testing it.
- **Equivalent mutant:** the mutation does not change observable behavior.
  Prefer no exclusion when the survivor count is small; otherwise add a narrow
  `exclude_re` or `exclude_globs` entry with a reason in `.cargo/mutants.toml`.
- **Unviable mutant:** the mutation is outside the intended scope, flaky under
  the non-widget runner, or better covered by the widget harness. Exclude only
  the smallest stable path or pattern.
- **Timeout:** first check whether the baseline test is too broad or blocked.
  Increase `MUTANTS_TIMEOUT` only when the test is legitimately slow and stable.

Verification and fixture code is out of scope by name, not by survivor:
`crates/**/kani_proofs.rs` and `crates/**/kani_proofs/**` (Kani harness
modules and their child files, compiled only under `cfg(kani)`, so no build
cargo-mutants runs compiles them and no test can kill their mutants) and the
two fixture modules, `services/filesystem/fixture.rs` and
`services/draft_service/fixture.rs`. When first added, excluding them removed
172 mutants (6,001 to 5,829): 171 in harness code and 1 in the draft-body
fixture. See Scope for the current harness figures.

`verify-shell-conformance-against-proven-cores` added the same treatment for
its verification code: the shared environment models
(`write_protocol/disk_model.rs`, `draft_service/journal_model.rs`), the
conformance tap (`services/filesystem/backend_tap.rs` and `backend_tap/**`:
109 mutants in the active tap, 2 in the shipping build's inert entry points,
which the lane's `test-utils` build never compiles) and the drivers
(`services/conformance/**`, 133). The same change re-keyed the line-anchored
`sys.rs` and `durable_write.rs` exclusions, several of which were already
stale on `main`, to the `cfg(not(unix))` twins (and the documented
durability-only and best-effort wrappers) they always meant, and retired two
whose fallbacks generate no mutant any more: `invowk cmd mutants list` lost exactly
those 26 `sys.rs` mutants (and gained the 2 of the new tapped openers) and the
non-Unix `MetadataPlan` ones in `durable_write.rs`.

**The three `replace/apply.rs::process_file` survivors** that
`apply-verification-altitude-redesigns` recorded (its line anchors 649, 689
and 691) needed code between two actions of one file's protocol, which only
the conformance tap's before-action hook reaches. Two tests in
`content_search/replace/tests.rs` kill them:
`a_same_size_change_before_the_body_write_is_caught_by_pass_a` (`||` to `&&`
in pass A's facts check) and
`a_cancel_before_a_body_write_that_fails_early_cancels_the_run` (`||` to `&&`
and the deleted `!` in the cancelled test). Focused run on 2026-11-19 (path
and anchors updated post-Onda-2),
`scripts/heavy.sh --envelope 36G -- env
MUTANTS_SMOKE_FILE=crates/lushtext-services/src/content_search/replace/apply.rs
'MUTANTS_RE=apply\.rs:(656:59|696:25|698:32):' invowk cmd mutants smoke` (the
mutants' current anchors): 3 mutants, 3 caught, 0 missed.

Do not silence a survivor just because the current test suite misses it. The
preferred ratchet is tests first, small deterministic extraction second, narrow
documented exclusion last.

## Relation to Other Gates

- `cargo nextest run --workspace` remains the baseline for non-widget Rust tests.
- `invowk cmd test prop` runs bounded property tests for pure deterministic invariants.
- `scripts/run-widget-tests.sh --headless --retries 1` remains the GTK behavior
  gate for display-server-sensitive code.
- `cargo bench -p lushtext-ui --features test-utils --no-run` still compile-checks performance
  harnesses without requiring a full benchmark run.
- `cargo fmt`, Clippy, rustdoc lints, and `cargo deny` keep their existing roles.

- `invowk cmd kani` proves the Kani harnesses; `invowk cmd kani proof-strength` measures how
  much of each Kani-checked module those proofs pin, by running the same
  mutants against the harnesses and against the tests. It is a measurement
  lane, not a gate: no kill-rate threshold fails a build.

Mutation testing answers a narrower question: if deterministic production logic
is changed in small ways, do the tests catch it?

Property testing answers a different question: do pure invariants hold across
many generated inputs? Keep the default lanes separate. If a future change
intentionally wants mutation testing to exercise a tiny property, add a new
documented mutation mode or narrow opt-in that passes `--features property-tests`
explicitly instead of changing the default wrapper.
