// SPDX-License-Identifier: GPL-3.0-or-later

//! `LushtextRowText` implementation: the measure, the draw and the
//! accessible label (`lighten-notes-browser-rows` D2).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{glib, graphene, pango};
use lushtext_model::values::WidgetPtrKey;

use super::{CssAttributesState, covers, logical_size, pixels_ceil, rescale_line_height};

/// Distinct primary fonts whose line metrics one thread keeps. A process
/// shows a handful (the row title, caption and heading fonts at one or two
/// scales); past this many the cache starts again.
///
/// Kind: cap; a power of two, rounded down.
const FONT_METRICS_CACHE_ENTRIES: usize = 64;

/// The probe text of a font's line metrics: any character the primary font
/// covers gives the same single-font line, so one is shaped once per font.
const LINE_PROBE: &str = "x";

/// What one primary font gives every line it covers alone.
pub(super) struct FontLineMetrics {
    /// Keeps the font alive, so the cache key (its address) is never reused
    /// by another font while the entry exists.
    font: pango::Font,
    /// Logical height of one single-font line, pixels.
    height: i32,
    /// Baseline of that line from its top, pixels.
    baseline: i32,
    /// Width of the ellipsis a non-empty text shrinks to, pixels.
    ellipsis_width: i32,
}

thread_local! {
    static FONT_METRICS: RefCell<HashMap<(WidgetPtrKey, String), Rc<FontLineMetrics>>> =
        RefCell::new(HashMap::new());
    static CSS_ATTRIBUTES: RefCell<HashMap<(Option<WidgetPtrKey>, String), CssAttributesState>> =
        RefCell::new(HashMap::new());
    static MEASURING_LAYOUTS: RefCell<HashMap<(WidgetPtrKey, String), (pango::Layout, pango::Font)>> =
        RefCell::new(HashMap::new());
}

/// The text's own measure, exact as a `GtkLabel` takes it, cached until the
/// text or the font changes.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ShapedText {
    /// Natural single-line width, pixels.
    pub(super) width: i32,
    /// Logical height, pixels.
    pub(super) height: i32,
    /// Baseline from the top, pixels.
    pub(super) baseline: i32,
    /// Width the text ellipsizes to at width 0, pixels (`GtkLabel`'s minimum).
    pub(super) min_width: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FontCoverage {
    #[default]
    Unknown,
    Uncovered,
    Covered,
}

#[derive(Clone, Copy, Default)]
pub(super) struct RowTextMetrics {
    pub(super) ellipsize: Option<pango::EllipsizeMode>,
    pub(super) xalign: f32,
    pub(super) natural_width_from_text: bool,
    /// Whether the primary font covers every character of the text: `Unknown`
    /// until resolved for the current text and font.
    pub(super) covered: FontCoverage,
    /// The exact measure of the current text, when one was needed.
    pub(super) shaped: Option<ShapedText>,
    /// Whether `layout` holds an older text.
    pub(super) layout_stale: bool,
    /// Serial of the widget's Pango context when the font state was last read.
    pub(super) context_serial: Option<u32>,
    /// Evidence for tests: exact measures taken (shapings of the row text).
    pub(super) exact_measures: u64,
}

#[derive(Default)]
pub(super) struct RowTextFontState {
    /// The primary font's line metrics, resolved on the first measure and
    /// again whenever the widget's font changes.
    pub(super) metrics: Option<Rc<FontLineMetrics>>,
    /// The CSS classes the font state was read under (a class can change the
    /// line height without changing the font).
    pub(super) classes: Vec<glib::GString>,
    /// The CSS text attributes for those classes, once read.
    pub(super) css_attributes: CssAttributesState,
}

#[derive(Default)]
pub struct LushtextRowText {
    pub(super) text: RefCell<String>,
    pub(super) metrics: Cell<RowTextMetrics>,
    /// The drawing layout, created on the first snapshot (or the first exact
    /// measure) and kept; its text follows the widget's.
    pub(super) layout: RefCell<Option<pango::Layout>>,
    pub(super) font: RefCell<RowTextFontState>,
}

#[glib::object_subclass]
impl ObjectSubclass for LushtextRowText {
    const NAME: &str = "LushtextRowText";
    type Type = super::LushtextRowText;
    type ParentType = gtk4::Widget;

