# mutation-testing Specification

## Purpose
Define LushText's mutation-testing lane so deterministic Rust logic, pull-request gates, full-scope runs, local developer commands, triage expectations, and the GTK widget-harness boundary stay explicit and reviewable.

## Requirements

### Requirement: Mutation Testing Configuration
The project SHALL configure mutation testing across deterministic model, service, convention-matched `policy.rs` modules, and pure `gtk-lush-widgets` geometry policy modules (`slice_geometry.rs` and `scroll_request.rs`), re-verifying exclusions on touched files, failing on unclassified pure `ui/` modules, and maintaining accurate configuration comments.

#### Scenario: Default scope targets deterministic logic
- **WHEN** a developer runs the standard mutation command without extra file filters
- **THEN** mutation testing examines model code, service code, pure workflow `policy.rs` modules, and `gtk-lush-widgets` pure geometry modules `slice_geometry.rs` and `scroll_request.rs` rather than broad GTK widget adapters or `kani_proofs.rs`

#### Scenario: Pure policy is in scope wherever it lives
- **WHEN** a workflow's pure decision logic lives in a `policy.rs` module inside a UI workflow directory
- **THEN** the default mutation scope examines it through the naming convention
- **AND** no hand-listed file path is required to include it

#### Scenario: GTK adapters stay out of scope without hand-listed method exclusions
- **WHEN** a workflow's pure policy is separated from its GTK adapter by module
- **THEN** the adapter is out of scope because it is not a policy module
- **AND** the configuration does not need `exclude_re` entries enumerating adapter method names

#### Scenario: Exclusions are narrow and documented
- **WHEN** a mutant, function, or file is excluded from the default mutation scope
- **THEN** the exclusion MUST be as narrow as practical and MUST include a nearby reason explaining why it is equivalent, uninteresting, generated, or outside the supported mutation lane

#### Scenario: Hand-listed scope entry retires with its workflow's migration
- **WHEN** a workflow named by a hand-listed `examine_globs` entry migrates and its pure decision logic moves into a module the naming convention reaches
- **THEN** the migration deletes the hand-listed entry rather than re-pointing it at the workflow's new path
- **AND** the change shows the mutants the convention now generates for the relocated logic

#### Scenario: Retiring a scope entry accounts for the mutants it used to generate
- **WHEN** retiring a hand-listed scope entry removes an adapter file from the default scope
- **THEN** the change states which mutants that file used to generate and why the behavior they covered is now covered by the relocated pure policy or by a documented non-mutation lane
- **AND** the accounting is measured from the tool rather than asserted

#### Scenario: Scope entry pointing at a moved path is a silent regression
- **WHEN** a change renames or splits a file named by a hand-listed scope entry and leaves the entry unchanged
- **THEN** the change is incomplete even though the mutation command reports success
- **AND** the narrowed scope MUST NOT be recorded as accepted debt

#### Scenario: Line-anchored exclusion is re-verified when its file is touched
- **WHEN** a change edits a file named by an `exclude_re` entry anchored to a literal `line:column` or to a symbol name
- **THEN** the change re-verifies each of that file's entries against a mutant the tool actually generates
- **AND** the verification uses the tool's own mutant listing rather than a source text search

#### Scenario: Exclusion matching nothing is deleted rather than carried
- **WHEN** re-verification finds an `exclude_re` entry that matches no generated mutant
- **THEN** the entry is deleted
- **AND** the change states whether the mutant it was written for still exists, and triages it in the documented order if it does

#### Scenario: Unclassified pure UI module is discovered
- **WHEN** a module under `ui/` satisfies the check's stated purity predicate, holds decision logic, is not named `policy.rs`, and declares no workflow role
- **THEN** `make check-policy` fails and names the module
- **AND** the failure is not avoidable by the existing purity and reachability checks, which can only inspect files the convention already selects

#### Scenario: A GTK-free module carrying a declared role is already classified
- **WHEN** a GTK-free module under `ui/` is a narrative facade, a seam value-object module, a bounded coordination role, an evidence surface, a per-workflow test policy, or a recorded called presentation surface
- **THEN** the discovery check treats it as classified and does not require it to be renamed to `policy.rs`
- **AND** the check does not fail on a tree that conforms to the convention

