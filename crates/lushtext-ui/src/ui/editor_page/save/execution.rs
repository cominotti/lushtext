// SPDX-License-Identifier: GPL-3.0-or-later

//! Coordination: the document-save workflow's execution job.
//!
//! Execution is the admitted half — capture, dispatch, write, accept. It begins
//! only after [`admission`](super::admission) has granted byte capacity, and it
//! is the only place the workflow touches document-sized text or the durable
//! write boundary.
//!
//! The stage body that actually writes the user's bytes is
//! [`write_snapshot_async`]. It is deliberately one function rather than several:
//! the worker closure it builds is a single ordered contract — format, write,
//! canonicalize, capture history, decide the text's disposition — and splitting
//! it would put a `spawn_blocking_then` boundary in the middle of a durable
//! write. The facade narrates it as one stage and names where control resumes.
//!
//! Two freshness guards operate here and they are different seams.
//! [`super::policy::QueuedSaveTicket`] decides whether a *queued* request may
//! still be admitted; [`SaveCompletionTicket`] decides whether a *completed*
//! worker result may still mutate the editor. Both stay.

use crate::ui::editor_page::edit_lock::EditLock;
use crate::ui::editor_page::protected_view::seams::ProtectedTextSource;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk_lush_tasks::spawn_blocking_then;
use gtk4::subclass::prelude::ObjectSubclassIsExt;
use sourceview5::prelude::*;

use crate::ui::buffer_snapshot;
use crate::ui::editor_page::{
    BufferReplacementOutcome, BufferReplacementRequest, BufferReplacementTicket,
    BufferReplacementWorkflow, EditorSaveError, LushtextEditorPage,
};
use lushtext_model::document::encoding::{
    DocumentEncoding, FileHealthFinding, FileHealthFindingKind, FileHealthSeverity,
};
use lushtext_model::document::paragraph_boundary::DocumentProfile;
use lushtext_model::values::{
    BufferReplacementGeneration, EditGeneration, LoadGeneration, PathGeneration, SaveGeneration,
};
use lushtext_services::{editor_io, filesystem::metadata as fs_metadata};

use super::admission::{self, SavePayloadPermit};
use super::policy::{
    QueuedSaveTicket, SaveCaptureMode, SaveTextDisposition, SaveWriteClassification,
    classify_saved_text, save_capture_mode,
};
use super::{SaveCallback, evidence};

/// Temporary view flags captured while a save makes the editor read-only.
///
/// The load workflow keeps its own equivalent inside `LoadInstallationState`.
/// They are deliberately not shared: each workflow owns the flags it suspended,
/// so neither has to reach into the other's residual state.
pub(super) struct SaveViewInteractivity {
    lock: EditLock,
    cursor_visible: bool,
}

impl SaveViewInteractivity {
    fn suspend(editor: &LushtextEditorPage) -> Self {
        let view = editor.source_view();
        let captured = Self {
            // The buffer-level lock, not `set_editable(false)`: restoring
            // `editable` would invalidate every line of the saved document
            // (edit_lock.rs).
            lock: editor.lock_edits(),
            cursor_visible: view.is_cursor_visible(),
        };
        view.set_cursor_visible(false);
        captured
    }

    fn restore(self, editor: &LushtextEditorPage) {
        // A save never changes what the buffer holds.
        editor.unlock_edits(
            self.lock,
            lushtext_model::document::held_input::ContentDisposition::Unchanged,
        );
        editor.source_view().set_cursor_visible(self.cursor_visible);
    }
}

/// Freshness of one dispatched write, checked before its result may be accepted.
#[derive(Clone, Copy)]
pub(super) struct SaveCompletionTicket {
    save_generation: SaveGeneration,
    path_generation: PathGeneration,
    load_generation: LoadGeneration,
    edit_generation: EditGeneration,
    close_session_identity: Option<u64>,
}

impl SaveCompletionTicket {
    fn capture(editor: &LushtextEditorPage, close_session_identity: Option<u64>) -> Self {
        let hist = editor.imp().local_history.meta();
        Self {
            save_generation: editor.imp().save.meta.get().generation,
            path_generation: hist.path_generation,
            load_generation: editor.imp().load_tracking.generation.get(),
            edit_generation: hist.edit_generation,
            close_session_identity,
        }
    }

