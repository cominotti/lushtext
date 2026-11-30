// SPDX-License-Identifier: GPL-3.0-or-later

//! The bounded evidence stream of the smoke-only responsiveness probe.
//!
//! `ui/responsiveness_probe.rs` measures the running application (main-loop
//! lateness, frame timing, input stamps, probe input-method calls) and hands
//! every observation here as a [`ProbeRecord`]. This module owns everything
//! about that evidence that needs no toolkit:
//!
//! - the one-line JSON encoding the `invowk cmd smoke responsiveness` driver reads
//!   (`scripts/responsiveness-smoke-driver.py`), with a stable `kind` per
//!   record and every time in `g_get_monotonic_time()` microseconds, which is
//!   `CLOCK_MONOTONIC` and therefore Python's `time.monotonic()`;
//! - [`LatenessAggregator`], which turns watchdog ticks into bounded evidence:
//!   one `late` record per tick at or above a threshold, a per-second log2
//!   histogram, and the top-K worst stalls;
//! - [`EvidenceWriter`], a bounded channel to one writer thread. Sending never
//!   blocks the GTK thread: a full channel drops the record and counts it, and
//!   the writer emits a `dropped` line before the next record it writes.
//!
//! No record carries document, note, draft, or search text: only times,
//! counts, sizes, and identifiers the probe assigns.
//!
//! Compiled only under `cfg(any(test, feature = "responsiveness-probes"))`:
//! shipped builds carry none of it, and the default unit-test lane tests it
//! without the feature.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::JoinHandle;

use crate::filesystem::write::EvidenceAppendLog;
use lushtext_model::budgets::responsiveness_budget::{HISTOGRAM_BUCKETS, histogram_bucket};
use lushtext_model::values::{Micros, MonotonicMicros};

/// Version of the record schema; the driver refuses a log it does not know.
pub const PROBE_LOG_VERSION: u32 = 1;

/// Records the channel holds before sends start dropping (the fixed-capacity
/// ring between the GTK thread and the writer).
///
/// Kind: cap; a power of two, rounded down.
pub const EVIDENCE_CHANNEL_CAPACITY: usize = 4_096;

/// Default lateness at or above which one `late` record is written per tick.
pub const DEFAULT_LATE_THRESHOLD_US: u64 = 1_000;

/// Watchdog time between two `second` histogram records.
pub const SECOND_RECORD_INTERVAL_US: i64 = 1_000_000;

/// Watchdog time between two `topk` records.
pub const TOP_K_RECORD_INTERVAL_US: i64 = 5_000_000;

/// How many worst stalls a `topk` record carries.
///
/// Kind: cap; a power of two, rounded down.
pub const TOP_K: usize = 16;

/// The post-open stage spans (`bound-post-open-settle`, design D1), in stage
/// order. Each wraps the LushText call that runs the stage, from the
/// activation turn that creates an editor page until the document settles;
/// the driver attributes a dispatch to the span that contains it.
pub const POST_OPEN_SPANS: [&str; 11] = [
    "post_open_activation",
    "post_open_editor_construct",
    "post_open_language_catalog",
    "post_open_language_attach",
    "post_open_install_direct",
    "post_open_install_slice",
    "post_open_publish",
    "post_open_highlight_attach",
    "post_open_first_editor_frame",
    // `scope-font-zoom-restyle`: a base-font change's provider load, and the
    // zoom-class swap of a zoom step or of a loaded font generation.
    "post_open_font_load",
    "post_open_font_swap",
];

/// The mark recorded on every `GtkSourceBuffer::highlight-updated` of an
/// editor buffer: an unspanned dispatch that ends at it was highlighting.
pub const HIGHLIGHT_UPDATED_MARK: &str = "highlight_updated";

/// The mark recorded on every change of an editor's vertical adjustment
/// `upper`: an unspanned dispatch that ends at it was line validation.
pub const ADJUSTMENT_UPPER_MARK: &str = "adjustment_upper";

/// The mark recorded on every change of an editor's vertical adjustment
/// `value` (a scroll): the lane credits a wheel only with a frame after the
/// wheel moved the view (review of `defer-background-tab-layout`: a wheel at
/// a document's end was charged with an unrelated frame 45 frames later). It
/// does not arm the settle sentinel.
pub const ADJUSTMENT_VALUE_MARK: &str = "adjustment_value";

/// The mark recorded after every text insertion into an editor buffer made
/// inside a user action (typing, paste), never by a load or replacement
/// install (`investigate-first-keys-without-frames`): the lane counts one per
/// typed key, so a key that reached no editor (a focus click that missed the
/// text view) fails the phase instead of being measured as a key that drew
/// nothing. It does not arm the settle sentinel.
pub const EDITOR_USER_INSERT_MARK: &str = "editor_user_insert";

/// The record of a `G_PRIORITY_LOW` settle sentinel idle that dispatched
/// after the last post-open span or mark (design D1, review R25): no
/// validation or highlighting idle, which run at higher priorities, was
/// ready when it ran.
pub const SETTLE_SENTINEL_MARK: &str = "settle_sentinel";

/// The environment variable that sets how many of each window's first
/// frames record their phase spans; the lane sets it only for post-open
/// cases.
pub const FRAME_PHASES_ENV: &str = "LUSHTEXT_RESPONSIVENESS_FRAME_PHASES";

/// How many of each window's first frames record their phase spans when
/// [`FRAME_PHASES_ENV`] is unset or unreadable.
///
/// Kind: cap; a power of two, rounded down.
pub const DEFAULT_FRAME_PHASE_FRAMES: u32 = 4;

/// The largest frame-phase window [`FRAME_PHASES_ENV`] may ask for: two
/// minutes of 120 Hz frames, so a typo cannot leave the handlers on forever.
///
/// Kind: coverage window; 14,400 rounded up to a power of two
/// (`power-of-two-thresholds` D5).
pub const MAX_FRAME_PHASE_FRAMES: u32 = 16 * 1024;