#### Scenario: Declaring a role does not launder unclassified decision logic
- **WHEN** a module declares a workflow role it does not perform, in order to pass the discovery check
- **THEN** that is a false role claim under the role-assignment requirement and is rejected there
- **AND** the classification is not treated as a content escape from the mutation scope

#### Scenario: Deleting a hand-listed entry and renaming the module happen together
- **WHEN** a pure module is reached by the scope only through a hand-listed entry
- **THEN** the change that deletes the entry also renames the module into the naming convention
- **AND** it does not leave the logic outside the scope, nor leave a redundant entry beside the renamed module

#### Scenario: Renaming a pure UI module into the convention reports a gain
- **WHEN** a migration renames an already-pure UI module into `policy.rs`
- **THEN** its mutation result is reported as a gain from zero rather than as a parity claim, because the module was never inside the scope
- **AND** the figure names the invocation and the file-level anchors it was measured against

#### Scenario: A calibration comment without a matching entry is retired
- **WHEN** a configuration comment records that a file was calibrated out of the mutation scope, and no current scope entry selects that file
- **THEN** the comment is retired or corrected in the change that finds it
- **AND** the configuration does not carry a decision it is not implementing

### Requirement: Pull Request Mutation Gate
The project SHALL run changed-code mutation testing for pull requests after the non-widget test suite is known to pass.

#### Scenario: Pull request changes mutation-scoped Rust code
- **WHEN** a pull request changes Rust code inside the configured mutation scope
- **THEN** CI MUST run cargo-mutants against the pull-request diff using the non-widget nextest test surface

#### Scenario: Pull request has no relevant mutants
- **WHEN** a pull request does not contain mutation-scoped changes or cargo-mutants finds no mutants in the diff
- **THEN** CI MUST complete the mutation job without failing solely because there were no relevant mutants to test

#### Scenario: Mutation output is preserved
- **WHEN** the pull-request mutation job completes, fails, or times out
- **THEN** CI MUST upload the generated `mutants.out` directory as an artifact when it exists

### Requirement: Full Scope Mutation Runs
The project SHALL provide scheduled or manually triggered full-scope mutation testing for the configured deterministic mutation scope.

#### Scenario: Full run is sharded
- **WHEN** full-scope mutation testing runs in CI
- **THEN** the run MUST split work into shards that use identical mutation arguments except for shard identity

#### Scenario: Full run depends on a passing baseline
- **WHEN** full-scope mutation testing skips per-shard cargo-mutants baseline execution
- **THEN** the workflow MUST first prove the non-widget test suite passes in the same workflow or through an explicit dependency

#### Scenario: Full run artifacts are reviewable
- **WHEN** a full-scope mutation shard completes, fails, or times out
- **THEN** CI MUST upload that shard's `mutants.out` directory as a distinct artifact when it exists

### Requirement: Developer Mutation Commands
The project SHALL expose local developer commands for smoke, changed-code, and configured full-scope mutation testing. The local commands SHALL run in disposable in-place mirror slots, as described by the `build-disk-footprint` capability, and SHALL keep parallel throughput by sharding across slots.

#### Scenario: Developer runs a smoke check
- **WHEN** a developer runs the mutation smoke command
- **THEN** the command MUST exercise a small bounded mutation target and verify that cargo-mutants, nextest, configuration, timeouts, and output handling work together

#### Scenario: Developer runs a local in-place mutation command
- **WHEN** a local mutation command uses in-place source mutation
- **THEN** the command MUST either require a clean worktree before starting or use a disposable checkout so user changes are not overwritten or mixed with mutant edits

#### Scenario: Developer mutation output stays in the checkout
- **WHEN** a local mutation command finishes, on one slot or several
- **THEN** its report is in the checkout's `mutants.out`, with the previous report rotated to `mutants.out.old`

### Requirement: Mutation Triage Policy
The project SHALL document how to triage missed, unviable, timeout, and excluded mutants.

