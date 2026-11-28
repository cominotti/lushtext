// SPDX-License-Identifier: MIT OR Apache-2.0

//! Headless GTK proof harness helpers for gtk-rs applications.
//!
//! This crate owns the reusable mechanics of a widget-test harness:
//! the private headless session (the [`session`] module: bus, private system
//! bus, compositor, quiet media and the runtime guard), per-test child process isolation (with
//! harness-owned per-test temporary directories),
//! filter/list handling, bounded retry reporting, and GLib main-loop wait
//! helpers. Consumer applications keep their own GTK initialization, resource
//! registration, fixture setup, and test registry generation.
//!
//! GTK Lush crates remain independently adoptable leaf crates. They do not own
//! GTK control flow, define a view DSL, add a state/message framework, depend
//! on another GTK Lush crate, or replace Libadwaita adaptive behavior.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::fmt;
use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe};
use std::process::{Command, ExitCode, ExitStatus};
use std::time::{Duration, Instant};

pub mod scratch;
pub mod session;

pub use scratch::{PidlessEntries, owner_uid, release_session_runtime_path, sweep_stale_scratch};

/// Exit code used when the harness itself or a child test fails.
///
/// Rust's default test harness exits with `101` for test failure. Reusing that
/// value keeps custom harness failures familiar to cargo, CI, and developers.
pub const TEST_FAILURE_EXIT_CODE: u8 = 101;

/// Exit code used when host compositor/session tooling is unavailable.
///
/// The code follows the common test-runner convention for environment skips,
/// which lets CI and scripts distinguish an unsupported desktop host from an
/// application test failure.
pub const UNSUPPORTED_HOST_EXIT_CODE: u8 = 77;

/// Default virtual monitor geometry for headless widget-test sessions.
///
/// The size is intentionally larger than common laptop windows so wide
/// sidebars, dialogs, and editor chrome can realize without accidentally
/// entering compact layout while ordinary tests run.
pub const DEFAULT_HEADLESS_MONITOR: &str = "2560x1600";

/// Default attempts per selected test.
///
/// The first failure is retried in a fresh child process to identify one-off
/// compositor timing transients while still reporting every retry pass as
/// `FLAKY`.
pub const DEFAULT_TEST_ATTEMPTS: usize = 2;

/// Default prefix of the per-run scratch root a supervising parent owns.
///
/// See [`HarnessConfig::with_run_scratch_prefix`].
pub const DEFAULT_RUN_SCRATCH_PREFIX: &str = "gtk-lush-proof-run-";

const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(20);

/// A single test entry known to the custom widget harness.
#[derive(Clone, Copy)]
pub struct RegisteredTest {
    name: &'static str,
    test_fn: fn(),
}

impl RegisteredTest {
    /// Create a test entry from its stable display name and function pointer.
    #[must_use]
    pub const fn new(name: &'static str, test_fn: fn()) -> Self {
        Self { name, test_fn }
    }

    /// Return the stable test display name used for filtering and output.
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.name
    }

    fn run(self) {
        (self.test_fn)();
    }
}

impl fmt::Debug for RegisteredTest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RegisteredTest")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Environment contract used to detect parent and child harness phases.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HarnessConfig {
    child_test_env: &'static str,
    headless_runner_env: &'static str,
    headless_monitor_env: &'static str,
    default_headless_monitor: &'static str,
    test_attempts: usize,
    runner_label: &'static str,
    run_scratch_prefix: &'static str,
}

impl HarnessConfig {
    /// Create a harness configuration from caller-owned environment names.
    ///
    /// The environment names stay caller-owned so applications can preserve
    /// existing script and CI contracts while sharing the generic harness.
    #[must_use]
    pub const fn new(
        child_test_env: &'static str,
        headless_runner_env: &'static str,
        headless_monitor_env: &'static str,
    ) -> Self {
        Self {
            child_test_env,
            headless_runner_env,
            headless_monitor_env,
            default_headless_monitor: DEFAULT_HEADLESS_MONITOR,
            test_attempts: DEFAULT_TEST_ATTEMPTS,
            runner_label: "widget tests",
            run_scratch_prefix: DEFAULT_RUN_SCRATCH_PREFIX,
        }
    }

    /// Set the default virtual monitor geometry used by the headless session.
    #[must_use]
    pub const fn with_default_headless_monitor(mut self, monitor: &'static str) -> Self {
        self.default_headless_monitor = monitor;
        self
    }

    /// Set the number of child-process attempts per selected test.
    ///
    /// A value of zero is treated as one attempt so a misconfigured caller does
    /// not silently skip every selected test.
    #[must_use]
    pub const fn with_test_attempts(mut self, attempts: usize) -> Self {
        self.test_attempts = attempts;
        self
    }

    /// Set the human-readable label printed when relaunching headlessly.
    #[must_use]
    pub const fn with_runner_label(mut self, label: &'static str) -> Self {
        self.runner_label = label;
        self
    }

