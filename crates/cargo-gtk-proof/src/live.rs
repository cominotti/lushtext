// SPDX-License-Identifier: GPL-3.0-or-later

//! Live process orchestration for the Rust visual proof runner.
//!
//! This module owns the process tree shape that used to live in the Python
//! visual runner: a private D-Bus session, PipeWire/WirePlumber, headless
//! Mutter, and a LushText child. It writes same-session screenshots, geometry
//! snapshots, and animation-stream reports, while the outer runner remains
//! responsible for deciding when those artifacts can be counted as proof.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use gtk_lush_proof_harness::session::{self, SESSION_HYGIENE_EXIT_CODE};
use serde::Serialize;
use serde_json::Value;

use crate::{
    artifacts, automation, capture,
    geometry::{
        Insets, VisualBox, app_pixel_anchor_geometry, pixel_anchor_box, png_rect_with_message,
        safe_name as safe_anchor_name, selected_surface_rows as select_surface_rows, surface_box,
        visual_geometry,
    },
    host, model, png, process, read_json_value, reveal_fixture,
};

/// Application id used for isolated settings and process discovery.
const APP_ID: &str = "dev.cominotti.lushtext";
/// Upper bound for the hidden compositor child so broken launches cannot hang CI indefinitely.
const MUTTER_CHILD_TIMEOUT: Duration = Duration::from_secs(120);
/// Process-report status of a session whose runtime guard found it touched the host.
pub(crate) const SESSION_HYGIENE_STATUS: &str = "session-hygiene";
/// Directory of a case's session logs and hygiene report (`--log-dir`).
const SESSION_HYGIENE_DIR: &str = "session-hygiene";
/// Initial app settle period before first readiness checks start.
const APP_LAUNCH_SETTLE: Duration = Duration::from_millis(750);
/// Grace period for auxiliary services to flush logs after each case.
const PROCESS_CLEANUP_TIMEOUT: Duration = Duration::from_secs(2);
/// Number of matching final geometry samples required before accepting a settled state.
const FINAL_GEOMETRY_SAMPLE_COUNT: usize = 3;
/// Delay between final geometry samples; short enough for fast tests, long enough to catch animation tails.
const FINAL_GEOMETRY_SAMPLE_INTERVAL: Duration = Duration::from_millis(50);
/// Total wait budget for final geometry convergence before a case fails.
const FINAL_GEOMETRY_TIMEOUT: Duration = Duration::from_secs(5);
/// Default invariant that proves native minimap anchors during sidebar animation.
const DEFAULT_ANIMATION_INVARIANT_ID: &str = "native-minimap-animation-highlight-anchors";
/// Frame count high enough to catch intermediate animation geometry at 60 Hz.
const DEFAULT_ANIMATION_STREAM_FRAME_COUNT: u32 = 48;
/// Capture timeout sized for one sidebar animation plus recorder startup overhead.
const DEFAULT_ANIMATION_STREAM_TIMEOUT: Duration = Duration::from_millis(1_400);
/// Geometry sample cadence near one display frame for animation proof matching.
const DEFAULT_ANIMATION_SAMPLE_INTERVAL: Duration = Duration::from_millis(16);
/// Maximum tolerated wall-clock mismatch between a PNG frame and its geometry sample.
const DEFAULT_ANIMATION_MAX_SAMPLE_SKEW_MS: u64 = 80;
/// Delay before stopping capture so Mutter has time to attach the stream.
const ANIMATION_RECORDING_ATTACH_DELAY: Duration = Duration::from_millis(30);
/// Stop timeout for the recorder process so stalled capture cleanup cannot hang the proof run.
const ANIMATION_RECORDING_STOP_TIMEOUT: Duration = Duration::from_secs(2);
/// Longest wait for the recorder's first frame before triggering the animation.
/// pipewiresrc first-buffer negotiation is the slow part; a bounded miss falls
/// through to the existing proof rather than hanging.
const ANIMATION_FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(3);
/// Headroom added to `stream_timeout` as the geometry-sampling safety cap, so
/// sampling normally ends when the recorder exits and only this bound stops a
/// hung recorder from sampling without end.
const ANIMATION_SAMPLING_SAFETY_MARGIN: Duration = Duration::from_secs(2);

/// Window action a `workspace-tree-reveal` case activates with a path parameter.
const REVEAL_WORKSPACE_PATH_ACTION: &str = "reveal-workspace-path";
/// Readiness predicate that settles when a reveal reaches its terminal.
const WORKSPACE_PATH_REVEALED_PREDICATE: &str = "workspace-path-revealed";
/// Budget for workspace loading and reveal readiness: ancestor expansion runs
/// through admitted background scans of several-hundred-entry directories.
const REVEAL_WAIT_TIMEOUT_MS: u32 = 30_000;
/// How long a first-frame-shell case waits for the held first frame.
const FIRST_FRAME_HOLD_TIMEOUT: Duration = Duration::from_secs(15);
/// Readiness slack after a first-frame-shell hold expires.
const FIRST_FRAME_COMPOSE_SLACK_MS: u64 = 15_000;
/// File holding a reveal case's second after-readiness snapshot.
pub(crate) const AFTER_REST_SNAPSHOT_FILE: &str = "after-rest-geometry-snapshot.json";
/// Gap between the after capture and the second, at-rest snapshot.
const REVEAL_REST_SNAPSHOT_DELAY: Duration = Duration::from_millis(250);

/// Result of a top-level per-case Rust session launch.
#[derive(Debug)]
pub(crate) struct CaseSessionResult {
    /// Termination outcome of the internal session child.
    pub(crate) exit: process::ProcessExit,
    /// Process report artifact for the case.
    pub(crate) report_path: PathBuf,
}

/// Paths to runtime programs used by the live process tree. The session's
/// own processes (bus, media, compositor) are the session helper's.
#[derive(Clone, Debug)]
struct LivePrograms {
    proof_tool: String,
    gsettings: String,
}

impl LivePrograms {
    fn current() -> Result<Self, String> {
        let proof_tool = std::env::current_exe()
            .map_err(|error| format!("cannot locate cargo-gtk-proof executable: {error}"))?
            .to_string_lossy()
            .into_owned();
        Ok(Self {
            proof_tool,
            gsettings: "gsettings".to_string(),
        })
    }
}

/// Launch one case through a private session child and write a process report.
pub(crate) fn run_case_session(
    case_json: &Path,
    timeout: Duration,
) -> Result<CaseSessionResult, String> {
    let programs = LivePrograms::current()?;
    let first = run_case_session_with_programs(case_json, timeout, &programs)?;
    if !case_session_needs_atspi_startup_retry(case_json, &first)? {
        return Ok(first);
    }

    let case_dir = case_dir_for(case_json)?;
    fs::copy(
        case_dir.join("session.log"),
        case_dir.join("session-attempt-1.log"),
    )
    .map_err(|error| format!("cannot preserve first session attempt: {error}"))?;
    fs::copy(
        case_dir.join("process-report.json"),
        case_dir.join("process-report-attempt-1.json"),
    )
    .map_err(|error| format!("cannot preserve first process report: {error}"))?;
    let first_stderr = case_dir.join("lushtext.stderr");
    if first_stderr.is_file() {
        fs::copy(&first_stderr, case_dir.join("lushtext-attempt-1.stderr"))
            .map_err(|error| format!("cannot preserve first app stderr: {error}"))?;
    }

    let second = run_case_session_with_programs(case_json, timeout, &programs)?;
    artifacts::write_json(
        &case_dir.join("session-retry.json"),
        &serde_json::json!({
            "schema_version": model::SUPPORTED_SCHEMA_VERSION,
            "status": if second.exit.is_success() {
                "recovered"
            } else {
                "failed"
            },
            "reason": "transient-atspi-registry-startup",
            "attempt_count": 2,
            "first_attempt": {
                "exit_code": first.exit.exit_code(),
                "timed_out": first.exit.is_timed_out(),
                "session_log": "session-attempt-1.log",
                "process_report": "process-report-attempt-1.json"
            },
            "second_attempt": {
                "exit_code": second.exit.exit_code(),
                "timed_out": second.exit.is_timed_out(),
                "session_log": "session.log",
                "process_report": "process-report.json"
            }
        }),
    )?;
    Ok(second)
}

fn case_session_needs_atspi_startup_retry(
    case_json: &Path,
    result: &CaseSessionResult,
) -> Result<bool, String> {
    // A session-hygiene exit is never retried: a second session would touch
    // the host again (the widget runner's rule too).
    if result.exit.is_timed_out()
        || result.exit.is_success()
        || result.exit == process::ProcessExit::Exited(i32::from(SESSION_HYGIENE_EXIT_CODE))
    {
        return Ok(false);
    }
    let case_dir = case_dir_for(case_json)?;
    let mut log = String::new();
    for path in [
        case_dir.join("session.log"),
        case_dir.join("lushtext.stderr"),
    ] {
        if path.is_file() {
            log.push_str(
                &fs::read_to_string(&path)
                    .map_err(|error| format!("cannot read {}: {error}", path.display()))?,
            );
        }
    }
    Ok(log.contains("Unable to register the application:")
        && log.contains("org.a11y.atspi.Registry")
        && log.contains("unit failed"))
}

fn run_case_session_with_programs(
    case_json: &Path,
    timeout: Duration,
    programs: &LivePrograms,
) -> Result<CaseSessionResult, String> {
    let case_dir = case_dir_for(case_json)?;
    let runtime = host::RuntimeLayout::prepare(&case_dir)?;
    fs::write(
        case_dir.join("runtime-dir.txt"),
        format!("{}\n", runtime.runtime_dir().display()),
    )
    .map_err(|error| format!("cannot write runtime-dir.txt: {error}"))?;
    let child = [
        programs.proof_tool.clone(),
        "run".to_string(),
        "--internal-session".to_string(),
        "--case-json".to_string(),
        case_json.to_string_lossy().into_owned(),
    ];
    let session_log = case_dir.join("session.log");
    let mut command = runtime
        .session_command(&child, &case_dir.join(SESSION_HYGIENE_DIR))
        .map_err(|error| format!("cannot start the case's private session: {error}"))?;
    command.env(
        "LUSHTEXT_MUTTER_ARTIFACT_DIR",
        case_dir.to_string_lossy().into_owned(),
    );
    let result = process::run_logged(command, &session_log, timeout)?;
    let cleanup = runtime.cleanup_runtime_dir();
    let status = session_status(result.exit);
    let report = ProcessReport {
        schema_version: model::SUPPORTED_SCHEMA_VERSION,
        status,
        stage: "session",
        detail: process_detail(status),
        exit_code: result.exit.exit_code(),
        timed_out: result.exit.is_timed_out(),
        logs: vec![artifacts::safe_display_path(&session_log)],
        runtime_cleanup: Some(cleanup),
    };
    let report_path = case_dir.join("process-report.json");
    artifacts::write_json(&report_path, &report)?;
    Ok(CaseSessionResult {
        exit: result.exit,
        report_path,
    })
}

/// Public status of a case session: a session-hygiene exit is its own class,
/// so the case fails and verifies nothing from it.
pub(crate) fn session_status(exit: process::ProcessExit) -> &'static str {
    match exit {
        process::ProcessExit::TimedOut => "timed-out",
        process::ProcessExit::Exited(0) => "launched",
        process::ProcessExit::Exited(code) if code == i32::from(SESSION_HYGIENE_EXIT_CODE) => {
            SESSION_HYGIENE_STATUS
        }
        process::ProcessExit::Exited(_) | process::ProcessExit::TerminatedBySignal => "failed",
    }
}

/// Run the session's inner child: case settings, then the compositor stage.
/// The session helper already started the quiet media (screencast profile).
pub(crate) fn run_internal_session(case_json: &Path) -> Result<(), String> {
    let programs = LivePrograms::current()?;
    run_internal_session_with_programs(case_json, &programs)
}

fn run_internal_session_with_programs(
    case_json: &Path,
    programs: &LivePrograms,
) -> Result<(), String> {
    let case = read_json_value(case_json, "expanded visual case")?;
    let case_dir = case_dir_for(case_json)?;
    let runtime_dir = runtime_dir_from_env()?;
    let result: Result<(), String> = (|| {
        apply_gsettings(&case, programs, &case_dir)?;
        let command = compositor_command_for_case(&case, case_json, programs)?;
        run_compositor_for_case(command, &case_dir, &runtime_dir)
    })();

    let status = if result.is_ok() { "launched" } else { "failed" };
    let report_logs = vec![
        artifacts::safe_display_path(&case_dir.join(SESSION_HYGIENE_DIR)),
        artifacts::safe_display_path(&case_dir.join("mutter-child.log")),
    ];
    let report = ProcessReport {
        schema_version: model::SUPPORTED_SCHEMA_VERSION,
        status,
        stage: "internal-session",
        detail: match &result {
            Ok(()) => "compositor child launched in the private session".to_string(),
            Err(error) => error.clone(),
        },
        exit_code: None,
        timed_out: false,
        logs: report_logs,
        runtime_cleanup: None,
    };
    artifacts::write_json(
        &case_dir.join("internal-session-process-report.json"),
        &report,
    )?;
    result
}

/// Run inside Mutter and launch LushText long enough to prove process ownership.
pub(crate) fn run_mutter_child(case_json: &Path) -> Result<(), String> {
    let programs = LivePrograms::current()?;
    run_mutter_child_with_programs(case_json, &programs)
}

fn run_mutter_child_with_programs(
    case_json: &Path,
    _programs: &LivePrograms,
) -> Result<(), String> {
    let case = read_json_value(case_json, "expanded visual case")?;
    let case_dir = case_dir_for(case_json)?;
    let binary = required_string(&case, "binary")?;
    let fixture = required_string(&case, "fixture")?;
    let app_data_dir = case_dir.join("app-data");
    fs::create_dir_all(&app_data_dir)
        .map_err(|error| format!("cannot create {}: {error}", app_data_dir.display()))?;
    prepare_open_popover_recents(&case, &case_dir, &app_data_dir)?;
    prepare_tab_strip_overflow_session(&case, &case_dir, &app_data_dir)?;
    prepare_replace_preview_workspace(&case, Path::new(fixture), &app_data_dir)?;
    prepare_workspace_tree_reveal_fixture(&case, &case_dir, &app_data_dir)?;
    let mut app_env = lushtext_process_environment(&app_data_dir);
    // A first-frame-shell case opens no file, so the window has no tab and
    // draws no tab strip, and its title stays the same between the first and
    // the composed frame; it holds composition after the first frame (the
    // `composition-hold` build).
    let first_frame_shell = scenario_type(&case)? == model::FIRST_FRAME_SHELL_SCENARIO;
    if let Some(hold_ms) = composition_hold_ms(&case).filter(|_| first_frame_shell) {
        app_env.push((
            "LUSHTEXT_COMPOSITION_HOLD_MS".to_string(),
            hold_ms.to_string(),
        ));
    }
    let args: &[&str] = if first_frame_shell { &[] } else { &[fixture] };
    let log_path = case_dir.join("lushtext.stderr");
    let mut app = process::start_logged_child(binary, args, &app_env, &log_path)?;
    fs::write(case_dir.join("app.pid"), format!("{}\n", app.id()))
        .map_err(|error| format!("cannot write app pid: {error}"))?;

    let result = match app.wait_for_exit(APP_LAUNCH_SETTLE)? {
        Some(process::ProcessExit::Exited(code)) => {
            Err(format!("LushText exited during launch with status {code}"))
        }
        Some(process::ProcessExit::TerminatedBySignal | process::ProcessExit::TimedOut) => {
            Err("LushText was terminated by signal during launch".to_string())
        }
        None => {
            if first_frame_shell {
                capture_first_frame_shell_steps(&case, &case_dir)
            } else {
                let client = wait_for_initial_automation(&case_dir)?;
                capture_case_steps(&client, &case, &case_dir)
            }
        }
    };
    let _ = app.terminate(PROCESS_CLEANUP_TIMEOUT);
    let status = if result.is_ok() { "launched" } else { "failed" };
    let report = ProcessReport {
        schema_version: model::SUPPORTED_SCHEMA_VERSION,
        status,
        stage: "mutter-child",
        detail: result.as_ref().err().map_or_else(
            || "LushText launched under headless Mutter".to_string(),
            Clone::clone,
        ),
        exit_code: None,
        timed_out: false,
        logs: vec![
            artifacts::safe_display_path(&log_path),
            artifacts::safe_display_path(&case_dir.join("before-gst.log")),
            artifacts::safe_display_path(&case_dir.join("after-gst.log")),
        ],
        runtime_cleanup: None,
    };
    artifacts::write_json(&case_dir.join("mutter-child-process-report.json"), &report)?;
    result
}