    fn is_current(self, editor: &LushtextEditorPage) -> bool {
        let hist = editor.imp().local_history.meta();
        editor.is_saving()
            && editor.imp().save.meta.get().generation == self.save_generation
            && hist.path_generation == self.path_generation
            && editor.imp().load_tracking.generation.get() == self.load_generation
            && hist.edit_generation == self.edit_generation
            && self
                .close_session_identity
                .is_none_or(|identity| admission::close_save_session_is_current(editor, identity))
    }
}

/// Request-bound state that must survive snapshotting until the write consumes it.
struct AdmittedSaveContext {
    ticket: SaveCompletionTicket,
    lossy_policy: editor_io::LossyEncodingPolicy,
    permit: SavePayloadPermit,
}

struct SaveWriteFacts {
    size: u64,
    mtime: Option<lushtext_model::values::UnixSecs>,
    canonical_path: Option<PathBuf>,
    permit: SavePayloadPermit,
    /// The save wrote a byte-exact copy of the file the document was loaded
    /// from, so the loaded bytes' decode facts (an inexact decode, the health
    /// findings) still describe the saved file.
    byte_exact_copy: bool,
}

enum SavedBodyDisposition {
    Unchanged {
        clean_text: Option<crate::ui::plain_disposal::DisposalOwned<String>>,
    },
    MirrorFormatted {
        formatted_text: crate::ui::plain_disposal::DisposalOwned<String>,
        formatted_profile: DocumentProfile,
        retain_as_clean: bool,
    },
}

struct SaveWriteOutcome {
    facts: SaveWriteFacts,
    body: SavedBodyDisposition,
}

/// Begin one admitted save: revalidate, suspend the view, then capture text.
///
/// Control leaves this function in one of two ways. A buffer under the chunked
/// threshold is captured inline and continues straight into
/// [`write_snapshot_async`]. A buffer over it yields to the main loop, and
/// control resumes in the snapshot callback installed here.
pub(super) fn begin_admitted_save(
    editor: &LushtextEditorPage,
    ticket: QueuedSaveTicket,
    lossy_policy: editor_io::LossyEncodingPolicy,
    permit: SavePayloadPermit,
    callback: SaveCallback,
) {
    if !admission::queued_save_ticket_is_current(editor, &ticket) {
        admission::finish_queued_save_without_admission(editor, ticket.save_generation);
        callback(Err(EditorSaveError::SnapshotCancelled));
        return;
    }

    let path = ticket.path.clone();
    let close_session_identity = ticket.close_session_identity;

    editor.cancel_load();
    // Re-check the incomplete-installation gate **after** cancelling, not only
    // at the queue stage.
    //
    // `cancel_load` on a live bounded installation deliberately empties the
    // buffer in slices and sets `installation_incomplete`; the buffer at this
    // instant holds a half-installed decode of the file. The queue stage checks
    // this gate, but a load can start *between* queueing and admission — the
    // shared byte budget can hold a queued save for as long as another save is
    // writing, and no load entry point gates on `is_saving()`. Capturing text
    // here without re-checking would write that partial decode over the user's
    // file. Refuse exactly as the queue stage does, and let the retry come from
    // the user once the load settles.
    if let Some(refusal) = admission::whole_document_refusal(editor) {
        admission::finish_queued_save_without_admission(editor, ticket.save_generation);
        callback(Err(refusal));
        return;
    }
    evidence::record_admitted_ticket(editor, ticket);
    let admitted = AdmittedSaveContext {
        ticket: SaveCompletionTicket::capture(editor, close_session_identity),
        lossy_policy,
        permit,
    };
    let restore_state = SaveViewInteractivity::suspend(editor);
    editor.refresh_accessibility_metadata();

    // A Protected View document is saved from its retained text source, on
    // the worker, with no GTK snapshot (quadratic inside a giant paragraph,
    // ledger A66) and no transformation (design D9).
    if let Some(source) = editor.protected_source() {
        write_protected_source_async(editor, path, source, restore_state, admitted, callback);
        return;
    }

    if buffer_snapshot::buffer_requires_chunked_snapshot(&editor.buffer()) {
        let editor_weak = editor.downgrade();
        let snapshot_callback = move |outcome| {
            let Some(editor) = editor_weak.upgrade() else {
                return;
            };
            editor.imp().save.take_snapshot();
            match outcome {
                buffer_snapshot::BufferSnapshotOutcome::Captured(text) => {
                    write_snapshot_async(&editor, path, text, restore_state, admitted, callback);
                }
                buffer_snapshot::BufferSnapshotOutcome::Cancelled(_)
                | buffer_snapshot::BufferSnapshotOutcome::ExceededLimit { .. } => {
                    finish_save_snapshot_without_write(&editor, restore_state, callback);
                }
            }
        };
        #[cfg(feature = "test-utils")]
        let snapshot = buffer_snapshot::snapshot_buffer_text_async_for_test(
            editor.buffer().upcast::<gtk4::TextBuffer>(),
            None,
            {
                let mut mutation = None;
                editor
                    .imp()
                    .save
                    .update_meta(|m| mutation = m.snapshot_test_mutation.take());
                mutation
            },
            snapshot_callback,
        );
        #[cfg(not(feature = "test-utils"))]
        let snapshot =
            buffer_snapshot::snapshot_buffer_text_async(editor.buffer(), snapshot_callback);
        editor.imp().save.set_snapshot(snapshot);
        return;
    }

    let buffer = editor.buffer();
    let text = buffer_snapshot::BufferSnapshotPayload::direct(
        buffer_snapshot::snapshot_buffer_text_direct(&buffer),
    );
    write_snapshot_async(editor, path, text, restore_state, admitted, callback);
}

