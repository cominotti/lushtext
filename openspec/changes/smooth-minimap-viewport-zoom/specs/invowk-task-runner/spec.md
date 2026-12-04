# Spec Delta: invowk-task-runner

## ADDED Requirements

### Requirement: Flatpak dependency preparation installs dependencies without building the application
When `invowk cmd flatpak deps` runs via `scripts/flatpak-tasks.sh`, the script SHALL invoke `flatpak-builder` with `--install-deps-only` so SDK runtime dependencies are installed without packaging or archiving unrelated workspace files.

#### Scenario: Flatpak deps skips full application build
- **WHEN** `scripts/flatpak-tasks.sh deps` runs against `build-aux/dev.cominotti.lushtext.json`
- **THEN** the `flatpak-builder` invocation includes `--install-deps-only` alongside `--install-deps-from=$remote`
- **AND** root-owned or temporary files outside tracked build sources do not fail dependency preparation