fn wait_for_initial_automation(case_dir: &Path) -> Result<automation::AutomationClient, String> {
    let client = automation::AutomationClient::connect_with_retry(Duration::from_secs(15))?;
    for predicate in ["file-open-complete", "visual-geometry-settled"] {
        let wait = client.wait_for_ready(predicate, 5_000)?;
        append_automation_wait(case_dir, &wait)?;
        if !wait.ok {
            return Err(format!(
                "Automation1 WaitForReady({predicate}) failed: {}: {}",
                wait.status, wait.detail
            ));
        }
    }
    Ok(client)
}

/// The manifest's `composition_hold_ms`.
fn composition_hold_ms(case: &Value) -> Option<u64> {
    case.pointer("/manifest/composition_hold_ms")
        .and_then(Value::as_u64)
}

/// A first-frame-shell case: capture the held first frame, wait for the
/// composition to complete once the hold expires, and capture the composed
/// frame, in one session. No action runs between the two captures.
fn capture_first_frame_shell_steps(case: &Value, case_dir: &Path) -> Result<(), String> {
    let client = automation::AutomationClient::connect_with_retry(Duration::from_secs(15))?;
    let actions = client.wait_for_ready("window-actions-exported", 5_000)?;
    append_automation_wait(case_dir, &actions)?;
    if !actions.ok {
        return Err(format!(
            "Automation1 WaitForReady(window-actions-exported) failed: {}: {}",
            actions.status, actions.detail
        ));
    }
    wait_for_snapshot_predicate(
        &client,
        case_dir,
        "the first frame painted and composition is held",
        FIRST_FRAME_HOLD_TIMEOUT,
        |snapshot| {
            snapshot
                .pointer("/window/window_construction/shell_first_frame_us")
                .is_some_and(|value| !value.is_null())
                && snapshot
                    .pointer("/window/window_construction/stages_pending")
                    .and_then(Value::as_u64)
                    .is_some_and(|pending| pending > 0)
        },
    )?;
    let before = capture_step(&client, case_dir, "before")?;
    let hold_ms = composition_hold_ms(case).unwrap_or_default();
    let timeout =
        u32::try_from(hold_ms.saturating_add(FIRST_FRAME_COMPOSE_SLACK_MS)).unwrap_or(u32::MAX);
    let wait = client.wait_for_ready("visual-geometry-settled", timeout)?;
    append_automation_wait(case_dir, &wait)?;
    if !wait.ok {
        return Err(format!(
            "Automation1 visual-geometry-settled after the composition hold failed: {}: {}",
            wait.status, wait.detail
        ));
    }
    let after = capture_step(&client, case_dir, "after")?;
    let action = serde_json::json!({
        "action": "composition-hold-expired",
        "hold_ms": hold_ms,
        "readiness": "visual-geometry-settled",
    });
    write_same_session_captures(&client, case, case_dir, &before, &action, &after)
}

fn append_automation_wait(case_dir: &Path, wait: &automation::ReadinessWait) -> Result<(), String> {
    append_automation_wait_line(
        case_dir,
        &format!(
            "predicate={} ok={} status={} detail={}",
            wait.predicate, wait.ok, wait.status, wait.detail
        ),
    )
}

fn append_automation_wait_line(case_dir: &Path, line: &str) -> Result<(), String> {
    use std::io::Write;

    let path = case_dir.join("automation-waits.txt");
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    writeln!(file, "{line}").map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn capture_case_steps(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
) -> Result<(), String> {
    prepare_sidebar_target_state(client, case, case_dir, "before")?;
    let prepared_actions = prepare_case_before_primary_action(client, case, case_dir)?;
    wait_for_case_final_geometry(client, case, case_dir, "before")?;
    let before = capture_step(client, case_dir, "before")?;
    let (action, pending_animation) =
        run_case_action_with_optional_animation(client, case, case_dir, &before, prepared_actions)?;
    let reveal_failure = wait_for_workspace_path_reveal(client, case, case_dir)?;
    if let Some(failure) = reveal_failure {
        // Keep the evidence: the after capture shows what the failed reveal
        // left on screen, and the runner names the status from its snapshot.
        let after = capture_step(client, case_dir, "after")?;
        write_same_session_captures(client, case, case_dir, &before, &action, &after)?;
        return Err(failure);
    }
    let settle_timeout = if scenario_type(case)? == "replace-preview" {
        60_000
    } else {
        5_000
    };
    let wait = client.wait_for_ready("visual-geometry-settled", settle_timeout)?;
    append_automation_wait(case_dir, &wait)?;
    if !wait.ok {
        return Err(format!(
            "Automation1 visual-geometry-settled after action failed: {}: {}",
            wait.status, wait.detail
        ));
    }
    wait_for_case_final_geometry(client, case, case_dir, "after")?;
    let after = capture_step(client, case_dir, "after")?;
    if let Some(captured) = pending_animation {
        finalize_animation_report(case, &after, &captured)?;
    }
    capture_after_rest_snapshot(client, case, case_dir)?;
    write_same_session_captures(client, case, case_dir, &before, &action, &after)
}

fn write_same_session_captures(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
    before: &StepCapture,
    action: &Value,
    after: &StepCapture,
) -> Result<(), String> {
    let workflow_events_path = case_dir.join("workflow-events.json");
    artifacts::write_json(&workflow_events_path, &client.workflow_events()?)?;
    artifacts::write_json(
        &case_dir.join("same-session-captures.json"),
        &serde_json::json!({
            "schema_version": model::SUPPORTED_SCHEMA_VERSION,
            "status": "captured",
            "same_session": same_session_metadata(case, case_dir),
            "before": before.artifact,
            "action": action,
            "after": after.artifact,
            "workflow_events": artifacts::safe_display_path(&workflow_events_path),
        }),
    )
}

/// Wait for a reveal case's primary action to reach a terminal.
///
/// Returns `Ok(Some(reason))` when the reveal ended in a typed failure or did
/// not settle, so the caller can still capture the after state before failing
/// the case; other scenario types return `Ok(None)` at once.
fn wait_for_workspace_path_reveal(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
) -> Result<Option<String>, String> {
    if scenario_type(case)? != model::WORKSPACE_TREE_REVEAL_SCENARIO {
        return Ok(None);
    }
    let wait = client.wait_for_ready(WORKSPACE_PATH_REVEALED_PREDICATE, REVEAL_WAIT_TIMEOUT_MS)?;
    append_automation_wait(case_dir, &wait)?;
    if wait.ok {
        return Ok(None);
    }
    let status = client
        .snapshot()?
        .pointer("/window/workspace/reveal_status")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    Ok(Some(format!(
        "workspace path reveal did not complete: reveal_status={status}: {}: {}",
        wait.status, wait.detail
    )))
}

/// Take the second after-readiness snapshot a reveal case compares against.
///
/// The runner's `revealed-row-at-rest` relationship requires the reveal
/// surfaces to be identical across this snapshot and the after capture's.
fn capture_after_rest_snapshot(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
) -> Result<(), String> {
    if scenario_type(case)? != model::WORKSPACE_TREE_REVEAL_SCENARIO {
        return Ok(());
    }
    thread::sleep(REVEAL_REST_SNAPSHOT_DELAY);
    capture_after_rest_snapshot_with(
        case_dir,
        || client.wait_for_ready("visual-geometry-settled", 5_000),
        || client.snapshot(),
    )
}

fn capture_after_rest_snapshot_with(
    case_dir: &Path,
    wait_for_ready: impl FnOnce() -> Result<automation::ReadinessWait, String>,
    read_snapshot: impl FnOnce() -> Result<Value, String>,
) -> Result<(), String> {
    let wait = wait_for_ready()?;
    append_automation_wait(case_dir, &wait)?;
    if !wait.ok {
        return Err(format!(
            "Automation1 visual-geometry-settled before after-rest snapshot failed: {}: {}",
            wait.status, wait.detail
        ));
    }
    let snapshot = read_snapshot()?;
    artifacts::write_json(&case_dir.join(AFTER_REST_SNAPSHOT_FILE), &snapshot)
}

fn prepare_sidebar_target_state(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
    step: &str,
) -> Result<(), String> {
    if scenario_type(case)? != "minimap-sidebar" {
        return Ok(());
    }

    let target_visible = sidebar_target_visible(case, step)?;
    let action = client.activate_window_action(
        "set-sidebar-visible",
        automation::ActionParameter::Bool(target_visible),
    )?;
    append_automation_wait_line(
        case_dir,
        &format!(
            "predicate=prepare-sidebar-target:{step} ok=true status=action detail={}",
            action.detail
        ),
    )?;
    let wait = client.wait_for_ready("visual-geometry-settled", 5_000)?;
    append_automation_wait(case_dir, &wait)?;
    if !wait.ok {
        return Err(format!(
            "Automation1 visual-geometry-settled preparing sidebar {step} failed: {}: {}",
            wait.status, wait.detail
        ));
    }
    Ok(())
}

fn wait_for_case_final_geometry(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
    step: &str,
) -> Result<(), String> {
    if scenario_type(case)? != "minimap-sidebar" {
        return Ok(());
    }
    let target_visible = sidebar_target_visible(case, step)?;
    let deadline = Instant::now() + FINAL_GEOMETRY_TIMEOUT;
    let mut samples = Vec::new();
    let mut stable_signatures = Vec::new();
    let mut last_detail = "no samples collected".to_string();

    while Instant::now() < deadline {
        let snapshot = client.snapshot()?;
        let (matches, detail) = sidebar_final_geometry_matches(
            &snapshot,
            target_visible,
            compact_overlay_allowed(case),
        );
        last_detail.clone_from(&detail);
        samples.push(final_geometry_sample(
            &snapshot,
            target_visible,
            GeometryCheckOutcome::from_matched(matches),
            &detail,
        ));
        if samples.len() > 64 {
            samples.remove(0);
        }
        if matches {
            let signature = final_geometry_signature(&snapshot);
            if stable_signatures
                .last()
                .is_some_and(|previous| previous != &signature)
            {
                stable_signatures.clear();
            }
            stable_signatures.push(signature);
            if stable_signatures.len() >= FINAL_GEOMETRY_SAMPLE_COUNT {
                write_final_geometry_samples(case_dir, step, target_visible, &samples, "passed")?;
                return Ok(());
            }
        } else {
            stable_signatures.clear();
        }
        thread::sleep(FINAL_GEOMETRY_SAMPLE_INTERVAL);
    }

    write_final_geometry_samples(case_dir, step, target_visible, &samples, "failed")?;
    Err(format!(
        "sidebar final geometry did not settle for {step}: {last_detail}"
    ))
}

/// One screenshot capture plus the in-memory snapshot used by follow-up proof steps.
struct StepCapture {
    artifact: serde_json::Value,
    snapshot: serde_json::Value,
    snapshot_path: PathBuf,
    screenshot_path: PathBuf,
}

fn capture_step(
    client: &automation::AutomationClient,
    case_dir: &Path,
    step: &str,
) -> Result<StepCapture, String> {
    let snapshot = client.snapshot()?;
    assert_snapshot_ready_for_capture(&snapshot)?;
    let snapshot_path = case_dir.join(format!("{step}-geometry-snapshot.json"));
    artifacts::write_json(&snapshot_path, &snapshot)?;
    let screenshot_path = case_dir.join(format!("{step}.png"));
    let capture_report_path = case_dir.join(format!("{step}-capture-report.json"));
    capture::capture_monitor_png(
        &screenshot_path,
        &case_dir.join(format!("{step}-gst.log")),
        &capture_report_path,
    )?;
    let artifact = serde_json::json!({
        "step": step,
        "snapshot": artifacts::safe_display_path(&snapshot_path),
        "screenshot": artifacts::safe_display_path(&screenshot_path),
        "capture_report": artifacts::safe_display_path(&capture_report_path),
    });
    Ok(StepCapture {
        artifact,
        snapshot,
        snapshot_path,
        screenshot_path,
    })
}

fn same_session_metadata(case: &Value, case_dir: &Path) -> serde_json::Value {
    serde_json::json!({
        "required": true,
        "process": "single-mutter-child",
        "app_pid": fs::read_to_string(case_dir.join("app.pid"))
            .ok()
            .map(|pid| pid.trim().to_string()),
        "compositor_session": "single-headless-mutter",
        "renderer": "cairo",
        "theme": case.get("color_scheme").and_then(Value::as_str).unwrap_or("default"),
        "scale_factor": 1,
        "font_configuration": "isolated-gsettings-keyfile",
        "fixture": case.get("fixture").and_then(Value::as_str).unwrap_or(""),
        "window_size": case.get("size").cloned().unwrap_or_default(),
    })
}

fn run_case_action_with_optional_animation(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
    before: &StepCapture,
    prepared_actions: Vec<serde_json::Value>,
) -> Result<(serde_json::Value, Option<CapturedAnimationStream>), String> {
    let mut actions = prepared_actions;
    let mut captured_animation = None;
    let animation_report = if let Some(config) = animation_config(case)? {
        let stream = capture_animation_stream(client, case, case_dir, before, &config)?;
        actions.push(action_row(&stream.action));
        captured_animation = Some(stream);
        Some(artifacts::safe_display_path(
            &case_dir.join("animation/animation-report.json"),
        ))
    } else {
        let primary = activate_primary_case_action(client, case, case_dir)?;
        actions.push(action_row(&primary));
        None
    };

    let action_name = primary_action_name(case)?;
    artifacts::write_json(
        &case_dir.join("automation-actions.json"),
        &serde_json::json!({
            "schema_version": model::SUPPORTED_SCHEMA_VERSION,
            "actions": actions,
        }),
    )?;
    Ok((
        serde_json::json!({
            "action": action_name,
            "actions": actions,
            "artifact": artifacts::safe_display_path(&case_dir.join("automation-actions.json")),
            "animation_report": animation_report,
        }),
        captured_animation,
    ))
}

fn prepare_case_before_primary_action(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
) -> Result<Vec<serde_json::Value>, String> {
    let mut actions = Vec::new();
    if scenario_type(case)? == model::WORKSPACE_TREE_REVEAL_SCENARIO {
        prepare_workspace_tree_reveal_before_capture(client, case, case_dir, &mut actions)?;
        return Ok(actions);
    }
    if scenario_type(case)? == "replace-preview" {
        actions.push(action_row(&client.activate_window_action(
            "set-search-panel-visible",
            automation::ActionParameter::Bool(true),
        )?));
        actions.push(action_row(&client.activate_window_action(
            "set-search-panel-query",
            automation::ActionParameter::String("needle"),
        )?));
        let search_wait = client.wait_for_ready("search-complete", 10_000)?;
        append_automation_wait(case_dir, &search_wait)?;
        if !search_wait.ok {
            return Err(format!(
                "Automation1 workspace search failed: {}: {}",
                search_wait.status, search_wait.detail
            ));
        }
        wait_for_snapshot_predicate(
            client,
            case_dir,
            "dense workspace search results",
            Duration::from_secs(60),
            |snapshot| {
                let count_ready = snapshot
                    .pointer("/window/content_search/match_count")
                    .and_then(Value::as_u64)
                    .is_some_and(|count| count >= 140);
                let finished = snapshot
                    .pointer("/window/content_search/searching")
                    .and_then(Value::as_bool)
                    == Some(false);
                count_ready && finished
            },
        )?;
        let replacement = "界".repeat(32);
        actions.push(action_row(&client.activate_window_action(
            "set-search-panel-replace-query",
            automation::ActionParameter::String(&replacement),
        )?));
        return Ok(actions);
    }
    if !matches!(
        scenario_type(case)?,
        "minimap-sidebar" | model::MINIMAP_ZOOM_SCENARIO
    ) || case.get("viewport_position").and_then(Value::as_str) != Some("mid")
    {
        return Ok(actions);
    }

    actions.push(action_row(&client.activate_window_action(
        "set-search-query",
        automation::ActionParameter::String("line 0180"),
    )?));
    let search_wait = client.wait_for_ready("search-complete", 5_000)?;
    append_automation_wait(case_dir, &search_wait)?;
    if !search_wait.ok {
        return Err(format!(
            "Automation1 search-complete failed: {}: {}",
            search_wait.status, search_wait.detail
        ));
    }
    wait_for_snapshot_predicate(
        client,
        case_dir,
        "editor search query 'line 0180' with one match",
        Duration::from_millis(5_000),
        |snapshot| editor_search_has_one_match(snapshot, "line 0180"),
    )?;
    actions.push(action_row(&client.activate_window_action(
        "next-match",
        automation::ActionParameter::None,
    )?));
    let settle_wait = client.wait_for_ready("visual-geometry-settled", 5_000)?;
    append_automation_wait(case_dir, &settle_wait)?;
    if !settle_wait.ok {
        return Err(format!(
            "Automation1 visual-geometry-settled after search failed: {}: {}",
            settle_wait.status, settle_wait.detail
        ));
    }
    wait_for_snapshot_predicate(
        client,
        case_dir,
        "source-view scrolled to middle fixture line",
        Duration::from_millis(5_000),
        source_view_scrolled,
    )?;
    wait_for_mid_scroll_settled(client, case_dir)?;
    Ok(actions)
}

fn wait_for_snapshot_predicate<F>(
    client: &automation::AutomationClient,
    case_dir: &Path,
    description: &str,
    timeout: Duration,
    predicate: F,
) -> Result<(), String>
where
    F: Fn(&Value) -> bool,
{
    let deadline = Instant::now() + timeout;
    let mut last_snapshot_state = "not sampled".to_string();
    while Instant::now() < deadline {
        let snapshot = client.snapshot()?;
        if predicate(&snapshot) {
            append_snapshot_predicate_wait(case_dir, description, true, "ready")?;
            return Ok(());
        }
        last_snapshot_state = snapshot_predicate_state(&snapshot);
        thread::sleep(Duration::from_millis(100));
    }
    append_snapshot_predicate_wait(case_dir, description, false, &last_snapshot_state)?;
    Err(format!(
        "Automation1 snapshot predicate timed out: {description}: {last_snapshot_state}"
    ))
}

fn editor_search_has_one_match(snapshot: &Value, query: &str) -> bool {
    snapshot.pointer("/window/search/editor_search_visible") == Some(&Value::Bool(true))
        && snapshot
            .pointer("/window/search/editor_query")
            .and_then(Value::as_str)
            == Some(query)
        && snapshot
            .pointer("/window/search/editor_match_count")
            .and_then(Value::as_u64)
            == Some(1)
}

fn source_view_scrolled(snapshot: &Value) -> bool {
    visual_geometry(snapshot)
        .and_then(|geometry| geometry.get("scroll_anchors"))
        .and_then(Value::as_array)
        .is_some_and(|rows| {
            rows.iter().any(|row| {
                row.get("name").and_then(Value::as_str) == Some("source-view")
                    && row
                        .get("y_value_milli")
                        .and_then(Value::as_i64)
                        .is_some_and(|value| value > 0)
            })
        })
}

fn mid_scroll_signature(snapshot: &Value) -> Option<(i64, i64, VisualBox)> {
    let nm = visual_geometry(snapshot)?.get("native_minimap")?;
    let sv_y = nm
        .pointer("/source_view_vadjustment/value_milli")
        .and_then(Value::as_i64)?;
    let sm_y = nm
        .pointer("/source_map_vadjustment/value_milli")
        .and_then(Value::as_i64)?;
    let vp_rect = surface_box(snapshot, "minimap-native-viewport").ok()?;
    Some((sv_y, sm_y, vp_rect))
}

fn wait_for_mid_scroll_settled(
    client: &automation::AutomationClient,
    case_dir: &Path,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(5_000);
    let mut prev: Option<(i64, i64, VisualBox)> = None;
    let mut last_state = "not sampled".to_string();
    while Instant::now() < deadline {
        let snapshot = client.snapshot()?;
        if source_view_scrolled(&snapshot)
            && let Some(sig) = mid_scroll_signature(&snapshot)
        {
            if prev == Some(sig) {
                let wait = client.wait_for_ready("visual-geometry-settled", 5_000)?;
                append_automation_wait(case_dir, &wait)?;
                if !wait.ok {
                    return Err(format!(
                        "Automation1 visual-geometry-settled after mid-scroll settle failed: {}: {}",
                        wait.status, wait.detail
                    ));
                }
                append_snapshot_predicate_wait(
                    case_dir,
                    "source-view mid-scroll stabilized",
                    true,
                    "ready",
                )?;
                return Ok(());
            }
            prev = Some(sig);
        }
        last_state = snapshot_predicate_state(&snapshot);
        thread::sleep(Duration::from_millis(120));
    }
    append_snapshot_predicate_wait(
        case_dir,
        "source-view mid-scroll stabilized",
        false,
        &last_state,
    )?;
    Err(format!(
        "Automation1 mid-scroll stabilization timed out: {last_state}"
    ))
}

fn snapshot_predicate_state(snapshot: &Value) -> String {
    let search = snapshot
        .pointer("/window/search")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let scroll = visual_geometry(snapshot)
        .and_then(|geometry| geometry.get("scroll_anchors"))
        .cloned()
        .unwrap_or_else(|| serde_json::json!([]));
    serde_json::json!({
        "search": search,
        "scroll_anchors": scroll,
    })
    .to_string()
}

fn append_snapshot_predicate_wait(
    case_dir: &Path,
    description: &str,
    ok: bool,
    detail: &str,
) -> Result<(), String> {
    append_automation_wait_line(
        case_dir,
        &format!(
            "predicate=snapshot:{description} ok={ok} status={} detail={detail}",
            if ok { "ready" } else { "timeout" }
        ),
    )
}

/// The All Tabs popover case's target-state action.
const ALL_TABS_VISIBLE_ACTION: &str = "set-all-tabs-visible";
/// The query the All Tabs popover case types: every fixture tab matches it
/// (`tab-NN.txt`), so the filtered list still scrolls at the minimum size.
const ALL_TABS_POPOVER_QUERY: &str = "tab-";

fn activate_primary_case_action(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
) -> Result<automation::AutomationArtifactRow, String> {
    if scenario_type(case)? == model::WORKSPACE_TREE_REVEAL_SCENARIO {
        let plan = workspace_tree_reveal_plan(case, case_dir)?;
        return activate_reveal(client, &plan.target);
    }
    if scenario_type(case)? == model::ALL_TABS_POPOVER_SCENARIO {
        // Open through the target-state action, then type a query through
        // the popover's own search entry once it shows.
        let open = client.activate_window_action(
            ALL_TABS_VISIBLE_ACTION,
            automation::ActionParameter::Bool(true),
        )?;
        wait_for_snapshot_predicate(
            client,
            case_dir,
            "All Tabs popover visible",
            Duration::from_secs(10),
            |snapshot| {
                snapshot.pointer("/window/surfaces/all_tabs_popover_visible")
                    == Some(&Value::Bool(true))
            },
        )?;
        client.activate_window_action(
            "set-all-tabs-query",
            automation::ActionParameter::String(ALL_TABS_POPOVER_QUERY),
        )?;
        return Ok(open);
    }
    client.activate_window_action(
        primary_action_name(case)?,
        automation::ActionParameter::None,
    )
}

/// Activate `win.reveal-workspace-path` for one absolute fixture path.
///
/// The returned row names only the action; the path parameter is never
/// written to an artifact, so synthetic file names stay in the fixture tree.
fn activate_reveal(
    client: &automation::AutomationClient,
    target: &Path,
) -> Result<automation::AutomationArtifactRow, String> {
    let target = target
        .to_str()
        .ok_or_else(|| "workspace reveal fixture path is not UTF-8".to_string())?;
    client.activate_window_action(
        REVEAL_WORKSPACE_PATH_ACTION,
        automation::ActionParameter::String(target),
    )
}

/// Recompute the reveal fixture plan for one case from its case directory.
fn workspace_tree_reveal_plan(
    case: &Value,
    case_dir: &Path,
) -> Result<reveal_fixture::RevealFixturePlan, String> {
    let fixture_kind = required_string(case, "fixture_kind")?;
    reveal_fixture::plan(fixture_kind, &reveal_fixture::tree_root(case_dir))
}

/// Seed the reveal fixture's folder tree and `workspaces.json`.
fn prepare_workspace_tree_reveal_fixture(
    case: &Value,
    case_dir: &Path,
    data_dir: &Path,
) -> Result<(), String> {
    if scenario_type(case)? != model::WORKSPACE_TREE_REVEAL_SCENARIO {
        return Ok(());
    }
    let plan = workspace_tree_reveal_plan(case, case_dir)?;
    reveal_fixture::materialize(&plan, data_dir)
}

/// Bring a reveal case to its before-capture state.
///
/// Every case waits for the workspace tree to load. `already-visible` then
/// reveals an earlier row so the folder is expanded and the target is drawn on
/// screen at rest, which is the state the at-rest manifest protects.
fn prepare_workspace_tree_reveal_before_capture(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
    actions: &mut Vec<Value>,
) -> Result<(), String> {
    let refresh = client.wait_for_ready("workspace-refresh-complete", REVEAL_WAIT_TIMEOUT_MS)?;
    append_automation_wait(case_dir, &refresh)?;
    if !refresh.ok {
        return Err(format!(
            "Automation1 workspace-refresh-complete before reveal failed: {}: {}",
            refresh.status, refresh.detail
        ));
    }
    let plan = workspace_tree_reveal_plan(case, case_dir)?;
    let Some(setup_target) = plan.setup_target.as_deref() else {
        return Ok(());
    };
    actions.push(action_row(&activate_reveal(client, setup_target)?));
    for predicate in [WORKSPACE_PATH_REVEALED_PREDICATE, "visual-geometry-settled"] {
        let wait = client.wait_for_ready(predicate, REVEAL_WAIT_TIMEOUT_MS)?;
        append_automation_wait(case_dir, &wait)?;
        if !wait.ok {
            return Err(format!(
                "Automation1 {predicate} after the setup reveal failed: {}: {}",
                wait.status, wait.detail
            ));
        }
    }
    Ok(())
}

struct CapturedAnimationStream {
    action: automation::AutomationArtifactRow,
    animation_dir: PathBuf,
    crops_dir: PathBuf,
    config: AnimationConfig,
    baseline: AnimationBaseline,
    samples: Vec<GeometrySample>,
    frame_paths: Vec<PathBuf>,
    wall_started: SystemTime,
    action_started_ms: u64,
}

/// Whether the recorder has written at least one stream frame yet.
fn first_stream_frame_present(frames_dir: &Path) -> bool {
    fs::read_dir(frames_dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("stream-frame-")
        })
    })
}

