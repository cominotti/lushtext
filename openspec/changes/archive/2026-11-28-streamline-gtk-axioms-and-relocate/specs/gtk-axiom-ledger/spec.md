# Delta Specification: gtk-axiom-ledger

## MODIFIED Requirements

### Requirement: GTK behavioural axioms are recorded in one normative ledger
The project SHALL keep one normative ledger of GTK, GtkListBase, GtkScrollable, and Adwaita behaviours under `gtk4-libadwaita-internals/references/` with stable IDs, dependents, pinning status, verified toolkit versions, and unified `sample` registrations. `make check-gtk-axioms` MUST fail whenever ledger IDs, `catalogue()`, probes, or sample registrations disagree across all ID widths (including 3-digit IDs).

#### Scenario: A design relies on a new GTK behaviour
- **WHEN** a geometry change starts depending on a GTK behaviour not yet in the ledger
- **THEN** the same change adds a ledger entry for it and a `gtk-lush-axioms` catalogue entry, with a probe and a sample registration or a recorded reason it cannot be isolated

#### Scenario: The ledger and the catalogue drift
- **WHEN** a ledger id (2-digit or 3-digit) has no catalogue entry, a catalogue entry has no ledger id, a probed entry lacks its sample registration, or a "Pinned by" cell names a probe that no longer exists
- **THEN** `make check-policy` fails naming the id

#### Scenario: A verified-against version is recorded
- **WHEN** a ledger entry's verified toolkit versions are updated
- **THEN** the versions are copied from the probe's printed observation, with where it ran, not from an assumption

### Requirement: List row cost behaviours are ledger axioms
The ledger SHALL record axioms A108–A111 pinned by isolated probes and samples against the measured toolkit. Each empirical-cost axiom SHALL record magnitudes and assert only documented ratios/bounds stated in its ledger row, distinguishing structural axioms from empirical-cost axioms.

#### Scenario: The ledger rows state the four behaviours
- **WHEN** the ledger rows A108–A111 are read
- **THEN** **A108.** In a presented `GtkListView` with about 205 realized rows (A1), changing the text of every realized row's `GtkLabel` makes the next frame measure every realized row again, off-screen rows included. That frame's layout grows with the realized rows and dominates it. When the row's text widget has a measure that does not depend on its text, the same change costs the frame no layout, and the frame costs the same at 205 realized rows as at 16.
- **AND** **A109.** `GtkInscription`'s constructor builds its Pango layout, and so computes a style for a node with no parent yet. Constructing 205 of them costs several times constructing 205 `GtkLabel`s.
- **AND** **A110.** On a `GtkListView` that is not mapped, removing the rows it has not realized (after and before its realized band) tears down and realizes no row widget, whatever their number; removing realized rows from the end of what is left, `items-changed(len - k, k, 0)`, tears down only the removed rows' widgets, at a cost proportional to `k`, and realizes no other row. The probe also records, without asserting it, whether removing the band from the end of a list scrolled to its middle with unrealized rows still before the band realizes earlier rows.
- **AND** **A111.** Under `GSK_RENDERER=cairo`, each frame of an `AdwDialog`'s open and close animation costs a paint that does not depend on the dialog's content (8 rows or 205). Under the GL renderer the same frames cost a few milliseconds. The probe records both, and returns `FixtureInvalid` on non-Cairo renderers rather than a vacuous pass.

#### Scenario: The design and the programme record cite the axioms
- **WHEN** the `lighten-notes-browser-rows` design and the programme record's exceptions E1–E3 and X1 are read
- **THEN** the design cites these ids, and each exception cites the axiom its remaining cost rests on

#### Scenario: The row cost axioms are probed
- **WHEN** `make gtk-axioms` runs
- **THEN** the A108–A111 probes run via `axiom_probes` under the private headless session, and any CRITICAL or WARNING they provoke fails the lane
- **AND** `make check-gtk-axioms` finds the ledger, catalogue, probes and unified sample registrations in agreement

#### Scenario: A toolkit update changes a row cost
- **WHEN** a GTK update makes a `GtkLabel` row's relayout stop growing with realized rows, or makes `GtkInscription` lay out lazily
- **THEN** the A108 or A109 probe changes verdict, and the ledger, the row text design and the programme record are revisited before any probe is edited

### Requirement: The post-open toolkit costs are ledger axioms
The ledger SHALL record seven axioms, provisionally S1–S7, with the next free ids at the time they are applied. A42–A45 belong to `document-scale-policy`, A46–A51 are applied, and `long-line-protected-view` reserves P1–P8.

