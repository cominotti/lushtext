// SPDX-License-Identifier: GPL-3.0-or-later

//! Application root for startup, activation, app actions, and D-Bus ownership.
//!
//! The public wrapper is a Libadwaita application subclass. Its private
//! implementation owns process-wide registrations that must follow the
//! `GApplication` lifecycle, including the read-only automation object.

use crate::config;
use crate::ui::preferences::LushtextPreferences;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::gio;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use lushtext_model::automation::{AutomationWorkflowEventsSnapshot, AutomationWorkflowObservation};
use std::cell::RefCell;

/// App action name for the workspace-wide hidden-file view mode.
pub const SHOW_HIDDEN_FILES_ACTION: &str = "show-hidden-files";

/// Register a boolean-stateful toggle action whose state is one GSettings key.
///
/// Activation flips the key, `change-state` writes the requested value, and
/// external key writes flow back into the action, so a menu check item, an
/// accelerator, a Preferences switch, and D-Bus automation all observe one
/// value. Shared by the application (`app.show-hidden-files`) and the window
/// (`win.toggle-minimap`), which layers its own announcement on top.
pub(crate) fn register_boolean_setting_toggle_action(
    map: &impl IsA<gio::ActionMap>,
    settings: &gio::Settings,
    action_name: &'static str,
    settings_key: &'static str,
) -> gio::SimpleAction {
    let initial = settings.boolean(settings_key);
    let action = gio::SimpleAction::new_stateful(action_name, None, &initial.to_variant());
    {
        action.connect_activate(move |action, _| {
            let current = action
                .state()
                .and_then(|state| state.get::<bool>())
                .unwrap_or(false);
            action.change_state(&(!current).to_variant());
        });
        action.connect_change_state(move |action, state| {
            let Some(state) = state else { return };
            let Some(enabled) = state.get::<bool>() else {
                tracing::error!("{action_name}: expected bool state");
                return;
            };
            action.set_state(&enabled.to_variant());
            crate::ui::settings_writes::set_boolean(settings_key, enabled);
        });
    }
    crate::ui::settings_writes::connect_changed_for(
        &action,
        settings_key,
        move |action, settings| {
            action.set_state(&settings.boolean(settings_key).to_variant());
        },
    );
    map.add_action(&action);
    action
}

mod imp {
    use crate::ui::automation::AutomationRegistration;
    use crate::ui::window::PendingWindowRequest;
    use crate::ui::window::SetAsideReviewState;
    use gtk4::gio;
    use gtk4::prelude::*;
    use libadwaita::subclass::prelude::*;
    use lushtext_model::automation::AutomationWorkflowEventLog;
    use lushtext_services::persistence::instance_lock::{
        self, InstanceLockError, ProcessInstanceLockGuard,
        policy::{LockAttemptOutcome, StartupLockAction, StartupPhase, evaluate_startup_lock},
    };
    use lushtext_services::persistence::json_store;
    use std::cell::{Cell, RefCell};
    use std::ops::ControlFlow;

    /// Single-instance advisory lock lifecycle owned by the application singleton.
    #[derive(Default)]
    pub(crate) enum InstanceLockState {
        #[default]
        Unacquired,
        Held(
            #[expect(dead_code, reason = "held purely for RAII lock lifetime")]
            ProcessInstanceLockGuard,
        ),
        Refused,
    }

    /// Primary-instance resources spanning `dbus_register` / `startup` / `shutdown`
    /// / `dbus_unregister`.
    #[derive(Default)]
    pub(crate) struct PrimaryLifecycleState {
        pub(crate) automation_registration: Option<AutomationRegistration>,
        pub(crate) instance_lock: InstanceLockState,
    }