/// Poll until the first stream frame exists or `timeout` elapses.
///
/// Returns whether a frame appeared; a bounded miss is not fatal, so the caller
/// proceeds and the proof reports the missing capture as it always has.
fn wait_for_first_stream_frame(frames_dir: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if first_stream_frame_present(frames_dir) {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    first_stream_frame_present(frames_dir)
}

fn capture_animation_stream(
    client: &automation::AutomationClient,
    case: &Value,
    case_dir: &Path,
    before: &StepCapture,
    config: &AnimationConfig,
) -> Result<CapturedAnimationStream, String> {
    let animation_dir = case_dir.join("animation");
    let frames_dir = animation_dir.join("frames");
    let crops_dir = animation_dir.join("crops");
    fs::create_dir_all(&frames_dir)
        .map_err(|error| format!("cannot create {}: {error}", frames_dir.display()))?;
    fs::create_dir_all(&crops_dir)
        .map_err(|error| format!("cannot create {}: {error}", crops_dir.display()))?;

    let baseline = detect_animation_baseline(before, &config.anchor_specs, &crops_dir)?;
    let wall_started = SystemTime::now();
    let started = Instant::now();
    let frame_pattern = frames_dir.join("stream-frame-%03d.png");
    let mut recording = capture::start_monitor_frame_recording(
        config.stream_frame_count,
        &frame_pattern,
        &animation_dir.join("stream-gst.log"),
    )?;

    // Wait until the recorder has actually written its first frame before
    // triggering the animation, instead of assuming the pipeline is live after
    // a fixed delay. pipewiresrc negotiation can take hundreds of milliseconds
    // to deliver its first buffer; when it did, the whole sidebar animation ran
    // and settled inside that startup stall (observed as one 700ms gap before
    // the stream reached its steady ~33ms cadence), so not one frame captured
    // the motion and no frame could map to an intermediate geometry sample.
    // This is a capture precondition -- an animation triggered before the
    // camera is rolling cannot be recorded -- not a timing estimate, so it
    // cannot make a wrong frame pass; it only stops the recorder from missing
    // the event. A bounded miss still falls through to the existing proof,
    // which reports the absent intermediate frame as before.
    wait_for_first_stream_frame(&frames_dir, ANIMATION_FIRST_FRAME_TIMEOUT);
    thread::sleep(ANIMATION_RECORDING_ATTACH_DELAY);
    let action_started_ms = duration_millis(started.elapsed());
    let action = activate_primary_case_action(client, case, case_dir)?;

    // Sample geometry for as long as the recorder is capturing, so every
    // captured frame has a geometry sample near it. Stopping at a fixed
    // `stream_timeout` shorter than the capture left the trailing frames
    // (captured after sampling stopped) with no sample to pair against, and the
    // proof correctly failed them as stale. The recorder exiting is the true
    // end of capture; `stream_timeout` stays only as a generous safety cap so a
    // hung recorder cannot sample forever.
    let mut samples = Vec::new();
    let safety_deadline = started + config.stream_timeout + ANIMATION_SAMPLING_SAFETY_MARGIN;
    loop {
        let snapshot = client.snapshot()?;
        samples.push(animation_geometry_sample(
            &snapshot,
            duration_millis(started.elapsed()),
        ));
        if recording.has_exited()? || Instant::now() >= safety_deadline {
            break;
        }
        thread::sleep(config.sample_interval);
    }
    recording.stop(ANIMATION_RECORDING_STOP_TIMEOUT)?;
    assign_zoom_transition_phases(case, &before.snapshot, action_started_ms, &mut samples);

    let frames = frame_paths(&frames_dir)?;
    Ok(CapturedAnimationStream {
        action,
        animation_dir,
        crops_dir,
        config: config.clone(),
        baseline,
        samples,
        frame_paths: frames,
        wall_started,
        action_started_ms,
    })
}

fn finalize_animation_report(
    case: &Value,
    after: &StepCapture,
    captured: &CapturedAnimationStream,
) -> Result<(), String> {
    let settled_after = if scenario_type(case)? == model::MINIMAP_ZOOM_SCENARIO {
        Some(detect_animation_baseline(
            after,
            &captured.config.anchor_specs,
            &captured.crops_dir,
        )?)
    } else {
        None
    };
    let settled_rows = settled_after.as_ref().map(|after_data| &after_data.rows);
    let report = build_animation_report(AnimationReportInput {
        case,
        config: &captured.config,
        baseline: &captured.baseline,
        settled_after: settled_rows,
        samples: &captured.samples,
        frame_paths: &captured.frame_paths,
        wall_started: captured.wall_started,
        action_started_ms: captured.action_started_ms,
        crops_dir: &captured.crops_dir,
    })?;
    let status = report
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("failed")
        .to_string();
    let failure_reason = report
        .get("failure_reason")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    artifacts::write_artifact(
        &captured.animation_dir.join("animation-report.json"),
        artifacts::ProofArtifactKind::AnimationReport,
        &report,
    )?;
    if status != "passed" {
        return Err(format!(
            "animation-frame proof failed: {}",
            failure_reason.unwrap_or_else(|| "animation-report status was not passed".to_string())
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct AnimationReportInput<'a> {
    case: &'a Value,
    config: &'a AnimationConfig,
    baseline: &'a AnimationBaseline,
    settled_after: Option<&'a HashMap<String, BaselineAnchor>>,
    samples: &'a [GeometrySample],
    frame_paths: &'a [PathBuf],
    wall_started: SystemTime,
    action_started_ms: u64,
    crops_dir: &'a Path,
}

fn build_animation_report(input: AnimationReportInput<'_>) -> Result<Value, String> {
    let AnimationReportInput {
        case,
        config,
        baseline,
        settled_after,
        samples,
        frame_paths,
        wall_started,
        action_started_ms,
        crops_dir,
    } = input;
    let mut frames = Vec::new();
    let mut failures = Vec::new();
    let mut max_row_drift = 0i64;
    let mut max_sample_skew_observed_ms = None;
    let mut status = "passed";
    let mut failure_reason = None;

    if frame_paths.is_empty() {
        status = "failed";
        failure_reason = Some("stream animation capture produced no PNG frames".to_string());
    }

    for (frame_index, frame_path) in frame_paths.iter().enumerate() {
        let elapsed_ms = animation_frame_elapsed_ms(
            frame_path,
            wall_started,
            frame_index,
            config.sample_interval,
        );
        let (sample, sample_skew_ms) =
            animation_sample_for_frame(samples, elapsed_ms, config.max_sample_skew_ms);
        if let Some(sample_skew_ms) = sample_skew_ms {
            max_sample_skew_observed_ms = Some(
                max_sample_skew_observed_ms
                    .map_or(sample_skew_ms, |value: u64| value.max(sample_skew_ms)),
            );
        }
        let snapshot = sample.map_or_else(
            || baseline.snapshot.clone(),
            |sample| sample.snapshot.clone(),
        );
        let snapshot_path =
            frame_path.with_file_name(format!("frame-{frame_index:03}-geometry-snapshot.json"));
        artifacts::write_json(&snapshot_path, &snapshot)?;
        let frame = if let Some(sample) = sample {
            evaluate_animation_frame(AnimationFrameInput {
                case,
                frame_index,
                elapsed_ms,
                snapshot: &snapshot,
                frame_path,
                snapshot_path: &snapshot_path,
                baseline_snapshot: &baseline.snapshot,
                baseline: &baseline.rows,
                anchor_specs: &config.anchor_specs,
                crops_dir,
                max_screen_y_delta: config.max_screen_y_delta,
                mapped_sample_elapsed_ms: Some(sample.elapsed_ms),
                sample_skew_ms,
                sidebar_phase: &sample.sidebar_phase,
                transition_phase: sample.effective_transition_phase(),
            })?
        } else {
            stale_animation_frame_report(
                frame_index,
                elapsed_ms,
                frame_path,
                &snapshot_path,
                config.max_sample_skew_ms,
                sample_skew_ms,
            )
        };
        max_row_drift = max_row_drift.max(
            frame
                .get("max_row_drift")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        );
        if frame.get("status").and_then(Value::as_str) != Some("passed") {
            status = "failed";
            failures.push(frame.clone());
        }
        frames.push(frame);
    }

    if scenario_type(case)? == model::MINIMAP_ZOOM_SCENARIO
        && let Some(monotonicity_error) = verify_zoom_animation_monotonicity(
            case,
            &mut frames,
            &baseline.rows,
            settled_after,
            &config.anchor_specs,
            config.max_screen_y_delta,
        )
    {
        status = "failed";
        if failure_reason.is_none() {
            failure_reason = Some(monotonicity_error);
        }
        failures = frames
            .iter()
            .filter(|frame| frame.get("status").and_then(Value::as_str) != Some("passed"))
            .cloned()
            .collect();
    }

    let is_zoom_case = scenario_type(case)? == model::MINIMAP_ZOOM_SCENARIO;
    let intermediate_geometry_sample_count = samples
        .iter()
        .filter(|sample| sample.is_intermediate())
        .count();
    let mapped_intermediate_frame_count = frames
        .iter()
        .filter(|frame| {
            frame.get("sidebar_phase").and_then(Value::as_str) == Some("intermediate")
                || frame.get("transition_phase").and_then(Value::as_str) == Some("intermediate")
        })
        .count();
    if config.require_intermediate_geometry && intermediate_geometry_sample_count == 0 {
        status = "failed";
        failure_reason = Some(
            if is_zoom_case {
                "animation sampling did not observe intermediate zoom geometry"
            } else {
                "animation sampling did not observe intermediate sidebar geometry"
            }
            .to_string(),
        );
    } else if config.require_intermediate_geometry && mapped_intermediate_frame_count == 0 {
        status = "failed";
        failure_reason = Some(
            if is_zoom_case {
                "animation stream did not capture a PNG frame mapped to intermediate zoom geometry"
            } else {
                "animation stream did not capture a PNG frame mapped to intermediate sidebar geometry"
            }
            .to_string(),
        );
    }
    if failure_reason.is_none() {
        failure_reason = animation_failure_reason(&failures);
    }

    Ok(serde_json::json!({
        "schema_version": model::SUPPORTED_SCHEMA_VERSION,
        "status": status,
        "capture_mode": "stream",
        "invariant_id": config.invariant_id,
        "stream_frame_count": config.stream_frame_count,
        "stream_timeout_ms": duration_millis(config.stream_timeout),
        "sample_interval_ms": duration_millis(config.sample_interval),
        "max_sample_skew_ms": config.max_sample_skew_ms,
        "max_sample_skew_observed_ms": max_sample_skew_observed_ms,
        "action_started_ms": action_started_ms,
        "sampled_frame_count": frames.len(),
        "geometry_sample_count": samples.len(),
        "intermediate_geometry_sample_count": intermediate_geometry_sample_count,
        "mapped_intermediate_frame_count": mapped_intermediate_frame_count,
        "phase_sequence": animation_phase_sequence(samples),
        "max_screen_y_delta": config.max_screen_y_delta,
        "max_row_drift": max_row_drift,
        "baseline": baseline.report,
        "geometry_samples": samples.iter().map(bounded_animation_geometry_sample).collect::<Vec<_>>(),
        "frames": frames,
        "failures": summarize_animation_failures(&failures),
        "failure_reason": failure_reason,
        "animation_frame_evidence": animation_evidence_from_report(
            status,
            config,
            frames.len(),
            mapped_intermediate_frame_count,
            max_sample_skew_observed_ms,
            &frames,
        ),
    }))
}

fn animation_evidence_from_report(
    status: &str,
    config: &AnimationConfig,
    sampled_frame_count: usize,
    mapped_intermediate_frame_count: usize,
    max_sample_skew_observed_ms: Option<u64>,
    frames: &[Value],
) -> Value {
    serde_json::json!({
        "status": status,
        "capture_mode": "stream",
        "invariant_id": config.invariant_id,
        "sampled_frame_count": sampled_frame_count,
        "mapped_intermediate_frame_count": mapped_intermediate_frame_count,
        "max_sample_skew_ms": config.max_sample_skew_ms,
        "max_sample_skew_observed_ms": max_sample_skew_observed_ms,
        "frames": frames,
    })
}

#[derive(Clone, Debug)]
struct AnimationConfig {
    invariant_id: String,
    stream_frame_count: u32,
    stream_timeout: Duration,
    sample_interval: Duration,
    max_sample_skew_ms: u64,
    max_screen_y_delta: i64,
    require_intermediate_geometry: bool,
    anchor_specs: Vec<AnimationAnchorSpec>,
}

#[derive(Clone, Debug)]
struct AnimationAnchorSpec {
    name: String,
    detector: String,
    min_pixels: usize,
    crop_surface: Option<String>,
    crop_insets: Option<Insets>,
    source: Value,
}

#[derive(Clone, Debug)]
struct GeometrySample {
    elapsed_ms: u64,
    sidebar_phase: String,
    transition_phase: Option<String>,
    snapshot: Value,
}

impl GeometrySample {
    fn effective_transition_phase(&self) -> &str {
        self.transition_phase
            .as_deref()
            .unwrap_or(self.sidebar_phase.as_str())
    }

    fn is_intermediate(&self) -> bool {
        self.sidebar_phase == "intermediate"
            || self.transition_phase.as_deref() == Some("intermediate")
    }
}

#[derive(Clone, Debug)]
struct AnimationBaseline {
    report: Value,
    snapshot: Value,
    rows: HashMap<String, BaselineAnchor>,
}

#[derive(Clone, Copy, Debug)]
struct BaselineAnchor {
    row_y: Option<i32>,
}

fn animation_config(case: &Value) -> Result<Option<AnimationConfig>, String> {
    let Some(config) = case
        .pointer("/manifest/animation_sampling")
        .and_then(Value::as_object)
    else {
        return Ok(None);
    };
    if !config
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true)
    {
        return Ok(None);
    }
    let capture_mode = config
        .get("capture_mode")
        .and_then(Value::as_str)
        .unwrap_or("stream");
    if capture_mode != "stream" {
        return Err(format!(
            "unsupported animation capture_mode {capture_mode}; Rust live proof requires stream"
        ));
    }
    let required_anchors = config
        .get("required_anchors")
        .and_then(Value::as_array)
        .map_or_default(|anchors| {
            anchors
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect::<Vec<_>>()
        });
    let anchor_specs = animation_anchor_specs(case, &required_anchors)?;
    Ok(Some(AnimationConfig {
        invariant_id: config
            .get("invariant_id")
            .and_then(Value::as_str)
            .unwrap_or(DEFAULT_ANIMATION_INVARIANT_ID)
            .to_string(),
        stream_frame_count: config
            .get("stream_frame_count")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(DEFAULT_ANIMATION_STREAM_FRAME_COUNT),
        stream_timeout: Duration::from_millis(
            config
                .get("stream_timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| duration_millis(DEFAULT_ANIMATION_STREAM_TIMEOUT)),
        ),
        sample_interval: Duration::from_millis(
            config
                .get("sample_interval_ms")
                .and_then(Value::as_u64)
                .unwrap_or_else(|| duration_millis(DEFAULT_ANIMATION_SAMPLE_INTERVAL)),
        ),
        max_sample_skew_ms: config
            .get("max_sample_skew_ms")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_ANIMATION_MAX_SAMPLE_SKEW_MS),
        max_screen_y_delta: config
            .get("max_screen_y_delta")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        require_intermediate_geometry: config
            .get("require_intermediate_geometry")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        anchor_specs,
    }))
}

fn animation_anchor_specs(
    case: &Value,
    required_anchors: &[String],
) -> Result<Vec<AnimationAnchorSpec>, String> {
    let specs = case
        .pointer("/manifest/pixel_anchors")
        .and_then(Value::as_array)
        .ok_or_else(|| "animation_sampling requires manifest pixel_anchors".to_string())?;
    let selected = specs
        .iter()
        .filter(|spec| {
            required_anchors.is_empty()
                || spec
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|name| required_anchors.iter().any(|required| required == name))
        })
        .map(parse_animation_anchor_spec)
        .collect::<Result<Vec<_>, _>>()?;
    let selected_names = selected
        .iter()
        .map(|spec| spec.name.as_str())
        .collect::<Vec<_>>();
    let missing = required_anchors
        .iter()
        .filter(|required| !selected_names.iter().any(|selected| selected == required))
        .cloned()
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(format!(
            "animation_sampling references unknown pixel anchors: {}",
            missing.join(", ")
        ));
    }
    if selected.is_empty() {
        return Err("animation_sampling selected no pixel anchors".to_string());
    }
    Ok(selected)
}

fn parse_animation_anchor_spec(value: &Value) -> Result<AnimationAnchorSpec, String> {
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "pixel anchor is missing name".to_string())?
        .to_string();
    let detector = value
        .get("detector")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("pixel anchor {name} is missing detector"))?
        .to_string();
    let min_pixels = value
        .get("min_pixels")
        .and_then(Value::as_u64)
        .and_then(|value| usize::try_from(value).ok())
        .unwrap_or(1);
    let crop_surface = value
        .get("crop_surface")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let crop_insets = value.get("crop_insets").and_then(parse_insets);
    Ok(AnimationAnchorSpec {
        name,
        detector,
        min_pixels,
        crop_surface,
        crop_insets,
        source: value.clone(),
    })
}

