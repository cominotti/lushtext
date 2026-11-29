// SPDX-License-Identifier: GPL-3.0-or-later

//! Deferred cursor and scroll restoration for one editor tab.
//!
//! **Five workflows own this group**, which is what makes it cross-cutting
//! editor-page state rather than any one workflow's:
//!
//! | Workflow | Row | Uses |
//! | --- | --- | --- |
//! | session restore | `WFR-SESSION-RESTORE` | `set_restore_position` from the restored tab record, `cursor_position` / `visible_top_line` when persisting |
//! | editor find | `WFR-EDITOR-FIND` | `set_restore_position` before reloading a file to a match |
//! | notes and bookmarks | `WFR-NOTES-BOOKMARKS` | `cursor_position` when anchoring a record |
//! | document load | `WFR-DOCUMENT-LOAD` | `apply_restore_position`, called once from its publish stage |
//! | the window's tab handling | `WFR-TAB-STRIP` | reads the live position for status and titles |
//!
//! Cross-cutting eligibility counts **owning workflows**, not consuming files,
//! so this group stays in a shared `ui/editor_page/` location and each workflow
//! reaches it through a named operation. Slot 3a recorded the same conclusion
//! and left it in place; slot 3b moved it here only because the file it used to
//! share, `load_save.rs`, no longer exists.

use std::cell::Cell;

use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;

use lushtext_model::values::LineIndex;

use super::LushtextEditorPage;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum PendingScrollRestore {
    #[default]
    None,
    Target {
        cursor_line: LineIndex,
        cursor_col: u32,
        scroll_line: LineIndex,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum ProtectedCursorPosition {
    #[default]
    Unplaced,
    Placed(LineIndex, u32),
}

/// Deferred cursor and scroll restoration applied after async file load.
#[derive(Default)]
pub struct RestoreState {
    pending: Cell<PendingScrollRestore>,
    protected_cursor: Cell<ProtectedCursorPosition>,
}

impl LushtextEditorPage {
    /// Store a cursor and scroll position to apply after the next async load.
    pub fn set_restore_position(
        &self,
        cursor_line: LineIndex,
        cursor_col: u32,
        scroll_line: LineIndex,
    ) {
        self.imp()
            .restore
            .pending
            .set(PendingScrollRestore::Target {
                cursor_line,
                cursor_col,
                scroll_line,
            });
    }

    /// Reload `path` into this editor keeping the caret's line and column and
    /// the scroll position (Reload, Replace All's reload, Discard Changes), so
    /// the document reappears where the user was, and text typed during the
    /// reload is inserted there rather than at the start of the document.
    pub fn reload_preserving_position(&self, path: &std::path::Path) {
        let (line, column) = self.cursor_position();
        let scroll_line = self.visible_top_line();
        self.set_restore_position(LineIndex::from(line), column, LineIndex::from(scroll_line));
        self.load_file_async(path);
    }

    /// Read the current cursor position as (line, column).
    #[must_use]
    #[expect(
        clippy::cast_sign_loss,
        reason = "GtkTextIter line and line_offset values are non-negative i32 coordinates"
    )]
    pub fn cursor_position(&self) -> (u32, u32) {
        if self.is_protected_view()
            && let ProtectedCursorPosition::Placed(line, col) =
                self.imp().restore.protected_cursor.get()
        {
            return (line.get(), col);
        }
        let buffer = self.buffer();
        let iter = buffer.iter_at_mark(&buffer.get_insert());
        (iter.line() as u32, iter.line_offset() as u32)
    }

    /// Read the line number at the top of the visible scroll area.
    #[must_use]
    #[expect(
        clippy::cast_sign_loss,
        clippy::cast_possible_truncation,
        reason = "Cursor offsets and scroll positions are derived from non-negative GTK coordinates and persisted as u32 session data"
    )]
    pub fn visible_top_line(&self) -> u32 {
        // A hidden tab's view shows a placeholder: its top line is the one it
        // kept, read without laying anything out (`view_attachment`).
        if let Some(line) = self.detached_top_line() {
            return line;
        }
        let view = self.source_view();
        let Some(vadj) = view.vadjustment() else {
            return 0;
        };
        let (iter, _line_top) = view.line_at_y(vadj.value() as i32);
        iter.line() as u32
    }

    /// Apply stored cursor/scroll position after a file load, then clear it.
    ///
    /// Called once, from the document-load workflow's publish stage. Taking the
    /// stored values is what makes the restoration one-shot: a later load with
    /// no stored position must not resurrect an old one.
    pub(crate) fn apply_restore_position(&self) {
        let PendingScrollRestore::Target {
            cursor_line,
            cursor_col,
            scroll_line,
        } = self
            .imp()
            .restore
            .pending
            .replace(PendingScrollRestore::None)
        else {
            self.imp()
                .restore
                .protected_cursor
                .set(ProtectedCursorPosition::Unplaced);
            return;
        };

        let buffer = self.buffer();

        // Protected View places no caret: it keeps the requested cursor for
        // later session saves and scrolls the navigation mark, never
        // positioning an iterator inside a hidden tail (ledger A66).
        if self.is_protected_view() {
            self.imp()
                .restore
                .protected_cursor
                .set(ProtectedCursorPosition::Placed(cursor_line, cursor_col));
            self.scroll_protected_navigation_to_top(u64::from(scroll_line.get()));
            return;
        }
        self.imp()
            .restore
            .protected_cursor
            .set(ProtectedCursorPosition::Unplaced);

        if let Some(mut iter) =
            buffer.iter_at_line(i32::try_from(cursor_line.get()).unwrap_or(i32::MAX))
        {
            iter.forward_chars(i32::try_from(cursor_col).unwrap_or(i32::MAX));
            buffer.place_cursor(&iter);
        }

        if let Some(iter) =
            buffer.iter_at_line(i32::try_from(scroll_line.get()).unwrap_or(i32::MAX))
        {
            self.scroll_to_document_iter(&iter, 0.0, true, 0.0, 0.0);
        }
    }
}
