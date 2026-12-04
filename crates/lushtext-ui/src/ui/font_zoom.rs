// SPDX-License-Identifier: GPL-3.0-or-later

//! The editor font and zoom as CSS classes on the widgets that follow them
//! (`scope-font-zoom-restyle`).
//!
//! **Cross-cutting coordination, no role** (`WFR-FONT-ZOOM`, cross-cutting). It serves the zoom actions, the
//! font preferences (`ui/theme.rs`) and every surface that renders text in
//! the editor font: each editor's source view via [`follow_editor_font`],
//! Markdown preview prose via [`follow_preview_zoom`], zoomable monospace surfaces
//! (Markdown code blocks and image fallbacks, notes and local-history previews,
//! the Line Inspector, and the peek editor view) via [`follow_editor_font_monospace`],
//! and unzoomed chrome monospace surfaces (search-result labels, peek path header)
//! via [`apply_unzoomed_monospace`] (`unzoomed_chrome_class`). All four paths
//! resolve [`policy::MonospaceSurfaceRole`] via
//! [`policy::monospace_surface_disposition`]: `sourceview5::Map` resolves to
//! `MonospaceSurfaceRole::Minimap` (`FixedMiniFont`), is refused from both
//! registries, and keeps its fixed `BuilderBlocks` CSS (`ledger A139`). Its
//! pure half is [`policy`].
//!
//! A reload of a display `GtkCssProvider` revalidates every widget of every
//! window, even with unchanged text, and its cost grows with the widgets open
//! (ledger A86). So the font rules are loaded **once per base font**, with a
//! rule set per zoom level keyed by the class `lushtext-font-<g>-zoom-<z>`
//! (design D1), and a zoom step swaps that class on the registered widgets
//! (D2): only they re-match, and their re-layout at the new size is all the
//! step costs. Widgets register through [`follow_editor_font`] (the editor
//! surface), [`follow_preview_zoom`] (rendered Markdown preview prose carrying
//! `.tab-content-preview-surface`), or [`follow_editor_font_monospace`] (every
//! `.monospace` widget, the only way application code may add `.monospace`;
//! `invowk cmd check policy` enforces it), which add the current class at once,
//! so a widget created after a zoom step shows the current size. The registry
//! holds them weakly and prunes the dead on every swap and when it doubles.
//!
//! **A base-font change is two dispatches** (D4). It needs new rules, so it
//! loads generation `g + 1` into the provider that holds no class any widget
//! carries: no computed value changes, so that dispatch is the whole-tree
//! revalidation alone. After the next frame has painted, a later dispatch
//! swaps every widget from its `g` class to its `g + 1` class inside the paced
//! restyle (`restyle_everywhere`), as a zoom step. A zoom level off the menu's
//! grid (set from outside the UI, say 55 %) takes the same path once for its
//! mod-10 lattice. A second change before the swap supersedes it: one pending
//! generation, latest wins, and it is always loaded into the provider the
//! widgets do not use.

pub mod policy;

use std::cell::RefCell;

use gtk4::glib;
use gtk4::prelude::*;
use lushtext_model::values::FontZoomGeneration;

use self::policy::BaseFont;

/// How long the swap of a newly loaded generation waits, at most, for a frame
/// to paint after the load (128 ms, about fifteen 120 Hz frames; kind:
/// wall-clock interval), past which no window is taken to be painting and the
/// swap runs anyway.
const SWAP_FRAME_WAIT: std::time::Duration = std::time::Duration::from_millis(128);

/// The registry size below which registration never prunes.
///
/// Kind: cap; a power of two, rounded down.
const PRUNE_FLOOR: usize = 64;

/// One loaded generation of font rules.
#[derive(Clone, Debug, PartialEq)]
struct Generation {
    number: FontZoomGeneration,
    /// Index into the two providers.
    provider: usize,
    base: BaseFont,
    lattice: Option<u32>,
}

impl Generation {
    fn carries(&self, base: &BaseFont, zoom: u32) -> bool {
        &self.base == base && policy::carries(self.lattice, zoom)
    }
}

