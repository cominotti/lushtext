# End-User Coverage Map

This document explains which validation lane owns each kind of end-user risk in
LushText. The goal is not to make every test heavy; it is to put each behavior
in the cheapest lane that can prove it honestly.

Accessibility coverage is owned by
[`docs/accessibility-matrix.md`](accessibility-matrix.md). The matrix maps
surface/state row ids to accessibility smoke, visual smoke, visual geometry,
widget, policy, and manual Orca evidence. Release validation should use those
row ids when judging whether a skipped host lane is merely diagnostic or leaves
a user-facing workflow unverified.

## Lane Ownership

| Lane | Command | Owns | Default PR? |
| --- | --- | --- | --- |
| Unit and service tests | `invowk cmd test unit` | Pure model, service, parser, persistence, and helper behavior that does not need GTK or a live filesystem session | Yes |
| Integration tests | `invowk cmd test int` | Cross-service filesystem workflows using deterministic temp directories | Yes |
| Property tests | `invowk cmd test prop` | Bounded generated-input invariants for pure and tiny deterministic tempdir-backed workflows | Yes, separate CI job |
| Deep property tests | `invowk cmd test prop-deep` | Higher case counts for the same property surface | No, manual or scheduled |
| Fuzz corpus replay | `invowk cmd fuzz corpus-replay` | Committed fuzz seeds replayed on stable Rust without cargo-fuzz or sanitizer setup | Yes, separate CI job |
| Fuzz smoke | `invowk cmd fuzz smoke` | Coverage-guided discovery for hostile byte and operation-script surfaces | No, scheduled or manual |
| Widget tests | `invowk cmd test widget-headless` | Real GTK widget state, signal wiring, focus, action, and allocation contracts under Mutter, including rendered-row completeness of the virtualized workspace tree against the real window and outer scroller (`workspace_tree_virtualization`) | Yes |
| Automation docs drift | `invowk cmd check automation-docs` | User/developer reference drift for exported actions, D-Bus members, snapshot JSON, readiness predicates/blockers, helper flags, and stable AT-SPI anchors | Yes, through `invowk cmd check policy` |
| Visual proof policy | `invowk cmd check visual-proof-policy`, `invowk cmd check smoke-proof` | Shim + Rust policy self-tests (`invowk cmd check policy`) and branch-level `origin/main...HEAD` visual geometry proof enforcement (`pre-push`, `verify-local`), requiring a passed unfiltered Rust summary covering UI Rust, Blueprint/UI templates, CSS, or visual tooling | `check-visual-proof-policy` via `check-policy`; `check-smoke-proof` via `pre-push` & `verify-local` |
| Automation client self-test | `invowk cmd check automation-client` | Reusable D-Bus client parser, typed action-parameter rendering, result envelope, exit statuses, and smoke artifact summary reader without a live app | Yes, through `invowk cmd check policy` |
| Automation smoke | `invowk cmd smoke automation` | Real-process D-Bus introspection, action catalog, snapshots, reusable client commands, action-state sync, readiness waits, warning scans, and parameterized action activation under isolated Mutter | No, local, scheduled, or release validation |
| Builder diagnostics smoke | `invowk cmd smoke builder-diagnostics` | Runtime GtkBuilder diagnostics with `GTK_DEBUG=builder,builder-objects`, standalone template validation, explicit template coverage, classifier output, and reusable debug GTK runtime metadata | No, local, scheduled, or release validation |
| Visual geometry smoke | `invowk cmd smoke visual-geometry` | Rust-backed same-session before/after screenshot invariants, protected-region zero-difference comparisons, screenshot-derived pixel anchors, animation-stream evidence, bounded geometry snapshots, warning scans, and schema-valid artifacts | No, local, scheduled, or release validation |
| Visual smoke | `invowk cmd smoke visual` | Rendered desktop screenshots, coarse pixel sanity, compositor behavior, and visual artifacts | No, local, scheduled, or release validation |
| Crash recovery smoke | `invowk cmd smoke crash-recovery` | Real-process draft/session recovery across `SIGKILL` and relaunch, with recovery metadata and runtime artifacts | No, local, scheduled, or release validation |
| Portal and sandbox smoke | `invowk cmd smoke portal-sandbox` | Confined Flatpak/Snap state, full-filesystem permission posture, portal/sandbox runtime diagnostics, and host support reporting | No, local, scheduled, or release validation |
| Accessibility smoke | `invowk cmd smoke accessibility` | AT-SPI-enabled focus, accessible metadata, scenario manifests, editor text-interface evidence, and unsupported-host reporting outside the accessibility-disabled widget harness | No, local, scheduled, or release validation |
| Performance smoke | `invowk cmd smoke performance` | Lightweight latency and throughput sanity checks distinct from full Criterion reports | No by default |
| Responsiveness smoke | `invowk cmd smoke responsiveness` | Long-line responsiveness of the real binary: main-loop stall bounds from the smoke-only probe watchdog, frame gaps, input-to-presented-frame latency, probe-IM and AT-SPI costs, fixture digests, storage-stall evidence, the derived long-line thresholds and budget verdict, and window-construction spans on four settings profiles | No; nightly and manual (`.github/workflows/responsiveness-smoke.yml`), never in `invowk cmd smoke end-user` |
| Full benchmarks | `invowk cmd bench report`, `invowk cmd bench report-full` | Reviewable Criterion benchmark reports for release and performance-sensitive work | No, release or manual |
| Mutation testing | `invowk cmd mutants smoke`, `invowk cmd mutants diff`, `invowk cmd mutants full` | Test strength for deterministic model, service, and pure helper code | Diff in PR/scheduled lanes, full manual or scheduled |