/// Write a Protected View document's text source (design D9): the bytes the
/// buffer holds, in the recorded encoding, with no save-time transformation
/// (no EditorConfig formatting, no line-ending normalization, so `Mixed`
/// endings are written verbatim) and so no mirror-back. Control leaves the GTK
/// thread inside `spawn_blocking_then` and resumes in the completion, which
/// publishes through the same accepted-save terminal as an ordinary save.
fn write_protected_source_async(
    editor: &LushtextEditorPage,
    path: PathBuf,
    source: ProtectedTextSource,
    restore_view_state: SaveViewInteractivity,
    admitted: AdmittedSaveContext,
    callback: SaveCallback,
) {
    let AdmittedSaveContext {
        ticket,
        lossy_policy,
        permit,
    } = admitted;
    editor.prepare_local_history_for_save();
    let was_modified_before_save = editor.buffer().is_modified();
    let encoding_state = editor.document_encoding_state();
    let encoding = encoding_state.save_encoding;
    let history_availability = editor.live_local_history_availability();
    // An unmodified document kept in its opened encoding saves as a
    // byte-exact copy of the file it was loaded from (review S3): exact for
    // every encoding, where re-encoding the source is exact only when the
    // decode round-trips.
    let loaded_file = (!was_modified_before_save && encoding == encoding_state.opened_encoding)
        .then(|| editor.loaded_file_identity())
        .flatten();
    let decode_inexact = editor.decode_is_inexact();
    spawn_blocking_then(
        editor.clone(),
        move || {
            let copied = match loaded_file.as_ref() {
                Some(loaded) => editor_io::copy_loaded_file_to_path(loaded, &path)?,
                None => None,
            };
            let byte_exact_copy = copied.is_some();
            let write_result = match copied {
                Some(result) => result,
                // The loaded file changed since: re-encoding would not give
                // back the bytes it was read from.
                None if loaded_file.is_some() && decode_inexact => {
                    return Err(EditorSaveError::WriteTemp {
                        path,
                        source: std::io::Error::other(
                            "the file changed on disk since it was opened, and this \
                             document's encoding cannot write the same bytes again",
                        ),
                    });
                }
                None => editor_io::write_document_verbatim_to_path(
                    &path,
                    source.text(),
                    encoding,
                    lossy_policy,
                )?,
            };
            let canonical_path = fs_metadata::canonical_path(&path).ok();
            if history_availability.allows_browsing() {
                let data_dir = lushtext_services::persistence::json_store::data_dir();
                if let Err(error) = lushtext_services::persistence::local_history_service::capture_snapshot_for_path(
                    &data_dir,
                    &path,
                    source.text(),
                    lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin::Save,
                    lushtext_services::persistence::local_history_service::LocalHistoryCapturePolicy::DeduplicateLatest,
                ) {
                    tracing::warn!(
                        "Saved {}, but local-history snapshot capture failed: {error}",
                        path.display()
                    );
                }
            }
            Ok::<_, EditorSaveError>(SaveWriteOutcome {
                facts: SaveWriteFacts {
                    size: write_result.bytes_written,
                    mtime: write_result.modified_at_secs,
                    canonical_path,
                    permit,
                    byte_exact_copy,
                },
                body: SavedBodyDisposition::Unchanged { clean_text: None },
            })
        },
        move |editor, result| {
            if !ticket.is_current(&editor) {
                finish_save_formatting_without_acceptance(&editor, restore_view_state, callback);
                return;
            }
            match result {
                Ok(outcome) => {
                    evidence::record_formatting_rewrite(&editor, false);
                    let clean_text = match outcome.body {
                        SavedBodyDisposition::Unchanged { clean_text } => clean_text,
                        SavedBodyDisposition::MirrorFormatted { .. } => None,
                    };
                    finish_accepted_save(
                        &editor,
                        outcome.facts,
                        clean_text,
                        restore_view_state,
                        None,
                        callback,
                    );
                }
                Err(error) => {
                    evidence::record_write_classification(&editor, classify_write_error(&error));
                    restore_view_after_save(&editor, restore_view_state);
                    editor.buffer().set_modified(was_modified_before_save);
                    editor.complete_local_history_after_save_failure();
                    editor.refresh_accessibility_metadata();
                    callback(Err(error));
                }
            }
        },
    );
}

