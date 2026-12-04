#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later

"""Live typing smoke for active-line editor glyph clipping."""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass
from datetime import datetime, timezone
from pathlib import Path


REPO_ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(REPO_ROOT / "scripts"))
from smoke_runtime_dir import runtime_base  # noqa: E402
from smoke_session import HEADLESS_SESSION, check_tools  # noqa: E402

# An X11 (Xvfb) lane with no screenshots through PipeWire: no media, no
# AT-SPI; the session helper gives it the private buses and the guard.
SESSION_PROFILE = "plain"
APP_ID = "dev.cominotti.lushtext"
REQUIRED_COMMANDS = (
    "gsettings",
    "magick",
    "xdotool",
    "xvfb-run",
    "xwd",
)
# Calibrated geometry for the bracket-clipping repro. The fixed 1200x760 window
# and crop keep the first active editor line stable under Xvfb/cairo; the dark
# threshold and horizontal-run floor distinguish Adwaita Mono bracket caps from
# background and caret noise without requiring exact glyph matching.
WINDOW_SIZE = "1200x760"
EDITOR_FOCUS_CLICKS = ((395, 116), (395, 150))
# Shift past the 360 px workspace sidebar (0.3 * 1200) so only active editor text sits inside.
WINDOW_CROP = (375, 86, 280, 72)
DARK_PIXEL_THRESHOLD = 150
INK_PIXEL_THRESHOLD = 215
MIN_TOP_HORIZONTAL_RUN = 4
MIN_TOP_CAP_HORIZONTAL_RUN = 3
GPU_ZOOM_LEVELS = (80, 100, 110, 120, 150)
# The threshold image is diagnostic only; pass/fail uses raw grayscale pixels.
ARTIFACT_THRESHOLD_PERCENT = "58%"
# Treat the top 45% of detected glyph ink as the bracket cap band. This catches
# missing upper strokes while tolerating font anti-aliasing and cursor position.
TOP_INK_BAND_RATIO = 0.45
# Bound the outer Xvfb/D-Bus wrapper too, because inner subprocess timeouts do
# not fire if session startup itself wedges before the Python child runs.
OUTER_TIMEOUT_SECONDS = 150


@dataclass
class CropAnalysis:
    """Pixel evidence for one active-line screenshot crop, mirrored into summary.json."""

    path: str
    crop_path: str
    threshold_path: str
    dark_pixels: int
    bbox: list[int] | None
    glyph_bbox: list[int] | None
    max_horizontal_run: int
    top_half_horizontal_run: int
    top_cap_horizontal_run: int
    bottom_cap_horizontal_run: int
    top_cap_ink_run: int
    passed: bool


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifact-dir", type=Path, default=Path("build/smoke/editor-glyph-live"))
    parser.add_argument("--binary", type=Path, default=REPO_ROOT / "target/debug/lushtext")
    parser.add_argument("--internal-run", action="store_true", help=argparse.SUPPRESS)
    return parser.parse_args()


def now_iso() -> str:
    return datetime.now(timezone.utc).isoformat().replace("+00:00", "Z")


def run(
    command: list[str],
    *,
    env: dict[str, str] | None = None,
    cwd: Path = REPO_ROOT,
    timeout: float = 10.0,
    check: bool = True,
) -> subprocess.CompletedProcess[str]:
    result = subprocess.run(
        command,
        cwd=cwd,
        env=env,
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
        check=False,
    )
    if check and result.returncode != 0:
        quoted = " ".join(command)
        raise RuntimeError(
            f"`{quoted}` failed with status {result.returncode}\n"
            f"stdout:\n{result.stdout}\nstderr:\n{result.stderr}"
        )
    return result


def require_tooling(binary: Path) -> list[str]:
    missing = [
        f"missing required command: {command}"
        for command in REQUIRED_COMMANDS
        if shutil.which(command) is None
    ]
    session_unavailable = check_tools(SESSION_PROFILE)
    if session_unavailable is not None:
        missing.append(session_unavailable)
    if not binary.is_file() or not os.access(binary, os.X_OK):
        missing.append(f"LushText debug binary is missing or not executable: {binary}")
    return missing


def reset_artifact_dir(artifact_dir: Path) -> None:
    """Replace the artifact directory after rejecting dangerous broad paths."""

    resolved = artifact_dir.resolve()
    forbidden = {Path("/"), Path.home().resolve(), REPO_ROOT.resolve(), REPO_ROOT.parent.resolve()}
    if resolved in forbidden:
        raise RuntimeError(f"refusing to reset unsafe artifact dir: {resolved}")
    if artifact_dir.exists():
        shutil.rmtree(artifact_dir)
    artifact_dir.mkdir(parents=True, exist_ok=True)


