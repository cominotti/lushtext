## Purpose

Define LushText's repository-wide Rust linting, advisory lint discovery,
dependency policy, validation-tool pinning, and synchronized documentation
contract.

## Requirements

### Requirement: Blocking Clippy gate covers every stable workspace feature
The project SHALL run the standard blocking Clippy gate across the whole workspace, all targets, and all enabled workspace features. The local Makefile target, repository pre-commit hook, GitHub Actions lint job, and contributor guidance MUST name the same Clippy command unless a narrower command is explicitly documented as a non-blocking smoke shortcut. The pre-commit hook MAY skip the Clippy step, and only that step, for a commit that is not a merge and whose staged paths, both sides of renames and deletions included, are all on a fixed allowlist of documentation locations that no Rust source or build script reads. A policy audit SHALL fail when a compile-time input of a Rust source resolves to an allowlisted path: an `include_str!`, `include_bytes!` or `include!` argument or a `#[path]` attribute, resolved relative to its source file, or a path a build script names. An include argument the audit cannot resolve statically SHALL fail when it names an allowlisted location. Runtime reads of documentation SHALL stay allowed. `make pre-commit` and `make check` SHALL always include the Clippy step.

#### Scenario: Local Clippy gate covers all features
- **WHEN** a developer runs the documented blocking Clippy target
- **THEN** the command runs `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- **AND** feature-gated Rust code such as property-test, fuzz-replay, and test-utils support is included in the lint gate

#### Scenario: CI Clippy gate matches local policy
- **WHEN** GitHub Actions runs the lint job for a pull request or push
- **THEN** the Clippy step uses the same workspace/all-targets/all-features command as the local blocking Clippy target
- **AND** CI does not pass a narrower feature set without a documented reason and a separate all-feature gate

#### Scenario: Pre-commit gate stays aligned
- **WHEN** the repo-managed pre-commit hook runs
- **THEN** it invokes the same blocking format and Clippy policy as `make pre-commit`
- **AND** `make pre-commit` does not silently omit all-feature Clippy coverage
- **AND** the only exception is the Clippy step of a docs-only commit, which the hook skips while still running rustfmt and `make check-policy`

#### Scenario: Docs-only commit skips only Clippy
- **WHEN** every staged path of a non-merge commit is on the documentation allowlist
- **THEN** the hook runs rustfmt and `make check-policy` and does not run Clippy

#### Scenario: Any other commit runs the full gate
- **WHEN** a staged path is outside the allowlist, a rename crosses out of it, the commit is a merge, nothing is staged, or the scope cannot be determined
- **THEN** the hook runs `make pre-commit`, including the identical Clippy command

#### Scenario: A documentation path becomes a build input
- **WHEN** a Rust source includes a path on the allowlist at compile time, or a build script names one
- **THEN** `make check-policy` fails and names the source and the path

#### Scenario: A runtime read of documentation stays allowed
- **WHEN** a Rust test or tool reads a documentation file at run time, or contains a `docs/` string literal that is not an include argument
- **THEN** the audit passes for that source

### Requirement: Curated high-signal Clippy lints are blocking only after cleanup
The project SHALL promote high-signal Clippy lints into `[workspace.lints.clippy]` only after the current workspace passes those lints under the standard blocking Clippy command. The implementation MUST clean or narrowly justify all current findings for `manual_midpoint`, `unchecked_time_subtraction`, `case_sensitive_file_extension_comparisons`, `significant_drop_tightening`, `needless_collect`, `redundant_clone`, `derive_partial_eq_without_eq`, and `wildcard_imports`.

#### Scenario: High-signal lint cleanup is complete
- **WHEN** the implementation is ready for review
- **THEN** the standard blocking Clippy command passes with every newly promoted high-signal lint set to `deny`
- **AND** no current finding for the promoted lint set remains hidden behind a broad lint suppression

#### Scenario: Exceptions are explicit and self-pruning
- **WHEN** a promoted lint is intentionally not applied at a specific site
- **THEN** that site uses `#[expect(..., reason = "...")]` with a concise project-specific reason
- **AND** the project does not use a broad `#[allow]` attribute to silence the promoted lint category

#### Scenario: Generated or framework-shaped code is reviewed before exception
- **WHEN** a promoted lint fires in generated, build-script, GTK subclass, signal-closure, benchmark, or test harness code
- **THEN** the implementation either changes the code safely or records a narrow `#[expect]` reason explaining the local invariant
- **AND** that exception does not weaken the lint for unrelated modules

