#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Measure how much of each Kani-checked module the proofs pin, by mutation.

cargo-mutants generates the mutants but can only use `cargo test` or nextest as
its oracle, so this driver applies each mutant itself and runs the module's
Kani harnesses (the `ORACLES` table of `scripts/kani-shards.py`) against it. The
tests arm is cargo-mutants itself over the same module, and `report` joins the
two on the mutant name. Design D1-D7 of
openspec/changes/archive/2026-10-10-measure-proof-strength-with-mutation.

Usage:
  scripts/proof-strength.py list     [--module M|all] [--tier ci|all]
  scripts/proof-strength.py baseline [--module M|all] [--tier ci|all]
  scripts/proof-strength.py run      [--module M|all] [--tier ci|all] [--shard k/n] [--mutant NAME]
  scripts/proof-strength.py tests    [--module M|all] [--shard k/n]
  scripts/proof-strength.py report   [--module M|all] [--markdown FILE]
  scripts/proof-strength.py measure  [--module M|all] [--tier ci|all] [--shard k/n] [--arm tests|kani|both]
  scripts/proof-strength.py clean
  scripts/proof-strength.py --self-test

Isolation: every Kani run happens in a disposable detached worktree at `--rev`
(default HEAD), so uncommitted edits in the developer tree are neither mutated
nor checked. The worktree lives in the build cache root, outside the
snapshotted checkout: `<checkout-cache>/proof-strength/wt`, where
`<checkout-cache>` is `scripts/build-cache.sh checkout-path` (design D6 of
openspec/changes/archive/2026-11-15-reduce-build-disk-writes). The tests arm runs cargo-mutants
`--in-place` inside that clean worktree, with its build and target directories
pinned there, so it copies nothing and leaves no build directory behind; an
interrupted mutant is discarded by the next run's `git checkout --force`.
`clean` removes the worktree. Results live outside it, one JSON file per
mutant under `target/proof-strength/results/<rev>/<module>/`, so a restart
with the same revision and oracle table skips every finished mutant.