A focused mutation run SHALL report the mutant classes its filter cannot exclude.
The mutation tool's name filter does not apply to every mutant kind — struct
field-deletion mutants are generated for the whole configured scope regardless of
the filter — so a run described as focused also runs that unfilterable floor. A
change reporting focused results SHALL state the floor explicitly, so the result
is not read as narrower than it was. Pre-existing survivors inside that floor
MUST NOT be attributed to the change under review. They MUST also NOT be
inherited indefinitely: the change that owns the file where they survive SHALL
triage them in the order this requirement already states — decide whether each
represents real missed behavior, then add or tighten deterministic tests, then
consider a small refactor that makes the behavior testable, and only then a
narrow documented exclusion.

#### Scenario: Missed mutant is actionable
- **WHEN** a mutant survives in code covered by the configured mutation scope
- **THEN** maintainers MUST prefer adding or tightening tests, strengthening assertions, or extracting deterministic logic before adding an exclusion

#### Scenario: Mutant is equivalent or outside useful scope
- **WHEN** maintainers determine that a mutant is equivalent, generated, UI-glue-only, or otherwise not useful to test
- **THEN** maintainers MUST exclude it only with a narrow documented exclusion

#### Scenario: Focused run reports the floor its filter cannot exclude

- **WHEN** a change reports mutation results from a filtered or focused run
- **THEN** it states the mutant classes the filter does not apply to and the count
  they contribute
- **AND** the focused result is not presented as if the filter had bounded the
  whole run

#### Scenario: Pre-existing survivors in the floor are not attributed to the change

- **WHEN** a focused run surfaces surviving mutants that pre-date the change under
  review
- **THEN** those survivors are reported as baseline rather than as regressions
  introduced by the change
- **AND** the change that owns the file where they survive triages them in the
  documented order rather than passing them on again

### Requirement: Widget Harness Boundary
The project SHALL keep compositor-driven widget behavior outside the first blocking mutation-testing scope.

#### Scenario: GTK adapter code needs stronger mutation coverage
- **WHEN** mutation testing reveals that important behavior lives only inside GTK adapter code
- **THEN** the implementation MUST either extract deterministic decision logic into model, service, or workflow policy modules that can be covered by non-widget mutation testing, or document why the behavior must remain widget-only

#### Scenario: Extraction target may be the owning workflow
- **WHEN** deterministic decision logic is extracted out of a GTK adapter for mutation coverage
- **THEN** it MAY be placed in that workflow's pure policy module instead of being hoisted into `model/`
- **AND** it MUST remain free of GTK-family imports

#### Scenario: Widget mutation experiment is added later
- **WHEN** a future implementation adds mutation testing that directly exercises the widget harness
- **THEN** it MUST preserve the existing `scripts/run-widget-tests.sh` responsibilities for Mutter, D-Bus, renderer settings, retries, and warning filtering

### Requirement: Policy relocation requires mutation parity evidence
When pure policy relocates between directories, the change SHALL demonstrate that
mutation coverage is unchanged. The evidence MUST show that the relocated logic
still generates mutants and that those mutants are still killed. A relocation whose
mutants are no longer generated MUST be treated as a coverage regression, not as an
acceptable consequence of the move.

Where one change both relocates existing pure policy and extracts new pure policy
out of a GTK adapter, the two results SHALL be reported **separately**. A
relocation has a before-count, so parity is a real claim that can fail; an
extraction out of an adapter has no before-count, so its result is a gain from
zero that cannot fail. Merging them into one aggregate figure lets a parity loss
disappear behind a gain, which this requirement exists to prevent. Each reported
figure SHALL name the exact command invocation and the file-level anchors it was
measured against.

#### Scenario: Relocation reports parity
- **WHEN** a change relocates pure policy
- **THEN** it records mutation results for the relocated logic before and after the
  move
- **AND** the counts of generated and killed mutants for that logic are unchanged

#### Scenario: Lost mutants block the relocation
- **WHEN** relocation causes the policy's mutants to fall outside the default scope
- **THEN** the change is incomplete until the scope convention or the module
  placement is corrected
- **AND** the loss MUST NOT be recorded as accepted debt

#### Scenario: Policy module outside scope reach fails policy checks
- **WHEN** a pure policy module exists at a path the default mutation scope cannot
  reach
