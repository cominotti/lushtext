// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani bounded proofs for [`super`] (`font_zoom` zoom bounds, lattice coverage,
//! surface role disposition, and CSS emission predicates).

use super::{
    MonospaceCssDisposition, MonospaceSurfaceRole, ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP,
    carries, clamp_zoom, lattice_of, monospace_surface_disposition, should_emit_monospace_rule,
    should_emit_preview_rule, should_emit_unzoomed_chrome_rule,
};

fn any_role() -> MonospaceSurfaceRole {
    match kani::any::<u8>() % 4 {
        0 => MonospaceSurfaceRole::EditorSurface,
        1 => MonospaceSurfaceRole::ZoomableMonospace,
        2 => MonospaceSurfaceRole::UnzoomedChromeMonospace,
        _ => MonospaceSurfaceRole::Minimap,
    }
}

#[kani::proof]
fn clamp_zoom_bounds_and_idempotence() {
    assert_eq!(ZOOM_MIN, 50);
    assert_eq!(ZOOM_MAX, 400);
    assert_eq!(ZOOM_STEP, 10);
    assert_eq!(ZOOM_DEFAULT, 100);

    let zoom: u32 = kani::any();
    let clamped = clamp_zoom(zoom);
    assert!((50..=400).contains(&clamped));
    assert_eq!(clamp_zoom(clamped), clamped);
    if zoom < 50 {
        assert_eq!(clamped, 50);
    } else if zoom > 400 {
        assert_eq!(clamped, 400);
    } else {
        assert_eq!(clamped, zoom);
    }

    let other: u32 = kani::any();
    kani::assume(zoom <= other);
    assert!(clamp_zoom(zoom) <= clamp_zoom(other));

    kani::cover!(zoom < 50, "zoom below range clamps up to 50");
    kani::cover!(zoom > 400, "zoom above range clamps down to 400");
    kani::cover!(zoom == 100, "default zoom stays 100");
}

#[kani::proof]
fn lattice_and_carries_cover_every_step_on_grid_and_residue() {
    let zoom: u32 = kani::any();
    let clamped = clamp_zoom(zoom);
    let lattice = lattice_of(zoom);
    let rem = clamped % 10;
    if rem == 0 {
        assert_eq!(lattice, None);
        assert!(carries(None, zoom));
        assert!(carries(Some(kani::any()), zoom));
    } else {
        assert_eq!(lattice, Some(rem));
        assert!(!carries(None, zoom));
        assert!(carries(Some(rem), zoom));
        let different: u32 = kani::any();
        kani::assume(different != rem);
        assert!(!carries(Some(different), zoom));
    }

    kani::cover!(rem == 0, "grid multiple carries under None lattice");
    kani::cover!(rem != 0, "off-grid zoom carries under its exact residue");
}

#[kani::proof]
fn monospace_surface_disposition_is_total_and_excludes_minimap() {
    let role = any_role();
    let disp = monospace_surface_disposition(role);
    match role {
        MonospaceSurfaceRole::EditorSurface | MonospaceSurfaceRole::ZoomableMonospace => {
            assert_eq!(disp, MonospaceCssDisposition::FollowsZoom);
        }
        MonospaceSurfaceRole::UnzoomedChromeMonospace => {
            assert_eq!(disp, MonospaceCssDisposition::FollowsBaseFontOnly);
        }
        MonospaceSurfaceRole::Minimap => {
            assert_eq!(disp, MonospaceCssDisposition::FixedMiniFont);
        }
    }

    kani::cover!(
        disp == MonospaceCssDisposition::FixedMiniFont,
        "minimap is excluded from zoom and base font classes"
    );
    kani::cover!(
        disp == MonospaceCssDisposition::FollowsBaseFontOnly,
        "unzoomed chrome follows base font only"
    );
}

#[kani::proof]
fn emission_predicates_match_system_and_default_zoom_contract() {
    let system: bool = kani::any();
    let zoom: u32 = kani::any();
    let clamped = clamp_zoom(zoom);

    assert_eq!(
        should_emit_monospace_rule(system, zoom),
        !(system && clamped == 100)
    );
    assert_eq!(should_emit_unzoomed_chrome_rule(system), !system);
    assert_eq!(should_emit_preview_rule(zoom), clamped != 100);

    kani::cover!(
        system && clamped == 100,
        "system at 100 omits monospace rule"
    );
    kani::cover!(
        system && clamped != 100,
        "system off 100 emits monospace rule"
    );
    kani::cover!(
        !system && clamped == 100,
        "custom at 100 emits monospace rule"
    );
}