## Private Headless Sessions

Every lane above that runs GTK starts its private session through the one
session helper, `scripts/headless-session` (the `gtk-lush-session` binary of
`gtk-lush-proof-harness`) or that crate's session library, never by naming
the session bus, the compositor or the media daemons itself
(`invowk cmd check session-hygiene`, in `invowk cmd check policy`). A session has a
private, monitored system bus, so no test process can reach the host's
RealtimeKit or BlueZ; quiet PipeWire and WirePlumber only where a screenshot
needs mutter's ScreenCast; and an AT-SPI bus only in accessibility sessions.

| Profile | Lanes | AT-SPI | Media | Portals |
| --- | --- | --- | --- | --- |
| `widget` | widget tests, GTK axioms, builder diagnostics | off (`GTK_A11Y=test`) | off | off |
| `plain` | automation, editor-glyph, portal/sandbox, Xvfb capture, responsiveness without its `at` variant | off | off | on |
| `screencast` | visual smoke, visual geometry, command-palette notes | off | quiet | on |
| `accessibility` | accessibility smoke, crash recovery (media off when the host lacks the media daemons: no screenshots), responsiveness with its `at` variant (media off) | on | quiet | on |

At teardown the helper's runtime guard checks what the session did. A session
that touched the host (RealtimeKit, BlueZ, a hardware device, PipeWire's
module-rt, an accessibility bus or portal its profile excludes, or a
configuration that is not the quiet one) prints
`SESSION-HYGIENE: <class>: <detail>` and exits with status 93. Lanes report it
as its own failure class (`session-hygiene` in manifests and in the
automation client), never retry it, and verify no invariant from that case.

## Fast Pull-Request Expectations

Pull-request CI should stay bounded and deterministic. It should run non-widget
tests, property tests, stable fuzz corpus replay, widget tests, benchmark
compile checks, dependency policy, automation documentation drift checks, and
changed-code mutation where configured.
The default PR lane should not require installed Flatpak/Snap artifacts, live
portal services, AT-SPI, screenshot capture, or full benchmark timing unless a
future change proves a narrow check is cheap and stable enough.

**Attention-moment workspace refresh** is fully covered by the bounded PR lanes
and needs no smoke lane, because the trigger is a GTK property notification and
the work it starts is the surfaces' pre-existing refresh:

| Question | Lane |
| --- | --- |
| Does each imperative shell obey its proven core (`WriteProtocol`/`MoveProtocol`/`RenameProtocol` and `journal_core`) across faults and crashes? | unit, `lushtext_services::conformance::write_shell` (322-case enumeration); property, `properties::shell_conformance_write` and `properties::shell_conformance_drafts` (`draft_conformance_strategy_reaches_every_journal_stage`) |
| Does the throttle admit and refuse correctly? | unit, `model::attention_refresh` |
| Can any trigger sequence beat the floor, or override user work? | property, `properties::attention_refresh` |
| Does an externally created, removed, or excluded file reach the palette? | widget, `attention_refresh` |
| Does a collapsed directory stop claiming to be empty? | widget, `attention_refresh` |
| Does a save yield, and does Save As index its destination? | widget, `attention_refresh` |

Deliberately **not** given a lane: a delayed-filesystem timing budget. An earlier
revision of the change specified a directory-mtime staleness sweep, whose cost
would have been new and would have been hidden by a warm-cache Criterion run.
That design was rejected, so the work started at an attention moment is the
existing `rebuild_file_index()`, already benchmarked, already bounded, already
cancellable. What is genuinely new is the throttle, and the property lane covers
its behaviour under an arbitrarily slow pass without needing a slow filesystem
to produce one.

**The document scale policy** (`document-scale-policy`) is covered by the
bounded PR lanes plus scheduled Kani shards and the long-line responsiveness
lane:

