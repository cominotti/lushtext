// SPDX-License-Identifier: GPL-3.0-or-later

//! The paced re-analysis of an edit (`bound-context-flip-keystrokes`, C6c).
//!
//! **Cross-cutting coordination, no role** (`WFR-DOCUMENT-SCALE`), beside
//! `document_scale.rs`, whose edit after-handlers start it; the pure rule is
//! `model::reanalysis_pacing`.
//!
//! After an edit in a highlighted document, GtkSourceView's context engine
//! re-analyses from the edited line in one first update of up to 10 ms at
//! `G_PRIORITY_HIGH_IDLE` and, when that is not enough, in a
//! `G_PRIORITY_LOW` worker of 30 ms slices (ledger A69). A key that opens a
//! comment with no closer after it re-analyses the rest of the document, and
//! in JavaScript and TypeScript an ordinary key re-analyses most of what
//! follows it (ledger A85).
//!
//! So the edit's after-handler arms one **step** idle at
//! `G_PRIORITY_HIGH_IDLE - 1`, which dispatches before the first update (A85).
//! Each step calls `gtk_source_buffer_ensure_highlight` on an empty range at a
//! bound it chooses: the engine analyses from its invalid point up to the line
//! after the bound, reports the range in one `highlight-updated` and applies
//! no style tag (A85). A report that ends before the bound means the analysis
//! merged with the previous one, and the first update finds nothing left. A
//! report that reaches the bound continues the session with a step sized by
//! the pure rule. Once the session has spent the engine's own first-update
//! allowance without merging, syntax highlighting is removed for the session
//! (`DocumentScale::with_edit_reanalysis_reduction`): removing the language
//! removes the pending first update and worker (A85) and changes no text
//! (A27). The reduction is announced through the reduced-features notice like
//! every other.
//!
//! The steps never run while a load installation or a buffer replacement owns
//! the buffer (the watch's own condition), and a session ends without a
//! downgrade when one starts, when the language goes, or when the editor goes.

use std::cell::Cell;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;
use sourceview5::prelude::*;

use lushtext_model::document::reanalysis_pacing::{
    PacingNext, PacingSession, StepReport, after_step_within, reanalysis_allowance_us,
};
use lushtext_model::values::ReanalysisGeneration;

use super::LushtextEditorPage;

#[derive(Clone, Copy, Default)]
struct ReanalysisPacingMetrics {
    session: Option<PacingSession>,
    from: i32,
    queued: bool,
    generation: ReanalysisGeneration,
    capturing: bool,
    report: Option<(i32, i32)>,
    sessions: u64,
    steps: u64,
    longest_step_us: u64,
    merged: u64,
    downgrades: u64,
}

/// Per-editor pacing state.
#[derive(Default)]
pub struct ReanalysisPacingState {
    metrics: Cell<ReanalysisPacingMetrics>,
}

impl ReanalysisPacingState {
    fn update(&self, f: impl FnOnce(&mut ReanalysisPacingMetrics)) {
        let mut metrics = self.metrics.get();
        f(&mut metrics);
        self.metrics.set(metrics);
    }
}

/// Observable pacing state, for tests.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReanalysisPacingEvidence {
    /// Sessions started.
    pub sessions: u64,
    /// Steps run.
    pub steps: u64,
    /// The longest step, µs.
    pub longest_step_us: u64,
    /// Sessions that ended because the analysis merged.
    pub merged: u64,
    /// Sessions that removed syntax highlighting.
    pub downgrades: u64,
    /// Whether a session is active.
    pub active: bool,
}

/// The priority of a step: one above the context engine's first update
/// (`G_PRIORITY_HIGH_IDLE`), so every step dispatches before it (ledger A85).
fn step_priority() -> glib::Priority {
    glib::Priority::from(glib::ffi::G_PRIORITY_HIGH_IDLE - 1)
}

/// The bound one step analyses to: `from + chars`, at the start of the next
/// line (the engine analyses whole lines), or the buffer end.
fn step_bound(buffer: &sourceview5::Buffer, from: i32, chars: u32) -> gtk4::TextIter {
    let chars = i32::try_from(chars).unwrap_or(i32::MAX);
    let mut iter = buffer.iter_at_offset(from.saturating_add(chars));
    if !iter.starts_line() {
        iter.forward_line();
    }
    iter
}

impl LushtextEditorPage {
    /// Observable pacing state.
    #[must_use]
    pub fn reanalysis_pacing_evidence(&self) -> ReanalysisPacingEvidence {
        let m = self.imp().reanalysis_pacing.metrics.get();
        ReanalysisPacingEvidence {
            sessions: m.sessions,
            steps: m.steps,
            longest_step_us: m.longest_step_us,
            merged: m.merged,
            downgrades: m.downgrades,
            active: m.session.is_some(),
        }
    }