fn parse_insets(value: &Value) -> Option<Insets> {
    Some(Insets::from_value(value))
}

fn detect_animation_baseline(
    before: &StepCapture,
    anchor_specs: &[AnimationAnchorSpec],
    crops_dir: &Path,
) -> Result<AnimationBaseline, String> {
    let mut report_rows = serde_json::Map::new();
    let mut rows = HashMap::new();
    for spec in anchor_specs {
        let crop_path = crops_dir.join(format!(
            "{}-baseline-anchor.png",
            safe_anchor_name(&spec.name)
        ));
        let detection = png::detect_pixel_anchor_in_file(
            &before.screenshot_path,
            &spec.name,
            rect_for_anchor_search(&before.snapshot, spec)?,
            &spec.detector,
            spec.min_pixels,
            Some(&crop_path),
        )?;
        rows.insert(
            spec.name.clone(),
            BaselineAnchor {
                row_y: detection.row_y,
            },
        );
        report_rows.insert(
            spec.name.clone(),
            serde_json::json!({
                "spec": spec.source,
                "status": detection.status,
                "row_y": detection.row_y,
                "crop": artifacts::safe_display_path(&crop_path),
                "detection": detection,
            }),
        );
    }
    Ok(AnimationBaseline {
        report: serde_json::json!({
            "screenshot": artifacts::safe_display_path(&before.screenshot_path),
            "snapshot": artifacts::safe_display_path(&before.snapshot_path),
            "anchors": report_rows,
            "relationships": [],
        }),
        snapshot: before.snapshot.clone(),
        rows,
    })
}

#[derive(Clone, Copy)]
struct AnimationFrameInput<'a> {
    case: &'a Value,
    frame_index: usize,
    elapsed_ms: u64,
    snapshot: &'a Value,
    frame_path: &'a Path,
    snapshot_path: &'a Path,
    baseline_snapshot: &'a Value,
    baseline: &'a HashMap<String, BaselineAnchor>,
    anchor_specs: &'a [AnimationAnchorSpec],
    crops_dir: &'a Path,
    max_screen_y_delta: i64,
    mapped_sample_elapsed_ms: Option<u64>,
    sample_skew_ms: Option<u64>,
    sidebar_phase: &'a str,
    transition_phase: &'a str,
}