/// Restore the view after a chunked snapshot ends without coherent text.
fn finish_save_snapshot_without_write(
    editor: &LushtextEditorPage,
    restore_state: SaveViewInteractivity,
    callback: SaveCallback,
) {
    restore_state.restore(editor);
    evidence::clear_admitted_ticket(editor);
    editor.notify_memory_policy_changed();
    editor.refresh_accessibility_metadata();
    callback(Err(EditorSaveError::SnapshotCancelled));
}

/// Spawn the background write and restore any temporary view state afterwards.
///
/// Control leaves the GTK thread inside `spawn_blocking_then` and resumes in the
/// completion closure below. When save formatting rewrote the text, control
/// inverts a second time through the bounded buffer-replacement workflow, and
/// resumes in the replacement's terminal callback — which is where the tab is
/// finally marked clean, because the saved bytes and the live buffer must agree
/// first.
fn write_snapshot_async(
    editor: &LushtextEditorPage,
    path: PathBuf,
    text: buffer_snapshot::BufferSnapshotPayload,
    restore_view_state: SaveViewInteractivity,
    admitted: AdmittedSaveContext,
    callback: SaveCallback,
) {
    let AdmittedSaveContext {
        ticket,
        lossy_policy,
        permit,
    } = admitted;
    editor.prepare_local_history_for_save();
    let was_modified_before_save = editor.buffer().is_modified();
    let metadata = editor.document_encoding_state();
    let formatting_overrides = editor.formatting_overrides();
    let history_availability = editor.live_local_history_availability();

    spawn_blocking_then(
        editor.clone(),
        move || {
            let text = text.into_guarded_string_on_worker();
            let formatted_text = editor_io::apply_save_formatting_overrides_borrowed(
                text.as_str(),
                formatting_overrides,
            );
            let formatting_changed = formatted_text.as_ref() != text.as_str();
            let write_result = editor_io::write_document_to_path(
                &path,
                formatted_text.as_ref(),
                metadata.save_encoding,
                metadata.save_line_ending,
                lossy_policy,
            )?;
            let size = write_result.bytes_written;
            let mtime = write_result.modified_at_secs;
            let canonical_path = fs_metadata::canonical_path(&path).ok();

            if history_availability.allows_browsing() {
                let data_dir = lushtext_services::persistence::json_store::data_dir();
                if let Err(error) = lushtext_services::persistence::local_history_service::capture_snapshot_for_path(
                    &data_dir,
                    &path,
                    formatted_text.as_ref(),
                    lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin::Save,
                    lushtext_services::persistence::local_history_service::LocalHistoryCapturePolicy::DeduplicateLatest,
                ) {
                    tracing::warn!(
                        "Saved {}, but local-history snapshot capture failed: {error}",
                        path.display()
                    );
                }
            }

            let history_capture = if history_availability.allows_automatic_capture() {
                super::policy::HistoryCaptureAvailability::Available
            } else {
                super::policy::HistoryCaptureAvailability::Unavailable
            };
            let disposition = classify_saved_text(formatting_changed, history_capture);
            let body = match disposition {
                SaveTextDisposition::MirrorFormattedIntoBuffer { retain_as_clean } => {
                    let formatted_text = formatted_text.into_owned();
                    let formatted_profile = DocumentProfile::of_text(&formatted_text);
                    SavedBodyDisposition::MirrorFormatted {
                        formatted_text: text.map_preserving_reservation(|_| formatted_text),
                        formatted_profile,
                        retain_as_clean,
                    }
                }
                SaveTextDisposition::RetainCapturedAsClean => {
                    drop(formatted_text);
                    SavedBodyDisposition::Unchanged {
                        clean_text: Some(text),
                    }
                }
                SaveTextDisposition::RetireCaptured => {
                    drop(formatted_text);
                    drop(text.into_inner_on_worker());
                    SavedBodyDisposition::Unchanged { clean_text: None }
                }
            };
            Ok::<_, EditorSaveError>(SaveWriteOutcome {
                facts: SaveWriteFacts {
                    size,
                    mtime,
                    canonical_path,
                    permit,
                    byte_exact_copy: false,
                },
                body,
            })
        },
        move |editor, result| {
            // A stale completion publishes nothing, however the write ended.
            if !ticket.is_current(&editor) {
                finish_save_formatting_without_acceptance(&editor, restore_view_state, callback);
                return;
            }
            match result {
                Ok(outcome) => {
                    let facts = outcome.facts;
                    let (formatted_text, formatted_profile, retain_formatted_as_clean) =
                        match outcome.body {
                            SavedBodyDisposition::Unchanged { clean_text } => {
                                evidence::record_formatting_rewrite(&editor, false);
                                finish_accepted_save(
                                    &editor,
                                    facts,
                                    clean_text,
                                    restore_view_state,
                                    None,
                                    callback,
                                );
                                return;
                            }
                            SavedBodyDisposition::MirrorFormatted {
                                formatted_text,
                                formatted_profile,
                                retain_as_clean,
                            } => (formatted_text, formatted_profile, retain_as_clean),
                        };
                    evidence::record_formatting_rewrite(&editor, true);
                    let cursor_offset = editor
                        .buffer()
                        .iter_at_mark(&editor.buffer().get_insert())
                        .offset();
                    let freshness_editor = editor.downgrade();
                    let terminal_editor = editor.downgrade();
                    let completed_body = Rc::new(RefCell::new(None));
                    let completed_body_for_request = Rc::clone(&completed_body);
                    let completed_body_for_terminal = Rc::clone(&completed_body);
                    editor.replace_buffer_bounded(
                        BufferReplacementRequest::new_guarded_returning_body_on_complete(
                            BufferReplacementTicket {
                                workflow: BufferReplacementWorkflow::SaveFormatting,
                                generation: BufferReplacementGeneration::new(
                                    ticket.save_generation.get(),
                                ),
                            },
                            formatted_text,
                            move |_| {
                                freshness_editor
                                    .upgrade()
                                    .is_some_and(|editor| ticket.is_current(&editor))
                            },
                            move |replacement| {
                                let Some(editor) = terminal_editor.upgrade() else {
                                    return;
                                };
                                match replacement {
                                    BufferReplacementOutcome::Complete {
                                        ticket:
                                            BufferReplacementTicket {
                                                workflow: BufferReplacementWorkflow::SaveFormatting,
                                                generation,
                                            },
                                        ..
                                    } if generation.get() == ticket.save_generation.get()
                                        && ticket.is_current(&editor) =>
                                    {
                                        let clean_text = if retain_formatted_as_clean {
                                            completed_body_for_terminal.borrow_mut().take()
                                        } else {
                                            None
                                        };
                                        evidence::record_mirror_back_completed(&editor);
                                        finish_accepted_save(
                                            &editor,
                                            facts,
                                            clean_text,
                                            restore_view_state,
                                            Some(cursor_offset),
                                            callback,
                                        );
                                    }
                                    _ => finish_save_formatting_without_acceptance(
                                        &editor,
                                        restore_view_state,
                                        callback,
                                    ),
                                }
                            },
                            move |body| {
                                completed_body_for_request.replace(Some(body));
                            },
                        )
                        .with_profile(formatted_profile),
                    );
                }
                Err(error) => {
                    evidence::record_write_classification(&editor, classify_write_error(&error));
                    restore_view_after_save(&editor, restore_view_state);
                    editor.buffer().set_modified(was_modified_before_save);
                    editor.complete_local_history_after_save_failure();
                    editor.refresh_accessibility_metadata();
                    callback(Err(error));
                }
            }
        },
    );
}

