// SPDX-License-Identifier: GPL-3.0-or-later

//! Role: coordination (`execution`) of the window-composition workflow.
//!
//! Owns everything that is not a decision: the application's pending request,
//! the idle dispatches of stages W and C and the shared one of R and P, the
//! frame-clock handler that queues the reveal dispatch after the first frame
//! and stamps the activation's shown frame, the reveals themselves, forced
//! reveals, the bounded activation-open turns, the concealment of revealer
//! children, and teardown when the window leaves its application. Every
//! *which* and *when* comes from `super::policy`.
//!
//! **Borrow discipline.** Revealing a surface flips a widget's visibility, which
//! emits notifications whose handlers may call [`LushtextWindow::ensure_composed`]
//! again. So every function here decides under a short borrow of the runtime,
//! drops it, and only then touches a widget; a stage is marked done *before* its
//! reveal runs, so a re-entrant call finds nothing left to do.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use glib::subclass::prelude::ObjectSubclassIsExt;
use glib::translate::IntoGlib;
use gtk4::prelude::*;
use gtk4::{gio, glib};

use super::policy::{
    CompositionFacts, CompositionPlan, CompositionStage, FramePaintedDecision, FramePaintedFacts,
    StageSet, StagedSurface, activation_opens_this_turn, frame_painted_decision, stage_for_surface,
};
use super::seams::PendingWindowRequest;
use super::test_policy;
use crate::app::LushtextApplication;
use crate::ui::construction_spans;
use crate::ui::window::LushtextWindow;

/// Icon names the first frame draws: the header bar's and the status bar's.
/// Stage W looks them up so the first frame's measure finds them loaded.
const FIRST_FRAME_ICON_NAMES: [&str; 6] = [
    "pan-down-symbolic",
    "folder-symbolic",
    "tab-new-symbolic",
    "info-outline-symbolic",
    "open-menu-symbolic",
    "sidebar-show-symbolic",
];
/// The size stage W looks the first-frame icons up at: GTK's symbolic size.
const FIRST_FRAME_ICON_SIZE: i32 = 16;
/// Text stage W lays out once, so the first text layout of the process is not
/// paid in the first frame's measure.
const WARM_TEXT: &str = "LushText Open";

thread_local! {
    /// Whether stage W already ran in this process: its work is one-time.
    static PROCESS_WARMED: Cell<bool> = const { Cell::new(false) };
}

/// The window-composition state of one window, kept in its `imp`.
#[derive(Default)]
pub(crate) struct CompositionState {
    runtime: RefCell<CompositionRuntime>,
}

/// Work deferred until a window's queued activation opens have run.
type AfterActivation = Box<dyn FnOnce(&LushtextWindow)>;

/// What one window's composition has done and what it holds.
#[derive(Default)]
struct CompositionRuntime {
    /// `None` until the window begins composing (end of stage C).
    plan: Option<CompositionPlan>,
    /// The queued stage dispatch (R and P, or the reveals), if any.
    dispatch: Option<glib::SourceId>,
    /// The window's frame clock `after-paint` handler.
    frame_handler: gtk_lush_signals::SignalSlot,
    /// The application `window-removed` handler.
    removed_handler: gtk_lush_signals::SignalSlot,
    /// Whether the frame after the last scheduled stage painted.
    complete: bool,
    /// Whether the window left its application; nothing runs afterwards.
    torn_down: bool,
    /// The origin of the composition spans: the request, or the construction.
    origin_us: lushtext_model::values::MonotonicMicros,
    /// When the window's first frame painted.
    first_frame_us: Option<lushtext_model::values::MonotonicMicros>,
    /// When composition completed.
    complete_us: Option<lushtext_model::values::MonotonicMicros>,
    /// Where the activation's shown frame stands.
    activation_shown: ActivationShown,
    /// The largest main-loop dispatch until completion, when a watchdog ran.
    largest_dispatch_us: Option<lushtext_model::values::Micros>,
    /// Activation files waiting for their bounded turn.
    activation: VecDeque<gio::File>,
    /// The queued activation turn, if any.
    activation_turn: Option<glib::SourceId>,
    /// Work that waits until the queued activation opens have run: the
    /// session restore, so a CLI tab keeps its place and selection (D5).
    after_activation: Vec<AfterActivation>,
    /// Work that waits until the content stage revealed the content stack:
    /// the opened document's keyboard handoff, which must not force it.
    after_content: Vec<AfterActivation>,
    /// Whether an activation turn of the current batch added or selected a
    /// page in this window, carried to the batch's last turn, which hands the
    /// opened document the keyboard only then.
    activation_opened_here: bool,
    /// The stage a test policy holds composition before, if any.
    hold_before: Option<CompositionStage>,
    /// How long the `composition-hold` build holds after the first frame.
    timed_hold: Option<std::time::Duration>,
}

