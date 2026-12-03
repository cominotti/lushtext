---
description: How agents share the workstation (heavy work, measurements, waits) and when to run Kani, proof strength, GTK axioms and timing campaigns — only what a change needs, at the point it is needed
---
<!-- global rule: loaded for every request -->

# Verification Runs

Kani shards, proof-strength mutation, GTK axiom samples and timing campaigns
cost minutes to hours each, and a local run that CI repeats buys nothing. This
rule decides **which** of them a change runs and **when**, and "Shared-machine
agent work" below says how every agent runs heavy work, measurements and waits.
The lanes themselves (memory cap, shard table, budgets) are in
[`build.md`](./build.md), "Formal Verification (Kani)" and "GTK Axioms and
Toolkit Updates".

## Kani

Find what a change touches before running anything. A harness "reads" a
module when it calls its code, directly or through a production function it
drives, so look both ways:

- `scripts/kani-shards.py oracle <module>` names the harnesses whose oracle is
  that module (it errors for a module that is no harness's oracle);
- `grep -rln '<module_name>' crates --include=kani_proofs.rs` finds the
  harness files that reach it through another proven module
  (`paragraph_boundary` is also driven by the `buffer_replacement`,
  `highlight_chunking` and `paragraph_profile_watch` harnesses, which `oracle`
  does not list);
- `scripts/kani-shards.py list` gives each harness's shard and gate.

Then:

- **Pull-request shards** (`gate="pull-request"`) run in CI on every pull
  request and push to `main`; those in the `main` ruleset are required to
  merge. Do not run them locally unless the change edits a harness or a module
  one of them reads, and then only the affected shard.
- **Scheduled shards** (`gate="scheduled"`) run only weekly or by dispatch, so
  a local run is the only evidence before merge. When a change edits a harness
  or a module a scheduled shard reads, run **that shard once**, after the code
  is final (not after every edit), detached so an agent interruption cannot
  kill it (`setsid nohup scripts/heavy.sh --envelope 16G -- invowk cmd kani
  KANI_SHARD=<shard>`; `heavy.sh` also waits for a running timing campaign).
- **No proven module touched:** the spec records "Kani: none (no proven
  module touched)" and no stage runs Kani. Never run every shard locally: a
  full `invowk cmd kani` belongs to the weekly or dispatched CI lane. A GTK bump does
  not touch the proofs, and a Kani version bump is proved by that lane.
- **Review:** a reviewer reruns a shard only when its own fixes touched that
  shard's harness inputs.
- **Shard budgets:** a new or changed shard records its budget from two CI
  runs (`build.md`, "Shard gates and budgets"). **Stage 3 dispatches them as
  soon as its final code is pushed and the pull request is open, and never
  watches them**; it records the run ids in `$H/<change>/kani-dispatch.md`
  and the PR body.
  - A pull-request shard: one dispatch on the branch; the PR's own Kani run
    is the second figure.
  - A scheduled shard: two dispatches that can run at once. `kani.yml`
    cancels an in-progress run of its concurrency group (the PR number or
    the ref), so push the same commit to a twin ref `<branch>-kani-2` and
    dispatch once on each. If the twin push is refused, dispatch once; stage
    4 dispatches the second run when it reads the first as finished.
  - Stage 4 reads the finished runs (`gh run view`) and never waits for one
    while holding `MERGE-LOCK`; what it does with each result, and where the
    figures are written, is in `parallel-agent-work.md`, "Merging".
  - Dispatch again on the final tree when a stage-4 fix or the `origin/main`
    merge touches the harness inputs (found as in the first bullets of this
    section) of a shard whose figure is pending; otherwise the stage-3 runs
    stand.
  - A pending record names its owning change, so the archive cannot forget
    it: `invowk cmd check kani-shards` refuses the archive commit while the figure
    is pending.

## Proof strength

`invowk cmd kani proof-strength` runs only when a change adds or changes harnesses (or
the properties they assert), or when a programme record asks for it:

- When only tests, property suites, or `scripts/proof-strength.py`'s test scope
  changed (and Kani harnesses were already verified via `invowk cmd kani --shard ...`),
  run `PROOF_STRENGTH_ARM=tests` only.
- When the Kani arm is owed, use `PROOF_STRENGTH_TIER=ci` (the default in both
  `scripts/tooling-pins.toml` (`[rust].kani_version`) and `scripts/proof-strength.py`).