| Question | Lane |
| --- | --- |
| Does each threshold keep a feature at `t` and drop it at `t+1`; do the byte tiers equal the retired `FileSizeCheck`? | unit, `model::document_scale` |
| Is the policy monotone, the session join a meet, and are the byte tiers the retired ones, for every `u64`? | Kani, shard `core-document-scale` (scheduled) |
| Do paragraph splits and slice ends agree with `pango::find_paragraph_boundary`; is the profile independent of slicing on long strings? | property, `properties::paragraph_boundary` |
| Are the boundary, slice choice and profile right on every small input; does the edit watch equal recomputation over the buffer's history-dependent lines? | Kani, shards `core-document-scale` and `core-paragraph-profile` (scheduled) |
| Do CR-only, CRLF, U+2029 and mixed documents round-trip byte-identically through load, replacement and save? | widget, `document_scale` |
| Are syntax, brackets, invisibles, search highlighting and the minimap gated at load and in the same edit emission, never re-enabled by save or rename? | widget, `document_scale` |
| Does the minimap retire and rebuild instead of clearing a live map's view, with no CRITICAL? | widget, `document_scale` |
| Is the reduced-features notice announced through the status bar (never the inline alert slot or a text-view reallocation), bounded and content-free? | widget, `document_scale`; manual Orca row in `docs/accessibility-orca-checklist.md` |
| Does a document with a paragraph over `L_PROTECT_EDIT` open (or, after a paste or join, become) view-only, caret-free and folded at insertion, with find, copy and save reading the immutable source (hidden tails included, bytes verbatim), one entry undo, and print refused? | widget, `protected_view`; Kani, shards `core-protected-fold`, `core-protected-view`, `core-protected-view-navigation`; `invowk cmd gtk-axioms` (A59–A66) |
| Do two 32 MiB single-paragraph drafts recover protected and folded within the crash-recovery limit? | `invowk cmd smoke crash-recovery` (`assertions/relaunch-protected-view.json`) |
| Does a protected body install, recover and clear in bounded slices (hidden tails of at most 256 KiB per turn, the head after its tail, boundary marks consumed by the next clear), byte-identical, with nothing partial left on cancellation? | widget, `protected_view` (`test_a_protected_tail_goes_in_and_out_in_bounded_slices` and the sliced-install tests); unit and property tests and Kani shard `core-protected-install` (`model/protected_install.rs`); `invowk cmd gtk-axioms` (A76, A77) |
| Does every dispatch of a protected install, recovery, clear, Save As and live word-wrap toggle stay within `B_settle` at 1.9M characters, 32 MiB and 100/250/500 MB, AT off and on, with interactions issued mid-install? | `invowk cmd smoke responsiveness` cases `install/*` (phases `mid-install`, `reload`), `recovery/protected-32mib`, `protected/1900000/save-as-wrap` (nightly/manual; verdict in `docs/next/long-line-documents.md`) |
| Does GTK behave as the policy assumes (A42 delimiters and history-dependent lines, A44 same-emission downgrade, A45 unparent stops a tick)? | `invowk cmd gtk-axioms` |
| Does open of a long-line fixture show no context-engine stall or CRITICAL, and does typing stay within B_interact? | `invowk cmd smoke responsiveness` (nightly/manual) |
| Do the accelerated text scans (load file-health count, save trim / normalization / CRLF check, minimap `inspect_str`) equal their scalar references for every slicing and policy, and does the AVX2 file-health kernel equal its `memchr3` fallback on every byte string? | property, `properties::text_scans` (incl. the block-seam kernel/fallback comparison); fuzz `editor_bytes` (corpus replay in PR CI); unit, `services::editor_io::text_scans`, and the exhaustive lane test `text_scans::health_avx2::tests::kernel_equals_memchr_for_every_triple_at_every_seam` (every byte triple at every seam shape; skipped with a printed reason without AVX2); allocation, `text_scan_allocations` |
| Is the minimap's byte-length skip sound for every running count, length and threshold pair? | Kani, shard `core-geometry-policies` (`skipped_line_crosses_no_threshold*`) |
| Does a clean save trim allocate nothing? | integration, `tests/text_scan_allocations.rs` (counting allocator) |
| Do the Scroll Tabs Back and Forward buttons appear only while the unpinned tabs overflow, keep the strip's height, enable by edge, step without changing the selection, repeat on a hold, and yield to the strip's own selection, attach, reorder, transfer, wheel and press? | widget, `tab_overflow_navigation`; `invowk cmd gtk-axioms` (A132, A133) |
| Does a restored session show the whole selected tab, first, middle or last, including one restored behind Focus Mode once the strip shows again? | widget, `tab_overflow_navigation` (`test_a_restore_leaves_the_selected_tab_in_view`, `test_a_restore_behind_focus_mode_shows_the_selected_tab_when_the_strip_returns`); `window.tab_strip.selected_tab_in_view`; `invowk cmd gtk-axioms` (A133, the unchanged-selection re-announce) |
| Are the two buttons drawn at the strip's trailing end, and does a step leave the header, editor and status bar pixel-identical? | `invowk cmd smoke visual-geometry`, scenario `tab-strip-overflow` |
| Do assistive technologies find Scroll Tabs Back and Scroll Tabs Forward on an overflowing strip? | `invowk cmd smoke accessibility`, case `tab-strip-overflow` (`A11Y-TAB-STRIP-OVERFLOW`) |
| Does the All Tabs button show the open-tab count from two tabs, and does its popover list every tab in strip order (pinned, modified, untitled), filter by name and folder, highlight the best match, select a picked tab into view with its editor focused, follow tabs closing while open, and restore focus on Escape or the shortcut? | widget, `tab_overflow_navigation` |
| Is the All Tabs popover drawn inside the window at the 640 px minimum with only its list scrolling, without moving the header, the strip or its button? | `invowk cmd smoke visual-geometry`, scenario `all-tabs-popover` |
| Do assistive technologies find the All Tabs button, the popover's entry, list and rows, and does a real `Ctrl+Shift+O` open the popover and, pressed again, give the keyboard back to the editor? | `invowk cmd smoke accessibility`, cases `tab-strip-overflow`, `all-tabs-popover`, `all-tabs-dismiss` (`A11Y-TAB-STRIP-OVERFLOW`) |
| Does a restored session leave its selected tab in view in the strip? | widget, `tab_overflow_navigation` (three restore shapes); `invowk cmd smoke visual-geometry`, scenario `tab-strip-overflow` (the step starts with Back disabled) |

