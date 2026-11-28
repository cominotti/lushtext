// SPDX-License-Identifier: GPL-3.0-or-later

//! Runtime warning scan for live visual proof logs.
//!
//! Visual proof treats unexpected GTK, GDK, GSK, Adwaita, Libadwaita, AT-SPI,
//! accessibility, warning, critical, and error lines as proof failures. The
//! scanner mirrors the Python runner's allowlist while keeping each retained
//! line bounded for uploadable artifacts.

use std::fs;
use std::path::{Path, PathBuf};

use gtk_lush_proof_harness::session::PIPEWIRE_COMMAND;
use serde::Serialize;

use crate::{artifacts, model};

/// Kind: presentation cap; 1,200 rounded up to a power of two
/// (`power-of-two-thresholds` D12), inside the unchanged 8 MiB JSON caps.
const WARNING_TEXT_LIMIT: usize = 2_048;

/// Write `warning-scan.json` for a case directory and return the report path.
pub(crate) fn scan_case_logs(case_dir: &Path) -> Result<PathBuf, String> {
    let report = scan_logs(case_dir)?;
    artifacts::write_artifact(
        &case_dir.join("warning-scan.json"),
        artifacts::ProofArtifactKind::WarningScan,
        &report,
    )
}

fn scan_logs(case_dir: &Path) -> Result<WarningScanReport, String> {
    let mut matches = Vec::new();
    for name in [
        "session.log",
        "mutter-child.log",
        "lushtext.stdout",
        "lushtext.stderr",
        // The quiet media daemons the session helper started (`--log-dir`).
        "session-hygiene/pipewire.log",
        "session-hygiene/wireplumber.log",
    ] {
        let path = case_dir.join(name);
        if !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read warning log {}: {error}", path.display()))?;
        for line in text.lines() {
            if warning_line_matches(line) {
                matches.push(WarningMatch {
                    artifact: name.to_string(),
                    line: bounded(line),
                });
            }
        }
    }
    Ok(WarningScanReport {
        schema_version: model::SUPPORTED_SCHEMA_VERSION,
        status: if matches.is_empty() {
            "passed".to_string()
        } else {
            "failed".to_string()
        },
        warning_count: u64::try_from(matches.len()).unwrap_or(u64::MAX),
        matches,
    })
}

