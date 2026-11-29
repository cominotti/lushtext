# python-sonar-parity Specification

## Purpose

Enforce local three-layer Python SonarQube parity before push and in CI using zero-dependency AST and regex checks paired with SHA-256-pinned Ruff and ty.

## Requirements

### Requirement: Python policy and smoke scripts pass Ruff and ty SonarQube parity checks
`invowk cmd check python-hygiene` (implemented by `scripts/check-python-hygiene.sh`) SHALL run `scripts/check-python-hygiene.py` (`S1871`, `S5850`, `S5855`, `S5864` local non-callables/`type: ignore`, `S8786`, `S9154`, `S5754`, duplicate keys, syntax) plus pinned `ruff` and `ty` (`scripts/tooling-pins.toml`), failing closed when `ruff` or `ty` is missing in CI or on `.py`/`ruff.toml`/`ty.toml`/`scripts/tooling-pins.toml` diffs (skipping `SMOKE_PROOF_BASE_REF` resolution once `CI=true` or `LUSHTEXT_REQUIRE_PYTHON_TOOLS=1` has already required tools). `sonar-project.properties` SHALL list `invowkfile.cue` instead of `Makefile` in `sonar.sources` without duplicating `scripts/tooling-pins.toml` outside `scripts`.

#### Scenario: Historical SonarQube patterns fail locally in zero-dependency self-tests
- **WHEN** `scripts/check-python-hygiene.py` checks files containing duplicate multi-line `if`/`elif` bodies (`S1871`), `#\s*(!)?\s*\[` or `\s*(.+)\s*` backtracking regexes (`S8786`), `^a|b` ungrouped anchor alternations (`S5850`), nested `with` blocks (`S9154`), or calls on `object`-annotated variables / `# type: ignore[operator]` (`S5864`)
- **THEN** `scripts/check-python-hygiene.py` fails naming each file, line, and rule without requiring external packages

#### Scenario: Linear regexes and single-line guard branches do not false-positive
- **WHEN** `scripts/check-python-hygiene.py` checks valid linear separator patterns such as `[a-z0-9]+(?:-[a-z0-9]+)*` or `(^|\s)` or single-line `elif ...: continue` branches
- **THEN** it reports zero false positives

#### Scenario: Cross-module non-callable call fails ty check locally
- **WHEN** a Python script under `scripts/` invokes a value inferred via Typeshed or return annotations as non-callable (`python:S5864`) or leaves an unused binding (`S1481`)
- **THEN** `invowk cmd check python-hygiene` fails via `ty` or `ruff` when `.py` files changed or in CI, and fails closed if `ruff`/`ty` is not installed
