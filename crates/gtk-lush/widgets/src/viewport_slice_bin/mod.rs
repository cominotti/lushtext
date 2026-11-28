// SPDX-License-Identifier: MIT OR Apache-2.0

//! Single-child container that virtualizes a scrollable child inside an outer
//! scroller.

mod imp;

use gtk4::glib;
use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;

glib::wrapper! {
    /// A single-child widget that hosts a `GtkScrollable` inside an outer
    /// `GtkScrolledWindow` without giving up virtualization.
    ///
    /// The bin reports its child's full natural height so the outer scroller's
    /// range stays exact, but allocates the child only the band of content that
    /// intersects the outer viewport (see [`crate::viewport_slice`]) and owns
    /// the child's vertical adjustment so the child realizes only that band.
    /// This matters for `GtkListView`, which caps the row widgets it creates for
    /// one visible range at `GTK_LIST_VIEW_MAX_LIST_ITEMS` (200 plus two extra):
    /// handed its whole content as viewport, a list view renders blank space
    /// after roughly the two-hundredth row.
    ///
    /// Scrolling the outer scroller re-slices the child. When the child moves
    /// its own adjustment (keyboard focus, `scroll_to`), the bin translates that
    /// into an outer scroll so the requested row enters the real viewport.
    ///
    /// The outer scroller is discovered as the nearest `GtkScrolledWindow`
    /// ancestor when the bin is rooted, or set explicitly through the
    /// `outer-scrolled-window` property. Without one the child is allocated its
    /// whole height, which is the plain non-virtualized behaviour.
    ///
    /// The `glib::wrapper!` block connects the public Rust type to the private
    /// `imp::ViewportSliceBin` subclass so GTK Builder templates can
    /// instantiate the registered `GtkLushViewportSliceBin` type.
    pub struct ViewportSliceBin(ObjectSubclass<imp::ViewportSliceBin>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl ViewportSliceBin {
    /// Create an empty bin.
    #[must_use]
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    /// Create a bin with an initial scrollable child.
    #[must_use]
    pub fn with_child<W>(child: &W) -> Self
    where
        W: IsA<gtk4::Widget>,
    {
        glib::Object::builder().property("child", child).build()
    }

    /// Set or clear the contained child.
    ///
    /// A child implementing `GtkScrollable` receives the bin's own vertical and
    /// horizontal adjustments.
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

    /// Return the extra content allocated above and below the viewport.
    #[must_use]
    pub fn overscan(&self) -> f64 {
        self.imp().overscan.get()
    }

    /// Set the extra content allocated above and below the viewport.
    ///
    /// Zero (the default) keeps the child's viewport identical to the visible
    /// one so `GtkListView::scroll_to` and keyboard focus decide visibility
    /// correctly. Positive values reduce row churn while scrolling at the cost
    /// of that precision.
    pub fn set_overscan(&self, overscan: f64) {
        if !overscan.is_finite() {
            return;
        }
        let clamped = overscan.max(0.0);
        if (self.overscan() - clamped).abs() > f64::EPSILON {
            self.set_property("overscan", clamped);
        }
    }

    /// How many times this bin has allocated its child.
    ///
    /// A layout diagnostic: a bin at rest stops allocating, so a count that
    /// grows across idle frames is a layout loop between the bin, its child,
    /// and the outer scroller.
    #[must_use]
    pub fn allocation_count(&self) -> u64 {
        self.imp().allocation_count.get()
    }

    /// How many times this bin wrote its published offset back over a value
    /// the child had settled on after re-deriving it from its scroll anchor.
    ///
    /// A layout diagnostic: once the child is handed geometry in its own
    /// content box this stays flat at rest; a count that grows means the child
    /// still disagrees with what it is given.
    #[must_use]
    pub fn correction_count(&self) -> u64 {
        self.imp().correction_count.get()
    }

    /// Whether a scroll request the child made has yet to reach the outer
    /// scroller.
    ///
    /// True from the allocation in which the bin reads a child-originated
    /// request (a `scroll_to`, keyboard focus scrolling) until the bin has
    /// re-sliced from the outer value the request moved it to: through the
    /// idle that moves the outer adjustment **and** the bin's next allocation,
    /// because between the two the outer holds its new value while the rows
    /// are still drawn where the old band put them. Also true while the bin
    /// holds back a divergence it has not yet told apart from a settle (it is
    /// handed back and classified on the next allocation). False at rest.
    ///
    /// Evidence, like [`Self::allocation_count`] and
    /// [`Self::correction_count`]: it reads three cells and never allocates,
    /// queues a layout, or touches an adjustment. A caller waiting for a
    /// `scroll_to` to land waits on this rather than on elapsed frames or on
    /// the outer value holding still, which it does in the gap before the idle.
    /// Once it is false the band and the child's allocation describe the
    /// current outer value; the frame that draws them is the next one.
    #[must_use]
    pub fn outer_request_pending(&self) -> bool {
        self.imp().outer_request_pending()
    }

    /// Return the outer scroller the bin currently slices against.
    #[must_use]
    pub fn outer_scrolled_window(&self) -> Option<gtk4::ScrolledWindow> {
        self.imp().outer_scrolled_window()
    }

    /// Override ancestor discovery with an explicit outer scroller.
    pub fn set_outer_scrolled_window(&self, scroller: Option<&gtk4::ScrolledWindow>) {
        self.set_property("outer-scrolled-window", scroller);
    }
}

impl Default for ViewportSliceBin {
    fn default() -> Self {
        Self::new()
    }
}