    fn class_init(klass: &mut Self::Class) {
        // Adwaita's label rules (`.title`, `.subtitle`, `.caption`,
        // `.dim-label`, `.heading`, the `.navigation-sidebar` row colours and
        // high contrast) select on the `label` node name.
        klass.set_css_name("label");
        crate::ui::accessibility::set_class_role(klass, gtk4::AccessibleRole::Label);
    }
}

impl ObjectImpl for LushtextRowText {
    fn constructed(&self) {
        self.parent_constructed();
        self.update_metrics(|m| m.ellipsize = Some(pango::EllipsizeMode::End));
    }
}

impl WidgetImpl for LushtextRowText {
    fn measure(&self, orientation: gtk4::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
        self.revalidate_font();
        let ellipsize = self.ellipsize_mode();
        if orientation == gtk4::Orientation::Horizontal {
            if self.text.borrow().is_empty() {
                return (0, 0, -1, -1);
            }
            let minimum = if ellipsize == pango::EllipsizeMode::None {
                self.shaped_text().width
            } else if self.is_covered()
                && let Some(metrics) = self.line_metrics()
            {
                metrics.ellipsis_width
            } else {
                self.shaped_text().min_width
            };
            let natural = if ellipsize != pango::EllipsizeMode::None
                && self.metrics.get().natural_width_from_text
            {
                self.shaped_text().width.max(minimum)
            } else {
                minimum
            };
            return (minimum, natural, -1, -1);
        }
        let (height, baseline) = if self.is_covered()
            && let Some(metrics) = self.line_metrics()
        {
            (metrics.height, metrics.baseline)
        } else {
            let shaped = self.shaped_text();
            (shaped.height, shaped.baseline)
        };
        (height, height, baseline, baseline)
    }

    fn snapshot(&self, snapshot: &gtk4::Snapshot) {
        let widget = self.obj();
        let width = widget.width();
        let height = widget.height();
        if width <= 0 || height <= 0 || self.text.borrow().is_empty() {
            return;
        }
        self.revalidate_font();
        let layout = self.drawing_layout();
        let ellipsize = self.ellipsize_mode();
        layout.set_ellipsize(ellipsize);
        layout.set_width(if ellipsize == pango::EllipsizeMode::None {
            -1
        } else {
            width.saturating_mul(pango::SCALE)
        });
        let (_, logical) = layout.pixel_extents();
        let mut xalign = self.metrics.get().xalign;
        if widget.direction() == gtk4::TextDirection::Rtl {
            xalign = 1.0 - xalign;
        }
        // GtkLabel's placement: the line's logical box aligned by `xalign`
        // inside the allocation, centred vertically.
        let free_x = (width - logical.width()).max(0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "xalign is in [0, 1] and the free width is a pixel count"
        )]
        let x = (xalign * free_x as f32).floor() as i32 - logical.x();
        let y = (height - logical.height()) / 2 - logical.y();
        snapshot.save();
        #[expect(
            clippy::cast_precision_loss,
            reason = "pixel offsets of one widget fit an f32 exactly"
        )]
        snapshot.translate(&graphene::Point::new(x as f32, y as f32));
        snapshot.append_layout(&layout, &widget.color());
        snapshot.restore();
    }

    fn direction_changed(&self, previous: gtk4::TextDirection) {
        self.parent_direction_changed(previous);
        self.layout.replace(None);
        self.obj().queue_draw();
    }
}

impl LushtextRowText {
    pub(super) fn update_metrics(&self, f: impl FnOnce(&mut RowTextMetrics)) {
        let mut metrics = self.metrics.get();
        f(&mut metrics);
        self.metrics.set(metrics);
    }

    pub(super) fn ellipsize_mode(&self) -> pango::EllipsizeMode {
        self.metrics
            .get()
            .ellipsize
            .unwrap_or(pango::EllipsizeMode::End)
    }

    /// Forget the font state when the widget's Pango context changed.
    fn revalidate_font(&self) {
        let serial = self.obj().pango_context().serial();
        let classes = self.obj().css_classes();
        let classes_changed = self.font.borrow().classes != classes;
        let prev_serial = self.metrics.get().context_serial;
        self.update_metrics(|m| m.context_serial = Some(serial));
        if prev_serial != Some(serial) || classes_changed {
            self.font.borrow_mut().classes = classes;
            self.invalidate_font();
        }
    }