    /// Set the name prefix of the per-run scratch root in the system temp dir.
    ///
    /// The supervising parent creates one root named
    /// `<prefix><pid>-<random>` per run, gives every child attempt its own
    /// empty subdirectory as `TMPDIR`, removes that subdirectory when the
    /// child exits, and removes the root when the run ends, whether tests
    /// passed or failed. Before creating its root, the parent also sweeps
    /// roots under the same prefix, including legacy `<prefix><pid>` names,
    /// whose owning process is gone and which have been idle for an hour.
    ///
    /// Choosing the prefix an application's tests previously used for
    /// per-process directories lets that sweep reclaim what older builds
    /// leaked.
    #[must_use]
    pub const fn with_run_scratch_prefix(mut self, prefix: &'static str) -> Self {
        self.run_scratch_prefix = prefix;
        self
    }

    /// Return the name prefix of the per-run scratch root.
    #[must_use]
    pub const fn run_scratch_prefix(&self) -> &'static str {
        self.run_scratch_prefix
    }

    /// Return the environment variable that names the child test to run.
    #[must_use]
    pub const fn child_test_env(&self) -> &'static str {
        self.child_test_env
    }

    /// Return the environment variable that marks a process as headless-owned.
    #[must_use]
    pub const fn headless_runner_env(&self) -> &'static str {
        self.headless_runner_env
    }

    /// Return the environment variable that overrides virtual monitor geometry.
    #[must_use]
    pub const fn headless_monitor_env(&self) -> &'static str {
        self.headless_monitor_env
    }

    fn attempts(&self) -> usize {
        self.test_attempts.max(1)
    }
}

/// One recommended process environment setting for GTK widget tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecommendedEnvironment {
    /// Environment variable name.
    pub key: &'static str,
    /// Environment variable value.
    pub value: &'static str,
}

/// Return environment settings that callers should apply before GTK starts.
///
/// The crate returns data instead of mutating the current process so it can
/// remain `unsafe`-free. In Rust 2024, changing process environment is unsafe
/// once other threads may exist, and only the application knows that startup
/// invariant.
///
/// Every entry disables a desktop-session subsystem that the private headless
/// compositor advertises but cannot actually provide: the accessibility bus,
/// the portal service, a GPU, and — since the input-method entry landed — an
/// input method.
///
/// The [`session`] helper applies these values to `dbus-run-session` itself,
/// before the bus starts, so services the bus activates inherit them; a
/// per-test child only verifies them ([`verify_recommended_environment`]).
///
/// # Why `GTK_A11Y=test` and `ADW_DISABLE_PORTAL=1`
///
/// GTK 4 ignores `NO_AT_BRIDGE` and activates `org.a11y.Bus` from every client,
/// and Libadwaita starts `xdg-desktop-portal`, its GTK backend and the document
/// portal despite `GDK_DEBUG=no-portals`; measured, every widget session did
/// both. `GTK_A11Y=test` gives each widget a test AT context that keeps its
/// accessible properties, states and relations queryable and talks to no bus
/// (`none` would drop the context, and `gtk_test_accessible_has_property`
/// would then return false). `ADW_DISABLE_PORTAL=1` makes Libadwaita read
/// GSettings instead of the settings portal.
///
/// **A consumer must not announce through the test context.**
/// `GtkTestATContext` implements no `announce`, so `gtk_accessible_announce`
/// on a realized widget kills the test process by SIGSEGV (GTK ledger A117,
/// GTK 4.24.1 and `main`). Route announcements through one helper that skips
/// the call when the widget's AT context is a `GtkTestATContext` (LushText's
/// `ui::accessibility::announce`), and do not ask for the context under
/// `GTK_A11Y=none`, where GTK creates none.
///
/// # Why `GTK_IM_MODULE` is on this list
///
/// Mutter's headless session advertises `zwp_text_input_manager_v3`, so GTK
/// selects its Wayland input-method backend and enables the text-input protocol
/// for every focused editable. There is no input method behind it, and no user
/// typing into it — but the protocol round-trips are real, and destroying a
/// focused `GtkEntry` races them. When the compositor's next text-input event
/// arrives after the context is gone, `gtk_im_context_wayland_get_global()`
/// dereferences a stale pointer, which surfaces as
/// `gtk_widget_get_display: assertion 'GTK_IS_WIDGET (widget)' failed`, the same
/// for the display, and then a **SIGSEGV** in `wl_proxy_get_version`.
///
/// This was measured, not inferred. A suite that destroys a focused inline-rename
/// entry failed **9 of 40** isolated runs; with `gtk-im-context-simple` selected
/// it failed **0 of 30**. Three application-side orderings were tried first —
/// grabbing focus to the owning list view before unparenting, clearing the
/// window focus before unparenting, and keeping the entry alive past removal —
/// and every one was neutral or **worse**, because the dangling state lives in
/// GTK's private per-display IM global where application code cannot reach it.
///
/// Selecting the simple context is therefore the narrowest available fix and is
/// the same kind of statement the other three entries make: *this compositor is
/// not a desktop session, so do not start the client half of a desktop service
/// against it.* It is not a claim that the underlying GTK race is fixed.
#[must_use]
pub const fn recommended_pre_gtk_environment() -> [RecommendedEnvironment; 7] {
    [
        RecommendedEnvironment {
            key: "NO_AT_BRIDGE",
            value: "1",
        },
        RecommendedEnvironment {
            key: "GDK_DEBUG",
            value: "no-portals",
        },
        RecommendedEnvironment {
            key: "GTK_USE_PORTAL",
            value: "0",
        },
        RecommendedEnvironment {
            key: "GSK_RENDERER",
            value: "cairo",
        },
        RecommendedEnvironment {
            key: "GTK_IM_MODULE",
            value: "gtk-im-context-simple",
        },
        RecommendedEnvironment {
            key: "GTK_A11Y",
            value: "test",
        },
        RecommendedEnvironment {
            key: "ADW_DISABLE_PORTAL",
            value: "1",
        },
    ]
}

