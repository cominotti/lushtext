// SPDX-License-Identifier: GPL-3.0-or-later

//! GObject adapter for workspace search results.
//!
//! Wraps search result data into a GObject suitable for `gio::ListStore`.
//! Two kinds: "file" items (expandable group headers) and "match" items
//! (individual line matches shown as children). Contains no domain logic
//! — pure data carrier.
//!
//! # Role
//!
//! This module carries **no role**. It is a **called presentation surface** of
//! `WFR-SEARCH-REPLACE` — it projects the workflow onto widgets (the row model object the list factory binds) — so under
//! `gtk-adapter-module-boundaries` it is outside the five-name role taxonomy,
//! takes none of those names, and owns no `policy.rs` and no `evidence.rs`. Its
//! behavior obligations are unchanged. Named in that workflow's matrix row.

use glib::prelude::*;
use glib::subclass::prelude::*;
use gtk4::glib;
use std::cell::{Cell, RefCell};

use lushtext_model::values::{LineNumber, SharedStr};
use lushtext_model::workspace::content_search::SearchMatchId;

/// Variant-specific payload carried by one [`SearchResultItem`] row.
#[derive(Debug)]
enum SearchResultRowKind {
    File {
        display_path: String,
    },
    Match {
        line_number: LineNumber,
        line_content: String,
        match_start: u32,
        match_end: u32,
        match_id: SearchMatchId,
    },
}

/// Consolidated state owned by one [`SearchResultItem`] row.
#[derive(Debug)]
pub(super) struct SearchResultRowData {
    file_path: SharedStr,
    kind: SearchResultRowKind,
}

impl Default for SearchResultRowData {
    fn default() -> Self {
        Self {
            file_path: SharedStr::default(),
            kind: SearchResultRowKind::File {
                display_path: String::new(),
            },
        }
    }
}

mod imp {
    use super::{
        Cell, DerivedObjectProperties, ObjectExt, ObjectImpl, ObjectSubclass, RefCell,
        SearchResultRowData, glib,
    };

    // GTK list models hold row items as shared GObjects, so methods receive
    // &self. Cell handles Copy properties; RefCell holds the typed row payload.
    #[derive(glib::Properties, Default)]
    #[properties(wrapper_type = super::SearchResultItem)]
    pub struct SearchResultItem {
        /// Consolidated variant payload and shared file path for this row.
        pub(super) data: RefCell<SearchResultRowData>,
        /// Number of matches found in this file (file items only; updated as
        /// results stream in). Registered as a GObject property so
        /// `bind_property` in the factory keeps the badge label in sync.
        #[property(get, set)]
        pub match_count: Cell<u32>,
    }

    // ObjectSubclass registers this row type with GLib's runtime type system.
    #[glib::object_subclass]
    impl ObjectSubclass for SearchResultItem {
        const NAME: &str = "LushtextSearchResultItem";
        type Type = super::SearchResultItem;
        type ParentType = glib::Object;
    }

    #[glib::derived_properties]
    impl ObjectImpl for SearchResultItem {}
}

glib::wrapper! {
    /// Public GObject row model used by workspace search result lists.
    ///
    /// File rows and match rows share this data-only wrapper so `GtkTreeListModel`
    /// can build expandable result groups without pulling in search-domain logic.
    pub struct SearchResultItem(ObjectSubclass<imp::SearchResultItem>);
}

impl SearchResultItem {
    /// Create a file header item (expandable group).
    #[must_use]
    pub fn new_file(file_path: &str, display_path: &str, match_count: u32) -> Self {
        Self::new_file_shared(SharedStr::from(file_path), display_path, match_count)
    }

    /// Create a file header item over a path text its match items share.
    #[must_use]
    pub fn new_file_shared(file_path: SharedStr, display_path: &str, match_count: u32) -> Self {
        let obj: Self = glib::Object::builder().build();
        let inner = obj.imp();
        inner.data.replace(SearchResultRowData {
            file_path,
            kind: SearchResultRowKind::File {
                display_path: display_path.to_string(),
            },
        });
        inner.match_count.set(match_count);
        obj
    }

    /// Create a match item (child of a file group).
    ///
    /// `match_start`/`match_end` are clamped to the truncated display content;
    /// preview consumers resolve complete source data through `match_id`.
    #[must_use]
    pub fn new_match(
        file_path: &str,
        line_number: LineNumber,
        line_content: &str,
        match_start: u32,
        match_end: u32,
        match_id: SearchMatchId,
    ) -> Self {
        Self::new_match_shared(
            SharedStr::from(file_path),
            line_number,
            line_content,
            match_start,
            match_end,
            match_id,
        )
    }

    /// Create a match item sharing its file header's path text.
    #[must_use]
    pub fn new_match_shared(
        file_path: SharedStr,
        line_number: LineNumber,
        line_content: &str,
        match_start: u32,
        match_end: u32,
        match_id: SearchMatchId,
    ) -> Self {
        let obj: Self = glib::Object::builder().build();
        obj.imp().data.replace(SearchResultRowData {
            file_path,
            kind: SearchResultRowKind::Match {
                line_number,
                line_content: line_content.to_string(),
                match_start,
                match_end,
                match_id,
            },
        });
        obj
    }

    #[must_use]
    pub fn is_file_item(&self) -> bool {
        matches!(
            self.imp().data.borrow().kind,
            SearchResultRowKind::File { .. }
        )
    }

    #[must_use]
    pub fn is_match_item(&self) -> bool {
        matches!(
            self.imp().data.borrow().kind,
            SearchResultRowKind::Match { .. }
        )
    }

    /// The path text shared by a file's header and its match items.
    #[must_use]
    pub fn shared_file_path(&self) -> SharedStr {
        self.imp().data.borrow().file_path.clone()
    }

    #[must_use]
    pub fn file_path(&self) -> String {
        self.imp().data.borrow().file_path.to_string()
    }

    #[must_use]
    pub fn display_path(&self) -> String {
        match &self.imp().data.borrow().kind {
            SearchResultRowKind::File { display_path } => display_path.clone(),
            SearchResultRowKind::Match { .. } => String::new(),
        }
    }

    #[must_use]
    pub fn line_number(&self) -> u32 {
        match &self.imp().data.borrow().kind {
            SearchResultRowKind::Match { line_number, .. } => {
                u32::try_from(line_number.get()).unwrap_or(u32::MAX)
            }
            SearchResultRowKind::File { .. } => 0,
        }
    }

    #[must_use]
    pub fn line_content(&self) -> String {
        match &self.imp().data.borrow().kind {
            SearchResultRowKind::Match { line_content, .. } => line_content.clone(),
            SearchResultRowKind::File { .. } => String::new(),
        }
    }

    #[must_use]
    pub fn match_start(&self) -> u32 {
        match &self.imp().data.borrow().kind {
            SearchResultRowKind::Match { match_start, .. } => *match_start,
            SearchResultRowKind::File { .. } => 0,
        }
    }

    #[must_use]
    pub fn match_end(&self) -> u32 {
        match &self.imp().data.borrow().kind {
            SearchResultRowKind::Match { match_end, .. } => *match_end,
            SearchResultRowKind::File { .. } => 0,
        }
    }

    #[must_use]
    pub fn match_id(&self) -> SearchMatchId {
        match &self.imp().data.borrow().kind {
            SearchResultRowKind::Match { match_id, .. } => *match_id,
            SearchResultRowKind::File { .. } => SearchMatchId::from_index(0),
        }
    }
}
