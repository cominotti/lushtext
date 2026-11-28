# Delta Specification: cargo-gtk-proof

## MODIFIED Requirements

### Requirement: Rust live runner owns bounded process orchestration
`cargo-gtk-proof` SHALL implement the live visual runner with isolated runtime/portal teardown waits, optional Python oracle probing (`required: false` unless `--oracle python`), explicit `wait.ok` readiness checks, `Drop` cleanup on capture/child guards, verified PNG CRC/IHDR headers, single-pass crop comparisons, and clean `git status -z` diff detection.

#### Scenario: Live run uses isolated desktop state
- **WHEN** `cargo gtk-proof run` executes visual-geometry scenarios on a supported host
- **THEN** it creates isolated runtime, data, cache, config, D-Bus, and screenshot/session state for the run, cleans runtime dirs after portal unmount, and releases capture/child processes via `Drop` on early error
- **AND** it does not require `/usr/bin/python3` unless `--oracle python` is requested

#### Scenario: Unsupported host writes non-proof evidence
- **WHEN** the host lacks required compositor, D-Bus, PipeWire, GStreamer, screenshot, image-decoding, or LushText binary support
- **THEN** the run exits with a stable skipped or unsupported-host status
- **AND** the summary records the missing capability
- **AND** no visual invariant is counted as verified

#### Scenario: Same-session capture is preserved
- **WHEN** a scenario declares paired before/after captures
- **THEN** the runner checks `wait.ok` on readiness waits and captures all compared screenshots from the same app process, compositor session, theme, renderer, scale factor, font configuration, fixture, and window size
- **AND** malformed or corrupt PNG chunks fail CRC/IHDR checks rather than silently producing bad pixels

### Requirement: Rust live runner protects artifact privacy and resource budgets
`cargo-gtk-proof` SHALL keep live-runner artifacts bounded and privacy-preserving, rejecting forbidden private field names case-insensitively (`noteBody`, `documentText`, `DRAFT_BODY`), capping sizes, guarding artifact-root resets, and avoiding permanently empty log files or overly broad warning allowlists.

#### Scenario: Terminal output stays bounded
- **WHEN** a run passes, fails, skips, or reports unsupported host tooling
- **THEN** stdout and stderr identify status, high-level detail, and relative evidence paths
- **AND** they do not embed raw screenshots, image bytes, full logs, document text, note bodies, draft bodies, local-history contents, complete search results, or private persistence identifiers

#### Scenario: Artifact root reset is guarded
- **WHEN** the runner prepares an output artifact directory
- **THEN** it refuses to recursively clear unsafe roots such as `/`, the home directory, the repository root, or an empty path
- **AND** it only resets the intended bounded artifact root for the current run

#### Scenario: Mixed-case private keys and portal warnings are handled strictly
- **WHEN** an Automation1 snapshot contains `noteBody` or `DRAFT_BODY`, or logs emit a non-allowlisted GTK warning containing `"portal"`
- **THEN** the privacy filter rejects the mixed-case private key and the warning scanner only allows explicitly cataloged portal substrings (`"xdg-desktop-portal"`, `"portal helper"`)