Kani classes: killed (a harness failed; `should_panic` kills, where the mutant
removed a pinned counterexample, are flagged), vacuity (every harness verified
but a cover satisfied on the baseline became unsatisfiable), timeout, unviable
(the mutant does not compile under Kani), and survived. Only `killed` counts as
a kill. A harness that provably cannot reach the mutated function (its name is
absent from the harness's baseline symbol table, see `reach_tokens`) is skipped,
because its program, and so its verdict, is unchanged.

Resource use: Kani runs one harness batch at a time, never in parallel, and the
tests arm runs only after the Kani arm (they never overlap).
"""

from __future__ import annotations

import argparse
import functools
import hashlib
import importlib.util
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from collections import Counter
from dataclasses import asdict, dataclass, field
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
STATE = REPO_ROOT / "target/proof-strength"
BUILD_CACHE = REPO_ROOT / "scripts/build-cache.sh"


def checkout_cache() -> Path:
    """This checkout's directory in the build cache root, resolved WITHOUT
    creating it (`checkout-path`): importing or self-testing the driver must
    write nothing there. `ensure_worktree` creates it before its first write."""
    out = subprocess.run([str(BUILD_CACHE), "checkout-path", str(REPO_ROOT)], capture_output=True, text=True, check=True)
    return Path(out.stdout.strip())


CHECKOUT_CACHE = checkout_cache()
# The driver's own area of the build cache root; anything under it is a
# worktree this driver created.
CACHE_STATE = CHECKOUT_CACHE / "proof-strength"
# One disposable worktree per concurrent run: shards of the Kani arm
# (`--shard k/n`) may run in parallel, each with its own PROOF_STRENGTH_WORKTREE
# (and therefore its own Kani target directory); per-mutant results never
# collide because each shard owns disjoint mutants. A relative
# PROOF_STRENGTH_WORKTREE resolves against the current directory, so point a
# parallel shard at the cache (`$(scripts/build-cache.sh checkout-path)/proof-strength/wt1`),
# not at a path inside the checkout.
WORKTREE = Path(os.environ["PROOF_STRENGTH_WORKTREE"]).resolve() if os.environ.get("PROOF_STRENGTH_WORKTREE") else CACHE_STATE / "wt"
RESULTS = STATE / "results"
# `touch target/proof-strength/STOP` stops a run cleanly between mutants.
STOP_FILE = STATE / "STOP"
FEATURES = "lushtext-ui/property-tests,gtk-lush-widgets/property-tests"
# Harnesses whose recorded seconds sum to at most this share one `cargo kani`
# invocation (one compile) with `--fail-fast`; each costlier harness runs alone,
# so the list stays cheapest first where it matters.
BATCH_SECONDS = 30.0
# Per-harness timeout: max(60 s, 3 x the baseline seconds), design D3.
MIN_TIMEOUT = 60.0
TIMEOUT_FACTOR = 3.0
BASELINE_MIN_TIMEOUT = 600.0
BASELINE_TIMEOUT_FACTOR = 10.0
# Allowance for the `cargo kani` compile on top of the harness timeouts.
COMPILE_ALLOWANCE = 900.0
TESTS_TIMEOUT = 300
# The tests arm runs `cargo mutants --in-place`, which cargo-mutants 27 refuses
# together with any `--jobs` (1 included) or CARGO_MUTANTS_JOBS, so it passes
# none: it was serial (`--jobs 1`) before, so nothing is lost.
# Memory discipline for a shared host: wait until this much memory is
# available before each Kani run or tests arm, and cap each Kani run's
# address space (0 disables either).
MIN_AVAILABLE_GIB = float(os.environ.get("PROOF_STRENGTH_MIN_AVAILABLE_GIB", "14"))
MEMORY_LIMIT_GIB = float(os.environ.get("PROOF_STRENGTH_MEMORY_LIMIT_GIB", "12"))
# The tests arm builds and runs nextest with `--features property-tests`; at 8
# build jobs and 8 (and even 4) test threads it outgrew a 12G cap (2026-10-20).
# The defaults fit the `invowk cmd kani proof-strength` scope; override per run only.
TESTS_BUILD_JOBS = int(os.environ.get("PROOF_STRENGTH_TESTS_BUILD_JOBS", "4"))
TESTS_THREADS = int(os.environ.get("PROOF_STRENGTH_TESTS_THREADS", "2"))


def available_gib() -> float:
    for line in Path("/proc/meminfo").read_text().splitlines():
        if line.startswith("MemAvailable:"):
            return int(line.split()[1]) / 1024 / 1024
    return float("inf")


def wait_for_memory() -> None:
    """Block until the host has `MIN_AVAILABLE_GIB` available."""
    announced = False
    while MIN_AVAILABLE_GIB and available_gib() < MIN_AVAILABLE_GIB:
        if not announced:
            print(f"proof-strength: waiting for {MIN_AVAILABLE_GIB:g} GiB available ({available_gib():.1f} now)", flush=True)
            announced = True
        time.sleep(30)


def limit_memory() -> None:
    """preexec_fn: cap the child's address space at `MEMORY_LIMIT_GIB`."""
    if MEMORY_LIMIT_GIB:
        import resource

        limit = int(MEMORY_LIMIT_GIB * 1024**3)
        resource.setrlimit(resource.RLIMIT_AS, (limit, limit))


def load_script(name: str, filename: str):
    spec = importlib.util.spec_from_file_location(name, REPO_ROOT / "scripts" / filename)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


KS = load_script("kani_shards", "kani-shards.py")


# Variables that make git ignore `cwd` and act on another repository. A git
# hook exports them (`GIT_INDEX_FILE` while committing), so without scrubbing
# them the self-test's fixture repository wrote into the committing checkout's
# index under the pre-commit hook.
GIT_LOCATION_VARIABLES = (
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
)


def git(*args: str, cwd: Path = REPO_ROOT, check: bool = True) -> str:
    env = {k: v for k, v in os.environ.items() if k not in GIT_LOCATION_VARIABLES}
    return subprocess.run(["git", *args], cwd=cwd, check=check, capture_output=True, text=True, env=env).stdout.strip()


def slug(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()[:16]


def module_slug(module: str) -> str:
    return module.replace("crates/", "").replace("/", "__")


@functools.cache
def table_hash(module: str) -> str:
    """Identity of one module's oracle entry: a changed harness list, order,
    scope, or flag invalidates that module's persisted results."""
    oracle = KS.ORACLES[module]
    payload = {
        "package": oracle.package,
        "functions": list(oracle.functions),
        "harnesses": [(h.name, h.tier, list(kani_flags(oracle.package, h.name))) for h in oracle.harnesses],
    }
    return slug(json.dumps(payload, sort_keys=True))


@functools.cache
def kani_flags(package: str, harness: str) -> tuple[str, ...]:
    owners = [s for s in KS.SHARDS.values() if s.owns(package, harness)]
    return owners[0].kani_flags if owners else ()


@functools.cache
def cargo_mutants_version() -> str:
    return subprocess.run(["cargo", "mutants", "--version"], capture_output=True, text=True, check=True).stdout.strip()


@functools.cache
def installed_kani_version() -> str:
    """`cargo kani --version` as installed (`KS.kani_version()` is the pin)."""
    out = subprocess.run(["cargo", "kani", "--version"], capture_output=True, text=True, check=True).stdout
    return out.splitlines()[0].strip()


# --- worktree -----------------------------------------------------------------


def resolve_rev(rev: str) -> str:
    return git("rev-parse", "--verify", f"{rev}^{{commit}}")


def write_atomic(path: Path, text: str) -> None:
    """Replace `path` whole: concurrent shards share baseline.json, report.json,
    and the derived configs, and a plain `write_text` truncates the file a
    second shard may be reading at that moment."""
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", dir=path.parent, prefix=f".{path.name}.", delete=False) as tmp:
        tmp.write(text)
    os.replace(tmp.name, path)


def owner_marker(worktree: Path) -> Path:
    """The marker `ensure_worktree` leaves in a worktree it created, inside that
    worktree's private git directory."""
    return Path(git("rev-parse", "--absolute-git-dir", cwd=worktree)) / "proof-strength-worktree"


def worktree_owned(worktree: Path) -> bool:
    """Whether this driver created `worktree`: anything under its state
    directory, or a checkout carrying its marker. A PROOF_STRENGTH_WORKTREE
    naming any other checkout (the developer's own, another agent's) must never
    be force-checked-out, patched, or removed."""
    resolved = worktree.resolve()
    return (
        resolved.is_relative_to(STATE.resolve())
        or resolved.is_relative_to(CACHE_STATE.resolve())
        or owner_marker(worktree).exists()
    )


def refuse_unowned(worktree: Path) -> None:
    if not worktree_owned(worktree):
        raise SystemExit(
            f"proof-strength: {worktree} is not a proof-strength worktree (this driver did not create it); "
            "point PROOF_STRENGTH_WORKTREE at a new path"
        )


def ensure_worktree(rev: str, worktree: Path = WORKTREE) -> Path:
    """A detached, clean worktree at `rev`. It is disposable: stray edits in it
    (an interrupted mutant) are discarded, never the developer tree's."""
    if (worktree / ".git").exists():
        refuse_unowned(worktree)
    else:
        if worktree.resolve().is_relative_to(CHECKOUT_CACHE.resolve()):
            # Records the checkout path and CACHEDIR.TAG, for `build-cache.sh prune`.
            subprocess.run([str(BUILD_CACHE), "checkout", str(REPO_ROOT)], check=True, capture_output=True)
        worktree.parent.mkdir(parents=True, exist_ok=True)
        git("worktree", "prune")
        git("worktree", "add", "--detach", str(worktree), rev)
        owner_marker(worktree).touch()
    git("checkout", "--force", "--detach", rev, cwd=worktree)
    assert_clean(worktree, f"worktree {worktree} is not clean")
    return worktree


def assert_clean(worktree: Path, problem: str) -> None:
    if dirty := git("status", "--porcelain", "--untracked-files=no", cwd=worktree):
        raise SystemExit(f"proof-strength: {problem}:\n{dirty}")


def remove_worktree(worktree: Path = WORKTREE) -> None:
    if (worktree / ".git").exists():
        refuse_unowned(worktree)
        git("worktree", "remove", "--force", str(worktree))
    git("worktree", "prune")


def apply_mutant(worktree: Path, mutant: dict) -> None:
    """Apply one cargo-mutants diff. Its `+++` line is a description, not a
    path, so the target file is named explicitly."""
    subprocess.run(
        ["patch", "--forward", "--silent", "--no-backup-if-mismatch", mutant["file"]],
        cwd=worktree,
        input=mutant["diff"],
        text=True,
        check=True,
        capture_output=True,
    )


def restore_mutant(worktree: Path, mutant: dict) -> None:
    git("checkout", "--", mutant["file"], cwd=worktree)
    assert_clean(worktree, f"restoring {mutant['name']} left the worktree dirty")


# --- mutant population --------------------------------------------------------


def derived_config(worktree: Path, module: str) -> Path:
    """The repository's cargo-mutants config with `examine_globs` narrowed to one
    module: the same exclude_re entries, timeouts, and test tool, and no
    whole-scope field-deletion floor. Both arms list through it."""
    text = (worktree / ".cargo/mutants.toml").read_text(encoding="utf-8")
    narrowed, count = re.subn(r"(?ms)^examine_globs = \[.*?^\]", f'examine_globs = ["{module}"]', text)
    if count != 1:
        raise SystemExit("proof-strength: .cargo/mutants.toml has no single examine_globs list")
    path = STATE / "config" / f"{module_slug(module)}.toml"
    path.parent.mkdir(parents=True, exist_ok=True)
    write_atomic(path, narrowed)
    return path


def list_json(worktree: Path, args: list[str]) -> list[dict]:
    out = subprocess.run(
        ["cargo", "mutants", "--list", "--json", "--workspace", *args],
        cwd=worktree,
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    return json.loads(out)


@dataclass
class Population:
    mutants: list[dict]
    outside_scope: list[str]
    floor: int | None


def function_name(mutant: dict) -> str | None:
    function = mutant.get("function")
    return function.get("function_name") if function else None


def split_scope(mutants: list[dict], module: str, functions: tuple[str, ...]) -> tuple[list[dict], list[str], int]:
    """Keep the module's own mutants (dropping any other file's, the floor) and,
    for a function-scoped oracle, only those in the listed functions."""
    own = [m for m in mutants if m["file"] == module]
    floor = len(mutants) - len(own)
    if not functions:
        return own, [], floor
    inside = [m for m in own if function_name(m) in functions]
    outside = [m["name"] for m in own if function_name(m) not in functions]
    return inside, outside, floor


@functools.cache
def population(worktree: Path, module: str) -> Population:
    """The module's mutants through the narrowed config, and the floor the
    repository config adds to them. cargo-mutants decides whether the module is
    in the default scope: when the repository listing has none of its own
    mutants, it is not, and the floor is `None`. Cached: every phase of one
    invocation shares one listing (the worktree is fixed at one revision)."""
    oracle = KS.ORACLES[module]
    listed = list_json(worktree, ["--config", str(derived_config(worktree, module))])
    mutants, outside, _ = split_scope(listed, module, oracle.functions)
    own, _, floor = split_scope(list_json(worktree, ["--re", f"^{re.escape(module)}:"]), module, ())
    return Population(mutants, outside, floor if own else None)


def shard_select(names: list[str], shard: str | None) -> set[str]:
    """A stable partition: sorted names, index modulo n."""
    if not shard:
        return set(names)
    k, n = (int(x) for x in shard.split("/"))
    if not 0 <= k < n:
        raise SystemExit(f"proof-strength: shard {shard} is not k/n with 0 <= k < n")
    return {name for index, name in enumerate(sorted(names)) if index % n == k}


# --- Kani runs ----------------------------------------------------------------

# The harness, verdict, and time lines are `kani-shards.py`'s grammar; only the
# cover checks and the compile errors are read here alone.
CHECK_RE = re.compile(r"^Check \d+: (\S+)$")
STATUS_RE = re.compile(r"^- Status: (\S+)$")
COMPILE_ERROR_RE = re.compile(r"^error(?:\[E\d+\])?: ", re.M)


@dataclass
class HarnessRun:
    name: str
    verdict: str | None = None
    detail: str = ""
    seconds: float | None = None
    timed_out: bool = False
    covers: dict[str, str] = field(default_factory=dict)

    @property
    def verified(self) -> bool:
        return self.verdict == "SUCCESSFUL" and not self.timed_out

    @property
    def should_panic_kill(self) -> bool:
        return "at least one was expected" in self.detail


def parse_kani(lines: list[str]) -> list[HarnessRun]:
    runs: list[HarnessRun] = []
    check: str | None = None
    for raw in lines:
        line = raw.strip()
        if match := KS.HARNESS_START_RE.match(line):
            runs.append(HarnessRun(match.group(1)))
            check = None
        elif not runs:
            continue
        elif match := KS.HARNESS_VERDICT_RE.match(line):
            runs[-1].verdict = match.group(1)
            runs[-1].detail = line[match.end():].strip()
        elif match := KS.HARNESS_TIME_RE.match(line):
            runs[-1].seconds = float(match.group(1))
        elif line.startswith("CBMC timed out"):
            runs[-1].timed_out = True
        elif match := CHECK_RE.match(line):
            check = match.group(1) if ".cover." in match.group(1) else None
        elif check and (match := STATUS_RE.match(line)):
            runs[-1].covers[check] = match.group(1)
            check = None
    return runs


def harness_timeout(seconds: float, baseline: bool = False) -> float:
    """3x the recorded seconds, at least a minute. The baseline itself is the
    measurement, so it only guards against a hang: 10x, at least ten minutes."""
    if baseline:
        return max(BASELINE_MIN_TIMEOUT, BASELINE_TIMEOUT_FACTOR * seconds)
    return max(MIN_TIMEOUT, TIMEOUT_FACTOR * seconds)


def batches(harnesses: list, package: str) -> list[list]:
    """Consecutive cheap harnesses with the same shard flags share one run."""
    groups: list[list] = []
    for harness in harnesses:
        flags = kani_flags(package, harness.name)
        last = groups[-1] if groups else None
        if (
            last
            and kani_flags(package, last[0].name) == flags
            and sum(h.seconds for h in last) + harness.seconds <= BATCH_SECONDS
        ):
            last.append(harness)
        else:
            groups.append([harness])
    return groups


def run_kani(
    worktree: Path, package: str, harnesses: list, log: Path, baseline: bool = False
) -> tuple[int | None, list[HarnessRun], str, int]:
    """One `cargo kani` over `harnesses` with a per-harness timeout and an outer
    wall-clock guard. Returns (exit status or None on the outer timeout, the
    parsed harness runs, the full output, the peak resident set in KiB)."""
    per = max(harness_timeout(h.seconds, baseline) for h in harnesses)
    command = [
        "cargo",
        "kani",
        "-p",
        package,
        "--target-dir",
        str(worktree / "target/kani"),
        *kani_flags(package, harnesses[0].name),
        "-Z",
        "unstable-options",
        "--harness-timeout",
        f"{int(per)}s",
        "--fail-fast",
        "--exact",
    ]
    for harness in harnesses:
        command += ["--harness", harness.name]
    guard = COMPILE_ALLOWANCE + sum(harness_timeout(h.seconds, baseline) for h in harnesses)
    log.parent.mkdir(parents=True, exist_ok=True)
    expired = threading.Event()
    with open(log, "w", encoding="utf-8") as handle:
        handle.write(" ".join(command) + "\n")
        handle.flush()
        wait_for_memory()
        child = subprocess.Popen(
            command,
            cwd=worktree,
            env=kani_env(worktree),
            stdout=handle,
            stderr=subprocess.STDOUT,
            start_new_session=True,
            preexec_fn=limit_memory,
        )

        def kill() -> None:
            expired.set()
            os.killpg(child.pid, signal.SIGKILL)

        timer = threading.Timer(guard, kill)
        timer.start()
        try:
            # wait4 folds every waited-for descendant (cargo-kani, kani-driver,
            # CBMC) into the child's rusage, so ru_maxrss is CBMC's peak.
            _, wait_status, usage = os.wait4(child.pid, 0)
        finally:
            timer.cancel()
        child.returncode = os.waitstatus_to_exitcode(wait_status)
    status: int | None = None if expired.is_set() else child.returncode
    output = log.read_text(encoding="utf-8", errors="replace")
    return status, parse_kani(output.splitlines()), output, usage.ru_maxrss


# --- reachability -------------------------------------------------------------

TOKEN_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")


def kani_env(worktree: Path) -> dict[str, str]:
    """The environment of every `cargo kani` this driver starts: Cargo's build
    directory pinned inside the worktree's Kani target, where `reach_tokens`
    reads the `--only-codegen` output. A `build.build-dir` in the user's Cargo
    config (for example one under `~/.cache`) would otherwise move that output
    out of the worktree, every harness would read as reaching every mutant, and
    a mutant no harness reaches would run the whole oracle list instead of
    being skipped (close-protected-install-proof-strength, 2026-11-06).

    The pinned directory is the worktree's own, which no ordinary build uses,
    so incremental compilation is off there (`CARGO_INCREMENTAL=0`, design D3:
    measured, see `KANI_ARM_INCREMENTAL`). Its build jobs stay at 4
    (`PROOF_STRENGTH_KANI_BUILD_JOBS`) whatever heavy.sh exported."""
    env = {
        **os.environ,
        "CARGO_BUILD_BUILD_DIR": str(worktree / "target/kani/kani"),
        # Every job is a kani-compiler process: keep the 4 the cap was sized
        # for, whatever heavy.sh gave the run (build.md, "Compiler parallelism").
        "CARGO_BUILD_JOBS": os.environ.get("PROOF_STRENGTH_KANI_BUILD_JOBS", "4"),
    }
    if KANI_ARM_INCREMENTAL == "0":
        env["CARGO_INCREMENTAL"] = "0"
    return env


# Design D3's decision for the Kani arm, from its measurement (tasks 9.2): "0"
# disables incremental compilation in the worktree's Kani build dir, "" leaves
# CARGO_INCREMENTAL as the caller set it.
KANI_ARM_INCREMENTAL = "0"


def host_triple() -> str:
    out = subprocess.run(["rustc", "-vV"], capture_output=True, text=True, check=True).stdout
    return next(line.split(": ", 1)[1] for line in out.splitlines() if line.startswith("host: "))


def tests_env(worktree: Path) -> dict[str, str]:
    """The tests arm's environment (designs D3-D6): build and target
    directories pinned in the worktree (incremental compilation as the caller
    set it: the tests arm follows the mirror slots' D3 decision), workspace crates compiled without the compiler cache (the checkout's
    `rustc-passthrough.sh`, a path that stays the same across runs, since Cargo
    hashes the workspace wrapper into every member's units), and each test
    process under the per-test address-space limit. The CPU caps fit the
    `invowk cmd kani proof-strength` scope."""
    env = {
        **os.environ,
        "CARGO_BUILD_BUILD_DIR": str(worktree / "target/tests-build"),
        "CARGO_TARGET_DIR": str(worktree / "target/tests"),
        "RUSTC_WORKSPACE_WRAPPER": str(REPO_ROOT / "scripts/rustc-passthrough.sh"),
        f"CARGO_TARGET_{host_triple().upper().replace('-', '_')}_RUNNER": str(REPO_ROOT / "scripts/test-address-space-runner.sh"),
        "CARGO_BUILD_JOBS": str(TESTS_BUILD_JOBS),
        "NEXTEST_TEST_THREADS": str(TESTS_THREADS),
    }
    env.pop("CARGO_MUTANTS_JOBS", None)
    return env


def reach_tokens(worktree: Path, package: str, harness: str) -> set[str] | None:
    """Every identifier in the pretty names of the harness's goto symbol table,
    from the newest `--only-codegen` output, or None when it cannot be found."""
    segments = harness.split("::")
    mangled = "".join(f"{len(s)}{s}" for s in segments)
    crate = package.replace("-", "_")
    build = worktree / "target/kani/kani/x86_64-unknown-linux-gnu/debug/build" / package
    candidates = sorted(
        build.glob(f"*/out/{crate}-*__*{mangled}.pretty_name_map.json"),
        key=lambda p: p.stat().st_mtime,
        reverse=True,
    )
    if not candidates:
        return None
    names = json.loads(candidates[0].read_text(encoding="utf-8"))
    tokens: set[str] = set()
    for key, value in names.items():
        if isinstance(value, str):
            tokens.update(TOKEN_RE.findall(value))
        if isinstance(key, str):
            tokens.update(TOKEN_RE.findall(key))
    return tokens


def mutated_token(mutant: dict, lines: list[str] | None) -> str | None:
    """The identifier a harness must reach for this mutant to change its
    program, or None when the mutant must always be run: a mutant outside any
    function (a constant) or inside a `const fn`, which rustc may evaluate at
    compile time so the goto program never names it."""
    name = function_name(mutant)
    if not name:
        return None
    if lines is not None:
        line = mutant["function"]["span"]["start"]["line"]
        header = " ".join(lines[line - 1 : line + 2]) if 0 < line <= len(lines) else ""
        if re.search(r"\bconst\s+fn\b", header):
            return None
    tokens = TOKEN_RE.findall(name.split("::")[-1])
    return tokens[0] if tokens else None


# --- baseline -----------------------------------------------------------------


def results_dir(rev: str, module: str) -> Path:
    return RESULTS / rev / module_slug(module)


def baseline_path(rev: str) -> Path:
    return RESULTS / rev / "baseline.json"


def load_baseline(rev: str) -> dict:
    path = baseline_path(rev)
    return json.loads(path.read_text(encoding="utf-8")) if path.exists() else {"harnesses": {}}


def baseline(worktree: Path, rev: str, modules: list[str], tier: str) -> dict:
    """Every oracle harness verifies on the unmutated tree; records each one's
    seconds, satisfied covers, and reachable identifiers. Aborts on a failure."""
    record = load_baseline(rev)
    record["kani_version"] = installed_kani_version()
    by_package: dict[str, list] = {}
    for module in modules:
        oracle = KS.ORACLES[module]
        for harness in oracle.ordered(tier):
            if harness.name not in record["harnesses"]:
                bucket = by_package.setdefault(oracle.package, [])
                if harness.name not in [h.name for h in bucket]:
                    bucket.append(harness)
    for package, harnesses in by_package.items():
        print(f"proof-strength: codegen for {package} (reachability)", flush=True)
        wait_for_memory()
        subprocess.run(
            ["cargo", "kani", "-p", package, "--target-dir", str(worktree / "target/kani"), "--only-codegen"],
            cwd=worktree,
            env=kani_env(worktree),
            check=True,
            stdout=subprocess.DEVNULL,
            preexec_fn=limit_memory,
        )
        reach = {h.name: reach_tokens(worktree, package, h.name) for h in harnesses}
        for group in batches(sorted(harnesses, key=lambda h: h.seconds), package):
            names = ", ".join(h.name.split("::")[-1] for h in group)
            print(f"proof-strength: baseline {names}", flush=True)
            start = time.monotonic()
            status, runs, _, peak = run_kani(worktree, package, group, RESULTS / rev / "baseline-logs" / f"{slug(names)}.log", baseline=True)
            wall = time.monotonic() - start
            by_name = {run.name: run for run in runs}
            for harness in group:
                run = by_name.get(harness.name)
                if run is None or not run.verified:
                    raise SystemExit(
                        f"proof-strength: baseline harness {harness.name} did not verify "
                        f"(status {status}, verdict {run.verdict if run else 'none'}); see the baseline log"
                    )
                record["harnesses"][harness.name] = {
                    "seconds": run.seconds,
                    "covers": run.covers,
                    "reach": sorted(reach[harness.name]) if reach[harness.name] is not None else None,
                    "batch_wall_seconds": round(wall, 1),
                    "batch_peak_gib": round(peak / 1024 / 1024, 2),
                }
            baseline_path(rev).parent.mkdir(parents=True, exist_ok=True)
            write_atomic(baseline_path(rev), json.dumps(record, indent=1) + "\n")
    return record


# --- classification -----------------------------------------------------------


@dataclass
class Outcome:
    name: str
    klass: str
    harness: str | None = None
    should_panic: bool = False
    seconds: float = 0.0
    ran: list[str] = field(default_factory=list)
    skipped_unreached: list[str] = field(default_factory=list)
    timeouts: list[str] = field(default_factory=list)


def classify(name: str, runs_by_batch: list[tuple[int | None, list[HarnessRun], str, int]], covers: dict[str, dict]) -> Outcome:
    """The mutant's class from its batches' results, in order (design D3)."""
    outcome = Outcome(name, "survived")
    vacuous: str | None = None
    for status, runs, output, _ in runs_by_batch:
        if not runs:
            if status is None:
                outcome.timeouts.append("<compile>")
                continue
            if status != 0 and (COMPILE_ERROR_RE.search(output) or "could not compile" in output):
                outcome.klass = "unviable"
                return outcome
            raise RuntimeError(f"cargo kani produced no harness result (status {status})")
        for run in runs:
            outcome.ran.append(run.name)
            if run.timed_out:
                outcome.timeouts.append(run.name)
            elif run.verdict != "SUCCESSFUL":
                outcome.klass = "killed"
                outcome.harness = run.name
                outcome.should_panic = run.should_panic_kill
                return outcome
            else:
                for check, before in covers.get(run.name, {}).items():
                    if before == "SATISFIED" and run.covers.get(check) != "SATISFIED" and vacuous is None:
                        vacuous = run.name
        if status is None:
            outcome.timeouts.append("<wall-clock>")
    if outcome.timeouts:
        outcome.klass = "timeout"
    elif vacuous:
        outcome.klass = "vacuity"
        outcome.harness = vacuous
    return outcome


def result_path(rev: str, module: str, name: str) -> Path:
    return results_dir(rev, module) / f"{slug(name)}.json"


def current_result(path: Path, hash_: str) -> dict | None:
    """The persisted result, when it was measured under the current oracle entry."""
    if not path.exists():
        return None
    record = json.loads(path.read_text(encoding="utf-8"))
    return record if record.get("table_hash") == hash_ else None


def finished(record: dict | None, tier: str) -> bool:
    if record is None:
        return False
    # A ci-tier survivor is re-run by an `all`-tier run over the local harnesses.
    return not (tier == "all" and record.get("tier") == "ci" and record["class"] in ("survived", "timeout"))


def run_module(worktree: Path, rev: str, module: str, tier: str, shard: str | None, only: str | None) -> None:
    oracle = KS.ORACLES[module]
    hash_ = table_hash(module)
    pop = population(worktree, module)
    base = load_baseline(rev)
    missing = [h.name for h in oracle.ordered(tier) if h.name not in base["harnesses"]]
    if missing:
        raise SystemExit(f"proof-strength: no baseline for {missing}; run `baseline` first")
    covers = {name: entry["covers"] for name, entry in base["harnesses"].items()}
    reach = {
        name: None if entry.get("reach") is None else set(entry["reach"]) for name, entry in base["harnesses"].items()
    }
    selected = shard_select([m["name"] for m in pop.mutants], shard)
    todo = [m for m in pop.mutants if m["name"] in selected and (only is None or m["name"] == only)]
    lines = (worktree / module).read_text(encoding="utf-8").splitlines()
    versions = {"kani_version": base["kani_version"], "cargo_mutants_version": cargo_mutants_version()}
    for index, mutant in enumerate(todo, 1):
        name = mutant["name"]
        path = result_path(rev, module, name)
        prior = current_result(path, hash_)
        if finished(prior, tier):
            continue
        if STOP_FILE.exists():
            print(f"proof-strength: {STOP_FILE} exists; stopping before the next mutant", flush=True)
            raise SystemExit(3)
        prior = prior or {}
        token = mutated_token(mutant, lines)
        # Extending a ci-tier survivor: only the harnesses it has not met.
        met = set(prior.get("ran", []) + prior.get("skipped_unreached", []))
        reached, unreached = [], []
        for harness in oracle.ordered(tier):
            if harness.name in met:
                continue
            tokens = reach[harness.name]
            (unreached if token and tokens is not None and token not in tokens else reached).append(harness)
        print(f"[{module_slug(module)} {index}/{len(todo)}] {name}", flush=True)
        start = time.monotonic()
        apply_mutant(worktree, mutant)
        try:
            batch_results = []
            outcome = classify(name, batch_results, covers)
            for group in batches(reached, oracle.package):
                log = results_dir(rev, module) / "logs" / f"{slug(name)}-{slug(group[0].name)}.log"
                batch_results.append(run_kani(worktree, oracle.package, group, log))
                outcome = classify(name, batch_results, covers)
                if outcome.klass in ("killed", "unviable"):
                    break
        finally:
            restore_mutant(worktree, mutant)
        outcome.seconds = round(time.monotonic() - start, 1) + prior.get("seconds", 0.0)
        outcome.skipped_unreached = [h.name for h in unreached] + prior.get("skipped_unreached", [])
        outcome.ran = prior.get("ran", []) + outcome.ran
        outcome.timeouts = prior.get("timeouts", []) + outcome.timeouts
        if outcome.klass == "survived" and outcome.timeouts:
            outcome.klass = "timeout"
        peak_kib = max([peak for *_, peak in batch_results] + [int(prior.get("peak_gib", 0) * 1024 * 1024)])
        record = {
            **{k: v for k, v in asdict(outcome).items() if k != "klass"},
            "class": outcome.klass,
            "tier": tier,
            "rev": rev,
            "module": module,
            "function": function_name(mutant),
            "table_hash": hash_,
            "peak_gib": round(peak_kib / 1024 / 1024, 2),
            **versions,
        }
        path.parent.mkdir(parents=True, exist_ok=True)
        write_atomic(path, json.dumps(record, indent=1) + "\n")
        killer = f" by {outcome.harness.split('::')[-1]}" if outcome.harness else ""
        print(f"    -> {outcome.klass}{killer} ({outcome.seconds} s)", flush=True)


# --- tests arm ----------------------------------------------------------------


def test_scope(package: str) -> list[str]:
    """cargo-mutants builds the mutated package alone before testing, and cargo
    rejects `--features pkg/feature` for a build that does not select `pkg`.
    Every package `FEATURES` names other than the mutated one is therefore
    added to every cargo invocation; the test phase still runs the whole
    workspace."""
    feature_packages = dict.fromkeys(feature.split("/")[0] for feature in FEATURES.split(","))
    return ["--test-workspace=true"] + [
        f"--cargo-arg=--package={name}" for name in feature_packages if name != package
    ]


def tests_dir(rev: str, module: str) -> Path:
    return RESULTS / rev / "tests" / module_slug(module)


def tests_command(worktree: Path, config: Path, oracle, pop: Population, out: Path, shard: str | None) -> list[str]:
    """The tests arm's cargo-mutants command: in place in the clean worktree
    (design D6), never with `--jobs`."""
    command = [
        "cargo",
        "mutants",
        "--config",
        str(config),
        "--workspace",
        *test_scope(oracle.package),
        "--test-tool",
        "nextest",
        "--no-shuffle",
        "--timeout",
        str(TESTS_TIMEOUT),
        "--features",
        FEATURES,
        "--in-place",
        "--output",
        str(out),
        "-d",
        str(worktree),
    ]
    if oracle.functions:
        for mutant in pop.mutants:
            command += ["--re", f"^{re.escape(mutant['name'])}$"]
        # cargo-mutants lets field-deletion mutants through any `--re`; exclude
        # the out-of-scope ones by name so the arm runs exactly the population.
        for name in pop.outside_scope:
            command += ["--exclude-re", f"^{re.escape(name)}$"]
    if shard:
        command += ["--shard", shard]
    return command


def run_tests(worktree: Path, rev: str, module: str, shard: str | None) -> None:
    """cargo-mutants over the module through the narrowed config, with the
    property tests enabled (design D5)."""
    oracle = KS.ORACLES[module]
    pop = population(worktree, module)
    out = tests_dir(rev, module)
    if shard:
        out = out / f"shard-{shard.replace('/', '-of-')}"
    meta_path = out / "meta.json"
    if meta_path.exists() and (out / "mutants.out/outcomes.json").exists():
        meta = json.loads(meta_path.read_text(encoding="utf-8"))
        if meta.get("rev") == rev and meta.get("finished"):
            return
    out.mkdir(parents=True, exist_ok=True)
    command = tests_command(worktree, derived_config(worktree, module), oracle, pop, out, shard)
    env = tests_env(worktree)
    assert_clean(worktree, f"worktree {worktree} is not clean before the in-place tests arm")
    meta = {
        "rev": rev,
        "module": module,
        "cargo_mutants_version": cargo_mutants_version(),
        "features": FEATURES,
        "command": command,
        "finished": False,
    }
    write_atomic(meta_path, json.dumps(meta, indent=1) + "\n")
    wait_for_memory()
    print(f"proof-strength: tests arm for {module}", flush=True)
    start = time.monotonic()
    status = subprocess.run(command, cwd=REPO_ROOT, env=env, check=False).returncode
    # cargo-mutants exits 2 when mutants were missed and 3 on timeouts: results, not errors.
    if status not in (0, 2, 3):
        raise SystemExit(f"proof-strength: cargo mutants failed with status {status} for {module}")
    meta.update(finished=True, status=status, wall_seconds=round(time.monotonic() - start, 1))
    write_atomic(meta_path, json.dumps(meta, indent=1) + "\n")


def tests_outcomes(rev: str, module: str) -> tuple[dict[str, str], list[dict]]:
    root = tests_dir(rev, module)
    outcomes: dict[str, str] = {}
    metas = []
    for meta_path in sorted(root.rglob("meta.json")):
        meta = json.loads(meta_path.read_text(encoding="utf-8"))
        metas.append(meta)
        data = json.loads((meta_path.parent / "mutants.out/outcomes.json").read_text(encoding="utf-8"))
        for item in data["outcomes"]:
            scenario = item["scenario"]
            if isinstance(scenario, dict) and "Mutant" in scenario:
                outcomes[scenario["Mutant"]["name"]] = item["summary"]
    return outcomes, metas


# --- report -------------------------------------------------------------------


def join_problems(kani: dict[str, dict], metas: list[dict], rev: str) -> list[str]:
    """Refuse to join arms measured on different revisions or tool versions."""
    problems = []
    versions = {r.get("cargo_mutants_version") for r in kani.values()}
    for meta in metas:
        if meta.get("rev") != rev:
            problems.append(f"tests arm measured at {meta.get('rev')}, Kani arm at {rev}")
        if not meta.get("finished"):
            problems.append("tests arm did not finish")
        if versions and meta.get("cargo_mutants_version") not in versions:
            problems.append(f"cargo-mutants {meta.get('cargo_mutants_version')} vs {sorted(versions)}")
    for record in kani.values():
        if record.get("rev") != rev:
            problems.append(f"Kani result {record['name']} is from {record.get('rev')}")
    return problems


def production_source(text: str) -> str:
    """The module text without its top-level `#[cfg(test)] mod … { … }` blocks.

    cargo-mutants never mutates test code, so a test added to a module after
    its results were recorded leaves every mutant, and both arms' verdicts on
    the shipped code, unchanged; any other edit makes the results stale.
    """
    lines = text.splitlines()
    kept: list[str] = []
    index = 0
    while index < len(lines):
        if lines[index] == "#[cfg(test)]" and index + 1 < len(lines) and re.match(r"mod \w+ \{$", lines[index + 1]):
            index += 2
            while index < len(lines) and lines[index] != "}":
                index += 1
            index += 1
            continue
        kept.append(lines[index])
        index += 1
    return "\n".join(kept)


def module_report(rev: str, module: str, pop: Population) -> dict:
    kani: dict[str, dict] = {}
    for path in results_dir(rev, module).glob("*.json"):
        record = json.loads(path.read_text(encoding="utf-8"))
        if record.get("table_hash") == table_hash(module):
            kani[record["name"]] = record
    tests, metas = tests_outcomes(rev, module)
    problems = join_problems(kani, metas, rev)
    names = [m["name"] for m in pop.mutants]
    row = {
        "module": module,
        "mutants": len(names),
        "floor": pop.floor,
        "outside_scope": len(pop.outside_scope),
        "kani_measured": sum(1 for n in names if n in kani),
        "tests_measured": sum(1 for n in names if n in tests),
        "problems": problems,
        "kani_version": next((record.get("kani_version") for record in kani.values() if record.get("kani_version")), None),
    }

    def kani_class(n: str) -> str | None:
        """A mutant no harness reaches is skipped without a compile; when the
        tests arm found it does not build, it is unviable, not a survivor."""
        if n not in kani:
            return None
        record = kani[n]
        if record["class"] == "survived" and not record.get("ran") and tests.get(n) == "Unviable":
            return "unviable"
        return record["class"]

    kclass = {n: kani_class(n) for n in names}
    kani_counts = Counter(kclass.values())
    tests_counts = Counter(tests.get(n) for n in names)
    kani_kill = {n for n in names if kclass[n] == "killed"}
    tests_kill = {n for n in names if tests.get(n) == "CaughtMutant"}
    row.update(
        kani_unviable=kani_counts["unviable"],
        tests_unviable=tests_counts["Unviable"],
        tests_timeouts=tests_counts["Timeout"],
        tests_only=len(tests_kill - kani_kill),
        kani_only=len(kani_kill - tests_kill),
        kani_only_should_panic=sum(1 for n in kani_kill - tests_kill if kani[n].get("should_panic")),
        should_panic_kills=sum(1 for n in kani_kill if kani[n].get("should_panic")),
        both=len(kani_kill & tests_kill),
        either=len(kani_kill | tests_kill),
        kani_kills=len(kani_kill),
        tests_kills=len(tests_kill),
        vacuity=kani_counts["vacuity"],
        kani_timeouts=kani_counts["timeout"],
        kani_survivors=kani_counts["survived"],
    )
    row["survivors"] = [
        {
            "name": n,
            "class": kani[n]["class"],
            "tests": tests.get(n),
            "unreached": not kani[n].get("ran"),
            "tier": kani[n].get("tier"),
        }
        for n in names
        if kclass[n] in ("survived", "timeout", "vacuity")
    ]
    return row


def markdown(rows: list[dict], rev: str, versions: dict) -> str:
    lines = [
        f"Revision `{rev[:8]}`, {versions.get('kani', '?')}, {versions.get('cargo_mutants', '?')}, "
        f"tests arm features `{FEATURES}`.",
        "",
        "| Module | Mutants | Floor | Outside scope | Unviable (Kani / tests) | Tests-only kills | "
        "Kani-only kills (should_panic) | Both | Either | Vacuity | Kani timeouts | Kani survivors |",
        "|---|---|---|---|---|---|---|---|---|---|---|---|",
    ]
    for row in rows:
        floor = "n/a" if row["floor"] is None else row["floor"]
        lines.append(
            f"| `{row['module'].split('/src/')[-1]}` (`{row.get('rev', rev)[:8]}`) | {row['mutants']} | {floor} | {row['outside_scope']} "
            f"| {row['kani_unviable']} / {row['tests_unviable']} | {row['tests_only']} "
            f"| {row['kani_only']} ({row['kani_only_should_panic']}) | {row['both']} | {row['either']} "
            f"| {row['vacuity']} | {row['kani_timeouts']} | {row['kani_survivors']} |"
        )
    lines.append("")
    for row in rows:
        if row["problems"]:
            lines.append(f"- `{row['module']}`: " + "; ".join(sorted(set(row["problems"]))))
        for survivor in row["survivors"]:
            flag = " (no oracle harness reaches it)" if survivor["unreached"] else ""
            lines.append(f"- {survivor['class']}: `{survivor['name']}`, tests: {survivor['tests']}{flag}")
    return "\n".join(lines) + "\n"


# --- self-test ----------------------------------------------------------------


def self_test() -> None:
    # The default worktree is in this checkout's build-cache directory, and
    # Kani's build output stays in the worktree whatever the user's Cargo config.
    assert WORKTREE == CACHE_STATE / "wt" or os.environ.get("PROOF_STRENGTH_WORKTREE"), WORKTREE
    assert checkout_cache() / "proof-strength" == CACHE_STATE
    pinned = kani_env(CACHE_STATE / "wt")["CARGO_BUILD_BUILD_DIR"]
    assert pinned == str(CACHE_STATE / "wt/target/kani/kani"), pinned
    # The tests arm: build and target dirs pinned in the worktree, D3-D5.
    env = tests_env(CACHE_STATE / "wt")
    assert env["CARGO_BUILD_BUILD_DIR"] == str(CACHE_STATE / "wt/target/tests-build")
    assert env["CARGO_TARGET_DIR"] == str(CACHE_STATE / "wt/target/tests")
    assert env.get("CARGO_INCREMENTAL") == os.environ.get("CARGO_INCREMENTAL") and "CARGO_MUTANTS_JOBS" not in env
    assert env["RUSTC_WORKSPACE_WRAPPER"] == str(REPO_ROOT / "scripts/rustc-passthrough.sh")
    runner = [v for k, v in env.items() if k.startswith("CARGO_TARGET_") and k.endswith("_RUNNER")]
    assert runner == [str(REPO_ROOT / "scripts/test-address-space-runner.sh")], runner
    oracle = next(iter(KS.ORACLES.values()))
    command = tests_command(CACHE_STATE / "wt", Path("/c.toml"), oracle, Population([], [], None), Path("/out"), "0/2")
    assert "--in-place" in command and "--jobs" not in command and "-j" not in command, command
    assert command[command.index("-d") + 1] == str(CACHE_STATE / "wt") and command[-2:] == ["--shard", "0/2"], command
    # Importing the driver resolves the default worktree without creating
    # anything in the build cache root (a temporary one here).
    with tempfile.TemporaryDirectory() as scratch:
        cache = Path(scratch) / "cache"
        probe = (
            "import importlib.util, sys; "
            f"spec = importlib.util.spec_from_file_location('ps', {str(Path(__file__).resolve())!r}); "
            "m = importlib.util.module_from_spec(spec); sys.modules['ps'] = m; spec.loader.exec_module(m); print(m.WORKTREE)"
        )
        probe_env = {k: v for k, v in os.environ.items() if k not in GIT_LOCATION_VARIABLES and k != "PROOF_STRENGTH_WORKTREE"}
        printed = subprocess.run(
            [sys.executable, "-c", probe], env={**probe_env, "LUSHTEXT_BUILD_CACHE": str(cache)}, capture_output=True, text=True, check=True
        ).stdout.strip()
        assert printed.startswith(str(cache / "checkouts")) and printed.endswith("/proof-strength/wt"), printed
        assert not cache.exists(), "importing proof-strength.py created the build cache root"
    # Diff application and restore on a fixture repository.
    with tempfile.TemporaryDirectory() as scratch:
        repo = Path(scratch)
        git("init", "-q", cwd=repo)
        git("config", "user.email", "t@example.invalid", cwd=repo)
        git("config", "user.name", "t", cwd=repo)
        git("config", "commit.gpgsign", "false", cwd=repo)
        (repo / "src").mkdir()
        original = "fn f() -> i32 {\n    1 + 2\n}\n"
        (repo / "src/m.rs").write_text(original)
        git("add", "src/m.rs", cwd=repo)
        git("commit", "-q", "-m", "fixture", cwd=repo)
        mutant = {
            "name": "src/m.rs:2:7: replace + with -",
            "file": "src/m.rs",
            "diff": "--- src/m.rs\n+++ replace + with -\n@@ -1,3 +1,3 @@\n fn f() -> i32 {\n-    1 + 2\n+    1 - 2\n }\n",
        }
        apply_mutant(repo, mutant)
        assert (repo / "src/m.rs").read_text() == "fn f() -> i32 {\n    1 - 2\n}\n"
        restore_mutant(repo, mutant)
        assert (repo / "src/m.rs").read_text() == original

        # PROOF_STRENGTH_WORKTREE naming a checkout this driver did not create
        # (the developer's own, or another agent's) is refused, never
        # force-checked-out or removed: its uncommitted edits survive.
        (repo / "src/m.rs").write_text("// uncommitted\n")
        for operation in (lambda: ensure_worktree("HEAD", repo), lambda: remove_worktree(repo)):
            try:
                operation()
                raise AssertionError("an unowned checkout must be refused")
            except SystemExit as refusal:
                assert "not a proof-strength worktree" in str(refusal), refusal
            assert (repo / "src/m.rs").read_text() == "// uncommitted\n"
        assert worktree_owned(STATE / "wt") and worktree_owned(CACHE_STATE / "wt") and not worktree_owned(repo)
        owner_marker(repo).touch()
        assert worktree_owned(repo)

    # Concurrent shards share baseline.json, report.json, and the derived
    # configs: a write replaces the file whole, so a reader that opened the
    # previous version still reads it complete, never a truncated one.
    with tempfile.TemporaryDirectory() as scratch:
        path = Path(scratch) / "baseline.json"
        write_atomic(path, '{"harnesses": {}}\n')
        with path.open(encoding="utf-8") as reader:
            write_atomic(path, '{"harnesses": {"h": {}}}\n')
            assert json.loads(reader.read()) == {"harnesses": {}}
        assert json.loads(path.read_text(encoding="utf-8")) == {"harnesses": {"h": {}}}
        assert [p.name for p in Path(scratch).iterdir()] == ["baseline.json"]

    # The floor post-filter and function scope.
    listed = [
        {"name": "a.rs:1:1: x in f", "file": "a.rs", "function": {"function_name": "f"}},
        {"name": "a.rs:2:1: y in g", "file": "a.rs", "function": {"function_name": "g"}},
        {"name": "a.rs:3:1: const", "file": "a.rs", "function": None},
        {"name": "b.rs:9:1: delete field z", "file": "b.rs", "function": {"function_name": "h"}},
    ]
    own, outside, floor = split_scope(listed, "a.rs", ())
    assert [m["name"] for m in own] == ["a.rs:1:1: x in f", "a.rs:2:1: y in g", "a.rs:3:1: const"] and floor == 1
    own, outside, floor = split_scope(listed, "a.rs", ("f",))
    assert [m["name"] for m in own] == ["a.rs:1:1: x in f"] and len(outside) == 2 and floor == 1

    # Outcome classes from canned Kani output.
    def out(*lines: str) -> list[HarnessRun]:
        return parse_kani(list(lines))

    verified = out(
        "Checking harness m::kani_proofs::h...",
        "Check 1: m::kani_proofs::h.cover.1",
        "\t - Status: SATISFIED",
        "Check 2: m::kani_proofs::h.assertion.1",
        "\t - Status: SUCCESS",
        "VERIFICATION:- SUCCESSFUL",
        "Verification Time: 1.5s",
    )
    assert verified[0].verified and abs(verified[0].seconds - 1.5) < 1e-9
    assert verified[0].covers == {"m::kani_proofs::h.cover.1": "SATISFIED"}
    covers = {"m::kani_proofs::h": {"m::kani_proofs::h.cover.1": "SATISFIED"}}
    assert classify("x", [(0, verified, "", 0)], covers).klass == "survived"
    failed = out("Checking harness m::kani_proofs::h...", "VERIFICATION:- FAILED", "Verification Time: 0.1s")
    killed = classify("x", [(0, verified, "", 0), (1, failed, "", 0)], covers)
    assert killed.klass == "killed" and killed.harness == "m::kani_proofs::h" and not killed.should_panic
    panicked = out(
        "Checking harness m::kani_proofs::p...",
        "VERIFICATION:- FAILED (encountered no panics, but at least one was expected)",
    )
    assert classify("x", [(1, panicked, "", 0)], {}).should_panic
    timed_out = out("Checking harness m::kani_proofs::h...", "CBMC timed out. You may want to rerun", "VERIFICATION:- FAILED")
    assert classify("x", [(1, timed_out, "", 0)], covers).klass == "timeout"
    assert classify("x", [(None, [], "", 0)], covers).klass == "timeout"
    later_kill = classify("x", [(1, timed_out, "", 0), (1, failed, "", 0)], covers)
    assert later_kill.klass == "killed", later_kill
    compile_error = "error[E0308]: mismatched types\nerror: could not compile `lushtext-ui`\n"
    assert classify("x", [(101, [], compile_error, 0)], covers).klass == "unviable"
    vacuous = out(
        "Checking harness m::kani_proofs::h...",
        "Check 1: m::kani_proofs::h.cover.1",
        "\t - Status: UNSATISFIABLE",
        "VERIFICATION:- SUCCESSFUL",
    )
    vacuity = classify("x", [(0, vacuous, "", 0)], covers)
    assert vacuity.klass == "vacuity" and vacuity.harness == "m::kani_proofs::h"
    try:
        classify("x", [(1, [], "no harness output", 0)], covers)
        raise AssertionError("an unexplained empty run must be an error")
    except RuntimeError:
        pass

    # Batching keeps cheap harnesses together, costly ones alone, and flags apart.
    H = KS.OracleHarness
    groups = batches([H("a", 1, "ci"), H("b", 2, "ci"), H("c", 40, "ci"), H("d", 1, "ci")], "no-such-package")
    assert [[h.name for h in g] for g in groups] == [["a", "b"], ["c"], ["d"]]

    # Reachability skip: never for a constant or a const fn.
    source = "const X: i32 = 1;\npub const fn k() -> i32 {\n    2\n}\nfn g() {}\n"
    lines = source.splitlines()
    assert mutated_token({"function": None}, lines) is None
    assert mutated_token({"function": {"function_name": "k", "span": {"start": {"line": 2}}}}, lines) is None
    assert mutated_token({"function": {"function_name": "T::g", "span": {"start": {"line": 5}}}}, lines) == "g"
    impl = {"function": {"function_name": "<impl Clone for U<'_, F>>::clone", "span": {"start": {"line": 5}}}}
    assert mutated_token(impl, lines) == "clone"

    # Shard partition: stable, disjoint, and complete.
    names = [f"m{i}" for i in range(11)]
    parts = [shard_select(list(reversed(names)), f"{k}/3") for k in range(3)]
    assert parts == [shard_select(names, f"{k}/3") for k in range(3)]
    assert set().union(*parts) == set(names) and sum(len(p) for p in parts) == len(names)

    # Resume: a finished result with the current table hash is skipped, a stale
    # hash is not, and an all-tier run re-opens a ci-tier survivor.
    with tempfile.TemporaryDirectory() as scratch:
        path = Path(scratch) / "n.json"
        assert current_result(path, "h") is None and not finished(None, "ci")
        path.write_text(json.dumps({"table_hash": "h", "class": "killed", "tier": "ci"}))
        record = current_result(path, "h")
        assert finished(record, "ci") and finished(record, "all")
        path.write_text(json.dumps({"table_hash": "h", "class": "survived", "tier": "ci"}))
        record = current_result(path, "h")
        assert finished(record, "ci") and not finished(record, "all")
        path.write_text(json.dumps({"table_hash": "stale", "class": "killed", "tier": "ci"}))
        assert current_result(path, "h") is None

    # The tests arm selects every feature package other than the mutated one.
    assert test_scope("lushtext-ui") == ["--test-workspace=true", "--cargo-arg=--package=gtk-lush-widgets"]
    assert test_scope("gtk-lush-widgets") == ["--test-workspace=true", "--cargo-arg=--package=lushtext-ui"]

    # The join refuses mismatched revisions and tool versions.
    kani = {"n": {"name": "n", "rev": "r1", "cargo_mutants_version": "cargo-mutants 27.0.0"}}
    good = [{"rev": "r1", "finished": True, "cargo_mutants_version": "cargo-mutants 27.0.0"}]
    assert join_problems(kani, good, "r1") == []
    # A test added to a module keeps its recorded results; a code edit does not.
    shipped = "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\nfn g() {}\n"
    assert production_source(shipped) == production_source(shipped.replace("fn t() {}", "fn t() {}\n    fn u() {}"))
    assert production_source(shipped) != production_source(shipped.replace("fn g() {}", "fn g() { h() }"))
    assert join_problems(kani, [{**good[0], "rev": "r2"}], "r1")
    assert join_problems(kani, [{**good[0], "cargo_mutants_version": "cargo-mutants 28.0.0"}], "r1")
    assert join_problems(kani, [{**good[0], "finished": False}], "r1")

    # Unsharded --tier all over local-tier modules is refused unless allowed.
    widget_mod = "crates/gtk-lush/widgets/src/slice_geometry.rs"
    assert unsharded_local_tier_problem([widget_mod], "all", "both", None, False) is not None
    assert unsharded_local_tier_problem([widget_mod], "all", "kani", None, False) is not None
    assert unsharded_local_tier_problem([widget_mod], "ci", "both", None, False) is None
    assert unsharded_local_tier_problem([widget_mod], "all", "tests", None, False) is None
    assert unsharded_local_tier_problem([widget_mod], "all", "kani", "1/3", False) is None
    assert unsharded_local_tier_problem([widget_mod], "all", "both", None, True) is None
    print("proof-strength self-test passed")


# --- main ---------------------------------------------------------------------


def selected_modules(module: str) -> list[str]:
    if module == "all":
        return list(KS.ORACLES)
    if module not in KS.ORACLES:
        raise SystemExit(f"proof-strength: {module} is not an oracle module; known: {', '.join(KS.ORACLES)}")
    return [module]


def unsharded_local_tier_problem(
    modules: list[str], tier: str, arm: str, shard: str | None, allow_unsharded: bool
) -> str | None:
    if tier != "all" or arm not in ("kani", "both") or shard or allow_unsharded:
        return None
    local_mods = [m for m in modules if any(h.tier == "local" for h in KS.ORACLES[m].ordered("all"))]
    if not local_mods:
        return None
    sample = ", ".join(local_mods[:3])
    more = f" (+{len(local_mods) - 3} more)" if len(local_mods) > 3 else ""
    return (
        f"proof-strength: refusing unsharded --tier all with Kani arm over local-tier module(s) "
        f"[{sample}{more}]; slow local-tier harnesses run serially per mutant and can stall for hours.\n"
        f"Use PROOF_STRENGTH_TIER=ci (default), PROOF_STRENGTH_ARM=tests (when Kani shards already passed), "
        f"sharded Kani (PROOF_STRENGTH_ARM=kani PROOF_STRENGTH_SHARD=k/n "
        f'PROOF_STRENGTH_WORKTREE="$(scripts/build-cache.sh checkout-path)/proof-strength/wt$k"), '
        f"or set PROOF_STRENGTH_ALLOW_UNSHARDED_LOCAL=1 if intentional."
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("command", nargs="?", choices=["list", "baseline", "run", "tests", "report", "measure", "clean"])
    parser.add_argument("--module", default="all")
    parser.add_argument("--tier", choices=["ci", "all"], default="ci")
    parser.add_argument("--shard")
    parser.add_argument("--arm", choices=["tests", "kani", "both"], default="both")
    parser.add_argument("--rev", default="HEAD")
    parser.add_argument("--mutant", help="run: only this mutant name")
    parser.add_argument("--markdown", help="report: also write the Markdown table here")
    parser.add_argument("--module-rev", action="append", default=[], metavar="MODULE=REV", help="report: results revision of one module")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        if args.command is None:
            return 0
    if args.command is None:
        parser.error("a command is required")
    if args.command == "clean":
        remove_worktree()
        return 0
    rev = resolve_rev(args.rev)
    modules = selected_modules(args.module)
    if args.command in ("run", "measure"):
        if problem := unsharded_local_tier_problem(
            modules,
            args.tier,
            args.arm,
            args.shard,
            os.environ.get("PROOF_STRENGTH_ALLOW_UNSHARDED_LOCAL") == "1",
        ):
            raise SystemExit(problem)
    worktree = ensure_worktree(rev)
    if args.command == "list":
        for module in modules:
            pop = population(worktree, module)
            floor = "n/a (outside the default mutation scope)" if pop.floor is None else pop.floor
            print(f"{module}: {len(pop.mutants)} mutants, floor {floor}, outside oracle scope {len(pop.outside_scope)}")
            for harness in KS.ORACLES[module].ordered(args.tier):
                print(f"  harness {harness.name} ({harness.tier}, {harness.seconds} s)")
        return 0
    if args.command in ("baseline", "measure") and args.arm in ("kani", "both"):
        baseline(worktree, rev, modules, args.tier)
    if args.command in ("run", "measure") and args.arm in ("kani", "both"):
        for module in modules:
            run_module(worktree, rev, module, args.tier, args.shard, args.mutant)
    if args.command == "tests" or (args.command == "measure" and args.arm in ("tests", "both")):
        for module in modules:
            run_tests(worktree, rev, module, args.shard)
    if args.command in ("report", "measure"):
        # A module's results may live at an earlier revision whose checked
        # module source is identical (only harness files changed since):
        # `--module-rev MODULE=REV`. The report refuses a revision whose
        # module source differs from the one listed.
        module_revs = dict(item.split("=", 1) for item in args.module_rev)
        rows = []
        for module in modules:
            module_rev = resolve_rev(module_revs.get(module, rev))
            if module_rev != rev and production_source(git("show", f"{module_rev}:{module}")) != production_source(
                git("show", f"{rev}:{module}")
            ):
                raise SystemExit(f"proof-strength: {module} differs between {module_rev[:8]} and {rev[:8]}")
            row = module_report(module_rev, module, population(worktree, module))
            row["rev"] = module_rev
            rows.append(row)
        kani_versions = {row["kani_version"] for row in rows if row.get("kani_version")}
        text = markdown(rows, rev, {"kani": ", ".join(sorted(kani_versions)) or None, "cargo_mutants": cargo_mutants_version()})
        print(text)
        if args.markdown:
            Path(args.markdown).write_text(text, encoding="utf-8")
        (RESULTS / rev).mkdir(parents=True, exist_ok=True)
        write_atomic(RESULTS / rev / "report.json", json.dumps(rows, indent=1) + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
