## ADDED Requirements

### Requirement: OpenSpec planning artifacts load Rust and workflow architecture rules
`.agents/rules/rust.md` and `.agents/rules/workflow-convention.md` SHALL include `openspec/changes/**/*.md` and `openspec/specs/**/*.md` in their `paths:` frontmatter so OpenSpec authoring automatically loads domain value-type, algebraic-boundary, filesystem-boundary, threshold, and workflow-readability rules without duplicating them, and every glob SHALL match tracked files under `scripts/validate-agent-skills.py`.

#### Scenario: Authoring an OpenSpec change loads Rust and workflow rules
- **WHEN** an agent creates or edits artifacts under `openspec/changes/<change>/` or `openspec/specs/<capability>/`
- **THEN** `.agents/rules/rust.md` and `.agents/rules/workflow-convention.md` are both matched and loaded by `paths:`

#### Scenario: OpenSpec path globs satisfy dead-glob validation
- **WHEN** `scripts/validate-agent-skills.py` checks every `.agents/rules/*.md` `paths:` glob against tracked files in git
- **THEN** both `openspec/changes/**/*.md` (via `openspec/changes/archive/`) and `openspec/specs/**/*.md` match tracked files and pass with zero findings

### Requirement: OpenSpec config points at architecture contracts without paraphrasing them
`openspec/config.yaml` SHALL reference `.agents/skills/rust-hex-arch/SKILL.md` and `scripts/rust-ast-policy.toml` in `context` (verified by `scripts/check-agent-docs.sh`) and SHALL require `design.md` to declare layering, domain value types, algebraic boundaries, CQS, and filesystem/threshold boundaries and `tasks.md` to include `invowk cmd check policy` and `rust-hex-arch` review before smoke, without restating invariants.

#### Scenario: OpenSpec config path references are checked mechanically
- **WHEN** `scripts/check-agent-docs.sh` validates path tokens inside `openspec/config.yaml`
- **THEN** every referenced `.agents/skills/...`, `scripts/...`, and `docs/...` path resolves to an existing file in the repository

#### Scenario: Design and task rules require architecture and policy verification
- **WHEN** an agent generates OpenSpec `design.md` and `tasks.md` artifacts using `openspec/config.yaml`
- **THEN** `rules.design` requires declaring dependency direction, `lushtext_model::values`, algebraic states, CQS, and `services::filesystem`/`docs/thresholds.md` impact, and `rules.tasks` requires running `invowk cmd check policy` and `rust-hex-arch` review before UI smoke

### Requirement: rust-hex-arch covers Wave 3/4 contracts and enables implicit invocation
`.agents/skills/rust-hex-arch/SKILL.md` SHALL cover `lushtext_model::values`, algebraic boundaries, `scripts/rust-ast-policy.toml`, Two-Zone Rust (`SharedPath`/`DisposalOwned`/Arc-free Kani cores), `services::filesystem`, and `docs/thresholds.md`, and `.agents/skills/skill-policy.toml` SHALL set `rust-hex-arch = true` in `[implicit_invocation]` matching `allow_implicit_invocation: true` in `.agents/skills/rust-hex-arch/agents/openai.yaml`.

#### Scenario: Implicit invocation registry and openai.yaml stay in lockstep
- **WHEN** `scripts/validate-agent-skills.py` validates `.agents/skills/skill-policy.toml` against `.agents/skills/rust-hex-arch/agents/openai.yaml`
- **THEN** `[implicit_invocation]` sets `rust-hex-arch = true` and `openai.yaml` sets `policy.allow_implicit_invocation: true`

#### Scenario: Filesystem contract and skill metadata checks remain green
- **WHEN** `scripts/check-agent-docs.sh` and `scripts/validate-agent-skills.py` validate `.agents/skills/rust-hex-arch/SKILL.md`
- **THEN** the skill retains `services::filesystem`, keeps its frontmatter description at most 1024 characters with no angle brackets, and resolves all relative links