fn evaluate_animation_frame(input: AnimationFrameInput<'_>) -> Result<Value, String> {
    let AnimationFrameInput {
        case,
        frame_index,
        elapsed_ms,
        snapshot,
        frame_path,
        snapshot_path,
        baseline_snapshot,
        baseline,
        anchor_specs,
        crops_dir,
        max_screen_y_delta,
        mapped_sample_elapsed_ms,
        sample_skew_ms,
        sidebar_phase,
        transition_phase,
    } = input;
    let is_zoom_scenario = scenario_type(case)? == model::MINIMAP_ZOOM_SCENARIO;
    let is_mid_viewport = case.get("viewport_position").and_then(Value::as_str) == Some("mid");
    let mut status = "passed";
    let mut anchors = Vec::new();
    let mut app_vs_rendered_disagreements = Vec::new();
    let mut max_row_drift = 0i64;
    for spec in anchor_specs {
        let fixed_on_top_only = spec
            .source
            .get("fixed_on_top_viewport_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let zoom_moving_anchor = is_zoom_scenario && (!fixed_on_top_only || is_mid_viewport);
        let crop_path = crops_dir.join(format!(
            "{}-frame-{frame_index:03}-anchor.png",
            safe_anchor_name(&spec.name)
        ));
        let detection = png::detect_pixel_anchor_in_file(
            frame_path,
            &spec.name,
            rect_for_anchor_search(snapshot, spec)?,
            &spec.detector,
            spec.min_pixels,
            Some(&crop_path),
        )?;
        let baseline_row_y = baseline.get(&spec.name).and_then(|row| row.row_y);
        let row_delta_from_baseline = detection
            .row_y
            .zip(baseline_row_y)
            .map(|(frame_row, baseline_row)| i64::from((frame_row - baseline_row).abs()));
        if let Some(delta) = row_delta_from_baseline {
            max_row_drift = max_row_drift.max(delta);
        }
        let app_geometry = app_pixel_anchor_geometry(baseline_snapshot, snapshot, &spec.name);
        let mut row_status = "passed";
        let mut diagnostics = Vec::new();
        let exceeded_fixed_drift = !zoom_moving_anchor
            && row_delta_from_baseline.is_none_or(|delta| delta > max_screen_y_delta);
        if detection.status != "passed" || exceeded_fixed_drift {
            row_status = "failed";
            status = "failed";
            if !zoom_moving_anchor
                && let Some(app_delta) = app_geometry
                    .as_ref()
                    .and_then(|geometry| geometry.get("screen_y_delta"))
                    .and_then(Value::as_i64)
                && app_delta <= max_screen_y_delta
                && row_delta_from_baseline.is_some_and(|delta| delta > max_screen_y_delta)
            {
                let diagnostic = serde_json::json!({
                    "name": spec.name,
                    "status": "animation-app-vs-rendered-anchor-disagreement",
                    "app_screen_y_delta": app_delta,
                    "rendered_screen_y_delta": row_delta_from_baseline,
                    "max_screen_y_delta": max_screen_y_delta,
                });
                diagnostics.push(diagnostic.clone());
                app_vs_rendered_disagreements.push(diagnostic);
            }
        }
        anchors.push(serde_json::json!({
            "name": spec.name,
            "detector": spec.detector,
            "status": row_status,
            "baseline_row_y": baseline_row_y,
            "frame_row_y": detection.row_y,
            "row_delta_from_baseline": row_delta_from_baseline,
            "max_screen_y_delta": max_screen_y_delta,
            "detection": detection,
            "crop": artifacts::safe_display_path(&crop_path),
            "app_geometry": app_geometry,
            "diagnostics": diagnostics,
        }));
    }
    let relationships = evaluate_animation_relationships(case, baseline, &anchors);
    if relationships
        .iter()
        .any(|row| row.get("status").and_then(Value::as_str) != Some("passed"))
    {
        status = "failed";
    }
    Ok(serde_json::json!({
        "frame_index": frame_index,
        "elapsed_ms": elapsed_ms,
        "mapped_sample_elapsed_ms": mapped_sample_elapsed_ms,
        "sample_skew_ms": sample_skew_ms,
        "sidebar_phase": sidebar_phase,
        "transition_phase": transition_phase,
        "status": status,
        "screenshot": artifacts::safe_display_path(frame_path),
        "snapshot": artifacts::safe_display_path(snapshot_path),
        "max_row_drift": max_row_drift,
        "anchors": anchors,
        "relationships": relationships,
        "app_vs_rendered_disagreements": app_vs_rendered_disagreements,
        "surfaces": selected_surface_rows(snapshot),
        "native_minimap": visual_geometry(snapshot).and_then(|geometry| geometry.get("native_minimap")).cloned(),
        "scroll_anchors": visual_geometry(snapshot).and_then(|geometry| geometry.get("scroll_anchors")).cloned().unwrap_or_default(),
    }))
}

fn stale_animation_frame_report(
    frame_index: usize,
    elapsed_ms: u64,
    frame_path: &Path,
    snapshot_path: &Path,
    max_sample_skew_ms: u64,
    sample_skew_ms: Option<u64>,
) -> Value {
    serde_json::json!({
        "frame_index": frame_index,
        "elapsed_ms": elapsed_ms,
        "mapped_sample_elapsed_ms": Value::Null,
        "sample_skew_ms": sample_skew_ms,
        "sidebar_phase": "unmapped",
        "status": "failed",
        "failure_reason": "stale-frame-geometry-pairing",
        "screenshot": artifacts::safe_display_path(frame_path),
        "snapshot": artifacts::safe_display_path(snapshot_path),
        "max_sample_skew_ms": max_sample_skew_ms,
        "max_row_drift": 0,
        "anchors": [],
        "relationships": [],
        "app_vs_rendered_disagreements": [],
        "surfaces": [],
        "native_minimap": Value::Null,
        "scroll_anchors": [],
    })
}

fn animation_sample_for_frame(
    samples: &[GeometrySample],
    frame_elapsed_ms: u64,
    max_sample_skew_ms: u64,
) -> (Option<&GeometrySample>, Option<u64>) {
    let Some(nearest) = samples
        .iter()
        .min_by_key(|sample| sample.elapsed_ms.abs_diff(frame_elapsed_ms))
    else {
        return (None, None);
    };
    let skew = nearest.elapsed_ms.abs_diff(frame_elapsed_ms);
    if skew > max_sample_skew_ms {
        (None, Some(skew))
    } else {
        (Some(nearest), Some(skew))
    }
}

fn animation_geometry_sample(snapshot: &Value, elapsed_ms: u64) -> GeometrySample {
    let sidebar = surface_box(snapshot, "workspace-sidebar-transition")
        .or_else(|_| surface_box(snapshot, "workspace-sidebar"));
    let sidebar_phase = match sidebar {
        Ok(sidebar) if sidebar.x == 0 => "shown",
        Ok(sidebar) if sidebar.x == -sidebar.width => "hidden",
        Ok(sidebar) if -sidebar.width < sidebar.x && sidebar.x < 0 => "intermediate",
        Ok(_) => "unknown",
        Err(_) => "unavailable",
    }
    .to_string();
    GeometrySample {
        elapsed_ms,
        sidebar_phase,
        transition_phase: None,
        snapshot: snapshot.clone(),
    }
}

fn assign_zoom_transition_phases(
    case: &Value,
    before_snapshot: &Value,
    action_started_ms: u64,
    samples: &mut [GeometrySample],
) {
    if case
        .pointer("/manifest/scenario_type")
        .and_then(Value::as_str)
        != Some(model::MINIMAP_ZOOM_SCENARIO)
        || samples.is_empty()
    {
        return;
    }
    let zoom_of = |snapshot: &Value| {
        snapshot
            .pointer("/window/surfaces/zoom_level")
            .and_then(Value::as_u64)
    };
    let anchor_rect_of = |snapshot: &Value| {
        surface_box(snapshot, "minimap-native-viewport")
            .ok()
            .map(|r| (r.x, r.y, r.width, r.height))
    };
    let before_zoom = zoom_of(before_snapshot);
    let before_rect = anchor_rect_of(before_snapshot);
    let final_zoom = samples.last().and_then(|s| zoom_of(&s.snapshot));
    let final_rect = samples.last().and_then(|s| anchor_rect_of(&s.snapshot));
    let settled_start_idx = samples
        .iter()
        .enumerate()
        .find(|(idx, _)| {
            samples[*idx..].iter().all(|later| {
                zoom_of(&later.snapshot) == final_zoom
                    && anchor_rect_of(&later.snapshot) == final_rect
            })
        })
        .map_or_else(|| samples.len().saturating_sub(1), |(idx, _)| idx);

    for (idx, sample) in samples.iter_mut().enumerate() {
        let sample_zoom = zoom_of(&sample.snapshot);
        let sample_rect = anchor_rect_of(&sample.snapshot);
        let phase = if sample.elapsed_ms < action_started_ms
            || (sample_zoom == before_zoom && sample_rect == before_rect)
        {
            "before"
        } else if idx < settled_start_idx || sample_rect != final_rect || sample_zoom != final_zoom
        {
            "intermediate"
        } else {
            "after"
        };
        sample.transition_phase = Some(phase.to_string());
    }
}

fn verify_zoom_animation_monotonicity(
    case: &Value,
    frames: &mut [Value],
    baseline: &HashMap<String, BaselineAnchor>,
    settled_after: Option<&HashMap<String, BaselineAnchor>>,
    anchor_specs: &[AnimationAnchorSpec],
    max_screen_y_delta: i64,
) -> Option<String> {
    let tol = max_screen_y_delta.max(1);
    let viewport_position = case
        .get("viewport_position")
        .and_then(Value::as_str)
        .unwrap_or("top");
    let zoom_out = case
        .get("direction")
        .and_then(Value::as_str)
        .is_some_and(|dir| dir == "out")
        || case
            .get("case_id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.contains("zoom-out"));
    let mut first_error = None;
    for spec in anchor_specs {
        let Some(start_row) = baseline.get(&spec.name).and_then(|row| row.row_y) else {
            return Some(format!(
                "zoom anchor {} is missing baseline row detection",
                spec.name
            ));
        };
        let rows: Vec<(usize, i32)> = frames
            .iter()
            .enumerate()
            .filter_map(|(idx, frame)| {
                let anchor = frame
                    .get("anchors")
                    .and_then(Value::as_array)?
                    .iter()
                    .find(|a| a.get("name").and_then(Value::as_str) == Some(spec.name.as_str()))?;
                if anchor.get("status").and_then(Value::as_str) != Some("passed") {
                    return None;
                }
                anchor
                    .get("frame_row_y")
                    .and_then(Value::as_i64)
                    .and_then(|r| i32::try_from(r).ok())
                    .map(|row| (idx, row))
            })
            .collect();
        if rows.is_empty() {
            return Some(format!(
                "zoom anchor {} had no passed stream frame detections",
                spec.name
            ));
        }
        let end_row = if let Some(after_rows) = settled_after {
            let Some(settled) = after_rows.get(&spec.name).and_then(|row| row.row_y) else {
                return Some(format!(
                    "zoom anchor {} is missing settled after row detection",
                    spec.name
                ));
            };
            settled
        } else {
            rows[rows.len() - 1].1
        };

        let fixed_on_top = spec
            .source
            .get("fixed_on_top_viewport_only")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && viewport_position == "top";
        let monotonic_dir = spec
            .source
            .get("zoom_direction_monotonic")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if monotonic_dir && viewport_position == "top" {
            let wrong_direction = if zoom_out {
                i64::from(end_row) < i64::from(start_row) - tol
            } else {
                i64::from(end_row) > i64::from(start_row) + tol
            };
            if wrong_direction && first_error.is_none() {
                first_error = Some(format!(
                    "zoom anchor {} settled row {} violates {} direction from {}",
                    spec.name,
                    end_row,
                    if zoom_out { "zoom-out" } else { "zoom-in" },
                    start_row
                ));
            }
        }

        let lo = i64::from(start_row.min(end_row)) - tol;
        let hi = i64::from(start_row.max(end_row)) + tol;
        let dir = if fixed_on_top {
            0
        } else {
            (i64::from(end_row) - i64::from(start_row)).signum()
        };
        let mut prev_row = i64::from(start_row);
        for (frame_idx, row_i32) in rows {
            let row = i64::from(row_i32);
            let out_of_bounds = if fixed_on_top {
                (row - i64::from(start_row)).abs() > tol
            } else {
                row < lo || row > hi
            };
            let reversed = match dir {
                1 => row < prev_row - tol,
                -1 => row > prev_row + tol,
                _ => false,
            };
            if out_of_bounds || reversed {
                if let Some(frame) = frames.get_mut(frame_idx) {
                    frame["status"] = serde_json::json!("failed");
                    frame["failure_reason"] = serde_json::json!("zoom-viewport-non-monotonic");
                }
                if first_error.is_none() {
                    first_error = Some(format!(
                        "zoom anchor {} frame {} at row {} broke monotonic transition {} -> {}",
                        spec.name, frame_idx, row, start_row, end_row
                    ));
                }
            }
            prev_row = match dir {
                1 => prev_row.max(row),
                -1 => prev_row.min(row),
                _ => i64::from(start_row),
            };
        }
    }
    first_error
}

fn bounded_animation_geometry_sample(sample: &GeometrySample) -> Value {
    serde_json::json!({
        "elapsed_ms": sample.elapsed_ms,
        "sidebar_phase": sample.sidebar_phase,
        "transition_phase": sample.effective_transition_phase(),
        "surfaces": selected_surface_rows(&sample.snapshot),
        "native_minimap": visual_geometry(&sample.snapshot).and_then(|geometry| geometry.get("native_minimap")).cloned(),
        "scroll_anchors": visual_geometry(&sample.snapshot).and_then(|geometry| geometry.get("scroll_anchors")).cloned().unwrap_or_default(),
    })
}

fn animation_phase_sequence(samples: &[GeometrySample]) -> Vec<String> {
    let mut phases = Vec::new();
    for sample in samples {
        let phase = sample.effective_transition_phase().to_string();
        if phases.last() != Some(&phase) {
            phases.push(phase);
        }
    }
    phases
}

fn summarize_animation_failures(failures: &[Value]) -> Vec<Value> {
    failures
        .iter()
        .map(|failure| {
            let anchors = failure
                .get("anchors")
                .and_then(Value::as_array)
                .map_or_default(|anchors| {
                    anchors
                        .iter()
                        .filter(|anchor| anchor.get("status").and_then(Value::as_str) != Some("passed"))
                        .map(|anchor| {
                            serde_json::json!({
                                "name": anchor.get("name"),
                                "baseline_row_y": anchor.get("baseline_row_y"),
                                "frame_row_y": anchor.get("frame_row_y"),
                                "row_delta_from_baseline": anchor.get("row_delta_from_baseline"),
                                "crop": anchor.get("crop"),
                                "diagnostics": anchor.get("diagnostics").cloned().unwrap_or_default(),
                            })
                        })
                        .collect::<Vec<_>>()
                });
            let relationships = failure
                .get("relationships")
                .and_then(Value::as_array)
                .map_or_default(|relationships| {
                    relationships
                        .iter()
                        .filter(|row| row.get("status").and_then(Value::as_str) != Some("passed"))
                        .cloned()
                        .collect::<Vec<_>>()
                });
            serde_json::json!({
                "frame_index": failure.get("frame_index"),
                "elapsed_ms": failure.get("elapsed_ms"),
                "mapped_sample_elapsed_ms": failure.get("mapped_sample_elapsed_ms"),
                "sample_skew_ms": failure.get("sample_skew_ms"),
                "sidebar_phase": failure.get("sidebar_phase"),
                "failure_reason": failure.get("failure_reason"),
                "screenshot": failure.get("screenshot"),
                "snapshot": failure.get("snapshot"),
                "max_row_drift": failure.get("max_row_drift"),
                "anchors": anchors,
                "relationships": relationships,
            })
        })
        .collect()
}

fn animation_failure_reason(failures: &[Value]) -> Option<String> {
    let first = failures.first()?;
    Some(format!(
        "frame {} at {}ms drifted {}px",
        first
            .get("frame_index")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        first
            .get("elapsed_ms")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        first
            .get("max_row_drift")
            .and_then(Value::as_i64)
            .unwrap_or_default()
    ))
}

fn evaluate_animation_relationships(
    case: &Value,
    baseline: &HashMap<String, BaselineAnchor>,
    anchors: &[Value],
) -> Vec<Value> {
    let by_name = anchors
        .iter()
        .filter_map(|anchor| Some((anchor.get("name")?.as_str()?.to_string(), anchor.clone())))
        .collect::<HashMap<_, _>>();
    let Some(specs) = case
        .pointer("/manifest/relative_pixel_anchors")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    specs
        .iter()
        .map(|spec| {
            let first = spec.get("from").and_then(Value::as_str).unwrap_or_default();
            let second = spec.get("to").and_then(Value::as_str).unwrap_or_default();
            let frame_first = by_name
                .get(first)
                .and_then(|anchor| anchor.get("frame_row_y"))
                .and_then(Value::as_i64);
            let frame_second = by_name
                .get(second)
                .and_then(|anchor| anchor.get("frame_row_y"))
                .and_then(Value::as_i64);
            let base_first = baseline.get(first).and_then(|row| row.row_y).map(i64::from);
            let base_second = baseline
                .get(second)
                .and_then(|row| row.row_y)
                .map(i64::from);
            let mut row = serde_json::json!({
                "from": first,
                "to": second,
                "status": "passed",
            });
            match (frame_first, frame_second, base_first, base_second) {
                (Some(frame_first), Some(frame_second), Some(base_first), Some(base_second)) => {
                    let frame_delta = frame_first - frame_second;
                    let baseline_delta = base_first - base_second;
                    let delta_change = frame_delta - baseline_delta;
                    row["baseline_delta"] = serde_json::json!(baseline_delta);
                    row["frame_delta"] = serde_json::json!(frame_delta);
                    row["delta_change"] = serde_json::json!(delta_change);
                    if spec
                        .get("max_delta_change")
                        .and_then(Value::as_i64)
                        .is_some_and(|max| delta_change.abs() > max)
                        || spec
                            .get("min_delta")
                            .and_then(Value::as_i64)
                            .is_some_and(|min| frame_delta < min)
                        || spec
                            .get("max_delta")
                            .and_then(Value::as_i64)
                            .is_some_and(|max| frame_delta > max)
                    {
                        row["status"] = serde_json::json!("failed");
                    }
                }
                _ => row["status"] = serde_json::json!("failed"),
            }
            row
        })
        .collect()
}

fn frame_paths(frames_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = fs::read_dir(frames_dir)
        .map_err(|error| format!("cannot list {}: {error}", frames_dir.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| {
                    name.starts_with("stream-frame-")
                        && Path::new(name)
                            .extension()
                            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
                })
        })
        .collect::<Vec<_>>();
    paths.sort();
    Ok(paths)
}

fn animation_frame_elapsed_ms(
    frame_path: &Path,
    wall_started: SystemTime,
    frame_index: usize,
    fallback_interval: Duration,
) -> u64 {
    let fallback = u64::try_from(frame_index)
        .unwrap_or(u64::MAX)
        .saturating_mul(duration_millis(fallback_interval));
    fs::metadata(frame_path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(wall_started).ok())
        .map_or(fallback, duration_millis)
}

fn rect_for_anchor_search(
    snapshot: &Value,
    spec: &AnimationAnchorSpec,
) -> Result<png::Rect, String> {
    let rect = if let Some(surface) = &spec.crop_surface {
        surface_box(snapshot, surface)?
    } else {
        pixel_anchor_box(snapshot, &spec.name)?
    };
    let rect = if let Some(insets) = spec.crop_insets {
        inset_box(rect, insets)?
    } else {
        rect
    };
    let rect = crate::geometry::narrow_minimap_viewport_margin_rect(
        snapshot,
        rect,
        spec.crop_surface.as_deref(),
        spec.crop_insets.is_some(),
        &spec.detector,
        spec.min_pixels,
    );
    png_rect(rect)
}

fn selected_surface_rows(snapshot: &Value) -> Vec<Value> {
    select_surface_rows(
        snapshot,
        &[
            "workspace-sidebar",
            "editor-viewport",
            "minimap-shell",
            "minimap-source-map",
            "minimap-marker-strip",
        ],
    )
}

fn inset_box(rect: VisualBox, insets: Insets) -> Result<VisualBox, String> {
    crate::geometry::inset_box(
        rect,
        insets,
        "crop insets leave an empty animation anchor rectangle",
    )
}

fn png_rect(rect: VisualBox) -> Result<png::Rect, String> {
    png_rect_with_message(rect, "animation anchor crop rectangle is empty")
}

fn duration_millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn action_row(row: &automation::AutomationArtifactRow) -> serde_json::Value {
    serde_json::json!({
        "name": row.name,
        "status": row.status,
        "detail": row.detail,
        "artifact": row.artifact,
    })
}

fn assert_snapshot_ready_for_capture(snapshot: &Value) -> Result<(), String> {
    if snapshot.get("window").is_none() {
        return Err("Automation1 snapshot has no active window before screenshot".to_string());
    }
    if snapshot
        .pointer("/window/visual_geometry")
        .and_then(Value::as_object)
        .is_none()
    {
        return Err("Automation1 snapshot has no visual_geometry before screenshot".to_string());
    }
    Ok(())
}

fn scenario_type(case: &Value) -> Result<&str, String> {
    case.pointer("/manifest/scenario_type")
        .and_then(Value::as_str)
        .ok_or_else(|| "case manifest is missing scenario_type".to_string())
}

fn primary_action_name(case: &Value) -> Result<&'static str, String> {
    match scenario_type(case)? {
        "minimap-sidebar" => Ok("toggle-sidebar"),
        model::MINIMAP_ZOOM_SCENARIO => {
            if case
                .get("direction")
                .and_then(Value::as_str)
                .is_some_and(|dir| dir.starts_with("out"))
            {
                Ok("zoom-out")
            } else {
                Ok("zoom-in")
            }
        }
        "command-palette-overlay" => Ok("toggle-command-palette"),
        "open-popover" => Ok("open-recent"),
        model::TAB_STRIP_OVERFLOW_SCENARIO => Ok("scroll-tabs-forward"),
        model::ALL_TABS_POPOVER_SCENARIO => Ok(ALL_TABS_VISIBLE_ACTION),
        "replace-preview" => Ok("preview-search-panel-replacements"),
        model::WORKSPACE_TREE_REVEAL_SCENARIO => Ok(REVEAL_WORKSPACE_PATH_ACTION),
        other => Err(format!(
            "unsupported visual geometry scenario type: {other}"
        )),
    }
}

