// SPDX-License-Identifier: GPL-3.0-or-later

//! Monotonic spans of application startup and window construction.
//!
//! `bound-window-construction-dispatch` (C4 of the long-line programme,
//! `docs/next/long-line-documents.md`) measures where the time before a
//! window's first presented frame goes, so it can be bounded by the settle
//! budget (`model::responsiveness_budget::B_SETTLE_US`). This module holds the
//! measurement as plain data; the GTK side (`ui::construction_spans`) reads
//! `g_get_monotonic_time()` and feeds it in. Every time here is in those
//! microseconds, the clock the responsiveness lane also uses.
//!
//! The record is always compiled, in every build: the shell-geometry evidence
//! and the automation snapshot project it, and recording costs a handful of
//! clock reads per window. It carries names the code chose and durations,
//! never a path, a setting value, or document content.

use crate::values::{Micros, MonotonicMicros};

/// How many construction stages one window records; later stages are counted
/// in [`WindowConstructionSpans::dropped_stages`] instead of growing the record.
///
/// Kind: coverage window; 48 rounded up to a power of two
/// (`power-of-two-thresholds` D5).
pub const MAX_CONSTRUCTION_STAGES: usize = 64;

/// The process-wide startup spans: GTK's own startup and LushText's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartupSpans {
    /// `parent_startup`, which is mostly `gtk_init` and `adw_init`
    /// (toolkit-owned; measured and reported, not budgeted).
    pub toolkit: Option<Micros>,
    /// LushText's own `startup` work after `parent_startup`.
    pub lushtext: Option<Micros>,
}

/// One named sub-span of a window's construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConstructionStageSpan {
    /// The stage's stable name (an identifier, never content).
    pub name: &'static str,
    /// When it started.
    pub started_at: MonotonicMicros,
    /// How long it took.
    pub duration: Micros,
}

/// Lifecycle timeline for one window's construction and first painted frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ConstructionTimeline {
    /// Construction has not started yet.
    #[default]
    Unstarted,
    /// Window construction began at `started_at`.
    Started {
        started_at: MonotonicMicros,
        construction_end: Option<MonotonicMicros>,
    },
    /// First frame painted at `first_frame` after construction started.
    FirstFramePainted {
        started_at: MonotonicMicros,
        construction_end: Option<MonotonicMicros>,
        first_frame: MonotonicMicros,
        largest_dispatch: Option<Micros>,
    },
}

/// The construction record of one window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowConstructionSpans {
    timeline: ConstructionTimeline,
    stages: Vec<ConstructionStageSpan>,
    dropped_stages: u32,
}

/// `end − start` as a duration; a clock that ran backwards reads as zero.
#[must_use]
pub const fn span_duration(start: MonotonicMicros, end: MonotonicMicros) -> Micros {
    start.saturating_elapsed(end)
}

impl WindowConstructionSpans {
    /// Start the record at `now`; a second call keeps the first start.
    pub fn begin(&mut self, now: MonotonicMicros) {
        if matches!(self.timeline, ConstructionTimeline::Unstarted) {
            self.timeline = ConstructionTimeline::Started {
                started_at: now,
                construction_end: None,
            };
        }
    }

    /// Record one stage that ran from `start` to `end`.
    pub fn record_stage(
        &mut self,
        name: &'static str,
        start: MonotonicMicros,
        end: MonotonicMicros,
    ) {
        if self.stages.len() >= MAX_CONSTRUCTION_STAGES {
            self.dropped_stages = self.dropped_stages.saturating_add(1);
            return;
        }
        self.stages.push(ConstructionStageSpan {
            name,
            started_at: start,
            duration: span_duration(start, end),
        });
    }

    /// Construction returned control to the main loop at `now`. Only the
    /// first call counts.
    pub fn finish_construction(&mut self, now: MonotonicMicros) {
        match &mut self.timeline {
            ConstructionTimeline::Started {
                construction_end, ..
            }
            | ConstructionTimeline::FirstFramePainted {
                construction_end, ..
            } => {
                construction_end.get_or_insert(now);
            }
            ConstructionTimeline::Unstarted => {}
        }
    }

    /// The window's first frame was painted at `now`, and the largest main
    /// loop dispatch observed until then was `largest_dispatch` (`None`
    /// when no watchdog measured it). Only the first call counts.
    pub fn record_first_frame(&mut self, now: MonotonicMicros, largest_dispatch: Option<Micros>) {
        if let ConstructionTimeline::Started {
            started_at,
            construction_end,
        } = self.timeline
        {
            self.timeline = ConstructionTimeline::FirstFramePainted {
                started_at,
                construction_end,
                first_frame: now,
                largest_dispatch,
            };
        }
    }

    /// When construction began, if it has.
    #[must_use]
    pub fn started_at(&self) -> Option<MonotonicMicros> {
        match self.timeline {
            ConstructionTimeline::Unstarted => None,
            ConstructionTimeline::Started { started_at, .. }
            | ConstructionTimeline::FirstFramePainted { started_at, .. } => Some(started_at),
        }
    }