/// The activation's shown frame: the first mapped frame painted after the
/// activation queue, admitted before composition completed, first drained.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ActivationShown {
    /// No file was admitted before composition completed: nothing to stamp.
    #[default]
    NotAwaited,
    /// Files were admitted and their turns have not all run.
    Awaiting,
    /// The queue drained; the next mapped frame shows the opened tabs.
    Drained,
    /// The frame painted at this time.
    Shown(lushtext_model::values::MonotonicMicros),
}

impl ActivationShown {
    /// Whether the frame handler must stay connected for this stamp.
    const fn pending(self) -> bool {
        matches!(self, Self::Awaiting | Self::Drained)
    }

    const fn shown_us(self) -> Option<lushtext_model::values::MonotonicMicros> {
        match self {
            Self::Shown(at) => Some(at),
            _ => None,
        }
    }
}

/// What the evidence surface reads, in one borrow.
pub(super) struct CompositionRuntimeFacts {
    pub(super) plan: Option<CompositionPlan>,
    pub(super) complete: bool,
    pub(super) torn_down: bool,
    pub(super) hold_before: Option<CompositionStage>,
    pub(super) origin_us: lushtext_model::values::MonotonicMicros,
    pub(super) first_frame_us: Option<lushtext_model::values::MonotonicMicros>,
    pub(super) complete_us: Option<lushtext_model::values::MonotonicMicros>,
    pub(super) activation_shown_us: Option<lushtext_model::values::MonotonicMicros>,
    pub(super) largest_dispatch_us: Option<lushtext_model::values::Micros>,
    pub(super) activation_queued: usize,
    pub(super) dispatch_queued: bool,
}

impl CompositionState {
    pub(super) fn facts(&self) -> CompositionRuntimeFacts {
        let runtime = self.runtime.borrow();
        CompositionRuntimeFacts {
            plan: runtime.plan,
            complete: runtime.complete,
            torn_down: runtime.torn_down,
            hold_before: runtime.hold_before,
            origin_us: runtime.origin_us,
            first_frame_us: runtime.first_frame_us,
            complete_us: runtime.complete_us,
            activation_shown_us: runtime.activation_shown.shown_us(),
            largest_dispatch_us: runtime.largest_dispatch_us,
            activation_queued: runtime.activation.len(),
            dispatch_queued: runtime.dispatch.is_some(),
        }
    }
}

// --- The application side: the request, stage W and stage C ---------------

/// The priority every composition stage dispatch (W, C, R+P, the reveals)
/// runs at: one step above `G_PRIORITY_DEFAULT_IDLE`, still below the frame
/// clock and input.
///
/// GLib dispatches every ready source of the top priority in one iteration
/// (ledger A81), so a stage at `G_PRIORITY_DEFAULT_IDLE` shared its dispatch
/// with any other default-idle source that became ready at the same time.
/// Once worker completions arrived ahead of default-idle work
/// (`gtk_lush_tasks::completion_priority`, ledger A80), the session load
/// completed before stage P, and its first restore turn ran in P's iteration:
/// present plus two page activations took 16.5–26 ms against P's 1.5–2 ms
/// alone (`session/restore-3-small`, `spawn-completion-priority`). One step
/// above, a stage always has its iteration to itself and the default-idle
/// work runs in the next one.
fn stage_priority() -> glib::Priority {
    glib::Priority::from(glib::Priority::DEFAULT_IDLE.into_glib() - 1)
}