/// Lifecycle phase of the process-wide font-zoom CSS providers and generations.
#[derive(Default)]
enum RegistryPhase {
    #[default]
    Uninitialized,
    Installed {
        providers: [gtk4::CssProvider; 2],
        active: ActiveFontPhase,
    },
}

/// Generation state once the two display providers have been installed.
enum ActiveFontPhase {
    AwaitingFirstLoad,
    Loaded {
        current: Generation,
        zoom: u32,
        swap: SwapPhase,
    },
}

/// Pending generation-swap schedule after a base-font or lattice load.
#[derive(Default)]
enum SwapPhase {
    #[default]
    Idle,
    WaitingForFrame {
        generation: Generation,
        zoom: u32,
        clocks: Vec<(gtk4::gdk::FrameClock, glib::SignalHandlerId)>,
        fallback: Option<glib::SourceId>,
    },
    IdleQueued {
        generation: Generation,
        zoom: u32,
        idle: glib::SourceId,
    },
}

impl SwapPhase {
    fn pending_generation(&self) -> Option<&Generation> {
        match self {
            Self::Idle => None,
            Self::WaitingForFrame { generation, .. } | Self::IdleQueued { generation, .. } => {
                Some(generation)
            }
        }
    }

    fn target_zoom_mut(&mut self) -> Option<&mut u32> {
        match self {
            Self::Idle => None,
            Self::WaitingForFrame { zoom, .. } | Self::IdleQueued { zoom, .. } => Some(zoom),
        }
    }

    fn cancel(self) {
        match self {
            Self::Idle => {}
            Self::WaitingForFrame {
                clocks, fallback, ..
            } => {
                for (clock, handler) in clocks {
                    clock.disconnect(handler);
                }
                if let Some(source) = fallback {
                    source.remove();
                }
            }
            Self::IdleQueued { idle, .. } => {
                idle.remove();
            }
        }
    }
}

/// Opaque handle returned by [`register_after_swap_listener`] so callers can
/// unregister on widget disposal without waiting for the next swap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AfterSwapListenerHandle(u64);

#[derive(Default)]
struct State {
    phase: RegistryPhase,
    widgets: Vec<glib::WeakRef<gtk4::Widget>>,
    chrome_widgets: Vec<glib::WeakRef<gtk4::Widget>>,
    pruned_len: usize,
    chrome_pruned_len: usize,
    next_listener_id: u64,
    after_swap_listeners: Vec<(AfterSwapListenerHandle, Box<dyn Fn() -> glib::ControlFlow>)>,
    unregistered_during_swap: Vec<AfterSwapListenerHandle>,
    in_after_swap_dispatch: bool,
    evidence: FontZoomEvidence,
}

impl State {
    fn swap_phase(&self) -> Option<&SwapPhase> {
        match &self.phase {
            RegistryPhase::Installed {
                active: ActiveFontPhase::Loaded { swap, .. },
                ..
            } => Some(swap),
            _ => None,
        }
    }

    fn swap_phase_mut(&mut self) -> Option<&mut SwapPhase> {
        match &mut self.phase {
            RegistryPhase::Installed {
                active: ActiveFontPhase::Loaded { swap, .. },
                ..
            } => Some(swap),
            _ => None,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Observable state of the font zoom registry and providers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontZoomEvidence {
    /// Registrations made.
    pub registered: u64,
    /// Registered zoomable widgets still alive at the last count.
    pub live: usize,
    /// Registered unzoomed-chrome widgets still alive at the last count.
    pub chrome_live: usize,
    /// Class swaps run (one per zoom step or generation change).
    pub swaps: u64,
    /// Generation class swaps run on unzoomed-chrome widgets.
    pub chrome_swaps: u64,
    /// Widgets whose class the last swap changed.
    pub last_swap_widgets: usize,
    /// How long the last swap's class changes took, µs (the re-layout runs in
    /// the next frame).
    pub last_swap_us: u64,
    /// Provider loads (`load_from_string`) made.
    pub provider_loads: u64,
    /// The generation the registered widgets carry, 0 before the first load.
    pub generation: FontZoomGeneration,
    /// The generation loaded but not yet swapped in, if any.
    pub pending_generation: Option<FontZoomGeneration>,
    /// The class every registered zoomable widget carries.
    pub current_class: Option<String>,
    /// The generation class every registered unzoomed-chrome widget carries.
    pub current_chrome_class: Option<String>,
}

/// Create the two display providers, once per process. Later calls (another
/// application instance in the same process) reuse them.
pub(crate) fn install(display: &gtk4::gdk::Display) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        if matches!(state.phase, RegistryPhase::Installed { .. }) {
            return;
        }
        let providers = [gtk4::CssProvider::new(), gtk4::CssProvider::new()];
        for provider in &providers {
            gtk4::style_context_add_provider_for_display(
                display,
                provider,
                gtk4::STYLE_PROVIDER_PRIORITY_USER,
            );
        }
        state.phase = RegistryPhase::Installed {
            providers,
            active: ActiveFontPhase::AwaitingFirstLoad,
        };
    });
}

