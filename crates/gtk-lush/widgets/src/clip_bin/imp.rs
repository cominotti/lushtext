// SPDX-License-Identifier: MIT OR Apache-2.0

//! Private GObject implementation for [`super::ClipBin`].
//!
//! The public wrapper in `mod.rs` gives Rust callers a normal GTK widget type.
//! This implementation owns the GTK lifecycle details: one optional child,
//! explicit property notification, parent/unparent pairing, zero-minimum
//! measurement, and clipped snapshots.

use std::cell::{Cell, RefCell};
use std::sync::LazyLock;

use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{glib, graphene};

use crate::clip_geometry::{
    UNBOUNDED_MAX_WIDTH, cap_horizontal_natural, child_allocation_width, child_vertical_for_size,
    clip_snapshot_width, normalize_max_width, raw_max_width,
};
use crate::single_child::replace_child;

/// Private widget state for `GtkLushClipBin`.
pub struct ClipBin {
    /// The single child parented by this bin.
    ///
    /// GTK calls widget vfuncs with `&self`, so interior mutability is the
    /// standard gtk-rs shape for replacing or clearing a template/buildable
    /// child while still letting measurement and snapshot borrow it briefly.
    pub child: RefCell<Option<gtk4::Widget>>,
    /// Optional non-negative upper width ceiling (`UNBOUNDED_MAX_WIDTH` = `-1` uncapped).
    pub max_width: Cell<i32>,
}

impl Default for ClipBin {
    fn default() -> Self {
        Self {
            child: RefCell::new(None),
            max_width: Cell::new(UNBOUNDED_MAX_WIDTH),
        }
    }
}

#[glib::object_subclass]
impl ObjectSubclass for ClipBin {
    const NAME: &str = "GtkLushClipBin";
    type Type = super::ClipBin;
    type ParentType = gtk4::Widget;
}

impl ObjectImpl for ClipBin {
    fn properties() -> &'static [glib::ParamSpec] {
        static PROPERTIES: LazyLock<Vec<glib::ParamSpec>> = LazyLock::new(|| {
            vec![
                glib::ParamSpecObject::builder::<gtk4::Widget>("child")
                    .explicit_notify()
                    .build(),
                glib::ParamSpecInt::builder("max-width")
                    .minimum(UNBOUNDED_MAX_WIDTH)
                    .default_value(UNBOUNDED_MAX_WIDTH)
                    .explicit_notify()
                    .build(),
            ]
        });
        PROPERTIES.as_ref()
    }

    fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
        match pspec.name() {
            "child" => {
                let child = value
                    .get::<Option<gtk4::Widget>>()
                    .expect("child property must be a GtkWidget");
                self.set_child(child.as_ref());
            }
            "max-width" => {
                let raw = value
                    .get::<i32>()
                    .expect("max-width property must be an i32");
                self.set_max_width(raw);
            }
            name => panic!("unknown property {name}"),
        }
    }

    fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
        match pspec.name() {
            "child" => self.child.borrow().to_value(),
            "max-width" => self.max_width.get().to_value(),
            name => panic!("unknown property {name}"),
        }
    }

    fn dispose(&self) {
        let host = self.obj();
        if let Some(child) = self.child.borrow_mut().take()
            && child.parent().as_ref() == Some(host.upcast_ref::<gtk4::Widget>())
        {
            child.unparent();
        }
    }
}

impl WidgetImpl for ClipBin {
    fn request_mode(&self) -> gtk4::SizeRequestMode {
        self.child
            .borrow()
            .as_ref()
            .map_or(gtk4::SizeRequestMode::ConstantSize, WidgetExt::request_mode)
    }

    fn measure(&self, orientation: gtk4::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
        let Some(child) = self.child.borrow().as_ref().cloned() else {
            return (0, 0, -1, -1);
        };
        if !child.should_layout() {
            return (0, 0, -1, -1);
        }

        let max_width = normalize_max_width(self.max_width.get());

        // ClipBin may be measured at an opposite-axis size below the child's
        // legal minimum because it advertises zero minimum size to protect
        // persistent chrome. When max-width is active during vertical measurement,
        // cap the queried width first while still honouring child_min_w so GTK
        // does not warn about impossible measurement requests.
        let child_for_size = if for_size >= 0 {
            let opposite = match orientation {
                gtk4::Orientation::Horizontal => gtk4::Orientation::Vertical,
                gtk4::Orientation::Vertical => gtk4::Orientation::Horizontal,
                _ => orientation,
            };
            let (opposite_minimum, _, _, _) = child.measure(opposite, -1);
            match orientation {
                gtk4::Orientation::Vertical => {
                    child_vertical_for_size(for_size, opposite_minimum, max_width)
                }
                _ => for_size.max(opposite_minimum),
            }
        } else {
            for_size
        };
        let (_, natural, _, _) = child.measure(orientation, child_for_size);
        let natural = match orientation {
            gtk4::Orientation::Horizontal => cap_horizontal_natural(natural, max_width),
            _ => natural,
        };
        // Baselines are intentionally suppressed. Returning a child natural
        // baseline beside a forced `-1` minimum baseline is internally
        // inconsistent and can trip GTK size-request warnings for labels.
        (0, natural, -1, -1)
    }

    fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
        let Some(child) = self.child.borrow().as_ref().cloned() else {
            return;
        };
        if child.should_layout() {
            let max_width = normalize_max_width(self.max_width.get());
            let alloc_width = match max_width {
                None => width,
                Some(cap) => {
                    let (child_min_w, _, _, _) = child.measure(gtk4::Orientation::Horizontal, -1);
                    child_allocation_width(width, child_min_w, Some(cap))
                }
            };
            child.allocate(alloc_width, height, baseline, None);
        }
    }

    fn snapshot(&self, snapshot: &gtk4::Snapshot) {
        let Some(child) = self.child.borrow().as_ref().cloned() else {
            return;
        };
        if !child.should_layout() {
            return;
        }
        let max_width = normalize_max_width(self.max_width.get());
        let clip_width = clip_snapshot_width(self.obj().width(), max_width);
        let bounds = graphene::Rect::new(
            0.0,
            0.0,
            clip_width as f32,
            self.obj().height().max(0) as f32,
        );
        snapshot.push_clip(&bounds);
        self.obj().snapshot_child(&child, snapshot);
        snapshot.pop();
    }
}

impl ClipBin {
    pub(super) fn set_child(&self, child: Option<&gtk4::Widget>) {
        replace_child(&self.child, self.obj().upcast_ref(), child, |_| {}, |_| {});
    }

    pub(super) fn set_max_width(&self, raw: i32) {
        let normalized = raw_max_width(normalize_max_width(raw));
        if self.max_width.get() == normalized {
            return;
        }
        self.max_width.set(normalized);
        self.obj().notify("max-width");
        self.obj().queue_resize();
    }
}