/// Record a window request from `open` (with files) or `activate` (without),
/// and return without window work (design D1).
pub(crate) fn request_window(app: &LushtextApplication, files: Vec<gio::File>) {
    if let Some(window) = app
        .active_window()
        .and_then(|window| window.downcast::<LushtextWindow>().ok())
    {
        // A window between stage C and stage P presents itself in its own
        // stage; presenting it here would realize and map it inside this
        // handler. Its last activation turn raises it, as below.
        if window.composition_presented() {
            window.present();
        }
        window.admit_activation_files(files);
        return;
    }
    let pending = app.pending_window_request();
    if let Some(request) = pending.borrow_mut().as_mut() {
        request.merge(files);
        return;
    }
    let request = PendingWindowRequest::new(files, app.hold(), construction_spans::now_us());
    pending.replace(Some(request));
    let app_weak = app.downgrade();
    if PROCESS_WARMED.with(Cell::get) {
        schedule_construct(app_weak);
    } else {
        glib::idle_add_local_full(stage_priority(), move || {
            run_warm(app_weak.clone());
            glib::ControlFlow::Break
        });
    }
}

/// Drop a request the process quit before constructing, releasing its hold.
pub(crate) fn drop_pending_window_request(app: &LushtextApplication) {
    drop(app.pending_window_request().take());
}

/// Stage W: the process's one-time text and icon initialisation, alone in a
/// dispatch, so neither lands in the first frame's measure.
fn run_warm(app_weak: glib::WeakRef<LushtextApplication>) {
    let Some(app) = app_weak.upgrade() else {
        return;
    };
    if app.pending_window_request().borrow().is_none() {
        return;
    }
    let start_us = construction_spans::now_us();
    if !PROCESS_WARMED.with(|warmed| warmed.replace(true)) {
        warm_first_frame_resources();
    }
    construction_spans::emit(
        CompositionStage::Warm.span_name(),
        start_us,
        construction_spans::now_us(),
    );
    schedule_construct(app_weak);
}

/// Lay out text once and look up the first frame's icons.
fn warm_first_frame_resources() {
    let label = gtk4::Label::new(Some(WARM_TEXT));
    let _ = label.measure(gtk4::Orientation::Horizontal, -1);
    if let Some(display) = gtk4::gdk::Display::default() {
        let theme = gtk4::IconTheme::for_display(&display);
        for name in FIRST_FRAME_ICON_NAMES {
            let _ = theme.lookup_icon(
                name,
                &[],
                FIRST_FRAME_ICON_SIZE,
                1,
                gtk4::TextDirection::Ltr,
                gtk4::IconLookupFlags::empty(),
            );
        }
    }
}

fn schedule_construct(app_weak: glib::WeakRef<LushtextApplication>) {
    glib::idle_add_local_full(stage_priority(), move || {
        run_construct(&app_weak);
        glib::ControlFlow::Break
    });
}

/// Stage C: construct the window whole, release the request's hold (the
/// window holds the application from now on), and queue stage R.
fn run_construct(app_weak: &glib::WeakRef<LushtextApplication>) {
    let Some(app) = app_weak.upgrade() else {
        return;
    };
    let Some(request) = app.pending_window_request().take() else {
        return;
    };
    let start_us = construction_spans::now_us();
    let window = LushtextWindow::new_composed(app.upcast_ref(), true, request.requested_us);
    let PendingWindowRequest { files, hold, .. } = request;
    drop(hold);
    window.admit_activation_files(files);
    construction_spans::emit(
        CompositionStage::Construct.span_name(),
        start_us,
        construction_spans::now_us(),
    );
    window.queue_realize_and_present();
}

// --- The window side --------------------------------------------------------