- Reserve `PROOF_STRENGTH_TIER=all` for explicit `local`-tier harness audits,
  always sharded (`PROOF_STRENGTH_ARM=kani PROOF_STRENGTH_SHARD=k/n
  PROOF_STRENGTH_WORKTREE="$(scripts/build-cache.sh checkout-path)/proof-strength/wt$k"`)
  with the `tests` arm run once unsharded; unsharded `--tier all` over
  `local`-tier modules is refused unless `PROOF_STRENGTH_ALLOW_UNSHARDED_LOCAL=1`
  is explicitly set.
- Never start `sccache --start-server` inside a transient `scripts/heavy.sh`
  cgroup scope: let the host daemon outlive the scope.

## GTK axioms

- On a GTK, GtkSourceView, Pango, GLib or Libadwaita version change, run
  `invowk cmd gtk-axioms` **first**, before anything else (`build.md`).
- Otherwise run only the samples of the axioms the change adds, edits or newly
  relies on (`invowk cmd gtk-axioms sample --axiom <id> --check`, or
  `scripts/run-gtk-axioms.sh runtimes --only <ids>` inside SDKs).
- On pull requests CI runs the probes on the shipped toolkit and on the
  GNOME 50 floor, and both jobs are required to merge. Both skip probes marked
  slow (`GTK_LUSH_AXIOMS_INCLUDE_SLOW=0`), so a change that adds or edits a
  slow probe runs its sample locally on both toolkits.

## Timing campaigns

- Every timing verdict goes through `scripts/measure.sh`, which takes the
  measurement lock and records the load and top processes before and after
  (the lock protocol below).
- A verdict round drains first and is judged on busy CPUs, not on the
  1-minute load (`parallel-agent-work.md`, "Measurements", and
  `scripts/quiet-gate.py`). When the window stays busy, queue the campaign
  instead of starting it.
- **A change on a timed path states its verdict class in `design.md` before
  any verdict round**, with a reason, and the spec review confirms it. After
  the first verdict round only the maintainer changes it, so a missed bar
  cannot be relabelled.
  - `Timing: none (zero-cost structural refactor: <reason>)`: narrow exemption
    available only to pure structural or type-safety refactors on timed paths
    (for example `#[repr(transparent)]` value wrappers, typed error enums, or
    crate/module splits with no control-flow, allocation, clone, lock, or
    dispatch change). Both independent spec review (intent) and final/code
    review (verifying the implemented diff introduces no runtime overhead) must
    confirm the exemption explicitly; otherwise a `measure.sh` verdict is owed.
  - `Verdict class: improvement-gated`: the change's purpose is the
    improvement, or its mechanism trades metrics so branch and `main` are not
    ordered (completion time against worst frame, for example). Its verdict
    runs before the merge, as below.
  - `Verdict class: non-inferiority`: the change's value does not depend on
    an improvement claim (a correctness, safety or structure change on a
    timed path). It pre-registers the primary metric of each touched lane
    case, a numeric noise band per metric (from an earlier `main`-versus-
    `main` spread, or stated with its reason), and the touched cases. It
    passes when every touched case's branch median is at most `main`'s plus
    the band, and no case that `main` meets within `B_INTERACT_US` or
    `B_SETTLE_US` goes over it on the branch. It runs and blocks the merge
    like any verdict; queued, it means "ready, measurement pending".
  - A non-inferiority change's improvement verdict is owed by a follow-up
    named in the ledger, `NEW CHANGE PROPOSED: <change>-improvement-verdict`.
    Until it passes, no README, `AGENTS.md`, changelog, programme record or
    pull-request body claims the improvement, and the change's requirements
    do not assert it. If the follow-up fails, an independent agent decides
    whether to keep the non-inferior code or revert it, and the maintainer is
    told.
- An optimisation change measures the cases it affects: four rounds
  interleaved `main` → branch → `main` → branch. An environment change
  (toolkit or runtime) measures the full quick tier the same way.
- Extra rounds (attribution, repeats) run only when a verdict is ambiguous or
  a round is contaminated, and the reason is recorded.
- A campaign longer than about two hours runs detached from any agent, so a
  usage limit or an agent restart cannot kill it; the agent reads its results
  afterwards.
- Heavy work started through `scripts/heavy.sh` waits for a running campaign
  by itself; never bypass the helpers to start heavy work beside one.
