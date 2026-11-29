#!/usr/bin/env python3
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path


SCRIPT_PATH = Path(__file__).resolve()
SCRIPT_DIR = SCRIPT_PATH.parent
SYSTEM_PYTHON = Path("/usr/bin/python3")
ATSPI_REGISTRYD = Path("/usr/libexec/at-spi2-registryd")
# The AT-SPI text wait runs after the application reported `idle`, so it waits
# for no application work: it bounds how long the probe may take to READ the
# tree. One walk is several synchronous AT-SPI calls per node, each answered by
# the application's main thread, so its wall time is node count times
# scheduler latency. Measured on the 150-223-node notes and bookmarks captures
# (2026-10-30, interpreter startup included): 0.4-2.5 s at host load ~25, and
# up to 5.4 s for the 223-node tree at load 50-100, already above the old fixed
# 5 s per-probe cap. A probe is therefore bounded only by the time left before
# this deadline, never by a shorter per-probe cap: a cap below the walk's cost
# kills every attempt and the wait cannot make progress however long it is
# (the `bookmarks-few` flake, where the probes were killed at load ~20). The
# probe stops at the first node carrying the text, so it usually reads about
# half the tree; 20 s leaves several full walks of headroom over the worst
# measured one, and the `probe_ms=` record shows when that stops being true.
ATSPI_TEXT_WAIT_SECONDS = 20
# The artifact dump after the wait walks the whole tree without stopping early,
# so it gets the same budget for the same reason (its old 15 s cap was not
# derived from anything).
ATSPI_TREE_DUMP_SECONDS = ATSPI_TEXT_WAIT_SECONDS
ATSPI_TREE_PROBE_TIMEOUT_SECONDS = 2
ATSPI_TREE_RETRY_INTERVAL_SECONDS = 0.2
# How deep every AT-SPI helper walks the accessible tree, kept equal to the tree
# dump's own default (`atspi-dump-tree.py`). LushText's editor text view sits at
# depth 30 or more, so a helper left at its old default of 30 silently stopped
# finding it when the window gained one more container level.
ATSPI_MAX_DEPTH = "44"


def discover_repo_root() -> Path:
    override = os.environ.get("LUSHTEXT_DEBUG_REPO_ROOT")
    if override:
        return Path(override).resolve()
    result = subprocess.run(
        ["git", "-C", str(SCRIPT_DIR), "rev-parse", "--show-toplevel"],
        text=True,
        capture_output=True,
        check=False,
    )
    if result.returncode == 0 and result.stdout.strip():
        return Path(result.stdout.strip()).resolve()
    for parent in SCRIPT_DIR.parents:
        if (parent / "Cargo.toml").is_file():
            return parent
    raise RuntimeError("Could not discover repository root; set LUSHTEXT_DEBUG_REPO_ROOT.")


REPO_ROOT = discover_repo_root()

# The deepest socket a session binds in its runtime directory is the session
# helper's private system bus, and dbus-daemon refuses a socket path over 99
# bytes. The same rule as `scripts/smoke_runtime_dir.py` (`runtime_base`),
# kept here so this helper stays self-contained.
SESSION_DEEPEST_SOCKET = "gtk-lush-session/system-bus"
DBUS_SOCKET_PATH_MAX = 99
SHORT_RUNTIME_BASE = "/tmp"


def short_runtime_parent(prefix: str) -> str:
    """The temp directory, unless a runtime root made in it could not bind the
    session's sockets; then SHORT_RUNTIME_BASE."""
    base = os.path.realpath(tempfile.gettempdir())
    # `tempfile.mkdtemp` appends eight random characters to the prefix.
    probe = os.path.join(base, prefix + "X" * 8, "runtime", SESSION_DEEPEST_SOCKET)
    return base if len(os.fsencode(probe)) <= DBUS_SOCKET_PATH_MAX else SHORT_RUNTIME_BASE


APP_ID = os.environ.get("LUSHTEXT_DEBUG_APP_ID", "dev.cominotti.lushtext")
APP_OBJECT_PATH = os.environ.get(
    "LUSHTEXT_DEBUG_APP_OBJECT_PATH", f"/{APP_ID.replace('.', '/')}"
)
WINDOW_OBJECT_PATH = f"{APP_OBJECT_PATH}/window/1"
AUTOMATION_OBJECT_PATH = f"{APP_OBJECT_PATH}/Automation"
AUTOMATION_INTERFACE = os.environ.get(
    "LUSHTEXT_DEBUG_AUTOMATION_INTERFACE", f"{APP_ID}.Automation1"
)
GSETTINGS_SCHEMA = os.environ.get("LUSHTEXT_DEBUG_GSETTINGS_SCHEMA", APP_ID)
GSETTINGS_SCHEMA_DIR = Path(
    os.environ.get("LUSHTEXT_DEBUG_GSETTINGS_SCHEMA_DIR", str(REPO_ROOT / "data"))
)


def positive_int(value: str) -> int:
    parsed = int(value)
    if parsed <= 0:
        raise argparse.ArgumentTypeError("must be a positive integer")
    return parsed


def non_negative_int(value: str) -> int:
    parsed = int(value)
    if parsed < 0:
        raise argparse.ArgumentTypeError("must be zero or a positive integer")
    return parsed


def bounded_float(value: str, *, minimum: float, maximum: float, label: str) -> float:
    try:
        parsed = float(value)
    except ValueError as exc:
        raise argparse.ArgumentTypeError(f"{label} must be a number") from exc
    if not minimum <= parsed <= maximum:
        raise argparse.ArgumentTypeError(f"{label} must be between {minimum} and {maximum}")
    return parsed


def text_scale_value(value: str) -> float:
    return bounded_float(value, minimum=0.5, maximum=3.0, label="text scale")


