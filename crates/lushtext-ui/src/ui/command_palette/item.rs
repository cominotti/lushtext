// SPDX-License-Identifier: GPL-3.0-or-later

//! GObject adapter for palette search results.
//!
//! Wraps palette row data into a GObject suitable for `gio::ListStore`.
//! Contains no domain logic — pure data carrier for the GTK adapter.
//!
//! # Role
//!
//! This module carries **no role**. It is a **called presentation surface** of
//! `WFR-COMMAND-PALETTE` — it projects the workflow onto widgets (the row model object the list factory binds) — so under
//! `gtk-adapter-module-boundaries` it is outside the five-name role taxonomy,
//! takes none of those names, and owns no `policy.rs` and no `evidence.rs`. Its
//! behavior obligations are unchanged. Named in that workflow's matrix row.

use crate::ui::signal_connect;
use glib::subclass::prelude::*;
use gtk4::glib;
use lushtext_model::workspace::palette::{CommandDef, PaletteCategory, PaletteNoteTarget};
use lushtext_services::palette::IndexedFile;
use std::cell::RefCell;
use std::path::PathBuf;

/// Variant-specific payload carried by one [`PaletteItem`] row.
#[derive(Debug, Default)]
pub(super) enum PaletteItemPayload {
    #[default]
    Header,
    File {
        file_path: PathBuf,
    },
    Command {
        action_id: String,
    },
    Note {
        target: PaletteNoteTarget,
    },
    More {
        hidden: usize,
        category_label: String,
    },
}

/// Consolidated interior-mutable state of one [`PaletteItem`].
#[derive(Debug, Default)]
pub(super) struct PaletteItemData {
    pub(super) display_name: String,
    pub(super) subtitle: String,
    pub(super) category: Option<PaletteCategory>,
    pub(super) payload: PaletteItemPayload,
}

// The imp module owns private GObject storage; the public wrapper below is the
// ListStore-facing API.
mod imp {
    use super::{ObjectImpl, ObjectSubclass, PaletteItemData, RefCell, glib};

    // GObject methods take &self; RefCell provides interior mutability.
    #[derive(Default)]
    pub struct PaletteItem {
        /// Consolidated variant payload and display fields for this row.
        pub(super) data: RefCell<PaletteItemData>,
    }

    // ObjectSubclass registers this struct with GLib's runtime type system.
    #[glib::object_subclass]
    impl ObjectSubclass for PaletteItem {
        const NAME: &str = "LushtextPaletteItem";
        type Type = super::PaletteItem;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for PaletteItem {
        fn signals() -> &'static [glib::subclass::Signal] {
            use std::sync::OnceLock;
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![glib::subclass::Signal::builder("content-changed").build()])
        }
    }
}

// glib::wrapper! generates the public wrapper type. Since PaletteItem is a
// pure data GObject (not a widget), the @extends chain is empty.
glib::wrapper! {
    /// Public GObject row model used by GTK list stores for palette results.
    ///
    /// This is a data-only wrapper; domain search logic stays in `model::palette`.
    pub struct PaletteItem(ObjectSubclass<imp::PaletteItem>);
}

impl PaletteItem {
    /// Create a non-activatable group header row.
    #[must_use]
    pub fn new_header_raw(label: impl Into<String>) -> Self {
        let obj: Self = glib::Object::builder().build();
        obj.imp().data.replace(PaletteItemData {
            display_name: label.into(),
            subtitle: String::new(),
            category: None,
            payload: PaletteItemPayload::Header,
        });
        obj
    }

    /// Create a palette item for a file search result.
    #[must_use]
    pub fn new_file_raw(display_name: String, subtitle: String, file_path: PathBuf) -> Self {
        let obj: Self = glib::Object::builder().build();
        obj.imp().data.replace(PaletteItemData {
            display_name,
            subtitle,
            category: None,
            payload: PaletteItemPayload::File { file_path },
        });
        obj
    }

    /// Create a palette item for a command search result.
    pub fn new_command_raw(
        display_name: impl Into<String>,
        subtitle: impl Into<String>,
        action_id: impl Into<String>,
    ) -> Self {
        let obj: Self = glib::Object::builder().build();
        obj.imp().data.replace(PaletteItemData {
            display_name: display_name.into(),
            subtitle: subtitle.into(),
            category: None,
            payload: PaletteItemPayload::Command {
                action_id: action_id.into(),
            },
        });
        obj
    }

    /// Create a palette item for a note search result.
    pub fn new_note_raw(
        display_name: impl Into<String>,
        subtitle: impl Into<String>,
        target: PaletteNoteTarget,
    ) -> Self {
        let obj: Self = glib::Object::builder().build();
        obj.imp().data.replace(PaletteItemData {
            display_name: display_name.into(),
            subtitle: subtitle.into(),
            category: None,
            payload: PaletteItemPayload::Note { target },
        });
        obj
    }