- **One CPU set per comparison.** A run on a CPU set other than the reference
  (`scripts/measure.sh --print-reference-cpus`) is not comparable with
  reference runs: a `LUSHTEXT_REFERENCE_CPUS` override, a record from before
  the reference was explicit (no `reference=` in its `measure.sh` record), or
  an unpinned lane run (`report.md` says which). Label it with its CPU set
  wherever it is quoted. The interleaved sides of one verdict share one set.
  During a game, when `measure.sh` refuses the reference, wait for the game to
  end rather than override.

## Checkpoints

Commit locally per task group during implementation without running UI smokes,
so work survives an interruption. Because `.githooks/pre-push` enforces
`invowk cmd check smoke-proof` once a branch carries smoke-relevant diffs against
`origin/main`, standalone Review-Before-Smoke workflows complete code review
and fixes before running `invowk cmd smoke ui` and pushing the UI branch (while
multi-stage pipelines that push UI commits before review run `invowk cmd smoke ui`
before pushing them). A resumed stage reads the branch, `tasks.md` and the
handoff directory before redoing anything.

## Shared-machine agent work

Several agents and terminals share one workstation, its CPUs, memory and
disk, across every worktree of this repository
([why these rules exist](../../docs/memorials/shared-machine-lock-incidents.md)).
How parallel changes take implementation slots, queue measurements and merge
is in [`parallel-agent-work.md`](./parallel-agent-work.md).

**The helpers are THE way agents run heavy work, measurements, and waits.**
Each has a `--self-test`; `invowk cmd check agent-helpers` (in `invowk cmd check policy`)
runs those three, `scripts/with-memory-cap.sh`'s, the CI image lane's
(`scripts/ci-image-widget-test.sh`, [`build.md`](./build.md), "CI image
lane") and `shellcheck`, against temporary locks and private slices only.
Their headers document the mechanics.

```
scripts/heavy.sh [--mem <cap|none>] -- <command> [args...]       # every heavy non-measurement command
scripts/measure.sh [--label L] [--log FILE] [--lock-timeout S] -- <command> ... # every timing verdict
scripts/wait-for.sh (--pid N | --name EXACT_NAME | --file PATH [--nonempty]) [--timeout S]
```

**The lock protocol.** Two files in the **main checkout's** `target/`, shared by
every worktree (resolved from `git rev-parse --git-common-dir`;
`LUSHTEXT_AGENT_LOCK_DIR` overrides it for the self-tests): `INTENT` =
`target/responsiveness-measure.intent` and `LOCK` =
`target/responsiveness-measure.lock`.

- **Heavy work** — `cargo build`/`check`/`clippy`/`test`, `invowk cmd test`, Kani,
  cargo-mutants, proof-strength, Miri (`invowk cmd formal miri`), smoke lanes,
  formal verification checkers and evaluations (`esbmc`, `java` for
  TLC/Apalache/Quint, `quint`, `verus`/`z3`, `stateright`/`loom`, ASan probes),
  and `git commit` (its hook runs Clippy) — goes through `scripts/heavy.sh`. It
  takes one place in the admission order (a ticket, kept across its retries;
  none when its command runs in place, inside a capped scope or an envelope),
  waits, holding nothing, until `scripts/with-memory-cap.sh --wait-admissible
  <cap>` would admit the cap (default `12G`), probes `INTENT` shared, takes
  `LOCK` shared for the one command, sets its compiler parallelism
  (`CARGO_BUILD_JOBS` = its CPUs up to 16 and 8 front-end threads when it is
  the only holder of `LOCK`, 4 jobs and 1 thread otherwise:
  [`build.md`](./build.md), "Compiler parallelism"), and runs it as a child
  inside `scripts/with-memory-cap.sh <cap>`. Never launch `esbmc`, `java`
  (TLC/Quint/Apalache), `verus`, `z3`, or ad-hoc solver probes loose in the
  toolbox cgroup or without bounded memory/concurrency:
  - Every `esbmc`, `verus`, `quint`, `java` (TLC/Apalache), `stateright`, `loom`,
    or ASan check runs under `scripts/heavy.sh --mem <cap>` (or `--envelope 16G`
    via `scripts/formal-models.sh` / `scripts/formal-evaluation.sh`, never an
    uncapped multi-check sweep).
  - Every `java` invocation (TLC or Apalache, direct or via Quint) passes an
    explicit `-Xmx` at most `3/4` of `heavy.sh`'s cap (via `TLC_HEAP_MB` /
    `JVM_ARGS` / `JAVA_TOOL_OPTIONS` / `tlc-config.json`) and bounded
    concurrency (`FORMAL_EVAL_WORKERS` in `1..4`, never `"auto"` and never
    fanning out concurrent JVMs outside admission control).
  - Every `esbmc` invocation passes explicit `--memlimit` aligned below
    `heavy.sh`'s cap (default `14336m` under `--mem 16G`) and `--timeout`
    (default `180s`) so ESBMC aborts cleanly before swap thrashing. That admission is the real one and checks once: if another
  admission took the memory since the probe, it starts nothing, and
  `heavy.sh` releases `LOCK`, waits for memory holding nothing and retries,
  re-reading the parallelism after `LOCK` each time. A command's own exit 75
  is returned unchanged. Its CPU affinity is the inherited one,
  intersected with the slice's cpuset: the capped scope nests under the user
  manager's `user.slice` and inherits the toolboxes' CPU policy, the kernel
  refuses CPUs outside that cpuset, and a self-imposed mask (`taskset`) only
  narrows it. By the host's CPU tooling (CST), heavy work runs on CPUs 12-23
  in the idle class while a game runs. **Memory before
  locks**: no admission waits for memory while its process tree holds
  `LOCK`, except an envelope's admission of its own command's scopes. A
  ticket kept while `heavy.sh` waits for `INTENT` or `LOCK` holds a place in
  the order, not memory, and no measurement waits behind it.
  Admission reserves a scope's cap only while its command runs: a daemon the
  command leaves in the scope (the sccache server its first compile started)
  keeps the scope alive but not the reservation. Scopes are named
  `lushtext-cap-<pid>-<ns>.scope` for this; one an older copy of the script
  started (`run-p<pid>-*.scope`) still counts while anything is in it, and
  `systemctl --user set-property --runtime <scope> MemoryMax=infinity`
  releases it without killing the daemon.
