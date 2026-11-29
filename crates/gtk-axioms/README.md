# gtk-lush-axioms

`gtk-lush-axioms` (`crates/gtk-axioms/`, `publish = false`) is a workspace
verification crate outside the GTK Lush family that makes the GTK behaviours
a design relies on observable: one isolated **probe** and one runnable
**sample** mode (`sample --axiom A<id>`) per axiom.

## Workspace Verification Status

This is a workspace verification crate for LushText's GTK axiom ledger. It is
not part of the `crates/gtk-lush/` leaf family and is not a publishable
dependency. Its probes and samples exist so the GTK axiom ledger can be checked
against real GTK without building LushText.

## What an axiom is

An axiom is one precise statement about GTK, `GtkListBase`, `GtkScrollable`,
Adwaita, Pango or GtkSourceView that a geometry, lifecycle or text design
depends on — for example "a zero-height allocation makes a `GtkListView`
rewrite the adjustment its host owns" (A5), or "text tagged invisible is left
out of a paragraph's layout" (A24).
The normative list, with the dependent designs and pinning status of each, is
LushText's ledger,
`.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md`.
An axiom enters it only when a design starts to depend on it.

This crate holds, for every ledger id:

- a catalogue entry (`gtk_lush_axioms::catalogue()`): id, statement, dependent
  designs, and the probe or `None`;
- for a pinnable axiom, a probe `probe_aNN() -> Observation` in
  `src/probes/aNN.rs`: the smallest pure-GTK fixture that shows the
  behaviour, driven to a bounded end;
- for a pinnable axiom, an entry in the unified `examples/sample.rs`
  (`sample --axiom A<id>`) backed by modular builders under `examples/sample/`
  that builds the same fixture, so what a person watches is what CI measures.

An `Observation` carries a verdict — `Holds`, `Violated`, or `FixtureInvalid`
when a control step shows the fixture never reached the state the axiom talks
about — plus every value the probe read and the running GTK and Libadwaita
versions. It encodes as one line of JSON, so a failure after a toolkit update
shows *how* the behaviour moved.

**A probe that stops holding after a toolkit update is an axiom change**, not
a test to adjust: revisit the ledger entry, every dependent design, and every
verification envelope that cites the id first.

## Running

Probes open windows, so they run only in a private headless session:

```sh
invowk cmd gtk-axioms                          # axiom_probes + representative sample --check smokes
invowk cmd gtk-axioms sample --axiom A9 --check   # one sample's headless verdict
invowk cmd gtk-axioms sample --axiom A9           # one sample, interactive, on your desktop
```

`invowk cmd gtk-axioms` runs the probe runner (`tests/axiom_probes.rs`, one isolated
child process per probe under `gtk-lush-proof-harness`) and representative
`sample --check` smoke invocations under `dbus-run-session -- mutter --headless`.
A sample's `--check` exits `0`
(holds), `1` (violated), or `2` (fixture invalid), and refuses with `77`,
before touching GTK, unless `GTK_LUSH_AXIOMS_HEADLESS=1` is set.
With `GTK_LUSH_AXIOMS_SANDBOX=1` (set only by `invowk cmd gtk-axioms runtimes`
inside a GNOME SDK sandbox, which has no session bus), a sample whose probe
drives the compositor's RemoteDesktop (`REMOTE_INPUT_AXIOMS`: A59–A61, A64,
A97) prints `skipped (needs RemoteDesktop): <id>` and exits `0` before
connecting.

From your own gtk-rs code, with GTK and Libadwaita initialized:

```rust,no_run
gtk_lush_axioms::init_toolkit().expect("a display");
let observation = gtk_lush_axioms::probe_a05();
println!("{}", observation.to_json_line());
```

## Adding an axiom

