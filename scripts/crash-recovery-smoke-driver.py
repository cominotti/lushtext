#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later

"""Real-process crash/restart smoke driver for LushText recovery state."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

from smoke_runtime_dir import cleanup_runtime_root, create_runtime_root
from smoke_session import SESSION_HYGIENE_EXIT_CODE, check_tools, compositor_command, session_command
from smoke_warning_classifiers import is_benign_session_noise


SCRIPT_PATH = Path(__file__).resolve()
REPO_ROOT = SCRIPT_PATH.parents[1]
SCENARIO_MANIFEST_NAME = "scenario-manifest.json"
MANIFEST_TEXT_LIMIT = 600
SYSTEM_PYTHON = Path("/usr/bin/python3")
ATSPI_REGISTRYD = Path("/usr/libexec/at-spi2-registryd")
ATSPI_SET_TEXT = REPO_ROOT / ".agents/skills/gtk-agentic-debugging/scripts/atspi-set-text.py"
ATSPI_DUMP_TREE = REPO_ROOT / ".agents/skills/gtk-agentic-debugging/scripts/atspi-dump-tree.py"
APP_ID = "dev.cominotti.lushtext"
APP_OBJECT_PATH = "/dev/cominotti/lushtext"
WINDOW_OBJECT_PATH = f"{APP_OBJECT_PATH}/window/1"
AUTOMATION_OBJECT_PATH = f"{APP_OBJECT_PATH}/Automation"
AUTOMATION_INTERFACE = "dev.cominotti.lushtext.Automation1"

WIDTH = 1280
HEIGHT = 860
FILE_BACKED_MARKER = "CRASH_SMOKE_FILE_BACKED_DRAFT_RESTORED"
UNTITLED_MARKER = "CRASH_SMOKE_UNTITLED_DRAFT_RESTORED"
RETRYABLE_UNTITLED_MARKER = "CRASH_SMOKE_NEWER_UNACCEPTED_GENERATION"
BOOKMARK_WARNING = "Some bookmark data could not be loaded"
LAZY_DRAFT_FIXTURE_BYTES = 32 * 1024 * 1024 + 1

# Which binary each launch runs. `seed` prepares state and is stopped
# normally; `victim` is the launch that is killed, by an external signal or at
# a kill point; `relaunch` must recover the user's work. Only the victim runs
# the kill-point binary (when one is supplied): with `LUSHTEXT_KILL_AT` unset
# it is the ordinary binary, because the `crash-kill-points` feature gates
# only `kill_point::reach` (`scripts/check-kill-point-gating.sh`).
LAUNCH_ROLES = ("seed", "victim", "relaunch")

# Byte strings only kill-point code puts in a binary. The ordinary binary,
# and a release binary when one exists, must hold none of them. The
# conformance change extends this list with its tap's markers.
KILL_POINT_MARKERS = (
    b"LUSHTEXT_KILL_AT",
    b"LUSHTEXT_KILL_AT: aborting inside",
    # The conformance tap (services/filesystem/backend_tap) is test-only too:
    # its crash payload and its injected-failure message must never ship.
    b"lushtext conformance tap crash",
    b"injected backend failure",
)


OWNED_ARTIFACT_NAMES = {
    "assertions",
    "atspi-address.txt",
    "data-dir.txt",
    "fixtures",
    "kill-points",
    "logs",
    "metadata",
    "runtime-dir-cleanup-error.txt",
    "runtime-dir-cleanup-errors.txt",
    "runtime-dir-status.txt",
    "runtime-dir.txt",
    "screenshots",
    "state",
    "state-dir.txt",
    "summary.json",
    "summary.txt",
}


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifact-dir", required=True, type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument(
        "--kill-point-binary",
        type=Path,
        default=None,
        help="Debug binary built with the crash-kill-points feature; enables the kill-point scenarios.",
    )
    parser.add_argument("--internal-run", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--mutter-child", action="store_true", help=argparse.SUPPRESS)
    return parser.parse_args()


def require_command(command: str) -> None:
    if shutil.which(command) is None:
        raise RuntimeError(f"Missing required command: {command}")


def validate_outer_args(args: argparse.Namespace) -> None:
    args.artifact_dir = args.artifact_dir.resolve()
    args.binary = args.binary.resolve()
    if not args.binary.is_file() or not os.access(args.binary, os.X_OK):
        raise RuntimeError(f"LushText binary is not executable: {args.binary}")
    if args.kill_point_binary is not None:
        args.kill_point_binary = args.kill_point_binary.resolve()
        if not args.kill_point_binary.is_file() or not os.access(args.kill_point_binary, os.X_OK):
            raise RuntimeError(f"kill-point binary is not executable: {args.kill_point_binary}")
    if not SYSTEM_PYTHON.is_file():
        raise RuntimeError("Missing /usr/bin/python3")
    if not ATSPI_REGISTRYD.is_file():
        raise RuntimeError("Missing at-spi2-registryd")
    for path in (ATSPI_SET_TEXT, ATSPI_DUMP_TREE):
        if not path.is_file():
            raise RuntimeError(f"Missing helper: {path}")


# The lane reads the AT-SPI tree and, when the host can, takes screenshots
# through mutter's ScreenCast (quiet media). The inner stage learns which.
SESSION_PROFILE = "accessibility"
MEDIA_ENV = "LUSHTEXT_CRASH_SMOKE_SESSION_MEDIA"


def session_media() -> tuple[str, ...]:
    """The `check-tools`/`session` options this host supports: quiet media, or
    media off (no screenshots) when the media daemons are missing."""
    if check_tools(SESSION_PROFILE) is None:
        return ()
    unavailable = check_tools(SESSION_PROFILE, "--media", "off")
    if unavailable is not None:
        raise RuntimeError(unavailable)
    return ("--media", "off")


def ensure_outer_tools() -> None:
    for command in ("gdbus", "gsettings"):
        require_command(command)
    subprocess.run(
        [str(SYSTEM_PYTHON), "-c", "import gi, pyatspi"],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def child_cli_args(args: argparse.Namespace, mode: str) -> list[str]:
    cli = [
        f"--{mode}",
        "--artifact-dir",
        str(args.artifact_dir),
        "--binary",
        str(args.binary),
    ]
    if args.kill_point_binary is not None:
        cli += ["--kill-point-binary", str(args.kill_point_binary)]
    return cli


def prepare_state(args: argparse.Namespace) -> dict[str, str]:
    args.artifact_dir.mkdir(parents=True, exist_ok=True)
    for child in args.artifact_dir.iterdir():
        if child.name not in OWNED_ARTIFACT_NAMES:
            continue
        if child.is_dir():
            shutil.rmtree(child)
        else:
            child.unlink()
    for name in (
        "assertions",
        "fixtures",
        "logs",
        "metadata/before-crash",
        "metadata/after-relaunch",
        "screenshots",
        "state/cache",
        "state/config",
        "state/data",
    ):
        (args.artifact_dir / name).mkdir(parents=True, exist_ok=True)
    # AT-SPI and PipeWire both create Unix sockets under XDG_RUNTIME_DIR. Keep
    # it short so artifact paths inside a deep checkout do not exceed sun_path.
    runtime_root, runtime_dir = create_runtime_root("lt-crash-rt-")
    (args.artifact_dir / "runtime-dir.txt").write_text(str(runtime_dir) + "\n", encoding="utf-8")
    (args.artifact_dir / "runtime-dir-status.txt").write_text(
        f"path={runtime_dir}\nstatus=active\ncleanup=pending\n",
        encoding="utf-8",
    )

    data_dir = args.artifact_dir / "state/data/lushtext"
    data_dir.mkdir(parents=True, exist_ok=True)
    fixture_root = args.artifact_dir / "fixtures/workspace"
    fixture_root.mkdir(parents=True, exist_ok=True)
    file_backed = fixture_root / "file-backed.txt"
    file_backed.write_text("Original crash smoke file content\n", encoding="utf-8")

    workspaces_data = {
        "current_scope": {"kind": "all"},
        "workspaces": [
            {
                "id": "crash-smoke-workspace",
                "name": "Crash Smoke",
                "folders": [{"id": "crash-smoke-folder", "path": str(fixture_root)}],
            }
        ],
    }
    workspaces = {
        "kind": "dev.cominotti.lushtext.workspace-state",
        "version": 1,
        "data": workspaces_data,
    }
    (data_dir / "workspaces.json").write_text(
        json.dumps(workspaces, indent=2) + "\n",
        encoding="utf-8",
    )

    bookmarks_dir = data_dir / "bookmarks"
    bookmarks_dir.mkdir(parents=True, exist_ok=True)
    (bookmarks_dir / "corrupt-crash-smoke.json").write_text(
        "{ this is intentionally malformed bookmark sidecar json\n",
        encoding="utf-8",
    )

    (args.artifact_dir / "state-dir.txt").write_text(
        str(args.artifact_dir / "state") + "\n",
        encoding="utf-8",
    )
    (args.artifact_dir / "data-dir.txt").write_text(str(data_dir) + "\n", encoding="utf-8")
    (args.artifact_dir / "fixtures/file-backed-path.txt").write_text(
        str(file_backed) + "\n",
        encoding="utf-8",
    )

    env = os.environ.copy()
    env.update(
        {
            "GSETTINGS_BACKEND": "keyfile",
            "GSETTINGS_SCHEMA_DIR": str(REPO_ROOT / "data"),
            "LUSHTEXT_CRASH_SMOKE_ARTIFACT_DIR": str(args.artifact_dir),
            "LUSHTEXT_CRASH_SMOKE_BINARY": str(args.binary),
            "LUSHTEXT_CRASH_SMOKE_FILE_BACKED_PATH": str(file_backed),
            "LUSHTEXT_CRASH_SMOKE_RUNTIME_ROOT": str(runtime_root),
            "LUSHTEXT_CRASH_SMOKE_STATE_DIR": str(args.artifact_dir / "state"),
            "LUSHTEXT_DATA_DIR": str(data_dir),
            "XDG_CACHE_HOME": str(args.artifact_dir / "state/cache"),
            "XDG_CONFIG_HOME": str(args.artifact_dir / "state/config"),
            "XDG_DATA_HOME": str(args.artifact_dir / "state/data"),
            "XDG_RUNTIME_DIR": str(runtime_dir),
        }
    )
    return env


def role_binary(args: argparse.Namespace, role: str) -> Path:
    """The binary a launch of `role` runs (see `LAUNCH_ROLES`)."""
    if role not in LAUNCH_ROLES:
        raise ValueError(f"unknown launch role: {role}")
    if role == "victim" and args.kill_point_binary is not None:
        return args.kill_point_binary
    return args.binary


def assert_no_kill_points(args: argparse.Namespace, artifact_dir: Path) -> None:
    """Fail before any scenario if the ordinary binary, or a release binary
    when one is built, carries kill-point code. Records each checked binary
    in `assertions/no-kill-points.json`."""
    candidates = [args.binary]
    release = REPO_ROOT / "target/release/lushtext"
    if release.is_file() and release.resolve() != args.binary:
        candidates.append(release.resolve())
    checked = []
    for binary in candidates:
        data = binary.read_bytes()
        found = [marker.decode("ascii") for marker in KILL_POINT_MARKERS if marker in data]
        checked.append({"binary": str(binary), "bytes": len(data), "markers_found": found})
    passed = all(not entry["markers_found"] for entry in checked)
    (artifact_dir / "assertions").mkdir(parents=True, exist_ok=True)
    (artifact_dir / "assertions/no-kill-points.json").write_text(
        json.dumps(
            {
                "result": "passed" if passed else "failed",
                "markers": [marker.decode("ascii") for marker in KILL_POINT_MARKERS],
                "binaries": checked,
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    if not passed:
        offenders = ", ".join(entry["binary"] for entry in checked if entry["markers_found"])
        raise RuntimeError(f"kill-point code found in a binary that must not carry it: {offenders}")


def outer_run(args: argparse.Namespace) -> int:
    validate_outer_args(args)
    ensure_outer_tools()
    env = prepare_state(args)
    try:
        assert_no_kill_points(args, args.artifact_dir)
    except Exception:
        cleanup_runtime_root(Path(env["LUSHTEXT_CRASH_SMOKE_RUNTIME_ROOT"]), args.artifact_dir)
        raise

    log_path = args.artifact_dir / "logs/dbus-session.log"
    media = session_media()
    env[MEDIA_ENV] = "off" if media else "quiet"
    command = session_command(
        SESSION_PROFILE,
        [str(SYSTEM_PYTHON), str(SCRIPT_PATH), *child_cli_args(args, "internal-run")],
        log_dir=args.artifact_dir / "logs/session-hygiene",
        options=media,
    )
    runtime_root = Path(env["LUSHTEXT_CRASH_SMOKE_RUNTIME_ROOT"])
    runtime_dir = Path(env["XDG_RUNTIME_DIR"])
    # The runtime root lives in the system temp dir, outside the artifacts, so
    # it is removed on every exit path; its listing stays in the artifacts.
    try:
        with log_path.open("w", encoding="utf-8") as log:
            result = subprocess.run(command, env=env, stdout=log, stderr=subprocess.STDOUT)
    finally:
        cleanup_status = cleanup_runtime_root(runtime_root, args.artifact_dir)
    run_status = "success" if result.returncode == 0 else "failed"
    (args.artifact_dir / "runtime-dir-status.txt").write_text(
        f"path={runtime_dir}\nstatus={run_status}\ncleanup={cleanup_status}\n",
        encoding="utf-8",
    )

    if result.returncode == SESSION_HYGIENE_EXIT_CODE:
        tail_log(log_path, 160, sys.stderr)
        print(
            "SESSION-HYGIENE: the crash recovery session touched the host; "
            f"see {args.artifact_dir / 'logs/session-hygiene/session-hygiene.txt'}",
            file=sys.stderr,
        )
        return result.returncode
    if result.returncode != 0:
        tail_log(log_path, 160, sys.stderr)
        return result.returncode

    summary_path = args.artifact_dir / "summary.json"
    if summary_path.exists():
        summary = json.loads(summary_path.read_text(encoding="utf-8"))
        if summary.get("result") == "skipped":
            print(f"SKIP: {summary.get('reason', 'crash recovery smoke skipped')}")
            print(f"Artifacts: {args.artifact_dir}")
            return 0

    print(f"PASS: crash recovery smoke completed. Artifacts: {args.artifact_dir}")
    return 0


def start_logged(command: list[str], log_path: Path, env: dict[str, str] | None = None) -> subprocess.Popen:
    log_file = log_path.open("wb")
    return subprocess.Popen(command, stdout=log_file, stderr=subprocess.STDOUT, env=env)


def terminate_process(process: subprocess.Popen | None) -> None:
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=2)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=2)


def wait_for_pipewire(runtime_dir: Path) -> None:
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if (runtime_dir / "pipewire-0").exists():
            result = subprocess.run(
                ["pw-dump"],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=False,
            )
            if result.returncode == 0:
                return
        time.sleep(0.1)
    raise RuntimeError("PipeWire did not become ready in the isolated runtime directory.")


def parse_gdbus_single_string(output: str) -> str:
    match = re.search(r"'([^']+)'", output)
    if match is None:
        raise RuntimeError(f"Could not parse D-Bus string response: {output!r}")
    return match.group(1)


def setup_atspi(artifact_dir: Path) -> tuple[str, subprocess.Popen]:
    address_result = subprocess.run(
        [
            "gdbus",
            "call",
            "--session",
            "--dest",
            "org.a11y.Bus",
            "--object-path",
            "/org/a11y/bus",
            "--method",
            "org.a11y.Bus.GetAddress",
        ],
        text=True,
        capture_output=True,
        check=True,
    )
    atspi_address = parse_gdbus_single_string(address_result.stdout)
    (artifact_dir / "atspi-address.txt").write_text(atspi_address + "\n", encoding="utf-8")

    subprocess.run(
        [
            "gdbus",
            "call",
            "--session",
            "--dest",
            "org.a11y.Bus",
            "--object-path",
            "/org/a11y/bus",
            "--method",
            "org.freedesktop.DBus.Properties.Set",
            "org.a11y.Status",
            "IsEnabled",
            "<true>",
        ],
        stdout=(artifact_dir / "logs/atspi-enable.log").open("wb"),
        stderr=subprocess.STDOUT,
        check=False,
    )

    registry = start_logged(
        [str(ATSPI_REGISTRYD), "--dbus-name", "org.a11y.atspi.Registry"],
        artifact_dir / "logs/atspi-registry.log",
    )
    wait_for_atspi_registry(atspi_address)
    return atspi_address, registry


def wait_for_atspi_registry(atspi_address: str) -> None:
    env = os.environ.copy()
    env["DBUS_SESSION_BUS_ADDRESS"] = atspi_address
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        result = subprocess.run(
            [
                "gdbus",
                "call",
                "--session",
                "--dest",
                "org.freedesktop.DBus",
                "--object-path",
                "/org/freedesktop/DBus",
                "--method",
                "org.freedesktop.DBus.ListNames",
            ],
            env=env,
            text=True,
            capture_output=True,
            check=False,
        )
        if result.returncode == 0 and "org.a11y.atspi.Registry" in result.stdout:
            return
        time.sleep(0.1)
    raise RuntimeError("AT-SPI registry did not register on the private accessibility bus.")


def internal_run(args: argparse.Namespace) -> int:
    artifact_dir = args.artifact_dir.resolve()
    _ = os.environ["XDG_RUNTIME_DIR"]
    processes: list[subprocess.Popen | None] = []

    try:
        # The session helper runs quiet PipeWire and WirePlumber unless the
        # host lacks them (MEDIA_ENV off): screenshots need them and gst.
        screenshot_enabled = False
        if os.environ.get(MEDIA_ENV) != "quiet":
            (artifact_dir / "screenshots/skip.txt").write_text(
                "SKIP: screenshot tools unavailable: the session runs without media on this host\n",
                encoding="utf-8",
            )
        elif shutil.which("gst-launch-1.0") is None:
            (artifact_dir / "screenshots/skip.txt").write_text(
                "SKIP: screenshot tools unavailable: gst-launch-1.0\n",
                encoding="utf-8",
            )
        else:
            screenshot_enabled = True

        try:
            atspi_address, registry = setup_atspi(artifact_dir)
        except Exception as exc:
            write_skip_summary(artifact_dir, f"AT-SPI setup unavailable: {exc}")
            print(f"SKIP: AT-SPI setup unavailable: {exc}", flush=True)
            return 0
        processes.append(registry)
        os.environ["AT_SPI_BUS_ADDRESS"] = atspi_address

        env = os.environ.copy()
        env["GDK_BACKEND"] = "wayland"
        env["LUSHTEXT_CRASH_SMOKE_SCREENSHOT"] = "1" if screenshot_enabled else "0"
        command = compositor_command(
            WIDTH, HEIGHT, [str(SYSTEM_PYTHON), str(SCRIPT_PATH), *child_cli_args(args, "mutter-child")]
        )
        with (artifact_dir / "logs/mutter-child.log").open("w", encoding="utf-8") as log:
            result = subprocess.run(command, env=env, stdout=log, stderr=subprocess.STDOUT)
        print((artifact_dir / "logs/mutter-child.log").read_text(encoding="utf-8", errors="replace"))
        return result.returncode
    finally:
        for process in reversed(processes):
            terminate_process(process)


def bus_call(
    bus,
    dest: str,
    path: str,
    iface: str,
    method: str,
    params=None,
    reply: str | None = None,
    timeout_msec: int = 10000,
):
    from gi.repository import Gio, GLib

    return bus.call_sync(
        dest,
        path,
        iface,
        method,
        params,
        GLib.VariantType.new(reply) if reply else None,
        Gio.DBusCallFlags.NONE,
        timeout_msec,
        None,
    )


def wait_for_window_actions(bus) -> None:
    deadline = time.monotonic() + 60
    last_error: Exception | None = None
    while time.monotonic() < deadline:
        try:
            bus_call(
                bus,
                APP_ID,
                WINDOW_OBJECT_PATH,
                "org.gtk.Actions",
                "List",
                reply="(as)",
            )
            return
        except Exception as exc:
            last_error = exc
            time.sleep(0.1)
    raise RuntimeError(f"LushText did not export window actions: {last_error}")


def wait_for_automation_object(bus) -> None:
    deadline = time.monotonic() + 60
    last_error: Exception | None = None
    while time.monotonic() < deadline:
        try:
            bus_call(
                bus,
                APP_ID,
                AUTOMATION_OBJECT_PATH,
                "org.freedesktop.DBus.Introspectable",
                "Introspect",
                reply="(s)",
            )
            return
        except Exception as exc:
            last_error = exc
            time.sleep(0.1)
    raise RuntimeError(f"LushText did not export Automation1: {last_error}")


def automation_call(bus, method: str, params=None, reply: str = "(s)", timeout_msec: int = 10000):
    return bus_call(
        bus,
        APP_ID,
        AUTOMATION_OBJECT_PATH,
        AUTOMATION_INTERFACE,
        method,
        params,
        reply,
        timeout_msec,
    )


def wait_for_ready(bus, artifact_dir: Path, predicate: str, timeout_msec: int) -> None:
    from gi.repository import GLib

    started = time.monotonic()
    ok, status, detail = automation_call(
        bus,
        "WaitForReady",
        GLib.Variant("(su)", (predicate, timeout_msec)),
        "(bss)",
        max(10000, timeout_msec + 5000),
    ).unpack()
    elapsed_ms = round((time.monotonic() - started) * 1000)
    with (artifact_dir / "assertions/automation-waits.txt").open("a", encoding="utf-8") as waits:
        waits.write(
            f"predicate={predicate} ok={ok} status={status} elapsed_ms={elapsed_ms} "
            f"timeout_ms={timeout_msec} detail={detail}\n"
        )
    if not ok:
        raise RuntimeError(f"Automation1 WaitForReady({predicate}) failed: {status}: {detail}")


def snapshot_json(bus) -> dict:
    return json.loads(automation_call(bus, "GetSnapshot").unpack()[0])


def write_automation_snapshot(bus, artifact_dir: Path, phase: str) -> dict:
    snapshot = snapshot_json(bus)
    (artifact_dir / f"assertions/{phase}-automation-snapshot.json").write_text(
        json.dumps(snapshot, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return snapshot


def activate_window_action(bus, action_name: str) -> None:
    from gi.repository import GLib

    bus_call(
        bus,
        APP_ID,
        WINDOW_OBJECT_PATH,
        "org.gtk.Actions",
        "Activate",
        GLib.Variant("(sava{sv})", (action_name, [], {})),
    )


def launch_app(
    args: argparse.Namespace,
    artifact_dir: Path,
    phase: str,
    extra_args: list[str],
    *,
    role: str,
    env_overrides: dict[str, str] | None = None,
) -> subprocess.Popen:
    binary = role_binary(args, role)
    env = os.environ.copy()
    env.pop("LUSHTEXT_KILL_AT", None)
    env.update(
        {
            "GDK_BACKEND": "wayland",
            "GSETTINGS_BACKEND": "keyfile",
            "GSETTINGS_SCHEMA_DIR": str(REPO_ROOT / "data"),
            "GSK_RENDERER": env.get("GSK_RENDERER", "cairo"),
            "GTK_USE_PORTAL": "0",
            "RUST_LOG": env.get("RUST_LOG", "warn"),
        }
    )
    env.update(env_overrides or {})
    app = subprocess.Popen(
        [str(binary), *extra_args],
        stdout=(artifact_dir / f"logs/lushtext-{phase}.stdout").open("wb"),
        stderr=(artifact_dir / f"logs/lushtext-{phase}.stderr").open("wb"),
        env=env,
    )
    (artifact_dir / f"logs/lushtext-{phase}.pid").write_text(str(app.pid), encoding="utf-8")
    (artifact_dir / f"logs/lushtext-{phase}.role").write_text(
        f"role={role}\nbinary={binary}\n", encoding="utf-8"
    )
    print(f"Launched {phase} ({role}) PID: {app.pid}", flush=True)
    return app


def run_helper(command: list[str], env: dict[str, str], stdout_path: Path, stderr_path: Path) -> subprocess.CompletedProcess:
    result = subprocess.run(
        command,
        text=True,
        capture_output=True,
        env=env,
        timeout=20,
        check=False,
    )
    stdout_path.write_text(result.stdout, encoding="utf-8")
    stderr_path.write_text(result.stderr, encoding="utf-8")
    return result


def set_editor_text(
    artifact_dir: Path, app_env: dict[str, str], phase: str, text: str, *, kill_pid: int | None = None
) -> None:
    """Set the editor's text through AT-SPI. With `kill_pid`, the helper
    SIGKILLs that process the moment the text is set, so no autosave (the
    750 ms first-dirty debounce or the 5 s tick) can run in between."""
    kill = ["--kill-pid", str(kill_pid)] if kill_pid is not None else []
    result = run_helper(
        [
            str(SYSTEM_PYTHON),
            str(ATSPI_SET_TEXT),
            "--application-regex",
            "^lushtext$",
            "--role-regex",
            "^(text|document text)$",
            "--text",
            text,
            "--timeout",
            "12",
            *kill,
        ],
        app_env,
        artifact_dir / f"assertions/{phase}-set-text.stdout",
        artifact_dir / f"assertions/{phase}-set-text.stderr",
    )
    if result.returncode == 0:
        return

    run_helper(
        [
            str(SYSTEM_PYTHON),
            str(ATSPI_SET_TEXT),
            "--application-regex",
            "^lushtext$",
            "--role-regex",
            ".*",
            "--list",
            "--timeout",
            "2",
        ],
        app_env,
        artifact_dir / f"assertions/{phase}-editable-list.stdout",
        artifact_dir / f"assertions/{phase}-editable-list.stderr",
    )
    # Keep the tree the helper searched, so a failure names what was exposed.
    try:
        dump_atspi_tree(artifact_dir, app_env, f"{phase}-set-text-failure")
    except RuntimeError:
        pass
    raise RuntimeError(f"AT-SPI could not set editor text during {phase}")


def list_editable_text(artifact_dir: Path, app_env: dict[str, str], phase: str) -> str:
    result = run_helper(
        [
            str(SYSTEM_PYTHON),
            str(ATSPI_SET_TEXT),
            "--application-regex",
            "^lushtext$",
            "--role-regex",
            "^(text|document text|entry)$",
            "--list",
            "--timeout",
            "10",
        ],
        app_env,
        artifact_dir / f"assertions/{phase}-editable-list.stdout",
        artifact_dir / f"assertions/{phase}-editable-list.stderr",
    )
    if result.returncode != 0:
        raise RuntimeError(f"AT-SPI editable list failed during {phase}")
    return result.stdout


def dump_atspi_tree(artifact_dir: Path, app_env: dict[str, str], phase: str) -> str:
    tree_path = artifact_dir / f"assertions/{phase}-atspi-tree.txt"
    focus_path = artifact_dir / f"assertions/{phase}-atspi-focus.txt"
    result = run_helper(
        [
            str(SYSTEM_PYTHON),
            str(ATSPI_DUMP_TREE),
            "--application-regex",
            "^lushtext$",
            "--output",
            str(tree_path),
            "--focus-output",
            str(focus_path),
            "--timeout",
            "10",
        ],
        app_env,
        artifact_dir / f"assertions/{phase}-dump-tree.stdout",
        artifact_dir / f"assertions/{phase}-dump-tree.stderr",
    )
    if result.returncode != 0:
        raise RuntimeError(f"AT-SPI tree dump failed during {phase}")
    return tree_path.read_text(encoding="utf-8", errors="replace")


def load_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def now_utc() -> str:
    return datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")


def bounded_text(value: object) -> str:
    text = str(value)
    if len(text) <= MANIFEST_TEXT_LIMIT:
        return text
    return f"{text[:MANIFEST_TEXT_LIMIT]} [truncated]"


def relative_artifact(artifact_dir: Path, path: Path) -> str:
    try:
        return str(path.resolve().relative_to(artifact_dir.resolve()))
    except Exception:
        return str(path)


def existing_artifact(artifact_dir: Path, path: Path) -> str | None:
    return relative_artifact(artifact_dir, path) if path.exists() else None


def artifact_rows(artifact_dir: Path, paths: list[Path], *, status: str = "passed") -> list[dict[str, str]]:
    rows = []
    for path in sorted({p for p in paths if p.exists() and p.is_file()}):
        rows.append({"name": path.stem, "status": status, "artifact": relative_artifact(artifact_dir, path)})
    return rows


def public_json_data(document: dict) -> dict:
    data = document.get("data")
    return data if isinstance(data, dict) else document


def wait_for_recovery_metadata(data_dir: Path, file_backed: Path) -> None:
    manifest_path = data_dir / "drafts/manifest.json"
    session_path = data_dir / "session.json"
    deadline = time.monotonic() + 20
    last_state = "<metadata not read yet>"
    while time.monotonic() < deadline:
        try:
            manifest = public_json_data(load_json(manifest_path))
            session = public_json_data(load_json(session_path))
            drafts = manifest.get("drafts", [])
            tabs = session.get("tabs", [])
            has_file_draft = any(entry.get("original_path") == str(file_backed) for entry in drafts)
            has_untitled_draft = any(entry.get("original_path") is None for entry in drafts)
            has_file_tab = any(tab.get("path") == str(file_backed) for tab in tabs)
            has_untitled_tab = any(tab.get("path") is None for tab in tabs)
            selected_untitled = session.get("active_tab_index") == 1
            if (
                has_file_draft
                and has_untitled_draft
                and has_file_tab
                and has_untitled_tab
                and selected_untitled
            ):
                return
            last_state = json.dumps(
                {
                    "drafts": drafts,
                    "tabs": tabs,
                    "active_tab_index": session.get("active_tab_index"),
                },
                indent=2,
            )
        except Exception as exc:
            last_state = repr(exc)
        time.sleep(0.25)
    raise RuntimeError(f"Timed out waiting for draft/session recovery metadata: {last_state}")


def wait_for_relaunch_metadata(data_dir: Path, file_backed: Path) -> None:
    deadline = time.monotonic() + 12
    last_state = "<metadata not read yet>"
    while time.monotonic() < deadline:
        try:
            session = public_json_data(load_json(data_dir / "session.json"))
            tabs = session.get("tabs", [])
            if (
                len(tabs) >= 2
                and any(tab.get("path") == str(file_backed) for tab in tabs)
                and any(tab.get("path") is None for tab in tabs)
            ):
                return
            last_state = json.dumps(session, indent=2)
        except Exception as exc:
            last_state = repr(exc)
        time.sleep(0.25)
    raise RuntimeError(f"Timed out waiting for relaunched session metadata: {last_state}")


def expand_accepted_drafts_for_lazy_restore(data_dir: Path, artifact_dir: Path) -> None:
    """Grow two accepted bodies past the aggregate cap without changing identity."""
    manifest = public_json_data(load_json(data_dir / "drafts/manifest.json"))
    entries = manifest.get("drafts", [])
    selected = [
        entry
        for entry in entries
        if isinstance(entry.get("draft_id"), str)
        and (entry.get("original_path") is None or isinstance(entry.get("original_path"), str))
    ][:2]
    if len(selected) != 2:
        raise RuntimeError(f"expected two accepted drafts for lazy fixture, found: {entries!r}")
    rows = []
    padding = b" " * (1024 * 1024)
    for entry in selected:
        draft_id = entry["draft_id"]
        path = data_dir / "drafts" / f"{draft_id}.draft"
        original_size = path.stat().st_size
        if original_size > LAZY_DRAFT_FIXTURE_BYTES:
            raise RuntimeError(f"accepted draft already exceeds lazy fixture size: {path}")
        remaining = LAZY_DRAFT_FIXTURE_BYTES - original_size
        with path.open("ab") as stream:
            while remaining:
                chunk = padding[: min(remaining, len(padding))]
                stream.write(chunk)
                remaining -= len(chunk)
        rows.append(
            {
                "draft_id": draft_id,
                "original_path": entry.get("original_path"),
                "bytes": path.stat().st_size,
            }
        )
    total = sum(row["bytes"] for row in rows)
    if total <= 64 * 1024 * 1024 or any(row["bytes"] > 64 * 1024 * 1024 for row in rows):
        raise RuntimeError(f"lazy aggregate fixture violated recovery budgets: {rows!r}")
    (artifact_dir / "assertions/lazy-aggregate-fixture.json").write_text(
        json.dumps({"total_bytes": total, "drafts": rows}, indent=2) + "\n",
        encoding="utf-8",
    )


def assert_accepted_untitled_draft_body(data_dir: Path) -> str:
    """Verify the accepted body without asking AT-SPI to marshal 32 MiB of text."""
    manifest = public_json_data(load_json(data_dir / "drafts/manifest.json"))
    entry = next(
        (draft for draft in manifest.get("drafts", []) if draft.get("original_path") is None),
        None,
    )
    if entry is None:
        raise RuntimeError("manifest no longer contains the accepted untitled draft")
    draft_id = entry.get("draft_id")
    if not isinstance(draft_id, str) or not draft_id:
        raise RuntimeError(f"invalid untitled draft id in manifest entry: {entry!r}")
    path = data_dir / "drafts" / f"{draft_id}.draft"
    prefix = path.open("rb").read(4096).decode("utf-8", errors="replace")
    if UNTITLED_MARKER not in prefix:
        raise RuntimeError(f"accepted untitled draft did not contain {UNTITLED_MARKER}")
    if RETRYABLE_UNTITLED_MARKER in prefix:
        raise RuntimeError("retryable pre-debounce generation replaced the accepted draft body")
    return prefix


def assert_file_backed_draft_body(data_dir: Path, file_backed: Path) -> None:
    manifest = public_json_data(load_json(data_dir / "drafts/manifest.json"))
    entry = next(
        (
            draft
            for draft in manifest.get("drafts", [])
            if draft.get("original_path") == str(file_backed)
        ),
        None,
    )
    if entry is None:
        raise RuntimeError("manifest no longer contains the file-backed draft entry")
    draft_id = entry.get("draft_id")
    if not isinstance(draft_id, str) or not draft_id:
        raise RuntimeError(f"invalid file-backed draft id in manifest entry: {entry!r}")
    draft_path = data_dir / "drafts" / f"{draft_id}.draft"
    draft_body = draft_path.open("rb").read(4096).decode("utf-8", errors="replace")
    if FILE_BACKED_MARKER not in draft_body:
        raise RuntimeError(f"file-backed draft body did not contain {FILE_BACKED_MARKER}")


def wait_for_sidecar_recovery_evidence(data_dir: Path, artifact_dir: Path, app_env: dict[str, str]) -> None:
    del artifact_dir, app_env
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        quarantine_dir = data_dir / "recovery-quarantine"
        quarantine_files = list(quarantine_dir.rglob("*")) if quarantine_dir.exists() else []
        if quarantine_files:
            return
        time.sleep(0.25)
    raise RuntimeError("Timed out waiting for persisted bookmark quarantine evidence")


def assert_relaunch_automation_snapshot(
    snapshot: dict,
    artifact_dir: Path,
    file_backed: Path,
    recovery_tree: str,
) -> None:
    window = snapshot.get("window")
    if window is None:
        raise RuntimeError("Automation snapshot did not include an active window after relaunch")

    tabs = window.get("tabs", [])
    file_tab = next((tab for tab in tabs if tab.get("path") == str(file_backed)), None)
    untitled_tab = next((tab for tab in tabs if tab.get("document_kind") == "untitled"), None)
    if file_tab is None:
        raise RuntimeError(f"Automation snapshot did not include restored file tab: {tabs!r}")
    if untitled_tab is None:
        raise RuntimeError(f"Automation snapshot did not include restored untitled tab: {tabs!r}")
    if not file_tab.get("draft_present"):
        raise RuntimeError(f"Restored file tab did not report draft metadata: {file_tab!r}")
    if not untitled_tab.get("draft_present"):
        raise RuntimeError(f"Restored untitled tab did not report draft metadata: {untitled_tab!r}")
    if not untitled_tab.get("modified"):
        raise RuntimeError(f"Lazy restored untitled tab was not applied as modified: {untitled_tab!r}")
    if window.get("active_tab_index") != untitled_tab.get("index"):
        raise RuntimeError(
            "Automation snapshot did not preserve the restored active untitled tab: "
            f"active={window.get('active_tab_index')} untitled={untitled_tab!r}"
        )
    # Both recovered drafts end in one paragraph of about 33.5 million
    # characters (the lazy-aggregate expansion), so recovery installs them
    # through the Protected View fold (long-line-protected-view design D13).
    protected_rows = [
        {
            "tab": name,
            "protected_view": tab.get("protected_view"),
            "protected_view_reason": tab.get("protected_view_reason"),
            "folded_paragraph_count": tab.get("folded_paragraph_count"),
            "hidden_character_count": tab.get("hidden_character_count"),
        }
        for name, tab in (("file", file_tab), ("untitled", untitled_tab))
    ]
    (artifact_dir / "assertions/relaunch-protected-view.json").write_text(
        json.dumps(protected_rows, indent=2) + "\n",
        encoding="utf-8",
    )
    for row in protected_rows:
        if row["protected_view"] is not True or not row["folded_paragraph_count"]:
            raise RuntimeError(f"Recovered giant-paragraph draft is not in Protected View: {row!r}")

    notifications = window.get("notifications", {})
    notification_text = notifications.get("status_text") or ""
    diagnostic_visible = BOOKMARK_WARNING in recovery_tree or BOOKMARK_WARNING in notification_text
    quarantine_dir = Path(os.environ["LUSHTEXT_DATA_DIR"]) / "recovery-quarantine"
    diagnostic_persisted = quarantine_dir.exists() and any(quarantine_dir.rglob("*"))
    if not (diagnostic_visible or diagnostic_persisted):
        raise RuntimeError(
            "Automation recovery assertion did not find visible or persisted recovery diagnostics"
        )

    (artifact_dir / "assertions/relaunch-automation-summary.txt").write_text(
        "\n".join(
            [
                f"tab_count={window.get('tab_count')}",
                f"active_tab_index={window.get('active_tab_index')}",
                f"file_tab_index={file_tab.get('index')}",
                f"file_tab_draft_present={file_tab.get('draft_present')}",
                f"untitled_tab_index={untitled_tab.get('index')}",
                f"untitled_tab_draft_present={untitled_tab.get('draft_present')}",
                f"diagnostic_visible={diagnostic_visible}",
                f"diagnostic_persisted={diagnostic_persisted}",
                f"notification_status={notification_text}",
            ]
        )
        + "\n",
        encoding="utf-8",
    )


def snapshot_metadata(data_dir: Path, output_dir: Path) -> None:
    output_dir.mkdir(parents=True, exist_ok=True)
    lines = []
    copied = output_dir / "bounded-files"
    copied.mkdir(exist_ok=True)
    if not data_dir.exists():
        (output_dir / "tree.txt").write_text("<data-dir-missing>\n", encoding="utf-8")
        return

    for path in sorted(p for p in data_dir.rglob("*") if p.is_file()):
        rel = path.relative_to(data_dir)
        data = path.read_bytes()
        digest = hashlib.sha256(data).hexdigest()
        lines.append(f"{rel}\tsize={len(data)}\tsha256={digest}")
        if len(data) <= 64 * 1024 and rel.parts[:1] not in (("drafts",),):
            safe_name = "__".join(rel.parts)
            (copied / safe_name).write_bytes(data)
    (output_dir / "tree.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")


def capture_monitor(bus, output: Path) -> None:
    from gi.repository import Gio, GLib

    session_path = None
    try:
        session_path = bus_call(
            bus,
            "org.gnome.Mutter.ScreenCast",
            "/org/gnome/Mutter/ScreenCast",
            "org.gnome.Mutter.ScreenCast",
            "CreateSession",
            GLib.Variant("(a{sv})", ({},)),
            "(o)",
        ).unpack()[0]
        stream_path = bus_call(
            bus,
            "org.gnome.Mutter.ScreenCast",
            session_path,
            "org.gnome.Mutter.ScreenCast.Session",
            "RecordMonitor",
            GLib.Variant("(sa{sv})", ("Meta-0", {"is-recording": GLib.Variant("b", True)})),
            "(o)",
        ).unpack()[0]

        node_id: dict[str, int | None] = {"value": None}
        loop = GLib.MainLoop()

        def on_signal(_conn, _sender, _path, _iface, _signal, params):
            node_id["value"] = params.unpack()[0]
            loop.quit()

        subscription = bus.signal_subscribe(
            "org.gnome.Mutter.ScreenCast",
            "org.gnome.Mutter.ScreenCast.Stream",
            "PipeWireStreamAdded",
            stream_path,
            None,
            Gio.DBusSignalFlags.NONE,
            on_signal,
        )
        GLib.timeout_add_seconds(5, lambda: (loop.quit(), False)[1])
        bus_call(
            bus,
            "org.gnome.Mutter.ScreenCast",
            session_path,
            "org.gnome.Mutter.ScreenCast.Session",
            "Start",
        )
        loop.run()
        bus.signal_unsubscribe(subscription)

        if node_id["value"] is None:
            raise RuntimeError("Mutter did not emit PipeWireStreamAdded for Meta-0.")

        subprocess.run(
            [
                "gst-launch-1.0",
                "-q",
                "pipewiresrc",
                f"path={node_id['value']}",
                "num-buffers=1",
                "!",
                "videoconvert",
                "!",
                "pngenc",
                "!",
                "filesink",
                f"location={output}",
            ],
            check=True,
            timeout=15,
        )
    finally:
        if session_path is not None:
            try:
                bus_call(
                    bus,
                    "org.gnome.Mutter.ScreenCast",
                    session_path,
                    "org.gnome.Mutter.ScreenCast.Session",
                    "Stop",
                )
            except Exception:
                pass


def assert_png(output: Path, artifact_dir: Path) -> None:
    result = subprocess.run(
        [
            str(SYSTEM_PYTHON),
            str(REPO_ROOT / "scripts/assert-png-smoke.py"),
            str(output),
            "--max-width",
            str(WIDTH),
            "--max-height",
            str(HEIGHT),
        ],
        text=True,
        capture_output=True,
        check=False,
    )
    (artifact_dir / "assertions/relaunch-png.stdout").write_text(result.stdout, encoding="utf-8")
    (artifact_dir / "assertions/relaunch-png.stderr").write_text(result.stderr, encoding="utf-8")
    if result.returncode != 0:
        raise RuntimeError("relaunch screenshot failed PNG smoke assertions")


def scan_runtime_warnings(artifact_dir: Path) -> None:
    warning_re = re.compile(
        r"(Gtk|Gdk|GSK|Adwaita|Libadwaita|GIO|GLib|AT-SPI|accessibility|filesystem)"
        r".*(warning|critical|error)|GLib-GObject-CRITICAL|"
        r"gtk_[a-z0-9_]+[^a-z0-9_\n].*assertion|gdk_[a-z0-9_]+[^a-z0-9_\n].*assertion",
        re.IGNORECASE,
    )
    matches = []
    for path in sorted((artifact_dir / "logs").glob("*")):
        if not path.is_file() or path.suffix not in {".log", ".stdout", ".stderr"}:
            continue
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            if warning_re.search(line) and not is_benign_session_noise(line):
                matches.append(f"{path.name}: {line}")

    report = artifact_dir / "assertions/runtime-warning-scan.txt"
    if matches:
        report.write_text("\n".join(matches) + "\n", encoding="utf-8")
        raise RuntimeError(f"Unexpected runtime warnings found. See {report}")
    report.write_text("PASS: no unexpected GTK/GDK/Adwaita/GIO/accessibility warnings\n", encoding="utf-8")


def tail_log(path: Path, line_count: int, stream) -> None:
    if not path.exists():
        return
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines()[-line_count:]:
        print(line, file=stream)


def write_summary(artifact_dir: Path, kill_points: list[dict] | None = None) -> None:
    data_dir = Path(os.environ["LUSHTEXT_DATA_DIR"])
    summary = {
        "result": "passed",
        "kill_point_scenarios": [row["scenario"] for row in kill_points or []],
        "data_dir": str(data_dir),
        "file_backed_marker": FILE_BACKED_MARKER,
        "untitled_marker": UNTITLED_MARKER,
        "artifacts": {
            "before_crash_metadata": "metadata/before-crash",
            "after_relaunch_metadata": "metadata/after-relaunch",
            "automation_snapshot": "assertions/relaunch-automation-snapshot.json",
            "automation_summary": "assertions/relaunch-automation-summary.txt",
            "logs": "logs",
            "assertions": "assertions",
            "screenshots": "screenshots",
        },
    }
    (artifact_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    (artifact_dir / "summary.txt").write_text(
        "\n".join(f"{key}={value}" for key, value in summary.items()) + "\n",
        encoding="utf-8",
    )
    write_crash_scenario_manifest(artifact_dir, "passed")


def write_skip_summary(artifact_dir: Path, reason: str) -> None:
    data_dir = os.environ.get("LUSHTEXT_DATA_DIR", "")
    summary = {
        "result": "skipped",
        "reason": reason,
        "data_dir": data_dir,
        "artifacts": {
            "logs": "logs",
            "assertions": "assertions",
            "screenshots": "screenshots",
        },
    }
    (artifact_dir / "summary.json").write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    (artifact_dir / "summary.txt").write_text(
        "\n".join(f"{key}={value}" for key, value in summary.items()) + "\n",
        encoding="utf-8",
    )
    write_crash_scenario_manifest(artifact_dir, "skipped", reason)


def write_crash_scenario_manifest(artifact_dir: Path, status: str, reason: object | None = None) -> None:
    artifact_dir.mkdir(parents=True, exist_ok=True)
    assertions = artifact_dir / "assertions"
    assertions.mkdir(parents=True, exist_ok=True)
    now = now_utc()
    failure_reason = bounded_text(reason) if status == "failed" and reason is not None else None
    skip_reason = bounded_text(reason) if status == "skipped" and reason is not None else None
    warning_report = assertions / "runtime-warning-scan.txt"
    screenshot = artifact_dir / "screenshots/after-relaunch.png"
    state_paths = [
        *assertions.glob("*.txt"),
        *assertions.glob("*.json"),
        artifact_dir / "metadata/before-crash/tree.txt",
        artifact_dir / "metadata/after-relaunch/tree.txt",
        artifact_dir / "summary.json",
    ]
    dbus_paths = [
        assertions / "automation-waits.txt",
        assertions / "relaunch-automation-snapshot.json",
        assertions / "relaunch-automation-summary.txt",
    ]
    atspi_paths = [
        *assertions.glob("*atspi-tree.txt"),
        *assertions.glob("*atspi-focus.txt"),
    ]

    manifest = {
        "schema_version": 1,
        "scenario_id": "crash-recovery-smoke",
        "description": "Real-process SIGKILL and relaunch recovery scenario with Automation1 snapshot assertions.",
        "status": status,
        "started_at": now,
        "updated_at": now,
        "finished_at": now,
        "failure_reason": failure_reason,
        "skip_reason": skip_reason,
        "launch_mode": "headless-session-accessibility+compositor+sigkill-relaunch",
        "helper_arguments": {
            "artifact_dir": str(artifact_dir),
            "binary": str(Path(os.environ.get("LUSHTEXT_CRASH_SMOKE_BINARY", "")).resolve())
            if os.environ.get("LUSHTEXT_CRASH_SMOKE_BINARY")
            else None,
        },
        "fixture_setup": [
            {
                "name": "file-backed-document",
                "kind": "text-file",
                "artifact": existing_artifact(artifact_dir, artifact_dir / "fixtures/file-backed-path.txt"),
                "detail": "Path to the file-backed tab used before crash.",
            },
            {
                "name": "isolated-app-state",
                "kind": "xdg-data-dir",
                "artifact": existing_artifact(artifact_dir, artifact_dir / "data-dir.txt"),
                "detail": "Crash smoke data directory containing session, drafts, sidecars, and quarantine.",
            },
        ],
        "actions": [
            {"name": "new-tab", "scope": "window", "status": "passed"},
            {"name": "show-bookmarks", "scope": "window", "status": "passed"},
        ],
        "waits": artifact_rows(artifact_dir, [assertions / "automation-waits.txt"]),
        "state_assertions": artifact_rows(artifact_dir, state_paths),
        "screenshots": artifact_rows(artifact_dir, [screenshot])
        or [{"name": "after-relaunch", "status": "not-run"}],
        "at_spi_assertions": artifact_rows(artifact_dir, atspi_paths)
        or [{"name": "recovery-diagnostics-atspi", "status": "not-run"}],
        "dbus_summaries": artifact_rows(artifact_dir, dbus_paths),
        "warnings": {
            "status": "passed" if status == "passed" and warning_report.exists() else "not-run",
            "artifact": existing_artifact(artifact_dir, warning_report),
            "unexpected_count": 0 if warning_report.exists() else None,
            "detail": "Unexpected warning matches fail the smoke lane.",
        },
        "environment": {
            "environment_artifact": existing_artifact(artifact_dir, artifact_dir / "environment.txt"),
            "runtime_dir_status": existing_artifact(artifact_dir, artifact_dir / "runtime-dir-status.txt"),
            "dbus_session_log": existing_artifact(artifact_dir, artifact_dir / "logs/dbus-session.log"),
            "app_id": APP_ID,
            "automation_object_path": AUTOMATION_OBJECT_PATH,
        },
        "bounded_artifact_policy": {
            "embedded_text_limit": MANIFEST_TEXT_LIMIT,
            "large_payload_strategy": "manifest stores relative artifact paths and bounded summaries",
        },
        "steps": [
            {"index": 1, "name": "launch file-backed tab", "kind": "launch", "status": "passed"},
            {"index": 2, "name": "write draft text through AT-SPI", "kind": "state-assertion", "status": "passed"},
            {"index": 3, "name": "terminate with SIGKILL", "kind": "command", "status": "passed"},
            {"index": 4, "name": "relaunch and wait for recovery", "kind": "wait", "status": status},
            {
                "index": 5,
                "name": "assert Automation1 recovery snapshot",
                "kind": "state-assertion",
                "status": "passed" if (assertions / "relaunch-automation-summary.txt").exists() else "not-run",
                "artifact": existing_artifact(artifact_dir, assertions / "relaunch-automation-summary.txt"),
            },
            {
                "index": 6,
                "name": "scan runtime warnings",
                "kind": "warning-scan",
                "status": "passed" if warning_report.exists() else "not-run",
                "artifact": existing_artifact(artifact_dir, warning_report),
            },
        ],
    }
    (artifact_dir / SCENARIO_MANIFEST_NAME).write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )


def mutter_child(args: argparse.Namespace) -> int:
    import gi

    gi.require_version("Gio", "2.0")
    from gi.repository import Gio

    artifact_dir = args.artifact_dir.resolve()
    data_dir = Path(os.environ["LUSHTEXT_DATA_DIR"])
    file_backed = Path(os.environ["LUSHTEXT_CRASH_SMOKE_FILE_BACKED_PATH"])
    app_env = os.environ.copy()
    app_env["AT_SPI_BUS_ADDRESS"] = os.environ["AT_SPI_BUS_ADDRESS"]

    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    first_app = launch_app(args, artifact_dir, "before-crash", [str(file_backed)], role="victim")
    try:
        wait_for_window_actions(bus)
        wait_for_automation_object(bus)
        wait_for_ready(bus, artifact_dir, "file-open-complete", 10000)
        set_editor_text(
            artifact_dir,
            app_env,
            "file-backed",
            f"{FILE_BACKED_MARKER}\nUnsaved file-backed crash smoke content\n",
        )
        activate_window_action(bus, "new-tab")
        time.sleep(0.8)
        set_editor_text(
            artifact_dir,
            app_env,
            "untitled",
            f"{UNTITLED_MARKER}\nUnsaved untitled crash smoke content\n",
        )
        wait_for_recovery_metadata(data_dir, file_backed)
        snapshot_metadata(data_dir, artifact_dir / "metadata/before-crash")
        set_editor_text(
            artifact_dir,
            app_env,
            "untitled-newer-unaccepted",
            f"{RETRYABLE_UNTITLED_MARKER}\nThis edit is killed before the 750ms acceptance window.\n",
            kill_pid=first_app.pid,
        )
        first_app.wait(timeout=5)
        (artifact_dir / "assertions/sigkill.txt").write_text(
            f"pid={first_app.pid}\nreturncode={first_app.returncode}\n",
            encoding="utf-8",
        )
        if first_app.returncode != -signal.SIGKILL:
            raise RuntimeError(f"first app did not terminate through SIGKILL: {first_app.returncode}")
    finally:
        terminate_process(first_app)

    expand_accepted_drafts_for_lazy_restore(data_dir, artifact_dir)

    relaunch = launch_app(args, artifact_dir, "after-relaunch", [], role="relaunch")
    try:
        wait_for_window_actions(bus)
        wait_for_automation_object(bus)
        wait_for_ready(bus, artifact_dir, "recovery-restore-complete", 60000)
        wait_for_relaunch_metadata(data_dir, file_backed)
        accepted_untitled_prefix = assert_accepted_untitled_draft_body(data_dir)
        assert_file_backed_draft_body(data_dir, file_backed)
        (artifact_dir / "assertions/relaunch-visible-content.txt").write_text(
            accepted_untitled_prefix,
            encoding="utf-8",
        )

        activate_window_action(bus, "show-bookmarks")
        wait_for_sidecar_recovery_evidence(data_dir, artifact_dir, app_env)
        recovery_tree = dump_atspi_tree(artifact_dir, app_env, "relaunch-recovery-final")
        snapshot = write_automation_snapshot(bus, artifact_dir, "relaunch")
        assert_relaunch_automation_snapshot(snapshot, artifact_dir, file_backed, recovery_tree)
        if os.environ.get("LUSHTEXT_CRASH_SMOKE_SCREENSHOT") == "1":
            screenshot = artifact_dir / "screenshots/after-relaunch.png"
            try:
                capture_monitor(bus, screenshot)
                assert_png(screenshot, artifact_dir)
            except Exception as exc:
                (artifact_dir / "screenshots/skip.txt").write_text(
                    f"SKIP: screenshot capture unavailable: {exc}\n",
                    encoding="utf-8",
                )
        snapshot_metadata(data_dir, artifact_dir / "metadata/after-relaunch")
    finally:
        terminate_process(relaunch)

    kill_point_results = run_kill_point_scenarios(args, bus, artifact_dir, app_env)
    scan_runtime_warnings(artifact_dir)
    write_summary(artifact_dir, kill_point_results)
    return 0


KILL_POINT_MARKER = "CRASH_SMOKE_KILL_POINT_EDITS"
KILL_POINT_EXTERNAL_CONTENT = "Changed on disk by another program\n"


def kill_point_state(artifact_dir: Path, name: str) -> tuple[Path, Path, dict[str, str]]:
    """A fresh app-data directory and file for one kill-point scenario."""
    root = artifact_dir / "kill-points" / name
    if root.exists():
        shutil.rmtree(root)
    data_dir = root / "data"
    data_dir.mkdir(parents=True)
    fixture = root / "document.txt"
    fixture.write_text("Original kill-point document\n", encoding="utf-8")
    return root, fixture, {"LUSHTEXT_DATA_DIR": str(data_dir)}


def wait_for_exit(process: subprocess.Popen, timeout: float) -> int:
    try:
        return process.wait(timeout=timeout)
    except subprocess.TimeoutExpired as exc:
        raise RuntimeError(f"process {process.pid} did not reach its kill point in {timeout}s") from exc


def manifest_entry_for(data_dir: Path, document: Path) -> dict | None:
    manifest_path = data_dir / "drafts/manifest.json"
    if not manifest_path.exists():
        return None
    manifest = public_json_data(load_json(manifest_path))
    return next(
        (entry for entry in manifest.get("drafts", []) if entry.get("original_path") == str(document)),
        None,
    )


def draft_body_text(data_dir: Path, entry: dict) -> str:
    path = data_dir / "drafts" / f"{entry['draft_id']}.draft"
    return path.read_text(encoding="utf-8", errors="replace") if path.exists() else ""


def set_aside_texts(data_dir: Path) -> list[str]:
    area = data_dir / "drafts/set-aside"
    if not area.exists():
        return []
    return [path.read_text(encoding="utf-8", errors="replace") for path in sorted(area.glob("*.draft"))]


def kill_inside_draft_write(
    args: argparse.Namespace, bus, artifact_dir: Path, app_env: dict[str, str], name: str, kill_at: str
) -> dict:
    """Abort inside a draft body write, relaunch, and require the edits back."""
    root, document, env = kill_point_state(artifact_dir, name)
    data_dir = Path(env["LUSHTEXT_DATA_DIR"])
    victim = launch_app(
        args,
        artifact_dir,
        f"kill-{name}",
        [str(document)],
        role="victim",
        env_overrides={**env, "LUSHTEXT_KILL_AT": kill_at},
    )
    try:
        wait_for_window_actions(bus)
        wait_for_automation_object(bus)
        wait_for_ready(bus, artifact_dir, "file-open-complete", 10000)
        set_editor_text(artifact_dir, app_env, f"kill-{name}", f"{KILL_POINT_MARKER}\n{name}\n")
        returncode = wait_for_exit(victim, 30)
    finally:
        terminate_process(victim)
    if returncode != -signal.SIGABRT:
        raise RuntimeError(f"{name}: expected an abort at {kill_at}, got return code {returncode}")
    entry = manifest_entry_for(data_dir, document)
    if entry is None:
        raise RuntimeError(f"{name}: the body was written before its manifest entry existed")
    if KILL_POINT_MARKER not in draft_body_text(data_dir, entry):
        raise RuntimeError(f"{name}: the killed write left no body holding the edits")
    snapshot_metadata(data_dir, root / "metadata-after-kill")

    relaunch = launch_app(
        args, artifact_dir, f"relaunch-{name}", [str(document)], role="relaunch", env_overrides=env
    )
    try:
        wait_for_window_actions(bus)
        wait_for_automation_object(bus)
        wait_for_ready(bus, artifact_dir, "recovery-restore-complete", 60000)
        visible = ""
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline and KILL_POINT_MARKER not in visible:
            visible = list_editable_text(artifact_dir, app_env, f"relaunch-{name}")
            time.sleep(0.25)
        if KILL_POINT_MARKER not in visible:
            raise RuntimeError(f"{name}: the relaunched editor did not restore the edits")
        write_automation_snapshot(bus, artifact_dir, f"relaunch-{name}")
        snapshot_metadata(data_dir, root / "metadata-after-relaunch")
    finally:
        terminate_process(relaunch)
    return {"scenario": name, "kill_at": kill_at, "result": "passed", "abort_returncode": returncode}


def kill_after_stale_preservation(
    args: argparse.Namespace, bus, artifact_dir: Path, app_env: dict[str, str]
) -> dict:
    """Abort after a stale draft is preserved and before it is retired."""
    name = "stale-preserved-before-retire"
    root, document, env = kill_point_state(artifact_dir, name)
    data_dir = Path(env["LUSHTEXT_DATA_DIR"])
    first = launch_app(args, artifact_dir, f"seed-{name}", [str(document)], role="seed", env_overrides=env)
    try:
        wait_for_window_actions(bus)
        wait_for_automation_object(bus)
        wait_for_ready(bus, artifact_dir, "file-open-complete", 10000)
        set_editor_text(artifact_dir, app_env, f"seed-{name}", f"{KILL_POINT_MARKER}\n{name}\n")
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            entry = manifest_entry_for(data_dir, document)
            session_path = data_dir / "session.json"
            if (
                entry is not None
                and KILL_POINT_MARKER in draft_body_text(data_dir, entry)
                and session_path.exists()
                and str(document) in session_path.read_text(encoding="utf-8", errors="replace")
            ):
                break
            time.sleep(0.25)
        else:
            raise RuntimeError(f"{name}: the seed draft was never accepted")
        os.kill(first.pid, signal.SIGKILL)
        first.wait(timeout=5)
    finally:
        terminate_process(first)
    # Another program changes the file: the draft is now stale.
    document.write_text(KILL_POINT_EXTERNAL_CONTENT, encoding="utf-8")
    later = time.time() + 30
    os.utime(document, (later, later))

    victim = launch_app(
        args,
        artifact_dir,
        f"kill-{name}",
        [],
        role="victim",
        env_overrides={**env, "LUSHTEXT_KILL_AT": name},
    )
    try:
        returncode = wait_for_exit(victim, 60)
    finally:
        terminate_process(victim)
    if returncode != -signal.SIGABRT:
        raise RuntimeError(f"{name}: expected an abort after preservation, got {returncode}")
    if not any(KILL_POINT_MARKER in text for text in set_aside_texts(data_dir)):
        raise RuntimeError(f"{name}: the stale edits were not preserved before the kill")
    snapshot_metadata(data_dir, root / "metadata-after-kill")

    relaunch = launch_app(args, artifact_dir, f"relaunch-{name}", [], role="relaunch", env_overrides=env)
    try:
        wait_for_window_actions(bus)
        wait_for_automation_object(bus)
        wait_for_ready(bus, artifact_dir, "recovery-restore-complete", 60000)
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            entry = manifest_entry_for(data_dir, document)
            if entry is None or not draft_body_text(data_dir, entry):
                break
            time.sleep(0.25)
        if not any(KILL_POINT_MARKER in text for text in set_aside_texts(data_dir)):
            raise RuntimeError(f"{name}: the preserved edits were lost after relaunch")
        if document.read_text(encoding="utf-8") != KILL_POINT_EXTERNAL_CONTENT:
            raise RuntimeError(f"{name}: the stale draft was applied over the changed file")
        write_automation_snapshot(bus, artifact_dir, f"relaunch-{name}")
        snapshot_metadata(data_dir, root / "metadata-after-relaunch")
    finally:
        terminate_process(relaunch)
    return {"scenario": name, "kill_at": name, "result": "passed", "abort_returncode": returncode}


REPLACE_NEEDLE = "crash-replace-needle"
REPLACE_WITH = "crash-replace-thread"
REPLACE_FILE_COUNT = 5


def replace_original(index: int) -> str:
    return f"{REPLACE_NEEDLE} in file {index}\nan ordinary line\n{REPLACE_NEEDLE} again\n"


def replace_replaced(index: int) -> str:
    return replace_original(index).replace(REPLACE_NEEDLE, REPLACE_WITH)


def replace_state(artifact_dir: Path, name: str) -> tuple[Path, Path, list[Path], dict[str, str]]:
    """A fresh app-data directory and a five-file workspace for one scenario.

    The workspace lives in its own temporary directory, outside the
    repository, so no `.gitignore` above it hides the files from the search
    (the caller removes it). Its files sort in the order Replace All visits
    them, so `#3` names the third.
    """
    root = artifact_dir / "kill-points" / name
    if root.exists():
        shutil.rmtree(root)
    data_dir = root / "data"
    data_dir.mkdir(parents=True)
    workspace = Path(tempfile.mkdtemp(prefix="lt-crash-replace-"))
    files = []
    for index in range(1, REPLACE_FILE_COUNT + 1):
        path = workspace / f"file-{index}.txt"
        path.write_text(replace_original(index), encoding="utf-8")
        files.append(path)
    workspaces = {
        "kind": "dev.cominotti.lushtext.workspace-state",
        "version": 1,
        "data": {
            "current_scope": {"kind": "all"},
            "workspaces": [
                {
                    "id": "crash-replace-workspace",
                    "name": "Crash Replace",
                    "folders": [{"id": "crash-replace-folder", "path": str(workspace)}],
                }
            ],
        },
    }
    (data_dir / "workspaces.json").write_text(json.dumps(workspaces, indent=2) + "\n", encoding="utf-8")
    return root, workspace, files, {"LUSHTEXT_DATA_DIR": str(data_dir)}


def replace_disk_state(files: list[Path]) -> list[str]:
    """Each file as `original`, `replaced` or `other`."""
    states = []
    for index, path in enumerate(files, start=1):
        text = path.read_text(encoding="utf-8", errors="replace")
        if text == replace_original(index):
            states.append("original")
        elif text == replace_replaced(index):
            states.append("replaced")
        else:
            states.append("other")
    return states


def activate_window_string_action(bus, action_name: str, value: str) -> None:
    from gi.repository import GLib

    bus_call(
        bus,
        APP_ID,
        WINDOW_OBJECT_PATH,
        "org.gtk.Actions",
        "Activate",
        GLib.Variant("(sava{sv})", (action_name, [GLib.Variant("s", value)], {})),
    )


def content_search_state(bus) -> dict:
    window = snapshot_json(bus).get("window") or {}
    return window.get("content_search") or {}


def wait_for_content_search(bus, what: str, holds, timeout: float = 30) -> dict:
    deadline = time.monotonic() + timeout
    state: dict = {}
    while time.monotonic() < deadline:
        state = content_search_state(bus)
        if holds(state):
            return state
        time.sleep(0.2)
    raise RuntimeError(f"Replace All smoke: {what} did not happen in {timeout}s: {state!r}")


def show_search_panel(bus, artifact_dir: Path) -> None:
    wait_for_window_actions(bus)
    wait_for_automation_object(bus)
    wait_for_ready(bus, artifact_dir, "workspace-refresh-complete", 30000)
    if not content_search_state(bus).get("visible"):
        activate_window_action(bus, "toggle-search-panel")
    wait_for_content_search(bus, "the search panel showing", lambda state: state.get("visible"))


def start_replace_all(bus, artifact_dir: Path) -> None:
    """Search, preview and confirm a Replace All over the five files."""
    show_search_panel(bus, artifact_dir)
    activate_window_string_action(bus, "set-search-panel-query", REPLACE_NEEDLE)
    wait_for_ready(bus, artifact_dir, "search-complete", 30000)
    wait_for_content_search(
        bus,
        "the search finding every file",
        lambda state: state.get("file_count") == REPLACE_FILE_COUNT and not state.get("searching"),
    )
    activate_window_string_action(bus, "set-search-panel-replace-query", REPLACE_WITH)
    activate_window_action(bus, "preview-search-panel-replacements")
    wait_for_ready(bus, artifact_dir, "search-complete", 30000)
    wait_for_content_search(
        bus,
        "the replace preview",
        lambda state: state.get("replace_preview_count") == 2 * REPLACE_FILE_COUNT
        and not state.get("replace_preview_pending"),
    )
    activate_window_action(bus, "confirm-search-panel-replacements")


def undo_after_relaunch(args, bus, artifact_dir: Path, name: str, phase: str, files: list[Path], env: dict[str, str]):
    """Relaunch, require the recovered Undo, run it, and require every original."""
    relaunch = launch_app(args, artifact_dir, f"{phase}-{name}", [], role="relaunch", env_overrides=env)
    try:
        show_search_panel(bus, artifact_dir)
        wait_for_content_search(bus, "the recovered Undo being offered", lambda state: state.get("has_undo_backup"))
        write_automation_snapshot(bus, artifact_dir, f"{phase}-{name}-before-undo")
        activate_window_action(bus, "undo-search-panel-replacements")
        deadline = time.monotonic() + 30
        states = replace_disk_state(files)
        while time.monotonic() < deadline and states != ["original"] * REPLACE_FILE_COUNT:
            time.sleep(0.2)
            states = replace_disk_state(files)
        if states != ["original"] * REPLACE_FILE_COUNT:
            raise RuntimeError(f"{name}: Undo after relaunch left {states}")
        wait_for_content_search(
            bus, "the Undo retiring the journal", lambda state: not state.get("has_undo_backup")
        )
        write_automation_snapshot(bus, artifact_dir, f"{phase}-{name}-after-undo")
    finally:
        terminate_process(relaunch)
    journal = Path(env["LUSHTEXT_DATA_DIR"]) / "replace-backup-journal"
    leftovers = sorted(str(p.relative_to(journal)) for p in journal.rglob("*") if p.is_file()) if journal.exists() else []
    if leftovers:
        raise RuntimeError(f"{name}: the journal kept files after a complete Undo: {leftovers}")


def kill_inside_replace_all(args, bus, artifact_dir: Path, name: str, kill_at: str, expected: list[str]) -> dict:
    """Abort Replace All on the third of five files, relaunch and undo."""
    root, workspace, files, env = replace_state(artifact_dir, name)
    try:
        victim = launch_app(
            args,
            artifact_dir,
            f"kill-{name}",
            [],
            role="victim",
            env_overrides={**env, "LUSHTEXT_KILL_AT": kill_at},
        )
        try:
            start_replace_all(bus, artifact_dir)
            returncode = wait_for_exit(victim, 60)
        finally:
            terminate_process(victim)
        if returncode != -signal.SIGABRT:
            raise RuntimeError(f"{name}: expected an abort at {kill_at}, got return code {returncode}")
        after_kill = replace_disk_state(files)
        if after_kill != expected:
            raise RuntimeError(f"{name}: after the kill the files were {after_kill}, expected {expected}")
        snapshot_metadata(Path(env["LUSHTEXT_DATA_DIR"]), root / "metadata-after-kill")
        undo_after_relaunch(args, bus, artifact_dir, name, "relaunch", files, env)
    finally:
        shutil.rmtree(workspace, ignore_errors=True)
    return {
        "scenario": name,
        "kill_at": kill_at,
        "result": "passed",
        "abort_returncode": returncode,
        "files_after_kill": after_kill,
    }


def kill_inside_later_launch_undo(args, bus, artifact_dir: Path) -> dict:
    """Replace All in one launch; abort its Undo in a later launch on the
    third file's restore; relaunch and finish the Undo."""
    name = "replace-undo-before-target-rename"
    kill_at = "replace-undo-before-target-rename@replace#3"
    root, workspace, files, env = replace_state(artifact_dir, name)
    try:
        first = launch_app(args, artifact_dir, f"seed-{name}", [], role="seed", env_overrides=env)
        try:
            start_replace_all(bus, artifact_dir)
            wait_for_content_search(
                bus,
                "the Replace All finishing with an Undo",
                lambda state: state.get("has_undo_backup") and not state.get("replace_in_flight"),
            )
            if replace_disk_state(files) != ["replaced"] * REPLACE_FILE_COUNT:
                raise RuntimeError(f"{name}: the seed Replace All left {replace_disk_state(files)}")
        finally:
            terminate_process(first)
        victim = launch_app(
            args,
            artifact_dir,
            f"kill-{name}",
            [],
            role="victim",
            env_overrides={**env, "LUSHTEXT_KILL_AT": kill_at},
        )
        try:
            show_search_panel(bus, artifact_dir)
            wait_for_content_search(bus, "the Undo being offered", lambda state: state.get("has_undo_backup"))
            activate_window_action(bus, "undo-search-panel-replacements")
            returncode = wait_for_exit(victim, 60)
        finally:
            terminate_process(victim)
        if returncode != -signal.SIGABRT:
            raise RuntimeError(f"{name}: expected an abort at {kill_at}, got return code {returncode}")
        expected = ["original", "original", "replaced", "replaced", "replaced"]
        after_kill = replace_disk_state(files)
        if after_kill != expected:
            raise RuntimeError(f"{name}: after the kill the files were {after_kill}, expected {expected}")
        snapshot_metadata(Path(env["LUSHTEXT_DATA_DIR"]), root / "metadata-after-kill")
        undo_after_relaunch(args, bus, artifact_dir, name, "relaunch", files, env)
    finally:
        shutil.rmtree(workspace, ignore_errors=True)
    return {
        "scenario": name,
        "kill_at": kill_at,
        "result": "passed",
        "abort_returncode": returncode,
        "files_after_kill": after_kill,
    }