fn warning_line_matches(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if lower.contains("error reading events from display: broken pipe") {
        return false;
    }
    if known_headless_warning(&lower) {
        return false;
    }
    let has_source = [
        "gtk",
        "gdk",
        "gsk",
        "adwaita",
        "libadwaita",
        "at-spi",
        "accessibility",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    let has_severity = ["warning", "critical", "error"]
        .iter()
        .any(|needle| lower.contains(needle));
    has_source && has_severity
}

fn known_headless_warning(line: &str) -> bool {
    if line.contains("unable to register the application:")
        && line.contains("org.a11y.atspi.registry")
    {
        return true;
    }
    [
        "unable to acquire session bus",
        "failed to connect to session bus",
        "xdg-desktop-portal",
        "portal helper",
        "accessibility bus",
        "at-spi: couldn't connect",
        "at-spi: could not obtain desktop path or name",
        "atk-bridge: getregisteredevents returned message with unknown signature",
        "atk-bridge: get_device_events_reply: unknown signature",
    ]
    .iter()
    .any(|needle| line.contains(needle))
        || line.contains(&format!("{PIPEWIRE_COMMAND} remote error"))
}

fn bounded(line: &str) -> String {
    artifacts::bounded_text(line, WARNING_TEXT_LIMIT)
}

#[derive(Debug, Serialize)]
struct WarningScanReport {
    schema_version: u64,
    status: String,
    warning_count: u64,
    matches: Vec<WarningMatch>,
}

#[derive(Debug, Serialize)]
struct WarningMatch {
    artifact: String,
    line: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No loss against `main` (`power-of-two-thresholds` D12): `main` kept
    /// 1,200 characters of warning text whole; the limit rounds up to 2,048.
    #[test]
    fn no_loss_warning_text_keeps_every_character_main_kept() {
        let text = "x".repeat(1_200);
        assert_eq!(bounded(&text), text);
        let edge = "x".repeat(2_048);
        assert_eq!(bounded(&edge), edge);
        assert!(bounded(&"x".repeat(2_049)).ends_with(" [truncated]"));
    }

    #[test]
    fn warning_scan_reports_unexpected_toolkit_warning() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("lushtext.stderr"),
            "Gtk-WARNING **: allocation failed\n",
        )
        .expect("write log");

        let report = scan_logs(tempdir.path()).expect("scan");

        assert_eq!(report.status, "failed");
        assert_eq!(report.warning_count, 1);
        assert_eq!(report.matches[0].artifact, "lushtext.stderr");
        assert!(report.matches[0].line.contains("Gtk-WARNING"));
    }

    #[test]
    fn warning_scan_ignores_known_headless_noise_and_broken_pipe() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("mutter-child.log"),
            [
                "Gdk-Message: Error reading events from display: Broken pipe",
                "Gtk-WARNING **: portal helper unavailable in headless session",
                "(lushtext:123): Gtk-CRITICAL **: Unable to register the application: GDBus.Error:org.freedesktop.DBus.Error.NameHasNoOwner: Could not activate remote peer 'org.a11y.atspi.Registry': unit failed",
            ]
            .join("\n"),
        )
        .expect("write log");

        let report = scan_logs(tempdir.path()).expect("scan");

        assert_eq!(report.status, "passed");
        assert_eq!(report.warning_count, 0);
    }

    /// The shared "headless session services" family of
    /// `scripts/smoke_warning_classifiers.py` needs no copy here: the plain
    /// mutter and portal lines name no toolkit source, while the
    /// `xdg-desktop-portal-gtk` and PipeWire lines do name a toolkit source
    /// (`Gtk-WARNING` / `Gdk-WARNING`) and are exempt via `xdg-desktop-portal`
    /// and the PipeWire remote-error needle.
    #[test]
    fn private_system_bus_session_service_lines_are_not_toolkit_warnings() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("mutter-child.log"),
            [
                "(mutter:3709): mutter-WARNING **: 23:40:12.502: Failed to retrieve locale properties: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.locale1 was not provided by any .service files",
                "(mutter:3709): libmutter-WARNING **: 23:40:12.498: There is no colord server available",
                "(/usr/libexec/xdg-desktop-portal:3742): xdg-desktop-portal-WARNING **: 23:40:13.010: Failed to load RealtimeKit property: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name org.freedesktop.RealtimeKit1 was not provided by any .service files",
                "(xdg-desktop-portal-gtk:3761): Gtk-WARNING **: 23:40:13.100: Failed to initialize portal settings backend in headless session",
                "(lushtext:4242): Gdk-WARNING **: 23:40:13.500: pipewire remote error: connection closed",
            ]
            .join("\n"),
        )
        .expect("write log");

        let report = scan_logs(tempdir.path()).expect("scan");

        assert_eq!(report.status, "passed", "{:?}", report.matches);
    }

    #[test]
    fn quiet_media_daemon_logs_are_scanned_in_the_session_log_dir() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::create_dir(tempdir.path().join("session-hygiene")).expect("log dir");
        fs::write(
            tempdir.path().join("session-hygiene/wireplumber.log"),
            "Gtk-CRITICAL **: a toolkit warning in a media log\n",
        )
        .expect("write log");

        let report = scan_logs(tempdir.path()).expect("scan");

        assert_eq!(report.status, "failed");
        assert_eq!(
            report.matches[0].artifact,
            "session-hygiene/wireplumber.log"
        );
    }

    #[test]
    fn warning_scan_artifact_is_schema_valid() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("session.log"),
            "Libadwaita-CRITICAL **: broken layout\n",
        )
        .expect("write log");

        let path = scan_case_logs(tempdir.path()).expect("write scan");
        let payload = crate::read_json_value(&path, "warning scan").expect("read scan");
        let outcome = model::validate_document(&payload).expect("valid warning scan");

        assert_eq!(outcome.kind, model::DocumentKind::WarningScan);
        assert_eq!(payload["status"], "failed");
    }

    #[test]
    fn warning_scan_does_not_suppress_arbitrary_portal_warnings() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("lushtext.stderr"),
            "Gtk-WARNING **: unexpected portal widget failure\n",
        )
        .expect("write log");

        let report = scan_logs(tempdir.path()).expect("scan");

        assert_eq!(report.status, "failed");
        assert_eq!(report.warning_count, 1);
    }
}