### Requirement: Error type names identify cross-boundary workflows
Rust error types that are public, `pub(crate)`, re-exported, service-facing, UI-facing, or used across crate boundaries SHALL include enough workflow or domain context in their type name for callers to understand the failing operation without relying on the defining module path. Private helper errors MAY keep shorter names when all uses stay local and the surrounding function already supplies the workflow context.

#### Scenario: Cross-boundary errors carry domain context
- **WHEN** a typed error is returned from a service API, re-exported through a UI module, or matched outside its defining module
- **THEN** the error type name includes the owning workflow, domain, or artifact context
- **AND** the name is more specific than a bare `Error`, `LoadError`, `SaveError`, `ValidationError`, or mechanism-only name when those names would be ambiguous at the call site

#### Scenario: Local helper errors may stay narrow
- **WHEN** an error type is private to one small helper workflow and is not re-exported or matched outside the owning module
- **THEN** the implementation MAY keep a concise local name
- **AND** the surrounding function, module, or variant names make the failing operation clear

### Requirement: Numeric literals encode policy through named owners
Rust numeric literals that define user-visible behavior, persistence limits, file-size thresholds, retry budgets, debounce intervals, timeout windows, UI geometry, protocol constants, schema limits, or resource caps SHALL be expressed as named typed constants or small policy values near the module, service, model, or tool that owns the decision. Inline literals SHALL remain acceptable for obvious identities, indexes, counters, simple arithmetic identities, and test fixture data that does not mirror production policy.

#### Scenario: Behavioral numeric policy is named
- **WHEN** implementation adds or edits a timeout, debounce, cap, threshold, schema limit, file-size budget, UI geometry budget, or retry count
- **THEN** the value is represented by a name that describes the policy in domain or workflow terms
- **AND** the constant lives near the owner rather than in a generic cross-project constants module

#### Scenario: Harmless literals remain inline
- **WHEN** implementation uses literals such as `0`, `1`, indexes, empty counts, identity arithmetic, tuple coordinates in a local fixture, or expected values in a narrow test
- **THEN** the literal MAY stay inline
- **AND** the implementation does not introduce low-value constants such as `ZERO`, `ONE`, or names that only restate the number

#### Scenario: Shared policy moves only when ownership is shared
- **WHEN** two or more modules use the same numeric value
- **THEN** the implementation moves it to a shared constant only if the modules intentionally share one policy
- **AND** coincidentally equal values remain local to their separate workflow owners

### Requirement: Broad Clippy groups remain advisory discovery inputs
The project SHALL NOT enable `clippy::restriction`, `clippy::pedantic`, `clippy::nursery`, or `clippy::cargo` as blanket blocking groups. Broad groups MAY be used only through advisory discovery commands or through individually curated lints that have been proven useful for LushText.

#### Scenario: Restriction group is not blanket-enabled
- **WHEN** the workspace lint table, crate attributes, and CI Clippy commands are inspected
- **THEN** they do not set `clippy::restriction` to `warn`, `deny`, or `forbid` as a whole group
- **AND** any restriction lint in the blocking policy is named individually

#### Scenario: Pedantic and nursery findings are advisory unless curated
- **WHEN** advisory lint discovery runs with `clippy::pedantic` or `clippy::nursery`
- **THEN** findings from those groups are summarized for review
- **AND** they do not fail the blocking lint gate unless the specific lint has been added to the curated deny list

#### Scenario: Cargo lint group does not force nightly stable-CI behavior
- **WHEN** Cargo or Clippy cargo-related lint discovery is configured
- **THEN** stable CI does not require nightly-only Cargo linting features as a blocking gate
- **AND** any cargo-related lint that becomes blocking is supported by the pinned stable toolchain and documented in the lint policy

### Requirement: Numeric literal linting stays curated and low-noise
The project SHALL use Clippy numeric-literal lints as curated policy tools rather than as a blanket magic-number ban. Low-noise literal-format lints MAY be promoted to `[workspace.lints.clippy]` only after the workspace is clean under `cargo clippy --workspace --all-targets --all-features -- -D warnings`; noisy numeric lints MUST remain advisory unless a future cleanup proves they are suitable for the blocking gate.

#### Scenario: Low-noise literal lints are promoted only after cleanup
- **WHEN** a numeric-literal Clippy lint is added to the blocking workspace lint table
- **THEN** the standard all-targets/all-features Clippy gate passes without broad suppressions
- **AND** any local exception uses `#[expect(..., reason = "...")]` with a project-specific reason