impl LushtextWindow {
    /// Begin this window's composition at the end of stage C (design D2).
    ///
    /// `warmed` is whether its request ran stage W; `origin_us` is when the
    /// request (or, for a window constructed directly, the construction) began.
    pub(in crate::ui::window) fn begin_composition(
        &self,
        warmed: bool,
        origin_us: lushtext_model::values::MonotonicMicros,
    ) {
        let imp = self.imp();
        let facts = CompositionFacts { warmed };
        {
            let mut runtime = imp.composition.runtime.borrow_mut();
            runtime.plan = Some(CompositionPlan::new(facts));
            runtime.origin_us = origin_us;
            runtime.hold_before = test_policy::hold_before();
            if let Some(hold) = test_policy::timed_hold() {
                runtime.hold_before = Some(CompositionStage::Content);
                runtime.timed_hold = Some(hold);
            }
        }
        conceal_revealed_child_while_hidden(&imp.search_panel_revealer);
        conceal_revealed_child_while_hidden(&imp.palette_revealer);
        conceal_revealed_child_while_hidden(&imp.focus_mode_revealer);
        conceal_revealed_child_while_hidden(&imp.focus_mode_zoom_revealer);

        // R and P are observed rather than assumed, so a window presented by
        // its caller (a widget test) composes exactly as one the request
        // path realized and presented.
        let window_weak = self.downgrade();
        self.connect_realize(move |_| {
            if let Some(window) = window_weak.upgrade() {
                window.composition_window_realized();
            }
        });
        let window_weak = self.downgrade();
        self.connect_map(move |_| {
            if let Some(window) = window_weak.upgrade() {
                window.composition_window_mapped();
            }
        });
        if let Some(app) = self.application() {
            let window_weak = self.downgrade();
            let id = app.connect_window_removed(move |_, removed| {
                if let Some(window) = window_weak.upgrade()
                    && removed == window.upcast_ref::<gtk4::Window>()
                {
                    window.tear_down_composition();
                }
            });
            imp.composition
                .runtime
                .borrow()
                .removed_handler
                .replace(&app, id);
        }
        if test_policy::collapse_to_one_dispatch() {
            self.reveal_every_scheduled_stage_now();
        }
    }

    /// Complete the missing stages `surface` needs, in order, synchronously in
    /// the current dispatch (design D4). A reveal is a visibility flip, so the
    /// dispatch stays small; its measure and paint land in the next frame.
    pub(crate) fn ensure_composed(&self, surface: StagedSurface) {
        let stage = stage_for_surface(surface);
        let chain = {
            let runtime = self.imp().composition.runtime.borrow();
            // A completed composition revealed every stage it schedules.
            if runtime.torn_down || runtime.complete {
                return;
            }
            let Some(plan) = runtime.plan.as_ref() else {
                return;
            };
            plan.forced_chain(stage)
        };
        for stage in chain.iter() {
            let newly = {
                let mut runtime = self.imp().composition.runtime.borrow_mut();
                runtime
                    .plan
                    .as_mut()
                    .is_some_and(|plan| plan.mark_forced(stage))
            };
            if newly {
                self.reveal_stage(stage);
            }
        }
    }

    /// Whether this window's composition still blocks readiness
    /// (`window-composition`): begun, not complete, and still in its
    /// application. A cheap accessor over the runtime; the evidence surface
    /// applies the same policy rule.
    #[must_use]
    pub(crate) fn composition_blocks_readiness(&self) -> bool {
        let runtime = self.imp().composition.runtime.borrow();
        super::policy::composition_blocks_readiness(super::policy::CompositionReadinessFacts {
            begun: runtime.plan.is_some(),
            complete: runtime.complete,
            torn_down: runtime.torn_down,
        })
    }