    /// Private GObject implementation for the application singleton.
    ///
    /// GLib stores instance state here while the public wrapper below exposes
    /// the reference-counted application API used by the rest of the app.
    #[derive(Default)]
    pub struct LushtextApplication {
        /// Active automation D-Bus registration and exclusive `.instance.lock`
        /// guard for the primary instance's lifetime.
        pub(crate) primary: RefCell<PrimaryLifecycleState>,
        /// Bounded workflow events observed by the read-only automation adapter.
        ///
        /// The app owns this instead of individual windows so a D-Bus client can
        /// poll one process-level event stream across window recreation.
        /// `RefCell` keeps mutation local to the GTK main context despite
        /// GObject callbacks exposing only shared `&self`.
        pub automation_workflow_events: RefCell<AutomationWorkflowEventLog>,
        /// The set-aside retention notice's in-memory rate limit and the
        /// review-done flag. Never persisted (`ui/window/set_aside_review.rs`).
        pub set_aside_review: Cell<SetAsideReviewState>,
        /// The window `open` or `activate` asked for and stage C has not
        /// constructed yet (`ui/window/composition/`), holding the application.
        pub(crate) pending_window: RefCell<Option<PendingWindowRequest>>,
    }

    impl LushtextApplication {
        fn lock_refused(&self) -> bool {
            matches!(
                self.primary.borrow().instance_lock,
                InstanceLockState::Refused
            )
        }
    }

    // ObjectSubclass registers this Rust struct with GLib's runtime type
    // system. NAME becomes the GType identifier and ParentType declares that
    // this application extends Libadwaita's Application class.
    #[glib::object_subclass]
    impl ObjectSubclass for LushtextApplication {
        const NAME: &str = "LushtextApplication";
        type Type = super::LushtextApplication;
        type ParentType = libadwaita::Application;
    }

    impl ObjectImpl for LushtextApplication {}

    impl ApplicationImpl for LushtextApplication {
        fn local_command_line(
            &self,
            arguments: &mut gio::subclass::ArgumentList,
        ) -> ControlFlow<glib::ExitCode> {
            let flow = self.parent_local_command_line(arguments);
            if self.lock_refused() {
                return ControlFlow::Break(glib::ExitCode::FAILURE);
            }
            flow
        }

        fn startup(&self) {
            let toolkit_start_us = crate::ui::construction_spans::now_us();
            self.parent_startup();
            let toolkit_end_us = crate::ui::construction_spans::now_us();

            let data_dir = json_store::data_dir();
            let (outcome, guard) = match instance_lock::acquire_for_process(&data_dir) {
                Ok(guard) => (LockAttemptOutcome::Acquired, Some(guard)),
                Err(err @ InstanceLockError::AlreadyLocked { .. }) => {
                    tracing::error!("refusing startup: {err}");
                    eprintln!("LushText cannot start: {err}");
                    (LockAttemptOutcome::RefusedAlreadyLocked, None)
                }
                Err(err @ InstanceLockError::Io { .. }) => {
                    tracing::error!("refusing startup: {err}");
                    eprintln!("LushText cannot start: {err}");
                    (LockAttemptOutcome::RefusedIoError, None)
                }
            };
            if let (StartupLockAction::ProceedWithPersistence, Some(guard)) = (
                evaluate_startup_lock(StartupPhase::PostDbusPrimary, Some(outcome)),
                guard,
            ) {
                self.primary.borrow_mut().instance_lock = InstanceLockState::Held(guard);
            } else {
                self.primary.borrow_mut().instance_lock = InstanceLockState::Refused;
                return;
            }

            // Smoke-only instrumentation: an empty function in shipped builds.
            crate::ui::responsiveness_probe::install(&*self.obj());
            crate::ui::theme::load_css();
            crate::ui::theme::register_app_icons();
            crate::ui::theme::register_sourceview_style_schemes();
            // The language catalog loads the language list on a worker while
            // the window is constructed (`bound-post-open-settle`, R3).
            crate::ui::language_catalog::start();
            // Whether an assistive technology listens (asynchronous): a
            // hidden tab's view swaps buffers only while none does.
            crate::ui::at_listeners::start();

            // Apply persisted color scheme before any window is created so
            // the first paint uses the correct theme.
            let settings = crate::ui::settings_writes::shared();
            let scheme = settings.string(crate::config::keys::COLOR_SCHEME);
            let color_scheme = crate::ui::window::parse_color_scheme(scheme.as_str());
            libadwaita::StyleManager::default().set_color_scheme(color_scheme);
            crate::ui::construction_spans::record_startup(
                toolkit_start_us,
                toolkit_end_us,
                crate::ui::construction_spans::now_us(),
            );
        }

