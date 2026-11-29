#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Zero-dependency static Python hygiene gate for repository scripts.

Catches syntax errors, bare `except:` blocks (python:S5754), duplicate constant
keys in dict literals, identical conditional branches (python:S1871), nested
`with` statements (python:S9154), non-callable annotations / `# type: ignore`
calls (python:S5864), redundant regex alternation branches (python:S5855),
ungrouped top-level regex anchor alternations (python:S5850), and super-linear
regex backtracking patterns (python:S8786) before CI/SonarQube runs.

Suppress a specific line/span only with an explicit rationale:
  # python-hygiene-ok: <reason>
"""

from __future__ import annotations

import argparse
import ast
import re
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

try:
    import re._parser as sre_parse  # type: ignore[import-not-found]
    import re._constants as sre_constants  # type: ignore[import-not-found]
except ImportError:  # pragma: no cover - Python < 3.11 fallback
    import sre_constants  # type: ignore[no-redef]
    import sre_parse  # type: ignore[no-redef]


REPO_ROOT = Path(__file__).resolve().parents[1]
REGEX_CALLS = frozenset(
    {"compile", "search", "match", "fullmatch", "findall", "finditer", "sub", "subn", "split"}
)
EXEMPTION_MARKER = "python-hygiene-ok:"
TYPE_IGNORE_MARKER = "type: ignore"
NON_CALLABLE_TYPE_NAMES = frozenset(
    {
        "object",
        "int",
        "float",
        "str",
        "bytes",
        "bytearray",
        "bool",
        "None",
        "list",
        "dict",
        "set",
        "frozenset",
        "tuple",
        "Path",
        "PurePath",
        "PurePosixPath",
    }
)
ASCII_ALL = frozenset(range(128))
ASCII_DIGITS = frozenset(ord(c) for c in "0123456789")
ASCII_WORD = ASCII_DIGITS | frozenset(ord(c) for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz")
ASCII_SPACE = frozenset(ord(c) for c in " \t\n\r\f\v")


@dataclass(frozen=True)
class Finding:
    path: str
    line: int
    rule: str
    message: str


def repo_python_files(root: Path) -> list[Path]:
    files: list[Path] = []
    for rel in ("scripts", "build-aux"):
        base = root / rel
        if base.is_dir():
            files.extend(
                p for p in base.rglob("*.py") if "__pycache__" not in p.parts
            )
    skills_dir = root / ".agents" / "skills"
    if skills_dir.is_dir():
        files.extend(
            p
            for p in skills_dir.glob("*/scripts/*.py")
            if "__pycache__" not in p.parts
        )
    return sorted(set(files))


def _line_has_exemption(lines: list[str], start_line: int, end_line: int | None = None) -> bool:
    hi = end_line if end_line is not None else start_line
    lo_idx = max(0, start_line - 2)
    hi_idx = min(len(lines), hi)
    return any(EXEMPTION_MARKER in lines[idx] for idx in range(lo_idx, hi_idx))


def split_top_level_alternations(pattern: str) -> list[str]:
    """Split a regex fragment on top-level `|` respecting escapes and char classes."""
    branches: list[str] = []
    current: list[str] = []
    depth = 0
    in_class = False
    class_idx = 0
    class_negated = False
    escaped = False
    i = 0
    while i < len(pattern):
        ch = pattern[i]
        if escaped:
            current.append(ch)
            escaped = False
            if in_class:
                class_idx += 1
            i += 1
            continue
        if ch == "\\":
            current.append(ch)
            escaped = True
            i += 1
            continue
        if in_class:
            current.append(ch)
            if class_idx == 0 and ch == "^":
                class_negated = True
            elif ch == "]" and not (class_idx == 0 or (class_idx == 1 and class_negated)):
                in_class = False
            class_idx += 1
            i += 1
            continue
        if ch == "[":
            in_class = True
            class_idx = 0
            class_negated = False
            current.append(ch)
            i += 1
            continue
        if ch == "(":
            depth += 1
            current.append(ch)
            i += 1
            continue
        if ch == ")" and depth > 0:
            depth -= 1
            current.append(ch)
            i += 1
            continue
        if ch == "|" and depth == 0:
            branches.append("".join(current))
            current = []
            i += 1
            continue
        current.append(ch)
        i += 1
    branches.append("".join(current))
    return branches


def iter_group_bodies(pattern: str) -> list[str]:
    """Extract parenthesized group bodies `(?:...)`, `(...)`, etc. for alternation checks."""
    bodies: list[str] = []
    stack: list[int] = []
    in_class = False
    class_idx = 0
    class_negated = False
    escaped = False
    for i, ch in enumerate(pattern):
        if escaped:
            escaped = False
            if in_class:
                class_idx += 1
            continue
        if ch == "\\":
            escaped = True
            continue
        if in_class:
            if class_idx == 0 and ch == "^":
                class_negated = True
            elif ch == "]" and not (class_idx == 0 or (class_idx == 1 and class_negated)):
                in_class = False
            class_idx += 1
            continue
        if ch == "[":
            in_class = True
            class_idx = 0
            class_negated = False
            continue
        if ch == "(":
            stack.append(i)
        elif ch == ")" and stack:
            start = stack.pop()
            body = pattern[start + 1 : i]
            if body.startswith("?:"):
                body = body[2:]
            elif body.startswith("?P<") and ">" in body:
                body = body.split(">", 1)[1]
            elif body.startswith(("?=", "?!", "?<=", "?<!", "?")):
                continue
            bodies.append(body)
    return bodies


def redundant_alternations(pattern: str) -> list[str]:
    """Return duplicate alternation branch literals within a regex pattern."""
    if pattern.startswith("(?") and "x" in pattern.split(")", 1)[0]:
        return []
    issues: list[str] = []
    candidates = [pattern, *iter_group_bodies(pattern)]
    for candidate in candidates:
        branches = split_top_level_alternations(candidate)
        if len(branches) < 2:
            continue
        seen: set[str] = set()
        for branch in branches:
            if branch in seen:
                issues.append(
                    f"redundant regex alternation branch {branch!r} in {candidate!r}"
                )
            seen.add(branch)
    return issues


def _category_chars(cat: object) -> frozenset[int]:
    if cat == sre_constants.CATEGORY_DIGIT:
        return ASCII_DIGITS
    if cat == sre_constants.CATEGORY_NOT_DIGIT:
        return ASCII_ALL - ASCII_DIGITS
    if cat == sre_constants.CATEGORY_SPACE:
        return ASCII_SPACE
    if cat == sre_constants.CATEGORY_NOT_SPACE:
        return ASCII_ALL - ASCII_SPACE
    if cat == sre_constants.CATEGORY_WORD:
        return ASCII_WORD
    if cat == sre_constants.CATEGORY_NOT_WORD:
        return ASCII_ALL - ASCII_WORD
    return ASCII_ALL


def _in_chars(items: list[tuple[object, object]], ascii_only: bool = True) -> frozenset[int]:
    negate = False
    chars: set[int] = set()
    for op, av in items:
        if op == sre_constants.NEGATE:
            negate = True
        elif op == sre_constants.LITERAL and isinstance(av, int):
            if not ascii_only or av < 128:
                chars.add(av)
        elif op == sre_constants.RANGE and isinstance(av, tuple) and len(av) == 2:
            lo, hi = int(av[0]), int(av[1])
            if ascii_only:
                lo = max(0, lo)
                hi = min(127, hi)
            chars.update(range(lo, hi + 1))
        elif op == sre_constants.CATEGORY:
            chars.update(_category_chars(av))
        else:
            return ASCII_ALL
    if negate:
        return ASCII_ALL - frozenset(chars)
    return frozenset(chars)


def _node_charset(op: object, av: object) -> frozenset[int]:
    if op == sre_constants.LITERAL and isinstance(av, int):
        return frozenset({av}) if av < 128 else frozenset()
    if op == sre_constants.NOT_LITERAL and isinstance(av, int):
        return ASCII_ALL - (frozenset({av}) if av < 128 else frozenset())
    if op == sre_constants.ANY:
        return ASCII_ALL - frozenset({ord("\n")})
    if op == sre_constants.IN and isinstance(av, list):
        return _in_chars(av)
    if op == sre_constants.CATEGORY:
        return _category_chars(av)
    if op == sre_constants.SUBPATTERN and isinstance(av, tuple) and len(av) >= 4:
        return _seq_charset(av[3])
    if op == sre_constants.BRANCH and isinstance(av, tuple) and len(av) >= 2:
        out: set[int] = set()
        for branch in av[1]:
            out.update(_seq_charset(branch))
        return frozenset(out)
    if op in (sre_constants.MAX_REPEAT, sre_constants.MIN_REPEAT) and isinstance(av, tuple) and len(av) >= 3:
        return _seq_charset(av[2])
    return frozenset()


def _seq_charset(seq: object) -> frozenset[int]:
    out: set[int] = set()
    for op, av in list(seq):  # type: ignore[arg-type]
        if op == sre_constants.AT:
            continue
        out.update(_node_charset(op, av))
    return frozenset(out)


def _is_nullable_item(op: object, av: object) -> bool:
    if op == sre_constants.AT:
        return True
    if op in (sre_constants.MAX_REPEAT, sre_constants.MIN_REPEAT) and isinstance(av, tuple):
        return int(av[0]) == 0
    if op == sre_constants.SUBPATTERN and isinstance(av, tuple) and len(av) >= 4:
        return all(_is_nullable_item(iop, iav) for iop, iav in av[3])
    if op == sre_constants.BRANCH and isinstance(av, tuple) and len(av) >= 2:
        return any(all(_is_nullable_item(iop, iav) for iop, iav in b) for b in av[1])
    return False


def _is_unbounded_repeat(op: object, av: object) -> bool:
    return (
        op in (sre_constants.MAX_REPEAT, sre_constants.MIN_REPEAT)
        and isinstance(av, tuple)
        and len(av) >= 3
        and av[1] == sre_constants.MAXREPEAT
    )


def _unwrap_unbounded_repeat(op: object, av: object) -> object | None:
    """Return inner sequence if (op, av) is an unbounded repeat or a 1-item group wrapping one."""
    if _is_unbounded_repeat(op, av) and isinstance(av, tuple):
        return av[2]
    if op == sre_constants.SUBPATTERN and isinstance(av, tuple) and len(av) >= 4:
        non_at = [(iop, iav) for iop, iav in av[3] if iop != sre_constants.AT]
        if len(non_at) == 1:
            return _unwrap_unbounded_repeat(non_at[0][0], non_at[0][1])
    return None


def _inner_unbounded_repeat_items(seq: object) -> list[tuple[object, object]]:
    found: list[tuple[object, object]] = []
    for op, av in list(seq):  # type: ignore[arg-type]
        if _is_unbounded_repeat(op, av):
            found.append((op, av))
        elif op == sre_constants.SUBPATTERN and isinstance(av, tuple) and len(av) >= 4:
            found.extend(_inner_unbounded_repeat_items(av[3]))
        elif op == sre_constants.BRANCH and isinstance(av, tuple) and len(av) >= 2:
            for branch in av[1]:
                found.extend(_inner_unbounded_repeat_items(branch))
    return found


def _unwrap_subpattern_items(seq: object) -> list[tuple[object, object]]:
    items = [(op, av) for op, av in list(seq) if op != sre_constants.AT]  # type: ignore[arg-type]
    while (
        len(items) == 1
        and items[0][0] == sre_constants.SUBPATTERN
        and isinstance(items[0][1], tuple)
        and len(items[0][1]) >= 4
    ):
        items = [(op, av) for op, av in items[0][1][3] if op != sre_constants.AT]
    return items


def _has_mandatory_disjoint_separator(seq: object) -> bool:
    """True when every inner unbounded repeat in `seq` is bounded by a non-nullable sibling disjoint from it."""
    items = _unwrap_subpattern_items(seq)
    if len(items) < 2:
        return False
    mandatory_charsets: list[tuple[int, frozenset[int]]] = []
    for i, (op, av) in enumerate(items):
        if _is_nullable_item(op, av):
            continue
        first_c, last_c = _node_edge_chars(op, av)
        mandatory_charsets.append((i, first_c | last_c))
    if len(mandatory_charsets) < 2:
        return False
    for i, (op, av) in enumerate(items):
        inner = _inner_unbounded_repeat_items([(op, av)])
        if not inner:
            continue
        inner_chars = frozenset().union(*(_node_charset(iop, iav) for iop, iav in inner))
        if not any(j != i and chars and not (chars & inner_chars) for j, chars in mandatory_charsets):
            return False
    return True


def _seq_edge_chars(seq: object) -> tuple[frozenset[int], frozenset[int]]:
    """Return (possible_first_chars, possible_last_chars) of sequence `seq`."""
    items = [(op, av) for op, av in list(seq) if op != sre_constants.AT]  # type: ignore[arg-type]
    first_chars: set[int] = set()
    for op, av in items:
        first_chars.update(_node_edge_chars(op, av)[0])
        if not _is_nullable_item(op, av):
            break
    last_chars: set[int] = set()
    for op, av in reversed(items):
        last_chars.update(_node_edge_chars(op, av)[1])
        if not _is_nullable_item(op, av):
            break
    return frozenset(first_chars), frozenset(last_chars)


def _node_edge_chars(op: object, av: object) -> tuple[frozenset[int], frozenset[int]]:
    if op == sre_constants.SUBPATTERN and isinstance(av, tuple) and len(av) >= 4:
        return _seq_edge_chars(av[3])
    if op == sre_constants.BRANCH and isinstance(av, tuple) and len(av) >= 2:
        first_all: set[int] = set()
        last_all: set[int] = set()
        for branch in av[1]:
            first_branch, last_branch = _seq_edge_chars(branch)
            first_all.update(first_branch)
            last_all.update(last_branch)
        return frozenset(first_all), frozenset(last_all)
    if op in (sre_constants.MAX_REPEAT, sre_constants.MIN_REPEAT) and isinstance(av, tuple) and len(av) >= 3:
        return _seq_edge_chars(av[2])
    c = _node_charset(op, av)
    return c, c


def _scan_sre_backtracking(seq: object, pattern: str, issues: list[str], top_level: bool = False) -> None:
    items = list(seq)  # type: ignore[arg-type]
    # S5850: ungrouped top-level anchor in alternation (`^a|b` or `a|b$`).
    if top_level:
        non_at = [(op, av) for op, av in items if op != sre_constants.AT]
        if len(non_at) == 1 and non_at[0][0] == sre_constants.BRANCH:
            branches = non_at[0][1][1]
            if len(branches) >= 2:
                b0 = branches[0]
                blast = branches[-1]
                b0_has_payload = any(op != sre_constants.AT for op, _ in b0)
                blast_has_payload = any(op != sre_constants.AT for op, _ in blast)
                if (
                    b0
                    and b0_has_payload
                    and b0[0][0] == sre_constants.AT
                    and b0[0][1] in (sre_constants.AT_BEGINNING, sre_constants.AT_BEGINNING_STRING)
                    and not all(b and b[0][0] == sre_constants.AT for b in branches[1:])
                ):
                    issues.append(f"regex-anchor: ungrouped start anchor in alternation {pattern!r} (python:S5850)")
                if (
                    blast
                    and blast_has_payload
                    and blast[-1][0] == sre_constants.AT
                    and blast[-1][1] in (sre_constants.AT_END, sre_constants.AT_END_STRING)
                    and not all(b and b[-1][0] == sre_constants.AT for b in branches[:-1])
                ):
                    issues.append(f"regex-anchor: ungrouped end anchor in alternation {pattern!r} (python:S5850)")

    # Class A: adjacent unbounded quantifiers (or separated only by nullable tokens) whose
    # boundary characters (left trailing chars vs right leading chars) intersect.
    for idx, (op, av) in enumerate(items):
        left_seq = _unwrap_unbounded_repeat(op, av)
        if left_seq is not None:
            _, left_last = _seq_edge_chars(left_seq)
            for nxt_op, nxt_av in items[idx + 1 :]:
                if nxt_op == sre_constants.AT:
                    continue
                nxt_first, _ = _node_edge_chars(nxt_op, nxt_av)
                right_seq = _unwrap_unbounded_repeat(nxt_op, nxt_av)
                if right_seq is not None:
                    if left_last & nxt_first:
                        issues.append(
                            f"regex-backtracking: adjacent overlapping quantifiers in {pattern!r} (python:S8786)"
                        )
                    if not _is_nullable_item(nxt_op, nxt_av):
                        break
                    continue
                if _is_nullable_item(nxt_op, nxt_av):
                    if left_last & nxt_first:
                        issues.append(
                            f"regex-backtracking: overlapping quantifier and optional token in {pattern!r} (python:S8786)"
                        )
                        break
                    continue
                break

        # Class B: nested unbounded quantifier without mandatory disjoint separator.
        if _is_unbounded_repeat(op, av):
            inner_seq = av[2]
            inner_repeats = _inner_unbounded_repeat_items(inner_seq)
            if inner_repeats and not _has_mandatory_disjoint_separator(inner_seq):
                issues.append(
                    f"regex-backtracking: ambiguous nested quantifier in {pattern!r} (python:S8786)"
                )
            _scan_sre_backtracking(inner_seq, pattern, issues, top_level=False)
        elif op == sre_constants.SUBPATTERN and isinstance(av, tuple) and len(av) >= 4:
            # Skip lookahead/lookbehind assertions (`av[0]` / assert handling).
            _scan_sre_backtracking(av[3], pattern, issues, top_level=False)
        elif op == sre_constants.BRANCH and isinstance(av, tuple) and len(av) >= 2:
            for branch in av[1]:
                _scan_sre_backtracking(branch, pattern, issues, top_level=False)


def regex_sonar_issues(pattern: str, flags_val: int = 0) -> list[tuple[str, str]]:
    """Return [(rule, message)] for S8786 / S5850 issues in a regex pattern."""
    try:
        parsed = sre_parse.parse(pattern, flags_val)
    except re.error:
        return []
    raw_issues: list[str] = []
    _scan_sre_backtracking(parsed, pattern, raw_issues, top_level=True)
    out: list[tuple[str, str]] = []
    seen: set[str] = set()
    for msg in raw_issues:
        if msg in seen:
            continue
        seen.add(msg)
        rule = "regex-anchor" if msg.startswith("regex-anchor:") else "regex-backtracking"
        out.append((rule, msg.split(": ", 1)[1]))
    return out


def is_re_call(node: ast.Call) -> bool:
    func = node.func
    return (
        isinstance(func, ast.Attribute)
        and isinstance(func.value, ast.Name)
        and func.value.id == "re"
        and func.attr in REGEX_CALLS
    )


def _node_uses_verbose_flag(node: ast.AST) -> bool:
    if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id == "re":
        return node.attr in {"VERBOSE", "X"}
    if isinstance(node, ast.BinOp) and isinstance(node.op, ast.BitOr):
        return _node_uses_verbose_flag(node.left) or _node_uses_verbose_flag(node.right)
    return False


def has_verbose_flag(node: ast.Call) -> bool:
    return any(_node_uses_verbose_flag(arg) for arg in node.args) or any(
        kw.arg == "flags" and _node_uses_verbose_flag(kw.value) for kw in node.keywords
    )


def _extract_re_flags(node: ast.Call) -> int:
    mapping = {
        "IGNORECASE": re.IGNORECASE,
        "I": re.IGNORECASE,
        "MULTILINE": re.MULTILINE,
        "M": re.MULTILINE,
        "DOTALL": re.DOTALL,
        "S": re.DOTALL,
        "VERBOSE": re.VERBOSE,
        "X": re.VERBOSE,
    }
    def eval_flag(expr: ast.AST) -> int:
        if isinstance(expr, ast.Attribute) and isinstance(expr.value, ast.Name) and expr.value.id == "re":
            return mapping.get(expr.attr, 0)
        if isinstance(expr, ast.BinOp) and isinstance(expr.op, ast.BitOr):
            return eval_flag(expr.left) | eval_flag(expr.right)
        return 0

    flags = 0
    for kw in node.keywords:
        if kw.arg == "flags":
            flags |= eval_flag(kw.value)
    if len(node.args) >= 2 and node.func.attr in {"compile", "search", "match", "fullmatch", "findall", "finditer"}:  # type: ignore[attr-defined]
        flags |= eval_flag(node.args[1])
    return flags


def regex_literal_arg(node: ast.Call) -> ast.Constant | None:
    if node.args:
        first = node.args[0]
        if isinstance(first, ast.Constant) and isinstance(first.value, str):
            return first
    for kw in node.keywords:
        if kw.arg == "pattern" and isinstance(kw.value, ast.Constant) and isinstance(kw.value.value, str):
            return kw.value
    return None


def _non_callable_annotation_name(ann: ast.AST | None) -> str | None:
    if ann is None:
        return None
    if isinstance(ann, ast.Constant) and ann.value is None:
        return "None"
    if isinstance(ann, ast.Name) and ann.id in NON_CALLABLE_TYPE_NAMES:
        return ann.id
    if isinstance(ann, ast.Subscript) and isinstance(ann.value, ast.Name) and ann.value.id in NON_CALLABLE_TYPE_NAMES:
        return ann.value.id
    if isinstance(ann, ast.BinOp) and isinstance(ann.op, ast.BitOr):
        left = _non_callable_annotation_name(ann.left)
        right = _non_callable_annotation_name(ann.right)
        if left and right:
            return f"{left} | {right}"
    return None


def _literal_non_callable_name(val: ast.AST | None) -> str | None:
    if isinstance(val, ast.Constant):
        if val.value is None:
            return "None"
        if isinstance(val.value, (int, float, str, bytes, bool)):
            return type(val.value).__name__
    if isinstance(val, (ast.List, ast.Dict, ast.Set, ast.Tuple)):
        return type(val).__name__.lower()
    return None


def _collect_if_chains(tree: ast.AST) -> list[tuple[bool, list[tuple[int, list[ast.stmt]]]]]:
    chains: list[tuple[bool, list[tuple[int, list[ast.stmt]]]]] = []
    visited_elifs: set[int] = set()
    for node in ast.walk(tree):
        if not isinstance(node, ast.If) or id(node) in visited_elifs:
            continue
        branches: list[tuple[int, list[ast.stmt]]] = [(node.lineno, node.body)]
        cur = node
        while len(cur.orelse) == 1 and isinstance(cur.orelse[0], ast.If):
            cur = cur.orelse[0]
            visited_elifs.add(id(cur))
            branches.append((cur.lineno, cur.body))
        has_else = bool(cur.orelse)
        if cur.orelse:
            branches.append((cur.orelse[0].lineno, cur.orelse))
        if len(branches) >= 2:
            chains.append((has_else, branches))
    return chains


def _branch_line_span(stmts: list[ast.stmt]) -> int:
    first = stmts[0].lineno
    last = max(getattr(s, "end_lineno", None) or s.lineno for s in stmts)
    return last - first + 1


def _check_function_non_callables(
    fn: ast.FunctionDef | ast.AsyncFunctionDef,
    rel: str,
    lines: list[str],
    findings: list[Finding],
) -> None:
    non_callables: dict[str, str] = {}
    for arg in (*fn.args.posonlyargs, *fn.args.args, *fn.args.kwonlyargs):
        ann_name = _non_callable_annotation_name(arg.annotation)
        if ann_name:
            non_callables[arg.arg] = ann_name
    for stmt in fn.body:
        if isinstance(stmt, ast.AnnAssign) and isinstance(stmt.target, ast.Name):
            ann_name = _non_callable_annotation_name(stmt.annotation)
            if ann_name:
                non_callables[stmt.target.id] = ann_name
        elif isinstance(stmt, ast.Assign) and len(stmt.targets) == 1 and isinstance(stmt.targets[0], ast.Name):
            lit_name = _literal_non_callable_name(stmt.value)
            if lit_name:
                non_callables[stmt.targets[0].id] = lit_name
    if not non_callables:
        return
    for sub in ast.walk(fn):
        if isinstance(sub, ast.Call) and isinstance(sub.func, ast.Name) and sub.func.id in non_callables:
            if _line_has_exemption(lines, sub.lineno, sub.end_lineno):
                continue
            findings.append(
                Finding(
                    rel,
                    sub.lineno,
                    "non-callable-call",
                    f"call to non-callable `{sub.func.id}` typed as `{non_callables[sub.func.id]}` (python:S5864)",
                )
            )


def check_file(path: Path, root: Path = REPO_ROOT) -> list[Finding]:
    try:
        rel = path.relative_to(root).as_posix()
    except ValueError:
        rel = path.as_posix()
    text = path.read_text(encoding="utf-8")
    lines = text.splitlines()
    try:
        tree = ast.parse(text, filename=rel)
    except SyntaxError as exc:
        return [Finding(rel, exc.lineno or 1, "syntax", f"syntax error: {exc.msg}")]

    findings: list[Finding] = []
    for has_else, chain in _collect_if_chains(tree):
        dumps = [tuple(ast.dump(s, include_attributes=False) for s in body) for _, body in chain]
        all_identical = has_else and len(set(dumps)) == 1
        seen_bodies: dict[tuple[str, ...], int] = {}
        for (ln, body), key in zip(chain, dumps, strict=True):
            if key in seen_bodies:
                if (len(body) >= 2 or _branch_line_span(body) >= 2 or all_identical) and not _line_has_exemption(
                    lines, ln
                ):
                    findings.append(
                        Finding(
                            rel,
                            ln,
                            "duplicate-branch",
                            f"conditional branch duplicates branch at line {seen_bodies[key]} (python:S1871)",
                        )
                    )
            else:
                seen_bodies[key] = ln

    for node in ast.walk(tree):
        if isinstance(node, ast.ExceptHandler) and node.type is None:
            findings.append(
                Finding(rel, node.lineno, "bare-except", "bare `except:` catches BaseException; specify an exception type")
            )
        elif isinstance(node, ast.With) and len(node.body) == 1 and isinstance(node.body[0], ast.With):
            if not _line_has_exemption(lines, node.lineno, node.body[0].lineno):
                findings.append(
                    Finding(
                        rel,
                        node.lineno,
                        "nested-with",
                        "merge nested `with` statements into a single parenthesized `with` (python:S9154)",
                    )
                )
        elif isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
            _check_function_non_callables(node, rel, lines, findings)
        elif isinstance(node, ast.Dict):
            seen_keys: dict[object, int] = {}
            for key in node.keys:
                if isinstance(key, ast.Constant) and isinstance(key.value, (str, int, float, bool, type(None))):
                    # Distinguish 1 vs True in Python dict keys cleanly via (type, value)
                    k = (type(key.value), key.value)
                    if k in seen_keys:
                        findings.append(
                            Finding(
                                rel,
                                key.lineno,
                                "duplicate-dict-key",
                                f"duplicate dict key {key.value!r} (first seen at line {seen_keys[k]})",
                            )
                        )
                    else:
                        seen_keys[k] = key.lineno
        elif isinstance(node, ast.Call):
            call_line = lines[node.lineno - 1] if 0 < node.lineno <= len(lines) else ""
            if (
                re.search(r"#\s*type:\s*ignore(?:\[[^\]]*\b(?:operator|misc|call-arg)\b[^\]]*\]|\s*(?:$|#))", call_line)
                and "python:S5864" not in call_line
                and not _line_has_exemption(lines, node.lineno, node.end_lineno)
                and isinstance(node.func, ast.Name)
                and node.func.id not in NON_CALLABLE_TYPE_NAMES
            ):
                findings.append(
                    Finding(
                        rel,
                        node.lineno,
                        "type-ignore-call",
                        "`# type: ignore` on a call is ignored by SonarQube (python:S5864)",
                    )
                )
            if is_re_call(node):
                if has_verbose_flag(node):
                    continue
                arg = regex_literal_arg(node)
                if arg is None:
                    continue
                if _line_has_exemption(lines, min(node.lineno, arg.lineno), max(node.end_lineno or node.lineno, arg.end_lineno or arg.lineno)):
                    continue
                for issue in redundant_alternations(arg.value):
                    findings.append(Finding(rel, arg.lineno, "regex-alternation", issue))
                for rule, msg in regex_sonar_issues(arg.value, _extract_re_flags(node)):
                    findings.append(Finding(rel, arg.lineno, rule, msg))

    return sorted(findings, key=lambda f: (f.line, f.rule))


def check_paths(paths: list[Path], root: Path = REPO_ROOT) -> list[Finding]:
    findings: list[Finding] = []
    for path in paths:
        findings.extend(check_file(path, root=root))
    return findings


def run_self_test() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        cases: list[tuple[str, str, set[str]]] = [
            ("bad_syntax.py", "def broken(:\n    pass\n", {"syntax"}),
            ("bad_except.py", "try:\n    x = 1\nexcept:\n    x = 2\n", {"bare-except"}),
            ("bad_dict.py", "D = {'a': 1, 'b': 2, 'a': 3}\n", {"duplicate-dict-key"}),
            ("bad_regex.py", 'import re\nP = re.compile(r"foo|bar|foo")\n', {"regex-alternation"}),
            ("bad_group.py", 'import re\nP = re.search(r"^(?:alpha|alpha)$", "alpha")\n', {"regex-alternation"}),
            ("bad_subn.py", 'import re\nX = re.subn(pattern=r"a|a", repl="b", string="a")\n', {"regex-alternation"}),
            # Historical SonarQube failures (commits 75315e5d, e75f333b, 402cecb0, 6114f49d, d3a129a3, e15c0795).
            (
                "bad_s1871.py",
                "def f(a, b):\n    if a:\n        x = 1\n        return x\n    elif b:\n        x = 1\n        return x\n    return 0\n",
                {"duplicate-branch"},
            ),
            (
                "bad_s5864_ann.py",
                "def g(predicate: object) -> bool:\n    return bool(predicate('x'))\n",
                {"non-callable-call"},
            ),
            (
                "bad_s5864_ignore.py",
                "def g(predicate):\n    return predicate('x')  # type: ignore[operator]\n",
                {"type-ignore-call"},
            ),
            (
                "bad_s8786_attr.py",
                r'import re' + '\nP = re.compile(r"#\\s*(!)?\\s*\\[")\n',
                {"regex-backtracking"},
            ),
            (
                "bad_s8786_flags.py",
                r'import re' + '\nP = re.compile(r"flags:\\s*&([^,\\n]+)\\s*,")\n',
                {"regex-backtracking"},
            ),
            (
                "bad_s8786_micros.py",
                r'import re' + '\nP = re.compile(r"Micros::from_us\\(\\s*(.+)\\s*\\)")\n',
                {"regex-backtracking"},
            ),
            (
                "bad_s8786_nested.py",
                r'import re' + '\nP = re.compile(r"^(a+)+$")\n',
                {"regex-backtracking"},
            ),
            (
                "bad_s5850.py",
                r'import re' + '\nP = re.compile(r"^error(\\[E\\d+\\])?: |could not compile", re.M)\n',
                {"regex-anchor"},
            ),
            (
                "bad_s9154.py",
                "from pathlib import Path\nwith Path('a').open() as f:\n    with Path('b').open() as g:\n        pass\n",
                {"nested-with"},
            ),
        ]
        for filename, content, expected_rules in cases:
            p = root / filename
            p.write_text(content, encoding="utf-8")
            got_rules = {f.rule for f in check_file(p, root)}
            assert expected_rules <= got_rules, f"{filename}: expected {expected_rules}, got {got_rules}"

        exempt_regex = root / "exempt.py"
        exempt_regex.write_text(
            'import re\nP = re.compile(  # python-hygiene-ok: intentional fixture\n    r"foo|foo"\n)\n',
            encoding="utf-8",
        )
        assert not check_file(exempt_regex, root)

        clean = root / "clean.py"
        clean.write_text(
            'import re\n'
            'P = re.compile(r"[a|a]|[]|a]|[^]|b]|(?:one|two)")\n'
            'V = re.compile(r"""a  # a | a\n| b""", re.VERBOSE)\n'
            'K = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")\n'
            'M = re.compile(r"\\b(?:[a-z_][\\w]*::)*[A-Z][A-Z0-9_]+\\b")\n'
            'B = re.compile(r"(^|\\s)builder(-objects)?(\\s|$)")\n'
            "def f(xs):\n"
            "    for x in xs:\n"
            "        if x == 1:\n"
            "            continue\n"
            "        elif x == 2:\n"
            "            continue\n"
            "with open('a') as a, open('b') as b:\n"
            "    pass\n"
            "try:\n    x = {1: 'a', True: 'b'}\nexcept ValueError:\n    pass\n",
            encoding="utf-8",
        )
        clean_findings = check_file(clean, root)
        assert not clean_findings, f"unexpected findings on clean fixture: {clean_findings}"
    print("check-python-hygiene self-test: ok")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true", help="run self-tests first")
    args = parser.parse_args(argv)
    if args.self_test:
        run_self_test()

    findings = check_paths(repo_python_files(REPO_ROOT), REPO_ROOT)
    if findings:
        print("Python hygiene check failed:", file=sys.stderr)
        for finding in findings:
            print(
                f"{finding.path}:{finding.line}: [{finding.rule}] {finding.message}",
                file=sys.stderr,
            )
        return 1

    count = len(repo_python_files(REPO_ROOT))
    print(f"PASS: python hygiene checked {count} Python script(s)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