- **THEN** `make check-policy` fails
- **AND** the failure names the unreachable module

#### Scenario: Parity and gain are reported separately

- **WHEN** one change both relocates existing pure policy and extracts new pure
  policy out of a GTK adapter
- **THEN** it reports the relocation's before/after parity and the extraction's
  gain from zero as separate figures, each naming its invocation and file-level
  anchors
- **AND** neither figure is merged into a single aggregate count in which a parity
  loss could be masked by a gain

### Requirement: Property Test Boundary
The default mutation-testing lane SHALL exclude the dedicated property-test
target so generated property cases are not multiplied by the number of mutants.

#### Scenario: Default mutation command omits property tests
- **WHEN** a developer runs the standard mutation command
- **THEN** cargo-mutants executes the normal deterministic non-widget test surface without enabling the property-test feature

#### Scenario: Pull request mutation command omits property tests
- **WHEN** the pull-request mutation workflow runs changed-code mutation
- **THEN** the workflow does not run the property-test target as part of the mutation job

#### Scenario: Property mutation opt-in is explicit
- **WHEN** maintainers intentionally want mutation testing to exercise a property test
- **THEN** they add a separate documented mutation mode or narrow opt-in rather than changing the default mutation lane implicitly

#### Scenario: Unclassified pure UI module is discovered
- **WHEN** a module under `ui/` satisfies the check's stated purity predicate, holds
  decision logic, is not named `policy.rs`, and declares no workflow role
- **THEN** `make check-policy` fails and names the module
- **AND** the failure is not avoidable by the existing purity and reachability
  checks, which can only inspect files the convention already selects

#### Scenario: A GTK-free module carrying a declared role is already classified
- **WHEN** a GTK-free module under `ui/` is a narrative facade, a seam value-object
  module, a bounded coordination role, an evidence surface, a per-workflow test
  policy, or a recorded called presentation surface
- **THEN** the discovery check treats it as classified and does not require it to be
  renamed to `policy.rs`
- **AND** the check does not fail on a tree that conforms to the convention

#### Scenario: Declaring a role does not launder unclassified decision logic
- **WHEN** a module declares a workflow role it does not perform, in order to pass
  the discovery check
- **THEN** that is a false role claim under the role-assignment requirement and is
  rejected there
- **AND** the classification is not treated as a content escape from the mutation
  scope

#### Scenario: Deleting a hand-listed entry and renaming the module happen together
- **WHEN** a pure module is reached by the scope only through a hand-listed entry
- **THEN** the change that deletes the entry also renames the module into the naming
  convention
- **AND** it does not leave the logic outside the scope, nor leave a redundant entry
  beside the renamed module

#### Scenario: Renaming a pure UI module into the convention reports a gain
- **WHEN** a migration renames an already-pure UI module into `policy.rs`
- **THEN** its mutation result is reported as a gain from zero rather than as a
  parity claim, because the module was never inside the scope
- **AND** the figure names the invocation and the file-level anchors it was
  measured against

#### Scenario: A calibration comment without a matching entry is retired
- **WHEN** a configuration comment records that a file was calibrated out of the
  mutation scope, and no current scope entry selects that file
- **THEN** the comment is retired or corrected in the change that finds it
- **AND** the configuration does not carry a decision it is not implementing

### Requirement: Formal-verification harness code is outside the mutation scope
The configured mutation scope SHALL exclude every `cfg(kani)` harness file,
namely `**/kani_proofs.rs` and every file under a `kani_proofs/` directory.
Harness code is compiled only by `cargo kani`, so the ordinary test build
cannot kill any mutant in it; including it reports every such mutant as
missed. The exclusion SHALL be established by running the tool: the change
that adds or moves a harness file SHALL show from `cargo mutants --list` that
no mutant is generated in harness code and that the production mutant count of
the owning module is unchanged.

#### Scenario: Harness mutants are not generated
- **WHEN** a maintainer runs `make mutants-list`
- **THEN** no listed mutant names a path matching `kani_proofs.rs` or `kani_proofs/`