    /// Queue activation files for their bounded turns, which start once the
    /// content stage has run (design D5).
    pub fn admit_activation_files(&self, files: Vec<gio::File>) {
        if files.is_empty() {
            return;
        }
        let content_done = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            if runtime.torn_down {
                // The window left its application: it opens nothing more.
                return;
            }
            runtime.activation.extend(files);
            if !runtime.complete && runtime.activation_shown.shown_us().is_none() {
                runtime.activation_shown = ActivationShown::Awaiting;
            }
            runtime
                .plan
                .as_ref()
                .is_none_or(|plan| plan.is_done(CompositionStage::Content))
        };
        self.sync_tab_bar_visibility();
        if content_done {
            self.queue_activation_turn();
        }
    }

    /// Whether queued activation opens will add a tab: every local file opens
    /// a page, a failed one as its placeholder.
    pub(in crate::ui::window) fn composition_activation_adds_pages(&self) -> bool {
        self.imp()
            .composition
            .runtime
            .borrow()
            .activation
            .iter()
            .any(|file| file.path().is_some())
    }

    /// Whether this window has reached stage P (or never staged at all).
    pub(in crate::ui::window) fn composition_presented(&self) -> bool {
        self.imp()
            .composition
            .runtime
            .borrow()
            .plan
            .is_none_or(|plan| plan.is_done(CompositionStage::Present))
    }

    /// Run `work` once the queued activation opens have run, or now when
    /// none are queued.
    pub(in crate::ui::window) fn after_activation_opens(
        &self,
        work: impl FnOnce(&LushtextWindow) + 'static,
    ) {
        let deferred = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            let waiting = !runtime.torn_down && !runtime.activation.is_empty();
            if waiting {
                runtime.after_activation.push(Box::new(work));
                None
            } else {
                Some(work)
            }
        };
        if let Some(work) = deferred {
            work(self);
        }
    }

    /// Run `work` once the content stage revealed the content stack, or now
    /// when it is shown; it never forces the stage (design D5 of
    /// `first-frame-window-shell`: reads and projections force nothing).
    ///
    /// "Revealed" is the stack's own `visible` property, which only the
    /// content stage sets, never `gtk_widget_is_visible`, which is also false
    /// while the window itself is not shown yet. Asking the latter lost the
    /// work whenever it was requested after a collapsed or early content
    /// stage but before stage P presented the window: the content stage had
    /// already drained `after_content`, so nothing ran it. An activation open
    /// released by the startup gate's completion, which arrives before stage P
    /// now that completions run at `gtk_lush_tasks::completion_priority()`,
    /// then left the keyboard on the status bar (`spawn-completion-priority`).
    pub(in crate::ui::window) fn after_content_revealed(
        &self,
        work: impl FnOnce(&LushtextWindow) + 'static,
    ) {
        if !self.imp().content_stack.get_visible() {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            if !runtime.torn_down {
                runtime.after_content.push(Box::new(work));
            }
            return;
        }
        work(self);
    }

    /// Leave composition when the window leaves its application (ledger A21):
    /// remove every source and handler, so no stage runs afterwards.
    pub(in crate::ui::window) fn tear_down_composition(&self) {
        let (dispatch, turn, frame, removed) = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            if runtime.torn_down {
                return;
            }
            runtime.torn_down = true;
            runtime.activation.clear();
            runtime.after_activation.clear();
            runtime.after_content.clear();
            (
                runtime.dispatch.take(),
                runtime.activation_turn.take(),
                std::mem::take(&mut runtime.frame_handler),
                std::mem::take(&mut runtime.removed_handler),
            )
        };
        if let Some(source) = dispatch {
            source.remove();
        }
        if let Some(source) = turn {
            source.remove();
        }
        frame.clear();
        removed.clear();
    }

    /// Release a test policy's hold, so the held stage follows the next frame.
    #[cfg(feature = "test-utils")]
    pub fn release_composition_hold_for_test(&self) {
        self.release_composition_hold();
    }

    /// Release a hold, so the held stage follows the next painted frame.
    fn release_composition_hold(&self) {
        self.imp().composition.runtime.borrow_mut().hold_before = None;
        self.queue_draw();
    }

    // --- Lifecycle stages R and P, in one dispatch -------------------------

    /// Queue stages R and P in one dispatch, at `stage_priority()`.
    ///
    /// They share it because realizing alone schedules a frame that runs
    /// before the next default-idle source on the still unmapped window: that
    /// frame is never presented, and the frame clock then paces the first
    /// visible frame a full `FRAME_INTERVAL` (16.7 ms) behind it (ledger A51,
    /// `shorten-window-content-fill-in` D1).
    fn queue_realize_and_present(&self) {
        let window_weak = self.downgrade();
        let source = glib::idle_add_local_full(stage_priority(), move || {
            if let Some(window) = window_weak.upgrade() {
                window.imp().composition.runtime.borrow_mut().dispatch = None;
                window.run_realize_and_present();
            }
            glib::ControlFlow::Break
        });
        self.imp().composition.runtime.borrow_mut().dispatch = Some(source);
    }

    /// Stage R (realize, carrying GTK's one-time first-realize cost, A46) and
    /// stage P (CSS validation and map of the visible tree), back to back,
    /// each with its own span.
    fn run_realize_and_present(&self) {
        if self.imp().composition.runtime.borrow().torn_down {
            return;
        }
        let realize_us = construction_spans::now_us();
        if !self.is_realized() {
            WidgetExt::realize(self);
        }
        let present_us = construction_spans::now_us();
        construction_spans::emit(
            CompositionStage::Realize.span_name(),
            realize_us,
            present_us,
        );
        self.present();
        // A caller may have mapped the window already, so `present` queues
        // nothing; the frame after P is what resumes the reveals.
        self.queue_draw();
        construction_spans::emit(
            CompositionStage::Present.span_name(),
            present_us,
            construction_spans::now_us(),
        );
    }

    /// The window was realized (by stage R or by its caller): record R and
    /// watch its frame clock.
    fn composition_window_realized(&self) {
        let Some(clock) = self.frame_clock() else {
            return;
        };
        let already = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            if runtime.torn_down || runtime.frame_handler.is_connected() {
                true
            } else {
                if let Some(plan) = runtime.plan.as_mut() {
                    plan.mark_done(CompositionStage::Realize);
                }
                false
            }
        };
        if already {
            return;
        }
        let window_weak = self.downgrade();
        let id = clock.connect_after_paint(move |_| {
            if let Some(window) = window_weak.upgrade() {
                window.composition_frame_painted();
            }
        });
        self.imp()
            .composition
            .runtime
            .borrow()
            .frame_handler
            .replace(&clock, id);
    }

    /// The window was mapped (by stage P or by its caller): record P.
    fn composition_window_mapped(&self) {
        let mut runtime = self.imp().composition.runtime.borrow_mut();
        if let Some(plan) = runtime.plan.as_mut() {
            plan.mark_done(CompositionStage::Realize);
            plan.mark_done(CompositionStage::Present);
        }
    }

    // --- Reveal stages B1–B3, in one dispatch after the first frame ---------

    /// One frame of this window painted: stamp the first frame and the
    /// activation's shown frame, and ask the policy what it decides.
    fn composition_frame_painted(&self) {
        // A frame on the unmapped window is never seen (ledger A51).
        if !self.is_mapped() {
            return;
        }
        let (decision, shown) = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            if runtime.torn_down {
                return;
            }
            let Some(plan) = runtime.plan else {
                return;
            };
            if runtime.first_frame_us.is_none() && plan.is_done(CompositionStage::Present) {
                runtime.first_frame_us = Some(construction_spans::now_us());
                if let Some(hold) = runtime.timed_hold.take() {
                    let window_weak = self.downgrade();
                    glib::timeout_add_local_once(hold, move || {
                        if let Some(window) = window_weak.upgrade() {
                            window.release_composition_hold();
                        }
                    });
                }
            }
            // Stamped after the first frame, which it can never precede.
            let shown = if runtime.first_frame_us.is_some()
                && runtime.activation_shown == ActivationShown::Drained
            {
                let shown_us = construction_spans::now_us();
                runtime.activation_shown = ActivationShown::Shown(shown_us);
                Some((runtime.origin_us, shown_us))
            } else {
                None
            };
            let decision = frame_painted_decision(
                plan,
                FramePaintedFacts {
                    dispatch_queued: runtime.dispatch.is_some(),
                    hold_before: runtime.hold_before,
                    complete: runtime.complete,
                },
            );
            (decision, shown)
        };
        if let Some((origin_us, shown_us)) = shown {
            construction_spans::emit("composition_activation_shown", origin_us, shown_us);
            self.release_composition_frame_handler_when_done();
        }
        match decision {
            FramePaintedDecision::Wait => {}
            FramePaintedDecision::Queue(stages) => self.queue_reveal_dispatch(stages),
            FramePaintedDecision::Complete => self.complete_composition(),
        }
    }

    /// Queue one dispatch that reveals `stages`, after the painted frame.
    fn queue_reveal_dispatch(&self, stages: StageSet) {
        let window_weak = self.downgrade();
        let source = glib::idle_add_local_full(stage_priority(), move || {
            if let Some(window) = window_weak.upgrade() {
                window.run_reveal_dispatch(stages);
            }
            glib::ControlFlow::Break
        });
        self.imp().composition.runtime.borrow_mut().dispatch = Some(source);
    }

    /// Reveal `stages` in run order, each with its own span; a stage a forced
    /// reveal already ran is skipped. One dispatch reveals them all, so the
    /// content, the sidebar and the properties panel appear in one frame
    /// (`shorten-window-content-fill-in` D2).
    fn run_reveal_dispatch(&self, stages: StageSet) {
        self.imp().composition.runtime.borrow_mut().dispatch = None;
        for stage in stages.iter() {
            // Checked per stage: a reveal's notifications may re-enter and
            // tear the window down mid-dispatch.
            let newly = {
                let mut runtime = self.imp().composition.runtime.borrow_mut();
                !runtime.torn_down
                    && runtime
                        .plan
                        .as_mut()
                        .is_some_and(|plan| plan.mark_done(stage))
            };
            if newly {
                let start_us = construction_spans::now_us();
                self.reveal_stage(stage);
                construction_spans::emit(stage.span_name(), start_us, construction_spans::now_us());
            }
        }
        // The frame showing these stages (or, when a forced reveal ran them
        // first, the next frame) decides what follows.
        self.queue_draw();
    }

    /// Make one stage's staged surface visible.
    fn reveal_stage(&self, stage: CompositionStage) {
        let imp = self.imp();
        match stage {
            CompositionStage::Content => {
                // The content box was opaque only to cover the staged stack;
                // the editor's background opacity needs it transparent.
                imp.content_box.remove_css_class("shell-chrome-opaque");
                imp.content_stack.set_visible(true);
                let deferred =
                    std::mem::take(&mut imp.composition.runtime.borrow_mut().after_content);
                for work in deferred {
                    work(self);
                }
                self.queue_activation_turn();
            }
            CompositionStage::Workspace => imp.sidebar.set_visible(true),
            CompositionStage::Properties => imp.properties_panel.set_visible(true),
            _ => {}
        }
    }

    /// The `collapse_to_one_dispatch` test policy: every scheduled reveal in
    /// stage C itself, for bisecting.
    fn reveal_every_scheduled_stage_now(&self) {
        let stages = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            let Some(plan) = runtime.plan.as_mut() else {
                return;
            };
            let stages: Vec<_> = plan.pending().iter().filter(|s| s.is_reveal()).collect();
            for stage in &stages {
                plan.mark_done(*stage);
            }
            stages
        };
        for stage in stages {
            self.reveal_stage(stage);
        }
    }

    fn complete_composition(&self) {
        let origin_us = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            if runtime.complete {
                return;
            }
            runtime.complete = true;
            runtime.complete_us = Some(construction_spans::now_us());
            runtime.largest_dispatch_us =
                construction_spans::largest_dispatch_since_us(runtime.origin_us);
            runtime.origin_us
        };
        construction_spans::emit(
            "composition_complete",
            origin_us,
            construction_spans::now_us(),
        );
        self.release_composition_frame_handler_when_done();
    }

    /// Disconnect the frame handler once composition completed and the
    /// activation's shown frame, if one is awaited, was stamped.
    fn release_composition_frame_handler_when_done(&self) {
        let frame = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            if !runtime.complete || runtime.activation_shown.pending() {
                return;
            }
            std::mem::take(&mut runtime.frame_handler)
        };
        frame.clear();
    }

    // --- Activation opens in bounded turns ---------------------------------

    fn queue_activation_turn(&self) {
        let queue = {
            let runtime = self.imp().composition.runtime.borrow();
            !runtime.torn_down
                && runtime.activation_turn.is_none()
                && !runtime.activation.is_empty()
        };
        if !queue {
            return;
        }
        let window_weak = self.downgrade();
        let source = glib::idle_add_local_full(glib::Priority::DEFAULT_IDLE, move || {
            if let Some(window) = window_weak.upgrade() {
                window.run_activation_turn();
            }
            glib::ControlFlow::Break
        });
        self.imp().composition.runtime.borrow_mut().activation_turn = Some(source);
    }

    /// Open at most one session-restore page turn of activation files.
    fn run_activation_turn(&self) {
        let (files, more) = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            runtime.activation_turn = None;
            if runtime.torn_down {
                return;
            }
            let take = activation_opens_this_turn(runtime.activation.len());
            let files: Vec<_> = runtime.activation.drain(..take).collect();
            (files, !runtime.activation.is_empty())
        };
        let mut opened_here = self
            .imp()
            .composition
            .runtime
            .borrow()
            .activation_opened_here;
        for file in &files {
            if let Some(path) = file.path() {
                opened_here |= self.open_document_from_activation(&path);
            } else {
                self.report_unsupported_open_file(file);
            }
        }
        // The strip followed the queue; a turn whose files added no page
        // (a remote file, a path another window owns) must not leave it shown.
        crate::ui::responsiveness_probe::span("activation_tab_bar", || {
            self.sync_tab_bar_visibility();
        });
        if more {
            self.imp()
                .composition
                .runtime
                .borrow_mut()
                .activation_opened_here = opened_here;
            self.queue_activation_turn();
            return;
        }
        let (deferred, awaits_shown) = {
            let mut runtime = self.imp().composition.runtime.borrow_mut();
            runtime.activation_opened_here = false;
            let awaits_shown = runtime.activation_shown == ActivationShown::Awaiting;
            if awaits_shown {
                runtime.activation_shown = ActivationShown::Drained;
            }
            (std::mem::take(&mut runtime.after_activation), awaits_shown)
        };
        if awaits_shown {
            // The next mapped frame shows the opened files' tabs; make sure one
            // runs even when the turn changed nothing that queues a redraw.
            self.queue_draw();
        }
        for work in deferred {
            work(self);
        }
        if opened_here {
            // The opened document takes the keyboard from GTK's initial focus
            // (`investigate-first-keys-without-frames`) when one of the turns
            // added or selected a page in this window (not when another window
            // owned the path and was presented instead).
            self.hand_focus_to_opened_document();
        } else {
            // No handoff follows: an alert held back while the opens were
            // queued is announced now (`opened_document_focus_pending`).
            self.render_notifications();
        }
        if !files.is_empty() && !self.is_active() {
            // The window is raised once its activation finished, as the
            // pre-composition `open` handler did after opening its files.
            // Only when it is not the active window already: on Wayland
            // `gtk_window_present` of a mapped window blocks the GTK thread
            // until the compositor answers an xdg-activation token request
            // (`gdk_wayland_toplevel_focus`), so a busy compositor's latency
            // landed in this dispatch (35–52 ms with no LushText span after
            // the second open of `install/100000000`, review of
            // `defer-background-tab-layout`), to raise a window already raised.
            crate::ui::responsiveness_probe::span("activation_present", || self.present());
        }
    }
}