    /// Record the step's `highlight-updated` report (from `constructed`).
    pub(super) fn setup_reanalysis_pacing(&self) {
        let buffer = self.buffer();
        let editor_weak = self.downgrade();
        let id = buffer.connect_highlight_updated(move |_, start, end| {
            if let Some(editor) = editor_weak.upgrade() {
                editor.imp().reanalysis_pacing.update(|m| {
                    if m.capturing && m.report.is_none() {
                        m.report = Some((start.offset(), end.offset()));
                    }
                });
            }
        });
        self.imp().document_scale.signals.track(&buffer, id);
    }

    /// Whether an edit now re-analyses through the engine: a language is
    /// attached, highlighting is on, and the session scale allows it.
    fn reanalysis_applies(&self) -> bool {
        let buffer = self.buffer();
        buffer.language().is_some()
            && buffer.is_highlight_syntax()
            && self.document_scale().syntax_enabled
    }

    /// Pace the re-analysis of an edit whose earliest changed character is
    /// at `offset` (from the edit after-handlers, after the watch step).
    pub(super) fn pace_reanalysis_after_edit(&self, offset: i32) {
        if !self.reanalysis_applies() {
            return;
        }
        let buffer = self.buffer();
        let mut line_start = buffer.iter_at_offset(offset);
        line_start.set_line_offset(0);
        let state = &self.imp().reanalysis_pacing;
        let mut should_queue = false;
        let mut generation = ReanalysisGeneration::default();
        state.update(|m| {
            if m.session.is_none() {
                m.session = Some(PacingSession::START);
                m.from = line_start.offset();
                m.sessions = m.sessions.saturating_add(1);
            } else {
                m.from = m.from.min(line_start.offset());
            }
            if !m.queued {
                m.queued = true;
                should_queue = true;
                generation = m.generation;
            }
        });
        if !should_queue {
            return;
        }
        let editor_weak = self.downgrade();
        glib::idle_add_local_full(step_priority(), move || {
            let Some(editor) = editor_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if editor.run_reanalysis_step(generation) {
                glib::ControlFlow::Continue
            } else {
                editor.imp().reanalysis_pacing.update(|m| m.queued = false);
                glib::ControlFlow::Break
            }
        });
    }

    /// End any session without a downgrade (a load or replacement took the
    /// buffer, the language went, a new document session began). A queued
    /// step of it does nothing.
    pub(crate) fn cancel_reanalysis_pacing(&self) {
        self.imp().reanalysis_pacing.update(|m| {
            m.session = None;
            m.generation = m.generation.next();
        });
    }

    /// Run one step of the session of `generation`; `true` keeps the idle.
    fn run_reanalysis_step(&self, generation: ReanalysisGeneration) -> bool {
        let state = &self.imp().reanalysis_pacing;
        let m = state.metrics.get();
        if m.generation != generation {
            return false;
        }
        let Some(session) = m.session else {
            return false;
        };
        if !self.reanalysis_applies()
            || self.load_projection_suspended()
            || self.buffer_replacement_in_progress()
        {
            state.update(|m| m.session = None);
            return false;
        }
        let buffer = self.buffer();
        let bound = step_bound(&buffer, m.from, session.step_chars());
        state.update(|m| {
            m.report = None;
            m.capturing = true;
        });
        let started = glib::monotonic_time();
        buffer.ensure_highlight(&bound, &bound);
        let took_us = u64::try_from(glib::monotonic_time().saturating_sub(started)).unwrap_or(0);
        let mut captured_report = None;
        state.update(|m| {
            m.capturing = false;
            m.steps = m.steps.saturating_add(1);
            m.longest_step_us = m.longest_step_us.max(took_us);
            captured_report = m.report.take();
        });
        let report = match captured_report {
            // The report ends one character before the next line it stopped
            // at (`refresh_range`); a report short of the bound merged.
            Some((start, end)) if !bound.is_end() && end.saturating_add(1) >= bound.offset() => {
                state.update(|m| m.from = end);
                StepReport::ReachedBound {
                    analysed_chars: lushtext_model::values::CharCount::new(
                        u64::try_from(end.saturating_sub(start)).unwrap_or(0),
                    ),
                    took: lushtext_model::values::Micros::from_us(took_us),
                }
            }
            _ => StepReport::Merged,
        };
        match after_step_within(
            session,
            report,
            lushtext_model::values::Micros::from_us(reanalysis_allowance_us()),
        ) {
            PacingNext::Continue(next) => {
                state.update(|m| m.session = Some(next));
                true
            }
            PacingNext::Finished => {
                state.update(|m| {
                    m.session = None;
                    m.merged = m.merged.saturating_add(1);
                });
                false
            }
            PacingNext::Downgrade => {
                state.update(|m| {
                    m.session = None;
                    m.downgrades = m.downgrades.saturating_add(1);
                });
                let previous = self.document_scale();
                self.adopt_document_scale(previous, previous.with_edit_reanalysis_reduction());
                false
            }
        }
    }
}