/// The frame-phase window an [`FRAME_PHASES_ENV`] value asks for: a positive
/// integer, clamped to [`MAX_FRAME_PHASE_FRAMES`]; anything else is the
/// default.
#[must_use]
pub fn frame_phase_frames(value: Option<&str>) -> u32 {
    value
        .and_then(|value| value.trim().parse::<u32>().ok())
        .filter(|frames| *frames > 0)
        .map_or(DEFAULT_FRAME_PHASE_FRAMES, |frames| {
            frames.min(MAX_FRAME_PHASE_FRAMES)
        })
}

/// Whether a span or mark arms the settle sentinel: every post-open span and
/// every mark except the sentinel's own record.
#[must_use]
pub fn arms_settle_sentinel(name: &str) -> bool {
    name.starts_with("post_open_")
        || name == HIGHLIGHT_UPDATED_MARK
        || name == ADJUSTMENT_UPPER_MARK
}

/// The input event kinds the probe stamps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeInputKind {
    /// A key press.
    KeyPress,
    /// A key release.
    KeyRelease,
    /// A scroll (wheel or smooth) event.
    Scroll,
    /// A pointer button press.
    ButtonPress,
    /// A pointer button release.
    ButtonRelease,
    /// A pointer motion: the lane reads where its pointer moves arrive in
    /// window coordinates before it clicks.
    Motion,
}

impl ProbeInputKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::KeyPress => "key-press",
            Self::KeyRelease => "key-release",
            Self::Scroll => "scroll",
            Self::ButtonPress => "button-press",
            Self::ButtonRelease => "button-release",
            Self::Motion => "motion",
        }
    }
}

/// Where an input event was headed when the window's capture handler saw it
/// (`investigate-first-keys-without-frames`): for a key, the window's focus
/// widget; for a pointer button, the widget under the pointer. An editor is
/// an editor page's text view or one of its descendants (its gutter), never a
/// minimap or a preview code block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeInputTarget {
    /// An editable editor text view.
    Editor,
    /// An editor text view that is not editable (Protected View): typed keys
    /// reach it and insert nothing.
    ReadOnlyEditor,
    /// An editable editor text view that holds typed input
    /// (`keep-keystrokes-during-install`: a workflow owns its buffer, its
    /// load is in flight, or held text waits): typed keys are inserted only
    /// when the held text is.
    HeldEditor,
    /// Any other widget.
    Other,
    /// No widget (no focus, or nothing under the pointer).
    Nothing,
}

impl ProbeInputTarget {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Editor => "editor",
            Self::ReadOnlyEditor => "read-only-editor",
            Self::HeldEditor => "held-editor",
            Self::Other => "other",
            Self::Nothing => "none",
        }
    }
}

/// Which probe input-method entry point asked for the surrounding text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeImTrigger {
    /// The text widget gained focus.
    FocusIn,
    /// The text widget reported a new cursor location.
    CursorLocation,
    /// A key event reached the input method.
    FilterKeypress,
    /// The text widget reset the input method.
    Reset,
}

impl ProbeImTrigger {
    const fn as_str(self) -> &'static str {
        match self {
            Self::FocusIn => "focus-in",
            Self::CursorLocation => "cursor-location",
            Self::FilterKeypress => "filter-keypress",
            Self::Reset => "reset",
        }
    }
}