/// Run a custom GTK widget-test harness over registered tests.
///
/// The parent process relaunches into a private headless compositor unless the
/// configured runner environment variable is already present. Inside the
/// headless session, the parent process lists or filters tests, then spawns a
/// fresh child process for each selected test. A child runs only inside the
/// session helper's inner stage (`session::SESSION_ACTIVE_ENV`) and with the
/// recommended environment; otherwise it fails before GTK initializes.
// A message, not a bare `#[must_use]`: `ExitCode` is itself `#[must_use]` on
// newer std (Clippy's `double_must_use`), but not on every toolchain this crate
// supports, and the message says what the caller owes.
#[must_use = "return the exit code from `main`, or the harness result is lost"]
pub fn run_registered_tests(
    tests: &[RegisteredTest],
    config: &HarnessConfig,
    args: &[String],
) -> ExitCode {
    if let Some(code) = session::run_inner_stage_if_requested() {
        return code;
    }
    let selection = TestSelection::from_args(args);
    if !selection.list_mode && std::env::var_os(config.headless_runner_env()).is_none() {
        return run_under_headless_compositor(config, args);
    }

    if let Ok(test_name) = std::env::var(config.child_test_env()) {
        if let Err(outside) = verify_inside_session_in(|key| std::env::var_os(key).is_some()) {
            eprintln!("{test_name}: {outside}");
            return ExitCode::from(TEST_FAILURE_EXIT_CODE);
        }
        if let Err(missing) = verify_recommended_environment() {
            eprintln!(
                "{missing}: the per-test child expects the session launcher to set it \
                 before the bus starts (gtk_lush_proof_harness::session)"
            );
            return ExitCode::from(TEST_FAILURE_EXIT_CODE);
        }
        return run_single_test(tests, &test_name);
    }

    let selected = select_tests(tests, &selection);
    if selection.list_mode {
        return list_tests(&selected, selection.terse_list);
    }

    run_selected_tests(&selected, config, args)
}

fn run_under_headless_compositor(config: &HarnessConfig, args: &[String]) -> ExitCode {
    let monitor = std::env::var(config.headless_monitor_env())
        .unwrap_or_else(|_| config.default_headless_monitor.to_string());
    let Ok(current_exe) = session::own_executable() else {
        eprintln!("failed to find current test executable for headless relaunch");
        return ExitCode::from(TEST_FAILURE_EXIT_CODE);
    };

    eprintln!(
        "running {} in a private headless session ({monitor}, profile {}); \
         live desktop display is not used",
        config.runner_label,
        session::profiles::WIDGET.name
    );

    let mut command = vec![current_exe.into_os_string()];
    command.extend(args.iter().map(std::ffi::OsString::from));
    let options =
        session::SessionOptions::from_profile(session::profiles::WIDGET).with_monitor(monitor);
    session::run_under_compositor(
        &options,
        &command,
        &[
            ("GDK_BACKEND", "wayland"),
            (config.headless_runner_env(), "1"),
        ],
        &["DISPLAY", "WAYLAND_DISPLAY"],
    )
}

/// Check that the recommended environment is in place, as the session
/// launcher sets it; `Err` names the first variable that is missing or wrong.
///
/// Only a per-test child calls this: list mode and the relaunching parent run
/// outside the session by design. A caller's `GSK_RENDERER` is accepted
/// whatever its value, and `GTK_A11Y` accepts `test` or `none`.
///
/// # Errors
///
/// Returns the name of the first variable that does not hold its value.
pub fn verify_recommended_environment() -> Result<(), String> {
    verify_recommended_environment_in(|key| std::env::var(key).ok())
}