/// Keep a revealer's child invisible whenever the revealer conceals it
/// (design D2): a concealed vertical-slide revealer measures a visible child
/// horizontally at full scale (ledger A49), so the hidden surfaces cost the
/// first frame nothing only while their child is invisible.
///
/// The child becomes visible as `reveal-child` turns true (inside the setter,
/// before the transition's first frame), and invisible again once the
/// revealer reports the child concealed. Accessibility is unchanged: each
/// surface keeps the accessible name its template and `ui::accessibility`
/// gave it in stage C, and a concealed child is absent from the accessibility
/// tree, as it was when it was only zero-height (design D6). Dismissal and
/// focus restoration stay the surfaces' own (`transient_dismissal`).
pub(crate) fn conceal_revealed_child_while_hidden(revealer: &gtk4::Revealer) {
    if let Some(child) = revealer.child()
        && !revealer.reveals_child()
    {
        child.set_visible(false);
    }
    revealer.connect_reveal_child_notify(|revealer| {
        if revealer.reveals_child()
            && let Some(child) = revealer.child()
        {
            child.set_visible(true);
        }
    });
    revealer.connect_child_revealed_notify(|revealer| {
        if !revealer.reveals_child()
            && !revealer.is_child_revealed()
            && let Some(child) = revealer.child()
        {
            child.set_visible(false);
        }
    });
}