- **Commands that admit their own scopes run in an envelope**:
  `scripts/heavy.sh --envelope <size> -- <command>` reserves `<size>` on the
  host once, and the command runs in a sub-slice of that size, where each of
  its capped calls gets a scope of its own admitted against the envelope
  alone. So it waits only for the same command's earlier scopes, never for
  other agents' memory under `LOCK`. An OOM kill anywhere in the envelope
  prints `OOM-KILL:` and fails the run; a clean run prints
  `heavy: envelope <sub-slice>: peak <MiB> MiB, oom_kill 0`. Size it by the
  inner caps that run at once, and check the size against that peak:

  | Lane | Run it as |
  | --- | --- |
  | `invowk cmd test`, `invowk cmd test widget`, `invowk cmd test widget-headless` | `heavy.sh --envelope 16G` (the 16G widget build, then 2G per shard) |
  | `invowk cmd mutants smoke`, `invowk cmd mutants diff`, `invowk cmd mutants full` | `heavy.sh --envelope <MUTANTS_MEMORY_MAX>` (36G by default) |
  | `invowk cmd kani` | `heavy.sh --envelope 16G` (`KANI_MEMORY_MAX`; `heavy.sh -- invowk cmd kani` runs it in place at 12G) |
  | `invowk cmd kani proof-strength` | `heavy.sh --envelope 16G` (`PROOF_STRENGTH_MEMORY_MAX`) |
  | `invowk cmd formal miri` | `heavy.sh --envelope 12G` (`MIRI_MEMORY_MAX`; `run-miri.sh --exec-scoped` owns its `12G` scope) |
  | `invowk cmd formal stateright`, `invowk cmd formal loom` | `heavy.sh --envelope 16G` (`FORMAL_MODELS_MEMORY_MAX`; `scripts/formal-models.sh --exec-scoped` owns its `16G` scope and `1..4` workers) |

  `--mem none` is only for commands that admit nothing (`git commit`, the CI
  image lane, Docker). Any other capped admission above 1G whose process
  tree provably holds `LOCK` shared is refused with exit 2 and a message
  naming `--envelope`, and the recipes above refuse `heavy.sh --mem none` at
  once through `with-memory-cap.sh --preflight`. A nested `heavy.sh` with a
  cap inside `heavy.sh --mem none` is refused the same way.