def opacity_value(value: str) -> float:
    return bounded_float(value, minimum=0.0, maximum=1.0, label="tab content opacity")


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Launch LushText under an isolated headless Mutter session, drive "
            "optional search text through D-Bus plus AT-SPI, and capture the "
            "Mutter monitor to a PNG."
        )
    )
    parser.add_argument("--file", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--search")
    parser.add_argument(
        "--expected-search-matches",
        type=non_negative_int,
        help="When --search is set, wait until Automation1 reports this editor match count.",
    )
    parser.add_argument("--enable-minimap", action="store_true")
    parser.add_argument(
        "--enable-atspi",
        action="store_true",
        help="Start the private AT-SPI registry even when no search text is set.",
    )
    parser.add_argument(
        "--app-action",
        action="append",
        default=[],
        help="Application action to activate before capture; may be repeated.",
    )
    parser.add_argument(
        "--window-action",
        action="append",
        default=[],
        help="Window action to activate before capture; may be repeated.",
    )
    parser.add_argument(
        "--window-string-action",
        action="append",
        default=[],
        metavar="ACTION=TEXT",
        help="Window action with one string parameter to activate before capture; may be repeated.",
    )
    parser.add_argument(
        "--window-bool-action",
        action="append",
        default=[],
        metavar="ACTION=true|false",
        help="Window action with one boolean parameter to activate before capture; may be repeated.",
    )
    parser.add_argument(
        "--wait-predicate",
        action="append",
        default=[],
        help="Automation1 readiness predicate to wait for before the final snapshot; may be repeated.",
    )
    parser.add_argument(
        "--wait-window-action",
        action="append",
        default=[],
        help="Window action name that must become enabled before capture; may be repeated.",
    )
    parser.add_argument(
        "--wait-atspi-text",
        action="append",
        default=[],
        help="Text that must appear in a bounded AT-SPI tree before capture; may be repeated.",
    )
    parser.add_argument(
        "--allow-file-open-failure",
        action="store_true",
        help=(
            "Continue after the initial file-open-complete wait reports a failed editor "
            "load so negative error-surface scenarios can capture AT-SPI evidence."
        ),
    )
    parser.add_argument(
        "--step",
        action="append",
        default=[],
        metavar="KIND:VALUE",
        help=(
            "Ordered scenario step. KIND is app-action, window-action, "
            "window-string-action, window-bool-action, wait-window-action, "
            "wait-predicate, wait-atspi-text, atspi-set-editor-text, "
            "atspi-click-button, atspi-focus-accessible, "
            "atspi-activate-accessible, atspi-context-click-accessible, "
            "atspi-key, or rd-key (a key chord such as Ctrl+Alt+I sent through "
            "Mutter's RemoteDesktop keyboard, after one focus click in the "
            "middle of the screen)."
        ),
    )
    parser.add_argument(
        "--color-scheme",
        choices=("default", "force-light", "force-dark"),
        default="default",
        help="LushText color-scheme GSettings value to apply before launch.",
    )
    parser.add_argument(
        "--high-contrast",
        action="store_true",
        help="Enable GNOME high-contrast accessibility preference before launch.",
    )
    parser.add_argument(
        "--show-status-shapes",
        action="store_true",
        help="Enable GNOME status-shape accessibility preference before launch.",
    )
    parser.add_argument(
        "--reduced-motion",
        action="store_true",
        help="Enable GNOME reduced-motion preference and disable interface animations before launch.",
    )
    parser.add_argument(
        "--text-scale",
        type=text_scale_value,
        help="Set org.gnome.desktop.interface text-scaling-factor before launch.",
    )
    parser.add_argument(
        "--tab-content-opacity",
        type=opacity_value,
        help="Set LushText editor/preview document-surface opacity before launch.",
    )
    parser.add_argument(
        "--capture-artifact-dir",
        type=Path,
        help="Directory for the helper's internal logs instead of a temporary directory.",
    )
    parser.add_argument(
        "--atspi-tree-output",
        type=Path,
        help="Write a bounded AT-SPI tree subset for the launched app.",
    )
    parser.add_argument(
        "--atspi-focus-output",
        type=Path,
        help="Write the focused accessible node path for the launched app.",
    )
    parser.add_argument(
        "--binary",
        type=Path,
        default=Path(os.environ["LUSHTEXT_DEBUG_BINARY"])
        if "LUSHTEXT_DEBUG_BINARY" in os.environ
        else None,
    )
    parser.add_argument("--repo-root", type=Path, default=REPO_ROOT)
    parser.add_argument("--app-id", default=APP_ID)
    parser.add_argument(
        "--app-object-path", default=os.environ.get("LUSHTEXT_DEBUG_APP_OBJECT_PATH")
    )
    parser.add_argument(
        "--automation-interface",
        default=os.environ.get("LUSHTEXT_DEBUG_AUTOMATION_INTERFACE"),
    )
    parser.add_argument(
        "--gsettings-schema", default=os.environ.get("LUSHTEXT_DEBUG_GSETTINGS_SCHEMA")
    )
    parser.add_argument(
        "--gsettings-schema-dir",
        type=Path,
        default=Path(os.environ["LUSHTEXT_DEBUG_GSETTINGS_SCHEMA_DIR"])
        if "LUSHTEXT_DEBUG_GSETTINGS_SCHEMA_DIR" in os.environ
        else None,
    )
    parser.add_argument("--width", type=positive_int, default=1600)
    parser.add_argument("--height", type=positive_int, default=1000)
    parser.add_argument("--keep-artifacts", action="store_true")
    parser.add_argument("--internal-run", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--mutter-child", action="store_true", help=argparse.SUPPRESS)
    return parser.parse_args()


# The session helper's exit status when the session touched the host
# (gtk_lush_proof_harness::session::SESSION_HYGIENE_EXIT_CODE).
SESSION_HYGIENE_EXIT_CODE = 93


def headless_session() -> str:
    """The one way this script starts a private headless session."""
    return str(REPO_ROOT / "scripts" / "headless-session")


def session_profile(args: argparse.Namespace) -> str:
    """`accessibility` when an AT-SPI bus is needed, else `screencast`."""
    if args.enable_atspi or args.atspi_tree_output is not None:
        return "accessibility"
    return "screencast"


def check_session_tools(profile: str) -> None:
    """Fail when the host lacks the session tools of `profile`."""
    result = subprocess.run(
        [headless_session(), "check-tools", "--profile", profile],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"The {profile} session is unavailable on this host (exit {result.returncode}): "
            f"{result.stdout.strip()[-400:]}. Run invowk cmd dev tools inside the Toolbx/container."
        )


def compositor_command(width: int, height: int, child: list[str]) -> list[str]:
    """The headless compositor stage of the current helper session."""
    return [headless_session(), "compositor", "--monitor", f"{width}x{height}", "--", *child]


def require_command(command: str) -> None:
    if shutil.which(command) is None:
        raise RuntimeError(
            f"Missing required command: {command}. Run invowk cmd dev tools inside the Toolbx/container."
        )


def configure_runtime(args: argparse.Namespace) -> None:
    """Apply CLI identity overrides before any parent or child workflow runs."""

    global REPO_ROOT, APP_ID, APP_OBJECT_PATH, WINDOW_OBJECT_PATH
    global AUTOMATION_OBJECT_PATH, AUTOMATION_INTERFACE
    global GSETTINGS_SCHEMA, GSETTINGS_SCHEMA_DIR

    REPO_ROOT = args.repo_root.resolve()
    APP_ID = args.app_id
    args.binary = args.binary or REPO_ROOT / "target/debug/lushtext"
    args.app_object_path = args.app_object_path or f"/{APP_ID.replace('.', '/')}"
    args.automation_interface = args.automation_interface or f"{APP_ID}.Automation1"
    args.gsettings_schema = args.gsettings_schema or APP_ID
    args.gsettings_schema_dir = args.gsettings_schema_dir or REPO_ROOT / "data"
    APP_OBJECT_PATH = args.app_object_path
    WINDOW_OBJECT_PATH = f"{APP_OBJECT_PATH.rstrip('/')}/window/1"
    AUTOMATION_OBJECT_PATH = f"{APP_OBJECT_PATH.rstrip('/')}/Automation"
    AUTOMATION_INTERFACE = args.automation_interface
    GSETTINGS_SCHEMA = args.gsettings_schema
    GSETTINGS_SCHEMA_DIR = args.gsettings_schema_dir.resolve()


def validate_args(args: argparse.Namespace) -> None:
    args.file = args.file.resolve()
    args.output = args.output.resolve()
    args.binary = args.binary.resolve()
    args.repo_root = args.repo_root.resolve()
    args.gsettings_schema_dir = args.gsettings_schema_dir.resolve()

    if not args.file.is_file():
        raise RuntimeError(f"File to open does not exist: {args.file}")
    if not args.binary.is_file() or not os.access(args.binary, os.X_OK):
        raise RuntimeError(f"LushText binary is not executable: {args.binary}")
    if not args.gsettings_schema_dir.is_dir():
        raise RuntimeError(f"GSettings schema directory does not exist: {args.gsettings_schema_dir}")
    if not SYSTEM_PYTHON.is_file():
        raise RuntimeError("Missing /usr/bin/python3. Run invowk cmd dev tools inside the Toolbx/container.")
    if args.expected_search_matches is not None and args.search is None:
        raise RuntimeError("--expected-search-matches requires --search.")
    for action_spec in args.window_bool_action:
        action_name, separator, value = action_spec.partition("=")
        if not separator or not action_name:
            raise RuntimeError("--window-bool-action requires ACTION=true|false.")
        parse_bool_parameter(value)


def session_runtime_in_use(runtime_dir: Path) -> bool:
    """Whether any readable process still carries runtime_dir as XDG_RUNTIME_DIR."""
    marker = b"XDG_RUNTIME_DIR=" + os.fsencode(str(runtime_dir))
    for proc in Path("/proc").iterdir():
        if not proc.name.isdigit():
            continue
        try:
            environ = (proc / "environ").read_bytes()
        except OSError:
            continue
        if marker in environ.split(b"\0"):
            return True
    return False


def wait_for_session_release(runtime_dir: Path, timeout: float = 10.0) -> None:
    """Wait until the finished session's services have let go of runtime_dir.

    dbus-run-session returns when its direct child exits, while services its
    private bus activated are still shutting down; xdg-document-portal keeps
    its FUSE mount on doc/ until then, so removing the directory at once fails
    and leaves it behind.
    """
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline and session_runtime_in_use(runtime_dir):
        time.sleep(0.05)


def cleanup_runtime_root(runtime_root: Path, artifact_dir: Path) -> str:
    """Remove the short runtime root after recording what it contained.

    The sockets and mounts in it are dead once the session has exited, so the
    root is removed on failure too; the listing is kept in the artifacts.
    """
    wait_for_session_release(runtime_root / "runtime")
    listing: list[str] = []
    for path in runtime_root.rglob("*"):
        try:
            listing.append(str(path.relative_to(runtime_root)))
        except (ValueError, OSError):
            listing.append(str(path))
    if artifact_dir.is_dir():
        (artifact_dir / "runtime-dir-listing.txt").write_text(
            "\n".join(sorted(listing)) + "\n", encoding="utf-8"
        )
    errors: list[str] = []
    for attempt in range(1, 6):
        try:
            shutil.rmtree(runtime_root)
        except FileNotFoundError:
            return "removed"
        except Exception as exc:
            errors.append(f"attempt {attempt}: {type(exc).__name__}: {exc}")
        if not runtime_root.exists():
            return "removed"
        time.sleep(0.2)

    remaining: list[str] = []
    for path in runtime_root.rglob("*"):
        try:
            remaining.append(str(path.relative_to(runtime_root)))
        except ValueError:
            remaining.append(str(path))
    (artifact_dir / "runtime-dir-cleanup-errors.txt").write_text(
        "\n".join([*errors, "remaining:", *sorted(remaining)]) + "\n",
        encoding="utf-8",
    )
    return "remove_failed"


def child_cli_args(args: argparse.Namespace, mode: str) -> list[str]:
    cli = [
        f"--{mode}",
        "--file",
        str(args.file),
        "--output",
        str(args.output),
        "--binary",
        str(args.binary),
        "--repo-root",
        str(args.repo_root),
        "--app-id",
        args.app_id,
        "--app-object-path",
        args.app_object_path,
        "--automation-interface",
        args.automation_interface,
        "--gsettings-schema",
        args.gsettings_schema,
        "--gsettings-schema-dir",
        str(args.gsettings_schema_dir),
        "--width",
        str(args.width),
        "--height",
        str(args.height),
    ]
    if args.search is not None:
        cli.extend(["--search", args.search])
    if args.expected_search_matches is not None:
        cli.extend(["--expected-search-matches", str(args.expected_search_matches)])
    if args.enable_minimap:
        cli.append("--enable-minimap")
    if args.enable_atspi:
        cli.append("--enable-atspi")
    if args.keep_artifacts:
        cli.append("--keep-artifacts")
    if args.color_scheme != "default":
        cli.extend(["--color-scheme", args.color_scheme])
    if args.high_contrast:
        cli.append("--high-contrast")
    if args.show_status_shapes:
        cli.append("--show-status-shapes")
    if args.reduced_motion:
        cli.append("--reduced-motion")
    if args.text_scale is not None:
        cli.extend(["--text-scale", str(args.text_scale)])
    if args.tab_content_opacity is not None:
        cli.extend(["--tab-content-opacity", str(args.tab_content_opacity)])
    for action in args.app_action:
        cli.extend(["--app-action", action])
    for action in args.window_action:
        cli.extend(["--window-action", action])
    for action in args.window_string_action:
        cli.extend(["--window-string-action", action])
    for action in args.window_bool_action:
        cli.extend(["--window-bool-action", action])
    for predicate in args.wait_predicate:
        cli.extend(["--wait-predicate", predicate])
    for action in args.wait_window_action:
        cli.extend(["--wait-window-action", action])
    for text in args.wait_atspi_text:
        cli.extend(["--wait-atspi-text", text])
    if args.allow_file_open_failure:
        cli.append("--allow-file-open-failure")
    for step in args.step:
        cli.extend(["--step", step])
    if args.capture_artifact_dir is not None:
        cli.extend(["--capture-artifact-dir", str(args.capture_artifact_dir)])
    if args.atspi_tree_output is not None:
        cli.extend(["--atspi-tree-output", str(args.atspi_tree_output)])
    if args.atspi_focus_output is not None:
        cli.extend(["--atspi-focus-output", str(args.atspi_focus_output)])
    return cli


def outer_run(args: argparse.Namespace) -> int:
    validate_args(args)
    for command in ("gdbus", "gsettings", "gst-launch-1.0"):
        require_command(command)
    profile = session_profile(args)
    check_session_tools(profile)

    if args.enable_atspi or args.atspi_tree_output is not None:
        if not ATSPI_REGISTRYD.is_file():
            raise RuntimeError("Missing at-spi2-registryd. Run invowk cmd dev tools inside the Toolbx/container.")
        subprocess.run(
            [str(SYSTEM_PYTHON), "-c", "import gi, pyatspi"],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

    if args.capture_artifact_dir is None:
        artifact_dir = Path(tempfile.mkdtemp(prefix="lushtext-mutter-debug."))
        remove_artifacts_after_run = not args.keep_artifacts
    else:
        artifact_dir = args.capture_artifact_dir.resolve()
        artifact_dir.mkdir(parents=True, exist_ok=True)
        remove_artifacts_after_run = False
    for name in ("data", "config", "cache"):
        (artifact_dir / name).mkdir(exist_ok=True)
    # PipeWire uses Unix sockets, so keep XDG_RUNTIME_DIR short even when
    # callers preserve artifacts under a deeply nested checkout path, and out
    # of a TMPDIR too deep for the session's sockets (an agent stage's).
    runtime_root = Path(tempfile.mkdtemp(prefix="lt-rt-", dir=short_runtime_parent("lt-rt-")))
    runtime_dir = runtime_root / "runtime"
    runtime_dir.mkdir()
    os.chmod(runtime_dir, 0o700)
    (artifact_dir / "runtime-dir.txt").write_text(str(runtime_dir) + "\n", encoding="utf-8")
    (artifact_dir / "runtime-dir-status.txt").write_text(
        f"path={runtime_dir}\nstatus=active\ncleanup=pending\n",
        encoding="utf-8",
    )
    args.output.parent.mkdir(parents=True, exist_ok=True)

    env = os.environ.copy()
    env.update(
        {
            "GSETTINGS_BACKEND": "keyfile",
            "GSETTINGS_SCHEMA_DIR": str(GSETTINGS_SCHEMA_DIR),
            "LUSHTEXT_MUTTER_ARTIFACT_DIR": str(artifact_dir),
            "XDG_CACHE_HOME": str(artifact_dir / "cache"),
            "XDG_CONFIG_HOME": str(artifact_dir / "config"),
            "XDG_DATA_HOME": str(artifact_dir / "data"),
            "XDG_RUNTIME_DIR": str(runtime_dir),
        }
    )

    log_path = artifact_dir / "session.log"
    # The helper starts the session bus, a private system bus, quiet media
    # (PipeWire for mutter's ScreenCast) and, for the accessibility profile,
    # lets the AT-SPI bus start; at teardown it judges what the session
    # touched and keeps its logs and `session-hygiene.txt` in the artifacts.
    command = [
        headless_session(),
        "session",
        "--profile",
        profile,
        "--inherit-runtime-dir",
        "--log-dir",
        str(artifact_dir / "session-hygiene"),
        "--",
        str(SYSTEM_PYTHON),
        str(SCRIPT_PATH),
        *child_cli_args(args, "internal-run"),
    ]
    # The runtime root lives in the system temp dir, outside the artifacts, so
    # it is removed on every exit path; its listing stays in the artifacts.
    try:
        with log_path.open("w", encoding="utf-8") as log:
            result = subprocess.run(command, env=env, stdout=log, stderr=subprocess.STDOUT)
    finally:
        cleanup_status = cleanup_runtime_root(runtime_root, artifact_dir)

    if result.returncode == 0:
        (artifact_dir / "runtime-dir-status.txt").write_text(
            f"path={runtime_dir}\nstatus=success\ncleanup={cleanup_status}\n",
            encoding="utf-8",
        )
        print_interesting_log_lines(log_path)
        if shutil.which("file") is not None:
            subprocess.run(["file", str(args.output)], check=False)
        print(f"Screenshot saved to {args.output}")
        if not remove_artifacts_after_run:
            print(f"Artifacts kept in {artifact_dir}")
        else:
            shutil.rmtree(artifact_dir, ignore_errors=True)
        return 0

    (artifact_dir / "runtime-dir-status.txt").write_text(
        f"path={runtime_dir}\nstatus=failed\ncleanup={cleanup_status}\n",
        encoding="utf-8",
    )
    if result.returncode == SESSION_HYGIENE_EXIT_CODE:
        print(
            "SESSION-HYGIENE: the capture session touched the host; see "
            f"{artifact_dir / 'session-hygiene' / 'session-hygiene.txt'}",
            file=sys.stderr,
        )
    print(f"Headless Mutter capture failed. Artifacts kept in {artifact_dir}", file=sys.stderr)
    print(
        f"Runtime directory listing kept in {artifact_dir / 'runtime-dir-listing.txt'}",
        file=sys.stderr,
    )
    print("Last session log lines:", file=sys.stderr)
    tail_log(log_path, line_count=100, stream=sys.stderr)
    return result.returncode


def print_interesting_log_lines(log_path: Path) -> None:
    interesting = (
        "Launched PID:",
        "AT-SPI",
        "PipeWire node:",
        "Mutter monitor capture complete",
    )
    for line in log_path.read_text(encoding="utf-8", errors="replace").splitlines():
        if any(marker in line for marker in interesting):
            print(line)


def tail_log(log_path: Path, *, line_count: int, stream) -> None:
    lines = log_path.read_text(encoding="utf-8", errors="replace").splitlines()
    for line in lines[-line_count:]:
        print(line, file=stream)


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
        stdout=(artifact_dir / "atspi-enable.log").open("wb"),
        stderr=subprocess.STDOUT,
        check=False,
    )

    registry = start_logged(
        [str(ATSPI_REGISTRYD), "--dbus-name", "org.a11y.atspi.Registry"],
        artifact_dir / "atspi-registry.log",
    )
    wait_for_atspi_registry(atspi_address)
    return atspi_address, registry


def set_gsettings_value(
    artifact_dir: Path,
    schema: str,
    key: str,
    value: str,
    *,
    reason: str,
) -> None:
    """Apply one isolated GSettings value and record it for smoke artifacts."""

    subprocess.run(["gsettings", "set", schema, key, value], check=True)
    with (artifact_dir / "interface-settings.txt").open("a", encoding="utf-8") as handle:
        handle.write(f"{schema} {key}={value} reason={reason}\n")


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
    artifact_dir = Path(os.environ["LUSHTEXT_MUTTER_ARTIFACT_DIR"])
    _ = os.environ["XDG_RUNTIME_DIR"]
    processes: list[subprocess.Popen | None] = []
    atspi_address: str | None = None

    try:
        # The session helper already runs PipeWire and WirePlumber (quiet).
        if args.enable_atspi or args.atspi_tree_output is not None:
            atspi_address, registry = setup_atspi(artifact_dir)
            processes.append(registry)
            os.environ["AT_SPI_BUS_ADDRESS"] = atspi_address

        if args.enable_minimap:
            subprocess.run(
                ["gsettings", "set", GSETTINGS_SCHEMA, "show-minimap", "true"],
                check=True,
            )
        if args.color_scheme != "default":
            set_gsettings_value(
                artifact_dir,
                GSETTINGS_SCHEMA,
                "color-scheme",
                args.color_scheme,
                reason="requested color scheme variant",
            )
        if args.high_contrast:
            set_gsettings_value(
                artifact_dir,
                "org.gnome.desktop.a11y.interface",
                "high-contrast",
                "true",
                reason="visual accessibility high contrast variant",
            )
            set_gsettings_value(
                artifact_dir,
                "org.gnome.desktop.a11y.interface",
                "show-status-shapes",
                "true",
                reason="high contrast should avoid color-only status",
            )
        if args.show_status_shapes:
            set_gsettings_value(
                artifact_dir,
                "org.gnome.desktop.a11y.interface",
                "show-status-shapes",
                "true",
                reason="visual accessibility color-not-only variant",
            )
        if args.reduced_motion:
            set_gsettings_value(
                artifact_dir,
                "org.gnome.desktop.a11y.interface",
                "reduced-motion",
                "reduce",
                reason="visual accessibility reduced motion variant",
            )
            set_gsettings_value(
                artifact_dir,
                "org.gnome.desktop.interface",
                "enable-animations",
                "false",
                reason="reduced motion should avoid animation-dependent behavior",
            )
        if args.text_scale is not None:
            set_gsettings_value(
                artifact_dir,
                "org.gnome.desktop.interface",
                "text-scaling-factor",
                str(args.text_scale),
                reason="visual accessibility large text variant",
            )
        if args.tab_content_opacity is not None:
            set_gsettings_value(
                artifact_dir,
                GSETTINGS_SCHEMA,
                "tab-content-opacity",
                str(args.tab_content_opacity),
                reason="document surface opacity readability variant",
            )

        env = os.environ.copy()
        if atspi_address is None:
            env["NO_AT_BRIDGE"] = "1"
            env.pop("AT_SPI_BUS_ADDRESS", None)

        command = compositor_command(
            args.width,
            args.height,
            [str(SYSTEM_PYTHON), str(SCRIPT_PATH), *child_cli_args(args, "mutter-child")],
        )
        with (artifact_dir / "mutter-child.log").open("w", encoding="utf-8") as log:
            result = subprocess.run(command, env=env, stdout=log, stderr=subprocess.STDOUT)
        print((artifact_dir / "mutter-child.log").read_text(encoding="utf-8", errors="replace"))
        return result.returncode
    finally:
        for process in reversed(processes):
            terminate_process(process)


def bus_call(bus, dest: str, path: str, iface: str, method: str, params=None, reply: str | None = None):
    from gi.repository import Gio, GLib

    return bus.call_sync(
        dest,
        path,
        iface,
        method,
        params,
        GLib.VariantType.new(reply) if reply else None,
        Gio.DBusCallFlags.NONE,
        10000,
        None,
    )


def wait_for_window_actions(bus) -> None:
    deadline = time.monotonic() + 15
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


def wait_for_app_actions(bus) -> None:
    deadline = time.monotonic() + 15
    last_error: Exception | None = None
    while time.monotonic() < deadline:
        try:
            bus_call(
                bus,
                APP_ID,
                APP_OBJECT_PATH,
                "org.gtk.Actions",
                "List",
                reply="(as)",
            )
            return
        except Exception as exc:
            last_error = exc
            time.sleep(0.1)
    raise RuntimeError(f"LushText did not export app actions: {last_error}")


def wait_for_automation_object(bus) -> None:
    deadline = time.monotonic() + 15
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


def automation_call(bus, method: str, params=None, reply: str = "(s)"):
    return bus_call(
        bus,
        APP_ID,
        AUTOMATION_OBJECT_PATH,
        AUTOMATION_INTERFACE,
        method,
        params,
        reply,
    )


def wait_for_ready(bus, artifact_dir: Path, predicate: str, timeout_msec: int) -> None:
    from gi.repository import GLib

    ok, status, detail = automation_call(
        bus,
        "WaitForReady",
        GLib.Variant("(su)", (predicate, timeout_msec)),
        "(bss)",
    ).unpack()
    with (artifact_dir / "automation-waits.txt").open("a", encoding="utf-8") as waits:
        waits.write(f"predicate={predicate} ok={ok} status={status} detail={detail}\n")
    if not ok:
        raise RuntimeError(f"Automation1 WaitForReady({predicate}) failed: {status}: {detail}")


# Keysyms a `rd-key` chord may name. Letters and digits map to themselves.
RD_MODIFIER_KEYSYMS = {
    "shift": 0xFFE1,
    "ctrl": 0xFFE3,
    "control": 0xFFE3,
    "alt": 0xFFE9,
    "super": 0xFFEB,
}
RD_NAMED_KEYSYMS = {
    "escape": 0xFF1B,
    "return": 0xFF0D,
    "tab": 0xFF09,
    "space": 0x0020,
    "menu": 0xFF67,
    "up": 0xFF52,
    "down": 0xFF54,
    "left": 0xFF51,
    "right": 0xFF53,
    "page_up": 0xFF55,
    "page_down": 0xFF56,
    **{f"f{number}": 0xFFBE + number - 1 for number in range(1, 13)},
}
_REMOTE_DESKTOP_SESSION: dict[int, str] = {}


def rd_chord_keysyms(chord: str) -> tuple[list[int], int]:
    """`Ctrl+Alt+I` -> ([Control_L, Alt_L], XK_i)."""
    *modifiers, final = [part for part in chord.split("+") if part]
    held = []
    for modifier in modifiers:
        keysym = RD_MODIFIER_KEYSYMS.get(modifier.lower())
        if keysym is None:
            raise RuntimeError(f"unknown modifier {modifier!r} in rd-key {chord!r}")
        held.append(keysym)
    if len(final) == 1 and final.isalnum():
        return held, ord(final.lower())
    keysym = RD_NAMED_KEYSYMS.get(final.lower())
    if keysym is None:
        raise RuntimeError(f"unknown key {final!r} in rd-key {chord!r}")
    return held, keysym


def remote_desktop_key(bus, artifact_dir: Path, chord: str) -> None:
    """Send a key chord through Mutter's RemoteDesktop virtual keyboard. The
    first use opens the session and clicks the middle of the screen once, so
    the window has keyboard focus (keys are not delivered before a click)."""
    from gi.repository import GLib

    rd_bus = "org.gnome.Mutter.RemoteDesktop"
    session_iface = "org.gnome.Mutter.RemoteDesktop.Session"
    session = _REMOTE_DESKTOP_SESSION.get(id(bus))
    if session is None:
        (session,) = bus_call(
            bus, rd_bus, "/org/gnome/Mutter/RemoteDesktop", rd_bus, "CreateSession", None, "(o)"
        ).unpack()
        bus_call(bus, rd_bus, session, session_iface, "Start")
        time.sleep(1.0)
        # Warm-up: the first notification of a fresh session is dropped.
        bus_call(bus, rd_bus, session, session_iface, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xFFE1, True)))
        bus_call(bus, rd_bus, session, session_iface, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (0xFFE1, False)))
        bus_call(bus, rd_bus, session, session_iface, "NotifyPointerMotionRelative", GLib.Variant("(dd)", (1.0, 1.0)))
        time.sleep(0.5)
        bus_call(bus, rd_bus, session, session_iface, "NotifyPointerMotionRelative", GLib.Variant("(dd)", (-10_000.0, -10_000.0)))
        width = int(os.environ.get("LUSHTEXT_CAPTURE_WIDTH", "1400"))
        height = int(os.environ.get("LUSHTEXT_CAPTURE_HEIGHT", "900"))
        bus_call(bus, rd_bus, session, session_iface, "NotifyPointerMotionRelative", GLib.Variant("(dd)", (width / 2, height / 2)))
        time.sleep(0.2)
        bus_call(bus, rd_bus, session, session_iface, "NotifyPointerButton", GLib.Variant("(ib)", (0x110, True)))
        bus_call(bus, rd_bus, session, session_iface, "NotifyPointerButton", GLib.Variant("(ib)", (0x110, False)))
        time.sleep(0.3)
        _REMOTE_DESKTOP_SESSION[id(bus)] = session
    held, final = rd_chord_keysyms(chord)

    def notify(keysym: int, pressed: bool) -> None:
        bus_call(bus, rd_bus, session, session_iface, "NotifyKeyboardKeysym", GLib.Variant("(ub)", (keysym, pressed)))
        time.sleep(0.03)

    for keysym in held:
        notify(keysym, True)
    notify(final, True)
    notify(final, False)
    for keysym in reversed(held):
        notify(keysym, False)
    with (artifact_dir / "rd-keys.txt").open("a", encoding="utf-8") as keys:
        keys.write(f"chord={chord} keysyms={[hex(k) for k in held]}+{hex(final)}\n")
    print(f"RemoteDesktop key: {chord}", flush=True)


