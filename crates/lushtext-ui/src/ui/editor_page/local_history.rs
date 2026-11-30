// SPDX-License-Identifier: GPL-3.0-or-later

//! Tab-local local-history capture state and automatic snapshot cadence.
//!
//! The window shell owns browse and restore UX, but the editor tab is the
//! right place to track "clean versus modified" transitions and save lifecycle
//! details. Keeping that state here avoids re-deriving it from broader window
//! orchestration and lets automatic capture stay tightly coupled to one buffer.
//!
//! # Role
//!
//! This module carries **no role**. It is a **called presentation surface** of
//! `WFR-LOCAL-HISTORY`, whose canonical role home is `ui/window/local_history/`:
//! it is the per-tab capture adapter that home calls. Under
//! `gtk-adapter-module-boundaries` it is therefore outside the five-name role
//! taxonomy, takes none of those names, and owns no `policy.rs` and no
//! `evidence.rs` — the freshness tickets and predicates it uses are defined in
//! `ui/window/local_history/policy.rs` and **called** from here. Named in that
//! workflow's matrix row.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use gtk_lush_settle::SupersedingTimer;
use gtk_lush_signals::SignalBag;
use gtk_lush_tasks::spawn_blocking_then;
use gtk4::gio;
use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;

use crate::ui::buffer_snapshot::{self, BufferSnapshotHandle};
use crate::ui::window::local_history::policy::{
    BaselineCaptureFacts, BaselineCaptureTicket, PeriodicCaptureFacts, PeriodicCaptureTicket,
    baseline_capture_is_current, periodic_capture_is_current, should_reschedule_periodic_capture,
};
use lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin;
use lushtext_model::values::{
    CleanBaselineGeneration, EditGeneration, EditorGeneration, PathGeneration,
    PeriodicHistoryGeneration,
};
use lushtext_services::{persistence::json_store, persistence::local_history_service};

use super::LushtextEditorPage;

/// Last clean saved text retained for capturing the "before edits" baseline.
#[derive(Default)]
pub(crate) enum CleanBaselinePayload {
    #[default]
    Empty,
    Retained(crate::ui::plain_disposal::DisposalOwned<String>),
}

impl CleanBaselinePayload {
    pub(crate) fn is_some(&self) -> bool {
        matches!(self, Self::Retained(_))
    }

    pub(crate) fn take(&mut self) -> Option<crate::ui::plain_disposal::DisposalOwned<String>> {
        match std::mem::take(self) {
            Self::Empty => None,
            Self::Retained(text) => Some(text),
        }
    }
}

/// Active chunked periodic snapshot owned by local history, if any.
#[derive(Default)]
pub(crate) enum PeriodicSnapshotCapture {
    #[default]
    Idle,
    Capturing(BufferSnapshotHandle),
}

impl PeriodicSnapshotCapture {
    pub(crate) fn is_some(&self) -> bool {
        matches!(self, Self::Capturing(_))
    }

    pub(crate) fn take(&mut self) -> Option<BufferSnapshotHandle> {
        match std::mem::take(self) {
            Self::Idle => None,
            Self::Capturing(handle) => Some(handle),
        }
    }
}

/// Guarded body and worker-computed profile for Undo Restore.
#[derive(Default)]
pub(crate) enum RestoreUndoPayload {
    #[default]
    Empty,
    Retained(
        Box<(
            crate::ui::plain_disposal::DisposalOwned<String>,
            lushtext_model::document::paragraph_boundary::DocumentProfile,
        )>,
    ),
}

impl RestoreUndoPayload {
    pub(crate) fn is_some(&self) -> bool {
        matches!(self, Self::Retained(_))
    }

    pub(crate) fn take(
        &mut self,
    ) -> Option<(
        crate::ui::plain_disposal::DisposalOwned<String>,
        lushtext_model::document::paragraph_boundary::DocumentProfile,
    )> {
        match std::mem::take(self) {
            Self::Empty => None,
            Self::Retained(pair) => Some(*pair),
        }
    }
}

/// Test-only local-history availability override without large buffers.
#[cfg(feature = "test-utils")]
#[derive(Clone, Copy, Default)]
pub(crate) enum LocalHistoryAvailabilityOverride {
    #[default]
    DefaultPolicy,
    Forced(local_history_service::LocalHistoryAvailability),
}