    /// Whether the window has painted its first frame.
    #[must_use]
    pub fn first_frame_painted(&self) -> bool {
        matches!(
            self.timeline,
            ConstructionTimeline::FirstFramePainted { .. }
        )
    }

    /// From `LushtextWindow::new` until control returned to the main loop.
    #[must_use]
    pub fn window_construction(&self) -> Option<Micros> {
        match self.timeline {
            ConstructionTimeline::Started {
                started_at,
                construction_end: Some(end),
            }
            | ConstructionTimeline::FirstFramePainted {
                started_at,
                construction_end: Some(end),
                ..
            } => Some(span_duration(started_at, end)),
            ConstructionTimeline::Unstarted
            | ConstructionTimeline::Started {
                construction_end: None,
                ..
            }
            | ConstructionTimeline::FirstFramePainted {
                construction_end: None,
                ..
            } => None,
        }
    }

    /// From `LushtextWindow::new` until the first painted frame.
    #[must_use]
    pub fn first_frame_duration(&self) -> Option<Micros> {
        match self.timeline {
            ConstructionTimeline::FirstFramePainted {
                started_at,
                first_frame,
                ..
            } => Some(span_duration(started_at, first_frame)),
            ConstructionTimeline::Unstarted | ConstructionTimeline::Started { .. } => None,
        }
    }

    /// The largest main-loop dispatch before the first frame, when a watchdog
    /// measured it (the smoke-only responsiveness probe); never `Some(0)` for
    /// "unmeasured".
    #[must_use]
    pub fn largest_dispatch_before_first_frame(&self) -> Option<Micros> {
        match self.timeline {
            ConstructionTimeline::FirstFramePainted {
                largest_dispatch, ..
            } => largest_dispatch,
            ConstructionTimeline::Unstarted | ConstructionTimeline::Started { .. } => None,
        }
    }

    /// The recorded stages, in the order they ran.
    #[must_use]
    pub fn stages(&self) -> &[ConstructionStageSpan] {
        &self.stages
    }

    /// Stages not recorded because the record was full.
    #[must_use]
    pub fn dropped_stages(&self) -> u32 {
        self.dropped_stages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_measure_from_the_first_begin() {
        let mut spans = WindowConstructionSpans::default();
        assert_eq!(spans.window_construction(), None);
        spans.begin(MonotonicMicros::new(1_000));
        spans.begin(MonotonicMicros::new(5_000));
        spans.record_stage(
            "template",
            MonotonicMicros::new(1_000),
            MonotonicMicros::new(1_400),
        );
        spans.finish_construction(MonotonicMicros::new(3_000));
        spans.finish_construction(MonotonicMicros::new(9_000));
        spans.record_first_frame(MonotonicMicros::new(4_500), Some(Micros::from_us(2_100)));
        spans.record_first_frame(MonotonicMicros::new(8_000), Some(Micros::from_us(9)));
        assert_eq!(spans.started_at(), Some(MonotonicMicros::new(1_000)));
        assert_eq!(spans.window_construction(), Some(Micros::from_us(2_000)));
        assert_eq!(spans.first_frame_duration(), Some(Micros::from_us(3_500)));
        assert_eq!(
            spans.largest_dispatch_before_first_frame(),
            Some(Micros::from_us(2_100))
        );
        assert!(spans.first_frame_painted());
        assert_eq!(spans.stages()[0].duration, Micros::from_us(400));
    }

    #[test]
    fn nothing_finishes_before_it_began() {
        let mut spans = WindowConstructionSpans::default();
        spans.finish_construction(MonotonicMicros::new(10));
        spans.record_first_frame(MonotonicMicros::new(20), Some(Micros::from_us(5)));
        assert_eq!(spans.window_construction(), None);
        assert_eq!(spans.first_frame_duration(), None);
        assert!(!spans.first_frame_painted());
    }

    #[test]
    fn a_backwards_clock_reads_as_zero() {
        assert_eq!(
            span_duration(MonotonicMicros::new(10), MonotonicMicros::new(4)),
            Micros::ZERO
        );
        assert_eq!(
            span_duration(
                MonotonicMicros::new(i64::MIN),
                MonotonicMicros::new(i64::MAX)
            ),
            Micros::from_us(u64::MAX)
        );
    }

    #[test]
    fn stages_are_bounded_and_counted() {
        let mut spans = WindowConstructionSpans::default();
        spans.begin(MonotonicMicros::ZERO);
        for index in 0..(MAX_CONSTRUCTION_STAGES + 3) {
            let start = i64::try_from(index).expect("fits");
            spans.record_stage(
                "stage",
                MonotonicMicros::new(start),
                MonotonicMicros::new(start + start),
            );
        }
        assert_eq!(spans.stages().len(), MAX_CONSTRUCTION_STAGES);
        assert_eq!(spans.dropped_stages(), 3);
        assert_eq!(
            spans.stages().last().map(|stage| stage.duration.as_us()),
            Some(u64::try_from(MAX_CONSTRUCTION_STAGES - 1).expect("fits"))
        );
    }
}
