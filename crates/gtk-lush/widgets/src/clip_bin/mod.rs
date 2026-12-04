// SPDX-License-Identifier: MIT OR Apache-2.0

//! Single-child clipping widget.

mod imp;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;

glib::wrapper! {
    /// A single-child widget with zero minimum size and clipped snapshots.
    ///
    /// `ClipBin` lets flexible content yield all available space to persistent
    /// chrome such as status bars. It reports a zero minimum size, delegates
    /// natural size to its child, suppresses baseline reporting to keep that
    /// zero-minimum contract internally consistent, allocates the child into
    /// the actual allocation, and clips child snapshots to that allocation.
    ///
    /// The `glib::wrapper!` block connects the public Rust type to the private
    /// `imp::ClipBin` subclass so GTK Builder templates can instantiate the
    /// registered `GtkLushClipBin` type.
    pub struct ClipBin(ObjectSubclass<imp::ClipBin>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl ClipBin {
    /// Create an empty `ClipBin`.
    #[must_use]
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    /// Create a `ClipBin` with an initial child.
    #[must_use]
    pub fn with_child<W>(child: &W) -> Self
    where
        W: IsA<gtk4::Widget>,
    {
        glib::Object::builder().property("child", child).build()
    }

    /// Set or clear the contained child.
    pub fn set_child<W>(&self, child: Option<&W>)
    where
        W: IsA<gtk4::Widget>,
    {
        self.imp().set_child(child.map(std::convert::AsRef::as_ref));
    }

    /// Return the current child.
    #[must_use]
    pub fn child(&self) -> Option<gtk4::Widget> {
        self.imp().child.borrow().clone()
    }

    /// Return the horizontal maximum width ceiling (`-1` when uncapped).
    #[must_use]
    pub fn max_width(&self) -> i32 {
        self.imp().max_width.get()
    }

    /// Set the horizontal maximum width ceiling (`-1` or any negative value clears it).
    pub fn set_max_width(&self, max_width: i32) {
        self.imp().set_max_width(max_width);
    }
}

impl Default for ClipBin {
    fn default() -> Self {
        Self::new()
    }
}
