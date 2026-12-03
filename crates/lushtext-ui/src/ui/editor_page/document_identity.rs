// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared document identity and metadata for one editor tab.
//!
//! **This is not one workflow's state**, which is why it lives here rather than
//! inside a workflow's role home. The display path, the canonical path, the
//! size classification, and the language projection derived from the path are
//! written or read by the document-load workflow ([`super::load`]), the
//! document-save workflow ([`super::save`]), the rename flow in
//! `ui/window/documents.rs`, the minimap, the encoding controls, accessibility
//! metadata, and local history. Cross-cutting eligibility counts owning
//! workflows, and this group has several, so it stays in a shared
//! `ui/editor_page/` location and each workflow reaches it through these named
//! operations.
//!
//! It arrived here when slot 3b dissolved `load_save.rs`; before that it sat
//! inside the file that also held both document workflows.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use gtk4::subclass::prelude::ObjectSubclassIsExt;
use lushtext_model::document::encoding::{
    DocumentEncodingState, FileHealthFinding, InvisibleCharactersMode,
};
use lushtext_model::values::{
    AccessGeneration, DraftGeneration, LossyAnalysisGeneration, PolicyGeneration,
};
use sourceview5::prelude::*;

use super::{EditorLoadState, LushtextEditorPage};
use crate::ui::buffer_snapshot::BufferSnapshotHandle;

/// File-backing and load-status identity for one editor tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentBacking {
    Untitled {
        canonical_path: Option<PathBuf>,
        file_size: Option<u64>,
        load_state: EditorLoadState,
    },
    FileBacked {
        path: PathBuf,
        canonical_path: Option<PathBuf>,
        file_size: Option<u64>,
        load_state: EditorLoadState,
        latest_load_failed: bool,
    },
}

impl Default for DocumentBacking {
    fn default() -> Self {
        Self::Untitled {
            canonical_path: None,
            file_size: None,
            load_state: EditorLoadState::Untitled,
        }
    }
}

impl DocumentBacking {
    #[must_use]
    pub fn path(&self) -> Option<&PathBuf> {
        match self {
            Self::Untitled { .. } => None,
            Self::FileBacked { path, .. } => Some(path),
        }
    }

    #[must_use]
    pub fn canonical_path(&self) -> Option<&PathBuf> {
        match self {
            Self::Untitled { canonical_path, .. } | Self::FileBacked { canonical_path, .. } => {
                canonical_path.as_ref()
            }
        }
    }

    #[must_use]
    pub fn file_size(&self) -> Option<u64> {
        match self {
            Self::Untitled { file_size, .. } | Self::FileBacked { file_size, .. } => *file_size,
        }
    }

    #[must_use]
    pub const fn load_state(&self) -> EditorLoadState {
        match self {
            Self::Untitled { load_state, .. } | Self::FileBacked { load_state, .. } => *load_state,
        }
    }

    #[must_use]
    pub const fn latest_load_failed(&self) -> bool {
        match self {
            Self::Untitled { .. } => false,
            Self::FileBacked {
                latest_load_failed, ..
            } => *latest_load_failed,
        }
    }

    pub(crate) fn set_pending_load(&mut self, path: PathBuf) {
        *self = Self::FileBacked {
            path,
            canonical_path: None,
            file_size: None,
            load_state: EditorLoadState::Loading,
            latest_load_failed: false,
        };
    }

    pub(crate) fn set_loaded_identity(&mut self, path: PathBuf, canonical_path: Option<PathBuf>) {
        let prev_size = self.file_size();
        let prev_failed = self.latest_load_failed();
        *self = Self::FileBacked {
            path,
            canonical_path,
            file_size: prev_size,
            load_state: EditorLoadState::Loaded,
            latest_load_failed: prev_failed,
        };
    }

    pub(crate) fn record_load_success(&mut self, canonical: Option<PathBuf>, size: u64) {
        match self {
            Self::Untitled {
                canonical_path,
                file_size,
                load_state,
            } => {
                *canonical_path = canonical;
                *file_size = Some(size);
                *load_state = EditorLoadState::Loaded;
            }
            Self::FileBacked {
                canonical_path,
                file_size,
                load_state,
                latest_load_failed,
                ..
            } => {
                *canonical_path = canonical;
                *file_size = Some(size);
                *load_state = EditorLoadState::Loaded;
                *latest_load_failed = false;
            }
        }
    }

    pub(crate) fn record_save_success(&mut self, canonical: Option<PathBuf>, size: u64) {
        match self {
            Self::Untitled {
                canonical_path,
                file_size,
                load_state,
            } => {
                *canonical_path = canonical;
                *file_size = Some(size);
                *load_state = EditorLoadState::Loaded;
            }
            Self::FileBacked {
                canonical_path,
                file_size,
                load_state,
                latest_load_failed,
                ..
            } => {
                *canonical_path = canonical;
                *file_size = Some(size);
                *load_state = EditorLoadState::Loaded;
                *latest_load_failed = false;
            }
        }
    }