def run_ordered_step(bus, artifact_dir: Path, app_env: dict[str, str], step: str) -> None:
    kind, separator, value = step.partition(":")
    if not separator or not kind or not value:
        raise RuntimeError("--step requires KIND:VALUE.")

    if kind == "app-action":
        activate_app_action(bus, value)
        print(f"Activated app action: {value}", flush=True)
        wait_for_ready(bus, artifact_dir, "idle", 5000)
    elif kind == "window-action":
        activate_window_action(bus, value)
        print(f"Activated window action: {value}", flush=True)
        wait_for_ready(bus, artifact_dir, "idle", 5000)
    elif kind == "window-string-action":
        action_name, action_separator, action_value = value.partition("=")
        if not action_separator or not action_name:
            raise RuntimeError("--step window-string-action requires ACTION=TEXT.")
        activate_window_action(bus, action_name, action_value)
        print(f"Activated window action: {action_name}({action_value!r})", flush=True)
        wait_for_ready(bus, artifact_dir, "idle", 5000)
    elif kind == "window-bool-action":
        action_name, action_separator, action_value = value.partition("=")
        if not action_separator or not action_name:
            raise RuntimeError("--step window-bool-action requires ACTION=true|false.")
        bool_value = parse_bool_parameter(action_value)
        activate_window_action(bus, action_name, bool_parameter=bool_value)
        print(f"Activated window action: {action_name}({bool_value})", flush=True)
        wait_for_ready(bus, artifact_dir, "idle", 5000)
    elif kind == "wait-window-action":
        wait_for_window_action_enabled(bus, artifact_dir, value)
    elif kind == "wait-predicate":
        wait_for_ready(bus, artifact_dir, value, 5000)
    elif kind == "wait-atspi-text":
        wait_for_atspi_text(artifact_dir, app_env, value)
    elif kind == "atspi-set-editor-text":
        set_atspi_editor_text(artifact_dir, app_env, value)
        wait_for_ready(bus, artifact_dir, "accessibility-settled", 5000)
    elif kind == "atspi-click-button":
        click_atspi_button(artifact_dir, app_env, value)
        wait_for_ready(bus, artifact_dir, "accessibility-settled", 5000)
    elif kind == "atspi-focus-accessible":
        run_atspi_accessible_action(artifact_dir, app_env, "focus", value)
        wait_for_ready(bus, artifact_dir, "accessibility-settled", 5000)
    elif kind == "atspi-activate-accessible":
        run_atspi_accessible_action(artifact_dir, app_env, "activate", value)
        wait_for_ready(bus, artifact_dir, "accessibility-settled", 5000)
    elif kind == "atspi-context-click-accessible":
        run_atspi_accessible_action(artifact_dir, app_env, "context-click", value)
        wait_for_ready(bus, artifact_dir, "accessibility-settled", 5000)
    elif kind == "atspi-key":
        run_atspi_key_action(artifact_dir, app_env, value)
        wait_for_ready(bus, artifact_dir, "accessibility-settled", 5000)
    elif kind == "rd-key":
        remote_desktop_key(bus, artifact_dir, value)
        wait_for_ready(bus, artifact_dir, "accessibility-settled", 5000)
    else:
        raise RuntimeError(f"unknown --step kind: {kind}")


