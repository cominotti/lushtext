// SPDX-License-Identifier: GPL-3.0-or-later

//! A cross-cutting module with no role (`WFR-FONT-ZOOM`): the GTK-free half of `ui/font_zoom.rs`: which zoom levels a font provider
//! carries, surface dispositions ([`MonospaceSurfaceRole`]), the classes that select a
//! zoom or base font ([`zoom_class`], [`unzoomed_chrome_class`]), and the provider's
//! rule text (`scope-font-zoom-restyle`, design D1).
//!
//! The rules for one zoom level are structurally identical to the original
//! display-provider declarations, keyed by class:
//!
//! - `textview.tab-content-editor-surface.<class>` and its `text` node: the
//!   family, the zoomed size and the glyph-safe line height, always;
//! - `textview.tab-content-preview-surface.<class>` and its direct `> text`
//!   child node (ledger A136): proportional `font-size: <zoom>%` when
//!   `zoom != 100`, omitted at `100 %`;
//! - `.monospace.<class>`: the family and the zoomed size, except with the
//!   system font at 100 %, where zoomable monospace widgets keep GTK's default font;
//! - `.monospace.<chrome_class>` (for `apply_unzoomed_monospace` surfaces such as
//!   search-result labels and the peek header): the unzoomed custom family and
//!   point size (`unzoomed_chrome_declarations`), omitted for `use-system-font = true`.
//! - `sourceview5::Map` (`MonospaceSurfaceRole::Minimap`) is excluded (`FixedMiniFont`)
//!   and keeps its fixed `BuilderBlocks` CSS (`ledger A139`).

use lushtext_model::values::FontZoomGeneration;

#[cfg(kani)]
mod kani_proofs;

/// Lowest zoom the UI exposes, percent (as `ui/window/zoom/policy.rs`).
pub const ZOOM_MIN: u32 = 50;
/// Highest zoom the UI exposes, percent.
pub const ZOOM_MAX: u32 = 400;
/// The zoom actions' step, percent: a level steps along its residue modulo
/// this value.
pub const ZOOM_STEP: u32 = 10;
/// The neutral zoom, percent.
pub const ZOOM_DEFAULT: u32 = 100;

/// Main-editor line-height multiplier that leaves room for active-line top ink.
///
/// `1.18` is the smallest value found by the live bracket smoke to preserve
/// Adwaita Mono square-bracket caps on GTK 4.22 / GtkSourceView 5.20 without
/// making ordinary editor rows look loose.
pub const EDITOR_GLYPH_LINE_HEIGHT: f64 = 1.18;

/// The base font every zoom level scales: the family, its size in points, and
/// whether it is the desktop's monospace font.
#[derive(Clone, Debug, PartialEq)]
pub struct BaseFont {
    /// The CSS font family.
    pub family: String,
    /// The unzoomed size, points (positive).
    pub points: f64,
    /// Whether the desktop font is used (`use-system-font`).
    pub system: bool,
}

/// Logical role of a monospace widget or surface with respect to editor font zoom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonospaceSurfaceRole {
    /// Primary editable code surface (`sourceview5::View` in editor tabs).
    EditorSurface,
    /// Auxiliary monospace surface that scales with the editor zoom level.
    ZoomableMonospace,
    /// Auxiliary monospace chrome (search results, peek headers) that tracks
    /// the configured editor base font without zooming.
    UnzoomedChromeMonospace,
    /// Document overview minimap (`sourceview5::Map`), pinned to BuilderBlocks.
    Minimap,
}

/// How [`crate::ui::font_zoom`] manages CSS classes for a monospace surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonospaceCssDisposition {
    /// Attach `.monospace` and the per-zoom `lushtext-font-<g>-zoom-<z>` class.
    FollowsZoom,
    /// Attach `.monospace` and the unzoomed `lushtext-chrome-font-<g>` class.
    FollowsBaseFontOnly,
    /// Exclude from both `.monospace` and `lushtext-font-*` classes (`ledger A139`).
    FixedMiniFont,
}

/// Determine how [`crate::ui::font_zoom`] handles a widget for `role`.
#[must_use]
pub const fn monospace_surface_disposition(role: MonospaceSurfaceRole) -> MonospaceCssDisposition {
    match role {
        MonospaceSurfaceRole::EditorSurface | MonospaceSurfaceRole::ZoomableMonospace => {
            MonospaceCssDisposition::FollowsZoom
        }
        MonospaceSurfaceRole::UnzoomedChromeMonospace => {
            MonospaceCssDisposition::FollowsBaseFontOnly
        }
        MonospaceSurfaceRole::Minimap => MonospaceCssDisposition::FixedMiniFont,
    }
}