/// Whether a loaded generation still waits for its class swap: the font
/// change has not reached the widgets yet (a `document-settled` blocker, and
/// the measurement build's settle sentinel holds back while it is true).
#[must_use]
pub fn swap_pending() -> bool {
    STATE.with(|state| {
        state
            .borrow()
            .swap_phase()
            .is_some_and(|swap| !matches!(swap, SwapPhase::Idle))
    })
}

/// Whether the providers exist (`install` ran).
pub(crate) fn is_installed() -> bool {
    STATE.with(|state| matches!(state.borrow().phase, RegistryPhase::Installed { .. }))
}

fn register_surface(widget: &gtk4::Widget, requested_role: policy::MonospaceSurfaceRole) {
    let role = if widget.is::<sourceview5::Map>() {
        policy::MonospaceSurfaceRole::Minimap
    } else {
        requested_role
    };
    match policy::monospace_surface_disposition(role) {
        policy::MonospaceCssDisposition::FixedMiniFont => {}
        policy::MonospaceCssDisposition::FollowsZoom => {
            if matches!(role, policy::MonospaceSurfaceRole::ZoomableMonospace) {
                if let Some(view) = widget.downcast_ref::<gtk4::TextView>() {
                    view.set_monospace(true);
                }
                widget.add_css_class("monospace");
            }
            let current_class = STATE.with(|state| {
                let mut state = state.borrow_mut();
                let class = state.evidence.current_class.clone();
                state.widgets.push(widget.downgrade());
                state.evidence.registered = state.evidence.registered.saturating_add(1);
                if state.widgets.len() >= state.pruned_len.max(PRUNE_FLOOR).saturating_mul(2) {
                    prune(&mut state);
                }
                class
            });
            if let Some(class) = current_class {
                widget.add_css_class(&class);
            }
        }
        policy::MonospaceCssDisposition::FollowsBaseFontOnly => {
            if let Some(view) = widget.downcast_ref::<gtk4::TextView>() {
                view.set_monospace(true);
            }
            widget.add_css_class("monospace");
            let current_chrome_class = STATE.with(|state| {
                let mut state = state.borrow_mut();
                let class = state.evidence.current_chrome_class.clone();
                state.chrome_widgets.push(widget.downgrade());
                state.evidence.registered = state.evidence.registered.saturating_add(1);
                if state.chrome_widgets.len()
                    >= state.chrome_pruned_len.max(PRUNE_FLOOR).saturating_mul(2)
                {
                    prune_chrome(&mut state);
                }
                class
            });
            if let Some(class) = current_chrome_class {
                widget.add_css_class(&class);
            }
        }
    }
}

/// Make `widget` (an editor surface view, carrying
/// `tab-content-editor-surface`) follow the editor font and zoom: it takes the
/// current zoom class now and every later one. Excludes `sourceview5::Map` (`ledger A139`).
pub fn follow_editor_font(widget: &impl IsA<gtk4::Widget>) {
    register_surface(
        widget.upcast_ref::<gtk4::Widget>(),
        policy::MonospaceSurfaceRole::EditorSurface,
    );
}