- **S1.** A GtkSourceView language whose definition embeds others (HTML) parses its definitions when it is first attached to a buffer, and the cost of that parse, recorded per language. Whether the parsed definitions are shared through the language object across buffers. Whether a private language manager and a buffer created, attached and used on a worker thread, and then handed to the GTK thread and used only there, attach without any GDK, style-manager, style-scheme-manager or main-context access on the worker. Whether a language object from that second manager attaches and highlights on the GTK thread exactly as one from the application's own manager.
- **S2.** The cost of `set_highlight_syntax(true)` against buffer size, with a language attached. The cost of attaching a language to an empty buffer followed by sliced inserts, and the highlight idles those inserts schedule.
- **S3.** The context engine's background analysis runs in dispatches of a fixed slice that the application cannot configure, with the slice constant cited from the GtkSourceView source of the verified version. The priority of those dispatches, and whether the engine reschedules through an idle or a timeout, together with the gap between slices.
- **S4.** GtkTextView's validation dispatch after an insert lays out only the inserted, invalid lines, and its cost grows with their visible characters, in either wrap mode. When the next insert waits for the frame that lays out the previous one, each validation dispatch holds one insert's lines. This extends A31 to inserted lines.
- **S5.** Whether the first write of a keyfile-backend settings file that does not exist yet makes the backend's file monitor reload it and emit `changed` on other instances, including GTK's own settings. This extends A41 to a fresh profile.
- **S6.** Whether the style carried by a lowest-priority tag, through `tabs`, `family` and a relative `scale`, lays out like the view-wide properties. Whether re-tagging a range invalidates only that range. Whether a view outside the `.monospace` zoom and font CSS keeps its gutter usable. What a second view of the same buffer (a `GtkSourceMap`) and the print compositor show under that tag, and whether character-width consumers (right margin, readable-column margins) are right from the tag's metrics. And, for the fallback, whether hiding the paragraphs outside the visible window and revealing them in ranges keeps the scroll anchor and insert mark, and what search, AT-SPI and the minimap see meanwhile.
- **S7.** Whether a `pixels-below-lines` tag can carry the end-of-document overscroll: on an empty last paragraph, for the current-line highlight, the gutter, a `GtkSourceMap` and printing. And the cost of changing `bottom-margin` on a dense document, in both wrap modes.

Each entry SHALL be pinned by an isolated `gtk-lush-axioms` probe, with a registration in the unified `sample` binary (`examples/sample.rs --axiom <id>`) that has an interactive and a `--check` mode. Structural entries SHALL decide verdicts from structural observations only; explicitly designated empirical-cost entries SHALL record magnitudes and assert documented ratios/bounds. The post-open settle design SHALL cite the ids.

#### Scenario: The post-open axioms are probed
- **WHEN** `make gtk-axioms` runs
- **THEN** the S1–S7 probes run under the private headless session, and any CRITICAL or WARNING they provoke fails the lane unless the probe captures it on purpose
- **AND** `make check-gtk-axioms` finds the ledger, catalogue, probes and unified sample registrations in agreement

#### Scenario: The language parse cannot leave the GTK thread
- **WHEN** the S1 probe shows that the worker handoff touches GDK, the style manager or a main context, or that the parsed definitions are not shared through the language object
- **THEN** the language attach stays a GTK dispatch, deferred to a low-priority idle after input-quiet, and the ledger entry records it as a toolkit-floor exception with its measured cost and the drafted upstream report

#### Scenario: The dense overscroll cannot be a tag
- **WHEN** the S7 probe shows that the tag fails on an empty last paragraph or changes what another consumer of the last line's geometry shows
- **THEN** a dense document's overscroll is a margin set before the install, and a later resize-driven change over `B_SETTLE_US` is recorded as a toolkit-floor exception against S7

#### Scenario: Neither restyle mechanism passes
- **WHEN** the S6 probe shows that neither the tag-carried style nor hide-and-reveal meets its conditions
- **THEN** the user-started invalidation on dense documents is recorded as a toolkit-floor exception against S6, with its measured batch cost and a drafted upstream report

