#!/usr/bin/python3
from __future__ import annotations

import argparse
import re
import sys
import time
from collections import deque
from pathlib import Path

# Taken before `import pyatspi` so the reported phases include the import,
# which is part of what every probe process pays.
PROCESS_START = time.monotonic()

import pyatspi  # noqa: E402


STATE_FLAG_NAMES = (
    ("busy", "STATE_BUSY"),
    ("checked", "STATE_CHECKED"),
    ("enabled", "STATE_ENABLED"),
    ("expanded", "STATE_EXPANDED"),
    ("focusable", "STATE_FOCUSABLE"),
    ("focused", "STATE_FOCUSED"),
    ("invalid-entry", "STATE_INVALID_ENTRY"),
    ("pressed", "STATE_PRESSED"),
    ("read-only", "STATE_READ_ONLY"),
    ("sensitive", "STATE_SENSITIVE"),
    ("selected", "STATE_SELECTED"),
    ("showing", "STATE_SHOWING"),
    ("visible", "STATE_VISIBLE"),
)
STATE_FLAGS = tuple(
    (name, value)
    for name, const_name in STATE_FLAG_NAMES
    if (value := getattr(pyatspi, const_name, None)) is not None
)
TEXT_SAMPLE_LIMIT = 120
# AT-SPI calls the walk swallowed. A failed call is dumped as an empty value or
# zero children, so a nonzero count means the tree may be incomplete (for
# example, calls that timed out while the application's main thread was
# starved), not that the application lacks those nodes.
CALL_FAILURES = 0


def note_call_failure() -> None:
    global CALL_FAILURES
    CALL_FAILURES += 1


def safe_text(value) -> str:
    try:
        text = value() if callable(value) else value
    except Exception:
        note_call_failure()
        return ""
    return str(text or "").replace("\n", "\\n")


def node_name(node) -> str:
    return safe_text(lambda: node.name)


def node_role(node) -> str:
    return safe_text(lambda: node.getRoleName())


def node_state(node) -> str:
    try:
        state_set = node.getState()
    except Exception:
        note_call_failure()
        return "unavailable"

    states = [name for name, flag in STATE_FLAGS if state_set.contains(flag)]
    return ",".join(states) if states else "none"


def child_at(node, index: int):
    try:
        return node.getChildAtIndex(index)
    except Exception:
        note_call_failure()
        return None


def child_count(node) -> int:
    try:
        return int(node.childCount)
    except Exception:
        note_call_failure()
        return 0


def application_name(node) -> str:
    try:
        app = node.getApplication()
        return app.name or ""
    except Exception:
        note_call_failure()
        return ""


def node_text_summary(node) -> str:
    try:
        text = node.queryText()
    except Exception:
        return ""

    try:
        character_count = int(text.characterCount)
    except Exception:
        character_count = -1

    try:
        caret_offset = int(text.caretOffset)
    except Exception:
        caret_offset = -1

    try:
        selection_count = int(text.getNSelections())
    except Exception:
        selection_count = -1

    sample = ""
    if character_count > 0:
        try:
            sample = text.getText(0, min(character_count, TEXT_SAMPLE_LIMIT))
        except Exception:
            sample = ""

    return (
        f" text_chars={character_count} caret={caret_offset} "
        f"selections={selection_count} text_sample={sample!r}"
    )


def iter_accessibles(root, *, max_depth: int, max_nodes: int):
    queue = deque([(root, 0, "0")])
    seen = 0

    while queue and seen < max_nodes:
        node, depth, path = queue.popleft()
        seen += 1
        yield node, depth, path

        if depth >= max_depth:
            continue

        for index in range(child_count(node)):
            child = child_at(node, index)
            if child is not None:
                queue.append((child, depth + 1, f"{path}/{index}"))


def find_application_root(pattern: re.Pattern[str], *, timeout: float, interval: float):
    desktop = pyatspi.Registry.getDesktop(0)
    deadline = time.monotonic() + timeout
    last_seen: list[str] = []

    while time.monotonic() < deadline:
        last_seen.clear()
        for index in range(child_count(desktop)):
            child = child_at(desktop, index)
            if child is None:
                continue
            app_name = application_name(child) or node_name(child)
            if app_name:
                last_seen.append(app_name)
            if pattern.search(app_name):
                return child
        time.sleep(interval)

    seen = ", ".join(sorted(set(last_seen))) or "<none>"
    raise RuntimeError(f"no accessible application matched {pattern.pattern!r}; seen: {seen}")


def dump_tree(
    root, *, max_depth: int, max_nodes: int, stop_at_text: str | None = None
) -> tuple[list[str], list[str]]:
    tree_lines: list[str] = []
    focus_lines: list[str] = []

    for node, depth, path in iter_accessibles(root, max_depth=max_depth, max_nodes=max_nodes):
        name = node_name(node)
        role = node_role(node)
        states = node_state(node)
        app = application_name(node)
        line = (
            f"path={path} depth={depth} role={role!r} name={name!r} "
            f"app={app!r} states={states}{node_text_summary(node)}"
        )
        tree_lines.append(line)
        if "focused" in states.split(","):
            focus_lines.append(line)
        if stop_at_text is not None and stop_at_text in line:
            # A readiness wait needs presence, not the whole tree: every node
            # it skips is several round trips to the application.
            tree_lines.append(f"<walk stopped at the first node containing {stop_at_text!r}>")
            break

    if not focus_lines:
        focus_lines.append("<no focused accessible node reported>")

    return tree_lines, focus_lines


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Dump a bounded AT-SPI tree subset and focused-node path."
    )
    parser.add_argument("--application-regex", required=True)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--focus-output", required=True, type=Path)
    parser.add_argument("--timeout", type=float, default=10.0)
    parser.add_argument("--interval", type=float, default=0.25)
    parser.add_argument("--max-depth", type=int, default=44)
    parser.add_argument("--max-nodes", type=int, default=20000)
    parser.add_argument(
        "--stop-at-text",
        help="stop the walk at the first node whose dumped line contains this text",
    )
    args = parser.parse_args()

    app_pattern = re.compile(args.application_regex, re.IGNORECASE)
    root_start = time.monotonic()
    root = find_application_root(
        app_pattern,
        timeout=args.timeout,
        interval=args.interval,
    )
    walk_start = time.monotonic()
    tree_lines, focus_lines = dump_tree(
        root,
        max_depth=args.max_depth,
        max_nodes=args.max_nodes,
        stop_at_text=args.stop_at_text,
    )
    walk_end = time.monotonic()

    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.focus_output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text("\n".join(tree_lines) + "\n", encoding="utf-8")
    args.focus_output.write_text("\n".join(focus_lines) + "\n", encoding="utf-8")
    print(f"dumped_nodes={len(tree_lines)}")
    print(f"focused_nodes={0 if focus_lines[0].startswith('<') else len(focus_lines)}")
    # The walk issues several synchronous AT-SPI calls per node, each answered
    # by the application's main thread, so its wall time scales with node
    # count times scheduler latency; these phases are what a caller's timeout
    # has to cover.
    print(
        f"startup_ms={round((root_start - PROCESS_START) * 1000)} "
        f"root_ms={round((walk_start - root_start) * 1000)} "
        f"walk_ms={round((walk_end - walk_start) * 1000)} "
        f"call_failures={CALL_FAILURES}"
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except Exception as exc:
        print(str(exc), file=sys.stderr)
        raise SystemExit(1) from exc