#### Scenario: No blanket magic-number lint is simulated through noisy rules
- **WHEN** lint policy is reviewed after this change
- **THEN** `clippy::restriction`, `clippy::pedantic`, `clippy::nursery`, and `clippy::cargo` remain advisory discovery inputs rather than blanket blocking groups
- **AND** high-volume lints such as `clippy::default_numeric_fallback`, `clippy::float_arithmetic`, and `clippy::integer_division` are not promoted unless their current findings are cleaned or narrowly classified without broad suppressions

#### Scenario: Advisory policy records numeric lint decisions
- **WHEN** `make lint-advisory` or an equivalent numeric-lint discovery probe finds a new numeric lint category
- **THEN** `scripts/lint-advisory-policy.toml` classifies it as a blocking candidate, must-stay-zero advisory, accepted advisory, generated-code noise, or resolved policy exception
- **AND** the rationale explains whether the lint protects literal readability, numeric safety, or remains too noisy for GTK/test/proof-tool code

### Requirement: Advisory lint lane is repeatable and classified
The project SHALL provide a documented advisory lint lane that runs broad Clippy, selected Clippy design-smell, selected rustc, and selected dependency-policy probes in a repeatable way. The advisory lane MUST classify every known lint category as blocking candidate, must-stay-zero advisory, accepted advisory, generated-code noise, or dependency-policy follow-up resolved within this change.

#### Scenario: Advisory command produces structured output
- **WHEN** a developer runs the advisory lint target
- **THEN** the command emits a deterministic summary grouped by lint code, count, first file, first line, and first message
- **AND** the output is suitable for comparing future lint drift without manually scanning thousands of lines

#### Scenario: New advisory categories are not ignored
- **WHEN** the advisory lint target finds a lint category that is not classified by the checked-in policy
- **THEN** the advisory target fails or reports the category as unclassified
- **AND** implementation cannot be considered complete until the category is fixed, promoted, or classified with rationale

#### Scenario: No untriaged findings remain
- **WHEN** the implementation completes the lint-hardening work
- **THEN** every advisory finding discovered during this change is either fixed, promoted to the blocking policy, marked must-stay-zero, or recorded as accepted advisory with rationale
- **AND** no finding is deferred without classification

### Requirement: rustc lint candidates are cleaned or classified
The project SHALL evaluate stable rustc lint candidates that improve readability, API boundaries, or future compatibility. Current findings for `unused_qualifications`, `unreachable_pub`, and `unused_crate_dependencies` MUST be cleaned or classified before the change is complete, and future-compatibility and Edition 2024 rustc probes MUST remain clean under the pinned stable toolchain.

#### Scenario: Future compatibility probes are clean
- **WHEN** the rustc advisory probe runs under the pinned stable toolchain (Rust 1.98.1)
- **THEN** future-incompatible and Edition 2024 compatibility lint groups produce no unclassified warnings
- **AND** any relevant lint already covered by `[workspace.lints.rust]` remains enforced there

#### Scenario: Unnecessary qualifications are addressed
- **WHEN** the implementation examines `unused_qualifications` findings
- **THEN** unnecessary qualifications are removed where doing so improves readability
- **AND** any retained qualification is classified with a reason such as macro clarity, GTK trait disambiguation, or generated-code constraints

#### Scenario: Unreachable public items are addressed
- **WHEN** the implementation examines `unreachable_pub` findings
- **THEN** public visibility is narrowed where the item is not part of a reachable API surface
- **AND** any retained unreachable public visibility is classified with a reason such as macro expansion, GTK subclassing, integration-test access, or future public surface intentionally documented by the owning module

#### Scenario: Unused dependency lint respects cargo-hakari
- **WHEN** the implementation examines `unused_crate_dependencies` findings
- **THEN** real unused direct dependencies are removed from manifests
- **AND** generated cargo-hakari dependencies, `workspace-hack`, dev dependencies, benches, and build dependencies are handled through explicit policy rather than silent suppression

### Requirement: Project-specific API policy uses the right enforcement tool
The project SHALL use `clippy.toml` `disallowed-methods` or `disallowed-types` only for globally safe bans that apply across all paths where Clippy runs, or for a ban whose lint the workspace Clippy table allows everywhere and that only modules on a path-aware, audited list raise. Path-sensitive policies, including filesystem-boundary ownership, private backend access, approved engine adapters, and fixture exceptions, MUST remain enforced by path-aware audit tooling. The one scoped ban is the whole-pixel float-method list, raised only by the whole-pixel geometry policy modules that `make check-workflow-boundaries` protects.