/// Whether `.monospace.<class>` rules should be emitted at `zoom`.
#[must_use]
pub const fn should_emit_monospace_rule(system: bool, zoom: u32) -> bool {
    !(system && clamp_zoom(zoom) == ZOOM_DEFAULT)
}

/// Whether `.monospace.<chrome_class>` rules should be emitted for unzoomed chrome.
#[must_use]
pub const fn should_emit_unzoomed_chrome_rule(system: bool) -> bool {
    !system
}

/// Whether preview percentage scaling rules should be emitted at `zoom` (`ledger A136`).
#[must_use]
pub const fn should_emit_preview_rule(zoom: u32) -> bool {
    clamp_zoom(zoom) != ZOOM_DEFAULT
}

/// A zoom level clamped to the range the UI exposes.
#[must_use]
pub const fn clamp_zoom(zoom: u32) -> u32 {
    match zoom {
        0..=ZOOM_MIN => ZOOM_MIN,
        ZOOM_MAX..=u32::MAX => ZOOM_MAX,
        in_range => in_range,
    }
}

/// The residue modulo `ZOOM_STEP` a level steps along, `None` on the menu grid.
#[must_use]
pub const fn lattice_of(zoom: u32) -> Option<u32> {
    match clamp_zoom(zoom) % ZOOM_STEP {
        0 => None,
        residue => Some(residue),
    }
}

/// Whether a provider carrying `lattice` (beside the grid) has rules for `zoom`.
#[must_use]
pub const fn carries(lattice: Option<u32>, zoom: u32) -> bool {
    match lattice_of(zoom) {
        None => true,
        Some(residue) => matches!(lattice, Some(carried) if carried == residue),
    }
}

/// The zoom set a provider loaded for `lattice` carries, ascending: the menu's
/// grid (50–400 in steps of 10) and, off the grid, every level of the lattice
/// within the range. At most 72 levels.
#[must_use]
pub fn zoom_set(lattice: Option<u32>) -> Vec<u32> {
    let grid = (ZOOM_MIN..=ZOOM_MAX).step_by(ZOOM_STEP as usize);
    let mut set: Vec<u32> = match lattice {
        None => grid.collect(),
        Some(residue) => grid
            .chain((ZOOM_MIN + residue..=ZOOM_MAX).step_by(ZOOM_STEP as usize))
            .collect(),
    };
    set.sort_unstable();
    set
}

/// The class that selects `zoom` in generation `generation`'s rules.
#[must_use]
pub fn zoom_class(generation: FontZoomGeneration, zoom: u32) -> String {
    format!("lushtext-font-{generation}-zoom-{}", clamp_zoom(zoom))
}

/// The zoomed size, points, as the provider rounds it (one decimal).
fn zoomed_points(base: &BaseFont, zoom: u32) -> f64 {
    base.points * f64::from(clamp_zoom(zoom)) / 100.0
}

/// The editor surface's declarations at `zoom`.
#[must_use]
pub fn editor_declarations(base: &BaseFont, zoom: u32) -> String {
    let family = &base.family;
    let points = zoomed_points(base, zoom);
    format!(
        "font-family: \"{family}\"; font-size: {points:.1}pt; line-height: {EDITOR_GLYPH_LINE_HEIGHT:.2};"
    )
}

/// The `.monospace` widgets' declarations at `zoom`, `None` where they keep
/// GTK's default font (the system font at 100 %).
#[must_use]
pub fn monospace_declarations(base: &BaseFont, zoom: u32) -> Option<String> {
    if !should_emit_monospace_rule(base.system, zoom) {
        return None;
    }
    let family = &base.family;
    let points = zoomed_points(base, zoom);
    Some(format!(
        "font-family: \"{family}\"; font-size: {points:.1}pt;"
    ))
}

/// The class that selects the unzoomed base font on auxiliary chrome widgets
/// in generation `generation`.
#[must_use]
pub fn unzoomed_chrome_class(generation: FontZoomGeneration) -> String {
    format!("lushtext-chrome-font-{generation}")
}

/// The unzoomed auxiliary monospace chrome declarations for `base`, `None`
/// when the desktop monospace font is active (so GTK defaults apply).
#[must_use]
pub fn unzoomed_chrome_declarations(base: &BaseFont) -> Option<String> {
    if !should_emit_unzoomed_chrome_rule(base.system) {
        return None;
    }
    let family = &base.family;
    let points = base.points;
    Some(format!(
        "font-family: \"{family}\"; font-size: {points:.1}pt;"
    ))
}