        fn shutdown(&self) {
            if self.lock_refused() {
                self.parent_shutdown();
                return;
            }
            // A quit before stage C constructed the requested window drops the
            // request and its hold.
            self.obj().drop_pending_window_request();
            // Backstop for exits that close no window through its confirmed
            // close (`app.quit` with no window yet, the session ending): persist the settings
            // writer's pending values before the process goes.
            crate::ui::settings_writes::flush_now();
            self.parent_shutdown();
            self.primary.borrow_mut().instance_lock = InstanceLockState::Unacquired;
        }

        fn dbus_register(
            &self,
            connection: &gio::DBusConnection,
            object_path: &str,
        ) -> Result<(), glib::Error> {
            // GApplication calls this after owning its session-bus name. Export
            // the automation child object on the same connection so tools can
            // discover it under the normal application object path.
            self.parent_dbus_register(connection, object_path)?;
            let registration =
                crate::ui::automation::register(&self.obj(), connection, object_path)?;
            self.primary.borrow_mut().automation_registration = Some(registration);
            Ok(())
        }

        fn dbus_unregister(&self, connection: &gio::DBusConnection, object_path: &str) {
            // Unregister the child object before the parent releases its D-Bus
            // object, keeping the exported object tree internally consistent.
            if let Some(registration) = self.primary.borrow_mut().automation_registration.take() {
                registration.unregister();
            }
            self.parent_dbus_unregister(connection, object_path);
        }

        fn activate(&self) {
            if self.lock_refused() {
                return;
            }
            // Record the request and return: the window is composed in bounded
            // dispatches from the main loop (`ui/window/composition/`). With a
            // window already composed, it is presented.
            crate::ui::window::request_window(&self.obj(), Vec::new());
        }

        fn open(&self, files: &[gio::File], _hint: &str) {
            if self.lock_refused() {
                return;
            }
            // As `activate`, carrying the files; they open in bounded turns
            // once the window's content stage has run, or at once in a window
            // that already has.
            crate::ui::window::request_window(&self.obj(), files.to_vec());
        }
    }

    impl GtkApplicationImpl for LushtextApplication {}
    impl AdwApplicationImpl for LushtextApplication {}
}

// glib::wrapper! generates the public reference-counted GObject wrapper for
// the private imp::LushtextApplication. The @extends chain records the GTK
// class hierarchy, and @implements lists supported GIO interfaces.
glib::wrapper! {
    /// Libadwaita application wrapper that owns startup, activation, CLI open, and app actions.
    pub struct LushtextApplication(ObjectSubclass<imp::LushtextApplication>)
        @extends libadwaita::Application, gtk4::Application, gio::Application,
        @implements gio::ActionMap, gio::ActionGroup;
}

impl LushtextApplication {
    /// Create the production application with the configured app id.
    #[must_use]
    pub fn new() -> Self {
        Self::new_with_application_id(config::APP_ID)
    }

    /// Create an application with a caller-provided id for isolated widget tests.
    #[must_use]
    pub fn new_with_application_id(application_id: &str) -> Self {
        let app: Self = glib::Object::builder()
            .property("application-id", application_id)
            .property("resource-base-path", config::RESOURCE_BASE_PATH)
            .property("flags", gio::ApplicationFlags::HANDLES_OPEN)
            .build();

        app.setup_actions();
        app
    }

    /// `app.quit` (Ctrl+Q): close every window through its own close
    /// confirmation and close-safety path, so quitting with modified documents
    /// or held typed text asks first, exactly as closing each window does. The
    /// process ends when the last window is destroyed. `quit()` itself would
    /// skip `close_request`, the Save Changes dialog, and the draft and
    /// session flush.
    pub fn request_quit(&self) {
        self.drop_pending_window_request();
        let windows: Vec<crate::ui::window::LushtextWindow> = self
            .windows()
            .into_iter()
            .filter_map(|window| window.downcast().ok())
            .collect();
        if windows.is_empty() {
            self.quit();
            return;
        }
        for window in windows {
            window.close();
        }
    }