def snapshot_json(bus) -> dict:
    return json.loads(automation_call(bus, "GetSnapshot").unpack()[0])


def wait_for_snapshot_predicate(bus, description: str, predicate, timeout_msec: int) -> dict:
    deadline = time.monotonic() + (timeout_msec / 1000)
    last_snapshot: dict | None = None
    while time.monotonic() < deadline:
        last_snapshot = snapshot_json(bus)
        if predicate(last_snapshot):
            return last_snapshot
        time.sleep(0.1)
    raise RuntimeError(
        f"Timed out waiting for Automation1 snapshot predicate {description}: "
        f"{json.dumps(last_snapshot, sort_keys=True)[:1000]}"
    )


def write_automation_snapshot(bus, artifact_dir: Path) -> dict:
    snapshot = snapshot_json(bus)
    (artifact_dir / "automation-snapshot.json").write_text(
        json.dumps(snapshot, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    return snapshot


def parse_bool_parameter(value: str) -> bool:
    normalized = value.strip().lower()
    if normalized in {"1", "true", "yes", "on"}:
        return True
    if normalized in {"0", "false", "no", "off"}:
        return False
    raise RuntimeError(f"Expected boolean parameter, got {value!r}.")


def activate_window_action(
    bus,
    action_name: str,
    string_parameter: str | None = None,
    bool_parameter: bool | None = None,
) -> None:
    from gi.repository import GLib

    parameters = []
    if string_parameter is not None:
        parameters.append(GLib.Variant("s", string_parameter))
    if bool_parameter is not None:
        parameters.append(GLib.Variant("b", bool_parameter))
    bus_call(
        bus,
        APP_ID,
        WINDOW_OBJECT_PATH,
        "org.gtk.Actions",
        "Activate",
        GLib.Variant("(sava{sv})", (action_name, parameters, {})),
    )


def activate_app_action(bus, action_name: str) -> None:
    from gi.repository import GLib

    bus_call(
        bus,
        APP_ID,
        APP_OBJECT_PATH,
        "org.gtk.Actions",
        "Activate",
        GLib.Variant("(sava{sv})", (action_name, [], {})),
    )


def window_action_enabled(bus, action_name: str) -> bool:
    from gi.repository import GLib

    description = bus_call(
        bus,
        APP_ID,
        WINDOW_OBJECT_PATH,
        "org.gtk.Actions",
        "Describe",
        GLib.Variant("(s)", (action_name,)),
    ).unpack()[0]
    enabled, _parameter_type, _state_values = description
    return bool(enabled)


def wait_for_window_action_enabled(bus, artifact_dir: Path, action_name: str) -> None:
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if window_action_enabled(bus, action_name):
            with (artifact_dir / "automation-waits.txt").open("a", encoding="utf-8") as waits:
                waits.write(f"window_action={action_name} enabled=True\n")
            return
        time.sleep(0.1)
    raise RuntimeError(f"Timed out waiting for window action {action_name!r} to become enabled.")


def set_search_text(args: argparse.Namespace, artifact_dir: Path, env: dict[str, str]) -> None:
    result = subprocess.run(
        [
            str(SYSTEM_PYTHON),
            str(SCRIPT_DIR / "atspi-set-text.py"),
            "--application-regex",
            "^lushtext$",
            "--role-regex",
            "^entry$",
            "--text",
            args.search or "",
            "--max-depth",
            ATSPI_MAX_DEPTH,
            "--timeout",
            "10",
        ],
        text=True,
        capture_output=True,
        env=env,
        timeout=15,
    )
    (artifact_dir / "atspi-set-text.stdout").write_text(result.stdout, encoding="utf-8")
    (artifact_dir / "atspi-set-text.stderr").write_text(result.stderr, encoding="utf-8")
    print(f"AT-SPI set-text status: {result.returncode}")
    if result.stdout.strip():
        print(f"AT-SPI set-text stdout: {result.stdout.strip()}")
    if result.stderr.strip():
        print(f"AT-SPI set-text stderr: {result.stderr.strip()}")
    if result.returncode != 0:
        raise RuntimeError("AT-SPI could not set the LushText search entry text.")


def click_atspi_button(artifact_dir: Path, env: dict[str, str], name_regex: str) -> None:
    slug = re.sub(r"[^A-Za-z0-9_.-]+", "-", name_regex).strip("-") or "button"
    result = subprocess.run(
        [
            str(SYSTEM_PYTHON),
            str(SCRIPT_DIR / "atspi-click-button.py"),
            "--application-regex",
            "^lushtext$",
            "--name-regex",
            name_regex,
            "--max-depth",
            ATSPI_MAX_DEPTH,
            "--timeout",
            "10",
        ],
        text=True,
        capture_output=True,
        env=env,
        timeout=15,
    )
    (artifact_dir / f"atspi-click-button-{slug}.stdout").write_text(
        result.stdout,
        encoding="utf-8",
    )
    (artifact_dir / f"atspi-click-button-{slug}.stderr").write_text(
        result.stderr,
        encoding="utf-8",
    )
    print(f"AT-SPI click-button status: {result.returncode} name_regex={name_regex!r}")
    if result.stdout.strip():
        print(f"AT-SPI click-button stdout: {result.stdout.strip()}")
    if result.stderr.strip():
        print(f"AT-SPI click-button stderr: {result.stderr.strip()}")
    if result.returncode != 0:
        raise RuntimeError(f"AT-SPI could not click button matching {name_regex!r}.")


def split_accessible_descriptor(descriptor: str) -> tuple[str, str]:
    role_regex, separator, name_regex = descriptor.partition("|")
    if not separator:
        return ".*", descriptor
    if not role_regex or not name_regex:
        raise RuntimeError(
            "AT-SPI accessible descriptor must be ROLE_REGEX|NAME_REGEX when a role is provided."
        )
    return role_regex, name_regex


def run_atspi_accessible_action(
    artifact_dir: Path,
    env: dict[str, str],
    command: str,
    descriptor: str,
) -> None:
    role_regex, name_regex = split_accessible_descriptor(descriptor)
    slug = re.sub(r"[^A-Za-z0-9_.-]+", "-", f"{command}-{role_regex}-{name_regex}").strip("-")
    result = subprocess.run(
        [
            str(SYSTEM_PYTHON),
            str(SCRIPT_DIR / "atspi-accessible-action.py"),
            "--application-regex",
            "^lushtext$",
            "--command",
            command,
            "--role-regex",
            role_regex,
            "--name-regex",
            name_regex,
            "--max-depth",
            ATSPI_MAX_DEPTH,
            "--timeout",
            "10",
        ],
        text=True,
        capture_output=True,
        env=env,
        timeout=15,
    )
    (artifact_dir / f"atspi-accessible-action-{slug}.stdout").write_text(
        result.stdout,
        encoding="utf-8",
    )
    (artifact_dir / f"atspi-accessible-action-{slug}.stderr").write_text(
        result.stderr,
        encoding="utf-8",
    )
    print(f"AT-SPI accessible {command} status: {result.returncode} descriptor={descriptor!r}")
    if result.stdout.strip():
        print(f"AT-SPI accessible {command} stdout: {result.stdout.strip()}")
    if result.stderr.strip():
        print(f"AT-SPI accessible {command} stderr: {result.stderr.strip()}")
    if result.returncode != 0:
        raise RuntimeError(f"AT-SPI could not {command} accessible matching {descriptor!r}.")


def run_atspi_key_action(artifact_dir: Path, env: dict[str, str], key: str) -> None:
    slug = re.sub(r"[^A-Za-z0-9_.-]+", "-", key).strip("-") or "key"
    result = subprocess.run(
        [
            str(SYSTEM_PYTHON),
            str(SCRIPT_DIR / "atspi-accessible-action.py"),
            "--application-regex",
            "^lushtext$",
            "--command",
            "key",
            "--key",
            key,
            "--max-depth",
            ATSPI_MAX_DEPTH,
            "--timeout",
            "10",
        ],
        text=True,
        capture_output=True,
        env=env,
        timeout=15,
    )
    (artifact_dir / f"atspi-key-{slug}.stdout").write_text(result.stdout, encoding="utf-8")
    (artifact_dir / f"atspi-key-{slug}.stderr").write_text(result.stderr, encoding="utf-8")
    print(f"AT-SPI key status: {result.returncode} key={key!r}")
    if result.stdout.strip():
        print(f"AT-SPI key stdout: {result.stdout.strip()}")
    if result.stderr.strip():
        print(f"AT-SPI key stderr: {result.stderr.strip()}")
    if result.returncode != 0:
        raise RuntimeError(f"AT-SPI could not send key {key!r}.")


def set_atspi_editor_text(artifact_dir: Path, env: dict[str, str], text: str) -> None:
    slug = "editor-text"
    result = subprocess.run(
        [
            str(SYSTEM_PYTHON),
            str(SCRIPT_DIR / "atspi-set-text.py"),
            "--application-regex",
            "^lushtext$",
            "--name-regex",
            "^Editor for ",
            "--role-regex",
            "^text$",
            "--text",
            text,
            "--max-depth",
            ATSPI_MAX_DEPTH,
            "--timeout",
            "10",
        ],
        text=True,
        capture_output=True,
        env=env,
        timeout=15,
    )
    (artifact_dir / f"atspi-set-text-{slug}.stdout").write_text(
        result.stdout,
        encoding="utf-8",
    )
    (artifact_dir / f"atspi-set-text-{slug}.stderr").write_text(
        result.stderr,
        encoding="utf-8",
    )
    print(f"AT-SPI set-editor-text status: {result.returncode}")
    if result.stdout.strip():
        print(f"AT-SPI set-editor-text stdout: {result.stdout.strip()}")
    if result.stderr.strip():
        print(f"AT-SPI set-editor-text stderr: {result.stderr.strip()}")
    if result.returncode != 0:
        raise RuntimeError("AT-SPI could not set the active editor text.")


def dump_atspi_tree(args: argparse.Namespace, artifact_dir: Path, env: dict[str, str]) -> None:
    if args.atspi_tree_output is None:
        return

    focus_output = args.atspi_focus_output or (artifact_dir / "atspi-focus.txt")
    args.atspi_tree_output.parent.mkdir(parents=True, exist_ok=True)
    focus_output.parent.mkdir(parents=True, exist_ok=True)
    result = subprocess.run(
        [
            str(SYSTEM_PYTHON),
            str(SCRIPT_DIR / "atspi-dump-tree.py"),
            "--application-regex",
            "^lushtext$",
            "--output",
            str(args.atspi_tree_output),
            "--focus-output",
            str(focus_output),
            "--timeout",
            "10",
        ],
        text=True,
        capture_output=True,
        env=env,
        timeout=ATSPI_TREE_DUMP_SECONDS,
    )
    (artifact_dir / "atspi-dump-tree.stdout").write_text(result.stdout, encoding="utf-8")
    (artifact_dir / "atspi-dump-tree.stderr").write_text(result.stderr, encoding="utf-8")
    print(f"AT-SPI dump-tree status: {result.returncode}")
    if result.stdout.strip():
        print(f"AT-SPI dump-tree stdout: {result.stdout.strip()}")
    if result.stderr.strip():
        print(f"AT-SPI dump-tree stderr: {result.stderr.strip()}")
    if result.returncode != 0:
        raise RuntimeError("AT-SPI tree dump failed.")


def wait_for_atspi_text(artifact_dir: Path, env: dict[str, str], expected_text: str) -> None:
    output = artifact_dir / "wait-atspi-tree.txt"
    focus_output = artifact_dir / "wait-atspi-focus.txt"
    stdout_path = artifact_dir / "wait-atspi-tree.stdout"
    stderr_path = artifact_dir / "wait-atspi-tree.stderr"
    deadline = time.monotonic() + ATSPI_TEXT_WAIT_SECONDS
    last_text = ""
    probe_ms: list[int] = []
    while (remaining := deadline - time.monotonic()) > 0:
        command = [
            str(SYSTEM_PYTHON),
            str(SCRIPT_DIR / "atspi-dump-tree.py"),
            "--application-regex",
            "^lushtext$",
            "--output",
            str(output),
            "--focus-output",
            str(focus_output),
            "--timeout",
            str(min(ATSPI_TREE_PROBE_TIMEOUT_SECONDS, remaining)),
            "--stop-at-text",
            expected_text,
        ]
        output.unlink(missing_ok=True)
        probe_start = time.monotonic()
        try:
            result = subprocess.run(
                command,
                text=True,
                capture_output=True,
                env=env,
                timeout=remaining,
            )
        except subprocess.TimeoutExpired:
            probe_ms.append(round((time.monotonic() - probe_start) * 1000))
            last_text = (
                "AT-SPI tree probe was still walking the tree when the "
                f"{ATSPI_TEXT_WAIT_SECONDS} s readiness deadline expired"
            )
            stdout_path.write_text("", encoding="utf-8")
            stderr_path.write_text(f"{last_text}\n", encoding="utf-8")
            break
        probe_ms.append(round((time.monotonic() - probe_start) * 1000))
        stdout_path.write_text(result.stdout, encoding="utf-8")
        stderr_path.write_text(result.stderr, encoding="utf-8")
        if output.exists():
            last_text = output.read_text(encoding="utf-8", errors="replace")
            if expected_text in last_text:
                with (artifact_dir / "automation-waits.txt").open("a", encoding="utf-8") as waits:
                    waits.write(
                        f"atspi_text={expected_text!r} present=True "
                        f"probes={len(probe_ms)} probe_ms={probe_ms}\n"
                    )
                return
        time.sleep(min(ATSPI_TREE_RETRY_INTERVAL_SECONDS, max(0.0, deadline - time.monotonic())))
    raise RuntimeError(
        f"Timed out waiting for AT-SPI text {expected_text!r} "
        f"(probes={len(probe_ms)} probe_ms={probe_ms}): {last_text[:1000]}"
    )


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
            GLib.Variant(
                "(sa{sv})",
                ("Meta-0", {"is-recording": GLib.Variant("b", True)}),
            ),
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

        print(f"PipeWire node: {node_id['value']}")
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
        print("Mutter monitor capture complete")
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


def mutter_child(args: argparse.Namespace) -> int:
    import gi

    gi.require_version("Gio", "2.0")
    from gi.repository import Gio

    artifact_dir = Path(os.environ["LUSHTEXT_MUTTER_ARTIFACT_DIR"])
    app_env = os.environ.copy()
    if app_env.get("NO_AT_BRIDGE") == "1":
        app_env.pop("AT_SPI_BUS_ADDRESS", None)
    app_env.update(
        {
            "GDK_BACKEND": "wayland",
            "GSETTINGS_BACKEND": "keyfile",
            "GSETTINGS_SCHEMA_DIR": str(GSETTINGS_SCHEMA_DIR),
            "GSK_RENDERER": app_env.get("GSK_RENDERER", "cairo"),
            "GTK_USE_PORTAL": "0",
        }
    )

    app = subprocess.Popen(
        [str(args.binary), str(args.file)],
        stdout=(artifact_dir / "lushtext.stdout").open("wb"),
        stderr=(artifact_dir / "lushtext.stderr").open("wb"),
        env=app_env,
    )
    (artifact_dir / "app.pid").write_text(str(app.pid), encoding="utf-8")
    print(f"Launched PID: {app.pid}", flush=True)

    try:
        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        wait_for_app_actions(bus)
        wait_for_window_actions(bus)
        wait_for_automation_object(bus)
        try:
            wait_for_ready(bus, artifact_dir, "file-open-complete", 5000)
        except RuntimeError as exc:
            if not args.allow_file_open_failure:
                raise
            print(
                "Accepted file-open-complete workflow failure for negative load scenario: "
                f"{exc}",
                flush=True,
            )
        if args.search is not None:
            activate_window_action(bus, "set-search-query", args.search)
            print(f"Activated window action: set-search-query({args.search!r})", flush=True)
            wait_for_ready(bus, artifact_dir, "search-complete", 5000)
            if args.expected_search_matches is not None:
                wait_for_snapshot_predicate(
                    bus,
                    f"editor search query {args.search!r} with {args.expected_search_matches} matches",
                    lambda snapshot: snapshot["window"] is not None
                    and snapshot["window"]["search"]["editor_search_visible"]
                    and snapshot["window"]["search"]["editor_query"] == args.search
                    and snapshot["window"]["search"]["editor_match_count"]
                    == args.expected_search_matches,
                    5000,
                )
        for action_name in args.app_action:
            activate_app_action(bus, action_name)
            print(f"Activated app action: {action_name}", flush=True)
            wait_for_ready(bus, artifact_dir, "idle", 5000)
        for action_name in args.window_action:
            activate_window_action(bus, action_name)
            print(f"Activated window action: {action_name}", flush=True)
            wait_for_ready(bus, artifact_dir, "idle", 5000)
        for action_name in args.wait_window_action:
            wait_for_window_action_enabled(bus, artifact_dir, action_name)
        for action_spec in args.window_string_action:
            action_name, separator, value = action_spec.partition("=")
            if not separator or not action_name:
                raise RuntimeError("--window-string-action requires ACTION=TEXT.")
            activate_window_action(bus, action_name, value)
            print(f"Activated window action: {action_name}({value!r})", flush=True)
            wait_for_ready(bus, artifact_dir, "idle", 5000)
        for action_spec in args.window_bool_action:
            action_name, separator, value = action_spec.partition("=")
            if not separator or not action_name:
                raise RuntimeError("--window-bool-action requires ACTION=true|false.")
            bool_value = parse_bool_parameter(value)
            activate_window_action(bus, action_name, bool_parameter=bool_value)
            print(f"Activated window action: {action_name}({bool_value})", flush=True)
            wait_for_ready(bus, artifact_dir, "idle", 5000)
        for step in args.step:
            run_ordered_step(bus, artifact_dir, app_env, step)
        for predicate in args.wait_predicate:
            wait_for_ready(bus, artifact_dir, predicate, 5000)
        wait_for_ready(bus, artifact_dir, "idle", 5000)
        for expected_text in args.wait_atspi_text:
            wait_for_atspi_text(artifact_dir, app_env, expected_text)
        write_automation_snapshot(bus, artifact_dir)
        dump_atspi_tree(args, artifact_dir, app_env)
        capture_monitor(bus, args.output)
        return 0
    finally:
        terminate_process(app)


def main() -> int:
    args = parse_args()
    # The screen size `rd-key` clicks the middle of.
    os.environ["LUSHTEXT_CAPTURE_WIDTH"] = str(args.width)
    os.environ["LUSHTEXT_CAPTURE_HEIGHT"] = str(args.height)
    configure_runtime(args)
    try:
        if args.internal_run:
            return internal_run(args)
        if args.mutter_child:
            return mutter_child(args)
        return outer_run(args)
    except subprocess.CalledProcessError as exc:
        print(f"Command failed: {exc}", file=sys.stderr)
        return exc.returncode or 1
    except Exception as exc:
        print(str(exc), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