/// Classify one failed write against the durable-write contract.
///
/// `BeforeRename` means the previous bytes are intact and the document must stay
/// modified. `AfterRename` means the new bytes are on disk but the directory
/// sync did not complete, which is a durability warning and never a lost save.
const fn classify_write_error(error: &EditorSaveError) -> SaveWriteClassification {
    match error {
        EditorSaveError::DurabilityUnconfirmed { .. } => {
            SaveWriteClassification::DurabilityUnconfirmed
        }
        _ => SaveWriteClassification::FailedBeforeRename,
    }
}

fn restore_view_after_save(editor: &LushtextEditorPage, restore: SaveViewInteractivity) {
    restore.restore(editor);
    evidence::clear_admitted_ticket(editor);
    editor.notify_memory_policy_changed();
}

fn finish_save_formatting_without_acceptance(
    editor: &LushtextEditorPage,
    restore: SaveViewInteractivity,
    callback: SaveCallback,
) {
    restore_view_after_save(editor, restore);
    editor.buffer().set_modified(true);
    editor.complete_local_history_after_save_failure();
    editor.refresh_accessibility_metadata();
    callback(Err(EditorSaveError::SnapshotCancelled));
}

fn finish_accepted_save(
    editor: &LushtextEditorPage,
    mut facts: SaveWriteFacts,
    clean_text: Option<crate::ui::plain_disposal::DisposalOwned<String>>,
    restore: SaveViewInteractivity,
    cursor_offset: Option<i32>,
    callback: SaveCallback,
) {
    restore_view_after_save(editor, restore);
    let buffer = editor.buffer();
    if let Some(cursor_offset) = cursor_offset {
        let mut iter = buffer.start_iter();
        iter.forward_chars(cursor_offset.min(buffer.end_iter().offset()));
        buffer.place_cursor(&iter);
    }
    buffer.set_modified(false);
    // The byte tiers follow the saved bytes as before; the presentation
    // features only join, so a save never turns a gated feature back on.
    editor.join_saved_document_scale(lushtext_model::values::Bytes::from_bytes(facts.size));
    editor
        .imp()
        .backing
        .borrow_mut()
        .record_save_success(facts.canonical_path.take(), facts.size);
    if facts.byte_exact_copy {
        // The saved file holds the loaded bytes: every decode fact about them
        // (encoding, BOM, an inexact decode, the health findings) still holds.
        finish_accepted_save_facts(editor, facts, clean_text, callback);
        return;
    }
    let mut state = editor.document_encoding_state();
    state.opened_encoding = state.save_encoding;
    state.detected_line_ending =
        lushtext_model::document::encoding::DetectedLineEnding::Uniform(state.save_line_ending);
    state.decode_confidence = lushtext_model::document::encoding::DecodeConfidence::Exact;
    editor.set_document_encoding_state(state);
    let has_bom = state.save_encoding.writes_bom();
    editor.set_has_bom(has_bom);
    editor.imp().document_metadata.set_decode_inexact(false);
    let mut findings: Vec<FileHealthFinding> = editor
        .file_health()
        .into_iter()
        .filter(|finding| {
            !matches!(
                finding.kind,
                FileHealthFindingKind::LowConfidenceDecode
                    | FileHealthFindingKind::MixedLineEndings
                    | FileHealthFindingKind::Utf8Bom
            )
        })
        .collect();
    if has_bom && state.save_encoding == DocumentEncoding::Utf8Bom {
        findings.insert(
            0,
            FileHealthFinding {
                kind: FileHealthFindingKind::Utf8Bom,
                severity: FileHealthSeverity::Info,
                title: "UTF-8 BOM detected".to_string(),
                body: "This document will be saved with a UTF-8 byte-order mark.".to_string(),
            },
        );
    }
    editor.set_file_health(findings);
    finish_accepted_save_facts(editor, facts, clean_text, callback);
}