    pub(crate) fn mark_load_failed(&mut self, state: EditorLoadState) {
        if let Self::FileBacked {
            load_state,
            latest_load_failed,
            ..
        } = self
        {
            *load_state = state;
            *latest_load_failed = true;
        }
    }

    pub(crate) fn take_canonical_path(&mut self) -> Option<PathBuf> {
        match self {
            Self::Untitled { canonical_path, .. } | Self::FileBacked { canonical_path, .. } => {
                canonical_path.take()
            }
        }
    }

    #[cfg(feature = "test-utils")]
    pub(super) fn set_file_path_for_test(&mut self, new_path: PathBuf) {
        match self {
            Self::Untitled {
                canonical_path,
                file_size,
                load_state,
            } => {
                *self = Self::FileBacked {
                    path: new_path,
                    canonical_path: canonical_path.take(),
                    file_size: *file_size,
                    load_state: *load_state,
                    latest_load_failed: false,
                };
            }
            Self::FileBacked { path, .. } => *path = new_path,
        }
    }

    #[cfg(feature = "test-utils")]
    pub(super) fn set_file_size_for_test(&mut self, size: Option<u64>) {
        match self {
            Self::Untitled { file_size, .. } | Self::FileBacked { file_size, .. } => {
                *file_size = size;
            }
        }
    }
}

/// Consolidated scalar style and formatting overrides for one editor tab.
#[derive(Clone, Copy)]
pub struct EditorStyleState {
    pub document_surface_opacity: f64,
    pub formatting_overrides: lushtext_model::document::formatting_overrides::FormattingOverrides,
}

impl Default for EditorStyleState {
    fn default() -> Self {
        Self {
            document_surface_opacity: 1.0,
            formatting_overrides:
                lushtext_model::document::formatting_overrides::FormattingOverrides::default(),
        }
    }
}

/// Whether automatic crash recovery is paused after a snapshot exceeded policy.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum DraftRecoveryStatus {
    #[default]
    Normal,
    AutomaticLimited,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DraftFlags {
    pub draft_dirty: bool,
    pub dirty_generation: DraftGeneration,
    pub draft_restored: bool,
    pub(crate) recovery_status: DraftRecoveryStatus,
}

/// Draft-recovery state scoped to one editor tab.
#[derive(Default)]
pub struct DraftState {
    pub flags: Cell<DraftFlags>,
    pub draft_id: RefCell<Option<lushtext_model::values::DraftId>>,
}

impl DraftState {
    pub(crate) fn update_flags(&self, f: impl FnOnce(&mut DraftFlags)) {
        let mut flags = self.flags.get();
        f(&mut flags);
        self.flags.set(flags);
    }
}

/// One editor-scoped warning action routed through the shared inline alert buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingWarningAction {
    /// Open the line-ending chooser so mixed endings can be normalized.
    NormalizeLineEndings,
    /// Restore the buffer state that existed before a local-history restore.
    UndoLocalHistoryRestore,
    /// Open the local-history browser, where a stale draft's edits were kept.
    ShowLocalHistory,
    /// Open the Line Inspector (the Protected View alert).
    InspectLine,
    /// Run the Protected View entry undo (the Protected View alert).
    UndoProtectedEntry,
}

/// Whether the editor's current inline alert survives the next successful load.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InlineAlertLifetime {
    SupersededByLoad,
    #[default]
    OutlivesLoad,
}

/// Shared info-bar action and load-survival policy for one inline alert.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct InlineAlertRoute {
    pub(crate) warning_action: Option<PendingWarningAction>,
    pub(crate) lifetime: InlineAlertLifetime,
}

/// Whether decoded on-disk bytes round-trip under the active encoding and BOM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum DecodeRoundTrip {
    #[default]
    Exact,
    Inexact,
}

/// Scalar encoding, line-ending, alert, and lossy-save metadata for one tab.
#[derive(Clone, Copy, Default)]
pub struct DocumentMetadataFacts {
    pub encoding_state: DocumentEncodingState,
    pub has_bom: bool,
    pub(crate) decode_round_trips: DecodeRoundTrip,
    pub invisible_mode: InvisibleCharactersMode,
    pub(crate) alert: InlineAlertRoute,
    pub allow_lossy_save_once: bool,
    pub lossy_analysis_generation: LossyAnalysisGeneration,
}

/// Encoding, line-ending, health, and save-confirmation state for one tab.
#[derive(Default)]
pub struct DocumentMetadataState {
    pub facts: Cell<DocumentMetadataFacts>,
    pub file_health: RefCell<Vec<FileHealthFinding>>,
    /// Active large-buffer capture for the newest lossy-analysis request.
    pub lossy_analysis_snapshot: RefCell<Option<BufferSnapshotHandle>>,
}