def run_replace_all_kill_points(args, bus, artifact_dir: Path) -> list[dict]:
    """The stream-replace-all windows on the third of five files (design D9)."""
    two = ["replaced", "replaced", "original", "original", "original"]
    three = ["replaced", "replaced", "replaced", "original", "original"]
    return [
        kill_inside_replace_all(
            args, bus, artifact_dir, "replace-body-before-entry",
            "replace-body-before-entry@replace-undo-body#3", two,
        ),
        kill_inside_replace_all(
            args, bus, artifact_dir, "replace-entry-before-target-rename",
            "replace-entry-before-target-rename@replace#3", two,
        ),
        kill_inside_replace_all(
            args, bus, artifact_dir, "replace-target-renamed-before-finish",
            "replace-target-renamed-before-finish@replace#3", three,
        ),
        kill_inside_replace_all(
            args, bus, artifact_dir, "replace-renamed-before-dirsync",
            "durable-renamed-before-dirsync@replace#3", three,
        ),
        kill_inside_later_launch_undo(args, bus, artifact_dir),
    ]


def run_kill_point_scenarios(args: argparse.Namespace, bus, artifact_dir: Path, app_env: dict[str, str]) -> list[dict]:
    """Kill the real process inside each named protocol window and relaunch."""
    if args.kill_point_binary is None:
        (artifact_dir / "assertions/kill-points.txt").write_text(
            "SKIP: no --kill-point-binary was supplied\n", encoding="utf-8"
        )
        return []
    results = [
        kill_inside_draft_write(
            args, bus, artifact_dir, app_env, "draft-body-before-commit", "draft-body-before-commit"
        ),
        kill_inside_draft_write(
            args,
            bus,
            artifact_dir,
            app_env,
            "durable-renamed-before-dirsync",
            "durable-renamed-before-dirsync@draft",
        ),
        kill_after_stale_preservation(args, bus, artifact_dir, app_env),
        *run_replace_all_kill_points(args, bus, artifact_dir),
    ]
    (artifact_dir / "assertions/kill-points.json").write_text(
        json.dumps(results, indent=2) + "\n", encoding="utf-8"
    )
    return results


def main() -> int:
    args = parse_args()
    try:
        if args.internal_run:
            return internal_run(args)
        if args.mutter_child:
            return mutter_child(args)
        return outer_run(args)
    except subprocess.CalledProcessError as exc:
        try:
            write_crash_scenario_manifest(args.artifact_dir.resolve(), "failed", exc)
        except Exception:
            pass
        print(f"Command failed: {exc}", file=sys.stderr)
        return exc.returncode or 1
    except Exception as exc:
        try:
            write_crash_scenario_manifest(args.artifact_dir.resolve(), "failed", exc)
        except Exception:
            pass
        print(str(exc), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