/// One line of probe evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeRecord {
    /// The probe started: its configuration.
    Start {
        /// When the probe installed.
        t_us: MonotonicMicros,
        /// Process id of the measured application.
        pid: u32,
        /// The watchdog tick.
        tick_us: Micros,
        /// The lateness at or above which a `late` record is written.
        late_threshold_us: Micros,
        /// Whether the probe input method is registered.
        probe_im: bool,
    },
    /// One watchdog dispatch at least the threshold late.
    Late {
        /// When the watchdog was dispatched.
        t_us: MonotonicMicros,
        /// The ready time it was dispatched against.
        ready_us: MonotonicMicros,
        /// `t_us − ready_us`.
        lateness_us: Micros,
    },
    /// The watchdog ticks since the previous `second` record.
    Second {
        /// When the interval closed.
        t_us: MonotonicMicros,
        /// Ticks in the interval.
        ticks: u64,
        /// The largest lateness in the interval.
        max_lateness_us: Micros,
        /// Log2 histogram of the interval's latenesses (see
        /// `model::responsiveness_budget::histogram_bucket`).
        buckets: [u64; HISTOGRAM_BUCKETS],
    },
    /// The worst stalls since the probe started.
    TopK {
        /// When the record was taken.
        t_us: MonotonicMicros,
        /// `(dispatch time, lateness)` pairs, worst first.
        worst: Vec<(MonotonicMicros, Micros)>,
    },
    /// One frame whose timings are final (or fell out of the clock's
    /// history).
    Frame {
        /// When the probe read the timings.
        t_us: MonotonicMicros,
        /// The probe's id for the window.
        window: u32,
        /// The frame clock's counter for the frame.
        frame_counter: i64,
        /// The frame clock's frame time. Up to GTK 4.22 this was when the
        /// frame started; from GTK 4.24 the reworked frame clock aligns it to
        /// its refresh grid, so it can precede input the frame draws, and even
        /// follow the presentation (ledger A105). The driver attributes input
        /// to frames by `began_us` when present.
        frame_time_us: MonotonicMicros,
        /// When the frame began on the main loop (the probe's `before-paint`
        /// stamp, monotonic), if the probe saw it.
        began_us: Option<MonotonicMicros>,
        /// When the compositor presented it, if it reported that.
        presentation_us: Option<MonotonicMicros>,
        /// The refresh interval the clock reported, if any.
        refresh_interval_us: Option<i64>,
    },
    /// One input event, stamped when the window's capture handler saw it.
    Input {
        /// The handler's monotonic time.
        t_us: MonotonicMicros,
        /// The probe's id for the window.
        window: u32,
        /// The event kind.
        event: ProbeInputKind,
        /// The event's own compositor timestamp (`gdk_event_get_time`, ms).
        /// lushtext-lint: allow(boundary_primitive_units) — GDK `gdk_event_get_time()` compositor timestamp contract.
        event_time_ms: u32,
        /// Where the event was headed: the focus widget for a key, the
        /// widget under the pointer for a button, `None` for a scroll.
        target: Option<ProbeInputTarget>,
        /// The pointer position in whole window pixels, for a button or a
        /// motion.
        position: Option<(i32, i32)>,
    },
    /// One probe input-method request for the surrounding text.
    Im {
        /// When the request returned.
        t_us: MonotonicMicros,
        /// What asked.
        trigger: ProbeImTrigger,
        /// The surrounding text's length in bytes, or `None` when the client
        /// supplied none.
        surrounding_bytes: Option<u64>,
        /// The cursor's byte index in the surrounding text, `-1` with none.
        cursor_index: i64,
        /// Whether the client answered the request.
        handled: bool,
    },
    /// One named startup or window-construction span
    /// (`bound-window-construction-dispatch`): an identifier the code chose,
    /// never content.
    Span {
        /// When the probe recorded it.
        t_us: MonotonicMicros,
        /// The span's name (`startup_toolkit`, `window_construction`,
        /// `stage:<name>`, `first_frame`, ...).
        name: &'static str,
        /// When the span started.
        start_us: MonotonicMicros,
        /// When it ended.
        end_us: MonotonicMicros,
    },
    /// One named instant (`bound-post-open-settle`): a
    /// [`HIGHLIGHT_UPDATED_MARK`], an [`ADJUSTMENT_UPPER_MARK`] or a
    /// [`SETTLE_SENTINEL_MARK`]; an identifier, never content.
    Mark {
        /// When the probe recorded it.
        t_us: MonotonicMicros,
        /// The mark's name.
        name: &'static str,
    },
    /// Records the channel dropped since the previous written record.
    Dropped {
        /// When the writer noticed.
        t_us: MonotonicMicros,
        /// How many records were dropped.
        count: u64,
    },
}

impl ProbeRecord {
    /// Encode the record as one JSON line, newline included.
    #[must_use]
    pub fn to_json_line(&self) -> String {
        let mut line = String::with_capacity(128);
        self.write_json_line(&mut line);
        line
    }

    /// Append the record's JSON line, newline included, to `line` (the
    /// writer thread reuses one buffer for every record).
    pub fn write_json_line(&self, line: &mut String) {
        match self {
            Self::Start {
                t_us,
                pid,
                tick_us,
                late_threshold_us,
                probe_im,
            } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"start\",\"t_us\":{t_us},\"version\":{PROBE_LOG_VERSION},\
                     \"pid\":{pid},\"tick_us\":{},\"late_threshold_us\":{},\
                     \"probe_im\":{probe_im}}}",
                    tick_us.as_us(),
                    late_threshold_us.as_us(),
                );
            }
            Self::Late {
                t_us,
                ready_us,
                lateness_us,
            } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"late\",\"t_us\":{t_us},\"ready_us\":{ready_us},\
                     \"lateness_us\":{}}}",
                    lateness_us.as_us(),
                );
            }
            Self::Second {
                t_us,
                ticks,
                max_lateness_us,
                buckets,
            } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"second\",\"t_us\":{t_us},\"ticks\":{ticks},\
                     \"max_lateness_us\":{},\"buckets\":[",
                    max_lateness_us.as_us(),
                );
                for (index, bucket) in buckets.iter().enumerate() {
                    let separator = if index > 0 { "," } else { "" };
                    let _ = write!(line, "{separator}{bucket}");
                }
                line.push_str("]}");
            }
            Self::TopK { t_us, worst } => {
                let _ = write!(line, "{{\"kind\":\"topk\",\"t_us\":{t_us},\"worst\":[");
                for (index, (at, lateness)) in worst.iter().enumerate() {
                    let separator = if index > 0 { "," } else { "" };
                    let _ = write!(line, "{separator}[{},{}]", at.get(), lateness.as_us());
                }
                line.push_str("]}");
            }
            Self::Frame {
                t_us,
                window,
                frame_counter,
                frame_time_us,
                began_us,
                presentation_us,
                refresh_interval_us,
            } => {
                let source = if presentation_us.is_some() {
                    "presentation"
                } else {
                    "frame-time"
                };
                let _ = write!(
                    line,
                    "{{\"kind\":\"frame\",\"t_us\":{t_us},\"window\":{window},\
                     \"frame_counter\":{frame_counter},\"frame_time_us\":{frame_time_us},\
                     \"began_us\":{},\"presentation_us\":{},\"refresh_interval_us\":{},\
                     \"source\":\"{source}\"}}",
                    JsonOption(began_us.map(MonotonicMicros::get)),
                    JsonOption(presentation_us.map(MonotonicMicros::get)),
                    JsonOption(*refresh_interval_us),
                );
            }
            Self::Input {
                t_us,
                window,
                event,
                event_time_ms,
                target,
                position,
            } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"input\",\"t_us\":{t_us},\"window\":{window},\
                     \"event\":\"{}\",\"event_time_ms\":{event_time_ms}",
                    event.as_str()
                );
                if let Some(target) = target {
                    let _ = write!(line, ",\"target\":\"{}\"", target.as_str());
                }
                if let Some((x, y)) = position {
                    let _ = write!(line, ",\"x\":{x},\"y\":{y}");
                }
                line.push('}');
            }
            Self::Im {
                t_us,
                trigger,
                surrounding_bytes,
                cursor_index,
                handled,
            } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"im\",\"t_us\":{t_us},\"trigger\":\"{}\",\
                     \"surrounding_bytes\":{},\"cursor_index\":{cursor_index},\
                     \"handled\":{handled}}}",
                    trigger.as_str(),
                    JsonOption(*surrounding_bytes),
                );
            }
            Self::Span {
                t_us,
                name,
                start_us,
                end_us,
            } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"span\",\"t_us\":{t_us},\"name\":\"{name}\",\
                     \"start_us\":{start_us},\"end_us\":{end_us}}}"
                );
            }
            Self::Mark { t_us, name } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"mark\",\"t_us\":{t_us},\"name\":\"{name}\"}}"
                );
            }
            Self::Dropped { t_us, count } => {
                let _ = write!(
                    line,
                    "{{\"kind\":\"dropped\",\"t_us\":{t_us},\"count\":{count}}}"
                );
            }
        }
        line.push('\n');
    }
}