fn sidebar_target_visible(case: &Value, step: &str) -> Result<bool, String> {
    let direction = case
        .get("direction")
        .and_then(Value::as_str)
        .ok_or_else(|| "minimap-sidebar case is missing direction".to_string())?;
    match (direction, step) {
        ("hide", "before") | ("show", "after") => Ok(true),
        ("show", "before") | ("hide", "after") => Ok(false),
        ("hide" | "show", other) => Err(format!("unsupported capture step: {other}")),
        (other, _) => Err(format!("unsupported sidebar direction: {other}")),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompactOverlayPolicy {
    Allowed,
    Disallowed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GeometryCheckOutcome {
    Matched,
    Mismatch,
}

impl GeometryCheckOutcome {
    const fn from_matched(matched: bool) -> Self {
        if matched {
            Self::Matched
        } else {
            Self::Mismatch
        }
    }

    const fn as_bool(self) -> bool {
        matches!(self, Self::Matched)
    }
}

fn sidebar_final_geometry_matches(
    snapshot: &Value,
    target_visible: bool,
    compact_overlay: CompactOverlayPolicy,
) -> (bool, String) {
    let compact_overlay_allowed = compact_overlay == CompactOverlayPolicy::Allowed;
    let sidebar = match surface_rect(snapshot, "workspace-sidebar") {
        Ok(rect) => rect,
        Err(error) => return (false, error),
    };
    let editor = match surface_rect(snapshot, "editor-viewport") {
        Ok(rect) => rect,
        Err(error) => return (false, error),
    };
    for required in [
        "minimap-shell",
        "minimap-source-map",
        "minimap-marker-strip",
    ] {
        if let Err(error) = surface_rect(snapshot, required) {
            return (false, error);
        }
    }

    if target_visible {
        if sidebar.x != 0 {
            return (
                false,
                format!("workspace-sidebar x={}, expected 0", sidebar.x),
            );
        }
        let side_by_side_editor_x = sidebar.x + sidebar.width;
        if editor.x == side_by_side_editor_x {
            return (
                true,
                "workspace sidebar is fully visible beside editor".to_string(),
            );
        }
        if compact_overlay_allowed && editor.x == 0 {
            return (
                true,
                "workspace sidebar is fully visible as collapsed overlay".to_string(),
            );
        }
        let expected = if compact_overlay_allowed {
            format!("0 or {side_by_side_editor_x}")
        } else {
            side_by_side_editor_x.to_string()
        };
        return (
            false,
            format!("editor-viewport x={}, expected {expected}", editor.x),
        );
    }

    let expected_sidebar_x = -sidebar.width;
    if sidebar.x != expected_sidebar_x {
        return (
            false,
            format!(
                "workspace-sidebar x={}, expected {expected_sidebar_x}",
                sidebar.x
            ),
        );
    }
    if editor.x != 0 {
        return (false, format!("editor-viewport x={}, expected 0", editor.x));
    }
    (true, "workspace sidebar is fully hidden".to_string())
}

fn compact_overlay_allowed(case: &Value) -> CompactOverlayPolicy {
    if case
        .pointer("/size/width")
        .and_then(Value::as_i64)
        .is_some_and(|width| width <= 860)
    {
        CompactOverlayPolicy::Allowed
    } else {
        CompactOverlayPolicy::Disallowed
    }
}

fn final_geometry_signature(snapshot: &Value) -> String {
    let visual_geometry = snapshot.pointer("/window/visual_geometry");
    let surfaces = visual_geometry
        .and_then(|geometry| geometry.get("surfaces"))
        .cloned()
        .unwrap_or_default();
    let native_minimap = visual_geometry
        .and_then(|geometry| geometry.get("native_minimap"))
        .cloned()
        .unwrap_or_default();
    serde_json::json!({
        "surfaces": surfaces,
        "native_minimap": native_minimap,
    })
    .to_string()
}

fn final_geometry_sample(
    snapshot: &Value,
    target_visible: bool,
    outcome: GeometryCheckOutcome,
    detail: &str,
) -> serde_json::Value {
    serde_json::json!({
        "target": if target_visible { "visible" } else { "hidden" },
        "matches": outcome.as_bool(),
        "detail": detail,
        "surfaces": snapshot.pointer("/window/visual_geometry/surfaces").cloned().unwrap_or_default(),
        "native_minimap": snapshot.pointer("/window/visual_geometry/native_minimap").cloned().unwrap_or_default(),
    })
}

fn write_final_geometry_samples(
    case_dir: &Path,
    step: &str,
    target_visible: bool,
    samples: &[serde_json::Value],
    status: &'static str,
) -> Result<(), String> {
    artifacts::write_json(
        &case_dir.join(format!("{step}-final-geometry-samples.json")),
        &serde_json::json!({
            "schema_version": model::SUPPORTED_SCHEMA_VERSION,
            "status": status,
            "step": step,
            "target": if target_visible { "visible" } else { "hidden" },
            "required_stable_samples": FINAL_GEOMETRY_SAMPLE_COUNT,
            "sample_interval_ms": FINAL_GEOMETRY_SAMPLE_INTERVAL.as_millis(),
            "samples": samples,
        }),
    )
}

fn surface_rect(snapshot: &Value, name: &str) -> Result<VisualRect, String> {
    let surfaces = snapshot
        .pointer("/window/visual_geometry/surfaces")
        .and_then(Value::as_array)
        .ok_or_else(|| "snapshot has no visual geometry surfaces".to_string())?;
    let surface = surfaces
        .iter()
        .find(|surface| surface.get("name").and_then(Value::as_str) == Some(name))
        .ok_or_else(|| format!("snapshot has no surface {name}"))?;
    let rect = surface
        .get("rect")
        .ok_or_else(|| format!("surface {name} has no rect"))?;
    VisualRect::from_value(rect).ok_or_else(|| format!("surface {name} has malformed rect"))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct VisualRect {
    x: i64,
    width: i64,
}

impl VisualRect {
    fn from_value(value: &Value) -> Option<Self> {
        Some(Self {
            x: value.get("x")?.as_i64()?,
            width: value.get("width")?.as_i64()?,
        })
    }
}

/// The compositor stage around this binary's `--mutter-child` mode, with
/// one virtual monitor of the case's size.
fn compositor_command_for_case(
    case: &Value,
    case_json: &Path,
    programs: &LivePrograms,
) -> Result<std::process::Command, String> {
    let size = case_size(case)?;
    let monitor = format!("{}x{}", size.width, size.height);
    let child = [
        programs.proof_tool.clone(),
        "run".to_string(),
        "--mutter-child".to_string(),
        "--case-json".to_string(),
        case_json.to_string_lossy().into_owned(),
    ]
    .map(OsString::from);
    session::compositor_command(&[monitor], &child).map_err(|error| error.message)
}

fn run_compositor_for_case(
    mut command: std::process::Command,
    case_dir: &Path,
    runtime_dir: &Path,
) -> Result<(), String> {
    command
        .env("NO_AT_BRIDGE", "1")
        .env("XDG_RUNTIME_DIR", runtime_dir);
    let result = process::run_logged(
        command,
        &case_dir.join("mutter-child.log"),
        MUTTER_CHILD_TIMEOUT,
    )?;
    if result.exit.is_timed_out() {
        return Err("headless compositor child timed out".to_string());
    }
    if !result.exit.is_success() {
        return Err(format!(
            "headless compositor child exited with {:?}",
            result.exit
        ));
    }
    Ok(())
}

fn apply_gsettings(case: &Value, programs: &LivePrograms, case_dir: &Path) -> Result<(), String> {
    let values = case
        .get("gsettings")
        .and_then(Value::as_array)
        .ok_or_else(|| "case is missing gsettings array".to_string())?;
    for value in values {
        let key = value
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "gsettings entry is missing key".to_string())?;
        let setting = value
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| "gsettings entry is missing value".to_string())?;
        let args = ["set", APP_ID, key, setting];
        let log_path = case_dir.join(format!("gsettings-{key}.log"));
        let result = process::run_logged_command(
            &programs.gsettings,
            &args,
            &[],
            &log_path,
            Duration::from_secs(5),
        )?;
        if !result.exit.is_success() {
            return Err(format!("gsettings set {key} failed"));
        }
    }
    Ok(())
}

fn prepare_replace_preview_workspace(
    case: &Value,
    fixture: &Path,
    data_dir: &Path,
) -> Result<(), String> {
    if scenario_type(case)? != "replace-preview" {
        return Ok(());
    }
    let folder = fixture
        .parent()
        .ok_or_else(|| "replace-preview fixture has no parent".to_string())?;
    write_workspace_state(
        data_dir,
        &serde_json::json!({ "kind": "workspace", "workspace_id": "proof" }),
        &serde_json::json!([{
            "id": "proof",
            "name": "Dense Replace Preview",
            "folders": [{ "id": "proof-folder", "path": folder }]
        }]),
        "replace-preview workspace",
    )
}

/// Write the app's versioned `workspaces.json` envelope into `data_dir`: the
/// one copy of that persisted format the proof runner seeds sessions with.
///
/// `label` names the fixture in error messages.
pub(crate) fn write_workspace_state(
    data_dir: &Path,
    current_scope: &Value,
    workspaces: &Value,
    label: &str,
) -> Result<(), String> {
    let document = serde_json::json!({
        "kind": "dev.cominotti.lushtext.workspace-state",
        "version": 1,
        "data": {
            "current_scope": current_scope,
            "workspaces": workspaces,
        }
    });
    let bytes = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("cannot serialize {label}: {error}"))?;
    fs::write(data_dir.join("workspaces.json"), bytes)
        .map_err(|error| format!("cannot write {label}: {error}"))
}

fn prepare_open_popover_recents(
    case: &Value,
    case_dir: &Path,
    data_dir: &Path,
) -> Result<(), String> {
    if scenario_type(case)? != "open-popover" {
        return Ok(());
    }

    let fixture_kind = case
        .get("fixture_kind")
        .and_then(Value::as_str)
        .unwrap_or("dense");
    let count = match fixture_kind {
        "empty" => 0,
        "single" => 1,
        "representative" | "all-closed" | "all-open" => 2,
        "ten" => 10,
        _ => 12,
    };
    let recent_root = case_dir.join("open-popover-recents");
    fs::create_dir_all(&recent_root)
        .map_err(|error| format!("cannot create {}: {error}", recent_root.display()))?;
    let mut entries = Vec::new();
    let mut session_paths = Vec::new();
    let base_time = 2_000_000_000u64;

    for index in 0..count {
        let path = open_popover_recent_path(&recent_root, fixture_kind, index);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
        }
        fs::write(&path, format!("Open popover recent fixture {index}\n"))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        let canonical = fs::canonicalize(&path)
            .map_err(|error| format!("cannot canonicalize {}: {error}", path.display()))?;
        entries.push(serde_json::json!({
            "path": path.to_string_lossy(),
            "canonical_path": canonical.to_string_lossy(),
            "last_opened_secs": base_time.saturating_sub(index as u64),
        }));
        session_paths.push(path);
    }

    fs::create_dir_all(data_dir)
        .map_err(|error| format!("cannot create {}: {error}", data_dir.display()))?;
    let recent_path = data_dir.join("recent-documents.json");
    let document = serde_json::json!({
        "kind": "dev.cominotti.lushtext.recent-documents",
        "version": 1,
        "data": { "entries": entries }
    });
    let bytes = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("cannot serialize recent documents: {error}"))?;
    fs::write(&recent_path, bytes)
        .map_err(|error| format!("cannot write {}: {error}", recent_path.display()))?;

    if fixture_kind == "all-open" {
        write_open_popover_session(data_dir, &session_paths)?;
    }

    Ok(())
}

/// Tabs the overflowing-strip case restores: many times a strip's width.
///
/// Kind: out: tool; a proof fixture's size.
const TAB_STRIP_OVERFLOW_TABS: usize = 40;

/// Seed a restored session whose first tab is the case's activation file,
/// followed by [`TAB_STRIP_OVERFLOW_TABS`] small files: whichever of the
/// restore and the activation open selects last, it selects the first tab, so
/// the strip starts at its start, where Scroll Tabs Forward is the enabled
/// button.
fn prepare_tab_strip_overflow_session(
    case: &Value,
    case_dir: &Path,
    data_dir: &Path,
) -> Result<(), String> {
    if !matches!(
        scenario_type(case)?,
        model::TAB_STRIP_OVERFLOW_SCENARIO | model::ALL_TABS_POPOVER_SCENARIO
    ) {
        return Ok(());
    }
    let root = case_dir.join("tab-strip-overflow");
    fs::create_dir_all(&root)
        .map_err(|error| format!("cannot create {}: {error}", root.display()))?;
    let mut paths = Vec::with_capacity(TAB_STRIP_OVERFLOW_TABS + 1);
    let fixture = PathBuf::from(required_string(case, "fixture")?);
    paths.push(fs::canonicalize(&fixture).unwrap_or(fixture));
    for index in 0..TAB_STRIP_OVERFLOW_TABS {
        let path = root.join(format!("tab-{index:02}.txt"));
        fs::write(&path, format!("Tab strip overflow fixture {index}\n"))
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
        paths.push(path);
    }
    fs::create_dir_all(data_dir)
        .map_err(|error| format!("cannot create {}: {error}", data_dir.display()))?;
    write_open_popover_session(data_dir, &paths)
}

fn open_popover_recent_path(root: &Path, fixture_kind: &str, index: usize) -> PathBuf {
    if fixture_kind == "awkward" {
        let folder = root
            .join("a very long folder name with spaces")
            .join("symbols []() and mixed width")
            .join(format!("deep-level-{index:02}"));
        return folder.join(format!(
            "this-is-a-ridiculously-long-file-name-that-must-ellipsize-{index:02}.rs"
        ));
    }

    root.join(format!("recent-document-{index:02}.txt"))
}