### Requirement: An edit's re-analysis and its pacing are a ledger axiom
The ledger SHALL record A85: after an edit in a GtkSourceView buffer whose
language is attached, an idle queued at `G_PRIORITY_HIGH_IDLE` before the edit
dispatches immediately before the context engine's first update, whose
`highlight-updated` comes from a `G_PRIORITY_HIGH_IDLE` source; an idle queued
at `G_PRIORITY_LOW - 1` after the edit dispatches after it and before the first
worker slice; `gtk_source_buffer_ensure_highlight` on an empty range at a
bound, from an idle at `G_PRIORITY_HIGH_IDLE - 1`, re-analyses the edit to the
line after the bound, applies no style tag (only the context-class tags every
analysis maintains), and reports the range in one `highlight-updated`, whose
end is short of the bound exactly when the analysis merged, after which the
first update and the worker find nothing; and removing the language from such
an idle removes the pending first update and worker and changes no text.
Designs that pace an edit's re-analysis SHALL cite A85. A85 SHALL be pinned by
a `gtk-lush-axioms` probe and a unified `sample` registration with an
interactive and a `--check` mode; the sample SHALL also measure ordinary and
context-flipping keys on any document, plain and paced.

#### Scenario: A85 is probed
- **WHEN** `make gtk-axioms` runs
- **THEN** the A85 probe types an ordinary key into a small C document and
  `/*` at the start of 1 MiB of C with no closer, checks the idle order
  around the first update, that a pending worker is removed with the language
  from a `G_PRIORITY_LOW - 1` idle, that paced steps leave the first update
  and the worker nothing, that each step makes exactly one `highlight-updated`
  and no style-tag change (against a control in which `ensure_highlight` over
  the whole document does tag it), and that removing the language between steps
  removes both
- **AND** `make check-gtk-axioms` finds the ledger, catalogue, probe and unified
  sample registration in agreement

#### Scenario: GtkSourceView changes how an edit is re-analysed
- **WHEN** a GtkSourceView update makes `ensure_highlight` apply style tags
  for an empty range, report more than one range per call, or leave the first
  update work after a merged step
- **THEN** the A85 probe fails
- **AND** the paced re-analysis of `bound-context-flip-keystrokes` is
  revisited before the probe is changed

### Requirement: Provider reloads and class swaps are a ledger axiom
The ledger SHALL record A86: after `gtk_css_provider_load_from_string` on a
provider added for the display, even with unchanged text, the next frame
revalidates the CSS of every widget, and its cost grows with the number of
widgets, while a load whose rules match no widget's classes changes no
computed font and re-lays out no text; after a CSS class is swapped on a set of
widgets whose font rules are keyed by that class, those widgets compute the new
font size, and the next frame's cost does not grow with widgets outside the set.
Designs that change the editor font or zoom SHALL cite A86. A86 SHALL be pinned
by a `gtk-lush-axioms` probe and a unified `sample` registration with an
interactive and a `--check` mode.

#### Scenario: A86 is probed
- **WHEN** `make gtk-axioms` runs
- **THEN** the A86 probe measures a reload with unchanged text and a class
  swap on a source view and `.monospace` labels, each in a window without and
  with 2,500 unrelated rows, checks that the reload's frame grows with the rows
  and the class swap's does not, that the view's and labels' Pango font size
  follows the class, and that loading rules keyed by classes no widget carries
  leaves the view's Pango font size and its layout unchanged
- **AND** `make check-gtk-axioms` finds the ledger, catalogue, probe and unified
  sample registration in agreement

#### Scenario: GTK changes how a class swap restyles
- **WHEN** a GTK update makes a class swap on a widget revalidate widgets
  outside its subtree, or a provider reload stop revalidating every widget
- **THEN** the A86 probe fails
- **AND** the zoom classes of `scope-font-zoom-restyle` are revisited before
  the probe is changed

### Requirement: The new axioms' controls run through the helper binary
Inside the relocated `crates/gtk-axioms/` workspace verification crate (outside
`crates/gtk-lush/`), each of the A115/A116 probes SHALL run its control through
the helper binary that the enclosing session exports as `GTK_LUSH_SESSION_BIN`,
and SHALL return `FixtureInvalid`, never `Holds`, when that binary or a control
prerequisite is missing.

#### Scenario: A control cannot run
- **WHEN** either probe runs with `GTK_LUSH_SESSION_BIN` unset, or on a host without `at-spi-bus-launcher` or `xdg-desktop-portal`
- **THEN** the probe's verdict is `FixtureInvalid` with a bounded diagnostic naming what is missing, and the runner fails as for any other control-step failure