#### Scenario: Globally disallowed APIs are configured only when safe
- **WHEN** implementation adds or updates `clippy.toml`
- **THEN** each disallowed method or type includes a reason and replacement when one exists
- **AND** the ban does not require broad local suppressions in approved backend, build-support, fixture, generated, or test-harness code

#### Scenario: A scoped ban is raised only where an audit requires it
- **WHEN** `clippy.toml` lists methods whose lint `[workspace.lints.clippy]` allows
- **THEN** the lint is raised only by `forbid` or `deny` attributes in modules a path-aware audit enumerates, and that audit fails when one of them lacks the attribute
- **AND** the lint policy guidance states that a new list added to `clippy.toml` would inherit the workspace `allow` and check nothing unless it is globally safe or enumerated the same way

#### Scenario: Filesystem boundary remains path-aware
- **WHEN** production or test code imports raw filesystem APIs, direct backend APIs, or approved filesystem engine APIs outside allowlisted modules
- **THEN** the filesystem-boundary audit reports the violation
- **AND** the project does not rely on Clippy alone for this path-sensitive policy

#### Scenario: clippy.toml absence is intentional if no global ban is safe
- **WHEN** implementation determines there is no globally safe or audited scoped disallowed-methods or disallowed-types policy to add
- **THEN** that decision is documented in the lint policy guidance or design notes
- **AND** no empty or misleading `clippy.toml` is created solely to appear comprehensive

### Requirement: Filesystem and policy audits join normal lint validation
The project SHALL include fast policy audits that catch lint-adjacent architectural drift in the normal local and CI validation path. The filesystem-boundary audit MUST be available as a Makefile target and MUST run in CI or in a documented aggregate lint/policy target used before publication.

#### Scenario: Filesystem boundary audit is callable
- **WHEN** a developer runs the documented filesystem-boundary audit target
- **THEN** `scripts/check-filesystem-boundary.sh` runs from the repository root
- **AND** the command fails on direct raw filesystem or private backend drift outside allowlisted modules

#### Scenario: CI runs fast policy audits
- **WHEN** the CI lint or policy job runs
- **THEN** it runs the filesystem-boundary audit or an aggregate target that includes it
- **AND** policy drift fails before code reaches release validation

#### Scenario: Normal gate documentation lists policy audits
- **WHEN** README, AGENTS, and `.agents/rules/build.md` describe validation commands
- **THEN** they name the policy audit target alongside rustfmt, Clippy, rustdoc, cargo-deny, and OpenSpec validation

### Requirement: cargo-deny enforces complete dependency policy
The project SHALL enforce cargo-deny advisories, bans, sources, and licenses as the normal dependency policy gate. The policy MUST use all workspace features and the supported target graph, and every license, duplicate-version, source, yanked, unmaintained, or unsound dependency exception MUST be explicit and justified.

#### Scenario: License policy passes
- **WHEN** the dependency policy gate runs
- **THEN** `cargo deny check advisories bans sources licenses` passes
- **AND** the license allow-list is compatible with distributing a GPL-3.0-or-later application through LushText's supported channels

#### Scenario: workspace-hack is licensed intentionally
- **WHEN** cargo-deny evaluates the generated `workspace-hack` package
- **THEN** it does not report the package as unlicensed
- **AND** the package's license metadata remains compatible with the rest of the workspace

#### Scenario: Duplicate crate versions are justified
- **WHEN** cargo-deny evaluates multiple crate versions
- **THEN** avoidable duplicate versions are removed or unified
- **AND** unavoidable foundational duplicates such as target-specific platform crates are represented by narrow `skip` or `skip-tree` entries with reasons

#### Scenario: Workspace dependency policy is intentional
- **WHEN** cargo-deny evaluates workspace dependency duplicates and unused workspace dependencies
- **THEN** the configured levels reflect an intentional cargo-hakari-aware policy
- **AND** unused non-hakari direct dependencies are not silently accepted

### Requirement: CI-installed Rust validation tools are pinned
The project SHALL pin Rust validation helpers installed by CI or scripted validation so lint and test outcomes do not drift because a tool's latest release changed. Version pins MUST be centralized or documented clearly enough that future updates are intentional.

#### Scenario: cargo-deny install is version-pinned
- **WHEN** the dependency policy job installs cargo-deny
- **THEN** the install command or action selects a specific cargo-deny version
- **AND** the selected version is documented in repository guidance or workflow configuration