/// Seed restored tabs so the all-open proof case exercises true tab filtering.
fn write_open_popover_session(data_dir: &Path, paths: &[PathBuf]) -> Result<(), String> {
    let tabs = paths
        .iter()
        .map(|path| {
            serde_json::json!({
                "path": path.to_string_lossy(),
                "cursor_line": 0,
                "cursor_col": 0,
                "scroll_line": 0,
                "pinned": false,
            })
        })
        .collect::<Vec<_>>();
    let active_tab_index = (!tabs.is_empty()).then_some(0);
    let session = serde_json::json!({
        "kind": "dev.cominotti.lushtext.session",
        "version": 1,
        "data": {
            "tabs": tabs,
            "active_tab_index": active_tab_index,
        }
    });
    let session_path = data_dir.join("session.json");
    let bytes = serde_json::to_vec_pretty(&session)
        .map_err(|error| format!("cannot serialize session fixture: {error}"))?;
    fs::write(&session_path, bytes)
        .map_err(|error| format!("cannot write {}: {error}", session_path.display()))
}

fn lushtext_process_environment(data_dir: &Path) -> Vec<(String, String)> {
    let mut env = vec![
        ("GDK_BACKEND".to_string(), "wayland".to_string()),
        ("GSETTINGS_BACKEND".to_string(), "keyfile".to_string()),
        (
            "GSETTINGS_SCHEMA_DIR".to_string(),
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../data")
                .to_string_lossy()
                .into_owned(),
        ),
        ("GSK_RENDERER".to_string(), "cairo".to_string()),
        ("GTK_USE_PORTAL".to_string(), "0".to_string()),
        ("NO_AT_BRIDGE".to_string(), "1".to_string()),
        (
            "LUSHTEXT_DATA_DIR".to_string(),
            data_dir.to_string_lossy().into_owned(),
        ),
    ];
    if let Ok(value) = std::env::var("XDG_RUNTIME_DIR") {
        env.push(("XDG_RUNTIME_DIR".to_string(), value));
    }
    env
}

fn case_dir_for(case_json: &Path) -> Result<PathBuf, String> {
    case_json
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("{} has no parent directory", case_json.display()))
}

fn runtime_dir_from_env() -> Result<PathBuf, String> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "XDG_RUNTIME_DIR is not set for internal live session".to_string())
}

fn required_string<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("case is missing string field {key}"))
}

fn case_size(case: &Value) -> Result<CaseSize, String> {
    let size = case
        .get("size")
        .ok_or_else(|| "case is missing size".to_string())?;
    let width = size
        .get("width")
        .and_then(Value::as_u64)
        .ok_or_else(|| "case size is missing width".to_string())?;
    let height = size
        .get("height")
        .and_then(Value::as_u64)
        .ok_or_else(|| "case size is missing height".to_string())?;
    Ok(CaseSize { width, height })
}

fn process_detail(status: &str) -> String {
    match status {
        "launched" => {
            "Rust launched the live session process tree; visual proof layers are still pending"
                .to_string()
        }
        "timed-out" => "Rust live session process tree timed out".to_string(),
        SESSION_HYGIENE_STATUS => {
            "the private session touched the host (SESSION-HYGIENE lines in session.log)"
                .to_string()
        }
        _ => "Rust live session process tree failed".to_string(),
    }
}

#[derive(Debug)]
struct CaseSize {
    width: u64,
    height: u64,
}