The breakpoint work (`extend-closed-loop-geometry-verification`) added
A14–A18 this way, A19–A20 followed, then A21 (the first window-lifecycle
axiom) and A22 (the first tree-model axiom, whose probe needs no window).
`probe-long-line-toolkit-costs` added A23–A36, the first text-layout,
text-buffer, input-method and GtkSourceView axioms, with the text fixtures
below and the slow marker; A35 and A36 have no in-crate probe, and the
responsiveness lane records them. A37 (text-view validation deferred into
the paint) followed with LushText's scrollbar-warning fix, and A38–A41 (the
GIO GSettings keyfile backend: write cost and thread, coalescing, locking,
`changed` timing) with LushText's coalescing settings writer; their probes use
a private keyfile backend, never the process's default one. A46–A50 (the
first toplevel realize's one-time cost, present and late composition
skipping invisible subtrees, concealed revealers, and breakpoints matching
before or after map) followed with LushText's staged window composition
(`first-frame-window-shell`), with the `CountingWidget` and `PhaseRecorder`
fixtures; A42–A45 belong to `document-scale-policy` (paragraph
delimiters, `chars_in_line` cost, a same-emission language downgrade, and an
unparented widget's armed tick; A43 is verified by source and has no in-crate
probe). A51 (a realize frame
runs on the unmapped window, is never presented, and paces the first visible
frame one `FRAME_INTERVAL` later) followed with LushText's merged
realize-and-present dispatch (`shorten-window-content-fill-in`), with the
`fixtures::a51::Composed` fixture. A67–A73 followed with LushText's post-open
settle (`bound-post-open-settle`): the language-definition parse and its
thread, the highlight toggle and sliced inserts, the context engine's slices
and priorities, validation after an insert and its pacing, the first write of
a fresh keyfile profile, the two restyle mechanisms of a dense document, and
the end-of-document overscroll, with the shared `fixtures::post_open`
fixtures (short-line HTML and dense documents, a reference-sized source view,
timed dispatches, a priority bracket, and a PDF export that counts printed
pages); the A70 sample's `--derive-v-slice` mode bisects `V_SLICE`, and the A69
sample's `--derive-s-bg-highlight` mode bisects `S_BG_HIGHLIGHT` per language.
A84 (the `highlight-updated` coverage test) followed with LushText's chunked
highlighted install (`chunked-highlight-attach`), its sample's
`--chunked-install` mode measuring the paced install per language and its
`--typing-limit` and `--flip-limit` modes the per-key cost of ordinary and
context-flipping keys. A85 (an edit's first update and its paced
re-analysis) followed with LushText's paced re-analysis of edits
(`bound-context-flip-keystrokes`), its sample's `--edit-cost` and
`--flip-cost` modes measuring ordinary and context-flipping keys on any
document, with `--paced` LushText's pacing. A86 (a display provider
reload against a zoom class swapped on the font-following widgets) followed
with LushText's zoom classes (`scope-font-zoom-restyle`); its sample has one
button per mechanism. A87–A91 (what a list view pays per `items-changed`, an
end-of-store batch splice, a tail row expansion, a list's first reveal, and a
row's collapse)
followed with LushText's budgeted workspace lists
(`bound-lists-by-budget-not-count`); each sample measures its two sizes on a
button. The unified `sample` binary prints its usage on `--help`/`-h` and
refuses an unknown argument before GTK starts via `support::dispatch(registry::SAMPLES)`;
a custom sample submodule with its own modes declares `pub(super) const FLAGS: SampleFlags`
and `pub(super) fn run_mode(args: &[String]) -> ExitCode` and wires them into
`examples/sample/registry.rs` (`invowk cmd check gtk-axioms` checks it). Never run a sample without
`--check` outside a private headless session: it opens its window on the
current desktop.
A59–A66 (a capture-phase press claim,
a non-editable view's input method, a stopped `move-cursor` under caret
browsing, drag and drop, key-binding pre-emption, a tail inserted hidden, and
chunk-read cost by iterator positioning) followed with LushText's Protected
View (`long-line-protected-view`); A62 has no in-crate probe (it needs an
AT-SPI bus, like A35), and A59–A61 and A64 are the first probes driven by
real input (below). A115 and A116 (`GTK_A11Y=test` and
`ADW_DISABLE_PORTAL=1`) followed with the private session helper
(`quiet-headless-session-services`): they are the first probes whose control
runs in a nested private session, started through the helper binary the
enclosing session exports as `GTK_LUSH_SESSION_BIN`, so the crate stays a leaf
and starts no session itself (`probes::session_names`; the control child is
the same executable re-run with `GTK_LUSH_AXIOMS_CONTROL`, which every sample
and the probe runner check first). Without that variable, or without a D-Bus
service file for the name, the probe is fixture-invalid; in an SDK sandbox
their samples print `skipped (needs a session bus): <id>`. A117 (announcing
through a `GtkTestATContext` kills the process) is the first probe whose
claim is a crash: its child, the same executable re-run with
`GTK_LUSH_AXIOMS_CONTROL=A117` and core dumps off, makes the call, and the
probe reads how the child died. A134 (GTK 4.24's once-per-process
discarded-frame warning) is the first probe that reads a protocol trace: its
child, re-run with `GTK_LUSH_AXIOMS_CONTROL=A134` and `WAYLAND_DEBUG=client`,
prints the trace on stderr, and the probe's control is an ordered pair of
feedback events in it (`parse_trace`). A135 (`stop-expander-bind-time-child-scans`:
`GtkTreeExpander` calls `is_expandable()` synchronously on every bind, rebind,
`hide-expander` change, and collapse `children` notify, discarding unkept probe
models on return) extends A22's tree-model family. A114
(`slice-large-directory-collapse` R4/D20: a tree list row object nothing
references dies, and the next fetch hands out a new one without its handlers
while the node keeps its expansion) and A118 (on a mapped tree list, removing
bound rows destroys and replaces their row widgets inside `items-changed` and
never reuses one, while removing unbound rows after or before the band changes
none and leaves the band in place) also extend the tree-model family. Every
later axiom follows the same steps. Rewriting an
unpinned axiom from measurement (as A10 was) keeps its id, gives it a probe,
and renames its catalogue entry to the new statement.

When a toolkit release changes a verdict that a supported older toolkit
still has (`adopt-gnome-51`: GNOME 51 ships, GNOME 50 is the floor), the
axiom is **version-qualified** instead of rewritten: set the catalogue entry's
`version_bound` to the first release with the new verdict
(`VersionBound::gtk(4, 24, 0)`, `VersionBound::sourceview(5, 22, 0)`), branch
the probe on `version::catalogued_bound(recorder, id)?.reached()`, asserting
each side's statement, and state both ranges in the ledger row
(`GTK < 4.24` / `GTK ≥ 4.24`); `invowk cmd check gtk-axioms` requires both. A7,
A20, A32 and A103–A106 are written this way.

1. **Ledger row.** Add the row to the ledger table with the next unused id
   (ids are never reused), its statement, and its dependent designs.
2. **Catalogue entry.** Append an `Axiom` to `CATALOGUE` in
   `src/catalogue.rs`, in id order, with `name: "aNN_<slug>"`. If no minimal
   fixture can exhibit it, set `probe: None` and say why in the ledger's
   "Sample" cell (`— <reason>`); you are done.
3. **Probe.** Create `src/probes/aNN.rs` with
   `pub fn probe_aNN() -> Observation`, declare it in `src/probes/mod.rs`
   (`pub(crate) mod aNN;` and `pub use aNN::probe_aNN;`), and set
   `probe: Some(probes::probe_aNN)`. Write it as `Recorder::run` over
   `control` steps (the fixture reached the state; failure is
   `FixtureInvalid`) followed by `axiom` steps (the behaviour holds; failure
   is `Violated`), and `measure` every value before a step checks it. Build
   fixtures from `fixtures` (`HostedList`, `FixedHost`, `BreakpointFixture`,
   `SplitViewFixture`, …); present them with
   `session::Presented::checked`, and wait with `session::settle`, never an
   unbounded loop. A fixture a sample also needs is `pub` and re-exported from
   `fixtures`, and the values the probe drives it with (rows, moves, pages)
   are `pub` constants re-exported from `fixtures::aNN`, so the sample shows
   exactly what the probe measures.
4. **Sample.** Add a builder module under `examples/sample/` (or extend the
   group module for its id range) and register a `SampleEntry` in
   `examples/sample/registry.rs` (`id: NN`, `name: "aNN_<slug>"`, `build`, and
   `FLAGS`/`run_mode` if custom CLI modes are needed), where `build` calls
   `set_fixture`, `add_control` for each trigger, and `set_readout` with the
   values the probe measures.
5. **Run it.** `invowk cmd gtk-axioms` (the probe runner picks the new probe up
   from the catalogue with no edit), then run the new probe five times in
   isolation, for example
   `cargo test -p gtk-lush-axioms --test axiom_probes -- --exact aNN_<slug>`.
   Decide structural axiom verdicts only from structural observations
   (positions, geometry, tag membership, signal and call counts, captured log
   messages, buffer state); designated empirical-cost axioms assert audited
   ratios or bounds where timing/scaling itself is the axiom under test. A
   fixture that reaches its state only after a toolkit time limit grows
   until it does, up to a cap, and the cap is `FixtureInvalid`.
6. **Record.** Fill the row's "Pinned by" (`**probe**:
   `gtk_lush_axioms::probe_aNN`` plus the measured values and the LushText
   consumer tests), "Verified against" (copied from the printed `gtk`/`adw`
   fields, with where it ran), and "Sample" (`` `sample --axiom ANN` ``).
   `invowk cmd check gtk-axioms` fails until the ledger, catalogue, probe, and
   sample registry agree.

## Text fixtures

The text probes (A23–A34) share fixtures in `fixtures`:

- `paragraph(kind, chars, seed)` builds a deterministic paragraph of exactly
  `chars` characters with no line terminator: `ParagraphKind::Ascii`,
  `Multibyte`, or `MinifiedMarkup` (minified HTML with inline script).
- `TextViewFixture` (a monospace `GtkTextView` in a `GtkScrolledWindow`) and
  `SourceViewFixture::html` (the same with a `GtkSourceView` highlighting
  HTML); `invisible_tag` adds an `invisible` tag to a buffer.
- `LogCapture` keeps every warning and critical GLib logs while it is alive,
  so a probe can provoke a toolkit `CRITICAL` on purpose (A29, A32) and read it
  back as a value; dropping it restores the previous log handling. GLib
  accepts one structured-log writer per process, so the first guard installs a
  forwarding writer that hands everything to GLib's default writer while no
  guard is alive.
- `register_probe_im` registers `ProbeImContext` on the `gtk-im-module`
  extension point as `PROBE_IM_ID`; a view selects it with
  `set_im_module(Some(PROBE_IM_ID))`, leaving `GTK_IM_MODULE` and the display
  setting alone. It asks for surrounding text on focus-in, cursor-location
  updates, key filtering and reset, and records each answer's length and
  duration (never the text); `take_im_requests` reads them.
- `text_toolkit_versions` is the Pango and GtkSourceView versions, which
  every text probe records first.

## Real input

GTK 4 has no public way to synthesize a `GdkEvent`, and gesture and
key-binding handlers read the event that started them, so a probe whose
axiom is about what a press or a key does (A59–A61, A64) drives the private
compositor through `org.gnome.Mutter.RemoteDesktop` (`probes/remote_input.rs`,
the same interface the responsiveness lane uses). Those probes present their
fixture in a **fullscreen** window, so widget coordinates are screen
coordinates, and record where each press landed before trusting it. The
samples never inject input in their interactive mode: a person clicks and
types. Touch is not driven: RemoteDesktop touch needs a screen-cast stream,
and the private session runs no PipeWire.

## Slow probes

`Axiom::slow` marks a probe whose fixture must run for seconds. Mark one only
if the pull-request `GTK Axioms` job would otherwise approach its
`timeout-minutes`; never raise the timeout instead. Runners skip a slow probe
unless `GTK_LUSH_AXIOMS_INCLUDE_SLOW=1` and print `skipped (slow): <id>`:
local `invowk cmd gtk-axioms` sets it, the pull-request job passes `0`, and the
nightly responsiveness workflow runs every probe. A slow entry's ledger row
says `**slow**` and that it runs nightly; `invowk cmd check gtk-axioms` enforces it.
A92 is marked slow today (`AdwSidebar` builds 16,384 `GtkListBoxRow`s, taking
seconds).

## Scope

The crate depends on the toolkit crates `gtk4`, `glib`, `libadwaita`,
`pango` and `sourceview5` only, and on no GTK Lush or LushText crate. It spins the default main context only inside a
probe, to a bounded end, as test tooling; it does not own an application's
control flow, define a view DSL, add a state or message system, or replace
Libadwaita adaptive behaviour. It checks the toolkit it runs against: the
workspace builds gtk-rs with the GNOME 50 feature floor, so it cannot load an
older runtime.