## Scheduled Or Manual Expectations

Host-sensitive lanes should be available through stable Invowk commands even when
they are not default PR gates:

- `invowk cmd smoke visual` captures isolated headless Mutter screenshots for
  search/minimap, modified-tab and destructive close states, file-health
  properties, local-history restore state, normal/compact/constrained document
  properties, normal and constrained Markdown preview, the preview-only document
  alert (`preview-mode-document-alert` in light, dark, and low Background
  Opacity, asserting it is one opaque band above an uncovered preview), zero-folder/representative/dense/awkward/
  constrained workspace states, workspace-refresh readiness, the Skipped Files
  dialog after a Replace All that skipped one file (`replace-all-skipped-files`), short-layout
  chrome, no-notes, few/dense/constrained notes, few/dense/constrained
  bookmarks, command-palette files/commands/notes/no-results/dense-files/
  dismissed states, dark style, high contrast, large text, reduced motion,
  transparency/readability, and recovery startup diagnostics. Each capture
  preserves logs, environment metadata, warning scans, PNG sanity checks,
  bounded per-capture manifests, AT-SPI excerpts when a dialog is under test,
  and Automation1 snapshot assertions where a state contract exists. Use
  `scripts/run-visual-smoke.sh --list-cases` and repeated `--case PATTERN`
  filters for focused visual accessibility debugging. The root `summary.json`
  records scenario sources, warning status, screenshots, and
  `visual_accessibility_coverage` groups for focus, variants, color-not-only
  cues, constrained geometry, and unsupported variants.
- `invowk cmd smoke visual-geometry` runs `cargo gtk-proof run` for same-session
  before/after visual invariants under isolated headless Mutter. The Rust lane
  waits on Automation1 `visual-geometry-settled`, captures bounded
  `visual_geometry` snapshots and screenshots from one app process, compares
  protected regions exactly except for declared masks, asserts
  allowed-changing-region geometry relationships, verifies declared
  screenshot-derived pixel anchors and relative pixel-anchor deltas, samples
  animation frames in stream mode for animation-sensitive invariants, scans
  runtime warnings, and writes per-case manifests plus a root `summary.json`
  with authoritative `cargo-gtk-proof` engine metadata, scenario-source
  metadata, parity status, `visual_proof_policy`, `verified_invariant_ids`,
  `pixel_verified_invariant_ids`, and `animation_verified_invariant_ids`.
  Automation geometry can bound crops and aid diagnosis, but it cannot satisfy
  rendered-effect coverage on its own. It skips clearly when host compositor,
  PipeWire, D-Bus, GSettings, or screenshot capture tooling is unavailable;
  skipped cases do not count as verified coverage.
