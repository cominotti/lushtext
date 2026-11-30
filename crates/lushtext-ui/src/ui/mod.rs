// SPDX-License-Identifier: GPL-3.0-or-later

//! GTK4/Libadwaita UI adapters.
//!
//! Each widget follows the two-module GObject pattern: `mod.rs` (public wrapper
//! type + API) and `imp.rs` (private struct + trait implementations).
//! `automation` is the read-only D-Bus projection over mounted UI state rather
//! than a visible widget.

pub mod accessibility;
pub mod at_listeners;
pub mod automation;
pub(crate) mod buffer_snapshot;
pub mod command_palette;
pub(crate) mod construction_spans;
pub mod editor_page;
pub mod entry_paste_cap;
pub mod folded_text;
pub mod font_zoom;
pub mod info_bar;
pub mod input_quiet;
pub mod language_catalog;
pub(crate) mod list_growth;
pub(crate) mod list_retirement;
pub mod markdown_preview;
pub mod open_popover;
#[cfg(feature = "test-utils")]
pub mod plain_disposal;
#[cfg(not(feature = "test-utils"))]
pub(crate) mod plain_disposal;
pub mod preferences;
pub mod properties_panel;
pub mod protected_fold;
pub mod responsiveness_probe;
pub mod row_text;
pub mod search_bar;
pub mod search_panel;
pub mod settings_writes;
pub mod sidebar;
pub(crate) mod signal_connect;
pub mod status_bar;
pub mod theme;
pub mod window;
pub(crate) mod workspace_visibility;

/// Derive an opaque process-local key identifying a GTK widget or GLib object.
#[must_use]
pub(crate) fn widget_ptr_key(
    object: &impl gtk4::glib::object::ObjectType,
) -> lushtext_model::values::WidgetPtrKey {
    lushtext_model::values::WidgetPtrKey::new(
        gtk4::glib::object::ObjectType::as_ptr(object) as usize
    )
}

/// Derive an opaque process-local key identifying a `gio::ListStore`.
#[must_use]
pub(crate) fn store_key(store: &gtk4::gio::ListStore) -> lushtext_model::values::StoreKey {
    lushtext_model::values::StoreKey::new(gtk4::glib::object::ObjectType::as_ptr(store) as usize)
}

/// RAII guard that runs an exit cleanup when dropped, ensuring boolean
/// reentrancy flags always reset across early returns.
pub(crate) struct ReentrancyGuard<'a, F: FnOnce() + 'a> {
    exit: Option<F>,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a, F: FnOnce() + 'a> ReentrancyGuard<'a, F> {
    pub(crate) fn enter(enter: impl FnOnce(), exit: F) -> Self {
        enter();
        Self {
            exit: Some(exit),
            _marker: std::marker::PhantomData,
        }
    }
}

impl<'a, F: FnOnce() + 'a> Drop for ReentrancyGuard<'a, F> {
    fn drop(&mut self) {
        if let Some(exit) = self.exit.take() {
            exit();
        }
    }
}