#### Scenario: cargo-nextest install is version-pinned
- **WHEN** CI installs cargo-nextest for non-widget or property tests
- **THEN** the install path selects a specific cargo-nextest version instead of a moving latest download
- **AND** every workflow that installs cargo-nextest uses the same configured version unless a difference is documented

#### Scenario: other Rust validation helpers are pinned or excepted
- **WHEN** CI installs cargo-fuzz, cargo-mutants, actionlint, or another Rust validation helper
- **THEN** the tool is pinned to an exact version where practical
- **AND** any unpinned nightly or external-tool exception is documented with the reason it cannot be pinned equivalently

### Requirement: Lint policy documentation is authoritative and synchronized
The project SHALL document the Rust linting policy for contributors and agents in the same change that changes the gate. Documentation MUST explain the blocking gate, advisory lane, cargo-deny policy, tool pinning, exception style, and broad-group policy without contradicting CI.

#### Scenario: Root guidance matches CI
- **WHEN** AGENTS, README, and `.agents/rules/build.md` describe Rust validation
- **THEN** they name the all-targets/all-features Clippy gate
- **AND** they include the complete cargo-deny policy gate and fast policy audits

#### Scenario: Rust guidance describes curated lint promotion
- **WHEN** `.agents/rules/rust.md` is inspected
- **THEN** it explains that broad Clippy groups are advisory discovery inputs
- **AND** it names the newly promoted blocking lints and the expected `#[expect(..., reason = "...")]` exception style

#### Scenario: Rules index stays synchronized
- **WHEN** any `.agents/rules/*.md` file is added or materially changed for lint policy
- **THEN** the root AGENTS rules index is updated in the same change
- **AND** `make check-agent-docs` passes

### Requirement: Agent guidance repeats error and literal policy
Repository guidance SHALL teach future agents and contributors the same error-type naming and numeric-literal policy that the Rust linting spec requires. The implementation MUST update relevant `.agents/rules` and local skills in the same change when their existing Rust, architecture, comment, lint, or review guidance would otherwise omit or contradict the policy.

#### Scenario: Rust rule guidance is synchronized
- **WHEN** `.agents/rules/rust.md` is inspected after this change
- **THEN** it describes cross-boundary error-type naming expectations
- **AND** it describes which numeric literals should become named constants or policy values

#### Scenario: Relevant skills are synchronized
- **WHEN** a relevant local skill guides Rust architecture, comments, lint-sensitive review, performance review, data safety, or OpenSpec implementation
- **THEN** the skill either incorporates the error/numeric-literal policy or remains intentionally unchanged because its scope does not review Rust code or guidance
- **AND** the implementation notes any intentionally unchanged obvious candidate

#### Scenario: Agent documentation validation passes
- **WHEN** the implementation changes `.agents/rules`, root `AGENTS.md`, or local skills for this policy
- **THEN** `make check-agent-docs` passes
- **AND** the root AGENTS rules index is updated if a rule file is added or materially changed

### Requirement: Implementation completion is proven by full validation
The lint-hardening implementation SHALL NOT be considered complete until the repository passes all blocking lint, dependency, policy, documentation, workflow, and OpenSpec validation required by the changed surfaces.

#### Scenario: Rust and dependency gates pass
- **WHEN** the implementation is ready for review
- **THEN** `cargo fmt --all -- --check` passes
- **AND** `cargo clippy --workspace --all-targets --all-features -- -D warnings` passes
- **AND** the rustdoc lint gate passes
- **AND** `cargo deny check advisories bans sources licenses` passes

#### Scenario: Policy and documentation gates pass
- **WHEN** the implementation changes policy scripts or agent guidance
- **THEN** `scripts/check-filesystem-boundary.sh` passes
- **AND** `make check-agent-docs` passes
- **AND** the advisory lint target runs and leaves no unclassified findings

#### Scenario: Workflow and OpenSpec gates pass
- **WHEN** GitHub workflow files or OpenSpec artifacts are changed
- **THEN** `actionlint` passes for the changed workflows
- **AND** `openspec validate --all --strict` passes

#### Scenario: Touched behavior is tested
- **WHEN** lint cleanup changes Rust behavior rather than only formatting or visibility
- **THEN** relevant unit, integration, property, widget, or benchmark-compile validation runs for the touched modules
- **AND** any validation that cannot be run is reported with the concrete reason