def outer_run(args: argparse.Namespace) -> int:
    binary = args.binary.resolve()
    missing_capabilities = require_tooling(binary)
    reset_artifact_dir(args.artifact_dir)
    if missing_capabilities:
        skip_reason = "; ".join(missing_capabilities)
        (args.artifact_dir / "summary.json").write_text(
            json.dumps(
                {
                    "schema_version": 1,
                    "status": "unsupported-host",
                    "skip_reason": skip_reason,
                    "missing_capabilities": missing_capabilities,
                    "lane": "editor-glyph-live-smoke",
                    "created_at": now_iso(),
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        print(f"SKIP: editor glyph live smoke unsupported: {skip_reason}")
        return 0

    command = [
        "xvfb-run",
        "-a",
        "-s",
        f"-screen 0 {WINDOW_SIZE}x24 -nolisten tcp",
        str(HEADLESS_SESSION),
        "session",
        "--profile",
        SESSION_PROFILE,
        "--",
        sys.executable,
        str(Path(__file__).resolve()),
        "--internal-run",
        "--artifact-dir",
        str(args.artifact_dir.resolve()),
        "--binary",
        str(binary),
    ]
    process = subprocess.Popen(command, cwd=REPO_ROOT, text=True, start_new_session=True)
    try:
        return process.wait(timeout=OUTER_TIMEOUT_SECONDS)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGTERM)
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait(timeout=5)
        (args.artifact_dir / "summary.json").write_text(
            json.dumps(
                {
                    "status": "error",
                    "schema_version": 1,
                    "failure_reason": f"outer smoke wrapper timed out after {OUTER_TIMEOUT_SECONDS}s",
                    "lane": "editor-glyph-live-smoke",
                    "created_at": now_iso(),
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        print(
            f"editor glyph live smoke timed out after {OUTER_TIMEOUT_SECONDS}s",
            file=sys.stderr,
        )
        return 1


def smoke_env(runtime_root: Path, gsk_renderer: str = "cairo", *, debug_renderer: bool = False) -> dict[str, str]:
    """Build an isolated GTK runtime so the smoke never reads the user's state."""

    env = os.environ.copy()
    # X11/Xvfb gives deterministic window capture with xwd; keyfile GSettings
    # points the app at temporary XDG directories instead of the user's real
    # preferences and session data.
    env.update(
        {
            "GDK_BACKEND": "x11",
            "GSK_RENDERER": gsk_renderer,
            "GSETTINGS_BACKEND": "keyfile",
            "GSETTINGS_SCHEMA_DIR": str(REPO_ROOT / "data"),
            "HOME": str(runtime_root / "home"),
            "NO_AT_BRIDGE": "1",
            "XDG_CACHE_HOME": str(runtime_root / "cache"),
            "XDG_CONFIG_HOME": str(runtime_root / "config"),
            "XDG_DATA_HOME": str(runtime_root / "data"),
            "XDG_STATE_HOME": str(runtime_root / "state"),
        }
    )
    if debug_renderer:
        env["GSK_DEBUG"] = "renderer"
    for key in ("cache", "config", "data", "home", "state"):
        (runtime_root / key).mkdir(parents=True, exist_ok=True)
    return env


def set_gsettings(env: dict[str, str], *, zoom_level: int = 100) -> None:
    def configured(key: str, default: str) -> str:
        env_key = f"LUSHTEXT_EDITOR_GLYPH_{key.upper().replace('-', '_')}"
        return os.environ.get(env_key, default)

    # String values include GVariant CLI quotes because this map is passed
    # directly to `gsettings set`.
    settings = {
        "bookmark-gutter-visible": "false",
        "color-scheme": configured("color-scheme", "'force-light'"),
        "custom-font": configured("custom-font", "'Adwaita Mono 11'"),
        "highlight-current-line": "true" if zoom_level == 100 else "false",
        "properties-sidebar-visible": "false",
        "show-line-numbers": "false",
        "show-minimap": "false",
        "style-scheme": configured("style-scheme", "'Adwaita'"),
        "tab-content-opacity": configured("tab-content-opacity", "1.0"),
        "use-system-font": configured("use-system-font", "false"),
        "window-height": "760",
        "window-maximized": "false",
        "window-width": "1200",
        "word-wrap": "false",
        "workspace-sidebar-visible": "true",
        "workspace-sidebar-width-fraction": "0.3",
        "zoom-level": str(zoom_level),
    }
    for key, value in settings.items():
        run(["gsettings", "set", APP_ID, key, value], env=env)


def wait_for_window(app: subprocess.Popen[str], env: dict[str, str]) -> str:
    deadline = time.monotonic() + 10
    last_error = ""
    while time.monotonic() < deadline:
        for command in (
            ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid)],
            ["xdotool", "search", "--onlyvisible", "--name", "LushText"],
        ):
            result = run(command, env=env, timeout=2.0, check=False)
            if result.returncode == 0:
                window_ids = [line.strip() for line in result.stdout.splitlines() if line.strip()]
                if window_ids:
                    return window_ids[-1]
            last_error = result.stderr.strip()
        if app.poll() is not None:
            raise RuntimeError(f"LushText exited before a window appeared: {app.returncode}")
        time.sleep(0.1)
    raise RuntimeError(f"timed out waiting for LushText window: {last_error}")


def capture_window(window_id: str, output_png: Path, env: dict[str, str]) -> None:
    xwd_path = output_png.with_suffix(".xwd")
    run(["xwd", "-silent", "-id", window_id, "-out", str(xwd_path)], env=env)
    run(["magick", str(xwd_path), str(output_png)], env=env)
    xwd_path.unlink(missing_ok=True)


def grayscale_crop_bytes(png_path: Path, crop: tuple[int, int, int, int], env: dict[str, str]) -> bytes:
    x, y, width, height = crop
    result = subprocess.run(
        [
            "magick",
            str(png_path),
            "-crop",
            f"{width}x{height}+{x}+{y}",
            "+repage",
            "-colorspace",
            "Gray",
            "-depth",
            "8",
            "gray:-",
        ],
        env=env,
        cwd=REPO_ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=10.0,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"failed to read grayscale crop for {png_path}: {result.stderr.decode('utf-8', 'replace')}"
        )
    expected = width * height
    if len(result.stdout) != expected:
        raise RuntimeError(
            f"unexpected grayscale crop length for {png_path}: {len(result.stdout)} != {expected}"
        )
    return result.stdout


def row_max_run(raw: bytes, width: int, row: int, threshold: int = DARK_PIXEL_THRESHOLD) -> int:
    best = 0
    current = 0
    offset = row * width
    for column in range(width):
        if raw[offset + column] < threshold:
            current += 1
            best = max(best, current)
        else:
            current = 0
    return best


def analyze_capture(
    png_path: Path,
    name: str,
    artifact_dir: Path,
    env: dict[str, str],
) -> CropAnalysis:
    """Write crop artifacts and decide whether upper bracket ink is present."""

    x, y, width, height = WINDOW_CROP
    crop_path = artifact_dir / f"{name}-active-line-crop.png"
    threshold_path = artifact_dir / f"{name}-active-line-threshold.png"
    run(["magick", str(png_path), "-crop", f"{width}x{height}+{x}+{y}", "+repage", str(crop_path)], env=env)
    run(
        [
            "magick",
            str(crop_path),
            "-colorspace",
            "Gray",
            "-threshold",
            ARTIFACT_THRESHOLD_PERCENT,
            str(threshold_path),
        ],
        env=env,
    )

    raw = grayscale_crop_bytes(png_path, WINDOW_CROP, env)
    dark_points = [
        (column, row)
        for row in range(height)
        for column in range(width)
        if raw[row * width + column] < DARK_PIXEL_THRESHOLD
    ]
    if not dark_points:
        return CropAnalysis(
            path=str(png_path),
            crop_path=str(crop_path),
            threshold_path=str(threshold_path),
            dark_pixels=0,
            bbox=None,
            glyph_bbox=None,
            max_horizontal_run=0,
            top_half_horizontal_run=0,
            top_cap_horizontal_run=0,
            bottom_cap_horizontal_run=0,
            top_cap_ink_run=0,
            passed=False,
        )

    min_x = min(point[0] for point in dark_points)
    max_x = max(point[0] for point in dark_points)
    min_y = min(point[1] for point in dark_points)
    max_y = max(point[1] for point in dark_points)
    row_dark_counts = [
        sum(1 for column in range(width) if raw[row * width + column] < DARK_PIXEL_THRESHOLD)
        for row in range(height)
    ]
    # Ignore 1-2 px vertical caret overhang above/below the 8-glyph text row.
    glyph_rows = [row for row in range(min_y, max_y + 1) if row_dark_counts[row] >= 4]
    glyph_min_y = glyph_rows[0] if glyph_rows else min_y
    glyph_max_y = glyph_rows[-1] if glyph_rows else max_y
    top_limit = min(
        glyph_max_y,
        glyph_min_y + max(1, int((glyph_max_y - glyph_min_y + 1) * TOP_INK_BAND_RATIO)),
    )
    top_cap_end = min(glyph_max_y, glyph_min_y + 1)
    bottom_cap_start = max(glyph_min_y, glyph_max_y - 1)
    row_runs = [row_max_run(raw, width, row) for row in range(height)]
    ink_row_runs = [row_max_run(raw, width, row, INK_PIXEL_THRESHOLD) for row in range(height)]
    max_horizontal_run = max(row_runs)
    top_half_horizontal_run = max(row_runs[glyph_min_y : top_limit + 1])
    top_cap_horizontal_run = max(row_runs[glyph_min_y : top_cap_end + 1])
    bottom_cap_horizontal_run = max(row_runs[bottom_cap_start : glyph_max_y + 1])
    top_cap_ink_run = max(ink_row_runs[glyph_min_y : top_cap_end + 1])
    passed = (
        top_half_horizontal_run >= MIN_TOP_CAP_HORIZONTAL_RUN
        and top_cap_horizontal_run >= MIN_TOP_CAP_HORIZONTAL_RUN
        and top_cap_horizontal_run >= bottom_cap_horizontal_run - 1
    )
    return CropAnalysis(
        path=str(png_path),
        crop_path=str(crop_path),
        threshold_path=str(threshold_path),
        dark_pixels=len(dark_points),
        bbox=[min_x, min_y, max_x, max_y],
        glyph_bbox=[min_x, glyph_min_y, max_x, glyph_max_y],
        max_horizontal_run=max_horizontal_run,
        top_half_horizontal_run=top_half_horizontal_run,
        top_cap_horizontal_run=top_cap_horizontal_run,
        bottom_cap_horizontal_run=bottom_cap_horizontal_run,
        top_cap_ink_run=top_cap_ink_run,
        passed=passed,
    )


def gpu_matches_cairo_reference(gpu_crop: dict[str, object], cairo_crop: dict[str, object]) -> bool:
    """Verify GPU glyph crop preserves top rows and stroke ink relative to Cairo."""
    g_box = gpu_crop.get("glyph_bbox")
    c_box = cairo_crop.get("glyph_bbox")
    if not isinstance(g_box, list) or not isinstance(c_box, list) or len(g_box) != 4 or len(c_box) != 4:
        return False
    if g_box[1] > c_box[1] + 1:
        return False
    if (g_box[3] - g_box[1]) < (c_box[3] - c_box[1]) - 1:
        return False
    if int(gpu_crop["top_cap_ink_run"]) < int(cairo_crop["top_cap_ink_run"]) - 1:
        return False
    if int(gpu_crop["top_cap_horizontal_run"]) < int(cairo_crop["top_cap_horizontal_run"]) - 1:
        return False
    if int(cairo_crop["top_cap_horizontal_run"]) >= MIN_TOP_CAP_HORIZONTAL_RUN:
        return int(gpu_crop["top_cap_horizontal_run"]) >= MIN_TOP_CAP_HORIZONTAL_RUN
    return True


def terminate(process: subprocess.Popen[str]) -> None:
    if process.poll() is not None:
        return
    process.send_signal(signal.SIGTERM)
    try:
        process.wait(timeout=5)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=5)


def detect_active_gsk_renderer(log_text: str) -> str | None:
    """Extract the active GskRenderer name emitted by GSK_DEBUG=renderer."""
    matches = re.findall(r"Using renderer '([^']+)'", log_text)
    if matches:
        return matches[-1]
    lower = log_text.lower()
    if "using vulkan" in lower:
        return "GskVulkanRenderer"
    if "using ngl" in lower:
        return "GskNglRenderer"
    if "using gl" in lower:
        return "GskGLRenderer"
    if "cairo" in lower:
        return "GskCairoRenderer"
    return None


def run_glyph_pass(
    args: argparse.Namespace,
    *,
    tag: str,
    prefix: str,
    gsk_renderer: str,
    zoom_level: int,
    typed_text: str,
    require_gpu_renderer: bool,
) -> dict[str, object]:
    """Run one isolated typing pass and verify upper glyph ink is intact."""
    runtime_root = Path(
        tempfile.mkdtemp(
            prefix=f"lushtext-editor-glyph-{tag}.",
            dir=runtime_base(f"lushtext-editor-glyph-{tag}."),
        )
    )
    env = smoke_env(runtime_root, gsk_renderer, debug_renderer=require_gpu_renderer)
    fixture = runtime_root / f"glyph-live-smoke-{tag}.txt"
    fixture.write_text("", encoding="utf-8")
    log_path = args.artifact_dir / (
        "lushtext.log" if tag == "cairo-100" else f"lushtext-{tag}.log"
    )
    app_log = log_path.open("w", encoding="utf-8")
    app: subprocess.Popen[str] | None = None
    try:
        set_gsettings(env, zoom_level=zoom_level)
        app = subprocess.Popen(
            [str(args.binary), str(fixture)],
            cwd=REPO_ROOT,
            env=env,
            text=True,
            stdout=app_log,
            stderr=subprocess.STDOUT,
        )
        window_id = wait_for_window(app, env)
        # Allow staged window composition to realize before focusing and typing.
        time.sleep(0.5)
        run(["xdotool", "windowactivate", "--sync", window_id], env=env, check=False)
        run(["xdotool", "windowfocus", "--sync", window_id], env=env)
        for click_x, click_y in EDITOR_FOCUS_CLICKS:
            run(
                [
                    "xdotool",
                    "mousemove",
                    "--window",
                    window_id,
                    str(click_x),
                    str(click_y),
                    "click",
                    "1",
                ],
                env=env,
            )
        run(["xdotool", "type", "--clearmodifiers", "--delay", "35", typed_text], env=env)
        time.sleep(0.25)
        before_png = args.artifact_dir / f"{prefix}before-enter.png"
        capture_window(window_id, before_png, env)
        run(["xdotool", "key", "Return"], env=env)
        time.sleep(0.25)
        after_png = args.artifact_dir / f"{prefix}after-enter.png"
        capture_window(window_id, after_png, env)

        before = analyze_capture(before_png, f"{prefix}before-enter", args.artifact_dir, env)
        after = analyze_capture(after_png, f"{prefix}after-enter", args.artifact_dir, env)
        terminate(app)
        app = None
        app_log.close()
        log_text = log_path.read_text(encoding="utf-8", errors="replace")
        active_renderer = detect_active_gsk_renderer(log_text)
        gpu_verified = (not require_gpu_renderer) or (
            active_renderer in ("GskVulkanRenderer", "GskNglRenderer", "GskGLRenderer")
        )
        passed = before.passed and after.passed and gpu_verified
        return {
            "tag": tag,
            "requested_renderer": gsk_renderer,
            "active_renderer": active_renderer,
            "zoom_level": zoom_level,
            "typed_text": typed_text,
            "window_id": window_id,
            "before_enter": asdict(before),
            "after_enter": asdict(after),
            "gpu_verified": gpu_verified,
            "passed": passed,
        }
    finally:
        if app is not None:
            terminate(app)
        if not app_log.closed:
            app_log.close()
        shutil.rmtree(runtime_root, ignore_errors=True)


def inner_run(args: argparse.Namespace) -> int:
    """Run the isolated Cairo 100% and GPU 110% typing passes."""

    args.artifact_dir.mkdir(parents=True, exist_ok=True)
    summary: dict[str, object] = {
        "schema_version": 1,
        "created_at": now_iso(),
        "lane": "editor-glyph-live-smoke",
        "crop": {"x": WINDOW_CROP[0], "y": WINDOW_CROP[1], "width": WINDOW_CROP[2], "height": WINDOW_CROP[3]},
        "min_top_horizontal_run": MIN_TOP_HORIZONTAL_RUN,
        "typed_text": "[[[[[[[[",
    }
    try:
        cairo_result = run_glyph_pass(
            args,
            tag="cairo-100",
            prefix="typed-",
            gsk_renderer="cairo",
            zoom_level=100,
            typed_text="[[[[[[[[",
            require_gpu_renderer=False,
        )
        summary["window_id"] = cairo_result["window_id"]
        summary["before_enter"] = cairo_result["before_enter"]
        summary["after_enter"] = cairo_result["after_enter"]

        if not cairo_result["passed"]:
            summary["status"] = "failed"
            summary["reason"] = "Cairo 100% active-line bracket smoke failed"
            (args.artifact_dir / "summary.json").write_text(
                json.dumps(summary, indent=2) + "\n", encoding="utf-8"
            )
            print(f"editor glyph live smoke failed; see {args.artifact_dir}", file=sys.stderr)
            return 1

        active_gpu_renderer: str | None = None
        probe_110: dict[str, object] | None = None
        for renderer in ("gl", "vulkan"):
            candidate = run_glyph_pass(
                args,
                tag=f"{renderer}-110",
                prefix=f"gpu-{renderer}-110-",
                gsk_renderer=renderer,
                zoom_level=110,
                typed_text="[[[[[[[[",
                require_gpu_renderer=True,
            )
            probe_110 = candidate
            if candidate["gpu_verified"]:
                active_gpu_renderer = renderer
                break
        summary["gpu_zoom_110"] = probe_110

        if active_gpu_renderer is None:
            summary["status"] = "unsupported-host"
            summary["skip_reason"] = "no GPU GSK renderer (gl/vulkan) realized on host"
            (args.artifact_dir / "summary.json").write_text(
                json.dumps(summary, indent=2) + "\n", encoding="utf-8"
            )
            print(
                f"editor glyph live smoke skipped (unsupported-host: no GPU renderer); see {args.artifact_dir}"
            )
            return 0

        gpu_passes: list[dict[str, object]] = []
        for zoom in GPU_ZOOM_LEVELS:
            cairo_ref = (
                cairo_result
                if zoom == 100
                else run_glyph_pass(
                    args,
                    tag=f"cairo-{zoom}",
                    prefix=f"cairo-{zoom}-",
                    gsk_renderer="cairo",
                    zoom_level=zoom,
                    typed_text="[[[[[[[[",
                    require_gpu_renderer=False,
                )
            )
            gpu_entry = (
                probe_110
                if zoom == 110 and probe_110 is not None
                else run_glyph_pass(
                    args,
                    tag=f"{active_gpu_renderer}-{zoom}",
                    prefix=f"gpu-{active_gpu_renderer}-{zoom}-",
                    gsk_renderer=active_gpu_renderer,
                    zoom_level=zoom,
                    typed_text="[[[[[[[[",
                    require_gpu_renderer=True,
                )
            )
            parity_before = gpu_matches_cairo_reference(
                gpu_entry["before_enter"], cairo_ref["before_enter"]  # type: ignore[arg-type]
            )
            parity_after = gpu_matches_cairo_reference(
                gpu_entry["after_enter"], cairo_ref["after_enter"]  # type: ignore[arg-type]
            )
            gpu_entry["cairo_reference_tag"] = cairo_ref["tag"]
            gpu_entry["cairo_parity_before"] = parity_before
            gpu_entry["cairo_parity_after"] = parity_after
            gpu_entry["passed"] = (
                bool(gpu_entry["gpu_verified"])
                and bool(gpu_entry["before_enter"]["passed"])  # type: ignore[index]
                and bool(gpu_entry["after_enter"]["passed"])  # type: ignore[index]
                and parity_before
                and parity_after
            )
            gpu_passes.append(gpu_entry)
        summary["gpu_zoom_passes"] = gpu_passes

        passed = all(bool(entry["passed"]) for entry in gpu_passes)
        summary["status"] = "passed" if passed else "failed"
        if not passed:
            failing = [str(entry["zoom_level"]) for entry in gpu_passes if not entry["passed"]]
            summary["reason"] = f"GPU glyph smoke failed at zoom levels: {', '.join(failing)}"
        (args.artifact_dir / "summary.json").write_text(
            json.dumps(summary, indent=2) + "\n", encoding="utf-8"
        )
        if passed:
            print("editor glyph live smoke passed")
            return 0
        print(f"editor glyph live smoke failed; see {args.artifact_dir}", file=sys.stderr)
        return 1
    except Exception as error:
        summary["status"] = "error"
        summary["failure_reason"] = str(error)
        (args.artifact_dir / "summary.json").write_text(
            json.dumps(summary, indent=2) + "\n", encoding="utf-8"
        )
        print(f"editor glyph live smoke error: {error}", file=sys.stderr)
        return 1


def main() -> int:
    args = parse_args()
    if args.internal_run:
        return inner_run(args)
    return outer_run(args)


if __name__ == "__main__":
    sys.exit(main())