impl DocumentMetadataState {
    pub(crate) fn update_facts(&self, f: impl FnOnce(&mut DocumentMetadataFacts)) {
        let mut facts = self.facts.get();
        f(&mut facts);
        self.facts.set(facts);
    }

    pub(crate) fn set_decode_inexact(&self, inexact: bool) {
        self.update_facts(|facts| {
            facts.decode_round_trips = if inexact {
                DecodeRoundTrip::Inexact
            } else {
                DecodeRoundTrip::Exact
            };
        });
    }

    pub(crate) fn decode_is_inexact(&self) -> bool {
        self.facts.get().decode_round_trips == DecodeRoundTrip::Inexact
    }

    pub(crate) fn update_alert(&self, f: impl FnOnce(&mut InlineAlertRoute)) {
        self.update_facts(|facts| f(&mut facts.alert));
    }
}

/// Window-wide memory-residency and eviction bookkeeping for one editor tab.
#[derive(Default)]
pub struct MemoryResidencyState {
    pub evicted: Cell<bool>,
    pub access_generation: Cell<AccessGeneration>,
    pub policy_generation: Cell<PolicyGeneration>,
    #[cfg(feature = "test-utils")]
    pub estimate_override: Cell<Option<u64>>,
}

impl LushtextEditorPage {
    /// Set the file path (used by Save As and rename) and refresh highlighting.
    pub fn set_file_path(&self, path: &Path) {
        self.set_file_path_with_canonical(path, None);
    }

    /// Set the display path and known canonical target as one coherent identity.
    pub(crate) fn set_file_path_with_canonical(
        &self,
        path: &Path,
        canonical_path: Option<PathBuf>,
    ) {
        self.advance_local_history_path_generation();
        self.imp()
            .backing
            .borrow_mut()
            .set_loaded_identity(path.to_path_buf(), canonical_path);
        self.republish_document_identity();
    }

    /// Set a provisional path before an async load result is available.
    ///
    /// The window calls this before the document-load workflow's first stage, so
    /// duplicate-tab detection and the tab title work while the read is still in
    /// flight. It lives here rather than in [`super::load`] because it is the
    /// same identity mutation as
    /// [`set_file_path_with_canonical`](Self::set_file_path_with_canonical) with
    /// a different outcome: no canonical target is known yet, the previous
    /// size and failure state no longer describe this path, and the tab reports
    /// `Loading` instead of `Loaded`. The canonical identity stays empty until
    /// the load workflow's publish stage adopts what the read actually resolved.
    pub(crate) fn set_file_path_for_pending_load(&self, path: &Path) {
        self.advance_local_history_path_generation();
        self.imp()
            .backing
            .borrow_mut()
            .set_pending_load(path.to_path_buf());
        self.republish_document_identity();
    }

    /// Re-derive the projections that follow any document-identity change.
    ///
    /// Shared by every operation above so a new one cannot forget a projection:
    /// language detection depends on the path, and the minimap, memory policy,
    /// and accessible metadata all describe the document the tab now claims to
    /// be. The content-republished listeners fire last, so the window's Markdown
    /// preview follows a language flip (Save As to `notes.md`, a rename to
    /// `.txt`); during `open_document` no listener is registered yet.
    fn republish_document_identity(&self) {
        self.stop_file_monitor();
        if self.load_state() != EditorLoadState::Loading && self.file_path().is_some() {
            self.start_file_monitor();
        }
        self.request_language_attach();
        self.schedule_minimap_refresh();
        self.notify_memory_policy_changed();
        self.refresh_accessibility_metadata();
        self.fire_content_republished();
    }

    /// The id of the document's language: the requested one while its
    /// attach stage is pending (`bound-post-open-settle`, review R2), the
    /// buffer's own, or, while the document scale holds syntax off (the gate
    /// clears the buffer language, ledger A44), the language its path names.
    ///
    /// The gate removes highlighting, not the document's kind: a 2 MiB
    /// `notes.md` is still Markdown, and the Markdown preview must still
    /// recognise it. A pending attach changes nothing for the kind either.
    #[must_use]
    pub fn document_language_id(&self) -> Option<gtk4::glib::GString> {
        if self.language_attach_pending()
            && let Some(id) = self.requested_language().id()
        {
            return Some(id.into());
        }
        if let Some(language) = self.buffer().language() {
            return Some(language.id());
        }
        if self.document_scale().syntax_enabled {
            return None;
        }
        let backing = self.imp().backing.borrow();
        let path = backing.path()?;
        crate::ui::language_catalog::manager()
            .guess_language(path.to_str(), None::<&str>)
            .map(|language| language.id())
    }
}