/// `Err` unless this process runs inside the session helper's inner stage,
/// the only place that sets `session::SESSION_ACTIVE_ENV`: a per-test child
/// started any other way (the runner variable set by hand in a desktop
/// shell) would show its widgets on the caller's display, so it runs nothing.
fn verify_inside_session_in(is_set: impl Fn(&str) -> bool) -> Result<(), String> {
    if is_set(session::SESSION_ACTIVE_ENV) {
        Ok(())
    } else {
        Err(format!(
            "{} is not set: a per-test child runs only inside the private headless \
             session (gtk_lush_proof_harness::session), never on the caller's display",
            session::SESSION_ACTIVE_ENV
        ))
    }
}

/// [`verify_recommended_environment`] over any variable lookup.
fn verify_recommended_environment_in(
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<(), String> {
    for setting in recommended_pre_gtk_environment() {
        let value = lookup(setting.key);
        let accepted = match setting.key {
            "GSK_RENDERER" => value.is_some(),
            "GTK_A11Y" => session::verdict::gtk_a11y_value_is_accepted(value.as_deref()),
            _ => value.as_deref() == Some(setting.value),
        };
        if !accepted {
            return Err(format!(
                "{}={} is not set (found {value:?})",
                setting.key, setting.value
            ));
        }
    }
    Ok(())
}

fn list_tests(selected: &[RegisteredTest], terse_list: bool) -> ExitCode {
    for test in selected {
        println!("{}: test", test.name());
    }
    if !terse_list {
        println!("\n{} tests, 0 benchmarks", selected.len());
    }
    ExitCode::SUCCESS
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum AttemptOutcome {
    Passed,
    Failed(i32),
    UnsupportedHost,
    SessionHygiene,
    Signal(Option<i32>),
    SpawnError(String),
}

impl AttemptOutcome {
    fn from_io_result(result: io::Result<ExitStatus>) -> Self {
        match result {
            Ok(status) if status.success() => Self::Passed,
            Ok(status) => {
                if let Some(code) = status.code() {
                    if code == i32::from(UNSUPPORTED_HOST_EXIT_CODE) {
                        Self::UnsupportedHost
                    } else if code == i32::from(session::SESSION_HYGIENE_EXIT_CODE) {
                        Self::SessionHygiene
                    } else {
                        Self::Failed(code)
                    }
                } else {
                    #[cfg(unix)]
                    let signal = {
                        use std::os::unix::process::ExitStatusExt;
                        status.signal()
                    };
                    #[cfg(not(unix))]
                    let signal = None;
                    Self::Signal(signal)
                }
            }
            Err(error) => Self::SpawnError(error.to_string()),
        }
    }

    const fn should_abort_retries(&self) -> bool {
        matches!(
            self,
            Self::UnsupportedHost | Self::SessionHygiene | Self::Signal(_) | Self::SpawnError(_)
        )
    }

    fn failure_label(&self) -> String {
        match self {
            Self::UnsupportedHost => {
                format!("FAILED (unsupported host, exit {UNSUPPORTED_HOST_EXIT_CODE})")
            }
            Self::SessionHygiene => {
                format!(
                    "FAILED (session hygiene violation, exit {})",
                    session::SESSION_HYGIENE_EXIT_CODE
                )
            }
            Self::Signal(Some(sig)) => format!("FAILED (killed by signal {sig})"),
            Self::Signal(None) => "FAILED (killed by signal)".to_string(),
            Self::SpawnError(error) => format!("FAILED (spawn error: {error})"),
            Self::Failed(code) => format!("FAILED (exit {code})"),
            Self::Passed => "ok".to_string(),
        }
    }
}

fn run_selected_tests(
    selected: &[RegisteredTest],
    config: &HarnessConfig,
    args: &[String],
) -> ExitCode {
    let Ok(current_exe) = session::own_executable() else {
        eprintln!("failed to find current test executable for child test run");
        return ExitCode::from(TEST_FAILURE_EXIT_CODE);
    };
    // Dropped on every return below, which removes whatever the children left.
    let mut run_scratch = match scratch::RunScratch::create(config.run_scratch_prefix()) {
        Ok(scratch) => scratch,
        Err(error) => {
            eprintln!("failed to create the per-run widget-test scratch root: {error}");
            return ExitCode::from(TEST_FAILURE_EXIT_CODE);
        }
    };
    let mut stdout = io::stdout();
    let mut stderr = io::stderr();
    run_selected_tests_with(
        selected,
        config,
        &mut |test_name, _attempt| {
            let attempt_dir = match run_scratch.attempt_dir() {
                Ok(dir) => dir,
                Err(error) => {
                    return AttemptOutcome::SpawnError(format!(
                        "failed to create a widget-test scratch directory: {error}"
                    ));
                }
            };
            let status = Command::new(&current_exe)
                .env(config.child_test_env(), test_name)
                .env(config.headless_runner_env(), "1")
                .env("TMPDIR", &attempt_dir)
                .args(args)
                .status();
            scratch::RunScratch::release_attempt(&attempt_dir);
            AttemptOutcome::from_io_result(status)
        },
        &mut stdout,
        &mut stderr,
    )
}

fn run_selected_tests_with(
    selected: &[RegisteredTest],
    config: &HarnessConfig,
    run_attempt: &mut impl FnMut(&'static str, usize) -> AttemptOutcome,
    stdout: &mut impl Write,
    stderr: &mut impl Write,
) -> ExitCode {
    let _ = writeln!(stdout, "running {} tests", selected.len());

    let mut failed = Vec::new();
    let mut flaky = Vec::new();
    let mut saw_session_hygiene = false;
    let mut saw_unsupported_host = false;
    let mut saw_other_failure = false;

    for test in selected {
        let _ = write!(stdout, "test {} ... ", test.name());
        let _ = stdout.flush();

        let mut passed_on = None;
        let mut last_outcome = AttemptOutcome::Failed(i32::from(TEST_FAILURE_EXIT_CODE));
        for attempt in 1..=config.attempts() {
            let outcome = run_attempt(test.name(), attempt);
            match outcome {
                AttemptOutcome::Passed => {
                    passed_on = Some(attempt);
                    break;
                }
                ref abort if abort.should_abort_retries() => {
                    last_outcome = outcome;
                    break;
                }
                other => {
                    last_outcome = other;
                }
            }
        }

        match passed_on {
            Some(1) => {
                let _ = writeln!(stdout, "ok");
            }
            Some(attempt) => {
                let _ = writeln!(stdout, "ok (FLAKY: passed on attempt {attempt})");
                flaky.push(test.name());
            }
            None => {
                match last_outcome {
                    AttemptOutcome::SessionHygiene => saw_session_hygiene = true,
                    AttemptOutcome::UnsupportedHost => saw_unsupported_host = true,
                    _ => saw_other_failure = true,
                }
                let _ = writeln!(stdout, "{}", last_outcome.failure_label());
                failed.push(test.name());
            }
        }
    }

    report_flakes_to(&flaky, stderr);
    let summary_exit = report_result_to(&failed, flaky.len(), stdout);
    if saw_session_hygiene {
        ExitCode::from(session::SESSION_HYGIENE_EXIT_CODE)
    } else if saw_unsupported_host && !saw_other_failure {
        ExitCode::from(UNSUPPORTED_HOST_EXIT_CODE)
    } else {
        summary_exit
    }
}

fn report_flakes_to(flaky: &[&'static str], stderr: &mut impl Write) {
    if flaky.is_empty() {
        return;
    }

    let _ = writeln!(
        stderr,
        "\nFLAKY SUMMARY: {} widget test(s) passed only on retry - investigate and fix the root cause:",
        flaky.len()
    );
    for name in flaky {
        let _ = writeln!(stderr, "    FLAKY: {name}");
    }
}

fn report_result_to(
    failed: &[&'static str],
    flaky_count: usize,
    stdout: &mut impl Write,
) -> ExitCode {
    if failed.is_empty() {
        if flaky_count == 0 {
            let _ = writeln!(stdout, "\ntest result: ok. all tests passed");
        } else {
            let _ = writeln!(
                stdout,
                "\ntest result: ok. all tests passed ({flaky_count} flaky on retry)"
            );
        }
        return ExitCode::SUCCESS;
    }

    let _ = writeln!(stdout, "\nfailures:");
    for name in failed {
        let _ = writeln!(stdout, "    {name}");
    }
    let _ = writeln!(stdout, "\ntest result: FAILED. {} failed", failed.len());
    ExitCode::from(TEST_FAILURE_EXIT_CODE)
}

fn run_single_test(tests: &[RegisteredTest], name: &str) -> ExitCode {
    let Some(test) = tests.iter().copied().find(|test| test.name() == name) else {
        eprintln!("unknown widget test: {name}");
        return ExitCode::from(TEST_FAILURE_EXIT_CODE);
    };

    let result = panic::catch_unwind(AssertUnwindSafe(|| test.run()));
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(TEST_FAILURE_EXIT_CODE)
    }
}

#[derive(Debug, Eq, PartialEq)]
struct TestSelection {
    list_mode: bool,
    terse_list: bool,
    exact: bool,
    skip_filters: Vec<String>,
    name_filters: Vec<String>,
}

impl TestSelection {
    fn from_args(args: &[String]) -> Self {
        let mut list_mode = false;
        let mut terse_list = false;
        let mut exact = false;
        let mut skip_filters = Vec::new();
        let mut name_filters = Vec::new();
        let mut positional_only = false;
        let mut index = 0;

        while index < args.len() {
            let arg = &args[index];
            if positional_only {
                name_filters.push(arg.clone());
                index += 1;
                continue;
            }
            if arg == "--" {
                positional_only = true;
                index += 1;
                continue;
            }
            match arg.as_str() {
                "--list" => {
                    list_mode = true;
                    index += 1;
                }
                "--exact" => {
                    exact = true;
                    index += 1;
                }
                "--format" => {
                    if let Some(value) = args.get(index + 1) {
                        terse_list = value == "terse";
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
                "--skip" => {
                    if let Some(value) = args.get(index + 1) {
                        skip_filters.push(value.clone());
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
                "--test-threads" | "--color" | "--logfile" | "-Z" => {
                    index += if index + 1 < args.len() { 2 } else { 1 };
                }
                _ if arg.starts_with("--format=") => {
                    terse_list = arg.strip_prefix("--format=") == Some("terse");
                    index += 1;
                }
                _ if arg.starts_with("--skip=") => {
                    if let Some(value) = arg.strip_prefix("--skip=") {
                        skip_filters.push(value.to_string());
                    }
                    index += 1;
                }
                _ if arg.starts_with('-') => {
                    index += 1;
                }
                _ => {
                    name_filters.push(arg.clone());
                    index += 1;
                }
            }
        }

        Self {
            list_mode,
            terse_list,
            exact,
            skip_filters,
            name_filters,
        }
    }
}

fn select_tests(tests: &[RegisteredTest], selection: &TestSelection) -> Vec<RegisteredTest> {
    tests
        .iter()
        .copied()
        .filter(|test| matches_filters(test.name(), selection))
        .collect()
}

fn matches_filters(name: &str, selection: &TestSelection) -> bool {
    let included = if selection.name_filters.is_empty() {
        true
    } else if selection.exact {
        selection.name_filters.iter().any(|filter| name == filter)
    } else {
        selection
            .name_filters
            .iter()
            .any(|filter| name.contains(filter))
    };

    let skipped = if selection.exact {
        selection.skip_filters.iter().any(|skip| name == skip)
    } else {
        selection
            .skip_filters
            .iter()
            .any(|skip| name.contains(skip))
    };

    included && !skipped
}

/// Run the GTK main loop until no immediate events remain.
pub fn flush_events() {
    while glib::MainContext::default().iteration(false) {}
}

/// Sleep briefly, then drain pending GTK main-loop work.
pub fn flush_after_delay(delay: Duration) {
    std::thread::sleep(delay);
    flush_events();
}

/// Poll until a predicate becomes true or the timeout expires.
///
/// Evaluates `predicate` immediately (handling `Duration::ZERO`), then on each
/// poll sleeps briefly and drains all ready main-loop sources before
/// re-evaluating `predicate`. That drain-to-exhaustion behavior is load-bearing
/// for helpers such as `gtk-lush-tasks`, whose worker completions arrive at
/// `completion_priority()` ahead of lower-priority GLib idle callbacks.
///
/// # Panics
///
/// Panics when the predicate does not become true before `timeout` (after the
/// final drain). The panic names the caller's location, so a test with several
/// waits reports the one that timed out.
#[track_caller]
pub fn wait_until(timeout: Duration, mut predicate: impl FnMut() -> bool) {
    if predicate() {
        return;
    }
    if !timeout.is_zero() {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            std::thread::sleep(DEFAULT_POLL_INTERVAL);
            flush_events();
            if predicate() {
                return;
            }
        }
        // Guarantee at least one flush+check for nonzero timeouts even if the
        // thread was preempted past `deadline` before entering the loop.
        flush_events();
        if predicate() {
            return;
        }
    }
    panic!("condition was not met within {timeout:?}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    fn passing_test() {}

    fn session_environment() -> std::collections::HashMap<&'static str, String> {
        recommended_pre_gtk_environment()
            .into_iter()
            .map(|setting| (setting.key, setting.value.to_string()))
            .collect()
    }

    #[test]
    fn a_child_without_the_session_environment_names_the_missing_variable() {
        assert_eq!(
            verify_recommended_environment_in(|_| None),
            Err("NO_AT_BRIDGE=1 is not set (found None)".to_string())
        );
        let mut env = session_environment();
        assert_eq!(
            verify_recommended_environment_in(|key| env.get(key).cloned()),
            Ok(())
        );
        env.remove("ADW_DISABLE_PORTAL");
        let error = verify_recommended_environment_in(|key| env.get(key).cloned())
            .expect_err("a missing ADW_DISABLE_PORTAL must fail");
        assert!(error.starts_with("ADW_DISABLE_PORTAL=1"), "{error}");
    }

    #[test]
    fn a_child_outside_the_session_helper_runs_nothing() {
        let error = verify_inside_session_in(|_| false)
            .expect_err("a child without the session marker must refuse");
        assert!(error.starts_with(session::SESSION_ACTIVE_ENV), "{error}");
        assert_eq!(
            verify_inside_session_in(|key| key == session::SESSION_ACTIVE_ENV),
            Ok(())
        );
    }

    #[test]
    fn a_child_accepts_a_callers_renderer_and_gtk_a11y_none_only() {
        let mut env = session_environment();
        env.insert("GSK_RENDERER", "ngl".to_string());
        env.insert("GTK_A11Y", "none".to_string());
        assert_eq!(
            verify_recommended_environment_in(|key| env.get(key).cloned()),
            Ok(())
        );
        env.insert("GTK_A11Y", "atspi".to_string());
        let error = verify_recommended_environment_in(|key| env.get(key).cloned())
            .expect_err("GTK_A11Y=atspi must fail in a widget child");
        assert!(error.starts_with("GTK_A11Y=test"), "{error}");
        env.remove("GSK_RENDERER");
        env.insert("GTK_A11Y", "test".to_string());
        let error = verify_recommended_environment_in(|key| env.get(key).cloned())
            .expect_err("an unset GSK_RENDERER must fail");
        assert!(error.starts_with("GSK_RENDERER=cairo"), "{error}");
    }

    #[test]
    fn selection_supports_list_exact_and_skip() {
        let args = vec![
            "--list".to_string(),
            "--format".to_string(),
            "terse".to_string(),
            "--exact".to_string(),
            "--skip".to_string(),
            "slow".to_string(),
            "module::fast".to_string(),
        ];

        let selection = TestSelection::from_args(&args);
        assert!(selection.list_mode);
        assert!(selection.terse_list);
        assert!(selection.exact);
        assert_eq!(selection.skip_filters, ["slow"]);
        assert_eq!(selection.name_filters, ["module::fast"]);
    }

    #[test]
    fn selected_tests_filter_by_substring_and_skip() {
        let tests = [
            RegisteredTest::new("module::fast", passing_test),
            RegisteredTest::new("module::slow", passing_test),
            RegisteredTest::new("other::fast", passing_test),
        ];
        let selection = TestSelection {
            list_mode: false,
            terse_list: false,
            exact: false,
            skip_filters: vec!["slow".to_string()],
            name_filters: vec!["module".to_string()],
        };

        let selected = select_tests(&tests, &selection);
        let names: Vec<_> = selected.iter().map(|test| test.name()).collect();
        assert_eq!(names, ["module::fast"]);
    }

    #[test]
    fn recommended_environment_is_safe_to_apply_before_gtk() {
        let values = recommended_pre_gtk_environment();
        assert_eq!(values[0].key, "NO_AT_BRIDGE");
        assert_eq!(values[1].value, "no-portals");
        assert_eq!(values[2].key, "GTK_USE_PORTAL");
        assert_eq!(values[3].value, "cairo");
        // The input-method entry is load-bearing rather than cosmetic: without
        // it, destroying a focused editable under headless Mutter segfaults in
        // GTK's Wayland text-input backend. Asserted by key *and* value, because
        // an empty or `wayland` value would re-enable the backend it disables.
        assert_eq!(values[4].key, "GTK_IM_MODULE");
        assert_eq!(values[4].value, "gtk-im-context-simple");
        // `test`, never `none`: `none` drops the AT context the accessible
        // state assertions read.
        assert_eq!((values[5].key, values[5].value), ("GTK_A11Y", "test"));
        assert_eq!(
            (values[6].key, values[6].value),
            ("ADW_DISABLE_PORTAL", "1")
        );
    }

    #[test]
    fn unsupported_host_exit_code_is_distinct_from_test_failure() {
        assert_ne!(UNSUPPORTED_HOST_EXIT_CODE, TEST_FAILURE_EXIT_CODE);
        assert_ne!(UNSUPPORTED_HOST_EXIT_CODE, 0);
        assert_ne!(
            session::SESSION_HYGIENE_EXIT_CODE,
            UNSUPPORTED_HOST_EXIT_CODE
        );
    }

    #[test]
    fn harness_config_clamps_zero_attempts_to_one() {
        let config = HarnessConfig::new("APP_CHILD", "APP_HEADLESS", "APP_MONITOR");
        assert_eq!(config.with_test_attempts(0).attempts(), 1);
    }

    #[test]
    fn run_selected_tests_reports_flakes_without_warning_terms() {
        let tests = [
            RegisteredTest::new("alpha::flaky", passing_test),
            RegisteredTest::new("beta::clean", passing_test),
        ];
        let config =
            HarnessConfig::new("APP_CHILD", "APP_HEADLESS", "APP_MONITOR").with_test_attempts(2);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let exit = run_selected_tests_with(
            &tests,
            &config,
            &mut |name, attempt| {
                if name == "alpha::flaky" && attempt == 1 {
                    AttemptOutcome::Failed(101)
                } else {
                    AttemptOutcome::Passed
                }
            },
            &mut stdout,
            &mut stderr,
        );
        assert_eq!(exit, ExitCode::SUCCESS);
        let stdout_text = String::from_utf8(stdout).expect("utf8 stdout");
        let stderr_text = String::from_utf8(stderr).expect("utf8 stderr");
        assert!(stdout_text.contains("ok (FLAKY: passed on attempt 2)"));
        assert!(stderr_text.contains("FLAKY SUMMARY: 1 widget test(s)"));
        assert!(stderr_text.contains("FLAKY: alpha::flaky"));
        assert!(!stderr_text.contains("warning"));
        assert!(!stderr_text.contains("WARNING"));
        assert!(!stderr_text.contains("CRITICAL"));
    }

    #[test]
    fn run_selected_tests_aborts_retries_immediately_on_spawn_signal_77_and_93() {
        for (outcome, expected_exit, expected_label) in [
            (
                AttemptOutcome::SpawnError("enoent".to_string()),
                ExitCode::from(TEST_FAILURE_EXIT_CODE),
                "FAILED (spawn error: enoent)",
            ),
            (
                AttemptOutcome::Signal(Some(11)),
                ExitCode::from(TEST_FAILURE_EXIT_CODE),
                "FAILED (killed by signal 11)",
            ),
            (
                AttemptOutcome::UnsupportedHost,
                ExitCode::from(UNSUPPORTED_HOST_EXIT_CODE),
                "FAILED (unsupported host, exit 77)",
            ),
            (
                AttemptOutcome::SessionHygiene,
                ExitCode::from(session::SESSION_HYGIENE_EXIT_CODE),
                "FAILED (session hygiene violation, exit 93)",
            ),
        ] {
            let tests = [
                RegisteredTest::new("first::aborts", passing_test),
                RegisteredTest::new("second::still_runs", passing_test),
            ];
            let config = HarnessConfig::new("APP_CHILD", "APP_HEADLESS", "APP_MONITOR")
                .with_test_attempts(3);
            let mut first_attempts = 0usize;
            let mut second_ran = false;
            let mut stdout = Vec::new();
            let mut stderr = Vec::new();
            let exit = run_selected_tests_with(
                &tests,
                &config,
                &mut |name, _attempt| {
                    if name == "first::aborts" {
                        first_attempts += 1;
                        outcome.clone()
                    } else {
                        second_ran = true;
                        AttemptOutcome::Passed
                    }
                },
                &mut stdout,
                &mut stderr,
            );
            assert_eq!(first_attempts, 1, "{expected_label} must not retry");
            assert!(second_ran, "remaining tests must still run");
            assert_eq!(exit, expected_exit);
            let stdout_text = String::from_utf8(stdout).expect("utf8 stdout");
            assert!(stdout_text.contains(expected_label), "{stdout_text}");
        }
    }

    static MAIN_CONTEXT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn wait_until_dispatches_local_idle_completion() {
        let _lock = MAIN_CONTEXT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let done = Rc::new(Cell::new(false));
        glib::idle_add_local_once({
            let done = Rc::clone(&done);
            move || done.set(true)
        });

        wait_until(Duration::from_secs(1), || done.get());
    }

    #[test]
    fn wait_until_checks_zero_timeout_and_post_flush_completion() {
        let _lock = MAIN_CONTEXT_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        wait_until(Duration::ZERO, || true);

        let done = Rc::new(Cell::new(false));
        glib::idle_add_local_once({
            let done = Rc::clone(&done);
            move || done.set(true)
        });
        wait_until(Duration::from_millis(50), || done.get());
        assert!(done.get());

        // Even a 1ns timeout that expires before entering the polling loop must
        // flush queued events and check the predicate once before timing out.
        let preempted = Rc::new(Cell::new(false));
        glib::idle_add_local_once({
            let preempted = Rc::clone(&preempted);
            move || preempted.set(true)
        });
        wait_until(Duration::from_nanos(1), || preempted.get());
        assert!(preempted.get());
    }

    #[test]
    fn selection_parses_value_flags_literal_format_names_and_exact_skip() {
        let args = vec![
            "--test-threads".to_string(),
            "1".to_string(),
            "--format=terse".to_string(),
            "--exact".to_string(),
            "--skip".to_string(),
            "module::fast".to_string(),
            "terse".to_string(),
        ];

        let selection = TestSelection::from_args(&args);
        assert!(selection.terse_list);
        assert!(selection.exact);
        assert_eq!(selection.skip_filters, ["module::fast"]);
        assert_eq!(selection.name_filters, ["terse"]);

        let tests = [
            RegisteredTest::new("module::fast", passing_test),
            RegisteredTest::new("module::fast_two", passing_test),
        ];
        let exact_skip_selection = TestSelection {
            list_mode: false,
            terse_list: false,
            exact: true,
            skip_filters: vec!["module::fast".to_string()],
            name_filters: Vec::new(),
        };
        let selected: Vec<_> = select_tests(&tests, &exact_skip_selection)
            .into_iter()
            .map(RegisteredTest::name)
            .collect();
        assert_eq!(selected, ["module::fast_two"]);
    }
}