/// The preview surface's declarations at `zoom`, `None` at `100 %` so default
/// proportional typography stays untouched (`ledger A136`).
#[must_use]
pub fn preview_declarations(zoom: u32) -> Option<String> {
    if !should_emit_preview_rule(zoom) {
        return None;
    }
    let zoom = clamp_zoom(zoom);
    Some(format!("font-size: {zoom}%;"))
}

/// The provider text of generation `generation` for `base` and the zoom set of
/// `lattice`.
#[must_use]
pub fn provider_text(
    generation: FontZoomGeneration,
    base: &BaseFont,
    lattice: Option<u32>,
) -> String {
    let mut css = String::new();
    for zoom in zoom_set(lattice) {
        let class = zoom_class(generation, zoom);
        let editor = editor_declarations(base, zoom);
        css.push_str(&format!(
            "textview.tab-content-editor-surface.{class}, textview.tab-content-editor-surface.{class} text {{ {editor} }}\n"
        ));
        if let Some(preview) = preview_declarations(zoom) {
            css.push_str(&format!(
                "textview.tab-content-preview-surface.{class}, textview.tab-content-preview-surface.{class} > text {{ {preview} }}\n"
            ));
        }
        if let Some(monospace) = monospace_declarations(base, zoom) {
            css.push_str(&format!(".monospace.{class} {{ {monospace} }}\n"));
        }
    }
    if let Some(chrome) = unzoomed_chrome_declarations(base) {
        let chrome_class = unzoomed_chrome_class(generation);
        css.push_str(&format!(".monospace.{chrome_class} {{ {chrome} }}\n"));
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `apply_font_css` before `scope-font-zoom-restyle`, transcribed.
    fn legacy_css(base: &BaseFont, zoom: u32) -> String {
        let zoom = zoom.clamp(50, 400);
        let family = &base.family;
        let zoomed_pt = base.points * f64::from(zoom) / 100.0;
        let editor_css = format!(
            "textview.tab-content-editor-surface, textview.tab-content-editor-surface text {{ font-family: \"{family}\"; font-size: {zoomed_pt:.1}pt; line-height: {EDITOR_GLYPH_LINE_HEIGHT:.2}; }}"
        );
        if base.system && zoom == 100 {
            editor_css
        } else {
            format!(
                ".monospace {{ font-family: \"{family}\"; font-size: {zoomed_pt:.1}pt; }}\n{editor_css}"
            )
        }
    }

    /// The declarations of the legacy rule for `selector`, if it has one.
    fn legacy_declarations(css: &str, selector: &str) -> Option<String> {
        css.lines()
            .find(|line| line.starts_with(selector))
            .and_then(|line| {
                let open = line.find('{')?;
                let close = line.rfind('}')?;
                Some(line[open + 1..close].trim().to_owned())
            })
    }

    fn bases() -> Vec<BaseFont> {
        vec![
            BaseFont {
                family: "Monospace".into(),
                points: 11.0,
                system: true,
            },
            BaseFont {
                family: "Adwaita Mono".into(),
                points: 11.0,
                system: false,
            },
            BaseFont {
                family: "Source Code Pro".into(),
                points: 13.5,
                system: false,
            },
        ]
    }

    #[test]
    fn every_zoom_class_reproduces_the_legacy_declarations() {
        for base in bases() {
            for lattice in [None, Some(5), Some(3)] {
                for zoom in zoom_set(lattice) {
                    let legacy = legacy_css(&base, zoom);
                    assert_eq!(
                        legacy_declarations(&legacy, "textview.tab-content-editor-surface"),
                        Some(editor_declarations(&base, zoom)),
                        "{base:?} {zoom}"
                    );
                    assert_eq!(
                        legacy_declarations(&legacy, ".monospace"),
                        monospace_declarations(&base, zoom),
                        "{base:?} {zoom}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_system_font_at_100_keeps_gtk_monospace_defaults() {
        let system = &bases()[0];
        let text = provider_text(FontZoomGeneration::new(1), system, None);
        assert!(!text.contains(".monospace.lushtext-font-1-zoom-100 "));
        assert!(text.contains(".monospace.lushtext-font-1-zoom-110 "));
        assert!(text.contains("textview.tab-content-editor-surface.lushtext-font-1-zoom-100,"));
        let custom = provider_text(FontZoomGeneration::new(1), &bases()[1], None);
        assert!(custom.contains(".monospace.lushtext-font-1-zoom-100 "));
    }

    #[test]
    fn the_grid_carries_the_menu_levels_only() {
        let grid = zoom_set(None);
        assert_eq!(grid.len(), 36);
        assert_eq!(grid.first(), Some(&50));
        assert_eq!(grid.last(), Some(&400));
        assert!(grid.iter().all(|zoom| zoom % 10 == 0));
    }

    #[test]
    fn an_off_grid_level_adds_its_whole_lattice() {
        assert_eq!(lattice_of(55), Some(5));
        let set = zoom_set(Some(5));
        assert_eq!(set.len(), 71);
        assert!(set.len() <= 72);
        for zoom in [55, 65, 75, 395, 400, 50] {
            assert!(set.contains(&zoom), "{zoom}");
        }
        // 55 -> 65 -> 75 needs no reload: the lattice carries every step.
        assert!([55, 65, 75].iter().all(|zoom| carries(Some(5), *zoom)));
        assert!(!carries(None, 55));
        assert!(!carries(Some(3), 55));
        assert!(carries(Some(5), 100));
        // Stepping from 395 clamps onto the grid.
        assert!(carries(Some(5), 400));
        let widest = zoom_set(Some(1));
        assert_eq!(widest.len(), 71);
    }

    #[test]
    fn clamping_matches_the_legacy_range() {
        assert_eq!(clamp_zoom(10), 50);
        assert_eq!(clamp_zoom(900), 400);
        assert_eq!(
            zoom_class(FontZoomGeneration::new(3), 900),
            "lushtext-font-3-zoom-400"
        );
        assert_eq!(lattice_of(5), None, "below the range clamps to 50");
    }

    #[test]
    fn preview_rules_scale_percentage_outside_default_and_omit_at_100() {
        let generation = FontZoomGeneration::new(2);
        for base in bases() {
            for lattice in [None, Some(5), Some(3)] {
                let text = provider_text(generation, &base, lattice);
                for zoom in zoom_set(lattice) {
                    let class = zoom_class(generation, zoom);
                    let selector = format!(
                        "textview.tab-content-preview-surface.{class}, textview.tab-content-preview-surface.{class} > text"
                    );
                    if zoom == ZOOM_DEFAULT {
                        assert!(
                            !text.contains(&selector),
                            "default zoom 100% must omit preview override for {class}"
                        );
                    } else {
                        let expected = format!("{selector} {{ font-size: {zoom}%; }}");
                        assert!(
                            text.contains(&expected),
                            "missing preview rule `{expected}` in provider_text for {base:?}"
                        );
                    }
                    // `.monospace` rules remain in points (`pt`), never compounded `%`.
                    if let Some(mono) = monospace_declarations(&base, zoom) {
                        assert!(mono.contains("pt;"));
                        assert!(text.contains(&format!(".monospace.{class} {{ {mono} }}")));
                    }
                }
            }
        }
    }

    #[test]
    fn surface_dispositions_and_unzoomed_chrome_rules_follow_contract() {
        assert_eq!(
            monospace_surface_disposition(MonospaceSurfaceRole::EditorSurface),
            MonospaceCssDisposition::FollowsZoom
        );
        assert_eq!(
            monospace_surface_disposition(MonospaceSurfaceRole::ZoomableMonospace),
            MonospaceCssDisposition::FollowsZoom
        );
        assert_eq!(
            monospace_surface_disposition(MonospaceSurfaceRole::UnzoomedChromeMonospace),
            MonospaceCssDisposition::FollowsBaseFontOnly
        );
        assert_eq!(
            monospace_surface_disposition(MonospaceSurfaceRole::Minimap),
            MonospaceCssDisposition::FixedMiniFont
        );

        let generation = FontZoomGeneration::new(7);
        let chrome_class = unzoomed_chrome_class(generation);
        assert_eq!(chrome_class, "lushtext-chrome-font-7");

        let system_text = provider_text(generation, &bases()[0], Some(5));
        assert!(!system_text.contains(&chrome_class));
        assert!(unzoomed_chrome_declarations(&bases()[0]).is_none());

        let custom = &bases()[1];
        let custom_text = provider_text(generation, custom, Some(5));
        let expected = format!(
            ".monospace.{chrome_class} {{ font-family: \"Adwaita Mono\"; font-size: 11.0pt; }}"
        );
        assert_eq!(custom_text.matches(&expected).count(), 1);
    }
}