/// The accepted save's terminal facts, shared by an encoded save and a
/// byte-exact copy.
fn finish_accepted_save_facts(
    editor: &LushtextEditorPage,
    facts: SaveWriteFacts,
    clean_text: Option<crate::ui::plain_disposal::DisposalOwned<String>>,
    callback: SaveCallback,
) {
    editor.notify_memory_policy_changed();
    editor.imp().monitor.last_known_mtime.set(facts.mtime);
    editor.clear_modified_line_marks();
    editor.refresh_minimap();
    editor.complete_local_history_after_save_success(clean_text);
    editor.refresh_accessibility_metadata();
    evidence::record_write_classification(editor, SaveWriteClassification::Accepted);
    // Close-save progression may synchronously queue the next editor. The
    // consumed payload must leave shared accounting before that callback
    // can trigger another admission pass.
    drop(facts.permit);
    callback(Ok(()));
}

/// Whether this editor's save capture is yielding through the main loop.
pub(super) fn capture_in_flight(editor: &LushtextEditorPage) -> bool {
    editor.imp().save.has_snapshot()
}

/// Which capture mode this editor's buffer would take right now.
///
/// The threshold belongs to the cross-cutting buffer-snapshot workflow; this
/// only names its current answer for the save workflow's observers. While a save
/// is in flight the view is read-only, so the classification cannot drift from
/// the mode the in-flight capture actually took.
///
/// Reading evidence must not require the workflow to be in a particular stage,
/// and a disposed page is a legitimate observation point — a teardown test
/// asks precisely whether the save released its permit. GTK4 clears template
/// children in `dispose()`, before Rust's `Drop`, so the source view is read
/// through `try_get()` here rather than the panicking accessor. A page with no
/// buffer left has nothing to capture, which is `Direct`.
pub(super) fn capture_mode(editor: &LushtextEditorPage) -> SaveCaptureMode {
    let Some(buffer) = editor.live_document_buffer() else {
        return SaveCaptureMode::Direct;
    };
    save_capture_mode(buffer_snapshot::buffer_requires_chunked_snapshot(&buffer))
}

#[cfg(feature = "test-utils")]
impl LushtextEditorPage {
    /// Pause the next chunked save snapshot after its first captured slice.
    ///
    /// Preserved actuation seam: the pause point is inside a main-loop slice
    /// that no user gesture can land on deterministically.
    pub fn pause_next_save_snapshot_for_test(&self) {
        self.imp().save.update_meta(|m| {
            m.snapshot_test_mutation = Some(buffer_snapshot::BufferSnapshotTestMutation {
                trigger: buffer_snapshot::BufferSnapshotTestTrigger::AfterSlice(1),
                edit: buffer_snapshot::BufferSnapshotTestEdit::Pause,
            });
        });
    }

    /// Resume a save snapshot paused by [`Self::pause_next_save_snapshot_for_test`].
    ///
    /// Preserved actuation seam, paired with the pause above.
    pub fn resume_save_snapshot_for_test(&self) {
        self.imp().save.resume_snapshot();
    }
}
