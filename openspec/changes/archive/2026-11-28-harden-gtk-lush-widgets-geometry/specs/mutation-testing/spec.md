# Delta Specification: mutation-testing

## MODIFIED Requirements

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