#[derive(Debug, Serialize)]
struct ProcessReport {
    schema_version: u64,
    status: &'static str,
    stage: &'static str,
    detail: String,
    exit_code: Option<i32>,
    timed_out: bool,
    logs: Vec<String>,
    runtime_cleanup: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_stage_needs_a_helper_session() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case_json = tempdir.path().join("case.json");
        let case = serde_json::json!({
            "schema_version": 1,
            "size": { "width": 800, "height": 600 },
        });
        let programs = LivePrograms {
            proof_tool: "/proof/tool".to_string(),
            gsettings: "gsettings".to_string(),
        };
        if std::env::var_os(session::SESSION_ACTIVE_ENV).is_some() {
            let command =
                compositor_command_for_case(&case, &case_json, &programs).expect("command");
            assert_eq!(command.get_program(), session::MUTTER_COMMAND);
            let args = command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            assert!(
                args.windows(2)
                    .any(|pair| pair == ["--virtual-monitor", "800x600"])
            );
            assert!(args.ends_with(&[
                "/proof/tool".to_string(),
                "run".to_string(),
                "--mutter-child".to_string(),
                "--case-json".to_string(),
                case_json.to_string_lossy().into_owned(),
            ]));
        } else {
            let error = compositor_command_for_case(&case, &case_json, &programs)
                .expect_err("the compositor stage runs only inside a helper session");
            assert!(error.contains("only inside a helper session"), "{error}");
        }
    }

    #[test]
    fn compositor_child_failure_is_reported_after_launch() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let error = run_compositor_for_case(
            std::process::Command::new("/bin/false"),
            tempdir.path(),
            tempdir.path(),
        )
        .expect_err("a failing compositor child fails the case");

        assert!(error.contains("headless compositor child exited"));
        let log = fs::read_to_string(tempdir.path().join("mutter-child.log")).expect("log text");
        assert!(log.is_empty());
    }

    #[test]
    fn a_session_hygiene_exit_is_its_own_status() {
        assert_eq!(session_status(process::ProcessExit::Exited(0)), "launched");
        assert_eq!(session_status(process::ProcessExit::Exited(1)), "failed");
        assert_eq!(
            session_status(process::ProcessExit::TerminatedBySignal),
            "failed"
        );
        assert_eq!(session_status(process::ProcessExit::TimedOut), "timed-out");
        assert_eq!(
            session_status(process::ProcessExit::Exited(i32::from(
                SESSION_HYGIENE_EXIT_CODE
            ))),
            SESSION_HYGIENE_STATUS
        );
        assert!(process_detail(SESSION_HYGIENE_STATUS).contains("SESSION-HYGIENE"));
    }

    #[test]
    fn process_report_json_is_bounded_and_versioned() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let report = ProcessReport {
            schema_version: model::SUPPORTED_SCHEMA_VERSION,
            status: "launched",
            stage: "session",
            detail: "process tree launched".to_string(),
            exit_code: Some(0),
            timed_out: false,
            logs: vec!["session.log".to_string()],
            runtime_cleanup: Some("removed".to_string()),
        };
        let path = tempdir.path().join("process-report.json");

        artifacts::write_json(&path, &report).expect("write report");
        let value: Value =
            serde_json::from_str(&fs::read_to_string(path).expect("report text")).expect("json");

        assert_eq!(value["schema_version"], model::SUPPORTED_SCHEMA_VERSION);
        assert_eq!(value["status"], "launched");
        assert_eq!(value["logs"][0], "session.log");
    }

    #[test]
    fn atspi_registry_startup_failure_is_the_only_retryable_session_error() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case_json = tempdir.path().join("case.json");
        fs::write(
            tempdir.path().join("session.log"),
            "Unable to register the application: org.a11y.atspi.Registry: unit failed\n",
        )
        .expect("session log");
        let failed = CaseSessionResult {
            exit: process::ProcessExit::Exited(1),
            report_path: tempdir.path().join("process-report.json"),
        };

        assert!(case_session_needs_atspi_startup_retry(&case_json, &failed).expect("classify"));

        fs::write(
            tempdir.path().join("session.log"),
            "real geometry failure\n",
        )
        .expect("session log");
        assert!(!case_session_needs_atspi_startup_retry(&case_json, &failed).expect("classify"));

        fs::write(
            tempdir.path().join("session.log"),
            "Unable to register the application: org.a11y.atspi.Registry: unit failed\n",
        )
        .expect("session log");
        let hygiene = CaseSessionResult {
            exit: process::ProcessExit::Exited(i32::from(SESSION_HYGIENE_EXIT_CODE)),
            report_path: tempdir.path().join("process-report.json"),
        };
        assert!(
            !case_session_needs_atspi_startup_retry(&case_json, &hygiene).expect("classify"),
            "a session-hygiene exit is never retried, whatever its log says"
        );

        let timed_out = CaseSessionResult {
            exit: process::ProcessExit::TimedOut,
            report_path: failed.report_path,
        };
        assert!(!case_session_needs_atspi_startup_retry(&case_json, &timed_out).expect("classify"));
    }

    #[test]
    fn unsupported_scenario_type_rejects_action_mapping() {
        let case = serde_json::json!({
            "manifest": {
                "scenario_type": "unknown-scenario"
            }
        });

        let error = primary_action_name(&case).expect_err("unsupported scenario rejected");

        assert!(error.contains("unsupported visual geometry scenario type"));
    }

    #[test]
    fn snapshot_state_mismatch_blocks_capture() {
        let missing_window = serde_json::json!({});
        let missing_geometry = serde_json::json!({
            "window": {}
        });

        assert!(
            assert_snapshot_ready_for_capture(&missing_window)
                .expect_err("missing window rejected")
                .contains("no active window")
        );
        assert!(
            assert_snapshot_ready_for_capture(&missing_geometry)
                .expect_err("missing visual geometry rejected")
                .contains("no visual_geometry")
        );
    }

    #[test]
    fn sidebar_final_geometry_matches_visible_and_hidden_targets() {
        let visible = geometry_snapshot(0, 320);
        let overlay_visible = geometry_snapshot(0, 0);
        let hidden = geometry_snapshot(-320, 0);

        assert_eq!(
            sidebar_final_geometry_matches(&visible, true, CompactOverlayPolicy::Disallowed),
            (
                true,
                "workspace sidebar is fully visible beside editor".to_string()
            )
        );
        assert_eq!(
            sidebar_final_geometry_matches(&overlay_visible, true, CompactOverlayPolicy::Allowed),
            (
                true,
                "workspace sidebar is fully visible as collapsed overlay".to_string()
            )
        );
        assert!(
            !sidebar_final_geometry_matches(
                &overlay_visible,
                true,
                CompactOverlayPolicy::Disallowed
            )
            .0
        );
        assert_eq!(
            sidebar_final_geometry_matches(&hidden, false, CompactOverlayPolicy::Disallowed),
            (true, "workspace sidebar is fully hidden".to_string())
        );
    }

    #[test]
    fn sidebar_final_geometry_reports_mismatch_detail() {
        let snapshot = geometry_snapshot(-100, 0);

        let (matches, detail) =
            sidebar_final_geometry_matches(&snapshot, false, CompactOverlayPolicy::Disallowed);

        assert!(!matches);
        assert!(detail.contains("workspace-sidebar x=-100, expected -320"));
    }

    #[test]
    fn animation_report_builder_accepts_stream_intermediate_frame() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case = animation_case(&["minimap-native-viewport-top-edge"]);
        let config = animation_config(&case)
            .expect("animation config")
            .expect("enabled animation");
        let snapshot = animation_snapshot(-160, 3);
        let frame = tempdir.path().join("stream-frame-000.png");
        crate::png::write_rgba_fixture(&frame, &anchor_rows(3)).expect("frame image");
        let baseline = animation_baseline(&snapshot, 3);
        let samples = vec![GeometrySample {
            elapsed_ms: 0,
            sidebar_phase: "intermediate".to_string(),
            transition_phase: None,
            snapshot,
        }];

        let report = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: None,
            samples: &samples,
            frame_paths: &[frame],
            wall_started: SystemTime::now(),
            action_started_ms: 30,
            crops_dir: tempdir.path(),
        })
        .expect("animation report");

        assert_eq!(report["status"], "passed");
        assert_eq!(report["capture_mode"], "stream");
        assert_eq!(report["sampled_frame_count"], 1);
        assert_eq!(report["mapped_intermediate_frame_count"], 1);
        assert_eq!(report["frames"][0]["anchors"][0]["status"], "passed");
        assert_eq!(report["animation_frame_evidence"]["capture_mode"], "stream");
        model::validate_document(&report).expect("schema-valid animation report");
    }

    #[test]
    fn animation_report_builder_rejects_final_settle_only_capture() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case = animation_case(&["minimap-native-viewport-top-edge"]);
        let config = animation_config(&case)
            .expect("animation config")
            .expect("enabled animation");
        let snapshot = animation_snapshot(-320, 3);
        let baseline = animation_baseline(&snapshot, 3);
        let samples = vec![GeometrySample {
            elapsed_ms: 0,
            sidebar_phase: "hidden".to_string(),
            transition_phase: None,
            snapshot,
        }];

        let report = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: None,
            samples: &samples,
            frame_paths: &[],
            wall_started: SystemTime::now(),
            action_started_ms: 30,
            crops_dir: tempdir.path(),
        })
        .expect("animation report");

        assert_eq!(report["status"], "failed");
        assert_eq!(
            report["failure_reason"],
            "animation sampling did not observe intermediate sidebar geometry"
        );
        assert_eq!(report["sampled_frame_count"], 0);
    }

    #[test]
    fn animation_report_builder_rejects_stale_frame_sample_pairing() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case = animation_case(&["minimap-native-viewport-top-edge"]);
        let config = AnimationConfig {
            require_intermediate_geometry: false,
            ..animation_config(&case)
                .expect("animation config")
                .expect("enabled animation")
        };
        let snapshot = animation_snapshot(-160, 3);
        let frame = tempdir.path().join("stream-frame-000.png");
        crate::png::write_rgba_fixture(&frame, &anchor_rows(3)).expect("frame image");
        let baseline = animation_baseline(&snapshot, 3);
        let samples = vec![GeometrySample {
            elapsed_ms: 200,
            sidebar_phase: "intermediate".to_string(),
            transition_phase: None,
            snapshot,
        }];

        let report = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: None,
            samples: &samples,
            frame_paths: &[frame],
            wall_started: SystemTime::now(),
            action_started_ms: 30,
            crops_dir: tempdir.path(),
        })
        .expect("animation report");

        assert_eq!(report["status"], "failed");
        assert_eq!(
            report["frames"][0]["failure_reason"],
            "stale-frame-geometry-pairing"
        );
        assert_eq!(report["max_sample_skew_observed_ms"], 200);
    }

    #[test]
    fn animation_config_rejects_unknown_required_anchor() {
        let case = animation_case(&["missing-anchor"]);

        let error = animation_config(&case).expect_err("unknown anchor rejected");

        assert!(error.contains("unknown pixel anchors"));
    }

    #[test]
    fn animation_config_rejects_unsupported_capture_mode() {
        let mut case = animation_case(&["minimap-native-viewport-top-edge"]);
        case["manifest"]["animation_sampling"]["capture_mode"] = serde_json::json!("screenshot");

        let error = animation_config(&case).expect_err("unsupported mode rejected");

        assert!(error.contains("requires stream"));
    }

    #[test]
    fn animation_report_builder_rejects_no_mapped_intermediate_frame() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case = animation_case(&["minimap-native-viewport-top-edge"]);
        let config = animation_config(&case)
            .expect("animation config")
            .expect("enabled animation");
        let hidden_snapshot = animation_snapshot(-320, 3);
        let intermediate_snapshot = animation_snapshot(-160, 3);
        let frame = tempdir.path().join("stream-frame-000.png");
        crate::png::write_rgba_fixture(&frame, &anchor_rows(3)).expect("frame image");
        let baseline = animation_baseline(&hidden_snapshot, 3);
        let samples = vec![
            GeometrySample {
                elapsed_ms: 0,
                sidebar_phase: "hidden".to_string(),
                transition_phase: None,
                snapshot: hidden_snapshot,
            },
            GeometrySample {
                elapsed_ms: 100,
                sidebar_phase: "intermediate".to_string(),
                transition_phase: None,
                snapshot: intermediate_snapshot,
            },
        ];

        let report = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: None,
            samples: &samples,
            frame_paths: &[frame],
            wall_started: SystemTime::now(),
            action_started_ms: 30,
            crops_dir: tempdir.path(),
        })
        .expect("animation report");

        assert_eq!(report["status"], "failed");
        assert_eq!(
            report["failure_reason"],
            "animation stream did not capture a PNG frame mapped to intermediate sidebar geometry"
        );
        assert_eq!(report["mapped_intermediate_frame_count"], 0);
    }

    #[test]
    fn animation_frame_reports_rendered_drift_against_stable_app_geometry() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case = animation_case(&["minimap-native-viewport-top-edge"]);
        let config = AnimationConfig {
            require_intermediate_geometry: false,
            ..animation_config(&case)
                .expect("animation config")
                .expect("enabled animation")
        };
        let baseline_snapshot = animation_snapshot(-160, 3);
        let frame_snapshot = animation_snapshot(-160, 3);
        let frame = tempdir.path().join("stream-frame-000.png");
        crate::png::write_rgba_fixture(&frame, &anchor_rows(4)).expect("frame image");
        let baseline = animation_baseline(&baseline_snapshot, 3);
        let samples = vec![GeometrySample {
            elapsed_ms: 0,
            sidebar_phase: "intermediate".to_string(),
            transition_phase: None,
            snapshot: frame_snapshot,
        }];

        let report = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: None,
            samples: &samples,
            frame_paths: &[frame],
            wall_started: SystemTime::now(),
            action_started_ms: 30,
            crops_dir: tempdir.path(),
        })
        .expect("animation report");

        assert_eq!(report["status"], "failed");
        assert_eq!(report["frames"][0]["anchors"][0]["status"], "failed");
        assert_eq!(
            report["frames"][0]["anchors"][0]["diagnostics"][0]["status"],
            "animation-app-vs-rendered-anchor-disagreement"
        );
    }

    #[test]
    fn capture_after_rest_snapshot_fails_when_readiness_wait_is_not_ok() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let error = capture_after_rest_snapshot_with(
            tempdir.path(),
            || {
                Ok(automation::ReadinessWait {
                    predicate: "visual-geometry-settled".to_string(),
                    ok: false,
                    status: "predicate-timeout".to_string(),
                    detail: "timed out waiting to settle".to_string(),
                })
            },
            || panic!("snapshot must not be read when readiness failed"),
        )
        .expect_err("unready after-rest wait must fail");
        assert!(error.contains("predicate-timeout"), "{error}");
        assert!(!tempdir.path().join(AFTER_REST_SNAPSHOT_FILE).exists());
    }

    fn geometry_snapshot(sidebar_x: i64, editor_x: i64) -> Value {
        serde_json::json!({
            "window": {
                "visual_geometry": {
                    "surfaces": [
                        surface("workspace-sidebar", sidebar_x, 320),
                        surface("editor-viewport", editor_x, 900),
                        surface("minimap-shell", editor_x + 800, 80),
                        surface("minimap-source-map", editor_x + 800, 80),
                        surface("minimap-marker-strip", editor_x + 880, 20)
                    ],
                    "native_minimap": {
                        "visible": true
                    }
                }
            }
        })
    }

    fn surface(name: &str, x: i64, width: i64) -> Value {
        serde_json::json!({
            "name": name,
            "visible": true,
            "rect": {
                "x": x,
                "y": 0,
                "width": width,
                "height": 100
            }
        })
    }

    fn animation_case(required_anchors: &[&str]) -> Value {
        serde_json::json!({
            "manifest": {
                "scenario_type": "minimap-sidebar",
                "animation_sampling": {
                    "enabled": true,
                    "capture_mode": "stream",
                    "invariant_id": "native-minimap-animation-highlight-anchors",
                    "stream_frame_count": 1,
                    "stream_timeout_ms": 100,
                    "sample_interval_ms": 16,
                    "max_sample_skew_ms": 80,
                    "max_screen_y_delta": 0,
                    "require_intermediate_geometry": true,
                    "required_anchors": required_anchors,
                },
                "pixel_anchors": [{
                    "name": "minimap-native-viewport-top-edge",
                    "crop_surface": "minimap-shell",
                    "detector": "native-minimap-viewport-top-edge-row",
                    "min_pixels": 8,
                    "max_screen_y_delta": 0
                }],
                "relative_pixel_anchors": []
            }
        })
    }

    fn animation_snapshot(sidebar_x: i64, anchor_y: i64) -> Value {
        serde_json::json!({
            "window": {
                "visual_geometry": {
                    "surfaces": [
                        surface("workspace-sidebar", sidebar_x, 320),
                        surface("editor-viewport", 0, 900),
                        surface("minimap-shell", 0, 20),
                        surface("minimap-source-map", 0, 20),
                        surface("minimap-marker-strip", 20, 5)
                    ],
                    "pixel_anchors": [{
                        "name": "minimap-native-viewport-top-edge",
                        "surface": "minimap-shell",
                        "visible": true,
                        "rect": {"x": 0, "y": anchor_y, "width": 20, "height": 1}
                    }],
                    "native_minimap": {
                        "visible": true
                    },
                    "scroll_anchors": []
                }
            }
        })
    }

    fn animation_baseline(snapshot: &Value, row_y: i32) -> AnimationBaseline {
        AnimationBaseline {
            report: serde_json::json!({
                "screenshot": "before.png",
                "snapshot": "before-geometry-snapshot.json",
                "anchors": {
                    "minimap-native-viewport-top-edge": {
                        "status": "passed",
                        "row_y": row_y,
                    }
                },
                "relationships": []
            }),
            snapshot: snapshot.clone(),
            rows: HashMap::from([(
                "minimap-native-viewport-top-edge".to_string(),
                BaselineAnchor { row_y: Some(row_y) },
            )]),
        }
    }

    fn anchor_rows(edge_row: usize) -> Vec<Vec<(u8, u8, u8, u8)>> {
        let bg = (29, 29, 32, 255);
        let edge = (150, 150, 151, 255);
        let mut rows = vec![vec![bg; 20]; 10];
        for pixel in &mut rows[edge_row][4..16] {
            *pixel = edge;
        }
        rows
    }

    #[test]
    fn zoom_transition_phases_and_monotonic_stream_evaluation() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let case = serde_json::json!({
            "case_id": "minimap-zoom-invariants--constrained--force-light--zoom-in",
            "viewport_position": "top",
            "manifest": {
                "scenario_type": "minimap-zoom",
                "animation_sampling": {
                    "enabled": true,
                    "capture_mode": "stream",
                    "invariant_id": "zoom-minimap-viewport-animation",
                    "stream_frame_count": 3,
                    "stream_timeout_ms": 400,
                    "sample_interval_ms": 25,
                    "max_sample_skew_ms": 120,
                    "max_screen_y_delta": 1,
                    "require_intermediate_geometry": true,
                    "required_anchors": [
                        "minimap-native-viewport-top-edge",
                        "minimap-native-viewport-bottom-edge"
                    ]
                },
                "pixel_anchors": [
                    {
                        "name": "minimap-native-viewport-top-edge",
                        "crop_surface": "minimap-shell",
                        "detector": "native-minimap-viewport-top-edge-row",
                        "min_pixels": 8,
                        "max_screen_y_delta": 0,
                        "fixed_on_top_viewport_only": true
                    },
                    {
                        "name": "minimap-native-viewport-bottom-edge",
                        "crop_surface": "minimap-shell",
                        "detector": "native-minimap-viewport-bottom-edge-row",
                        "min_pixels": 8,
                        "zoom_direction_monotonic": true
                    }
                ],
                "relative_pixel_anchors": []
            }
        });
        let zoom_snap = |zoom_level: u64, band_y: i64, band_h: i64| {
            serde_json::json!({
                "window": {
                    "surfaces": { "zoom_level": zoom_level },
                    "visual_geometry": {
                        "surfaces": [
                            surface("minimap-shell", 0, 20),
                            surface("minimap-source-map", 0, 20),
                            surface("minimap-native-viewport", band_y, band_h),
                            surface("minimap-marker-strip", 20, 5)
                        ],
                        "pixel_anchors": [{
                            "name": "minimap-viewport-top-edge",
                            "surface": "minimap-shell",
                            "visible": true,
                            "rect": {"x": 0, "y": band_y, "width": 20, "height": 1}
                        }],
                        "native_minimap": { "visible": true },
                        "scroll_anchors": []
                    }
                }
            })
        };
        let config = animation_config(&case)
            .expect("zoom anim config")
            .expect("enabled");
        let before_snap = zoom_snap(100, 2, 16);
        let mut samples = vec![
            GeometrySample {
                elapsed_ms: 10,
                sidebar_phase: "unavailable".to_string(),
                transition_phase: None,
                snapshot: zoom_snap(100, 2, 16),
            },
            GeometrySample {
                elapsed_ms: 40,
                sidebar_phase: "unavailable".to_string(),
                transition_phase: None,
                snapshot: zoom_snap(110, 2, 14),
            },
            GeometrySample {
                elapsed_ms: 80,
                sidebar_phase: "unavailable".to_string(),
                transition_phase: None,
                snapshot: zoom_snap(110, 2, 12),
            },
        ];
        assign_zoom_transition_phases(&case, &before_snap, 20, &mut samples);
        assert_eq!(
            animation_phase_sequence(&samples),
            vec!["before", "intermediate", "after"]
        );

        let box_img = |top: usize, bottom: usize| {
            let bg = (29, 29, 32, 255);
            let edge = (150, 150, 151, 255);
            let mut rows = vec![vec![bg; 20]; 24];
            for p in rows[top].iter_mut().take(16).skip(4) {
                *p = edge;
            }
            for p in rows[bottom].iter_mut().take(16).skip(4) {
                *p = edge;
            }
            rows
        };
        let baseline = AnimationBaseline {
            report: serde_json::json!({}),
            snapshot: before_snap,
            rows: HashMap::from([
                (
                    "minimap-native-viewport-top-edge".to_string(),
                    BaselineAnchor { row_y: Some(2) },
                ),
                (
                    "minimap-native-viewport-bottom-edge".to_string(),
                    BaselineAnchor { row_y: Some(18) },
                ),
            ]),
        };
        let settled_after = HashMap::from([
            (
                "minimap-native-viewport-top-edge".to_string(),
                BaselineAnchor { row_y: Some(2) },
            ),
            (
                "minimap-native-viewport-bottom-edge".to_string(),
                BaselineAnchor { row_y: Some(14) },
            ),
        ]);
        let f0 = tempdir.path().join("zoom-0.png");
        let f1 = tempdir.path().join("zoom-1.png");
        let f2 = tempdir.path().join("zoom-2.png");
        crate::png::write_rgba_fixture(&f0, &box_img(2, 18)).expect("f0");
        crate::png::write_rgba_fixture(&f1, &box_img(2, 16)).expect("f1");
        crate::png::write_rgba_fixture(&f2, &box_img(2, 14)).expect("f2");
        let report = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: Some(&settled_after),
            samples: &samples,
            frame_paths: &[f0.clone(), f1.clone(), f2.clone()],
            wall_started: SystemTime::now(),
            action_started_ms: 20,
            crops_dir: tempdir.path(),
        })
        .expect("smooth zoom report");
        assert_eq!(report["status"], "passed");

        // Abrupt mid-zoom spike OR last-frame overshoot (`bottom: 18 -> 16 -> 22` vs settled `14`) fails against `settled_after`.
        let spike = tempdir.path().join("zoom-spike.png");
        crate::png::write_rgba_fixture(&spike, &box_img(2, 22)).expect("spike");
        let bad_report = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: Some(&settled_after),
            samples: &samples,
            frame_paths: &[f0.clone(), spike.clone(), f2],
            wall_started: SystemTime::now(),
            action_started_ms: 20,
            crops_dir: tempdir.path(),
        })
        .expect("non-monotonic zoom report");
        assert_eq!(bad_report["status"], "failed");

        let last_frame_spike = build_animation_report(AnimationReportInput {
            case: &case,
            config: &config,
            baseline: &baseline,
            settled_after: Some(&settled_after),
            samples: &samples,
            frame_paths: &[f0, f1, spike],
            wall_started: SystemTime::now(),
            action_started_ms: 20,
            crops_dir: tempdir.path(),
        })
        .expect("last-frame spike vs settled after");
        assert_eq!(last_frame_spike["status"], "failed");

        // Mid-viewport zoom-out moves both top (`6 -> 10`) and bottom (`12 -> 18`) edges cleanly.
        let mut mid_out_case = case;
        mid_out_case["case_id"] =
            serde_json::json!("minimap-zoom-invariants--constrained--force-light--zoom-out--mid");
        mid_out_case["direction"] = serde_json::json!("out");
        mid_out_case["viewport_position"] = serde_json::json!("mid");
        let mid_before = zoom_snap(100, 6, 6);
        let mut mid_samples = vec![
            GeometrySample {
                elapsed_ms: 10,
                sidebar_phase: "unavailable".to_string(),
                transition_phase: None,
                snapshot: zoom_snap(100, 6, 6),
            },
            GeometrySample {
                elapsed_ms: 40,
                sidebar_phase: "unavailable".to_string(),
                transition_phase: None,
                snapshot: zoom_snap(90, 8, 7),
            },
            GeometrySample {
                elapsed_ms: 80,
                sidebar_phase: "unavailable".to_string(),
                transition_phase: None,
                snapshot: zoom_snap(90, 10, 8),
            },
        ];
        assign_zoom_transition_phases(&mid_out_case, &mid_before, 20, &mut mid_samples);
        assert_eq!(
            animation_phase_sequence(&mid_samples),
            vec!["before", "intermediate", "after"]
        );
        let mid_baseline = AnimationBaseline {
            report: serde_json::json!({}),
            snapshot: mid_before,
            rows: HashMap::from([
                (
                    "minimap-native-viewport-top-edge".to_string(),
                    BaselineAnchor { row_y: Some(6) },
                ),
                (
                    "minimap-native-viewport-bottom-edge".to_string(),
                    BaselineAnchor { row_y: Some(12) },
                ),
            ]),
        };
        let mid_after = HashMap::from([
            (
                "minimap-native-viewport-top-edge".to_string(),
                BaselineAnchor { row_y: Some(10) },
            ),
            (
                "minimap-native-viewport-bottom-edge".to_string(),
                BaselineAnchor { row_y: Some(18) },
            ),
        ]);
        let m0 = tempdir.path().join("mid-0.png");
        let m1 = tempdir.path().join("mid-1.png");
        let m2 = tempdir.path().join("mid-2.png");
        crate::png::write_rgba_fixture(&m0, &box_img(6, 12)).expect("m0");
        crate::png::write_rgba_fixture(&m1, &box_img(8, 15)).expect("m1");
        crate::png::write_rgba_fixture(&m2, &box_img(10, 18)).expect("m2");
        let mid_report = build_animation_report(AnimationReportInput {
            case: &mid_out_case,
            config: &config,
            baseline: &mid_baseline,
            settled_after: Some(&mid_after),
            samples: &mid_samples,
            frame_paths: &[m0, m1, m2],
            wall_started: SystemTime::now(),
            action_started_ms: 20,
            crops_dir: tempdir.path(),
        })
        .expect("mid zoom-out report");
        assert_eq!(mid_report["status"], "passed");
    }

    #[test]
    fn narrow_minimap_margin_crop_ignores_builder_blocks_glyphs_in_source_map() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let img_path = tempdir.path().join("builder-blocks.png");
        let mut rows = vec![vec![(29, 29, 32, 255); 120]; 40];
        let mut paint_row = |y: usize, x0: usize, x1: usize, pixel: (u8, u8, u8, u8)| {
            for cell in &mut rows[y][x0..x1] {
                *cell = pixel;
            }
        };
        // Viewport indicator borders across `x = 1..107` at rows 10 and 22.
        paint_row(10, 1, 107, (150, 150, 151, 255));
        paint_row(22, 1, 107, (150, 150, 151, 255));
        // BuilderBlocks text rows inside `minimap-source-map` (`x = 14..94`) at rows 2 and 35.
        paint_row(2, 14, 94, (192, 191, 188, 255));
        paint_row(35, 14, 94, (192, 191, 188, 255));
        crate::png::write_rgba_fixture(&img_path, &rows).expect("write png");

        let snap = serde_json::json!({
            "window": {
                "visual_geometry": {
                    "surfaces": [
                        {"name": "minimap-shell", "visible": true, "rect": {"x": 0, "y": 0, "width": 107, "height": 40}},
                        {"name": "minimap-source-map", "visible": true, "rect": {"x": 14, "y": 0, "width": 80, "height": 40}},
                    ]
                }
            }
        });
        let top_spec = AnimationAnchorSpec {
            name: "minimap-native-viewport-top-edge".to_string(),
            detector: "native-minimap-viewport-top-edge-row".to_string(),
            min_pixels: 10,
            crop_surface: Some("minimap-shell".to_string()),
            crop_insets: None,
            source: serde_json::json!({}),
        };
        let bot_spec = AnimationAnchorSpec {
            name: "minimap-native-viewport-bottom-edge".to_string(),
            detector: "native-minimap-viewport-bottom-edge-row".to_string(),
            min_pixels: 10,
            crop_surface: Some("minimap-shell".to_string()),
            crop_insets: None,
            source: serde_json::json!({}),
        };
        let top_det = crate::png::detect_pixel_anchor_in_file(
            &img_path,
            &top_spec.name,
            rect_for_anchor_search(&snap, &top_spec).expect("top rect"),
            &top_spec.detector,
            top_spec.min_pixels,
            None,
        )
        .expect("top detection");
        let bot_det = crate::png::detect_pixel_anchor_in_file(
            &img_path,
            &bot_spec.name,
            rect_for_anchor_search(&snap, &bot_spec).expect("bot rect"),
            &bot_spec.detector,
            bot_spec.min_pixels,
            None,
        )
        .expect("bot detection");
        assert_eq!(top_det.row_y, Some(10));
        assert_eq!(bot_det.row_y, Some(22));
    }
}
