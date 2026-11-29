# build-disk-footprint Delta Specification

## MODIFIED Requirements

### Requirement: A single helper resolves the build cache root
The repository SHALL compute its build cache root in one helper. The root SHALL be `LUSHTEXT_BUILD_CACHE` when that is set, otherwise `lushtext-build` under `XDG_CACHE_HOME`, otherwise `lushtext-build` under `$HOME/.cache`. No repository script, `invowkfile.cue` command, or driver target other than the helper SHALL compute the build cache root or name a build-cache location under the home directory. A policy audit (`scripts/build-cache.sh audit`) SHALL fail closed when `invowkfile.cue` is missing or when any audited file violates this rule.

#### Scenario: The cache root follows the environment
- **WHEN** `LUSHTEXT_BUILD_CACHE` is unset and `XDG_CACHE_HOME` is set
- **THEN** the root is `lushtext-build` under `XDG_CACHE_HOME`
- **AND** with `LUSHTEXT_BUILD_CACHE` set, the root is exactly that path

#### Scenario: Resolving a location creates nothing
- **WHEN** a caller asks the helper for a checkout's directory path without asking it to create the directory
- **THEN** the path is printed and no directory or file is created under the root

#### Scenario: Missing invowkfile fails build-cache audit closed
- **WHEN** `scripts/build-cache.sh audit <dir>` runs on a checkout missing `invowkfile.cue`
- **THEN** the audit exits non-zero rather than silently skipping task-runner checks

### Requirement: Shared build directories keep their incremental setting
A lane whose compilation units coincide with those of ordinary builds in a shared build directory SHALL NOT change `CARGO_INCREMENTAL`. A policy audit (`scripts/build-cache.sh audit`) SHALL parse `invowkfile.cue` command blocks via a structured CUE/JSON helper (never line-based Makefile colons) and fail if any shared-build-dir command (`build`, `build debug`, `run`, `test*`, `check clippy`, `check clippy-pkg`, `check pkg`, `check`, `verify *`) or shared-build-dir script (`scripts/run-widget-tests.sh`, `scripts/widget-shards.py`, `scripts/verify-local.sh`, `scripts/check-policy.sh`, `scripts/smoke-ui.sh`, `scripts/test-tasks.sh`, `scripts/dev-tasks.sh`) sets `CARGO_INCREMENTAL`.

#### Scenario: The ordinary lanes do not toggle incremental
- **WHEN** the widget tests, Clippy, or the ordinary test lane build in the checkout's build directory
- **THEN** none of them changes `CARGO_INCREMENTAL`, so none forces a recompilation of workspace members

### Requirement: Flatpak builder state lives in the cache root
Every repository `flatpak-builder` invocation SHALL pass an explicit state directory on the same mount and subvolume as its app directory. The Invowk `flatpak` commands (`invowk cmd flatpak build`, `invowk cmd flatpak install`) and the release validation build SHALL place both under the checkout's directory in the build cache root. The Cominotti repository generator SHALL place its state directory beside its app directory, under its output directory.

#### Scenario: A Flatpak build keeps no state in the checkout
- **WHEN** a maintainer runs `invowk cmd flatpak build`
- **THEN** no `.flatpak-builder` directory is created or grown inside the checkout, and the build succeeds without cross-device link errors

#### Scenario: The repository generator keeps its state beside its app dir
- **WHEN** the Cominotti repository generator runs with an output directory
- **THEN** `flatpak-builder` receives a state directory under that output directory, next to the app directory