/// Scalar generations and flags scoped to one editor tab's local-history workflow.
#[derive(Clone, Copy, Default)]
pub struct LocalHistoryMeta {
    pub clean_baseline_generation: CleanBaselineGeneration,
    pub baseline_retry_budget: u8,
    pub periodic_generation: PeriodicHistoryGeneration,
    pub editor_generation: EditorGeneration,
    pub path_generation: PathGeneration,
    pub edit_generation: EditGeneration,
    pub baseline_retry_pending: bool,
    pub automatic_capture_suppressed: bool,
    #[cfg(feature = "test-utils")]
    pub(crate) availability_override: LocalHistoryAvailabilityOverride,
}

/// Automatic local-history capture state scoped to one editor tab.
#[derive(Default)]
pub struct LocalHistoryState {
    pub(crate) last_clean_text: RefCell<CleanBaselinePayload>,
    pub periodic_timer: SupersedingTimer,
    pub(crate) periodic_snapshot: RefCell<PeriodicSnapshotCapture>,
    pub(crate) restore_undo_text: RefCell<RestoreUndoPayload>,
    pub buffer_signals: SignalBag,
    pub meta: Cell<LocalHistoryMeta>,
}

impl LocalHistoryState {
    #[must_use]
    pub fn meta(&self) -> LocalHistoryMeta {
        self.meta.get()
    }

    pub fn update_meta<R>(&self, f: impl FnOnce(&mut LocalHistoryMeta) -> R) -> R {
        let mut meta = self.meta.get();
        let out = f(&mut meta);
        self.meta.set(meta);
        out
    }
}

/// Default interval between automatic periodic snapshots while a document stays modified.
const DEFAULT_PERIODIC_CAPTURE_INTERVAL_MS: u64 = 5 * 60 * 1000;

/// Automatic snapshots are admitted before owning worker payloads so the
/// unbounded worker FIFO can retain only scalar/weak retry state, never one
/// document-sized string per modified tab.
static AUTOMATIC_HISTORY_CAPTURE_INFLIGHT: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Contended baselines wait as weak/scalar state and are admitted one at a
    /// time when the current automatic capture releases its payload permit.
    static BASELINE_CAPTURE_WAITERS: RefCell<VecDeque<glib::WeakRef<LushtextEditorPage>>> =
        const { RefCell::new(VecDeque::new()) };
}

struct AutomaticHistoryCapturePermit;

enum BaselineCaptureOutcome {
    Captured,
    Failed {
        detail: String,
        text: crate::ui::plain_disposal::DisposalOwned<String>,
    },
}

/// Whether one automatic baseline or periodic payload currently owns admission.
///
/// Process-wide by design: exactly one document-sized automatic capture payload
/// may cross the worker boundary at a time, so this is a property of the process
/// rather than of one editor. The local-history evidence surface projects it.
#[must_use]
pub(crate) fn automatic_capture_inflight() -> bool {
    AUTOMATIC_HISTORY_CAPTURE_INFLIGHT.load(Ordering::Acquire)
}

impl AutomaticHistoryCapturePermit {
    fn try_acquire() -> Option<Self> {
        AUTOMATIC_HISTORY_CAPTURE_INFLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
            .then_some(Self)
    }
}

impl Drop for AutomaticHistoryCapturePermit {
    fn drop(&mut self) {
        AUTOMATIC_HISTORY_CAPTURE_INFLIGHT.store(false, Ordering::Release);
        glib::MainContext::default().invoke(drain_next_baseline_capture_waiter);
    }
}

fn enqueue_baseline_capture_waiter(editor: &LushtextEditorPage) {
    if editor
        .imp()
        .local_history
        .update_meta(|meta| std::mem::replace(&mut meta.baseline_retry_pending, true))
    {
        return;
    }
    BASELINE_CAPTURE_WAITERS.with(|waiters| waiters.borrow_mut().push_back(editor.downgrade()));
}