/// An optional number as JSON: the value, or `null`.
struct JsonOption<T>(Option<T>);

impl<T: std::fmt::Display> std::fmt::Display for JsonOption<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(value) => value.fmt(formatter),
            None => formatter.write_str("null"),
        }
    }
}

/// Turns watchdog ticks into bounded evidence: `late`, `second`, and `topk`
/// records.
#[derive(Debug)]
pub struct LatenessAggregator {
    late_threshold_us: Micros,
    interval_start_us: Option<MonotonicMicros>,
    last_top_k_us: Option<MonotonicMicros>,
    ticks: u64,
    max_lateness_us: Micros,
    buckets: [u64; HISTOGRAM_BUCKETS],
    /// Worst first; at most [`TOP_K`] entries.
    worst: Vec<(MonotonicMicros, Micros)>,
}

impl LatenessAggregator {
    /// An aggregator writing a `late` record per tick at or above
    /// `late_threshold_us`.
    #[must_use]
    pub fn new(late_threshold_us: Micros) -> Self {
        Self {
            late_threshold_us,
            interval_start_us: None,
            last_top_k_us: None,
            ticks: 0,
            max_lateness_us: Micros::ZERO,
            buckets: [0; HISTOGRAM_BUCKETS],
            worst: Vec::with_capacity(TOP_K + 1),
        }
    }

    /// Account one watchdog dispatch at `now_us` against `ready_us`, and
    /// return the records it completes, in order.
    pub fn tick(&mut self, now_us: MonotonicMicros, ready_us: MonotonicMicros) -> Vec<ProbeRecord> {
        let lateness_us = ready_us.saturating_elapsed(now_us);
        let mut records = Vec::new();
        let interval_start = *self.interval_start_us.get_or_insert(now_us);
        let last_top_k = *self.last_top_k_us.get_or_insert(now_us);
        self.ticks += 1;
        self.max_lateness_us = self.max_lateness_us.max(lateness_us);
        if let Some(bucket) = self.buckets.get_mut(histogram_bucket(lateness_us)) {
            *bucket += 1;
        }
        self.remember_worst(now_us, lateness_us);
        if lateness_us >= self.late_threshold_us {
            records.push(ProbeRecord::Late {
                t_us: now_us,
                ready_us,
                lateness_us,
            });
        }
        if now_us.get().saturating_sub(interval_start.get()) >= SECOND_RECORD_INTERVAL_US {
            records.push(ProbeRecord::Second {
                t_us: now_us,
                ticks: self.ticks,
                max_lateness_us: self.max_lateness_us,
                buckets: self.buckets,
            });
            self.interval_start_us = Some(now_us);
            self.ticks = 0;
            self.max_lateness_us = Micros::ZERO;
            self.buckets = [0; HISTOGRAM_BUCKETS];
        }
        if now_us.get().saturating_sub(last_top_k.get()) >= TOP_K_RECORD_INTERVAL_US {
            records.push(self.top_k_record(now_us));
            self.last_top_k_us = Some(now_us);
        }
        records
    }

    /// The worst stalls so far, as a `topk` record.
    #[must_use]
    pub fn top_k_record(&self, now_us: MonotonicMicros) -> ProbeRecord {
        ProbeRecord::TopK {
            t_us: now_us,
            worst: self.worst.clone(),
        }
    }

    fn remember_worst(&mut self, now_us: MonotonicMicros, lateness_us: Micros) {
        if self.worst.len() == TOP_K
            && self
                .worst
                .last()
                .is_some_and(|&(_, smallest)| smallest >= lateness_us)
        {
            return;
        }
        let position = self.worst.partition_point(|&(_, kept)| kept >= lateness_us);
        self.worst.insert(position, (now_us, lateness_us));
        self.worst.truncate(TOP_K);
    }
}

/// What a window's frame clock reports for one queued frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameTimingsState {
    /// The clock no longer holds the frame: it left the clock's history.
    Missing,
    /// The clock holds the frame, but its timings are not final yet.
    Incomplete,
    /// The frame's timings are final.
    Complete {
        /// When the compositor presented the frame, if it reported that.
        presentation_us: Option<MonotonicMicros>,
        /// The refresh interval the clock reported, if any.
        refresh_interval_us: Option<i64>,
    },
}