    /// Forget everything that depends on the font.
    pub(super) fn invalidate_font(&self) {
        {
            let mut font = self.font.borrow_mut();
            font.metrics = None;
            font.css_attributes = CssAttributesState::Unresolved;
        }
        self.update_metrics(|m| {
            m.covered = FontCoverage::Unknown;
            m.shaped = None;
        });
        self.layout.replace(None);
    }

    fn load_primary_font(&self) -> Option<pango::Font> {
        let context = self.obj().pango_context();
        let description = context.font_description()?;
        context.load_font(&description)
    }

    /// The primary font's line metrics, from the per-thread cache.
    pub(super) fn line_metrics(&self) -> Option<Rc<FontLineMetrics>> {
        if let Some(metrics) = self.font.borrow().metrics.as_ref() {
            return Some(Rc::clone(metrics));
        }
        let font = self.load_primary_font()?;
        if !font.has_char('x') || !font.has_char('…') {
            return None;
        }
        let key = (crate::ui::widget_ptr_key(&font), self.classes_key());
        let cached = FONT_METRICS.with(|cache| cache.borrow().get(&key).cloned());
        let metrics = if let Some(metrics) = cached {
            metrics
        } else {
            let probe = self.new_layout(LINE_PROBE);
            let (_, height) = logical_size(&probe);
            let ellipsis = self.new_layout("…");
            let (ellipsis_width, _) = logical_size(&ellipsis);
            let metrics = Rc::new(FontLineMetrics {
                font,
                height,
                baseline: pixels_ceil(probe.baseline()),
                ellipsis_width,
            });
            FONT_METRICS.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.len() >= FONT_METRICS_CACHE_ENTRIES {
                    cache.clear();
                }
                cache.insert(key, Rc::clone(&metrics));
            });
            metrics
        };
        self.font.borrow_mut().metrics = Some(Rc::clone(&metrics));
        Some(metrics)
    }

    /// Whether the primary font draws the whole text on one line by itself,
    /// so its cached line metrics are the text's: a per-character coverage
    /// lookup, no shaping. A line separator or a character the font lacks
    /// (a fallback font changes the line's height) needs the exact measure.
    pub(super) fn is_covered(&self) -> bool {
        match self.metrics.get().covered {
            FontCoverage::Covered => return true,
            FontCoverage::Uncovered => return false,
            FontCoverage::Unknown => {}
        }
        let covered = self
            .line_metrics()
            .is_some_and(|metrics| covers(&metrics.font, &self.text.borrow()));
        self.update_metrics(|m| {
            m.covered = if covered {
                FontCoverage::Covered
            } else {
                FontCoverage::Uncovered
            };
        });
        covered
    }

    /// The text measured exactly, as `GtkLabel` measures it.
    pub(super) fn shaped_text(&self) -> ShapedText {
        if let Some(shaped) = self.metrics.get().shaped {
            return shaped;
        }
        self.update_metrics(|m| m.exact_measures = m.exact_measures.saturating_add(1));
        let layout = self.measuring_layout();
        layout.set_text(&self.text.borrow());
        layout.set_width(-1);
        layout.set_ellipsize(pango::EllipsizeMode::None);
        let (width, height) = logical_size(&layout);
        let baseline = pixels_ceil(layout.baseline());
        let min_width = if self.ellipsize_mode() == pango::EllipsizeMode::None {
            width
        } else {
            layout.set_width(0);
            layout.set_ellipsize(self.ellipsize_mode());
            logical_size(&layout).0
        };
        let shaped = ShapedText {
            width,
            height,
            baseline,
            min_width,
        };
        let mut metrics = self.metrics.get();
        metrics.shaped = Some(shaped);
        self.metrics.set(metrics);
        shaped
    }

    /// A layout of `text` in the widget's font with the text attributes CSS
    /// gives a `GtkLabel` of the same classes: `gtk_widget_create_pango_layout`
    /// applies none of them, and Adwaita's `.caption` sets a `line-height`
    /// that makes a caption line 16 px where the font alone gives 15.
    fn new_layout(&self, text: &str) -> pango::Layout {
        let layout = self.obj().create_pango_layout(Some(text));
        if let Some(attributes) = self.css_text_attributes() {
            layout.set_attributes(Some(&attributes));
        }
        layout
    }

    /// A layout to measure texts with, shared by every row text of the same
    /// primary font and classes on this thread: a measure needs no layout of
    /// its own, and creating one per realized row (a Pango context each)
    /// costs the dispatch that creates the rows. The drawing layout is still
    /// per widget, created on the first snapshot.
    fn measuring_layout(&self) -> pango::Layout {
        let Some(font) = self.load_primary_font() else {
            return self.new_layout("");
        };
        let key = (crate::ui::widget_ptr_key(&font), self.classes_key());
        if let Some((layout, _)) = MEASURING_LAYOUTS.with(|cache| cache.borrow().get(&key).cloned())
        {
            return layout;
        }
        let layout = self.new_layout("");
        MEASURING_LAYOUTS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() >= FONT_METRICS_CACHE_ENTRIES {
                cache.clear();
            }
            // The entry keeps the font alive, so the key's address is not
            // reused while it lives.
            cache.insert(key, (layout.clone(), font));
        });
        layout
    }

    /// The sorted CSS classes, as a cache key.
    fn classes_key(&self) -> String {
        let mut classes: Vec<String> = self
            .font
            .borrow()
            .classes
            .iter()
            .map(ToString::to_string)
            .collect();
        classes.sort_unstable();
        classes.join(" ")
    }

    /// The text attributes CSS gives a label with this widget's classes,
    /// read once per class set from an unparented `GtkLabel` probe (the rules
    /// that set them, such as `.caption`, select on the label alone).
    fn css_text_attributes(&self) -> Option<pango::AttrList> {
        match &self.font.borrow().css_attributes {
            CssAttributesState::Unresolved => {}
            state @ (CssAttributesState::None | CssAttributesState::Some(_)) => {
                return state.as_attr_list();
            }
        }
        // The probe's attributes are absolute (a caption's line height is
        // in pixels of its font size), so the font is part of the key.
        let font = self
            .load_primary_font()
            .map(|font| crate::ui::widget_ptr_key(&font));
        let key = (font, self.classes_key());
        let cached = CSS_ATTRIBUTES.with(|cache| cache.borrow().get(&key).cloned());
        let state = cached.unwrap_or_else(|| {
            let probe = gtk4::Label::new(Some(LINE_PROBE));
            for class in &self.font.borrow().classes {
                probe.add_css_class(class);
            }
            // The probe is unparented, so CSS sizes its font, and with it a
            // `line-height` in pixels, from the default font, not from this
            // widget's ancestors: in the notes browser a caption probe gave
            // 15.31 px where the row's own label gets 15.56, and the row a
            // baseline one pixel higher. Scale an absolute line height to
            // this widget's font size, as CSS computes it for the widget.
            let attributes = probe.layout().attributes().map(|attributes| {
                let probe_size = probe
                    .pango_context()
                    .font_description()
                    .map(|description| description.size());
                let own_size = self
                    .obj()
                    .pango_context()
                    .font_description()
                    .map(|description| description.size());
                match (probe_size, own_size) {
                    (Some(probe_size), Some(own_size))
                        if probe_size > 0 && probe_size != own_size =>
                    {
                        rescale_line_height(&attributes, probe_size, own_size)
                    }
                    _ => attributes,
                }
            });
            let state = CssAttributesState::from_attr_list(attributes);
            CSS_ATTRIBUTES.with(|cache| {
                let mut cache = cache.borrow_mut();
                if cache.len() >= FONT_METRICS_CACHE_ENTRIES {
                    cache.clear();
                }
                cache.insert(key, state.clone());
            });
            state
        });
        let result = state.as_attr_list();
        self.font.borrow_mut().css_attributes = state;
        result
    }

    /// The kept layout, with the current text.
    fn drawing_layout(&self) -> pango::Layout {
        let mut slot = self.layout.borrow_mut();
        if let Some(layout) = slot.as_ref() {
            if self.metrics.get().layout_stale {
                self.update_metrics(|m| m.layout_stale = false);
                layout.set_text(&self.text.borrow());
            }
            return layout.clone();
        }
        let layout = self.new_layout(&self.text.borrow());
        self.update_metrics(|m| m.layout_stale = false);
        *slot = Some(layout.clone());
        layout
    }
}