fn drain_next_baseline_capture_waiter() {
    loop {
        let waiter = BASELINE_CAPTURE_WAITERS.with(|waiters| waiters.borrow_mut().pop_front());
        let Some(waiter) = waiter else {
            return;
        };
        let Some(editor) = waiter.upgrade() else {
            continue;
        };
        editor
            .imp()
            .local_history
            .update_meta(|meta| meta.baseline_retry_pending = false);
        if editor.is_modified()
            && editor.file_path().is_some()
            && editor
                .live_local_history_availability()
                .allows_automatic_capture()
        {
            editor.capture_local_history_baseline();
            return;
        }
    }
}

impl LushtextEditorPage {
    /// Extend the editor's native context menu with note and local-history actions.
    pub(crate) fn setup_local_history_context_menu(&self) {
        let menu = gio::Menu::new();

        let notes_section = gio::Menu::new();
        notes_section.append(Some("Toggle Bookmark"), Some("win.toggle-bookmark"));
        notes_section.append(Some("Edit Bookmark…"), Some("win.edit-bookmark-label"));
        notes_section.append(Some("Open Document Note…"), Some("win.open-document-note"));
        menu.append_section(None, &notes_section);

        let history_section = gio::Menu::new();
        history_section.append(Some("Local History…"), Some("win.show-local-history"));
        menu.append_section(None, &history_section);

        self.source_view().set_extra_menu(Some(&menu));
    }

    /// Install the tab-local signal tracking used by automatic local history capture.
    pub(crate) fn setup_local_history_tracking(&self) {
        let buffer = self.buffer();
        let editor_weak = self.downgrade();
        let handler_id = buffer.connect_changed(move |_| {
            if let Some(editor) = editor_weak.upgrade() {
                if editor.load_projection_suspended() {
                    return;
                }
                let state = &editor.imp().local_history;
                if let PeriodicSnapshotCapture::Capturing(snapshot) =
                    &*state.periodic_snapshot.borrow()
                {
                    snapshot.cancel();
                }
                state.update_meta(|meta| meta.edit_generation = meta.edit_generation.next());
            }
        });
        self.imp()
            .local_history
            .buffer_signals
            .track(&buffer, handler_id);

        let editor_weak = self.downgrade();
        let handler_id = buffer.connect_modified_changed(move |buffer| {
            let Some(editor) = editor_weak.upgrade() else {
                return;
            };
            if editor.load_projection_suspended() {
                return;
            }
            if editor
                .imp()
                .local_history
                .meta()
                .automatic_capture_suppressed
            {
                return;
            }

            if !buffer.is_modified() {
                editor.cancel_local_history_periodic_capture();
                editor.set_local_history_restore_undo_text(None);
                return;
            }

            if editor.file_path().is_none()
                || !editor
                    .live_local_history_availability()
                    .allows_automatic_capture()
            {
                editor.cancel_local_history_periodic_capture();
                return;
            }

            editor.capture_local_history_baseline();
            editor.schedule_local_history_periodic_capture();
        });
        self.imp()
            .local_history
            .buffer_signals
            .track(&buffer, handler_id);
    }

    /// Return the large-file-aware local-history mode for this editor.
    #[must_use]
    pub(crate) fn local_history_availability(
        &self,
    ) -> local_history_service::LocalHistoryAvailability {
        local_history_service::availability_for_scale(self.document_scale())
    }

    pub(crate) fn live_local_history_availability(
        &self,
    ) -> local_history_service::LocalHistoryAvailability {
        self.live_local_history_availability_for_chars(
            crate::ui::protected_fold::document_char_count(self.buffer().upcast_ref()),
        )
    }