- **Admission order is fair.** Waiting admissions are ordered by arrival.
  While the oldest live waiter has the host memory for its cap plus the
  reserve, a later request is admitted only if it also fits beside that
  waiter's cap, so a stream of small requests cannot starve a large one.
  The cost is a head-of-line wait: while a 36G request heads the queue, a
  later one is admitted only while the caps admitted plus it stay within
  12G of the 48G budget. A waiter short of host memory reserves nothing.
  Measurement admissions (`LUSHTEXT_ADMISSION_NOWAIT=1`, or inside a proven
  exclusive `LOCK`) ignore the order and fail fast with 75.
- **Measurements** — the responsiveness lane, interleaved benches, any timing
  verdict — go through `scripts/measure.sh`: `INTENT` exclusively, then `LOCK`
  exclusively, so new heavy starts wait while the running ones drain. Before
  any lock it pins itself, and so the command, to the reference CPU set
  (`--print-reference-cpus`, default `8-23`, overridden by
  `LUSHTEXT_REFERENCE_CPUS`) and reads it back; it exits 78 when the set is not
  available (a game narrows the toolbox cpuset), when the read-back differs, or
  when the set changes during the lock wait or the command, and never measures
  on the intersection. Its records carry `cpus=`, `reference=` and `source=`.
  It gives up after `--lock-timeout` seconds (default 1800), printing every
  holder and exiting 75. It records the load and the top five CPU processes before and
  after, and runs the command with `LUSHTEXT_ADMISSION_NOWAIT=1`. A verdict
  round's command is `scripts/quiet-gate.py run …`, which takes the quiet
  readings inside the lock (`parallel-agent-work.md`, "Measurements"). Build the
  measured binary first, with `heavy.sh`: `measure.sh` refuses to run inside
  heavy work (exit 2). Test-suite wall-time comparisons are not verdicts: run
  them through `heavy.sh` and record the load.
- **One lock per command.** Never wrap a whole multi-hour script or agent
  session in one `heavy.sh`; call it per command, so a pending measurement
  runs between steps. A nested `heavy.sh` runs in place only with proof: the
  marker `LUSHTEXT_AGENT_LOCK_HELD=<shared|exclusive>:<pid>` counts only when
  that PID is an ancestor and its fd 7 is still `LOCK`.
- **Never wait for other work while holding a lock**, least of all `LOCK`
  exclusively. `measure.sh` does nothing but run its command.

**Mutation slots never wait.** A local `invowk cmd mutants *` run takes its mirror
slots with a non-blocking lock (`.agents/rules/build.md`, "Mutation Testing"):
waiting for a slot held by another agent would mean waiting while holding
`LOCK` shared. Exit status 75 means every slot is busy and names the holders;
retry the command later (or with `MUTANTS_LOCAL_JOBS=1`), never in a loop
inside one `heavy.sh`.

**Commits.** Commit through the protocol: `scripts/heavy.sh --mem none -- git
commit ...` (`heavy.sh` does not pass stdin, so give the message with `-F`), or
by hand `flock -s target/responsiveness-measure.intent true && flock -s
target/responsiveness-measure.lock git commit ...` from the main checkout. A
docs-only commit skips `check fmt` and Clippy via `invowk cmd verify pre-commit-docs` (zero-Cargo
`invowk cmd check policy-docs`). The
gate order before a commit is in [`testing.md`](./testing.md).

**Waiting.** Use `scripts/wait-for.sh`, or `tail --pid=<pid> -f /dev/null` / a
loop on `pgrep -x <name>` directly. **Never `pgrep -f`**, and never `pkill -f`
with a pattern that matches your own shell: `-f` matches the waiting shell's own
command line. Prefer `--pid` whenever the PID is known, and wait on processes
you started. `--name` matches the kernel's process name exactly (at most 15
characters). `wait-for.sh` exits 0 when the condition holds, 124 on
`--timeout`, and 2 on a usage error. Its self-test fails if `pgrep -f` or
`pkill -f` appears in `scripts/`, `invowkfile.cue`, `.githooks/`, `.github/` or
`.agents/skills/`, except on a line marked `agent-pgrep-f-ok: <reason>`,
reserved for one-shot snapshots that filter out their own shell — never a wait
loop.

**Profiling.** A profiled measurement still goes through `scripts/measure.sh`,
profiles user space only and launches the target as a child; a run under
`perf` is attribution evidence, never a verdict figure. The commands are in
[`docs/runbooks/profiling.md`](../../docs/runbooks/profiling.md).