/// Make a Markdown preview surface (`textview.tab-content-preview-surface`)
/// follow global zoom without switching to `.monospace`: `provider_text` scales
/// it via `> text { font-size: <zoom>%; }` at non-`100%` levels while leaving
/// embedded `.monospace` code blocks at their own `pt` sizes (ledger A136).
/// Excludes `sourceview5::Map` (`ledger A139`).
pub fn follow_preview_zoom(widget: &impl IsA<gtk4::Widget>) {
    register_surface(
        widget.upcast_ref::<gtk4::Widget>(),
        policy::MonospaceSurfaceRole::EditorSurface,
    );
}

/// Give `widget` GTK's monospace font and make it follow the editor font and
/// zoom: `gtk_text_view_set_monospace` for a text view, the `monospace` class
/// otherwise. Excludes `sourceview5::Map` (`ledger A139`).
pub fn follow_editor_font_monospace(widget: &impl IsA<gtk4::Widget>) {
    register_surface(
        widget.upcast_ref::<gtk4::Widget>(),
        policy::MonospaceSurfaceRole::ZoomableMonospace,
    );
}

/// Give auxiliary chrome `widget` GTK's monospace font and the editor's
/// unzoomed base font without subscribing to global zoom changes.
///
/// The widget receives `.monospace` and `lushtext-chrome-font-<g>`, swapping
/// only when the configured base font generation changes (never on zoom steps).
/// Excludes `sourceview5::Map` (`ledger A139`).
pub fn apply_unzoomed_monospace(widget: &impl IsA<gtk4::Widget>) {
    register_surface(
        widget.upcast_ref::<gtk4::Widget>(),
        policy::MonospaceSurfaceRole::UnzoomedChromeMonospace,
    );
}

/// Whether `widget` is registered for zoomable font classes.
#[must_use]
pub fn is_registered(widget: &impl IsA<gtk4::Widget>) -> bool {
    let widget = widget.upcast_ref::<gtk4::Widget>();
    STATE.with(|state| {
        state
            .borrow()
            .widgets
            .iter()
            .any(|weak| weak.upgrade().as_ref() == Some(widget))
    })
}

/// Whether `widget` is registered for unzoomed chrome font classes.
#[must_use]
pub fn is_unzoomed_chrome_registered(widget: &impl IsA<gtk4::Widget>) -> bool {
    let widget = widget.upcast_ref::<gtk4::Widget>();
    STATE.with(|state| {
        state
            .borrow()
            .chrome_widgets
            .iter()
            .any(|weak| weak.upgrade().as_ref() == Some(widget))
    })
}

/// Whether `widget` is managed by either [`follow_editor_font`] /
/// [`follow_editor_font_monospace`] or [`apply_unzoomed_monospace`].
#[must_use]
pub fn is_monospace_managed(widget: &impl IsA<gtk4::Widget>) -> bool {
    is_registered(widget) || is_unzoomed_chrome_registered(widget)
}

/// Register a callback notified after each completed class/generation swap. Return
/// `ControlFlow::Continue` to keep receiving notifications or
/// `ControlFlow::Break` to unregister.
#[must_use]
pub fn register_after_swap_listener(
    callback: Box<dyn Fn() -> glib::ControlFlow>,
) -> AfterSwapListenerHandle {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.next_listener_id = state.next_listener_id.saturating_add(1);
        let handle = AfterSwapListenerHandle(state.next_listener_id);
        state.after_swap_listeners.push((handle, callback));
        handle
    })
}

/// Remove a previously registered post-swap listener.
pub fn unregister_after_swap_listener(handle: AfterSwapListenerHandle) {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.after_swap_listeners.retain(|(id, _)| *id != handle);
        if state.in_after_swap_dispatch {
            state.unregistered_during_swap.push(handle);
        }
    });
}

/// The registry's observable state (counts the live widgets; changes nothing).
#[must_use]
pub fn evidence() -> FontZoomEvidence {
    STATE.with(|state| {
        let state = state.borrow();
        let mut evidence = state.evidence.clone();
        evidence.live = state
            .widgets
            .iter()
            .filter(|weak| weak.upgrade().is_some())
            .count();
        evidence.chrome_live = state
            .chrome_widgets
            .iter()
            .filter(|weak| weak.upgrade().is_some())
            .count();
        evidence.pending_generation = state
            .swap_phase()
            .and_then(SwapPhase::pending_generation)
            .map(|g| g.number);
        evidence
    })
}

