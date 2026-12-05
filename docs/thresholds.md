# Threshold inventory

This is the committed inventory of every integer `const` and `static` in the
production crates' `src/` trees (`#[cfg(test)]` modules, `kani_proofs.rs` and
the `gtk-lush-axioms` probe parameters excluded). `invowk cmd check thresholds`
(`scripts/check-threshold-kinds.py`, part of `invowk cmd check policy`) fails when a
constant has no row, a row has no constant, a value differs from its row, an
in-scope constant is not a power of two without being `derived`, an
`external fact`, a `measurement record` or a recorded exception, an
in-scope constant's rustdoc `Kind:` line is missing or disagrees with its row,
or a presentation cap is not the power of two at or above the former value its
row records as `up from <value>` (for a presentation-cap exception, not that
value exactly).

The rule is in `.agents/rules/rust.md` ("Thresholds are powers of two, rounded
the conservative way"); the classification and the measurements behind every
recorded exception come from `power-of-two-thresholds` (design D1–D14,
`openspec/changes/archive/*-power-of-two-thresholds/`).

## Kinds

In scope (the constant bounds work per dispatch, memory, retained entries or
retries, or decides a feature or tier from a size, length or count):

| Kind | Value |
|---|---|
| `cap` | an internal resource cap: rounded **down** to a power of two |
| `presentation cap` | a cap on what the user sees or gets: rounded **up** to the power of two at or above its former value, recorded as `up from <value>`; never rounded down |
| `coverage window` | rounded **up** to a power of two |
| `retention tier` | rounded **up** (a smaller tier prunes data the user has) |
| `retry budget` | rounded **up** (a smaller budget reports a transient failure) |
| `policy tier` | a power of two aligned with its neighbours, shown in IEC units; a notice threshold or a model parameter that hides nothing |
| `external fact` | exact, cited from its source (a toolkit or format fact) |
| `derived` | computed from named inputs, never rounded |
| `measurement record` | a measured value that decides nothing, exact |

A **presentation cap** (design D12) is any cap whose rounding down could hide,
skip, truncate or drop something a user could observe: results, rows, notes,
markers, entries listed, files a bulk action processes, characters shown or
announced, and the size or length at which a feature turns off. When in doubt,
it is a presentation cap. It rounds up, provided the resource bound it protects
(memory, per-turn GTK time against `B_interact` 8 ms or `B_settle` 16 ms,
worker memory) still holds by measurement; if it does not, the cap keeps its
former value as a recorded exception with that measurement. A fixed layout
shape (the context lines of an excerpt, the sample lines of a peek) is
`out: presentation`, not a cap; a count that cuts a list is a presentation cap.
The retired `text cap` kind's rows (characters announced) are presentation caps.

A kind followed by `, exception` is a **recorded exception**: it keeps an exact
value because a measurement shows the power of two above it breaking the bound
it protects (for a presentation cap), or, for another kind, because the power
of two below it and any measured one above it cost a measured user-visible
loss — at least 0.05 % of a corpus of at least 2,000 files that have the
feature (design D2; this materiality rule decided only whether a cap could
round **down**, which a presentation cap never does). Its rustdoc says
"Kind: <kind>; recorded exception" and gives the measurement.

The rustdoc of every in-scope constant carries a line starting `Kind: <kind>`.

Out of scope, each row names its class as `out: <class>`: `geometry` (sp, px),
`percent` (percentages, permille, the zoom grid), `priority` (GLib, CSS, mark),
`code` (exit codes, errno, hash constants), `time`, `factor` (multipliers,
divisors, units), `rate` (measured rates), `structural` (enum lengths, bucket
and worker counts, capacity hints), `presentation` (how many lines or rows a
surface shows), `identifier` (format versions, discriminants, sentinels),
`tool` (proof tools, fixtures, fuzzing, test helpers and Kani bounds).

## Maintaining it

A new constant fails the check until it has a row. Classify it, round it, give
it a `Kind:` line, then add the row (`scripts/check-threshold-kinds.py --write`
regenerates the table, keeping the kind and reason of every existing row and
marking new ones `UNCLASSIFIED`; review the diff).

<!-- inventory -->

### `crates/cargo-gtk-proof/src/artifacts.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/artifacts.rs` | `MAX_WRITTEN_JSON_BYTES` | 8,388,608 | cap | power of two |

### `crates/cargo-gtk-proof/src/automation.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/automation.rs` | `ARTIFACT_TEXT_LIMIT` | 2,048 | presentation cap | up from 1,200: inside the unchanged 8 MiB JSON caps (D12, task 9.4) |

### `crates/cargo-gtk-proof/src/lib.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/lib.rs` | `MAX_ARTIFACT_JSON_BYTES` | 8,388,608 | cap | power of two |

### `crates/cargo-gtk-proof/src/live.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/live.rs` | `FINAL_GEOMETRY_SAMPLE_COUNT` | 3 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/cargo-gtk-proof/src/live.rs` | `DEFAULT_ANIMATION_STREAM_FRAME_COUNT` | 48 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/cargo-gtk-proof/src/live.rs` | `DEFAULT_ANIMATION_MAX_SAMPLE_SKEW_MS` | 80 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/cargo-gtk-proof/src/live.rs` | `REVEAL_WAIT_TIMEOUT_MS` | 30,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/cargo-gtk-proof/src/live.rs` | `FIRST_FRAME_COMPOSE_SLACK_MS` | 15,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/cargo-gtk-proof/src/live.rs` | `TAB_STRIP_OVERFLOW_TABS` | 40 | out: tool | proof tool fixture data: tabs the `tab-strip-overflow` visual-geometry case restores (`tab-strip-overflow-navigation`) |

### `crates/cargo-gtk-proof/src/model.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/model.rs` | `SUPPORTED_SCHEMA_VERSION` | 1 | out: identifier | format version, discriminant or sentinel (D1) |

### `crates/cargo-gtk-proof/src/png.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/png.rs` | `MAX_COMPRESSED_PNG_BYTES` | 33,554,432 | cap | power of two |
| `crates/cargo-gtk-proof/src/png.rs` | `MAX_DECODED_PNG_BYTES` | 67,108,864 | cap | power of two |
| `crates/cargo-gtk-proof/src/png.rs` | `MAX_PNG_PIXELS` | 16,777,216 | cap | power of two |
| `crates/cargo-gtk-proof/src/png.rs` | `FROZEN_WORKSPACE_ROW_INK_OFFSET` | 25 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/cargo-gtk-proof/src/png.rs` | `ROW_INK_BACKGROUND_DISTANCE` | 40 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/cargo-gtk-proof/src/process.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/process.rs` | `MAX_LOG_BYTES` | 65,536 | cap | power of two |

### `crates/cargo-gtk-proof/src/reveal_fixture.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/reveal_fixture.rs` | `LARGE_DIRECTORY_ENTRIES` | 400 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/cargo-gtk-proof/src/reveal_fixture.rs` | `NESTED_DIRECTORY_ENTRIES` | 300 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/cargo-gtk-proof/src/runner.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/runner.rs` | `OPEN_POPOVER_LIST_CAP_TOLERANCE` | 12 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/cargo-gtk-proof/src/runner.rs` | `OPEN_POPOVER_VIEWPORT_SHADOW_TOLERANCE` | 8 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/cargo-gtk-proof/src/runner.rs` | `REVEALED_NEIGHBOUR_LIMIT` | 8 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/cargo-gtk-proof/src/warnings.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/cargo-gtk-proof/src/warnings.rs` | `WARNING_TEXT_LIMIT` | 2,048 | presentation cap | up from 1,200: inside the unchanged 8 MiB JSON caps (D12, task 9.4) |

### `crates/gtk-lush-adoption-lab/src/widgets_page.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/gtk-lush-adoption-lab/src/widgets_page.rs` | `SLICE_DEMO_ROWS` | 1,000 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/gtk-lush/proof-harness/src/lib.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/gtk-lush/proof-harness/src/lib.rs` | `TEST_FAILURE_EXIT_CODE` | 101 | out: code | exit code, errno or hash constant (D1) |
| `crates/gtk-lush/proof-harness/src/lib.rs` | `UNSUPPORTED_HOST_EXIT_CODE` | 77 | out: code | exit code, errno or hash constant (D1) |
| `crates/gtk-lush/proof-harness/src/lib.rs` | `DEFAULT_TEST_ATTEMPTS` | 2 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/gtk-lush/proof-harness/src/session/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/gtk-lush/proof-harness/src/session/mod.rs` | `SESSION_HYGIENE_EXIT_CODE` | 93 | out: code | exit code, errno or hash constant (D1) |
| `crates/gtk-lush/proof-harness/src/session/mod.rs` | `DBUS_SOCKET_PATH_MAX` | 99 | external fact | exact, cited from its source |

### `crates/gtk-lush/proof-harness/src/session/verdict.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/gtk-lush/proof-harness/src/session/verdict.rs` | `DETAIL_LIMIT` | 256 | presentation cap | up from 240: bytes of one `SESSION-HYGIENE:` detail line |

### `crates/gtk-lush/tasks/src/lib.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/gtk-lush/tasks/src/lib.rs` | `DEFAULT_MAX_CONCURRENT_SPAWNS` | 8 | cap | power of two |
| `crates/gtk-lush/tasks/src/lib.rs` | `COMPLETION_PRIORITY_VALUE` | 124 | out: priority | GLib, CSS, mark or gutter priority (D1) |
| `crates/gtk-lush/tasks/src/lib.rs` | `COMPLETIONS_BEFORE_YIELD` | 8 | cap | power of two |

### `crates/gtk-lush/widgets/src/clip_geometry.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/gtk-lush/widgets/src/clip_geometry.rs` | `UNBOUNDED_MAX_WIDTH` | -1 | out: identifier | GObject `max-width` property sentinel disabling the horizontal cap (`normalize_max_width` maps `< 0` to `None`) |

### `crates/lushtext-model/src/automation/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/automation/mod.rs` | `AUTOMATION_WORKFLOW_EVENT_LIMIT` | 128 | presentation cap | up from 128: events an automation client receives (D12) |

### `crates/lushtext-model/src/budgets/attention_refresh.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/budgets/attention_refresh.rs` | `ATTENTION_REFRESH_DURATION_MULTIPLIER` | 10 | out: factor | factor, divisor or unit (D1) |

### `crates/lushtext-model/src/budgets/construction_spans.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/budgets/construction_spans.rs` | `MAX_CONSTRUCTION_STAGES` | 64 | coverage window | rounded up (D5) |

### `crates/lushtext-model/src/budgets/list_budget.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/budgets/list_budget.rs` | `LIST_TURN_SLICE_US` | 4,000 | out: time | time unit; `B_INTERACT_US / 2`, half the interaction budget per list turn (`bound-lists-by-budget-not-count` D2) |
| `crates/lushtext-model/src/budgets/list_budget.rs` | `LIST_RETIREMENT_UNIT_ROWS` | 16 | cap | power of two; rows one sliced-retirement unit removes, sized so `LIST_TURN_SLICE_US` plus one unit's teardown fits `B_INTERACT_US` (`lighten-notes-browser-rows` D4, task 1.4) |
| `crates/lushtext-model/src/budgets/list_budget.rs` | `LIST_FIRST_ROWS` | 32 | coverage window | power of two, rounded up; covers the tallest viewport the notes browser (700 sp) and palette (400 px) show, about 20 rows at the smallest row height (`lighten-notes-browser-rows` D5) |
| `crates/lushtext-model/src/budgets/list_budget.rs` | `LIST_GROWTH_STEP_ROWS` | 32 | cap | power of two, rounded down; rows a growth frame realizes, about 5 ms of layout (64 measured 10.3–10.6 ms, task 6) |
| `crates/lushtext-model/src/budgets/list_budget.rs` | `LIST_GROWTH_BAND_ROWS` | 256 | coverage window | power of two, rounded up over GTK's about 205 realized rows (A1); past it the rest is listed at once |

### `crates/lushtext-model/src/budgets/responsiveness_budget.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `B_INTERACT_US` | 8,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `B_SETTLE_US` | 16,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `REFERENCE_FRAME_US` | 8,333 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `INPUT_TO_FRAME_FRAMES` | 2 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `INPUT_TO_FRAME_US` | 16,666 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `SCROLL_P95_FRAME_GAP_US` | 8,333 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `SCROLL_FRAME_GAP_PERCENTILE` | 95 | out: percent | percentage, permille or zoom percent (D1) |
| `crates/lushtext-model/src/budgets/responsiveness_budget.rs` | `HISTOGRAM_BUCKETS` | 24 | out: structural | enum length, bucket or worker count, or capacity hint (D1) |

### `crates/lushtext-model/src/budgets/size_units.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/budgets/size_units.rs` | `KIB` | 1,024 | out: factor | factor, divisor or unit (D1) |

### `crates/lushtext-model/src/document/buffer_replacement.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/buffer_replacement.rs` | `SYNCHRONOUS_REPLACEMENT_THRESHOLD_BYTES` | 524,288 | cap | 512 KiB: laid out within 6.2 ms of main at 512-704 KiB (D8, task 5.3) |
| `crates/lushtext-model/src/document/buffer_replacement.rs` | `REPLACEMENT_CLEAR_SLICE_CHARS` | 65,536 | cap | power of two |
| `crates/lushtext-model/src/document/buffer_replacement.rs` | `REPLACEMENT_INSERT_SLICE_BYTES` | 262,144 | cap | power of two |
| `crates/lushtext-model/src/document/buffer_replacement.rs` | `V_SLICE` | 16,384 | cap | 16,384: lane dispatches within main's, laid out no slower (D8, task 5.2) |

### `crates/lushtext-model/src/document/cursor_step.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/cursor_step.rs` | `L_LOGICAL_CURSOR_STEP` | 256 | policy tier | power of two: above it an arrow step in a left-to-right paragraph is answered logically, which lands on the same place (A107); hides nothing (`adopt-gnome-51` L2) |

### `crates/lushtext-model/src/document/document_scale.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/document_scale.rs` | `S_SYNTAX` | 1,048,576 | presentation cap | up from 1,048,576: plain-text highlighting turns off above it (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::HTML` | 47,104 | presentation cap, exception | up from 47,104, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::MARKDOWN` | 327,680 | presentation cap, exception | up from 327,680, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::RUST` | 188,416 | presentation cap, exception | up from 188,416, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::JSON` | 24,576 | presentation cap, exception | up from 24,576, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::C` | 86,016 | presentation cap, exception | up from 86,016, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::PYTHON` | 49,152 | presentation cap, exception | up from 49,152, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::JAVASCRIPT` | 18,432 | presentation cap, exception | up from 18,432, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::TYPESCRIPT` | 10,752 | presentation cap, exception | up from 10,752, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::YAML` | 147,456 | presentation cap, exception | up from 147,456, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::XML` | 135,168 | presentation cap, exception | up from 135,168, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::CSS` | 37,888 | presentation cap, exception | up from 37,888, kept: A69's sweep derived it as the largest passing CSS size, so 64 KiB fails (cited; D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `attach_threshold::SHELL` | 39,936 | presentation cap, exception | up from 39,936, kept: A69's sweep: the power of two above fails its attach bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `typing_threshold::HTML` | 16,384 | presentation cap | up from 16,384: highlighting turns off above it (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `typing_threshold::JSON` | 20,480 | presentation cap, exception | up from 20,480, kept: A69's sweep: the power of two above fails the typing bound (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `MODEL_MARKDOWN_CAP` | 524,288 | policy tier | power of two |
| `crates/lushtext-model/src/document/document_scale.rs` | `S_SYNTAX_OTHER` | 48,128 | presentation cap, exception | up from 48,128, kept: A69's sweep (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_SYNTAX` | 2,000 | presentation cap, exception | up from 2,000, kept: 2,048 breaks MAX_SYNTAX_PARAGRAPH_BYTES <= HIGHLIGHT_CHUNK_BYTES (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `S_MINIMAP` | 10,000,000 | presentation cap, exception | up from 10,000,000, kept: M10, a 16 MiB open with the minimap 37-38 ms vs main 23-27 ms and one settle past the 10 s cap (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_MINIMAP` | 22,000 | presentation cap, exception | up from 22,000, kept: M14 measured the minimap-on background dispatch at 32,768 13.4 ms worse than main's at 22,000 (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_INVISIBLES` | 50,000 | presentation cap, exception | up from 50,000, kept: it must not exceed L_PROTECT_EDIT (Protected View has invisibles off, C2 D10; asserted) (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_SEARCH_HIGHLIGHT` | 16,384 | presentation cap | up from 10,000: M14, find worst 9.6-10.0 ms vs main 6.5-8.6 ms (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_WRAP_EDIT` | 8,192 | presentation cap | up from 8,192: word wrap turns off above it (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_PROTECT` | 512 | presentation cap | up from 500: Protected View length gate (D7) (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_EDIT_STALL` | 3,500 | measurement record | measured, decides nothing (D2) |
| `crates/lushtext-model/src/document/document_scale.rs` | `L_PROTECT_EDIT` | 50,000 | presentation cap, exception | up from 50,000, kept: the maintainer's editability contract; C5 measured the keystroke cost rising past it (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `N_VISIBLE` | 262,144 | cap | rounded down (D4) |
| `crates/lushtext-model/src/document/document_scale.rs` | `V_BATCH` | 65,536 | presentation cap | up from 56,000: N_DENSE 256 (main 250); M11, folded page worst 10.9-15.0 ms vs main 11.3-19.2 ms at 100 % and 50 % zoom (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `R_BATCH` | 256 | coverage window | 224 rounded up to 256 (D5) |
| `crates/lushtext-model/src/document/document_scale.rs` | `UNDO_TOTAL_BYTES` | 67,108,864 | presentation cap | up from 50,000,000: undo turns off above it (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `HISTORY_SAVE_ONLY_BYTES` | 16,777,216 | presentation cap | up from 10,000,000: M10, periodic capture at the tier worst dispatch under 1 ms (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `HISTORY_UNAVAILABLE_BYTES` | 67,108,864 | presentation cap | up from 50,000,000: local history turns off above it (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `REFUSE_TO_OPEN` | 536,870,912 | presentation cap | up from 500,000,000: opening is refused above it (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `MULTIPLIER_WITH_UNDO` | 3 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-model/src/document/document_scale.rs` | `MULTIPLIER_WITHOUT_UNDO` | 2 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-model/src/document/document_scale.rs` | `PRESENTATION_MASK` | `expr: ScaleFeature::Undo.bit() - 1` | out: identifier | format version, discriminant or sentinel (D1) |
| `crates/lushtext-model/src/document/document_scale.rs` | `byte_tier_reference::DISABLE_SYNTAX_HIGHLIGHTING` | 16,777,216 | presentation cap | up from 10,000,000: independent mirror of HISTORY_SAVE_ONLY_BYTES (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `byte_tier_reference::DISABLE_UNDO_HISTORY` | 67,108,864 | presentation cap | up from 50,000,000: reference mirror of UNDO_TOTAL_BYTES (D12) |
| `crates/lushtext-model/src/document/document_scale.rs` | `byte_tier_reference::REFUSE_TO_OPEN` | 536,870,912 | presentation cap | up from 500,000,000: reference mirror of REFUSE_TO_OPEN (D12) |

### `crates/lushtext-model/src/document/editor_memory.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/editor_memory.rs` | `EDITOR_MEMORY_UPPER_BUDGET_BYTES` | 268,435,456 | cap | power of two |
| `crates/lushtext-model/src/document/editor_memory.rs` | `EDITOR_MEMORY_LOWER_WATER_BYTES` | `expr: Bytes::from_bytes( EDITOR_MEMORY_UPPER_BUDGET_BYTES .as_bytes() .saturating_mul(90) / 100, )` | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-model/src/document/editor_memory.rs` | `EVICTED_EDITOR_BOOKKEEPING_BYTES` | 4,096 | coverage window | power of two, rounded up |
| `crates/lushtext-model/src/document/editor_memory.rs` | `PROTECTED_BOUNDARY_BYTES` | 128 | coverage window | power of two, rounded up |

### `crates/lushtext-model/src/document/file_load.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/file_load.rs` | `TRANSIENT_LOAD_SHARED_BUDGET_BYTES` | 268,435,456 | cap | power of two |
| `crates/lushtext-model/src/document/file_load.rs` | `TRANSIENT_LOAD_FIXED_OVERHEAD_BYTES` | 1,048,576 | cap | power of two |
| `crates/lushtext-model/src/document/file_load.rs` | `TRANSIENT_LOAD_SOURCE_MULTIPLIER` | 8 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-model/src/document/file_load.rs` | `LIVE_RESIDENCY_BYTES_PER_CHAR` | 4 | external fact | exact, cited from its source |
| `crates/lushtext-model/src/document/file_load.rs` | `DECODED_BODY_SOURCE_MULTIPLIER` | 3 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-model/src/document/file_load.rs` | `SYNCHRONOUS_INSTALL_THRESHOLD_BYTES` | 524,288 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-model/src/document/file_load.rs` | `INSTALL_SLICE_BYTES` | 262,144 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-model/src/document/file_load.rs` | `MAX_ADMITTED_FILE_LOADS` | 8 | cap | power of two |
| `crates/lushtext-model/src/document/file_load.rs` | `MAX_CONSECUTIVE_ACTIVE_BYPASSES` | 2 | cap | power of two |

### `crates/lushtext-model/src/document/held_input.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/held_input.rs` | `HELD_TEXT_CAP_BYTES` | 4,096 | presentation cap | up from 4,096: typed text kept during install (D12) |

### `crates/lushtext-model/src/document/highlight_chunking.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/highlight_chunking.rs` | `HIGHLIGHT_CHUNK_BYTES` | 8,192 | cap | power of two |
| `crates/lushtext-model/src/document/highlight_chunking.rs` | `MAX_SYNTAX_PARAGRAPH_BYTES` | 8,003 | derived | computed from named inputs; not rounded (D2) |

### `crates/lushtext-model/src/document/paragraph_boundary.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/paragraph_boundary.rs` | `FALSE_SEPARATOR_LEADS #[cfg(not(kani))]` | 4 | out: structural | enum length, bucket or worker count, or capacity hint (D1) |
| `crates/lushtext-model/src/document/paragraph_boundary.rs` | `DELIMITER_SEARCH_CHUNK #[cfg(not(kani))]` | 65,536 | cap | power of two |
| `crates/lushtext-model/src/document/paragraph_boundary.rs` | `PROFILE_THRESHOLD_COUNT` | 6 | out: structural | enum length, bucket or worker count, or capacity hint (D1) |
| `crates/lushtext-model/src/document/paragraph_boundary.rs` | `MAX_PROFILED_OFFSETS #[cfg(not(kani))]` | 256 | cap | power of two |
| `crates/lushtext-model/src/document/paragraph_boundary.rs` | `MAX_DENSITY_WINDOW #[cfg(not(kani))]` | 256 | cap | power of two |
| `crates/lushtext-model/src/document/paragraph_boundary.rs` | `MAX_PROFILED_OFFSETS #[cfg(kani)]` | 4 | out: tool | Kani harness bound (D1) |
| `crates/lushtext-model/src/document/paragraph_boundary.rs` | `MAX_DENSITY_WINDOW #[cfg(kani)]` | 4 | out: tool | Kani harness bound (D1) |

### `crates/lushtext-model/src/document/paragraph_wrap.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/paragraph_wrap.rs` | `REWRAP_MARGIN` | 1,024 | coverage window | power of two, rounded up |

### `crates/lushtext-model/src/document/protected_fold.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/protected_fold.rs` | `N_HEAD` | 10,000 | presentation cap, exception | up from 10,000, kept: C2's sweep, 16.1 ms at 14,000 wrap off and 20.7 ms at 20,000 wrap on, so 16,384 fails (cited; D12) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `A28_MEASURED_ADVANCE_UNITS` | 9,011 | external fact | exact, cited from its source |
| `crates/lushtext-model/src/document/protected_fold.rs` | `A28_MAX_ZOOM_PERCENT` | 400 | out: percent | percentage, permille or zoom percent (D1) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `A28_SAFE_CHARS` | 59,579 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `R_FOLD` | 256 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `R_FOLD_MIN_ZOOM_PERCENT` | 50 | out: percent | percentage, permille or zoom percent (D1) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `N_DENSE` | 256 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `HEAD_CAP` | `expr: CharCount::new(min_u64( min_u64(N_VISIBLE, N_HEAD.as_chars()), A28_SAFE_CHARS.as_chars(), ))` | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `N_INSPECT` | 512 | presentation cap | up from 500: characters the Line Inspector shows (D7) (D12) |
| `crates/lushtext-model/src/document/protected_fold.rs` | `MAX_R_FOLD` | 256 | cap | power of two |
| `crates/lushtext-model/src/document/protected_fold.rs` | `FoldRange::RETAINED_BYTES` | `expr: Bytes::from_bytes(std::mem::size_of::<Self>() as u64)` | derived | computed from named inputs; not rounded (D2) |

### `crates/lushtext-model/src/document/protected_install.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/protected_install.rs` | `MAX_UTF8_SCALAR_BYTES` | 4 | external fact | exact, cited from its source |
| `crates/lushtext-model/src/document/protected_install.rs` | `MIN_TAIL_SLICE_BYTES` | 4 | external fact | the longest UTF-8 scalar |
| `crates/lushtext-model/src/document/protected_install.rs` | `MAX_SLICE_BYTES` | 262,144 | cap | power of two |
| `crates/lushtext-model/src/document/protected_install.rs` | `B_SETTLE_US` | `expr: crate::budgets::responsiveness_budget::B_SETTLE_US` | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/document/protected_install.rs` | `PROTECTED_TAIL_COST_NS_PER_KIB` | 26,000 | out: rate | measured rate (D1) |
| `crates/lushtext-model/src/document/protected_install.rs` | `PROTECTED_CLEAR_COST_NS_PER_KIB` | 26,000 | out: rate | measured rate (D1) |
| `crates/lushtext-model/src/document/protected_install.rs` | `PROTECTED_SLICE_MARGIN_PERCENT` | 100 | out: percent | percentage, permille or zoom percent (D1) |
| `crates/lushtext-model/src/document/protected_install.rs` | `PROTECTED_TAIL_SLICE_BYTES` | 262,144 | cap | power of two |
| `crates/lushtext-model/src/document/protected_install.rs` | `PROTECTED_CLEAR_SLICE_BYTES` | 262,144 | cap | power of two |
| `crates/lushtext-model/src/document/protected_install.rs` | `PROTECTED_TAIL_SCAN_BYTES` | 33,554,432 | cap | power of two |

### `crates/lushtext-model/src/document/reanalysis_pacing.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/reanalysis_pacing.rs` | `REANALYSIS_ALLOWANCE_US` | `expr: B_SETTLE_US.as_us()` | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/document/reanalysis_pacing.rs` | `STEP_TARGET_US` | 2,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/document/reanalysis_pacing.rs` | `FIRST_STEP_CHARS` | 512 | coverage window | power of two, rounded up |
| `crates/lushtext-model/src/document/reanalysis_pacing.rs` | `MIN_STEP_CHARS` | 128 | cap | power of two |
| `crates/lushtext-model/src/document/reanalysis_pacing.rs` | `MAX_STEP_CHARS` | 1,048,576 | cap | power of two |
| `crates/lushtext-model/src/document/reanalysis_pacing.rs` | `MAX_STEPS` | 256 | cap | power of two |

### `crates/lushtext-model/src/document/surrounding_text.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/surrounding_text.rs` | `SURROUNDING_WINDOW_CHARS` | 1,024 | presentation cap | up from 1,024: context an input method receives (D12) |
| `crates/lushtext-model/src/document/surrounding_text.rs` | `SURROUNDING_MAX_SELECTION_CHARS` | 8,192 | presentation cap | up from 8,192: selection an input method receives (D12) |

### `crates/lushtext-model/src/persistence/migration_ledger/protocol.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/persistence/migration_ledger/protocol.rs` | `PROTOCOL_KIND_COUNT` | 6 | out: tool | verification model scope (Kani harnesses and conformance driver; matches `MigrationKind::ALL.len()`) |

### `crates/lushtext-model/src/persistence/orphan_relink.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/persistence/orphan_relink.rs` | `ORPHAN_SUGGESTION_MAX_CANDIDATES` | 512 | cap | maximum workspace candidate paths checked during bounded advisory matching per orphan (`move-files-and-relink-orphaned-sidecars`) |
| `crates/lushtext-model/src/persistence/orphan_relink.rs` | `ORPHAN_SUGGESTION_MAX_MILLIS` | 50 | out: time | wall-clock millisecond cap per orphan advisory candidate scan (`move-files-and-relink-orphaned-sidecars`) |

### `crates/lushtext-model/src/persistence/recent_document.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/persistence/recent_document.rs` | `age_label::MINUTE` | 60 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/persistence/recent_document.rs` | `age_label::HOUR` | 3,600 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-model/src/persistence/recent_document.rs` | `age_label::DAY` | 86,400 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-model/src/workspace/content_search.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/workspace/content_search.rs` | `MAX_SEARCH_MATCH_LINE_BYTES` | 4,096 | presentation cap | up from 4,096: past it a match line is cut (D12) |
| `crates/lushtext-model/src/workspace/content_search.rs` | `MAX_REPLACE_PREVIEW_ROWS` | 16,384 | presentation cap | up from 10,000: M3, preview worst dispatch 27.8-29.2 ms vs main 26.0-28.6 ms, 64 MiB budget unchanged (D12) |
| `crates/lushtext-model/src/workspace/content_search.rs` | `MAX_REPLACE_PREVIEW_BYTES` | 67,108,864 | presentation cap | up from 67,108,864: past it Replace Preview omits rows (D12) |
| `crates/lushtext-model/src/workspace/content_search.rs` | `MAX_REPLACE_DIAGNOSTIC_ENTRIES` | 32 | presentation cap | up from 32: diagnostics a user reads after Replace All (D12) |
| `crates/lushtext-model/src/workspace/content_search.rs` | `MAX_REPLACE_DIAGNOSTIC_BYTES` | 32,768 | presentation cap | up from 32,768: diagnostic text a user reads (D12) |
| `crates/lushtext-model/src/workspace/content_search.rs` | `BEYOND_BUDGET_REPORT_INTERVAL_MS` | 250 | out: time | cadence of the running found count (`bound-lists-by-budget-not-count` D4) |
| `crates/lushtext-model/src/workspace/content_search.rs` | `MAX_REPLACE_SKIP_LIST_BYTES` | 4,194,304 | presentation cap | up from 4,194,304: new; path bytes the skip list keeps, which lists every file of a 16,384-file run at typical path lengths and counts the rest (`stream-replace-all` D7) |

### `crates/lushtext-model/src/workspace/workspace_search.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/workspace/workspace_search.rs` | `WORKSPACE_SEARCH_FALLBACK_ENTRY_LIMIT` | 65,536 | presentation cap | up from 65,536: past it the search is incomplete (D12) |
| `crates/lushtext-model/src/workspace/workspace_search.rs` | `WORKSPACE_SEARCH_FALLBACK_PATH_BYTE_LIMIT` | 8,388,608 | presentation cap | up from 8,388,608: past it the search is incomplete (D12) |

### `crates/lushtext-model/src/workspace/workspace_visibility.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/workspace/workspace_visibility.rs` | `SNAPSHOT_EXCLUDED_NAMES_LIMIT` | 64 | presentation cap | up from 64: names an automation snapshot lists (D12) |

### `crates/lushtext-services/src/editor_io/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/editor_io/mod.rs` | `MAX_LOSSY_PREVIEW_ISSUES` | 8 | presentation cap | up from 8: issues the lossy-decode preview lists (D12) |
| `crates/lushtext-services/src/editor_io/mod.rs` | `LOAD_PROCESSING_CHUNK_BYTES` | 262,144 | cap | power of two |
| `crates/lushtext-services/src/editor_io/mod.rs` | `DIRECT_LOAD_PROCESSING_THRESHOLD_BYTES` | 1,048,576 | cap | power of two |
| `crates/lushtext-services/src/editor_io/mod.rs` | `ROUND_TRIP_CHUNK_BYTES` | 65,536 | cap | power of two |

### `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` | `BLOCK` | 64 | out: structural | AVX2 block layout: two 256-bit vectors of lead positions (D1) |
| `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` | `BLOCK_READ` | 66 | out: structural | AVX2 block layout: two 256-bit vectors of lead positions (D1), plus the last lead's two continuation bytes |
| `crates/lushtext-services/src/editor_io/text_scans/health_avx2.rs` | `HALF` | 32 | out: structural | AVX2 block layout: two 256-bit vectors of lead positions (D1) |

### `crates/lushtext-services/src/filesystem/sys.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/filesystem/sys.rs` | `READ_CHUNK_BYTES` | 65,536 | cap | power of two |

### `crates/lushtext-services/src/filesystem/write_protocol.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/filesystem/write_protocol.rs` | `MAX_TEMP_NAME_ATTEMPTS` | 8 | cap | power of two |

### `crates/lushtext-services/src/instrumentation/conformance/draft_service.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/instrumentation/conformance/draft_service.rs` | `DRAFT_IDS` | 3 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/instrumentation/conformance/draft_service.rs` | `INITIAL_LAYOUT_BITS` | 8 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/instrumentation/conformance/draft_service.rs` | `BASE_MTIME_SECS` | 1,700,000,000 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/lushtext-services/src/instrumentation/conformance/local_history.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/instrumentation/conformance/local_history.rs` | `HISTORY_DOCS` | 4 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/lushtext-services/src/instrumentation/conformance/replace_shell.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/instrumentation/conformance/replace_shell.rs` | `REPLACE_FILES` | 3 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/instrumentation/conformance/replace_shell.rs` | `AMPLE_FREE_BYTES` | 1,099,511,627,776 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/lushtext-services/src/instrumentation/read_fault.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/instrumentation/read_fault.rs` | `EACCES #[cfg(feature="smoke-read-faults")]` | 13 | out: code | exit code, errno or hash constant (D1) |

### `crates/lushtext-services/src/instrumentation/responsiveness_log.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `PROBE_LOG_VERSION` | 1 | out: identifier | format version, discriminant or sentinel (D1) |
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `EVIDENCE_CHANNEL_CAPACITY` | 4,096 | cap | power of two |
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `DEFAULT_LATE_THRESHOLD_US` | 1,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `SECOND_RECORD_INTERVAL_US` | 1,000,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `TOP_K_RECORD_INTERVAL_US` | 5,000,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `TOP_K` | 16 | cap | power of two |
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `DEFAULT_FRAME_PHASE_FRAMES` | 4 | cap | power of two |
| `crates/lushtext-services/src/instrumentation/responsiveness_log.rs` | `MAX_FRAME_PHASE_FRAMES` | 16,384 | coverage window | rounded up (D5) |

### `crates/lushtext-services/src/notes/bookmark_excerpt.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/notes/bookmark_excerpt.rs` | `BOOKMARK_EXCERPT_CONTEXT_BEFORE_LINES` | 3 | out: presentation | presentation shape: rows or lines a surface shows (D1) |
| `crates/lushtext-services/src/notes/bookmark_excerpt.rs` | `BOOKMARK_EXCERPT_CONTEXT_AFTER_LINES` | 7 | out: presentation | presentation shape: rows or lines a surface shows (D1) |
| `crates/lushtext-services/src/notes/bookmark_excerpt.rs` | `BOOKMARK_EXCERPT_SCAN_BYTE_LIMIT` | 1,048,576 | presentation cap | up from 1,048,576: past it a bookmark has no excerpt (D12) |
| `crates/lushtext-services/src/notes/bookmark_excerpt.rs` | `BOOKMARK_EXCERPT_SCAN_LINE_LIMIT` | 32,768 | presentation cap | up from 20,000: M12, 28.8-28.9 MiB peak vs main 28.1-28.5, under 1 ms; the 1 MiB byte limit bounds it (D12) |
| `crates/lushtext-services/src/notes/bookmark_excerpt.rs` | `BOOKMARK_EXCERPT_LINE_CHAR_LIMIT` | 4,096 | presentation cap | up from 4,096: characters an excerpt line shows (D12) |
| `crates/lushtext-services/src/notes/bookmark_excerpt.rs` | `BOOKMARK_EXCERPT_CANCELLATION_CHECK_LINES` | 1,024 | cap | power of two |

### `crates/lushtext-services/src/notes/markdown_render/inline_footnotes.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/notes/markdown_render/inline_footnotes.rs` | `MAX_INLINE_FOOTNOTE_REPLACEMENTS` | 16,384 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-services/src/notes/markdown_render/inline_footnotes.rs` | `LOWERING_CANCEL_CHECK_BYTES` | 4,096 | cap | power of two |

### `crates/lushtext-services/src/notes/markdown_render/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_SOURCE_BYTES` | 4,194,304 | presentation cap | up from 4,194,304: past it the preview is limited (D12) |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_EVENTS` | 65,536 | presentation cap | up from 50,000: M13, planning 35.1-35.4 MiB vs 33.1-33.5, projection worst 0.6-2.3 ms (D12) |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_STRUCTURE_DEPTH` | 128 | presentation cap | up from 128: deeper structure is omitted from the preview (D12) |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_EMBED_DESCRIPTORS` | 256 | presentation cap | up from 256: embeds past it are omitted (D12) |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_RETAINED_BYTES` | 8,388,608 | presentation cap | up from 8,388,608: past it the preview is limited (D12) |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MARKDOWN_EVENTS_PER_PROJECTION_SLICE` | 256 | cap | power of two |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MARKDOWN_BYTES_PER_PROJECTION_SLICE` | 262,144 | cap | power of two |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_CARRIED_EMBED_BYTES` | 65,536 | presentation cap | up from 65,536: a larger embed falls back (D12) |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_CARRIED_TABLE_CELLS` | 1,024 | presentation cap | up from 1,000: M13, table build worst 10.3-12.3 ms vs main 10.8-11.4 ms (D12) |
| `crates/lushtext-services/src/notes/markdown_render/mod.rs` | `MAX_MARKDOWN_PLACEHOLDER_WIDGETS` | 64 | presentation cap | up from 64: placeholders past it are omitted (D12) |

### `crates/lushtext-services/src/palette/fuzzy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/palette/fuzzy.rs` | `PALETTE_CANCEL_CHECK_INTERVAL` | 256 | cap | power of two |
| `crates/lushtext-services/src/palette/fuzzy.rs` | `PALETTE_CATEGORY_CANDIDATE_BYTES` | 36 | external fact | the pinned layout of one ranked row's peak (a 32-byte retained candidate plus its `u32` ordinal), checked by a `const` assertion on 64-bit targets (`drill-down-palette-categories` D3) |

### `crates/lushtext-services/src/palette/index/arena.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/palette/index/arena.rs` | `NO_DIR` | 4,294,967,295 | out: identifier | format version, discriminant or sentinel (D1) |
| `crates/lushtext-services/src/palette/index/arena.rs` | `IDENTITY_MASK` | `expr: 0b0000_0111` | out: identifier | a record flag mask (`scale-file-index` D1) |
| `crates/lushtext-services/src/palette/index/arena.rs` | `RAW_NAME` | `expr: 0b0000_1000` | out: identifier | a record flag bit (`scale-file-index` D1) |
| `crates/lushtext-services/src/palette/index/arena.rs` | `REKEYED` | `expr: 0b0100_0000` | out: identifier | a record flag bit (`scale-file-index` D5) |
| `crates/lushtext-services/src/palette/index/arena.rs` | `DEAD` | `expr: 0b1000_0000` | out: identifier | a record flag bit (`scale-file-index` D5) |

### `crates/lushtext-services/src/palette/index/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/palette/index/mod.rs` | `MAX_SCAN_DEPTH` | 64 | presentation cap | up from 64: deeper files are not indexed (D12) |
| `crates/lushtext-services/src/palette/index/mod.rs` | `MAX_INDEXED_FILES` | 1,048,576 | presentation cap | up from 1,000,000: the programme's million-file target, the query-latency bound (`scale-file-index` D3; the arena keeps 2^20 files within the unchanged 64 MiB installed ledger, task 4.1) |
| `crates/lushtext-services/src/palette/index/mod.rs` | `MAX_INDEXED_DIRECTORIES` | 1,048,576 | presentation cap | up from 1,000,000: with MAX_INDEXED_FILES (`scale-file-index` D3) |
| `crates/lushtext-services/src/palette/index/mod.rs` | `MAX_FILE_INDEX_RETAINED_BYTES` | 67,108,864 | presentation cap | up from 67,108,864: past it the index is truncated (D12) |
| `crates/lushtext-services/src/palette/index/mod.rs` | `MAX_FILE_INDEX_BUILD_RETAINED_BYTES` | 134,217,728 | presentation cap | up from 134,217,728: past it the index is truncated (D12) |

### `crates/lushtext-services/src/palette/index/mutation.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/palette/index/mutation.rs` | `INDEX_INCREMENTAL_GROWTH_DIVISOR` | 16 | out: factor | a mutation's growth step, `capacity / 16` (`scale-file-index` D3) |
| `crates/lushtext-services/src/palette/index/mutation.rs` | `KEY_CHARGE` | `expr: 2 * std::mem::size_of::<u64>() as u64` | derived | two `u64` keys per added or moved file (`scale-file-index` D4) |

### `crates/lushtext-services/src/palette/index/traversal.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/palette/index/traversal.rs` | `VISIT_ENTRY_BYTES` | 40 | external fact | a `(u64, u32)` hash-map entry at its load factor plus a `(u32, u32)` file range (`scale-file-index` D3) |
| `crates/lushtext-services/src/palette/index/traversal.rs` | `SYMLINK_ENTRY_BYTES` | 32 | external fact | a `(u64, u32)` hash-map entry plus a `PathBuf` header (`scale-file-index` D3) |
| `crates/lushtext-services/src/palette/index/traversal.rs` | `HINTED_NAME_BYTES` | 16 | out: structural | a capacity hint: the D9 shape's mean name (`scale-file-index` D3) |

### `crates/lushtext-services/src/palette/notes.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/palette/notes.rs` | `MAX_NOTE_FUZZY_SCORE_BYTES` | 4,096 | presentation cap | up from 4,096: the prefix nucleo scores orders results (D12) |
| `crates/lushtext-services/src/palette/notes.rs` | `MAX_NOTE_FIELD_FUZZY_SCORE` | 65,535 | external fact | exact, cited from its source |
| `crates/lushtext-services/src/palette/notes.rs` | `NOTE_TEXT_CANCEL_CHECK_INTERVAL` | 1,024 | cap | power of two |
| `crates/lushtext-services/src/palette/notes.rs` | `MAX_PALETTE_NOTE_TEXT_BYTES` | 67,108,864 | presentation cap | up from 67,108,864: past it palette notes are truncated (D12) |
| `crates/lushtext-services/src/palette/notes.rs` | `MAX_PALETTE_NOTE_RETAINED_BYTES` | 67,108,864 | presentation cap | up from 67,108,864: past it palette notes are truncated (D12); also bounds Browse Notes' source, its second consumer (`bound-notes-browser-by-budget` D10) |
| `crates/lushtext-services/src/palette/notes.rs` | `MAX_PALETTE_NOTE_SIDECAR_PATH_BYTES` | 8,388,608 | presentation cap | up from 8,388,608: past it palette notes are truncated (D12); also bounds Browse Notes' source, its second consumer (`bound-notes-browser-by-budget` D10) |
| `crates/lushtext-services/src/palette/notes.rs` | `MAX_PALETTE_NOTE_CONSTRUCTION_BYTES` | 100,663,296 | derived | computed from named inputs; not rounded (D2); also bounds Browse Notes' source, its second consumer (`bound-notes-browser-by-budget` D10) |
| `crates/lushtext-services/src/palette/notes.rs` | `NOTE_SIDECAR_MODEL_EXPANSION_MULTIPLIER` | 4 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-services/src/palette/notes.rs` | `NOTE_SIDECAR_DIAGNOSTIC_RESERVATION_BYTES` | 65,536 | cap | power of two |
| `crates/lushtext-services/src/palette/notes.rs` | `MAX_PALETTE_NOTE_DIAGNOSTICS` | 1,024 | presentation cap | up from 1,024: diagnostics the user is shown (D12) |

### `crates/lushtext-services/src/palette/workspace_index_fixture.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/palette/workspace_index_fixture.rs` | `DEFAULT_SEED` | 24,865,861,918 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/palette/workspace_index_fixture.rs` | `SHAPE_DIGEST_4096` | 12,162,807,875,576,447,736 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/palette/workspace_index_fixture.rs` | `MAX_DEPTH` | 10 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/palette/workspace_index_fixture.rs` | `MIN_TARGET_DEPTH` | 6 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/palette/workspace_index_fixture.rs` | `FILES_PER_DIRECTORY_SPAN` | 20 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/palette/workspace_index_fixture.rs` | `BRANCH_ROLL` | 256 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-services/src/palette/workspace_index_fixture.rs` | `SECOND_LEVEL_ROLLS` | 8 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/lushtext-services/src/persistence/app_data_leftovers.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/app_data_leftovers.rs` | `MAX_LINEAGES_PER_PASS` | 1,024 | cap | power of two |
| `crates/lushtext-services/src/persistence/app_data_leftovers.rs` | `MAX_BACKUP_RUNS_PER_PASS` | 256 | cap | power of two |

### `crates/lushtext-services/src/persistence/draft_service.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MAX_AUTOMATIC_DRAFT_BYTES` | 67,108,864 | presentation cap | up from 67,108,864: past it unsaved work has no draft (D12) |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MAX_EAGER_DRAFT_PRELOAD_BYTES` | 67,108,864 | cap | power of two |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MAX_MANIFEST_REPAIR_DRAFT_SCAN` | 2,048 | cap | power of two |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MAX_MANIFEST_REPAIR_PAGE_ENTRIES` | 256 | cap | power of two |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MAX_MANIFEST_REPAIR_METADATA_BYTES` | 524,288 | cap | power of two |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MAX_MANIFEST_REPAIR_DIAGNOSTICS` | 4 | presentation cap | up from 4: diagnostics reported from a repair (task 9.1) (D12) |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MANIFEST_REPAIR_ENTRY_OVERHEAD_BYTES` | 128 | coverage window | rounded up (D5) |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MANIFEST_REPAIR_AUXILIARY_ENTRY_ALLOWANCE` | 1 | coverage window | power of two, rounded up |
| `crates/lushtext-services/src/persistence/draft_service.rs` | `MAX_ORPHAN_CLEANUP_DRAFT_SCAN` | 2,048 | cap | power of two |

### `crates/lushtext-services/src/persistence/draft_service/journal_model.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/draft_service/journal_model.rs` | `MAX_IDS` | 3 | out: tool | verification model scope (Kani harnesses and the conformance driver; never shipped) |
| `crates/lushtext-services/src/persistence/draft_service/journal_model.rs` | `MAX_EDITS` | 3 | out: tool | verification model scope (Kani harnesses and the conformance driver; never shipped) |
| `crates/lushtext-services/src/persistence/draft_service/journal_model.rs` | `CONTENTS` | 7 | out: tool | verification model scope (Kani harnesses and the conformance driver; never shipped) |

### `crates/lushtext-services/src/persistence/draft_service/set_aside.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/draft_service/set_aside.rs` | `MAX_SET_ASIDE_NAME_ATTEMPTS` | 64 | retry budget | power of two |
| `crates/lushtext-services/src/persistence/draft_service/set_aside.rs` | `MAX_LISTED_SET_ASIDE_BODIES` | 256 | presentation cap | up from 256: bodies the review lists (D12) |
| `crates/lushtext-services/src/persistence/draft_service/set_aside.rs` | `MAX_SET_ASIDE_SCAN_ENTRIES` | 16,384 | presentation cap | up from 10,000: M12, 27.6-28.0 MiB, 23 ms (main 27.4-27.9 MiB, 14 ms) (D12) |

### `crates/lushtext-services/src/persistence/draft_service/set_aside_retention.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/draft_service/set_aside_retention.rs` | `SOFT_BOUND_BODIES` | 128 | policy tier | 100 to 128 (D6) |
| `crates/lushtext-services/src/persistence/draft_service/set_aside_retention.rs` | `SOFT_BOUND_BYTES` | 268,435,456 | policy tier | power of two |
| `crates/lushtext-services/src/persistence/draft_service/set_aside_retention.rs` | `MATERIAL_GROWTH_PERCENT` | 25 | out: percent | percentage, permille or zoom percent (D1) |

### `crates/lushtext-services/src/persistence/format_upgrade/backup.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/format_upgrade/backup.rs` | `MAX_BACKUP_DIR_ATTEMPTS` | 64 | retry budget | power of two |
| `crates/lushtext-services/src/persistence/format_upgrade/backup.rs` | `MAX_BACKUP_ITEM_BYTES` | 16,777,216 | presentation cap | up from 16,777,216: past it an item is not backed up (D12) |

### `crates/lushtext-services/src/persistence/format_upgrade/diagnostics.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/format_upgrade/diagnostics.rs` | `SIDECAR_SCAN_MAX_ENTRIES` | 16,384 | presentation cap | up from 10,000: M12, preflight 34.4-35.3 MiB, 107 ms (main 31.5-32.3, 64 ms) (D12) |
| `crates/lushtext-services/src/persistence/format_upgrade/diagnostics.rs` | `LOCAL_HISTORY_SCAN_MAX_LINEAGES` | 16,384 | presentation cap | up from 10,000: M12, with the sidecar scan (D12) |
| `crates/lushtext-services/src/persistence/format_upgrade/diagnostics.rs` | `REPLACE_JOURNAL_SCAN_MAX_ENTRIES` | 16,384 | presentation cap | up from 10,000: equal to JOURNAL_SCAN_MAX_ENTRIES (asserted); M12 (D12) |
| `crates/lushtext-services/src/persistence/format_upgrade/diagnostics.rs` | `DRAFT_BODY_SCAN_MAX_ENTRIES` | 2,048 | cap | power of two |

### `crates/lushtext-services/src/persistence/local_history_service.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/local_history_service.rs` | `PER_DOCUMENT_SNAPSHOT_CAP` | 64 | retention tier | rounded up (D6) |
| `crates/lushtext-services/src/persistence/local_history_service.rs` | `GLOBAL_SNAPSHOT_CAP` | 256 | retention tier | rounded up (D6) |
| `crates/lushtext-services/src/persistence/local_history_service.rs` | `DEFAULT_RECONCILE_MAX_LINEAGES` | 512 | cap | power of two |
| `crates/lushtext-services/src/persistence/local_history_service.rs` | `DEFAULT_RECONCILE_MAX_MILLIS` | 50 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-services/src/persistence/local_history_service.rs` | `MAX_INDEX_REPAIR_SNAPSHOT_BYTES` | 67,108,864 | presentation cap | up from 67,108,864: past it a damaged lineage stays unavailable (D12) |

### `crates/lushtext-services/src/persistence/migration_ledger.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/migration_ledger.rs` | `MAX_MIGRATION_ATTEMPTS` | 4 | retry budget | rounded up (D6) |

### `crates/lushtext-services/src/persistence/orphan_relink.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/orphan_relink.rs` | `SIDECAR_SCAN_MAX_ENTRIES` | 4,096 | cap | power of two; bounded per-kind JSON sidecar scan cap during orphan discovery |
| `crates/lushtext-services/src/persistence/orphan_relink.rs` | `LOCAL_HISTORY_SCAN_MAX_LINEAGES` | 4,096 | cap | power of two; bounded local-history lineage directory scan cap during orphan discovery |

### `crates/lushtext-services/src/persistence/recent_documents.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/recent_documents.rs` | `MAX_RECENTS` | 256 | retention tier | rounded up (D6) |
| `crates/lushtext-services/src/persistence/recent_documents.rs` | `MAX_RECENT_DOCUMENTS_BYTES` | 4,194,304 | coverage window | loads a full store of worst-case entries (D6) |
| `crates/lushtext-services/src/persistence/recent_documents.rs` | `MAX_RECENT_LOAD_CANDIDATES` | 512 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-services/src/persistence/recent_documents.rs` | `MAX_RECENT_LOAD_DIAGNOSTICS` | 32 | presentation cap | up from 20: 32 bounded messages, no timed path (D12, task 9.4) |

### `crates/lushtext-services/src/persistence/recovery_metadata/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/persistence/recovery_metadata/mod.rs` | `DEFAULT_MAX_METADATA_BYTES` | 16,777,216 | presentation cap | up from 16,777,216: past it metadata is refused (D12) |
| `crates/lushtext-services/src/persistence/recovery_metadata/mod.rs` | `MAX_QUARANTINE_NAME_ATTEMPTS` | 64 | retry budget | power of two |

### `crates/lushtext-services/src/search/content_search/replace/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/search/content_search/replace/mod.rs` | `MAX_REPLACE_FILE_BYTES` | 536,870,912 | derived | `DocumentScale::REFUSE_TO_OPEN`, the open tier: past it no editor fallback exists (`stream-replace-all` D1) |
| `crates/lushtext-services/src/search/content_search/replace/mod.rs` | `MAIN_REPLACE_FILE_BYTES` | 10,485,760 | presentation cap, exception | up from 10,485,760, kept: `main`'s first-pass per-file limit, replayed by the no-loss ledger so no file `main` replaced is displaced (`stream-replace-all` D4) |
| `crates/lushtext-services/src/search/content_search/replace/mod.rs` | `MAIN_MAX_REPLACE_FILE_BYTES` | 16,777,216 | presentation cap, exception | up from 16,777,216, kept: `main`'s second-pass per-file limit, replayed by the no-loss ledger (`stream-replace-all` D4) |
| `crates/lushtext-services/src/search/content_search/replace/mod.rs` | `MAIN_REPLACE_UNDO_BYTES` | 67,108,864 | presentation cap, exception | up from 67,108,864, kept: `main`'s aggregate undo payload, replayed by the no-loss ledger and the legacy inline journal's load bound (`stream-replace-all` D4, D6) |
| `crates/lushtext-services/src/search/content_search/replace/mod.rs` | `REPLACE_DISK_RESERVE_BYTES` | 1,073,741,824 | policy tier | free space kept on the journal's and the target's filesystem beyond `main`'s admission; at least `MAIN_REPLACE_UNDO_BYTES + MAIN_MAX_REPLACE_FILE_BYTES` by a compile-time assertion (`stream-replace-all` D4) |
| `crates/lushtext-services/src/search/content_search/replace/mod.rs` | `MAX_REPLACE_UNDO_RETAINED_BYTES` | 67,108,864 | cap | power of two |

### `crates/lushtext-services/src/search/content_search/replace/stream.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/search/content_search/replace/stream.rs` | `REPLACE_STREAM_CHUNK_BYTES` | 262,144 | cap | power of two; two buffers retained per file at most; the smallest size within 5 % of the best measured throughput (`stream-replace-all` D2, task 2.4) |

### `crates/lushtext-services/src/search/search_backup.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/search/search_backup.rs` | `JOURNAL_SCAN_MAX_ENTRIES` | 16,384 | presentation cap | up from 10,000: at least MAX_REPLACE_PREVIEW_ROWS, the files one Replace All can touch (asserted; `bound-lists-by-budget-not-count` D3); M12, 33.9-34.5 MiB, 381-392 ms (D12) |

### `crates/lushtext-services/src/search/search_history.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/search/search_history.rs` | `MAX_HISTORY` | 32 | retention tier | rounded up (D6) |

### `crates/lushtext-services/src/watch/workspace_watch.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/watch/workspace_watch.rs` | `WORKSPACE_WATCH_PATH_CAP` | 1,024 | cap | power of two |
| `crates/lushtext-services/src/watch/workspace_watch.rs` | `WATCH_ERROR_MESSAGE_CAP_BYTES` | 1,024 | presentation cap | up from 1,024: error text a user reads (D12) |

### `crates/lushtext-services/src/workspace/file_peek.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-services/src/workspace/file_peek.rs` | `PEEK_SAMPLE_BYTE_LIMIT` | 16,384 | presentation cap | up from 16,384: bytes the file peek shows (D12) |
| `crates/lushtext-services/src/workspace/file_peek.rs` | `PEEK_SAMPLE_LINE_LIMIT` | 60 | out: presentation | presentation shape: rows or lines a surface shows (D1) |

### `crates/lushtext-ui/src/fuzzing.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/fuzzing.rs` | `FUZZ_MAX_INPUT_LEN` | 4,096 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/fuzzing.rs` | `MARKDOWN_FUZZ_MAX_INPUT_LEN` | 131,072 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/fuzzing.rs` | `OPERATION_SCRIPT_MAX_INPUT_LEN` | 4,096 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/fuzzing.rs` | `OPERATION_SCRIPT_MAX_OPERATIONS` | 32 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/fuzzing.rs` | `OPERATION_SCRIPT_MAX_TEXT_BYTES` | 256 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/fuzzing.rs` | `OPERATION_SCRIPT_MAX_PATH_BYTES` | 64 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/fuzzing.rs` | `OPERATION_SCRIPT_MAX_FILES` | 3 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/lushtext-ui/src/ui/accessibility.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/accessibility.rs` | `DEFAULT_ANNOUNCEMENT_LIMIT` | 256 | presentation cap | up from 240: characters announced (D12) |

### `crates/lushtext-ui/src/ui/automation.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/automation.rs` | `INTERFACE_VERSION` | 2 | out: identifier | format version, discriminant or sentinel (D1) |
| `crates/lushtext-ui/src/ui/automation.rs` | `SNAPSHOT_TEXT_MAX_BYTES` | 4,096 | presentation cap | up from 4,096: text an automation snapshot carries (D12) |

### `crates/lushtext-ui/src/ui/buffer_snapshot.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/buffer_snapshot.rs` | `BUFFER_SNAPSHOT_SYNC_BYTE_THRESHOLD` | 8,388,608 | cap | 8 MiB (D3) |
| `crates/lushtext-ui/src/ui/buffer_snapshot.rs` | `BUFFER_SNAPSHOT_CHUNK_CHARS` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/buffer_snapshot.rs` | `BUFFER_SNAPSHOT_CHUNK_MAX_BYTES` | 262,144 | cap | power of two |

### `crates/lushtext-ui/src/ui/command_palette/category_model.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/command_palette/category_model.rs` | `CATEGORY_LIVE_ROW_PRUNE_AT` | 1,024 | cap | map entries of handed-out row objects before dead ones are pruned; GTK holds about 205 rows (A1) plus the selection (`drill-down-palette-categories` D2) |

### `crates/lushtext-ui/src/ui/command_palette/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `INDEX_UPDATE_DEBOUNCE_MS` | 75 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `SEARCH_DEBOUNCE_MS` | 150 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `MAX_RESULTS_PER_SOURCE` | 64 | presentation cap | up from 50: M1, settle worst 6.4-7.9 ms within B_interact (main 5.0-5.7 ms) (D12) |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `RESULT_PAGE_ROWS` | 16 | out: presentation | presentation shape: rows Page Up and Page Down move (`drill-down-palette-categories` D6) |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `PALETTE_CATEGORY_RETAINED_BYTES` | 8,388,608 | presentation cap | up from PALETTE_CATEGORY_FLOOR_RETENTION: a category view's retained-byte budget, the power of two at or above the ranking peak of the row cap (`drill-down-palette-categories` D3, `scale-file-index` D8) |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `MAX_CATEGORY_VIEW_ROWS` | 131,072 | presentation cap, exception | up from 131,072: the rows a workspace category listed at most before the index cap moved; a far select-and-scroll grows with the rows (A95), 2.2-6.9 ms at 131,072 in the application (`drill-down-palette-categories`), so a 2^20-row category would exceed `B_INTERACT_US`; note categories of 131,073-233,016 rows are cut, the recorded loss (`scale-file-index` D8) |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `PALETTE_CATEGORY_FLOOR_RETENTION` | 4,718,592 | derived | the ranking peak of the row cap, `MAX_CATEGORY_VIEW_ROWS * PALETTE_CATEGORY_CANDIDATE_BYTES` (`drill-down-palette-categories` D3, `scale-file-index` D8) |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `MAX_PENDING_INDEX_UPDATES` | 1,024 | cap | power of two |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `MAX_PENDING_INDEX_UPDATE_BYTES` | 4,194,304 | cap | power of two |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `PENDING_QUEUE_MIN_CAPACITY` | 4 | cap | power of two |
| `crates/lushtext-ui/src/ui/command_palette/policy.rs` | `LARGE_INDEX_RETIREMENT_FILES` | 131,072 | out: tool | test evidence: the size at which a released index's retirement is recorded (`scale-file-index` D3) |

### `crates/lushtext-ui/src/ui/editor_page/accessibility.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/accessibility.rs` | `EDITOR_IDENTITY_LIMIT` | 128 | presentation cap | up from 96: characters of a file name announced (D12) |

### `crates/lushtext-ui/src/ui/editor_page/bookmarks.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/bookmarks.rs` | `BOOKMARK_MARK_PRIORITY` | 150 | out: priority | GLib, CSS, mark or gutter priority (D1) |

### `crates/lushtext-ui/src/ui/editor_page/document_scale.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/document_scale.rs` | `REDUCED_FEATURES_NOTICE_LIMIT` | 512 | presentation cap | up from 320: AT text; the longest shipped notice is 229 characters (D12, task 9.4) |

### `crates/lushtext-ui/src/ui/editor_page/held_input.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/held_input.rs` | `SETTLE_RETRY_INTERVAL_MS` | 16 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/editor_page/held_input.rs` | `PREEDIT_DEADLINE_MS` | 1,024 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/editor_page/load/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/load/policy.rs` | `CLEAR_SLICE_CHARS` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/load/policy.rs` | `MAX_UTF8_BYTES_PER_CHAR` | 4 | external fact | exact, cited from its source |
| `crates/lushtext-ui/src/ui/editor_page/load/policy.rs` | `SETTLE_QUIET_US` | 100,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/editor_page/load/policy.rs` | `INPUT_QUIET_US` | 16,666 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/editor_page/load/policy.rs` | `ATTACH_DEADLINE_US` | 2,048,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/editor_page/local_history.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/local_history.rs` | `DEFAULT_PERIODIC_CAPTURE_INTERVAL_MS` | 300,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-model/src/document/minimap_viewport.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `MINIMAP_VIEWPORT_MIN_HEIGHT_PX` | 2 | out: geometry | whole overlay pixels matching `MINIMAP_VIEWPORT_MIN_HEIGHT` |
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `MINIMAP_BOTTOM_MARGIN_HYSTERESIS_PX` | 1 | out: geometry | suppresses 1 px rounding bounce on settled zoom margins |
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `MINIMAP_VIEWPORT_ANIMATION_US` | 131,072 | out: time | power of two (`1 << 17` µs): exact bit-shift Q8/Q24 ease-out without division |
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS` | 120 | out: time | zoom-burst settle delay below 150 ms reflow settle |
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `Q8_ONE` | 256 | out: factor | fixed-point Q8 unit (`1 << 8`) |
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `Q24_ONE` | 16,777,216 | out: factor | fixed-point Q24 unit (`1 << 24`) |
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `Q24_HALF` | 8,388,608 | out: factor | fixed-point Q24 half-unit (`1 << 23`) for half-up rounding |
| `crates/lushtext-model/src/document/minimap_viewport.rs` | `ANIMATION_SHIFT_TO_Q8` | 9 | out: factor | bit shift mapping `1 << 17 µs` into Q8 (`17 - 8`) |

### `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_MARKER_STRIP_WIDTH` | 8 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_TOP_CONTENT_MARGIN` | 5 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_WIDE_EDITOR_RATIO_DENOMINATOR` | 5 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_LONG_LINE_WARNING_THRESHOLD` | 120 | external fact | the 120-column style convention; bounds no work, kept exact (stage 4) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_WRAPPED_LAYOUT_FILE_BUDGET` | 2,097,152 | presentation cap | up from 2,097,152: past it markers follow the unwrapped projection (D12) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_WRAPPED_LAYOUT_LINE_CHAR_BUDGET` | 8,192 | presentation cap | up from 8,000: M7 (D12) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_ANALYSIS_CHARS_PER_SLICE` | 32,768 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_MARKER_MIN_HEIGHT` | 2 | out: geometry | UI geometry in whole strip rows; an `i32` since `bin-minimap-markers-per-row` D3 (was `f64` 2.0) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_MODIFIED_TAG_RETIRE_TOGGLES` | 4,096 | cap | power of two, rounded down: 16,384 toggles measured 6.9–9.1 ms per slice in a presented editor (over `B_INTERACT_US`); 4,096 is about a quarter of that (`bin-minimap-markers-per-row` D4; measured in its design, "Measured verdicts") |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_INTERIM_SEARCH_CHARS` | 32,768 | cap | power of two, rounded down: the band's own text searched for interim search markers while the scan runs; past it the search lane waits for the scan (`bin-minimap-markers-per-row` D5) |
| `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` | `MINIMAP_VIEWPORT_HORIZONTAL_OUTSET` | 13 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/editor_page/overscroll.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/overscroll.rs` | `MIN_EDITOR_BOTTOM_MARGIN` | 6 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/editor_page/protected_view/fold_gutter.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/protected_view/fold_gutter.rs` | `FOLD_GUTTER_POSITION` | 8 | out: priority | GLib, CSS, mark or gutter priority (D1) |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/fold_gutter.rs` | `FOLD_GUTTER_XPAD` | 4 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `FIND_RESULTS_PER_TURN` | 256 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `FIND_BYTES_PER_TURN` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `FIND_RESULT_CAP` | 16,384 | presentation cap | up from 10,000: M4, delivery worst 7.0-7.6 ms (main 7.2-8.1); records <= 8 MiB (D12) |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `MAX_FIND_RECORD_BYTES` | 512 | presentation cap | up from 512: characters of a find result's preview (task 9.1) (D12) |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `COPY_CHUNK_BYTES` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `SOURCE_CAPTURE_CHUNK_CHARS` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `SOURCE_CAPTURE_STEP_CHARS` | 128 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `NOTICE_QUIET_US` | 4,000,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` | `NOTICE_REASONS` | 7 | out: structural | enum length, bucket or worker count, or capacity hint (D1) |

### `crates/lushtext-ui/src/ui/editor_page/protected_view/seams.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/protected_view/seams.rs` | `PARAGRAPH_CHECKPOINT_STRIDE` | 1,024 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/protected_view/seams.rs` | `CHAR_CHECKPOINT_STRIDE` | 65,536 | cap | power of two |

### `crates/lushtext-ui/src/ui/editor_page/restyle.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/restyle.rs` | `PACED_REATTACH_MAX_LINES` | 16,384 | cap | power of two |

### `crates/lushtext-ui/src/ui/editor_page/save/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/save/policy.rs` | `SAVE_PAYLOAD_SHARED_BUDGET_BYTES` | 268,435,456 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/save/policy.rs` | `SAVE_PAYLOAD_FIXED_OVERHEAD_BYTES` | 1,048,576 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/save/policy.rs` | `SAVE_PAYLOAD_RESIDENCY_MULTIPLIER` | 8 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-ui/src/ui/editor_page/save/policy.rs` | `MAX_ADMITTED_SAVE_PAYLOADS` | 8 | cap | power of two |

### `crates/lushtext-ui/src/ui/editor_page/search.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/search.rs` | `MAX_SEARCH_SELECTION_PREFILL_CHARS` | 1,024 | presentation cap | up from 1,024: selection text prefilled into find (D12) |

### `crates/lushtext-ui/src/ui/editor_page/view_attachment.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/editor_page/view_attachment.rs` | `VIEW_DETACH_MAX_LINES` | 262,144 | cap | power of two |
| `crates/lushtext-ui/src/ui/editor_page/view_attachment.rs` | `AT_ATTACH_MAX_CHARS` | 1,048,576 | presentation cap | up from 1,048,576: a larger detached document reaches an AT only when shown (D12) |
| `crates/lushtext-ui/src/ui/editor_page/view_attachment.rs` | `MAX_DISPLAY_LINE_STEPS` | 8,192 | coverage window | power of two, rounded up |

### `crates/lushtext-ui/src/ui/entry_paste_cap.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/entry_paste_cap.rs` | `ENTRY_INSERT_CAP_BYTES` | 16,384 | presentation cap | up from 16,384: pasted text an entry keeps (D12) |

### `crates/lushtext-ui/src/ui/font_zoom.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/font_zoom.rs` | `PRUNE_FLOOR` | 64 | cap | power of two |

### `crates/lushtext-ui/src/ui/font_zoom/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/font_zoom/policy.rs` | `ZOOM_MIN` | 50 | out: percent | zoom grid (D1) |
| `crates/lushtext-ui/src/ui/font_zoom/policy.rs` | `ZOOM_MAX` | 400 | out: percent | zoom grid (D1) |
| `crates/lushtext-ui/src/ui/font_zoom/policy.rs` | `ZOOM_STEP` | 10 | out: percent | zoom grid (D1) |
| `crates/lushtext-ui/src/ui/font_zoom/policy.rs` | `ZOOM_DEFAULT` | 100 | out: percent | zoom grid (D1) |

### `crates/lushtext-ui/src/ui/input_quiet.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/input_quiet.rs` | `INPUT_FRAME_WAIT_US` | 128,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/language_catalog.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/language_catalog.rs` | `CATALOG_BUILD_PRIORITY` | 198 | out: priority | GLib, CSS, mark or gutter priority (D1) |

### `crates/lushtext-ui/src/ui/markdown_preview/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MAX_PREVIEW_IMAGE_WIDTH` | 640 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MIN_PREVIEW_IMAGE_SIZE` | 72 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `CODE_BLOCK_HORIZONTAL_PADDING` | 12 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `CODE_BLOCK_VERTICAL_PADDING` | 8 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `CODE_BLOCK_BACKGROUND_CSS_PRIORITY` | `expr: gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 2` | out: priority | GLib, CSS, mark or gutter priority (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MAX_PREVIEW_IMAGE_SOURCE_BYTES` | 33,554,432 | presentation cap | up from 33,554,432: a larger image is not shown (D12) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MAX_PREVIEW_IMAGE_SOURCE_PIXELS` | 67,108,864 | presentation cap | up from 64,000,000: M16, decode peak 297.4-298.0 MiB vs main 285.2-286.1 (D12) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MAX_PREVIEW_IMAGE_WORK_ITEMS` | 4 | cap | power of two |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `PREVIEW_IMAGE_WORK_CHARGE_BYTES` | `expr: MAX_PREVIEW_IMAGE_SOURCE_BYTES.saturating_add( (MAX_PREVIEW_IMAGE_WIDTH as u64) .saturating_pow(2) .saturating_mul(4), )` | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MAX_PREVIEW_IMAGE_WORK_BYTES` | `expr: PREVIEW_IMAGE_WORK_CHARGE_BYTES.saturating_mul(MAX_PREVIEW_IMAGE_WORK_ITEMS as u64)` | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MAX_PREVIEW_CODE_BLOCK_BYTES` | 65,536 | presentation cap | up from 65,536: a larger code block falls back (D12) |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MARKDOWN_BACKGROUND_PLAN_THRESHOLD_BYTES` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MARKDOWN_RETIREMENT_CHARS_PER_TURN` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MARKDOWN_RETIREMENT_ITEMS_PER_TURN` | 64 | cap | power of two |
| `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` | `MAX_MARKDOWN_RETIREMENT_GENERATIONS` | 2 | cap | power of two |

### `crates/lushtext-ui/src/ui/markdown_preview/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/markdown_preview/policy.rs` | `PREVIEW_MIN_WIDTH_SP` | 1 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/policy.rs` | `PREVIEW_DEFAULT_WIDTH_SP` | 300 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/policy.rs` | `PREVIEW_MAX_WIDTH_DIVISOR` | 3 | out: factor | factor, divisor or unit (D1) |

### `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `LIST_ITEM_MARKER_MARGIN` | 24 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `LIST_ITEM_MARKER_SLOT` | 36 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `LIST_ITEM_DEPTH_STEP` | 28 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `BLOCKQUOTE_BASE_MARGIN` | 18 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `BLOCKQUOTE_DEPTH_STEP` | 20 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `ALERT_BODY_LEFT_MARGIN` | 24 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `ALERT_BODY_RIGHT_MARGIN` | 16 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `FOOTNOTE_DEF_LEFT_MARGIN` | 32 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `FOOTNOTE_DEF_RIGHT_MARGIN` | 16 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `DEFINITION_DEF_LEFT_MARGIN` | 32 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/markdown_preview/projection_execution.rs` | `DEFINITION_DEF_RIGHT_MARGIN` | 16 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/markdown_preview/seams.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/markdown_preview/seams.rs` | `MARKDOWN_PLAN_RESERVATION_BYTES` | 12,582,912 | derived | computed from named inputs; not rounded (D2) |

### `crates/lushtext-ui/src/ui/markdown_preview/tables.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/markdown_preview/tables.rs` | `MAX_PREVIEW_TABLE_CELLS` | 1,024 | presentation cap | up from 1,000: M13 (D12) |

### `crates/lushtext-ui/src/ui/open_popover/imp.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/open_popover/imp.rs` | `RECENT_SCROLLER_MAX_HEIGHT` | 600 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/open_popover/imp.rs` | `RECENT_SCROLLER_CONTENT_WIDTH` | 250 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/plain_disposal.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `DISPOSAL_WORKERS` | 2 | out: structural | enum length, bucket or worker count, or capacity hint (D1) |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `DISPOSAL_QUEUE_CAPACITY` | 8 | cap | power of two |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `DISPOSAL_RETAINED_BYTE_CAPACITY` | 134,217,728 | cap | power of two |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `FILE_LOAD_OVERWEIGHT_PROGRESS_CAPACITY` | `expr: lushtext_model::document::document_scale::REFUSE_TO_OPEN .saturating_mul(lushtext_model::document::file_load::DECODED_BODY_SOURCE_MULTIPLIER)` | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `PROGRESS_DISPOSAL_RETAINED_BYTE_CAPACITY` | 75,497,472 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `MAX_SMALL_PENDING_DISPOSAL_BYTES #[cfg(feature="test-utils")]` | 65,536 | cap | power of two |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `aggregate_pressure_evidence_for_test::MIB` | 1,048,576 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `aggregate_pressure_evidence_for_test::PRODUCER_COUNT` | 4 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |
| `crates/lushtext-ui/src/ui/plain_disposal.rs` | `aggregate_pressure_evidence_for_test::SUBMISSIONS_PER_PRODUCER` | 3 | out: tool | proof tool, fixture, fuzz or test-helper data (D1) |

### `crates/lushtext-ui/src/ui/preferences/data_page.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/preferences/data_page.rs` | `DATA_DETAILS_MAX_ROWS_PER_GROUP` | 32 | presentation cap | up from 32: rows listed before the omitted-count row (D12) |

### `crates/lushtext-ui/src/ui/preferences/migration_diagnostics.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/preferences/migration_diagnostics.rs` | `MIGRATION_DIAGNOSTICS_MAX_RENDERED_ROWS` | 32 | presentation cap | up from 32: unresolved migration rows rendered before the omitted-count summary row (D12) |

### `crates/lushtext-ui/src/ui/preferences/orphan_relink.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/preferences/orphan_relink.rs` | `ORPHAN_RELINK_MAX_RENDERED_ROWS` | 32 | presentation cap | up from 32: orphaned sidecar rows rendered before the omitted-count summary row (D12) |

### `crates/lushtext-ui/src/ui/preferences/preserved_drafts.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/preferences/preserved_drafts.rs` | `SET_ASIDE_LIST_MAX_HEIGHT` | 320 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/responsiveness_probe.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/responsiveness_probe.rs` | `measurement::DEFAULT_TICK_US` | 2,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/responsiveness_probe.rs` | `measurement::MAX_PENDING_FRAMES` | 64 | cap | power of two |
| `crates/lushtext-ui/src/ui/responsiveness_probe.rs` | `measurement::RECENT_LATE_FLOOR_US` | 1,000 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/responsiveness_probe.rs` | `measurement::RECENT_LATE_CAPACITY` | 1,024 | cap | power of two |

### `crates/lushtext-ui/src/ui/row_text/imp.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/row_text/imp.rs` | `FONT_METRICS_CACHE_ENTRIES` | 64 | cap | power of two; distinct primary fonts and class sets whose line metrics, CSS text attributes and measuring layout one thread keeps (`lighten-notes-browser-rows` D2) |

### `crates/lushtext-ui/src/ui/search_panel/execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/search_panel/execution.rs` | `MAX_SEARCH_EVENTS_PER_TICK` | 256 | cap | 256: a full turn stays within B_settle (D8, task 5.4) |

### `crates/lushtext-ui/src/ui/search_panel/imp.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/search_panel/imp.rs` | `SEARCH_INPUT_DEBOUNCE_MS` | 300 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/search_panel/journal.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/search_panel/journal.rs` | `report_startup_diagnostics::DETAIL_LIMIT` | 8 | out: presentation | presentation shape: rows or lines a surface shows (D1) |

### `crates/lushtext-ui/src/ui/search_panel/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/search_panel/policy.rs` | `PREVIEW_ROW_RETAINED_BYTES` | `expr: std::mem::size_of::<Replacement>() .saturating_add(std::mem::size_of::<Option<usize>>()) .saturating_add(std::mem::size_of::<SearchMatchId>())` | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-ui/src/ui/search_panel/policy.rs` | `SEARCH_MATCH_FIXED_CHARGE` | 2,048 | coverage window | per-match retention measured and rounded up to a power of two (`bound-lists-by-budget-not-count` task 2.4) |
| `crates/lushtext-ui/src/ui/search_panel/policy.rs` | `MAIN_SEARCH_WORST_RETENTION` | 234,881,024 | derived | 16,384 x (4,096-byte line + 2 x 4,096-byte path + fixed charge): main's worst case under RESULT_CAP (D3) |
| `crates/lushtext-ui/src/ui/search_panel/policy.rs` | `MAIN_SEARCH_CAP_MATCHES` | 16,384 | external fact | the retired RESULT_CAP the budget must not lose against (D3) |
| `crates/lushtext-ui/src/ui/search_panel/policy.rs` | `LINUX_PATH_MAX_BYTES` | 4,096 | external fact | Linux PATH_MAX (`<linux/limits.h>`) |
| `crates/lushtext-ui/src/ui/search_panel/policy.rs` | `SEARCH_RESULTS_RETAINED_BYTES` | 268,435,456 | presentation cap | up from MAIN_SEARCH_WORST_RETENTION: the search's retained-byte budget, replacing RESULT_CAP (D3) |
| `crates/lushtext-ui/src/ui/search_panel/policy.rs` | `REVEAL_TURN_MAX_EVENTS` | 32 | cap | power of two; the reveal turn and those after it until 256 matches carry small batches (D4 b) |

### `crates/lushtext-ui/src/ui/search_panel/retirement.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/search_panel/retirement.rs` | `SEARCH_RETIREMENT_ROWS_PER_SLICE` | 256 | cap | 256: a full turn stays within B_settle (D8, task 5.4) |
| `crates/lushtext-ui/src/ui/search_panel/retirement.rs` | `MAX_SEARCH_RETIREMENT_GENERATIONS` | 2 | cap | power of two |

### `crates/lushtext-ui/src/ui/search_panel/skipped_files.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/search_panel/skipped_files.rs` | `SKIPPED_FILES_WIDTH_SP` | 560 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/search_panel/skipped_files.rs` | `SKIPPED_FILES_HEIGHT_SP` | 520 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/settings_writes.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/settings_writes.rs` | `SCHEMA_KEYS_HINT` | 64 | out: structural | enum length, bucket or worker count, or capacity hint (D1) |

### `crates/lushtext-ui/src/ui/sidebar/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `MAX_UNIQUE_NAME_ATTEMPTS` | 1,024 | retry budget | rounded up (D6) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `SIDEBAR_ROW_PATH_COPIES` | 8 | coverage window | path copies a row retains, rounded up (`bound-lists-by-budget-not-count` D3) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `SIDEBAR_ROW_FIXED_CHARGE` | 1,024 | coverage window | per-row retention measured and rounded up to a power of two (task 2.4) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `SIDEBAR_PATH_GRAPH_OVERHEAD` | 16 | external fact | two `usize` words, the scanner's per-path graph overhead |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `MAIN_SIDEBAR_CAP_ENTRIES` | 10,000 | external fact | the retired MAX_DIR_ENTRIES the budget must not lose against (D3) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `MAIN_SIDEBAR_WORST_RETENTION` | 339,200,000 | derived | 10,000 rows of PATH_MAX paths (D3) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `SIDEBAR_TYPICAL_FLOOR_RETENTION` | 454,033,408 | derived | 131,072 rows of 32-byte names under a 256-byte parent (D3) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `SIDEBAR_DIRECTORY_RETAINED_BYTES` | 536,870,912 | presentation cap | up from SIDEBAR_TYPICAL_FLOOR_RETENTION, the larger floor: a directory's retained-byte budget, replacing MAX_DIR_ENTRIES (D3) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `PERSIST_DEBOUNCE_MS` | 150 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `MATERIALIZATION_DRAIN_BATCH` | 256 | cap | power of two, rounded down; bounded pending child-store materializations per `Priority::HIGH` drain dispatch |
| `crates/lushtext-ui/src/ui/sidebar/policy.rs` | `REVEAL_SETTLE_FRAME_BUDGET` | 64 | coverage window | rounded up (D5) |

### `crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs` | `REVEAL_RESCROLL_BUDGET` | 2 | retry budget | power of two; re-issued scrolls once a clipped target row is realized (`bound-lists-by-budget-not-count`) |
| `crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs` | `REVEAL_NEIGHBOURS_PER_SIDE` | 4 | out: presentation | presentation shape: rows or lines a surface shows (D1) |

### `crates/lushtext-ui/src/ui/sidebar/workspace_section/peek_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/peek_execution.rs` | `PEEK_CARD_WIDTH` | 520 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/peek_execution.rs` | `PEEK_CARD_HEIGHT` | 420 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/peek_execution.rs` | `PEEK_CARD_X_OFFSET` | 15 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/sidebar/workspace_section/refresh_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/refresh_execution.rs` | `AUTO_REFRESH_DEBOUNCE_MS` | 120 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/refresh_execution.rs` | `MANUAL_REFRESH_DEBOUNCE_MS` | 1 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/refresh_execution.rs` | `REFRESH_SCAN_DISPATCH_BATCH` | 32 | cap | power of two |

### `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_admission.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_admission.rs` | `WORKSPACE_SCAN_TASK_LIMIT` | 4 | cap | power of two |

### `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_execution.rs` | `CHILD_APPEND_BATCH_SIZE` | 256 | cap | power of two |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_execution.rs` | `STALE_CACHE_ROWS_PER_UNIT` | 4,096 | cap | power of two; a superseded store's cached rows forgotten per unit of a load (`bound-lists-by-budget-not-count`) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_execution.rs` | `RETIRED_LISTING_ROWS_PER_UNIT` | 4,096 | cap | power of two; a collapsed directory's retired store items or mirror rows dropped per unit of a low-priority retirement turn (`bound-lists-by-budget-not-count`, stage 4 review) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_execution.rs` | `FIRST_BATCH_ROWS` | 32 | cap | power of two; the first rows of an empty directory, while the list creates its row widgets (`bound-lists-by-budget-not-count`) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_execution.rs` | `CHILD_RECONCILE_DIRECT_ROWS` | 256 | cap | power of two |

### `crates/lushtext-ui/src/ui/sidebar/workspace_section/watch.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/watch.rs` | `WATCH_POLL_MS` | 100 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/sidebar/workspace_section/watch.rs` | `WATCH_RESTART_SETTLE_MS` | 25 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/window/composition/execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/composition/execution.rs` | `FIRST_FRAME_ICON_SIZE` | 16 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/window/drafts/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/drafts/mod.rs` | `DRAFT_RESTORE_DISPOSAL_RESERVATION_BYTES` | `expr: draft_service::MAX_AUTOMATIC_DRAFT_BYTES.saturating_add(1024 * 1024)` | derived | computed from named inputs; not rounded (D2) |

### `crates/lushtext-ui/src/ui/window/drafts/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/drafts/policy.rs` | `FIRST_DIRTY_AUTOSAVE_DEBOUNCE_MS` | 750 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/window/drafts/policy.rs` | `UNRESTORED_COPY_MAX_RETRY_TICKS` | 12 | out: time | one minute of 5 s autosave ticks (`apply-verification-altitude-redesigns` design G3) |

### `crates/lushtext-ui/src/ui/window/editor_focus/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/editor_focus/mod.rs` | `EDITOR_FOCUS_MAX_ATTEMPTS` | 8 | retry budget | rounded up (D6) |

### `crates/lushtext-ui/src/ui/window/focus_mode/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/focus_mode/policy.rs` | `MIN_FOCUS_MARGIN` | 24 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/focus_mode/policy.rs` | `PANGO_UNITS_PER_PIXEL` | 1,024 | external fact | exact, cited from its source |

### `crates/lushtext-ui/src/ui/window/geometry/mod.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/geometry/mod.rs` | `WORKSPACE_SIDEBAR_TRANSITION_SETTLE_DELAY_MS` | 260 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/window/geometry/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `WORKSPACE_SIDEBAR_MIN_WIDTH_SP` | 1 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `PROPERTIES_SIDEBAR_MIN_WIDTH_SP` | 280 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `NORMAL_MODE_MIN_HEIGHT_SP` | 360 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `WORKSPACE_BREAKPOINT_MAX_WIDTH_SP` | 860 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `OPEN_BUTTON_BREAKPOINT_MAX_WIDTH_SP` | 400 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `FIXED_PROPERTIES_SIDEBAR_DIVISOR` | 4 | out: factor | factor, divisor or unit (D1) |
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `MIN_EDITOR_CONTENT_WIDTH_SP` | 620 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/geometry/policy.rs` | `DUAL_PANE_LAYOUT_OVERHEAD_SP` | 32 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/window/imp.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/imp.rs` | `LushtextWindow::record_layout_probe_span::LAYOUT_PROBE_SPANS` | 16 | out: structural | enum length, bucket or worker count, or capacity hint (D1) |

### `crates/lushtext-ui/src/ui/window/local_history/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_PARENT_MARGIN_SP` | 48 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_WIDTH_PERMILLE` | 900 | out: percent | percentage, permille or zoom percent (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_HEIGHT_PERMILLE` | 880 | out: percent | percentage, permille or zoom percent (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_MIN_WIDTH_SP` | 1,080 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_MAX_WIDTH_SP` | 1,680 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_MIN_HEIGHT_SP` | 720 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_MAX_HEIGHT_SP` | 1,080 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_MIN_SIDEBAR_WIDTH_SP` | 260 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `VIEWER_MAX_SIDEBAR_WIDTH_SP` | 340 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `EMPTY_WIDTH_SP` | 640 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `EMPTY_HEIGHT_SP` | 480 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `PREVIEW_DIRECT_THRESHOLD_BYTES` | 524,288 | derived | computed from named inputs; not rounded (D2) |
| `crates/lushtext-ui/src/ui/window/local_history/policy.rs` | `PREVIEW_RESERVATION_BYTES` | 67,108,864 | presentation cap | up from 67,108,864: past it a history preview is refused (D12) |

### `crates/lushtext-ui/src/ui/window/local_history/preview_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/local_history/preview_execution.rs` | `OWNED_SNAPSHOT_RETRY_MS` | 4 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/window/local_history/preview_execution.rs` | `PREVIEW_DIRECT_CLEAR_CHARS` | 65,536 | cap | power of two |

### `crates/lushtext-ui/src/ui/window/notes/browser.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_RAW_PREVIEW_TEXT_MARGIN_HORIZONTAL_SP` | 12 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_RAW_PREVIEW_TEXT_MARGIN_VERTICAL_SP` | 10 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_ROW_SPACING_SP` | 12 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_ROW_MARGIN_VERTICAL_SP` | 3 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_ROW_MARGIN_START_SP` | 6 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_HEADER_MARGIN_START_SP` | 10 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_BROWSER_WIDTH_SP` | 980 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/browser.rs` | `NOTES_BROWSER_HEIGHT_SP` | 700 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/window/notes/editor_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/notes/editor_execution.rs` | `NOTE_EDITOR_SURFACE_WIDTH_SP` | 520 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/editor_execution.rs` | `NOTE_EDITOR_SURFACE_HEIGHT_SP` | 300 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/editor_execution.rs` | `NOTE_EDITOR_TEXT_MARGIN_HORIZONTAL_SP` | 12 | out: geometry | UI geometry in sp or px (D1) |
| `crates/lushtext-ui/src/ui/window/notes/editor_execution.rs` | `NOTE_EDITOR_TEXT_MARGIN_VERTICAL_SP` | 10 | out: geometry | UI geometry in sp or px (D1) |

### `crates/lushtext-ui/src/ui/window/notes/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `NOTES_BROWSER_SOURCE_TEXT_LIMIT` | 67,108,864 | presentation cap | up from 67,108,864: past it the browser source is truncated (D12); the browser's only text bound, no row count (`bound-notes-browser-by-budget` D3) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `NOTES_BROWSER_DIAGNOSTIC_LIMIT` | 1,024 | presentation cap | up from 1,024: diagnostics the user is shown (D12) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `NOTES_OPEN_EDITOR_SNAPSHOT_RETAINED_BYTE_LIMIT` | 4,194,304 | presentation cap | up from 4,194,304: past it open-editor notes are dropped (D12); admitted by `RetainedBudget` in sliced turns, no count (`bound-notes-browser-by-budget` D4) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `NOTES_SAVE_DEBOUNCE_MS` | 200 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `MAX_BOOKMARK_SAVE_ATTEMPTS` | 4 | retry budget | rounded up (D6) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `NOTE_SAVE_RESPONSE_REFRESH_DEBOUNCE_MS` | 80 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `COMMAND_PALETTE_NOTES_REFRESH_DEBOUNCE_MS` | 150 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `NOTES_BROWSER_SEARCH_DEBOUNCE_MS` | 150 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/window/notes/policy.rs` | `OPEN_EDITOR_SNAPSHOT_SLICE_ROWS` | 256 | cap | bookmark records per capture unit before the turn clock is read; a 20,000-bookmark capture took 2.0–4.9 ms in one dispatch on `main` (0.10–0.25 µs per bookmark), so 256 is far inside the 4 ms slice (`bound-notes-browser-by-budget` D4, D10) |

### `crates/lushtext-ui/src/ui/window/notes/row_model.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/notes/row_model.rs` | `LIVE_ROW_PRUNE_AT` | 1,024 | cap | map entries of handed-out row objects before dead ones are pruned; GTK holds about 205 rows (A1) plus the selection (`bound-notes-browser-by-budget`, Implementation decisions) |

### `crates/lushtext-ui/src/ui/window/preview.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/preview.rs` | `PREVIEW_SETTLE_DELAY_MS` | 16 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |
| `crates/lushtext-ui/src/ui/window/preview.rs` | `PREVIEW_SIDEBAR_ALLOCATION_MAX_FRAMES` | 8 | coverage window | power of two, rounded up |

### `crates/lushtext-ui/src/ui/window/recent_documents_journal.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/recent_documents_journal.rs` | `RECENT_DOCUMENTS_SAVE_DEBOUNCE_MS` | 250 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/window/search.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/search.rs` | `SEARCH_PANEL_TRANSITION_DELAY_MS` | 260 | out: time | time unit; time budgets follow the rule already (D1 non-goal) |

### `crates/lushtext-ui/src/ui/window/session_restore/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/session_restore/policy.rs` | `SESSION_RESTORE_PAGES_PER_TURN` | 4 | cap | power of two |
| `crates/lushtext-ui/src/ui/window/session_restore/policy.rs` | `SESSION_RESTORE_FILE_PLAN_PERMITS` | 2 | cap | power of two |

### `crates/lushtext-ui/src/ui/window/startup_data.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/startup_data.rs` | `MAX_PENDING_ACTIVATION_OPENS` | 64 | presentation cap | up from 64: files a CLI open admits (D12) |

### `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/item.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/item.rs` | `ROW_SPACING_SP` | 6 | out: geometry | UI geometry in sp: space between an All Tabs row's dot, text and state icons (`tab-strip-overflow-navigation` D6) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/item.rs` | `ROW_MARGIN_VERTICAL_SP` | 3 | out: geometry | UI geometry in sp: an All Tabs row's vertical inset (D6) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/item.rs` | `LIVE_ROW_PRUNE_AT` | 1,024 | cap | map entries of handed-out row objects before dead ones are pruned; GTK holds about 205 rows (A1) plus the selection (`tab-strip-overflow-navigation` D6) |

### `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `TAB_SCROLL_ANIMATION_MS` | 200 | out: time | one scroll step's animation length, Libadwaita's own tab-strip scroll (`SCROLL_ANIMATION_DURATION`, `tab-strip-overflow-navigation` D3) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `TAB_SCROLL_REPEAT_DELAY_MS` | 400 | out: time | press-and-hold delay before a scroll button repeats (D3) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `TAB_SCROLL_REPEAT_INTERVAL_MS` | 200 | out: time | repeat cadence of a held scroll button, one animation per step (D3) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `SELECTION_REVEAL_MAX_FRAMES` | 256 | coverage window | rounded up: frames the selection reveal may observe before it ends wherever the strip is, so it must span the allocation wait, the attach scrolls and the scroll window, about 45 frames at 120 Hz and 90 at 240 Hz; a smaller value leaves the selected tab out of view (`tab-strip-overflow-navigation` D12, D15) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `SELECTION_REVEAL_SCROLL_WINDOW_US` | 256,000 | out: time | how long the selection reveal waits after its one announcement before a still frame may end it: the strip's own 200 ms scroll animation keeps one whole pixel for several frames in its eased tail (`tab-strip-overflow-navigation` D12) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `SELECTION_REVEAL_READINESS_US` | 8,000,000 | out: time | how long a running selection reveal holds the `tab-overflow` readiness blocker, above its 256 frames at 60 Hz (about 4.3 s), so a window that paints no frame cannot hold readiness indefinitely (`tab-strip-overflow-navigation` D15) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `ALL_TABS_ANNOUNCE_DELAY_MS` | 500 | out: time | how long the All Tabs query rests before its match count is announced, the debounced-results lane's cooldown (D6) |
| `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` | `ALL_TABS_ROW_NAME_MAX_CHARS` | 512 | presentation cap | up from 512: characters of an All Tabs row's accessible name, at or above the longest the app builds (a 255-byte file name and its states; unit-tested) (D6) |

### `crates/lushtext-ui/src/ui/window/tab_overflow/scroll_execution.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/tab_overflow/scroll_execution.rs` | `TAB_SCROLLER_LOOKUP_DEPTH` | 3 | external fact | the depth of Libadwaita's `AdwTabBar` template (bar → revealer → box → scrolled window), ledger A132 |

### `crates/lushtext-ui/src/ui/window/zoom/policy.rs`

| File | Constant | Value | Kind | Rounding or reason |
|---|---|---|---|---|
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `ZOOM_HIGHLIGHT_DURATION_MS` | 400 | out: time | time unit; brief zoom indicator highlight duration (`400 ms`) |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `ZOOM_LINGER_DURATION_MS` | 1,000 | out: time | time unit; `100%` linger duration before collapsing (`1,000 ms`) |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `FOCUS_MODE_ZOOM_PILL_DURATION_MS` | 1,200 | out: time | time unit; Focus Mode bottom-right zoom pill reveal duration (`1,200 ms`) |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `SCROLL_UNITS_PER_MILLI` | 1,000 | out: factor | fixed-point milli-unit conversion factor |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `WHEEL_SCROLL_STEP_MILLI` | 1,000 | out: factor | discrete notched wheel delta per `10%` zoom step |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `SURFACE_SCROLL_STEP_MILLI` | 32,000 | out: geometry | touchpad surface delta per `10%` zoom step (`32 px` in milli-px) |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `PINCH_SCALE_UNIT_MILLI` | 1,000 | out: factor | neutral `1.0x` pinch scale in milli-scale |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `PINCH_DEADZONE_MILLI` | 50 | out: percent | initial `±5%` pinch deadzone before stepping off `base_zoom` |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `PINCH_HYSTERESIS_MILLI` | 20 | out: percent | `±2%` hysteresis band around `10%` grid midpoints |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `PERCENT_MILLI_UNIT` | 1,000 | out: factor | fixed-point milli-percent conversion factor |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `GRID_STEP_MILLI` | 10,000 | out: percent | `10%` zoom step expressed in milli-percent |
| `crates/lushtext-ui/src/ui/window/zoom/policy.rs` | `HALF_GRID_MILLI` | 5,000 | out: percent | half of `GRID_STEP_MILLI` for nearest-step rounding |