    /// Classify live local-history admission from an already-read character count.
    ///
    /// Split out so an observer that has *already* read the buffer through
    /// `TemplateChild::try_get()` does not have to read it again through the
    /// panicking accessor. The evidence surface must answer for a disposed page,
    /// and this is the seam that lets it.
    #[cfg_attr(
        not(feature = "test-utils"),
        expect(
            clippy::unused_self,
            reason = "`self` is read only by the `test-utils` availability override below, so \
                      the receiver is genuinely unused in a default-feature build. It stays a \
                      method because it is the evidence surface's seam: callers hold the page \
                      and must reach it the same way in both feature configurations. Gated \
                      with `cfg_attr` so the expectation is self-policing — it fires exactly \
                      in the configuration where the receiver is unused, and fails the build \
                      if that ever stops being true."
        )
    )]
    pub(crate) fn live_local_history_availability_for_chars(
        &self,
        char_count: i32,
    ) -> local_history_service::LocalHistoryAvailability {
        #[cfg(feature = "test-utils")]
        if let LocalHistoryAvailabilityOverride::Forced(availability) =
            self.imp().local_history.meta().availability_override
        {
            return availability;
        }

        local_history_service::availability_for_live_buffer_chars(char_count)
    }

    /// Override live local-history admission without allocating a policy-sized test buffer.
    #[cfg(feature = "test-utils")]
    pub fn set_local_history_availability_for_test(
        &self,
        availability: local_history_service::LocalHistoryAvailability,
    ) {
        self.cancel_local_history_periodic_capture();
        self.imp().local_history.update_meta(|meta| {
            meta.availability_override = LocalHistoryAvailabilityOverride::Forced(availability);
        });
    }

    pub(crate) fn advance_local_history_path_generation(&self) {
        self.cancel_local_history_periodic_capture();
        self.imp()
            .local_history
            .update_meta(|meta| meta.path_generation = meta.path_generation.next());
    }

    fn replace_clean_baseline(
        &self,
        text: Option<crate::ui::plain_disposal::DisposalOwned<String>>,
    ) {
        let state = &self.imp().local_history;
        let has_text = text.is_some();
        state
            .last_clean_text
            .replace(text.map_or(CleanBaselinePayload::Empty, CleanBaselinePayload::Retained));
        state.update_meta(|meta| {
            meta.clean_baseline_generation = meta.clean_baseline_generation.next();
            meta.baseline_retry_budget = u8::from(has_text);
        });
    }

    /// Seed the tab's "last clean text" after a file load or reload completes.
    ///
    /// `content` is `None` when Protected View kept the body as its text
    /// source: an installed-protected document captures no local history
    /// (`long-line-protected-view`), so it has no clean baseline either.
    pub(crate) fn seed_local_history_from_guarded_loaded_content(
        &self,
        content: Option<crate::ui::plain_disposal::DisposalOwned<String>>,
    ) {
        let clean_text = content.filter(|_| {
            self.file_path().is_some()
                && self
                    .live_local_history_availability()
                    .allows_automatic_capture()
        });
        let clean_text =
            clean_text.map(crate::ui::plain_disposal::DisposalOwned::into_retained_current);
        self.replace_clean_baseline(clean_text);
        self.set_local_history_restore_undo_text(None);
        self.imp()
            .local_history
            .update_meta(|meta| meta.automatic_capture_suppressed = false);
        self.cancel_local_history_periodic_capture();
    }

    /// Treat restored draft content as the baseline for future local-history capture.
    pub(crate) fn seed_local_history_from_guarded_restored_draft(
        &self,
        content: crate::ui::plain_disposal::DisposalOwned<String>,
    ) {
        // A recovered protected document keeps its body as the Protected View
        // text source (design D4, D13), not as a local-history baseline.
        let Some(content) = self.retain_protected_source(content) else {
            self.replace_clean_baseline(None);
            self.set_local_history_restore_undo_text(None);
            self.cancel_local_history_periodic_capture();
            return;
        };
        let availability = local_history_service::availability_for_utf8_bytes(content.len());
        let clean_text = if self.file_path().is_some() && availability.allows_automatic_capture() {
            Some(content.into_retained_current())
        } else {
            None
        };
        self.replace_clean_baseline(clean_text);
        self.set_local_history_restore_undo_text(None);
        self.cancel_local_history_periodic_capture();
    }

    /// Persist the seeded restored-draft baseline after replacement publication.
    ///
    /// Bounded replacement suppresses intermediate buffer signals. GTK may have
    /// already marked the buffer modified by the terminal callback, so setting
    /// the flag to `true` again is not guaranteed to emit `modified-changed`.
    /// Start the baseline explicitly once the complete draft is visible.
    pub(crate) fn capture_restored_draft_baseline(&self) {
        self.capture_local_history_baseline();
        if self
            .live_local_history_availability()
            .allows_automatic_capture()
        {
            self.schedule_local_history_periodic_capture();
        }
    }

    /// Release document-sized history ownership after terminal memory eviction.
    pub(crate) fn release_local_history_residency_for_eviction(&self) {
        self.replace_clean_baseline(None);
        self.set_local_history_restore_undo_text(None);
        self.cancel_local_history_periodic_capture();
    }

    /// Suspend automatic capture while the save workflow toggles the modified flag.
    pub(crate) fn prepare_local_history_for_save(&self) {
        self.imp()
            .local_history
            .update_meta(|meta| meta.automatic_capture_suppressed = true);
        self.cancel_local_history_periodic_capture();
    }

    /// Finalize automatic-capture state after a successful save or Save As.
    pub(crate) fn complete_local_history_after_save_success(
        &self,
        clean_text: Option<crate::ui::plain_disposal::DisposalOwned<String>>,
    ) {
        self.replace_clean_baseline(clean_text);
        self.set_local_history_restore_undo_text(None);
        self.imp()
            .local_history
            .update_meta(|meta| meta.automatic_capture_suppressed = false);
        self.cancel_local_history_periodic_capture();
    }

    /// Resume normal capture tracking after a failed save restored the modified flag.
    pub(crate) fn complete_local_history_after_save_failure(&self) {
        self.imp()
            .local_history
            .update_meta(|meta| meta.automatic_capture_suppressed = false);
        if self.is_modified()
            && self
                .live_local_history_availability()
                .allows_automatic_capture()
        {
            self.schedule_local_history_periodic_capture();
        }
    }

    /// Publish local-history state after one complete current replacement.
    pub(crate) fn finish_local_history_buffer_replacement(&self) {
        let buffer = self.buffer();
        buffer.set_modified(true);

        if self.is_protected_view() {
            // No caret in Protected View: scroll the navigation mark instead.
            self.scroll_protected_navigation_to_top(0);
        } else {
            let start = buffer.start_iter();
            buffer.place_cursor(&start);
            self.scroll_to_document_iter(&start, 0.0, true, 0.0, 0.0);
        }

        self.clear_modified_line_marks();
        self.refresh_minimap();
        self.notify_memory_policy_changed();
        if self
            .live_local_history_availability()
            .allows_automatic_capture()
        {
            self.schedule_local_history_periodic_capture();
        }
    }

    /// Record or clear the guarded body used by the browser's undo-restore affordance.
    pub(crate) fn set_local_history_restore_undo_text(
        &self,
        text: Option<(
            crate::ui::plain_disposal::DisposalOwned<String>,
            lushtext_model::document::paragraph_boundary::DocumentProfile,
        )>,
    ) {
        let payload = text.map_or(RestoreUndoPayload::Empty, |pair| {
            RestoreUndoPayload::Retained(Box::new(pair))
        });
        self.imp().local_history.restore_undo_text.replace(payload);
    }

    /// Consume the pending undo-restore body without releasing its worker-drop guard.
    #[must_use]
    pub(crate) fn take_local_history_restore_undo_text(
        &self,
    ) -> Option<(
        crate::ui::plain_disposal::DisposalOwned<String>,
        lushtext_model::document::paragraph_boundary::DocumentProfile,
    )> {
        self.imp()
            .local_history
            .restore_undo_text
            .borrow_mut()
            .take()
    }

    fn capture_local_history_baseline(&self) {
        let Some(path) = self.file_path() else {
            return;
        };
        let Some(permit) = AutomaticHistoryCapturePermit::try_acquire() else {
            enqueue_baseline_capture_waiter(self);
            return;
        };
        let Some(clean_text) = self.imp().local_history.last_clean_text.borrow_mut().take() else {
            return;
        };
        let meta = self.imp().local_history.meta();
        let ticket = BaselineCaptureTicket {
            editor_generation: meta.editor_generation,
            path_generation: meta.path_generation,
            clean_baseline_generation: meta.clean_baseline_generation,
            path: path.clone(),
        };
        let retry_allowed = meta.baseline_retry_budget > 0;

        spawn_blocking_then(
            (self.downgrade(), permit),
            move || {
                delay_baseline_capture_for_test();
                if fail_baseline_capture_for_test() {
                    return BaselineCaptureOutcome::Failed {
                        detail: "injected baseline persistence failure".to_string(),
                        text: clean_text,
                    };
                }
                let data_dir = json_store::data_dir();
                match local_history_service::capture_snapshot_for_path(
                    &data_dir,
                    &path,
                    clean_text.as_str(),
                    LocalHistorySnapshotOrigin::Baseline,
                    local_history_service::LocalHistoryCapturePolicy::DeduplicateLatest,
                ) {
                    Ok(_) => {
                        drop(clean_text.into_inner_on_worker());
                        BaselineCaptureOutcome::Captured
                    }
                    Err(error) => BaselineCaptureOutcome::Failed {
                        detail: error.to_string(),
                        text: clean_text,
                    },
                }
            },
            move |(editor_weak, _permit), outcome| {
                let BaselineCaptureOutcome::Failed { detail, text } = outcome else {
                    return;
                };
                tracing::warn!("Failed to capture local-history baseline snapshot: {detail}");
                let Some(editor) = editor_weak.upgrade() else {
                    return;
                };
                let state = &editor.imp().local_history;
                let meta = state.meta();
                let facts = BaselineCaptureFacts {
                    editor_generation: meta.editor_generation,
                    path_generation: meta.path_generation,
                    clean_baseline_generation: meta.clean_baseline_generation,
                    path: editor.file_path(),
                    modified: editor.is_modified(),
                    baseline_slot_empty: !state.last_clean_text.borrow().is_some(),
                };
                if !baseline_capture_is_current(&ticket, &facts) {
                    return;
                }
                state
                    .last_clean_text
                    .replace(CleanBaselinePayload::Retained(text));
                let should_enqueue = retry_allowed
                    && state.update_meta(|meta| {
                        if let Some(remaining) = meta.baseline_retry_budget.checked_sub(1) {
                            meta.baseline_retry_budget = remaining;
                            true
                        } else {
                            false
                        }
                    });
                if should_enqueue {
                    enqueue_baseline_capture_waiter(&editor);
                }
            },
        );
    }

    /// Start baseline capture immediately through the production admission path.
    #[cfg(feature = "test-utils")]
    pub fn capture_local_history_baseline_for_test(&self) {
        self.capture_local_history_baseline();
    }

    fn schedule_local_history_periodic_capture(&self) {
        let generation = self.imp().local_history.update_meta(|meta| {
            meta.periodic_generation = meta.periodic_generation.next();
            meta.periodic_generation
        });

        let _ = self.imp().local_history.periodic_timer.arm(
            self,
            local_history_capture_interval(),
            move |editor, _| {
                editor.run_local_history_periodic_capture(generation);
            },
        );
    }

    pub(crate) fn cancel_local_history_periodic_capture(&self) {
        if let Some(snapshot) = self
            .imp()
            .local_history
            .periodic_snapshot
            .borrow_mut()
            .take()
        {
            snapshot.dispose();
        }
        let _ = self.imp().local_history.periodic_timer.invalidate();
        self.imp()
            .local_history
            .update_meta(|meta| meta.periodic_generation = meta.periodic_generation.next());
    }

    fn run_local_history_periodic_capture(&self, generation: PeriodicHistoryGeneration) {
        if self.imp().local_history.meta().periodic_generation != generation
            || !self.is_modified()
            || self.file_path().is_none()
        {
            return;
        }

        let buffer = self.buffer();
        // A load installation or whole-buffer replacement owns the buffer, which
        // holds neither the old text nor the new: capture it on the next tick
        // instead (the same guard draft capture uses).
        if self.draft_capture_blocked()
            || !self
                .live_local_history_availability()
                .allows_automatic_capture()
        {
            self.schedule_local_history_periodic_capture();
            return;
        }
        let Some(path) = self.file_path() else {
            return;
        };
        let Some(permit) = AutomaticHistoryCapturePermit::try_acquire() else {
            self.schedule_local_history_periodic_capture();
            return;
        };
        let meta = self.imp().local_history.meta();
        let ticket = PeriodicCaptureTicket {
            editor_generation: meta.editor_generation,
            path_generation: meta.path_generation,
            periodic_generation: generation,
            edit_generation: meta.edit_generation,
            path,
        };

        // A protected document (an edit-growth entry or a recovered draft:
        // an installed-protected one is never modified) is captured from its
        // text source on the worker, never by snapshotting the protected
        // buffer on GTK, which is quadratic inside a giant paragraph (ledger
        // A66; `protected-view-inspector-and-surfaces` task 3.1).
        if self.is_protected_view() {
            if let Some(source) = self.protected_source() {
                self.persist_periodic_protected_source(ticket, source, permit);
            } else {
                drop(permit);
                self.reschedule_local_history_after_capture();
            }
            return;
        }

        let editor_weak = self.downgrade();
        let finish = move |outcome: buffer_snapshot::BufferSnapshotOutcome| {
            let Some(editor) = editor_weak.upgrade() else {
                return;
            };
            editor
                .imp()
                .local_history
                .periodic_snapshot
                .borrow_mut()
                .take();
            match outcome {
                buffer_snapshot::BufferSnapshotOutcome::Captured(text) => {
                    editor.persist_periodic_snapshot_if_current(ticket.clone(), text, permit);
                }
                buffer_snapshot::BufferSnapshotOutcome::ExceededLimit { .. }
                | buffer_snapshot::BufferSnapshotOutcome::Cancelled(_) => {
                    drop(permit);
                    editor.reschedule_local_history_after_capture();
                }
            }
        };

        if buffer_snapshot::buffer_requires_chunked_snapshot(&buffer) {
            let snapshot = buffer_snapshot::snapshot_buffer_text_async_budgeted(
                buffer,
                lushtext_model::values::Bytes::from_bytes(
                    buffer_snapshot::BUFFER_SNAPSHOT_SYNC_BYTE_THRESHOLD,
                ),
                finish,
            );
            self.imp()
                .local_history
                .periodic_snapshot
                .replace(PeriodicSnapshotCapture::Capturing(snapshot));
        } else {
            finish(buffer_snapshot::snapshot_buffer_text_direct_budgeted(
                &buffer,
                lushtext_model::values::Bytes::from_bytes(
                    buffer_snapshot::BUFFER_SNAPSHOT_SYNC_BYTE_THRESHOLD,
                ),
            ));
        }
    }

    /// Start one periodic capture immediately for GTK lifecycle regression tests.
    #[cfg(feature = "test-utils")]
    pub fn run_local_history_periodic_capture_for_test(&self) {
        let _ = self.imp().local_history.periodic_timer.invalidate();
        let generation = self.imp().local_history.update_meta(|meta| {
            meta.periodic_generation = meta.periodic_generation.next();
            meta.periodic_generation
        });
        self.run_local_history_periodic_capture(generation);
    }

    fn persist_periodic_snapshot_if_current(
        &self,
        ticket: PeriodicCaptureTicket,
        text: buffer_snapshot::BufferSnapshotPayload,
        permit: AutomaticHistoryCapturePermit,
    ) {
        if !periodic_capture_is_current(&ticket, &self.periodic_capture_facts()) {
            drop(permit);
            self.reschedule_local_history_after_capture();
            return;
        }

        let path = ticket.path;
        spawn_blocking_then(
            (self.downgrade(), permit),
            move || {
                let text = text.into_string_on_worker();
                let data_dir = json_store::data_dir();
                local_history_service::capture_snapshot_for_path(
                    &data_dir,
                    &path,
                    &text,
                    LocalHistorySnapshotOrigin::Periodic,
                    local_history_service::LocalHistoryCapturePolicy::DeduplicateLatest,
                )
            },
            |(editor_weak, _permit), result| {
                if let Err(error) = result {
                    tracing::warn!("Failed to capture periodic local-history snapshot: {error}");
                }
                if let Some(editor) = editor_weak.upgrade() {
                    editor.reschedule_local_history_after_capture();
                }
            },
        );
    }

    /// The protected twin of `persist_periodic_snapshot_if_current`: the
    /// worker reads the immutable source (no copy on GTK).
    fn persist_periodic_protected_source(
        &self,
        ticket: PeriodicCaptureTicket,
        source: crate::ui::editor_page::protected_view::seams::ProtectedTextSource,
        permit: AutomaticHistoryCapturePermit,
    ) {
        if !periodic_capture_is_current(&ticket, &self.periodic_capture_facts()) {
            drop(permit);
            self.reschedule_local_history_after_capture();
            return;
        }
        let path = ticket.path;
        spawn_blocking_then(
            (self.downgrade(), permit),
            move || {
                let data_dir = json_store::data_dir();
                local_history_service::capture_snapshot_for_path(
                    &data_dir,
                    &path,
                    source.text(),
                    LocalHistorySnapshotOrigin::Periodic,
                    local_history_service::LocalHistoryCapturePolicy::DeduplicateLatest,
                )
            },
            |(editor_weak, _permit), result| {
                if let Err(error) = result {
                    tracing::warn!("Failed to capture periodic local-history snapshot: {error}");
                }
                if let Some(editor) = editor_weak.upgrade() {
                    editor.reschedule_local_history_after_capture();
                }
            },
        );
    }

    fn reschedule_local_history_after_capture(&self) {
        let backing = if self.file_path().is_some() {
            crate::ui::window::local_history::policy::PeriodicPathBacking::FileBacked
        } else {
            crate::ui::window::local_history::policy::PeriodicPathBacking::Untitled
        };
        let allowance = if self.imp().local_history.meta().automatic_capture_suppressed {
            crate::ui::window::local_history::policy::PeriodicCaptureAllowance::Suppressed
        } else {
            crate::ui::window::local_history::policy::PeriodicCaptureAllowance::Allowed
        };
        if should_reschedule_periodic_capture(self.is_modified(), backing, allowance) {
            self.schedule_local_history_periodic_capture();
        }
    }

    fn periodic_capture_facts(&self) -> PeriodicCaptureFacts {
        let meta = self.imp().local_history.meta();
        PeriodicCaptureFacts {
            editor_generation: meta.editor_generation,
            path_generation: meta.path_generation,
            periodic_generation: meta.periodic_generation,
            edit_generation: meta.edit_generation,
            path: self.file_path(),
            modified: self.is_modified(),
            availability: self.live_local_history_availability(),
        }
    }
}