/// The two providers' rule text, for tests that check a zoom step changes
/// none of it.
#[must_use]
pub fn provider_texts() -> Vec<String> {
    STATE.with(|state| match &state.borrow().phase {
        RegistryPhase::Uninitialized => Vec::new(),
        RegistryPhase::Installed { providers, .. } => {
            providers.iter().map(|p| p.to_str().to_string()).collect()
        }
    })
}

/// Apply the font `base` at `zoom`: a class swap when the current (or pending)
/// generation carries it, else a load of a new generation and a later swap.
pub(crate) fn apply(base: &BaseFont, zoom: u32) {
    let zoom = policy::clamp_zoom(zoom);
    enum Plan {
        Nothing,
        Swap(String, String),
        Load,
        RetargetPending,
    }
    let plan = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let from = state.evidence.current_class.clone().unwrap_or_default();
        let RegistryPhase::Installed { active, .. } = &mut state.phase else {
            return Plan::Nothing;
        };
        let ActiveFontPhase::Loaded { current, swap, .. } = active else {
            return Plan::Load;
        };
        if swap
            .pending_generation()
            .is_some_and(|pending| pending.carries(base, zoom))
        {
            if let Some(target) = swap.target_zoom_mut() {
                *target = zoom;
            }
            return Plan::RetargetPending;
        }
        if current.carries(base, zoom) {
            std::mem::take(swap).cancel();
            let to = policy::zoom_class(current.number, zoom);
            if from == to {
                Plan::Nothing
            } else {
                Plan::Swap(from, to)
            }
        } else {
            Plan::Load
        }
    });
    match plan {
        Plan::Nothing | Plan::RetargetPending => {}
        Plan::Swap(from, to) => {
            crate::ui::editor_page::restyle::restyle_everywhere(|| swap(&from, &to, zoom, None));
        }
        Plan::Load => load(base, zoom),
    }
}

/// Load a new generation into the provider the widgets do not use.
fn load(base: &BaseFont, zoom: u32) {
    let _span = crate::ui::responsiveness_probe::PostOpenSpan::begin("post_open_font_load");
    let first = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let current_class;
        let current_gen;
        let first = {
            let RegistryPhase::Installed { providers, active } = &mut state.phase else {
                return false;
            };
            match active {
                ActiveFontPhase::AwaitingFirstLoad => {
                    let number = FontZoomGeneration::new(1);
                    let generation = Generation {
                        number,
                        provider: 0,
                        base: base.clone(),
                        lattice: policy::lattice_of(zoom),
                    };
                    let text = policy::provider_text(number, base, generation.lattice);
                    providers[0].load_from_string(&text);
                    current_gen = Some(number);
                    current_class = Some(policy::zoom_class(number, zoom));
                    *active = ActiveFontPhase::Loaded {
                        current: generation,
                        zoom,
                        swap: SwapPhase::Idle,
                    };
                    true
                }
                ActiveFontPhase::Loaded { current, swap, .. } => {
                    let number = swap
                        .pending_generation()
                        .map_or(current.number, |pending| pending.number)
                        .next();
                    let provider = 1 - current.provider;
                    let generation = Generation {
                        number,
                        provider,
                        base: base.clone(),
                        lattice: policy::lattice_of(zoom),
                    };
                    let text = policy::provider_text(number, base, generation.lattice);
                    providers[provider].load_from_string(&text);
                    current_gen = None;
                    current_class = None;
                    std::mem::replace(
                        swap,
                        SwapPhase::WaitingForFrame {
                            generation,
                            zoom,
                            clocks: Vec::new(),
                            fallback: None,
                        },
                    )
                    .cancel();
                    false
                }
            }
        };
        state.evidence.provider_loads = state.evidence.provider_loads.saturating_add(1);
        if let Some(number) = current_gen {
            state.evidence.generation = number;
            state.evidence.current_class = current_class;
            state.evidence.current_chrome_class = Some(policy::unzoomed_chrome_class(number));
        }
        first
    });
    if first {
        // Widgets registered before the first load take their classes now.
        let (class, chrome_class) = STATE.with(|state| {
            let evidence = &state.borrow().evidence;
            (
                evidence.current_class.clone(),
                evidence.current_chrome_class.clone(),
            )
        });
        if let Some(class) = class {
            for widget in live_widgets() {
                widget.add_css_class(&class);
            }
        }
        if let Some(chrome_class) = chrome_class {
            for widget in live_chrome_widgets() {
                widget.add_css_class(&chrome_class);
            }
        }
        return;
    }
    schedule_swap();
}