    /// Create a group's "More" row: `hidden` matches of `category` are not
    /// shown, and activating it opens the category view.
    #[must_use]
    pub fn new_more(category: PaletteCategory, hidden: usize, category_label: &str) -> Self {
        let obj: Self = glib::Object::builder().build();
        obj.imp().data.replace(PaletteItemData {
            display_name: super::policy::more_row_text(hidden),
            subtitle: String::new(),
            category: Some(category),
            payload: PaletteItemPayload::More {
                hidden,
                category_label: category_label.to_string(),
            },
        });
        obj
    }

    /// Tag this row with its result group.
    pub(super) fn set_category(&self, category: Option<PaletteCategory>) {
        self.imp().data.borrow_mut().category = category;
    }

    /// Copy `other`'s content into this row and tell its bound widgets to
    /// project it again (`content-changed`): the category model retargets the
    /// rows GTK holds instead of replacing them (`drill-down-palette-categories`
    /// D2).
    pub(super) fn retarget_from(&self, other: &Self) {
        self.imp().data.replace(other.imp().data.take());
        signal_connect::emit_void(self, "content-changed", &[]);
    }

    /// Run `f` whenever the row is retargeted; the caller disconnects it.
    pub fn connect_content_changed(&self, f: impl Fn(&Self) + 'static) -> glib::SignalHandlerId {
        self.connect_content_changed_boxed(Box::new(f))
    }

    fn connect_content_changed_boxed(
        &self,
        f: Box<dyn Fn(&Self) + 'static>,
    ) -> glib::SignalHandlerId {
        signal_connect::connect_void(self, "content-changed", false, move |values| {
            if let Some(row) = values.first().and_then(|value| value.get::<Self>().ok()) {
                f(&row);
            }
        })
    }

    /// The result group this row belongs to, when known.
    #[must_use]
    pub fn category(&self) -> Option<PaletteCategory> {
        self.imp().data.borrow().category
    }

    /// For a "More" row: matches its group does not show.
    #[must_use]
    pub fn hidden_count(&self) -> usize {
        match self.imp().data.borrow().payload {
            PaletteItemPayload::More { hidden, .. } => hidden,
            _ => 0,
        }
    }

    /// For a "More" row: its group's visible label.
    #[must_use]
    pub fn category_label(&self) -> String {
        match &self.imp().data.borrow().payload {
            PaletteItemPayload::More { category_label, .. } => category_label.clone(),
            _ => String::new(),
        }
    }

    /// Return whether this row is a group's "More" row.
    #[must_use]
    pub fn is_more(&self) -> bool {
        matches!(
            self.imp().data.borrow().payload,
            PaletteItemPayload::More { .. }
        )
    }

    /// Create a palette item from an indexed file.
    #[must_use]
    pub fn from_indexed_file(file: IndexedFile<'_>) -> Self {
        Self::new_file_raw(
            file.name().to_string(),
            file.relative_display(),
            file.path(),
        )
    }

    /// Create a palette item from a command definition.
    #[must_use]
    pub fn from_command_def(cmd: &CommandDef) -> Self {
        Self::new_command_raw(cmd.label, cmd.display_subtitle(), cmd.id)
    }

    #[must_use]
    pub fn display_name(&self) -> String {
        self.imp().data.borrow().display_name.clone()
    }

    #[must_use]
    pub fn subtitle(&self) -> String {
        self.imp().data.borrow().subtitle.clone()
    }

    #[must_use]
    pub fn action_id(&self) -> String {
        match &self.imp().data.borrow().payload {
            PaletteItemPayload::Command { action_id } => action_id.clone(),
            _ => String::new(),
        }
    }

    #[must_use]
    pub fn file_path(&self) -> Option<PathBuf> {
        match &self.imp().data.borrow().payload {
            PaletteItemPayload::File { file_path } => Some(file_path.clone()),
            _ => None,
        }
    }

    #[must_use]
    pub fn note_target(&self) -> Option<PaletteNoteTarget> {
        match &self.imp().data.borrow().payload {
            PaletteItemPayload::Note { target } => Some(target.clone()),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_file(&self) -> bool {
        matches!(
            self.imp().data.borrow().payload,
            PaletteItemPayload::File { .. }
        )
    }

    #[must_use]
    pub fn is_command(&self) -> bool {
        matches!(
            self.imp().data.borrow().payload,
            PaletteItemPayload::Command { .. }
        )
    }

    #[must_use]
    pub fn is_note(&self) -> bool {
        matches!(
            self.imp().data.borrow().payload,
            PaletteItemPayload::Note { .. }
        )
    }

    /// Return whether this row is a presentation-only source header.
    #[must_use]
    pub fn is_header(&self) -> bool {
        matches!(self.imp().data.borrow().payload, PaletteItemPayload::Header)
    }

    /// Return whether this row can be activated: a file, command or note, or
    /// a "More" row (which the palette handles itself).
    #[must_use]
    pub fn is_activatable(&self) -> bool {
        self.is_file() || self.is_command() || self.is_note() || self.is_more()
    }

    /// Return whether this row is a result (activatable and not a "More" row).
    #[must_use]
    pub fn is_result(&self) -> bool {
        self.is_file() || self.is_command() || self.is_note()
    }
}