fn local_history_capture_interval() -> Duration {
    #[cfg(debug_assertions)]
    if let Ok(raw) = std::env::var("LUSHTEXT_LOCAL_HISTORY_INTERVAL_MS")
        && let Ok(parsed) = raw.parse::<u64>()
    {
        return Duration::from_millis(parsed.max(1));
    }

    Duration::from_millis(DEFAULT_PERIODIC_CAPTURE_INTERVAL_MS)
}

fn delay_baseline_capture_for_test() {
    #[cfg(feature = "test-utils")]
    std::thread::sleep(Duration::from_millis(
        crate::ui::window::local_history::test_policy::baseline_delay_ms(),
    ));
}

fn fail_baseline_capture_for_test() -> bool {
    #[cfg(feature = "test-utils")]
    {
        crate::ui::window::local_history::test_policy::take_baseline_failure()
    }

    #[cfg(not(feature = "test-utils"))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Exactly one automatic capture payload may cross the worker boundary at a
    /// time, and the permit is released on drop.
    ///
    /// The admission flag is process-wide by design, because the thing being
    /// bounded is document-sized text in flight rather than per-editor state.
    /// That makes the acquire/release pair the whole contract: a permit that
    /// failed to release would silently disable automatic local-history capture
    /// for the rest of the session, and a permit that admitted twice would let
    /// two full document copies cross the boundary at once.
    ///
    /// `cargo-nextest` runs each test in its own process, so this test owning a
    /// process-global flag does not race its siblings.
    #[test]
    fn periodic_capture_admission_allows_only_one_text_payload() {
        let first = AutomaticHistoryCapturePermit::try_acquire().expect("first capture admitted");
        assert!(
            automatic_capture_inflight(),
            "the projected in-flight fact must agree with the held permit"
        );
        assert!(
            AutomaticHistoryCapturePermit::try_acquire().is_none(),
            "a second concurrent capture must be refused"
        );

        drop(first);

        assert!(
            !automatic_capture_inflight(),
            "dropping the permit must clear the projected in-flight fact"
        );
        assert!(
            AutomaticHistoryCapturePermit::try_acquire().is_some(),
            "admission must be re-acquirable after release"
        );
    }
}