- The workspace sidebar's rendered rows are a visual-lane invariant,
  `workspace-tree-rendered-row-anchors`, proved by the `workspace-tree-reveal`
  scenario type (`scripts/visual-geometry-scenarios/workspace-tree-reveal.json`
  and `workspace-tree-reveal-at-rest.json`). Each case reaches its row through
  `win.reveal-workspace-path`, the same bounded expansion, selection, and
  `scroll_to` forwarded by the `ViewportSliceBin` that user navigation takes:
  a row past GTK's 200-row realized cap, one two directories deep, one in the
  second of two workspaces, and one already on screen. Snapshot relationships
  check that the revealed row is inside the sidebar viewport, that its
  neighbours tile at one constant pitch, and that it is at rest (for the
  at-rest case, that neither the outer scroller nor the section header moved,
  the header pixel-identical). A screenshot-derived pixel anchor finds the
  revealed row's drawn content (the sidebar draws no selection fill) and
  requires its lowest ink row at the snapshot row's top plus a fixed offset, at
  zero delta, which is the one claim a snapshot cannot make (the v0.8.1
  content-box offset drew rows 1–3px from where the widget reported them). The
  headless widget lane keeps the matching rendered-row tests in
  `crates/lushtext/tests/widget/workspace_tree_virtualization.rs`; the
  accessibility lane is unaffected, because the action adds no keyboard path or
  AT-SPI anchor.
- `invowk cmd check visual-proof-policy` runs the visual proof policy self-tests
  (via the `scripts/check-visual-proof-policy.py` shim delegating to
  `cargo-gtk-proof`) in `invowk cmd check policy`, while `invowk cmd check smoke-proof`
  (enforced by `.githooks/pre-push` and `invowk cmd verify local`, which short-circuits
  `docs-only` to `pre-commit-docs` and allowlisted `tooling-only` to
  `pre-commit-tooling` + `check-smoke-proof`, and on `full` runs only the
  needed smoke lane(s) under `VERIFY_RUN_SMOKES=auto`) checks branch-level
  live smoke freshness across `origin/main...HEAD` unioned with working-tree
  status: if UI Rust (`crates/lushtext-ui/src/ui/`), Blueprint/UI templates,
  CSS, or visual smoke tooling changed on the branch (`crates/lushtext/tests/widget/`
  excluded per Decision 7, covered by `invowk cmd test widget-headless`), it requires
  a passing, unfiltered `build/smoke/visual-geometry/summary.json` whose
  visual-sensitive diff fingerprint still matches the branch + worktree and whose
  `pixel_verified_invariant_ids` and `animation_verified_invariant_ids` cover
  any named invariants required by the changed files. The check does not rerun
  the compositor lane itself; it verifies that the proof artifact exists, is
  current across staging and commits, includes required invariant coverage,
  identifies authoritative Rust proof when requested, and does not count skipped
  visual geometry coverage as verification. `invowk cmd check smoke-proof` calls
  `scripts/check-visual-proof-policy.py`, which always delegates `--query-required`
  and `--artifact-dir` checks to `cargo gtk-proof policy`. For `--self-test`,
  the script checks `LUSHTEXT_PRECOMMIT=1` first (skipping only the Rust
  `--self-test` run in pre-commit when neither `crates/cargo-gtk-proof/src/policy.rs`
  nor `scripts/check-visual-proof-policy.py` changed) and otherwise delegates
  to `cargo gtk-proof policy --self-test`; it also serves as an importable
  metadata helper for Python callers (`any_visual_sensitive`,
  `is_visual_sensitive`). Frozen `fixtures/proof-corpus/` historical parity
  fixtures remain diagnostic regression data, not authoritative live proof.
- `invowk cmd smoke automation` launches the real debug binary in a private
  headless session (`plain` profile) under headless Mutter, introspects the app-owned automation
  object, reads catalog/snapshot state, checks stateful action state against
  snapshot fields, runs the reusable automation client against the live app for
  catalog/snapshot/predicate/wait/event/action commands, waits for idle,
  activates a parameterized GTK action, scans runtime logs for unexpected
  GTK/GDK/Libadwaita/GIO/D-Bus/portal/AT-SPI or filesystem warnings, and
  preserves D-Bus/log/assertion artifacts.
- `invowk cmd smoke builder-diagnostics` runs GtkBuilder diagnostics with
  `GTK_DEBUG=builder,builder-objects`, standalone `gtk4-builder-tool`
  validation, and runtime widget probes that initialize GTK, Libadwaita,
  GResources, and LushText composite types. It writes raw logs, command lines,
  runtime-provider metadata, `coverage.json`, `findings.json`, `summary.json`,
  and `summary.md` under `build/smoke/builder-diagnostics`. A local host whose
  GTK build does not expose debug channels skips with an explicit unsupported
  runtime result unless required-runtime mode is set; that skip is not template
  coverage. Scheduled CI uses the reusable debug GTK image instead of building
  GTK during the diagnostics job, and fails if that image stops honoring the
  builder debug channel.
- `invowk cmd check automation-client` proves the reusable
  `scripts/lushtext-automation.py` parser, typed action-parameter rendering,
  result statuses, and artifact-summary reader without launching LushText. Use
  it as a fast local guard whenever the client or its documentation changes;
  it is not a substitute for the real-process automation smoke lane.