### Requirement: Debug-only assertions never own required side effects
The workspace SHALL deny clippy::debug_assert_with_mut_call across all targets and features. Required mutations MUST execute unconditionally and debug assertions MAY only observe captured values; the lint MUST have a zero-count blocking-candidate policy and MUST NOT be suppressed by a broad allow or local exception.

#### Scenario: A mutation result needs a debug assertion
- **WHEN** code mutates a budget, collection, counter, ownership guard, or workflow state and wants to verify the result
- **THEN** the mutation executes before the assertion and its returned value is captured
- **AND** the debug assertion inspects the captured value without changing state

#### Scenario: Blocking lint runs
- **WHEN** the workspace Clippy gate runs across all targets and features
- **THEN** any side-effectful debug assertion fails the gate
- **AND** release behavior cannot silently omit the mutation

#### Scenario: Advisory policy is inspected
- **WHEN** lint policy validation reads the debug-assert-with-mut-call rule
- **THEN** it finds a zero-count blocking-candidate classification explaining release elision
- **AND** no blanket suppression weakens the rule

### Requirement: Current advisory output is fully classified
The current advisory-lint inventory SHALL be either cleaned or narrowly classified by lint, rationale, path scope, and maximum expected count so make lint-advisory passes. Broad advisory groups MUST remain non-blocking discovery inputs, and the implementation MUST NOT add blanket group suppression merely to reach a clean report.

#### Scenario: A current advisory is actionable
- **WHEN** an advisory finding identifies a safe maintainability or correctness improvement
- **THEN** the implementation cleans the code and records no exception for that occurrence
- **AND** standard behavior and test intent remain unchanged

#### Scenario: A current advisory is framework-shaped or intentional
- **WHEN** GTK, test, benchmark, generated, or policy-shaped code has a justified advisory occurrence
- **THEN** the repository policy classifies the exact lint with a concise rationale, bounded path scope, and maximum count
- **AND** unrelated occurrences still fail advisory validation

#### Scenario: Advisory discovery runs after cleanup
- **WHEN** make lint-advisory runs on the completed change
- **THEN** every emitted finding matches a reviewed classification or the code is clean
- **AND** no unclassified advisory drift remains

### Requirement: The workspace stays clean under the next stable Clippy
Before the pin moves, the workspace SHALL stay free of diagnostics that the newest stable Clippy would make blocking under the workspace lint table. Fixes SHALL use only APIs available at the MSRV and on the pinned Kani toolchain, and MUST NOT raise the MSRV. A site with no such fix SHALL carry a narrow, reasoned `#[expect]`. The adopting change SHALL record the new diagnostics per lint and per crate.

#### Scenario: Clippy 1.100 reports nothing blocking
- **WHEN** `cargo +1.100.0 clippy --workspace --all-targets --all-features --locked -- -D warnings` runs on the workspace
- **THEN** it exits successfully
- **AND** the blocking gate on the pinned toolchain (`make check`) stays clean

#### Scenario: map(f).unwrap_or_default() is written with map_or_default
- **WHEN** an `Option` or `Result` is mapped and then defaulted
- **THEN** the code uses `map_or_default(f)`, stable since Rust 1.98.0, instead of `map(f).unwrap_or_default()`

#### Scenario: Optional pedantic churn on proved code is not taken
- **WHEN** a newer Clippy suggests a pedantic, not-enabled rewrite inside a Kani-proved function
- **THEN** the rewrite is declined unless the change also reruns that function's Kani shard

### Requirement: Algebraic option-and-enum hygiene lints are blocking workspace-wide
`[workspace.lints.clippy]` SHALL set `option_option = "deny"`, `large_enum_variant = "deny"`, `result_large_err = "deny"`, `ref_option = "deny"`, and `unreachable = "deny"`, with narrow reasoned `#[expect]` only on verified invariant sites and zero `option_option` advisories in `scripts/lint-advisory-policy.toml`.

#### Scenario: Nested Option<Option<T>> fails workspace Clippy
- **WHEN** any crate declares an `Option<Option<T>>` field or return type
- **THEN** `invowk cmd check` fails on `clippy::option_option` instead of allowing it via `lint-advisory-policy.toml`

#### Scenario: Oversized enum variants are caught automatically
- **WHEN** a new algebraic enum adds a large unboxed payload variant violating `large_enum_variant` or `result_large_err`
- **THEN** `invowk cmd check` fails until the oversized payload is boxed per the Two-Zone Rust Rule