#### Scenario: The exclusion does not narrow production scope
- **WHEN** the harness exclusion is added or changed
- **THEN** the total list shrinks by exactly the number of mutants previously generated in harness files
- **AND** the per-file mutant counts of every production file are identical before and after

### Requirement: A proof-strength lane measures Kani-covered modules against two oracles
The project SHALL provide a proof-strength lane that, for every module listed
in the Kani oracle table, classifies each generated mutant under two oracles:
the existing non-widget test surface (unit and property tests, run through
cargo-mutants) and the module's Kani harnesses (run by a project driver,
because cargo-mutants cannot use Kani as its test tool). It SHALL report per
module the mutant count and, separately, the kill counts for tests only, Kani
only, and either oracle, joined on the mutant name. Unviable mutants, timeouts,
and vacuity kills SHALL be reported as their own classes and MUST NOT be
counted as ordinary kills.

#### Scenario: Per-module kill rates are reported
- **WHEN** a maintainer runs `make proof-strength` for an oracle module
- **THEN** the report lists that module's mutant count and its tests-only, Kani-only, and combined kill counts
- **AND** it lists every mutant that survived the Kani oracle by name

#### Scenario: A Kani timeout is not a kill
- **WHEN** a mutant makes a harness exceed its per-harness timeout
- **THEN** the mutant is classified as a timeout, not as killed, and is triaged like a survivor

#### Scenario: A vacuous proof is reported distinctly
- **WHEN** a mutant leaves every harness verified but makes a previously satisfiable `kani::cover!` unsatisfiable
- **THEN** the mutant is classified as a vacuity kill and reported separately from harness-failure kills

### Requirement: The proof-strength lane is resumable, isolated, and within the job cap
The Kani oracle driver SHALL apply each mutant in a disposable checkout, never
in the developer's working tree, and SHALL persist one result per mutant so an
interrupted run resumes without re-verifying finished mutants. It SHALL order a
module's harnesses cheapest first and stop at the first failing harness. Any CI
job it runs SHALL declare `timeout-minutes` no greater than 30 and SHALL be
sharded so every shard finishes inside that cap; modules whose single-mutant
cost cannot fit a shard SHALL be local-only with a documented command.

#### Scenario: Developer tree is untouched
- **WHEN** the driver runs with uncommitted edits in the working tree
- **THEN** the edits are neither mutated nor included in the checked source

#### Scenario: Interrupted run resumes
- **WHEN** a run is interrupted and restarted with the same source revision
- **THEN** mutants with a persisted result are skipped and the rest are checked

#### Scenario: Expensive tiers stay local
- **WHEN** a module's cheapest-first harness sequence for one mutant can exceed a CI shard's budget
- **THEN** that module is absent from the CI job and its local command is documented in `docs/mutation-testing.md`

### Requirement: Local mutation test processes run under a per-process address-space limit
Local mutation runs and the proof-strength tests arm SHALL run each test process under an address-space limit, applied through a Cargo target runner. The limit SHALL NOT apply to the compiler, the linker, build scripts, nextest or cargo-mutants. The unmutated baseline SHALL pass under the limit before any mutant is tested.

#### Scenario: The default limit is derived from the baseline
- **WHEN** the default limit is set or revised
- **THEN** it is twice the smallest power-of-two GiB at which the unmutated baseline of the run's scope passes, at least 4 GiB, and recorded with that measurement

#### Scenario: The baseline proves the limit is safe
- **WHEN** the unmutated baseline cannot pass under the configured limit
- **THEN** the run fails before testing any mutant and names the limit

#### Scenario: The compiler is not limited
- **WHEN** a local mutation run compiles the workspace
- **THEN** rustc and the linker run without the per-test address-space limit

### Requirement: Mutants caught by the address-space limit are reported for triage
A mutant whose test log shows an allocation failure SHALL be listed in `mutants.out/address-space-caught.txt` and counted in the run summary, so that triage can confirm each one. A run containing such mutants SHALL NOT be discarded.

#### Scenario: A runaway mutant is stopped alone
- **WHEN** a mutant makes a test allocate past the limit
- **THEN** only that test process fails, the run continues with the next mutant, and the mutant is listed in `address-space-caught.txt`