/// Swap the pending generation in after the next painted frame.
fn schedule_swap() {
    let clocks: Vec<gtk4::gdk::FrameClock> = gtk4::Window::list_toplevels()
        .into_iter()
        .filter(WidgetExt::is_mapped)
        .filter_map(|window| window.frame_clock())
        .collect();
    let mut scheduled = Vec::new();
    for clock in clocks {
        let handler = clock.connect_after_paint(|_| painted());
        scheduled.push((clock, handler));
    }
    let fallback = glib::timeout_add_local_once(SWAP_FRAME_WAIT, || {
        STATE.with(|state| {
            if let Some(SwapPhase::WaitingForFrame { fallback, .. }) =
                state.borrow_mut().swap_phase_mut()
            {
                *fallback = None;
            }
        });
        painted();
    });
    STATE.with(|state| {
        if let Some(SwapPhase::WaitingForFrame {
            clocks,
            fallback: slot,
            ..
        }) = state.borrow_mut().swap_phase_mut()
        {
            *clocks = scheduled;
            *slot = Some(fallback);
        } else {
            for (clock, handler) in scheduled {
                clock.disconnect(handler);
            }
            fallback.remove();
        }
    });
}

/// A frame painted after the load (or the wait ran out): swap from a later
/// dispatch, so the swap's re-layout never shares the revalidation's frame.
fn painted() {
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let Some(swap) = state.swap_phase_mut() else {
            return;
        };
        if !matches!(swap, SwapPhase::WaitingForFrame { .. }) {
            return;
        }
        let SwapPhase::WaitingForFrame {
            generation,
            zoom,
            clocks,
            fallback,
        } = std::mem::take(swap)
        else {
            return;
        };
        for (clock, handler) in clocks {
            clock.disconnect(handler);
        }
        if let Some(source) = fallback {
            source.remove();
        }
        let idle = glib::idle_add_local_once(swap_pending_generation);
        *swap = SwapPhase::IdleQueued {
            generation,
            zoom,
            idle,
        };
    });
}

fn swap_pending_generation() {
    let swap_to = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let from = state.evidence.current_class.clone().unwrap_or_default();
        let RegistryPhase::Installed {
            active:
                ActiveFontPhase::Loaded {
                    current,
                    zoom: active_zoom,
                    swap,
                },
            ..
        } = &mut state.phase
        else {
            return None;
        };
        let (generation, target_zoom) = match std::mem::take(swap) {
            SwapPhase::Idle => return None,
            SwapPhase::WaitingForFrame {
                generation,
                zoom,
                clocks,
                fallback,
            } => {
                for (clock, handler) in clocks {
                    clock.disconnect(handler);
                }
                if let Some(source) = fallback {
                    source.remove();
                }
                (generation, zoom)
            }
            SwapPhase::IdleQueued {
                generation, zoom, ..
            } => (generation, zoom),
        };
        let generation_number = generation.number;
        let to = policy::zoom_class(generation_number, target_zoom);
        let chrome_rules_affected = policy::should_emit_unzoomed_chrome_rule(current.base.system)
            || policy::should_emit_unzoomed_chrome_rule(generation.base.system);
        let to_chrome =
            chrome_rules_affected.then(|| policy::unzoomed_chrome_class(generation_number));
        *current = generation;
        *active_zoom = target_zoom;
        state.evidence.generation = generation_number;
        Some((from, to, target_zoom, to_chrome))
    });
    if let Some((from, to, zoom, to_chrome)) = swap_to {
        crate::ui::editor_page::restyle::restyle_everywhere(|| {
            swap(&from, &to, zoom, to_chrome.as_deref());
        });
    }
}

