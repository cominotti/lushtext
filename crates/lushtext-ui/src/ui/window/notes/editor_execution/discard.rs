// SPDX-License-Identifier: GPL-3.0-or-later

//! Dirty-prose discard confirmation and target metadata for note editors (`M-11`).

use std::rc::Rc;

use gtk_lush_tasks::spawn_blocking_then;
use gtk4::gio;
use gtk4::prelude::*;
use libadwaita::prelude::{AlertDialogExt, AlertDialogExtManual};

use super::super::LushtextWindow;
use super::super::install_execution::NoteBody;
use super::{NoteWriteError, RESPONSE_DISCARD, RESPONSE_KEEP_EDITING};
use crate::ui::buffer_snapshot;
use crate::ui::markdown_preview::MarkdownPreviewRenderContext;
use lushtext_model::persistence::note::{
    NoteDiscardDecision, NoteEditorPresentation, RichNoteBody,
};
use lushtext_model::values::{SharedPath, SharedPaths, SharedStr};
use lushtext_services::notes::{document_note_service, folder_note_service};
use lushtext_services::persistence::json_store;

#[derive(Clone)]
pub(super) enum NoteDialogTarget {
    Document {
        path: SharedPath,
        workspace_folders: SharedPaths,
        existing_note: Option<RichNoteBody>,
    },
    Folder {
        workspace_name: SharedStr,
        folder: SharedPath,
        existing_note: Option<RichNoteBody>,
    },
}

impl NoteDialogTarget {
    pub(super) fn heading(&self) -> &'static str {
        match self {
            Self::Document { .. } => "Document Note",
            Self::Folder { .. } => "Folder Note",
        }
    }

    pub(super) fn subtitle(&self) -> &'static str {
        match self {
            Self::Document { .. } => {
                "Keep a richer note for this file without changing its source bytes."
            }
            Self::Folder { .. } => "Keep one project-scoped note for this workspace folder.",
        }
    }

    pub(super) fn kind_label(&self) -> &'static str {
        match self {
            Self::Document { .. } => "Document note",
            Self::Folder { .. } => "Folder note",
        }
    }

    pub(super) fn existing_note(&self) -> Option<&RichNoteBody> {
        match self {
            Self::Document { existing_note, .. } | Self::Folder { existing_note, .. } => {
                existing_note.as_ref()
            }
        }
    }

    pub(super) fn append_context_labels(&self, content: &gtk4::Box) {
        match self {
            Self::Document { path, .. } => {
                let path_label = gtk4::Label::new(Some(&path.display().to_string()));
                path_label.set_halign(gtk4::Align::Start);
                path_label.set_xalign(0.0);
                path_label.set_wrap(true);
                path_label.add_css_class("dim-label");
                content.append(&path_label);
            }
            Self::Folder {
                workspace_name,
                folder,
                ..
            } => {
                let title_label = gtk4::Label::new(Some(workspace_name));
                title_label.set_halign(gtk4::Align::Start);
                title_label.set_xalign(0.0);
                title_label.add_css_class("heading");
                content.append(&title_label);

                let folder_label = gtk4::Label::new(Some(&folder.display().to_string()));
                folder_label.set_halign(gtk4::Align::Start);
                folder_label.set_xalign(0.0);
                folder_label.set_wrap(true);
                folder_label.add_css_class("dim-label");
                content.append(&folder_label);
            }
        }
    }

    pub(super) fn render_context(&self) -> MarkdownPreviewRenderContext {
        match self {
            Self::Document {
                path,
                workspace_folders,
                ..
            } => MarkdownPreviewRenderContext::new(
                Some(path.to_path_buf()),
                workspace_folders
                    .iter()
                    .map(SharedPath::to_path_buf)
                    .collect(),
            ),
            Self::Folder { folder, .. } => {
                MarkdownPreviewRenderContext::new(None, vec![folder.to_path_buf()])
            }
        }
    }

    pub(super) fn delete_on_worker(&self) -> Result<(), NoteWriteError> {
        let data_dir = json_store::data_dir();
        match self {
            Self::Document { path, .. } => {
                document_note_service::delete_for_path(&data_dir, path).map_err(Into::into)
            }
            Self::Folder { folder, .. } => {
                folder_note_service::delete_for_folder(&data_dir, folder).map_err(Into::into)
            }
        }
    }

    pub(super) fn save_on_worker(&self, note: &RichNoteBody) -> Result<(), NoteWriteError> {
        let data_dir = json_store::data_dir();
        match self {
            Self::Document { path, .. } => {
                document_note_service::save_for_path(&data_dir, path, note)
                    .map(|_| ())
                    .map_err(Into::into)
            }
            Self::Folder { folder, .. } => {
                folder_note_service::save_for_folder(&data_dir, folder, note)
                    .map(|_| ())
                    .map_err(Into::into)
            }
        }
    }
}

impl LushtextWindow {
    /// Guard note-editor cancellation/Escape against discarding unsaved prose (`M-11`).
    pub(super) fn handle_note_editor_cancel(
        &self,
        note_body: &Rc<NoteBody>,
        presentation: NoteEditorPresentation,
        recovered_text: Option<String>,
        target: NoteDialogTarget,
    ) {
        if note_body.is_installing() {
            if let Some(text) = recovered_text
                && presentation.discard_decision(&text) == NoteDiscardDecision::PromptConfirm
            {
                self.present_note_discard_confirm_dialog(text, target);
            }
            return;
        }

        let window_weak = self.downgrade();
        let snapshot = note_body.snapshot_text(move |outcome| {
            let Some(window_for_cancel) = window_weak.upgrade() else {
                return;
            };
            window_for_cancel.prune_note_save_snapshots();
            let buffer_snapshot::BufferSnapshotOutcome::Captured(note_text) = outcome else {
                return;
            };
            let window_for_decision = window_for_cancel.downgrade();
            spawn_blocking_then(
                (),
                move || {
                    let text = note_text.into_string_on_worker();
                    match presentation.discard_decision(&text) {
                        NoteDiscardDecision::CloseCleanly => {
                            drop(text);
                            None
                        }
                        NoteDiscardDecision::PromptConfirm => Some(text),
                    }
                },
                move |(), unsaved_text| {
                    let Some(unsaved_text) = unsaved_text else {
                        return;
                    };
                    if let Some(window) = window_for_decision.upgrade() {
                        window.present_note_discard_confirm_dialog(unsaved_text, target);
                    }
                },
            );
        });
        self.track_note_save_snapshot(snapshot);
    }

    /// Ask whether to discard unsaved note prose, preserving it if the user keeps editing.
    fn present_note_discard_confirm_dialog(&self, unsaved_text: String, target: NoteDialogTarget) {
        let confirm = libadwaita::AlertDialog::new(
            Some("Discard Unsaved Note Changes?"),
            Some("Closing now will lose the unsaved changes you typed in this note."),
        );
        confirm.add_response(RESPONSE_KEEP_EDITING, "Keep Editing");
        confirm.add_response(RESPONSE_DISCARD, "Discard");
        confirm.set_response_appearance(
            RESPONSE_DISCARD,
            libadwaita::ResponseAppearance::Destructive,
        );
        confirm.set_default_response(Some(RESPONSE_KEEP_EDITING));
        confirm.set_close_response(RESPONSE_KEEP_EDITING);

        let window = self.clone();
        confirm.choose(Some(self), gio::Cancellable::NONE, move |response| {
            if response == RESPONSE_KEEP_EDITING {
                window.present_note_editor_dialog(target, Some(unsaved_text.as_str()));
            }
        });
    }
}