/// The painted frames of one window whose `frame` records are not written
/// yet, oldest first, and the rule deciding when each one is.
///
/// A frame's timings become final only after its `after-paint`, when the
/// compositor's presentation feedback arrives, so the probe queues each
/// painted frame and writes it once it is final. A queued frame is final when
/// its timings are complete, when the clock no longer holds it, when the queue
/// is over capacity, or when a **later** queued frame is already complete:
/// presentation feedback arrives in commit order, so a frame that is still
/// incomplete behind a complete one never completes (its commit received no
/// feedback). Without that last rule one such frame at the head held every
/// frame behind it until it left the clock's 16-frame history, which a
/// session that paints fewer frames never reaches: staged window composition
/// (`first-frame-window-shell`) made the first frame exactly such a frame, and
/// the measurement build wrote no `frame` record at all.
#[derive(Debug)]
pub struct FrameTimingsQueue {
    /// `(frame counter, frame time, began)`, oldest first.
    pending: VecDeque<(i64, MonotonicMicros, Option<MonotonicMicros>)>,
    capacity: usize,
}

impl FrameTimingsQueue {
    /// A queue holding at most `capacity` frames before the oldest is written
    /// without its timings.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            pending: VecDeque::with_capacity(capacity.saturating_add(1)),
            capacity,
        }
    }

    /// Queue the frame that just painted.
    pub fn painted(&mut self, frame_counter: i64, frame_time_us: MonotonicMicros) {
        self.painted_at(frame_counter, frame_time_us, None);
    }

    /// Queue the frame that just painted, with when it began on the main loop.
    pub fn painted_at(
        &mut self,
        frame_counter: i64,
        frame_time_us: MonotonicMicros,
        began_us: Option<MonotonicMicros>,
    ) {
        self.pending
            .push_back((frame_counter, frame_time_us, began_us));
    }

    /// Frames still waiting for final timings.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// Whether no frame is waiting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Remove every queued frame that is now final, oldest first, as `frame`
    /// records of `window` read at `now_us`. `timings` reports a queued
    /// frame's state by its counter; it is asked once per queued frame.
    pub fn take_final(
        &mut self,
        window: u32,
        now_us: MonotonicMicros,
        mut timings: impl FnMut(i64) -> FrameTimingsState,
    ) -> Vec<ProbeRecord> {
        let states: Vec<FrameTimingsState> = self
            .pending
            .iter()
            .map(|&(counter, _, _)| timings(counter))
            .collect();
        // Every frame up to the newest complete one is final.
        let settled = states
            .iter()
            .rposition(|state| matches!(state, FrameTimingsState::Complete { .. }))
            .map_or(0, |index| index + 1);
        let mut records = Vec::new();
        for (index, state) in states.into_iter().enumerate() {
            let over_capacity = self.pending.len() > self.capacity;
            if index >= settled && state == FrameTimingsState::Incomplete && !over_capacity {
                break;
            }
            let Some((frame_counter, frame_time_us, began_us)) = self.pending.pop_front() else {
                break;
            };
            let (presentation_us, refresh_interval_us) = match state {
                FrameTimingsState::Complete {
                    presentation_us,
                    refresh_interval_us,
                } => (presentation_us, refresh_interval_us),
                FrameTimingsState::Missing | FrameTimingsState::Incomplete => (None, None),
            };
            records.push(ProbeRecord::Frame {
                t_us: now_us,
                window,
                frame_counter,
                frame_time_us,
                began_us,
                presentation_us,
                refresh_interval_us,
            });
        }
        records
    }
}

/// The GTK-thread side of the evidence stream: a bounded channel to one
/// writer thread.
#[derive(Debug)]
pub struct EvidenceWriter {
    sender: Option<SyncSender<ProbeRecord>>,
    dropped: Arc<AtomicU64>,
    worker: Option<JoinHandle<()>>,
}

impl EvidenceWriter {
    /// Start a writer appending to `path` through the filesystem boundary.
    ///
    /// # Errors
    ///
    /// Returns the error opening `path` or spawning the thread.
    pub fn to_path(path: &Path, capacity: usize) -> std::io::Result<Self> {
        let mut log = EvidenceAppendLog::open(path)?;
        Self::spawn(capacity, move |line: &[u8]| log.append(line))
    }