/// Move every live registered widget from class `from` to `to`, and update
/// unzoomed chrome widgets when a new `FontZoomGeneration` swaps in.
fn swap(from: &str, to: &str, zoom: u32, next_chrome_class: Option<&str>) {
    let _span = crate::ui::responsiveness_probe::PostOpenSpan::begin("post_open_font_swap");
    let started = std::time::Instant::now();
    let (widgets, chrome_swap) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        prune(&mut state);
        prune_chrome(&mut state);
        state.evidence.current_class = Some(to.to_owned());
        if let RegistryPhase::Installed {
            active: ActiveFontPhase::Loaded { zoom: active, .. },
            ..
        } = &mut state.phase
        {
            *active = zoom;
        }
        let chrome_swap = next_chrome_class.and_then(|to_chrome| {
            let from_chrome = state
                .evidence
                .current_chrome_class
                .clone()
                .unwrap_or_default();
            if from_chrome == to_chrome {
                return None;
            }
            state.evidence.current_chrome_class = Some(to_chrome.to_owned());
            let targets = state
                .chrome_widgets
                .iter()
                .filter_map(glib::WeakRef::upgrade)
                .collect::<Vec<_>>();
            Some((from_chrome, to_chrome.to_owned(), targets))
        });
        let widgets = state
            .widgets
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect::<Vec<_>>();
        (widgets, chrome_swap)
    });
    for widget in &widgets {
        if !from.is_empty() {
            widget.remove_css_class(from);
        }
        widget.add_css_class(to);
        if widget.is_mapped()
            && let Some(view) = widget.downcast_ref::<gtk4::TextView>()
        {
            // Keep GtkTextView line validation queued before paint (ledger A37).
            view.queue_allocate();
        }
    }
    let chrome_swapped = if let Some((from_chrome, to_chrome, chrome_widgets)) = chrome_swap {
        for widget in &chrome_widgets {
            if !from_chrome.is_empty() {
                widget.remove_css_class(&from_chrome);
            }
            widget.add_css_class(&to_chrome);
            if widget.is_mapped()
                && let Some(view) = widget.downcast_ref::<gtk4::TextView>()
            {
                view.queue_allocate();
            }
        }
        true
    } else {
        false
    };
    let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    let listeners = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.evidence.swaps = state.evidence.swaps.saturating_add(1);
        if chrome_swapped {
            state.evidence.chrome_swaps = state.evidence.chrome_swaps.saturating_add(1);
        }
        state.evidence.last_swap_widgets = widgets.len();
        state.evidence.last_swap_us = micros;
        state.in_after_swap_dispatch = true;
        state.unregistered_during_swap.clear();
        std::mem::take(&mut state.after_swap_listeners)
    });
    if listeners.is_empty() {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.in_after_swap_dispatch = false;
            state.unregistered_during_swap.clear();
        });
    } else {
        let kept: Vec<_> = listeners
            .into_iter()
            .filter(|(_, cb)| matches!(cb(), glib::ControlFlow::Continue))
            .collect();
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.in_after_swap_dispatch = false;
            let unregistered = std::mem::take(&mut state.unregistered_during_swap);
            let mut merged: Vec<_> = kept
                .into_iter()
                .filter(|(id, _)| !unregistered.contains(id))
                .collect();
            merged.append(&mut state.after_swap_listeners);
            state.after_swap_listeners = merged;
        });
    }
}

fn live_widgets() -> Vec<gtk4::Widget> {
    STATE.with(|state| {
        state
            .borrow()
            .widgets
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    })
}

fn live_chrome_widgets() -> Vec<gtk4::Widget> {
    STATE.with(|state| {
        state
            .borrow()
            .chrome_widgets
            .iter()
            .filter_map(glib::WeakRef::upgrade)
            .collect()
    })
}

fn prune(state: &mut State) {
    state.widgets.retain(|weak| weak.upgrade().is_some());
    state.pruned_len = state.widgets.len();
}

fn prune_chrome(state: &mut State) {
    state.chrome_widgets.retain(|weak| weak.upgrade().is_some());
    state.chrome_pruned_len = state.chrome_widgets.len();
}