- `invowk cmd smoke crash-recovery` launches the real debug binary in isolated app
  state, creates file-backed and untitled draft/session recovery data through
  GTK, sends `SIGKILL`, relaunches with the same data directory, waits for
  Automation1 `recovery-restore-complete`, asserts restored tabs, draft
  metadata, accepted-versus-retryable generations, aggregate-cap lazy restore,
  and recovery diagnostics from the relaunch snapshot, and preserves
  before/after metadata summaries, logs, assertions, a bounded scenario
  manifest, and a relaunch screenshot. It also kills the process deterministically
  inside the `draft-body-before-commit`, `durable-renamed-before-dirsync`, and
  `stale-preserved-before-retire` protocol windows, using a separate binary built
  with the smoke-only `crash-kill-points` feature (`LUSHTEXT_KILL_AT`), and requires
  no lost work after each relaunch. Each launch has a role, recorded in
  `logs/lushtext-<phase>.role`: a `seed` launch prepares state and a
  `relaunch` must recover it, and both always run the ordinary `--binary`;
  only the `victim`, the launch that is killed by `SIGKILL` or at a kill
  point, runs the kill-point binary when one is supplied. That binary is the
  ordinary one plus kill points, because the feature gates only
  `services::kill_point::reach` (`invowk cmd check kill-point-gating`, in
  `invowk cmd check policy`, fails on any other gating site, manifest line, or
  command line that enables it). Before any scenario the lane checks that the
  ordinary binary, and `target/release/lushtext` when it exists, holds none of
  the kill-point markers, and records the result in
  `assertions/no-kill-points.json`. Release, Meson, Flatpak, and Snap builds never
  enable that feature and contain no kill-point code. `LUSHTEXT_KILL_AT` takes
  `name[@label][#n]`: the window name, optionally the durable-write label it
  must be reached under, and optionally a one-based occurrence ordinal counted
  over the reaches that match the name and label, so a Replace All run can be
  killed on its third file rather than its first. Replace All adds four
  windows: `replace-body-before-entry` (an undo body is durable, its journal
  entry is not), `replace-entry-before-target-rename` (the entry is durable and
  the target's temp file holds its new bytes), `replace-target-renamed-before-finish`
  (the target is renamed, the run has not finished), and
  `replace-undo-before-target-rename` (an Undo's restore temp holds the
  original bytes). The lane drives them on the third of five files, each
  in a fresh profile and workspace: a kill in `replace-body-before-entry` or
  `replace-entry-before-target-rename` leaves the first two files replaced
  and the rest original, a kill in `replace-target-renamed-before-finish` or
  in the target's `durable-renamed-before-dirsync@replace` leaves three
  replaced, and in every case the relaunch offers Undo for exactly the
  replaced files and Undo restores every one and empties the journal. A fifth
  case kills an Undo run in a later launch inside
  `replace-undo-before-target-rename` (two files restored, three still
  replaced) and checks the next relaunch rearms the manifest for itself and
  finishes the Undo. The windows and the ordinal are also unit-tested in
  `services/kill_point.rs`.
- `invowk cmd smoke portal-sandbox` records available Flatpak/Snap runtime state,
  writes `permission-posture.txt`, preserves portal bus-name diagnostics, and
  runs supported confined smoke checks while skipping clearly when runtimes are
  unavailable. Portal diagnostics are evidence only; they do not imply a
  portals-only migration while the Flatpak keeps full filesystem access.
- `invowk cmd smoke accessibility` keeps the accessibility bridge enabled, uses the
  AT-SPI path, verifies stable anchors across shell/editor/search/Open
  popover/command palette/workspace/properties/preferences/Markdown preview/
  notes/local-history surfaces, and records focus plus text-interface evidence where the host
  exposes it. Markdown preview omission markers are covered with a deliberately
  split anchor scope: the marker that replaces one table row is asserted as a
  labelled AT-SPI cell inside the table grid, while the list-item marker — which
  renders as preview buffer text and so has no accessible object of its own — is
  asserted by a single text-interface assertion. The quoted-paragraph,
  definition-body, and code-block-line markers are not smoke-asserted; anchoring
  them would require giving each its own accessible object. The
  `preview-mode-document-alert` case loads an unreadable Markdown file, enters
  preview-only mode, and asserts exactly one showing "Could Not Open File" alert
  with its Retry and Dismiss buttons, which is the window-hosted copy above the
  preview because the editor column is hidden. Both failed-load cases (and the
  visual lane's `preview-mode-document-alert*` captures) run a second debug
  binary built with the smoke-only `smoke-read-faults` feature, which fails the
  named fixture's document read with `EACCES` (`LUSHTEXT_DENY_READ`), because a
  mode-000 fixture is still readable when the lane runs as root, as the
  scheduled workflow's containers do. The same binary carries the smoke-only
  `smoke-list-budgets` feature: the `workspace-search-capped` and
  `workspace-tree-limited` cases lower the workspace search and sidebar
  directory budgets (`LUSHTEXT_SEARCH_RETAINED_BYTES`,
  `LUSHTEXT_SIDEBAR_DIRECTORY_RETAINED_BYTES`) so small fixtures reach the
  limited-search label and the "Showing X of Y entries" budget row, which the
  real hundreds-of-MiB budgets would not. The lane writes bounded per-scenario manifests, assertion JSONL,
  warning status, screenshots, AT-SPI tree/focus excerpts, `summary.txt`, and
  `summary.json`; unsupported AT-SPI or compositor hosts skip with an explicit
  reason that does not count as coverage. It complements widget tests that
  intentionally set `NO_AT_BRIDGE=1`; action or D-Bus checks alone are not
  counted as accessibility coverage. Pair this lane with
  [`docs/accessibility.md`](accessibility.md) and
  [`docs/accessibility-matrix.md`](accessibility-matrix.md) when reviewing
  user-facing behavior or release readiness. A case manifest should identify
  the matrix row ids it covers so focused runs cannot be mistaken for full
  release coverage.
- The `scan_directory/hidden_on_dotfiles/*` Criterion cases keep a dotfile-heavy
  workspace scan measured with the hidden-files mode on and a populated
  excluded-name set, so the per-entry visibility rule cannot regress silently.
- `invowk cmd smoke performance` runs a small Criterion smoke filter with coarse
  timing artifacts, including worker-side Replace preview generation and
  recovery fixtures for malformed metadata, pending migrations, duplicate
  sidecars, many local-history lineages, first-dirty autosave persistence, and
  bounded transient editor-load admission. The transient-load sublane also runs
  one headless large-Unicode install and records admitted payload weight, queued
  scalar count, GTK slice count, main-loop progress, and final editor residency;
  see [`docs/benchmarks/transient-file-load.md`](benchmarks/transient-file-load.md).
  The lane additionally records bounded editor-load slice cancellation evidence
  (`editor-load-slice-evidence`), closed-file bookmark preview one-active/
  one-latest churn (`bookmark-preview-coordinator-evidence` and
  `notes-preview-coordinator-evidence`), targeted workspace refresh
  expansion-capture independence (`workspace-expansion-capture-evidence`), and
  parallel Replace/Undo hook-registry isolation
  (`replace-undo-hook-isolation-evidence`).
- An opt-in near-supported-limit editor-load diagnostic records fixture size,
  encoding, build profile, environment, resident-memory context, bounded
  cancellation progress, and planned transient ownership without adding a
  default-CI timing or memory gate. Run it explicitly with
  `cargo test -p lushtext-ui --lib near_supported_limit_load_diagnostic --
  --ignored --nocapture`; `LUSHTEXT_NEAR_LIMIT_LOAD_BYTES` bounds the fixture
  for smaller hosts.
- Full fuzz smoke, deep property runs, full mutation, and full benchmark reports
  remain opt-in or scheduled because they are intentionally more expensive.
- `invowk cmd smoke responsiveness` measures long-line responsiveness in a separate
  measurement build (`responsiveness-probes` feature, `target/responsiveness/`)
  under a private headless Mutter on at most 16 CPUs from the inherited mask.
  The nightly workflow runs its `quick` tier per case group as trend evidence
  only and never fails on a budget; budget verdicts and derived thresholds come
  from a `full` run on the reference machine, recorded in
  `docs/next/long-line-documents.md`. Its `keystroke` group re-measures the
  toolkit-floor exception `long-line-protected-view` (C2) recorded: keystrokes
  in editable paragraphs between `L_EDIT_STALL` (3,500) and `L_PROTECT_EDIT`
  (50,000) characters miss B_interact. It is deliberately outside
  `invowk cmd smoke end-user` and `.github/workflows/end-user-smoke.yml` because of its
  length; the same nightly workflow also runs `invowk cmd gtk-axioms` with slow probes
  included.
- Window construction (`bound-window-construction-dispatch`) has two lanes.
  The deterministic pull-request gate is the `window_construction` widget
  module: on a private keyfile GSettings backend it counts real backend writes
  (the settings file's identity and renames onto it) — zero for a steady-state
  construction, none before the first frame and one coalesced flush for a fresh
  profile, one write per resize burst, an exact synchronous flush at the last
  window's close and none at a non-last close, and a write's effects reaching
  other readers before any flush. The measured lane is the responsiveness
  smoke's `baseline/small` case on four profiles (fresh or steady-state,
  keyfile or dconf), reporting startup, construction, first-frame and
  settings-flush spans against B_settle with storage-stall evidence.
- Staged window composition (`first-frame-window-shell`) adds a third
  deterministic gate and widens the measured one. The `window_composition`
  widget module proves that `open`/`activate` return without a window and
  merge, that activation files open in bounded turns, the stage order on real
  painted frames, every forced path issued before each stage, that reads force
  nothing, that revealing staged rails never moves the rail or the pane at every
  preset and text scale, a per-frame allocation trace of the protected chrome,
  the `window-composition` blocker, teardown during each stage, and initial
  focus. The `first-frame-shell` visual-geometry scenario proves the chrome
  pixel-identical between the held first frame and the composed frame
  (invariant `first-frame-shell-chrome`). The responsiveness lane's verdict
  covers every dispatch until composition completes, with each stage's
  dispatch, the first frames' layout and paint phases, and the content fill-in.

GitHub Actions mirrors that split: `.github/workflows/ci.yml` owns the bounded
pull-request lanes, `.github/workflows/end-user-smoke.yml` runs automation,
builder-diagnostics, visual-geometry, visual, crash-recovery, portal/sandbox,
accessibility, performance-smoke, and full benchmark-report artifact lanes on a
schedule or manual dispatch (performance-smoke as two jobs,
`PERFORMANCE_SMOKE_GROUP=search-index` and `io-recovery`, because the whole
lane outran the 30-minute job ceiling), and
`.github/workflows/release-benchmark.yml` attaches a full benchmark report to
tagged release validation.

## Release Validation Expectations

Before a public release, use the normal release preflight plus end-user smoke
lanes that are available on the host:

```sh
invowk cmd test unit
invowk cmd test int
invowk cmd test widget-headless
invowk cmd test prop
invowk cmd fuzz corpus-replay
invowk cmd smoke automation
invowk cmd smoke builder-diagnostics
invowk cmd smoke visual-geometry
invowk cmd smoke visual
invowk cmd smoke crash-recovery
invowk cmd smoke portal-sandbox
invowk cmd smoke accessibility
invowk cmd smoke performance
invowk cmd bench report
```

If a host-dependent lane skips, record the exact missing dependency and the
runner or manual environment that will cover it. A skip is useful evidence about
host support, but it is not proof that the skipped behavior works.

For releases that touch UI, shortcuts, accessible metadata, screen-reader
behavior, visual styling, row factories, transient surfaces, search/list
surfaces, or smoke tooling, add the accessibility release reference:

- Preserve and review `invowk cmd smoke accessibility` artifacts, including
  `build/smoke/accessibility/summary.json`, per-scenario manifests, assertion
  JSONL, AT-SPI excerpts, focus artifacts, environment reports, warning scans,
  and matrix row ids.
- Preserve visual accessibility evidence with `invowk cmd smoke ui` (or
  `invowk cmd smoke visual-geometry` + `invowk cmd smoke visual`) and
  `invowk cmd check smoke-proof` when focus indication, primary control visibility,
  color-not-only state, large text, contrast, reduced motion,
  transparency/readability, or constrained geometry can be affected.
- Run a manual Orca check in a normal GNOME session for the changed workflows,
  especially editor text, caret or selection feedback, shell navigation,
  command palette, Open popover, workspace search, workspace sidebar/file tree,
  document properties, preferences, Markdown preview, notes/bookmarks, local
  history, and destructive or close dialogs. Use
  [`docs/accessibility-orca-checklist.md`](accessibility-orca-checklist.md) so
  environment, Matrix rows, Automated artifacts, Outcome, and Caveats are
  recorded consistently.
- Treat skipped AT-SPI, compositor, visual, or screen-reader coverage as
  unverified until another runner or manual environment covers the same
  behavior. Record the exact environment, matrix rows, and caveat in release
  notes or release validation artifacts.
- Keep the user-facing contract in [`docs/accessibility.md`](accessibility.md)
  synchronized with any changed shortcut, accessible name, announcement
  behavior, stable AT-SPI anchor, smoke scenario, or known platform caveat.

## Lane Boundaries

Keep GTK widgets, compositor behavior, D-Bus or portal state, file chooser
flows, watcher timing, installed package behavior, and AT-SPI coverage out of
property tests, fuzz targets, and mutation defaults. Those lanes are strongest
when they stay deterministic.

Use widget tests for GTK state and allocation contracts whenever possible.
Reach for automation, visual geometry, visual, portal/sandbox, accessibility,
or performance smoke only when the existing widget and integration harnesses
cannot prove the end-user risk. Use visual geometry smoke when a change claims
that unaffected pixels stay unchanged across one same-session layout action, or
when a rendered effect such as a minimap highlight needs pixel-anchor proof; use
visual smoke for standalone rendered state coverage.

When a smoke lane needs automation support, prefer stable actions, accessible
names, read-only debug state, and observable predicates. Avoid coordinate-only
input, fixed sleeps, and broad production debug controls.