    /// Start a writer that hands each encoded line to `append`, on its own
    /// thread. A failing `append` is counted as a drop; the writer keeps
    /// draining so senders never block.
    ///
    /// # Errors
    ///
    /// Returns the error spawning the thread.
    pub fn spawn(
        capacity: usize,
        mut append: impl FnMut(&[u8]) -> std::io::Result<()> + Send + 'static,
    ) -> std::io::Result<Self> {
        let (sender, receiver): (SyncSender<ProbeRecord>, Receiver<ProbeRecord>) =
            mpsc::sync_channel(capacity);
        let dropped = Arc::new(AtomicU64::new(0));
        let worker_dropped = Arc::clone(&dropped);
        let worker = std::thread::Builder::new()
            .name("lushtext-responsiveness-log".to_owned())
            .spawn(move || {
                let mut line = String::with_capacity(512);
                for record in receiver {
                    let pending = worker_dropped.swap(0, Ordering::Relaxed);
                    if pending > 0 {
                        line.clear();
                        ProbeRecord::Dropped {
                            t_us: record_time(&record),
                            count: pending,
                        }
                        .write_json_line(&mut line);
                        if append(line.as_bytes()).is_err() {
                            worker_dropped.fetch_add(pending, Ordering::Relaxed);
                        }
                    }
                    line.clear();
                    record.write_json_line(&mut line);
                    if append(line.as_bytes()).is_err() {
                        worker_dropped.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })?;
        Ok(Self {
            sender: Some(sender),
            dropped,
            worker: Some(worker),
        })
    }

    /// Queue `record` without blocking; a full channel drops and counts it.
    pub fn send(&self, record: ProbeRecord) {
        let Some(sender) = self.sender.as_ref() else {
            return;
        };
        // Full or disconnected: either way the record is dropped and counted.
        if sender.try_send(record).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Records dropped and not yet reported by a `dropped` line.
    #[must_use]
    pub fn pending_drops(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Close the channel and wait for the writer to drain it.
    pub fn finish(mut self) {
        self.close();
    }

    fn close(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for EvidenceWriter {
    fn drop(&mut self) {
        self.close();
    }
}

const fn record_time(record: &ProbeRecord) -> MonotonicMicros {
    match record {
        ProbeRecord::Start { t_us, .. }
        | ProbeRecord::Late { t_us, .. }
        | ProbeRecord::Second { t_us, .. }
        | ProbeRecord::TopK { t_us, .. }
        | ProbeRecord::Frame { t_us, .. }
        | ProbeRecord::Input { t_us, .. }
        | ProbeRecord::Im { t_us, .. }
        | ProbeRecord::Span { t_us, .. }
        | ProbeRecord::Mark { t_us, .. }
        | ProbeRecord::Dropped { t_us, .. } => *t_us,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::sync::mpsc::channel;

    #[test]
    fn every_record_kind_encodes_as_one_json_line() {
        let mut buckets = [0; HISTOGRAM_BUCKETS];
        buckets[2] = 5;
        let lines = [
            ProbeRecord::Start {
                t_us: MonotonicMicros::new(1),
                pid: 42,
                tick_us: Micros::from_us(2_000),
                late_threshold_us: Micros::from_us(1_000),
                probe_im: true,
            },
            ProbeRecord::Late {
                t_us: MonotonicMicros::new(10),
                ready_us: MonotonicMicros::new(4),
                lateness_us: Micros::from_us(6),
            },
            ProbeRecord::Second {
                t_us: MonotonicMicros::new(20),
                ticks: 5,
                max_lateness_us: Micros::from_us(3),
                buckets,
            },
            ProbeRecord::TopK {
                t_us: MonotonicMicros::new(30),
                worst: vec![
                    (MonotonicMicros::new(9), Micros::from_us(70)),
                    (MonotonicMicros::new(8), Micros::from_us(60)),
                ],
            },
            ProbeRecord::Frame {
                t_us: MonotonicMicros::new(40),
                window: 1,
                frame_counter: 7,
                frame_time_us: MonotonicMicros::new(35),
                began_us: Some(MonotonicMicros::new(36)),
                presentation_us: None,
                refresh_interval_us: Some(8_333),
            },
            ProbeRecord::Input {
                t_us: MonotonicMicros::new(50),
                window: 1,
                event: ProbeInputKind::Scroll,
                event_time_ms: 123,
                target: None,
                position: None,
            },
            ProbeRecord::Im {
                t_us: MonotonicMicros::new(60),
                trigger: ProbeImTrigger::CursorLocation,
                surrounding_bytes: Some(1_894_586),
                cursor_index: 12,
                handled: true,
            },
            ProbeRecord::Dropped {
                t_us: MonotonicMicros::new(70),
                count: 3,
            },
            ProbeRecord::Span {
                t_us: MonotonicMicros::new(80),
                name: "window_construction",
                start_us: MonotonicMicros::new(5),
                end_us: MonotonicMicros::new(75),
            },
            ProbeRecord::Mark {
                t_us: MonotonicMicros::new(90),
                name: HIGHLIGHT_UPDATED_MARK,
            },
            ProbeRecord::Input {
                t_us: MonotonicMicros::new(100),
                window: 1,
                event: ProbeInputKind::ButtonPress,
                event_time_ms: 124,
                target: Some(ProbeInputTarget::Other),
                position: Some((336, 400)),
            },
            ProbeRecord::Input {
                t_us: MonotonicMicros::new(110),
                window: 1,
                event: ProbeInputKind::KeyPress,
                event_time_ms: 125,
                target: Some(ProbeInputTarget::Editor),
                position: None,
            },
        ]
        .map(|record| record.to_json_line());
        assert_eq!(
            lines[0],
            "{\"kind\":\"start\",\"t_us\":1,\"version\":1,\"pid\":42,\"tick_us\":2000,\
             \"late_threshold_us\":1000,\"probe_im\":true}\n"
        );
        assert_eq!(
            lines[1],
            "{\"kind\":\"late\",\"t_us\":10,\"ready_us\":4,\"lateness_us\":6}\n"
        );
        assert_eq!(
            lines[2],
            "{\"kind\":\"second\",\"t_us\":20,\"ticks\":5,\"max_lateness_us\":3,\
             \"buckets\":[0,0,5,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]}\n"
        );
        assert_eq!(
            lines[3],
            "{\"kind\":\"topk\",\"t_us\":30,\"worst\":[[9,70],[8,60]]}\n"
        );
        assert_eq!(
            lines[4],
            "{\"kind\":\"frame\",\"t_us\":40,\"window\":1,\"frame_counter\":7,\
             \"frame_time_us\":35,\"began_us\":36,\"presentation_us\":null,\"refresh_interval_us\":8333,\
             \"source\":\"frame-time\"}\n"
        );
        assert_eq!(
            lines[5],
            "{\"kind\":\"input\",\"t_us\":50,\"window\":1,\"event\":\"scroll\",\
             \"event_time_ms\":123}\n"
        );
        assert_eq!(
            lines[6],
            "{\"kind\":\"im\",\"t_us\":60,\"trigger\":\"cursor-location\",\
             \"surrounding_bytes\":1894586,\"cursor_index\":12,\"handled\":true}\n"
        );
        assert_eq!(lines[7], "{\"kind\":\"dropped\",\"t_us\":70,\"count\":3}\n");
        assert_eq!(
            lines[8],
            "{\"kind\":\"span\",\"t_us\":80,\"name\":\"window_construction\",\
             \"start_us\":5,\"end_us\":75}\n"
        );
        assert_eq!(
            lines[9],
            "{\"kind\":\"mark\",\"t_us\":90,\"name\":\"highlight_updated\"}\n"
        );
        assert_eq!(
            lines[10],
            "{\"kind\":\"input\",\"t_us\":100,\"window\":1,\"event\":\"button-press\",\
             \"event_time_ms\":124,\"target\":\"other\",\"x\":336,\"y\":400}\n"
        );
        assert_eq!(
            lines[11],
            "{\"kind\":\"input\",\"t_us\":110,\"window\":1,\"event\":\"key-press\",\
             \"event_time_ms\":125,\"target\":\"editor\"}\n"
        );
        for line in lines {
            assert_eq!(line.matches('\n').count(), 1, "{line}");
        }
    }

    #[test]
    fn post_open_span_names_are_unique_prefixed_and_arm_the_sentinel() {
        let mut names = POST_OPEN_SPANS.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), POST_OPEN_SPANS.len(), "{POST_OPEN_SPANS:?}");
        for name in POST_OPEN_SPANS {
            assert!(name.starts_with("post_open_"), "{name}");
            assert!(arms_settle_sentinel(name), "{name}");
        }
        assert!(arms_settle_sentinel(HIGHLIGHT_UPDATED_MARK));
        assert!(arms_settle_sentinel(ADJUSTMENT_UPPER_MARK));
        // The sentinel's own record, and construction spans, re-arm nothing.
        assert!(!arms_settle_sentinel(SETTLE_SENTINEL_MARK));
        assert!(!arms_settle_sentinel("window_construction"));
        assert!(!arms_settle_sentinel("frame_layout"));
    }

    #[test]
    fn the_frame_phase_window_defaults_to_four_and_is_bounded() {
        assert_eq!(DEFAULT_FRAME_PHASE_FRAMES, 4);
        assert_eq!(frame_phase_frames(None), 4);
        assert_eq!(frame_phase_frames(Some("")), 4);
        assert_eq!(frame_phase_frames(Some("0")), 4);
        assert_eq!(frame_phase_frames(Some("-3")), 4);
        assert_eq!(frame_phase_frames(Some("many")), 4);
        assert_eq!(frame_phase_frames(Some("1")), 1);
        assert_eq!(frame_phase_frames(Some(" 240 ")), 240);
        assert_eq!(
            frame_phase_frames(Some("4294967295")),
            MAX_FRAME_PHASE_FRAMES
        );
    }

    #[test]
    fn aggregator_writes_late_ticks_seconds_and_the_worst_stalls() {
        let mut aggregator = LatenessAggregator::new(Micros::from_us(1_000));
        assert!(
            aggregator
                .tick(MonotonicMicros::ZERO, MonotonicMicros::ZERO)
                .is_empty()
        );
        let late = aggregator.tick(MonotonicMicros::new(2_500), MonotonicMicros::new(1_000));
        assert_eq!(
            late,
            vec![ProbeRecord::Late {
                t_us: MonotonicMicros::new(2_500),
                ready_us: MonotonicMicros::new(1_000),
                lateness_us: Micros::from_us(1_500),
            }]
        );
        assert!(
            aggregator
                .tick(MonotonicMicros::new(4_000), MonotonicMicros::new(3_900))
                .is_empty()
        );
        let closing = aggregator.tick(
            MonotonicMicros::new(1_000_000),
            MonotonicMicros::new(999_999),
        );
        let ProbeRecord::Second {
            ticks,
            max_lateness_us,
            buckets,
            ..
        } = closing[0]
        else {
            panic!("expected a second record, got {closing:?}");
        };
        assert_eq!(ticks, 4);
        assert_eq!(max_lateness_us, Micros::from_us(1_500));
        assert_eq!(buckets.iter().sum::<u64>(), 4);
        assert_eq!(buckets[histogram_bucket(Micros::from_us(1_500))], 1);
        let ProbeRecord::TopK { worst, .. } = aggregator.top_k_record(MonotonicMicros::new(1))
        else {
            panic!("top_k_record returns a topk record");
        };
        assert_eq!(
            worst[0],
            (MonotonicMicros::new(2_500), Micros::from_us(1_500))
        );
        assert!(worst.is_sorted_by(|a, b| a.1 >= b.1));
    }

    #[test]
    fn top_k_keeps_only_the_worst() {
        let mut aggregator = LatenessAggregator::new(Micros::from_us(u64::MAX));
        for step in 0..100i64 {
            let lateness = (step * 37) % 101;
            let _ = aggregator.tick(
                MonotonicMicros::new(step * 10),
                MonotonicMicros::new(step * 10 - lateness),
            );
        }
        let ProbeRecord::TopK { worst, .. } = aggregator.top_k_record(MonotonicMicros::ZERO) else {
            panic!("top_k_record returns a topk record");
        };
        assert_eq!(worst.len(), TOP_K);
        assert!(worst.is_sorted_by(|a, b| a.1 >= b.1));
        assert_eq!(worst[0].1, Micros::from_us(100));
    }

    #[test]
    fn a_full_channel_drops_counts_and_reports_before_the_next_record() {
        let written = Arc::new(Mutex::new(Vec::<String>::new()));
        let (entered_tx, entered) = channel::<()>();
        let (release, gate) = channel::<()>();
        let sink = Arc::clone(&written);
        let mut first = true;
        let writer = EvidenceWriter::spawn(2, move |line| {
            if first {
                // Hold the writer inside its first record so the channel fills.
                first = false;
                let _ = entered_tx.send(());
                let _ = gate.recv();
            }
            sink.lock()
                .expect("sink")
                .push(String::from_utf8_lossy(line).into_owned());
            Ok(())
        })
        .expect("writer starts");
        let record = |t_us| ProbeRecord::Late {
            t_us: MonotonicMicros::new(t_us),
            ready_us: MonotonicMicros::ZERO,
            lateness_us: Micros::ZERO,
        };
        writer.send(record(1));
        entered.recv().expect("the writer takes the first record");
        // Capacity 2: two queue, three drop, and send never blocks.
        for t_us in 2..7 {
            writer.send(record(t_us));
        }
        assert_eq!(writer.pending_drops(), 3);
        release.send(()).expect("release the writer");
        writer.finish();
        let lines = written.lock().expect("sink").clone();
        assert_eq!(
            lines,
            vec![
                record(1).to_json_line(),
                ProbeRecord::Dropped {
                    t_us: MonotonicMicros::new(2),
                    count: 3,
                }
                .to_json_line(),
                record(2).to_json_line(),
                record(3).to_json_line(),
            ]
        );
    }

    #[test]
    fn a_failing_append_counts_as_dropped_and_the_writer_keeps_draining() {
        let writer = EvidenceWriter::spawn(8, |_| Err(std::io::Error::other("disk full")))
            .expect("writer starts");
        for t_us in 0..4 {
            writer.send(ProbeRecord::Dropped {
                t_us: MonotonicMicros::new(t_us),
                count: 0,
            });
        }
        let dropped = Arc::clone(&writer.dropped);
        writer.finish();
        assert!(dropped.load(Ordering::Relaxed) >= 1);
    }

    /// The frame counters and presentation times of `frame` records.
    fn frames(records: &[ProbeRecord]) -> Vec<(i64, Option<MonotonicMicros>)> {
        records
            .iter()
            .map(|record| match record {
                ProbeRecord::Frame {
                    frame_counter,
                    presentation_us,
                    ..
                } => (*frame_counter, *presentation_us),
                other => panic!("not a frame record: {other:?}"),
            })
            .collect()
    }

    fn presented(frame_counter: i64) -> FrameTimingsState {
        FrameTimingsState::Complete {
            presentation_us: Some(MonotonicMicros::new(frame_counter * 100 + 50)),
            refresh_interval_us: Some(8_333),
        }
    }

    #[test]
    fn a_frame_that_never_completes_does_not_hold_the_frames_behind_it() {
        // Frame 0 gets no presentation feedback; every later frame is
        // presented before the next one paints (the shape staged window
        // composition produces). Fewer than the clock's 16-frame history
        // paint, so no frame ever leaves it.
        let mut queue = FrameTimingsQueue::new(64);
        let mut written = Vec::new();
        for painted in 0..4 {
            queue.painted(painted, MonotonicMicros::new(painted * 100));
            written.extend(
                queue.take_final(1, MonotonicMicros::new(painted), |counter| {
                    if counter == 0 || counter == painted {
                        FrameTimingsState::Incomplete
                    } else {
                        presented(counter)
                    }
                }),
            );
        }
        assert_eq!(
            frames(&written),
            vec![
                (0, None),
                (1, Some(MonotonicMicros::new(150))),
                (2, Some(MonotonicMicros::new(250))),
            ],
            "the incomplete first frame is written once a later one completed"
        );
        assert_eq!(queue.len(), 1, "the newest frame waits for its feedback");
    }

    #[test]
    fn an_incomplete_frame_waits_while_nothing_after_it_completed() {
        let mut queue = FrameTimingsQueue::new(64);
        queue.painted(0, MonotonicMicros::ZERO);
        queue.painted(1, MonotonicMicros::new(100));
        let written = queue.take_final(1, MonotonicMicros::new(5), |_| {
            FrameTimingsState::Incomplete
        });
        assert!(written.is_empty());
        assert_eq!(queue.len(), 2);
        let written = queue.take_final(1, MonotonicMicros::new(6), presented);
        assert_eq!(
            frames(&written),
            vec![
                (0, Some(MonotonicMicros::new(50))),
                (1, Some(MonotonicMicros::new(150))),
            ]
        );
        assert!(queue.is_empty());
    }

    #[test]
    fn a_frame_the_clock_dropped_is_written_without_timings() {
        let mut queue = FrameTimingsQueue::new(64);
        queue.painted(3, MonotonicMicros::new(300));
        queue.painted(4, MonotonicMicros::new(400));
        let written = queue.take_final(2, MonotonicMicros::new(9), |counter| {
            if counter == 3 {
                FrameTimingsState::Missing
            } else {
                FrameTimingsState::Incomplete
            }
        });
        assert_eq!(frames(&written), vec![(3, None)]);
        assert_eq!(queue.len(), 1);
    }

    #[test]
    fn a_frame_keeps_when_it_began_beside_its_frame_time() {
        // GTK 4.24 aligns the frame time to the refresh grid (ledger A105), so
        // the probe also keeps when the frame began on the main loop.
        let mut queue = FrameTimingsQueue::new(64);
        queue.painted_at(
            5,
            MonotonicMicros::new(1_000),
            Some(MonotonicMicros::new(1_400)),
        );
        let written = queue.take_final(1, MonotonicMicros::new(9), presented);
        assert!(matches!(
            written.as_slice(),
            [ProbeRecord::Frame {
                frame_time_us,
                began_us,
                ..
            }] if *frame_time_us == MonotonicMicros::new(1_000)
                && *began_us == Some(MonotonicMicros::new(1_400))
        ));
        let line = written[0].to_json_line();
        assert!(line.contains("\"began_us\":1400"), "{line}");
    }

    #[test]
    fn an_over_capacity_queue_writes_its_oldest_frames() {
        let mut queue = FrameTimingsQueue::new(2);
        for counter in 0..4 {
            queue.painted(counter, MonotonicMicros::new(counter));
        }
        let written = queue.take_final(1, MonotonicMicros::new(9), |_| {
            FrameTimingsState::Incomplete
        });
        assert_eq!(frames(&written), vec![(0, None), (1, None)]);
        assert_eq!(queue.len(), 2);
    }
}