    /// Install app-level actions and accelerators available before a window owns focus.
    fn setup_actions(&self) {
        let action_quit = gio::ActionEntry::builder("quit")
            .activate(|app: &Self, _, _| app.request_quit())
            .build();

        let action_prefs = gio::ActionEntry::builder("preferences")
            .activate(|app: &Self, _, _| {
                if let Some(window) = app.active_window() {
                    let prefs = LushtextPreferences::new();
                    prefs.present(Some(&window));
                }
            })
            .build();

        let action_about = gio::ActionEntry::builder("about")
            .activate(|app: &Self, _, _| {
                if let Some(window) = app.active_window() {
                    let about = libadwaita::AboutDialog::builder()
                        .application_name("LushText")
                        .application_icon("dev.cominotti.lushtext")
                        .developer_name("Danilo Cominotti")
                        .version(config::VERSION)
                        .license_type(gtk4::License::Gpl30)
                        .website("https://github.com/cominotti/lushtext")
                        .build();
                    about.present(Some(&window));
                }
            })
            .build();

        // Opens the review surface for the drafts set-aside area. It deletes
        // nothing; it only stops this process's retention notice.
        let action_review_preserved_drafts = gio::ActionEntry::builder("review-preserved-drafts")
            .activate(|app: &Self, _, _| {
                if let Some(window) = app.active_window() {
                    app.update_set_aside_review_state(|state| state.reviewed = true);
                    let prefs = LushtextPreferences::new();
                    prefs.show_preserved_drafts();
                    prefs.present(Some(&window));
                }
            })
            .build();

        self.add_action_entries([
            action_quit,
            action_prefs,
            action_review_preserved_drafts,
            action_about,
        ]);
        self.set_accels_for_action("app.quit", &["<Control>q"]);

        // Workspace-wide hidden-file visibility. Registered here rather than in
        // the window accelerator table because the setting is global and every
        // window's menu item must agree.
        let settings = crate::ui::settings_writes::shared();
        register_boolean_setting_toggle_action(
            self,
            &settings,
            SHOW_HIDDEN_FILES_ACTION,
            config::keys::WORKSPACE_SHOW_HIDDEN_FILES,
        );
        self.set_accels_for_action(
            &format!("app.{SHOW_HIDDEN_FILES_ACTION}"),
            &["<Control><Shift>h"],
        );
    }

    /// This process's set-aside review state: the retention notice's
    /// in-memory rate limit, the review-done flag, and how many notices were
    /// published.
    #[must_use]
    pub fn set_aside_review_state(&self) -> crate::ui::window::SetAsideReviewState {
        self.imp().set_aside_review.get()
    }

    /// How many files the window request stage C has not constructed yet
    /// carries, or `None` when no request is pending: the observable half of
    /// the request `open` and `activate` record (`ui/window/composition/`).
    #[must_use]
    pub fn pending_window_file_count(&self) -> Option<usize> {
        self.imp()
            .pending_window
            .borrow()
            .as_ref()
            .map(crate::ui::window::PendingWindowRequest::file_count)
    }

    /// Drop the window request stage C has not constructed yet, and its
    /// application hold: a quit before the window exists (`shutdown`).
    pub fn drop_pending_window_request(&self) {
        crate::ui::window::drop_pending_window_request(self);
    }

    /// The window request stage C has not constructed yet, if any.
    pub(crate) fn pending_window_request(
        &self,
    ) -> &RefCell<Option<crate::ui::window::PendingWindowRequest>> {
        &self.imp().pending_window
    }

    /// Change this process's set-aside review state in place.
    pub(crate) fn update_set_aside_review_state(
        &self,
        change: impl FnOnce(&mut crate::ui::window::SetAsideReviewState),
    ) {
        self.imp().set_aside_review.update(|mut state| {
            change(&mut state);
            state
        });
    }

    /// Record current workflow observations and return the bounded event stream.
    ///
    /// This mutates only the process-level diagnostic log behind a `RefCell`;
    /// it does not change user-visible GTK state or persisted data.
    pub(crate) fn observe_automation_workflows(
        &self,
        observations: impl IntoIterator<Item = AutomationWorkflowObservation>,
    ) -> AutomationWorkflowEventsSnapshot {
        let mut events = self.imp().automation_workflow_events.borrow_mut();
        events.observe(observations);
        events.snapshot()
    }
}

impl Default for LushtextApplication {
    fn default() -> Self {
        Self::new()
    }
}
