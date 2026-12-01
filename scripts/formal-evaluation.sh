#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Reproduce the Quint vs TLA+ evaluation (docs/next/formal-verification-quint-vs-tlaplus.md),
# the Verus evaluation (docs/next/formal-verification-verus.md), and the Phase B
# complementary-lane evaluation (docs/next/formal-verification-complementary-lanes.md).
#
# LOCAL ONLY. This script is not a prerequisite of check, check-policy, test,
# kani, or end-user-smoke, and no CI workflow calls it. The models it runs
# (formal/evaluation/) are disposable evaluation models, not maintained
# properties; Kani stays the single maintained formal tool.
#
# Usage: scripts/formal-evaluation.sh --self-test
#        scripts/formal-evaluation.sh [--target] {install|t1|t2|t3|all|report-data|versions}
#        scripts/formal-evaluation.sh [--target] {verus-install|verus-versions|verus-v1|verus-v2|verus-v3|verus-drift|verus-classify|verus-all}
#        scripts/formal-evaluation.sh [--target] {esbmc-install|esbmc-versions|esbmc-check|b2-shared|b2-tasks|b2-all|asan-probe|phase-b-all}
#        scripts/formal-evaluation.sh measure NAME pass|violation -- CMD...
#        scripts/formal-evaluation.sh tla-measure NAME pass|violation -- CMD...
#        scripts/formal-evaluation.sh verus-measure NAME pass|violation -- CMD...
#        scripts/formal-evaluation.sh b-measure NAME pass|violation -- CMD...
#
# Every checker target wraps each build and each solver/checker run in its own
# `scripts/heavy.sh --mem <cap>` call so ESBMC, Java/TLC/Apalache, Quint, Verus,
# Stateright, Loom and ASan probes enter host memory admission under
# user-lushtext-heavy.slice rather than competing uncapped in the toolbox
# cgroup. Never wrap the multi-check aggregate targets in one outer heavy.sh.
#
# Environment:
#   FORMAL_EVAL_TIMEOUT        seconds per check (default 1800, 30 minutes)
#   FORMAL_EVAL_MEM_MB         process-tree RSS ceiling in MiB (default 14336,
#                              2 GiB under heavy.sh's 16G scope)
#   FORMAL_EVAL_ESBMC_TIMEOUT  seconds per ESBMC check (default 180)
#   FORMAL_EVAL_ESBMC_MEMLIMIT ESBMC self-abort limit (default ${MEM_MB}m)
#   FORMAL_EVAL_T2_DEPTHS      space-separated K8 depths for t2 (default "6 8")
#   FORMAL_EVAL_DIR            tools and runs root (default build/formal-evaluation)
#   FORMAL_EVAL_WORKERS        bounded TLC worker threads, 1..4 (default 1; "auto"
#                              and values > 4 are refused to bound JVM memory/CPU).
#                              A value other than 1 suffixes run names with -wN.
#   VERUS_RELEASE              Verus release for verus-* (default the one the report
#                              records; the newest rolling one for re-verification)
#   VERUS_DRIFT_REV            commit verus-drift compares the copies against
#                              (default the commit they were copied from)
#   FORMAL_EVAL_HEAVY_MEM      heavy.sh --mem cap for each check and build
#                              (default 16G; keep FORMAL_EVAL_MEM_MB >= 2 GiB below)
#   FORMAL_EVAL_OBLIGATION     for a verus-measure run expecting `violation`: a
#                              regular expression the failing obligation must match,
#                              so a different failure is not counted as the named one
#
# Requires bash 5 (EPOCHREALTIME), curl, sha256sum, setsid, ps, npm/node, java;
# for verus-*: unzip, rustup, git, patch, rustfmt.
set -euo pipefail

REPO_ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
EVAL_DIR="${FORMAL_EVAL_DIR:-$REPO_ROOT/build/formal-evaluation}"
TOOLS="$EVAL_DIR/tools"
RUNS="$EVAL_DIR/runs"
MODELS="$REPO_ROOT/formal/evaluation"

# Versions resolved on 2026-09-24 (see the report's "Tool versions" section).
QUINT_VERSION=0.32.0
APALACHE_VERSION=0.62.2
# Quint 0.32.0 cannot drive Apalache >= 0.59 (its gRPC config shape changed);
# this is the newest release Quint still drives.
APALACHE_FOR_QUINT_VERSION=0.58.3
TLA_TOOLS_VERSION=1.7.4
declare -A SHA256=(
  [tla2tools.jar]=936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88
  [apalache-0.62.2.tgz]=765f610537281a0f25b8c30f2554f19523e2859c824e80e62276653ee23c10e2
  [apalache-0.58.3.tgz]=ba622db9538aebf942cc7a7815f942a6b2b419012707e16dfdc25a73ff95d0a5
  [esbmc-linux.zip]=6ca6ea531ce680924145fd3058fc3a22a8485153dea0ccd7e4a213cf59da230a
)

TIMEOUT=${FORMAL_EVAL_TIMEOUT:-1800}
MEM_MB=${FORMAL_EVAL_MEM_MB:-14336}
WORKERS=${FORMAL_EVAL_WORKERS:-1}
# TLC and Apalache JVM heap: three quarters of the tree ceiling, always bounded.
TLC_HEAP_MB=$((MEM_MB * 3 / 4))

QUINT="$TOOLS/quint/node_modules/.bin/quint"
TLA_JAR="$TOOLS/tlc/tla2tools.jar"
APALACHE="$TOOLS/apalache/apalache-$APALACHE_VERSION/bin/apalache-mc"
export QUINT_HOME="$TOOLS/quint-home"
TLC_CONFIG="$RUNS/tlc-config.json"

# The checker command prefixes every tier shares, so their flags and JVM heap
# caps cannot drift between tiers.
TLC=(java -XX:+UseParallelGC "-Xmx${TLC_HEAP_MB}m" -cp "$TLA_JAR" tlc2.TLC -workers "$WORKERS")
QUINT_TLC=("$QUINT" verify --backend tlc --tlc-config "$TLC_CONFIG"
  --apalache-version "$APALACHE_FOR_QUINT_VERSION" --verbosity 3)
JVM_HEAP_ENV=(env "JVM_ARGS=-Xmx${TLC_HEAP_MB}m" "JAVA_OPTS=-Xmx${TLC_HEAP_MB}m" "JAVA_TOOL_OPTIONS=-Xmx${TLC_HEAP_MB}m")

die() {
  echo "formal-evaluation: $*" >&2
  exit 1
}

validate_eval_budgets() {
  [[ $WORKERS =~ ^[1-4]$ ]] ||
    die "FORMAL_EVAL_WORKERS must be an integer 1..4 (got '$WORKERS'; 'auto' and unconstrained worker counts are disallowed)"
  [[ $MEM_MB =~ ^[0-9]+$ && $MEM_MB -gt 0 ]] ||
    die "FORMAL_EVAL_MEM_MB must be a positive integer (got '$MEM_MB')"
  [[ $TIMEOUT =~ ^[0-9]+$ && $TIMEOUT -gt 0 ]] ||
    die "FORMAL_EVAL_TIMEOUT must be a positive integer (got '$TIMEOUT')"
}

require_tools() {
  local missing=()
  [[ -x $QUINT ]] || missing+=("quint $QUINT_VERSION")
  [[ -f $TLA_JAR ]] || missing+=("tla2tools.jar $TLA_TOOLS_VERSION")
  [[ -x $APALACHE ]] || missing+=("apalache $APALACHE_VERSION")
  [[ -d $QUINT_HOME/apalache-dist-$APALACHE_FOR_QUINT_VERSION ]] || missing+=("apalache $APALACHE_FOR_QUINT_VERSION (for quint)")
  command -v java >/dev/null || missing+=("java (17 or newer)")
  command -v node >/dev/null || missing+=("node (20 or newer)")
  if ((${#missing[@]})); then
    echo "formal-evaluation: missing tools: ${missing[*]}" >&2
    echo "Run: invowk cmd formal eval --target install  (or: scripts/formal-evaluation.sh install)" >&2
    exit 2
  fi
}

fetch() { # url dest -- downloads beside dest, so an interrupted fetch never
  # leaves a partial file under the name the skip-if-present checks test.
  curl -fsSL --retry 3 -o "$2.part" "$1"
  mv -f "$2.part" "$2"
}

verify_sha() { # file name
  local want=${SHA256[$2]} got
  got=$(sha256sum "$1" | cut -d' ' -f1)
  [[ $got == "$want" ]] || die "checksum mismatch for $2: $got (expected $want)"
}

install_apalache() { # version
  local version=$1 archive
  [[ -x $TOOLS/apalache/apalache-$version/bin/apalache-mc ]] && return 0
  archive="$TOOLS/apalache/apalache-$version.tgz"
  fetch "https://github.com/apalache-mc/apalache/releases/download/v$version/apalache-$version.tgz" "$archive"
  verify_sha "$archive" "apalache-$version.tgz"
  tar -xzf "$archive" -C "$TOOLS/apalache"
  rm -f "$archive"
}

cmd_install() {
  command -v npm >/dev/null || die "npm (Node 20 or newer) is required"
  command -v java >/dev/null || die "java (17 or newer) is required"
  mkdir -p "$TOOLS/tlc" "$TOOLS/apalache" "$QUINT_HOME/apalache-dist-$APALACHE_FOR_QUINT_VERSION"
  local start=$SECONDS
  if [[ ! -x $QUINT || $("$QUINT" --version) != "$QUINT_VERSION" ]]; then
    npm install --silent --no-fund --no-audit --prefix "$TOOLS/quint" "@informalsystems/quint@$QUINT_VERSION"
  fi
  if [[ ! -f $TLA_JAR ]]; then
    fetch "https://github.com/tlaplus/tlaplus/releases/download/v$TLA_TOOLS_VERSION/tla2tools.jar" "$TLA_JAR"
  fi
  verify_sha "$TLA_JAR" tla2tools.jar
  install_apalache "$APALACHE_VERSION"
  install_apalache "$APALACHE_FOR_QUINT_VERSION"
  # Quint looks for $QUINT_HOME/apalache-dist-<version>/apalache; point it at
  # the verified archive instead of letting it download its default (0.56.1).
  ln -sfn "../../apalache/apalache-$APALACHE_FOR_QUINT_VERSION" \
    "$QUINT_HOME/apalache-dist-$APALACHE_FOR_QUINT_VERSION/apalache"
  # The first simulator run downloads Quint's Rust evaluator into QUINT_HOME.
  "${HEAVY[@]}" "$QUINT" run --max-samples 1 --max-steps 1 "$MODELS/quint/move_rename.qnt" >/dev/null
  echo "installed in $((SECONDS - start)) s; $(du -sh "$TOOLS" | cut -f1) under $TOOLS"
  cmd_versions
}

cmd_versions() {
  require_tools
  echo "quint $("$QUINT" --version)"
  local evaluator
  for evaluator in "$QUINT_HOME"/rust-evaluator-*; do
    echo "quint rust evaluator ${evaluator##*/rust-evaluator-}"
  done
  echo "apalache $("$APALACHE" version 2>/dev/null | tail -n 1)"
  echo "apalache for quint $APALACHE_FOR_QUINT_VERSION"
  echo "tlc $(java -Xmx256m -cp "$TLA_JAR" tlc2.TLC 2>&1 | sed -n 's/^TLC2 Version \(.*\)/\1/p' | head -n 1)"
  echo "java $(java -version 2>&1 | head -n 1)"
  echo "node $(node --version)"
}

# measure NAME EXPECT -- CMD...
# Run CMD in its own session, sample the whole tree's RSS once a second, kill
# it at TIMEOUT or MEM_MB, and record wall time, peak tree RSS, the exit
# status, and whether the outcome matched EXPECT (pass | violation).
measure() {
  (($# >= 4)) && [[ $3 == -- && $2 =~ ^(pass|violation|rlimit|build-error\([0-9]+\))$ ]] ||
    die "usage: measure NAME pass|violation -- CMD..."
  local name=$1 expect=$2
  shift 3
  if [[ -z ${LUSHTEXT_MEMORY_CAP_KIB:-} && ${CI:-false} != true && ${FORMAL_EVAL_ALLOW_UNCAPPED:-0} != 1 ]]; then
    die "measure ($name) must run inside scripts/heavy.sh (LUSHTEXT_MEMORY_CAP_KIB is unset)"
  fi
  [[ $WORKERS == 1 ]] || name+="-w$WORKERS"
  local dir="$RUNS/$name"
  mkdir -p "$dir"
  printf '%q ' "$@" >"$dir/command.txt"
  local start now peak=0 rss status=0 reason=finished tick=0 load_start load_end
  load_start=$(cut -d' ' -f1-3 /proc/loadavg | tr ' ' /)
  start=${EPOCHREALTIME/[.,]/}
  (cd "$dir" && exec setsid "$@" >"$dir/output.txt" 2>&1) &
  # The subshell is not a process-group leader (no job control here), so
  # setsid(1) calls setsid() in place: the checker's session and process group
  # ids are both its pid.
  local pid=$!
  trap 'kill -KILL -- "-$pid" 2>/dev/null; exit 130' INT TERM
  # Liveness is polled every 0.1 s so the recorded wall time is not rounded up
  # to the sampling second; RSS is sampled on every tenth tick.
  while kill -0 "$pid" 2>/dev/null; do
    if ((tick++ % 10 == 0)); then
      # ps fails once the session is gone; with pipefail that used to end the
      # whole script under `set -e` for a command that exits before a sample.
      rss=$(ps -o rss= -s "$pid" 2>/dev/null | awk '{s+=$1} END {print int(s / 1024)}') || rss=0
      ((rss > peak)) && peak=$rss
      if ((peak > MEM_MB)); then
        reason=memory-ceiling
        kill -KILL -- "-$pid" 2>/dev/null || true
        break
      fi
    fi
    now=${EPOCHREALTIME/[.,]/}
    if (((now - start) / 1000000 > TIMEOUT)); then
      reason=timeout
      kill -TERM -- "-$pid" 2>/dev/null || true
      sleep 2
      kill -KILL -- "-$pid" 2>/dev/null || true
      break
    fi
    sleep 0.1
  done
  wait "$pid" || status=$?
  now=${EPOCHREALTIME/[.,]/}
  trap - INT TERM
  # A server the tool spawned may outlive it; the group is ours to stop.
  kill -TERM -- "-$pid" 2>/dev/null || true
  load_end=$(cut -d' ' -f1-3 /proc/loadavg | tr ' ' /)
  local tenths=$(((now - start + 50000) / 100000)) outcome verdict=unexpected states
  outcome=$(classify "$dir/output.txt" "$status" "$reason")
  [[ $outcome == "$expect" ]] && verdict=expected
  states=$(sed -n -e 's/.* \([0-9,]*\) distinct states found.*/\1/p' -e 's/^unique_states=\([0-9]*\)$/\1/p' "$dir/output.txt" | tail -n 1 | tr -d ,)
  # The 1/5/15-minute load at start and end: a time taken at a 1-minute load
  # of 4 or more is a cost figure, never a verdict.
  printf '%s\t%s\t%s\t%s\t%d.%d\t%s\t%s\t%s\t%s\t%s\n' "$name" "$expect" "$outcome" "$verdict" \
    $((tenths / 10)) $((tenths % 10)) "$peak" "${states:--}" "$reason" "$load_start" "$load_end" |
    tee -a "$RUNS/results.tsv"
  [[ $verdict == expected ]]
}

classify() { # output status reason
  local out=$1 status=$2 reason=$3 verus
  # cargo verus prints one results line per verified crate (vstd included on a
  # cold build): sum them.
  verus=$(sed -n 's/^verification results:: \([0-9]*\) verified, \([0-9]*\) errors.*/\1 \2/p' "$out" |
    awk '{v += $1; e += $2} END {if (NR) print v, e}')
  if [[ $reason != finished ]]; then
    echo "$reason"
  elif grep -qiE '^error: .*resource limit \(rlimit\) exceeded' "$out"; then
    # A resource stop is never a refutation, whatever else failed.
    echo rlimit
  elif [[ -n $verus ]]; then
    classify_verus "$out" "$status" "$verus"
  elif grep -qE '^error(\[E[0-9]+\])?: ' "$out"; then
    # A Verus build error (no verification results line) is never a refutation.
    printf '%s\n' "build-error($status)"
  elif grep -qE '^VERIFICATION:- (FAILED|SUCCESSFUL)' "$out"; then
    # A scratch Kani run (the evaluation's Kani-first attempts).
    if grep -q '^VERIFICATION:- FAILED' "$out"; then echo violation; elif ((status == 0)); then echo pass; else printf '%s\n' "error($status)"; fi
  elif grep -qE 'ERROR: AddressSanitizer:|ERROR: LeakSanitizer:|verdict=VIOLATED|VERIFICATION FAILED|is violated|was violated|were violated|\[violation\]|Found [0-9]+ error|found a counterexample|Invariant violated|failed [0-9]+ test|[0-9]+ failing|: VIOLATED' "$out"; then
    echo violation
  elif grep -qE 'No error has been found|\[ok\] No violation found|NoError|[0-9]+ passing|^wall_seconds=|VERIFICATION SUCCESSFUL|verdict=HOLDS|test result: ok\.|"verdict":"holds"|^OK: ' "$out" && ((status == 0)); then
    echo pass
  else
    # A classification value on stdout for the caller, not a diagnostic.
    printf '%s\n' "error($status)"
  fi
}

classify_verus() { # output status "verified errors"
  local out=$1 status=$2 errors=${3#* }
  if ((errors == 0)); then
    ((status == 0)) && echo pass || printf '%s\n' "error($status)"
  elif grep -qE '^error: (postcondition not satisfied|assertion failed|invariant not satisfied|precondition not satisfied|invariant not satisfied (before|at end of) loop)' "$out"; then
    # A named obligation failed. With FORMAL_EVAL_OBLIGATION set, it must be
    # the obligation the run expects, read from the failure's context lines.
    if [[ -n ${FORMAL_EVAL_OBLIGATION:-} ]] && ! grep -qE "$FORMAL_EVAL_OBLIGATION" "$out"; then
      echo violation-other
    else
      echo violation
    fi
  else
    printf '%s\n' "verus-error($errors)"
  fi
}

prepare() { # tools present, runs directory, and Quint's TLC runtime config
  require_tools
  mkdir -p "$RUNS"
  printf '{"workers": "%s", "maxHeap": "-Xmx%dm"}\n' "$WORKERS" "$TLC_HEAP_MB" >"$TLC_CONFIG"
}

run_tla_measure() { # name expect -- cmd...
  validate_eval_budgets
  "${HEAVY[@]}" env FORMAL_EVAL_TIMEOUT="$TIMEOUT" FORMAL_EVAL_MEM_MB="$MEM_MB" \
    FORMAL_EVAL_WORKERS="$WORKERS" "$0" tla-measure "$@"
}

cmd_t1() {
  validate_eval_budgets
  prepare
  local q="$MODELS/quint/write_protocol.qnt" mr="$MODELS/quint/move_rename.qnt"
  local t="$MODELS/tlaplus" ok=0
  # Quint: simulator, Apalache (through Quint), TLC (through Quint).
  run_tla_measure t1-quint-sim-production pass -- "$QUINT" run "$q" --invariant safety --max-steps 20 --max-samples 200000 || ok=1
  run_tla_measure t1-quint-sim-mutant violation -- "$QUINT" run "$q" --init initSkipsTempSync --invariant runWriteAssertions --max-steps 20 --max-samples 200000 || ok=1
  run_tla_measure t1-quint-apalache-production pass -- "${JVM_HEAP_ENV[@]}" "$QUINT" verify "$q" --apalache-version "$APALACHE_FOR_QUINT_VERSION" --max-steps 17 --invariant safety || ok=1
  run_tla_measure t1-quint-apalache-mutant violation -- "${JVM_HEAP_ENV[@]}" "$QUINT" verify "$q" --apalache-version "$APALACHE_FOR_QUINT_VERSION" --init initSkipsTempSync --max-steps 17 --invariant runWriteAssertions || ok=1
  run_tla_measure t1-quint-tlc-production pass -- "${QUINT_TLC[@]}" "$q" --invariant safety || ok=1
  run_tla_measure t1-quint-tlc-mutant violation -- "${QUINT_TLC[@]}" "$q" --init initSkipsTempSync --invariant runWriteAssertions || ok=1
  run_tla_measure t1-quint-tlc-liveness-fair pass -- "${QUINT_TLC[@]}" "$q" --temporal eventuallyTerminalFair || ok=1
  run_tla_measure t1-quint-tlc-liveness-unfair violation -- "${QUINT_TLC[@]}" "$q" --temporal eventuallyTerminal || ok=1
  run_tla_measure t1-quint-tlc-move-rename pass -- "${QUINT_TLC[@]}" "$mr" --invariant safety || ok=1
  # TLA+ (PlusCal): TLC, and Apalache on the annotated wrapper.
  run_tla_measure t1-tlc-production pass -- "${TLC[@]}" -config "$t/WriteProtocol.cfg" "$t/WriteProtocol.tla" || ok=1
  run_tla_measure t1-tlc-mutant violation -- "${TLC[@]}" -config "$t/WriteProtocolSkipsTempSync.cfg" "$t/WriteProtocol.tla" || ok=1
  run_tla_measure t1-tlc-liveness-unfair violation -- "${TLC[@]}" -config "$t/WriteProtocolNoFairness.cfg" "$t/WriteProtocol.tla" || ok=1
  run_tla_measure t1-tlc-move-rename pass -- "${TLC[@]}" -config "$t/MoveRename.cfg" "$t/MoveRename.tla" || ok=1
  run_tla_measure t1-apalache-tla-production pass -- "${JVM_HEAP_ENV[@]}" "$APALACHE" check --cinit=CInitProduction --init=Init --next=Next --inv=Safety --length=17 "$t/MC_WriteProtocolApalache.tla" || ok=1
  run_tla_measure t1-apalache-tla-mutant violation -- "${JVM_HEAP_ENV[@]}" "$APALACHE" check --cinit=CInitMutant --init=Init --next=Next --inv=RunWriteAssertions --length=17 "$t/MC_WriteProtocolApalache.tla" || ok=1
  return $ok
}

cmd_t2() {
  validate_eval_budgets
  prepare
  local q="$MODELS/quint/journal.qnt" t="$MODELS/tlaplus" ok=0 depth
  run_tla_measure t2-quint-test-k8-traces pass -- "$QUINT" test "$q" --main k8_traces || ok=1
  run_tla_measure t2-quint-tlc-k3-8 pass -- "${QUINT_TLC[@]}" "$q" --main k3_8 --invariant invariants || ok=1
  run_tla_measure t2-tlc-k3-8 pass -- "${TLC[@]}" -config "$t/Journal_k3_8.cfg" "$t/Journal.tla" || ok=1
  for depth in ${FORMAL_EVAL_T2_DEPTHS:-6 8}; do
    run_tla_measure "t2-quint-tlc-k8-$depth" violation -- "${QUINT_TLC[@]}" "$q" --main "k8_$depth" --invariant invariants || ok=1
    run_tla_measure "t2-tlc-k8-$depth" violation -- "${TLC[@]}" -config "$t/Journal_k8_$depth.cfg" "$t/Journal.tla" || ok=1
  done
  return $ok
}

cmd_t3() {
  validate_eval_budgets
  prepare
  local q="$MODELS/quint/data_dir_lock.qnt" t="$MODELS/tlaplus" ok=0 cfg base name expect args
  for cfg in "$t"/DataDirLock_*.cfg; do
    base=$(basename "$cfg" .cfg)
    expect=$(sed -n 's/^\\\* expect: \(pass\|violation\)$/\1/p' "$cfg")
    [[ -n $expect ]] || die "$cfg has no '\\* expect: pass|violation' header"
    run_tla_measure "t3-tlc-${base#DataDirLock_}" "$expect" -- "${TLC[@]}" -config "$cfg" "$t/DataDirLock.tla" || ok=1
  done
  while IFS='|' read -r name expect args; do
    [[ -z $name || $name == \#* ]] && continue
    # shellcheck disable=SC2086 # the argument list is word-split on purpose
    run_tla_measure "t3-quint-$name" "$expect" -- "${QUINT_TLC[@]}" "$q" $args || ok=1
  done <"$MODELS/quint/data_dir_lock.checks"
  return $ok
}

cmd_report_data() {
  [[ -f $RUNS/results.tsv ]] || die "no results yet under $RUNS"
  echo "| run | expected | outcome | wall (s) | peak tree RSS (MiB) | distinct states | end | load at start | load at end |"
  echo "|---|---|---|---|---|---|---|---|---|"
  awk -F'\t' '{printf "| %s | %s | %s | %s | %s | %s | %s | %s | %s |\n", $1, $2, $3, $5, $6, $7, $8, ($9 == "" ? "-" : $9), ($10 == "" ? "-" : $10)}' "$RUNS/results.tsv"
}

# --- Verus (evaluate-verus-for-unbounded-proofs) ------------------------------
#
# Versions resolved on 2026-11-15 (see docs/next/formal-verification-verus.md,
# "Versions"). The latest non-rolling release is the default; the rolling one
# is the newest release, used for the re-verification before the report.
VERUS_RELEASE=${VERUS_RELEASE:-0.2026.11.02.8bf68ee}
declare -A VERUS_SHA256=(
  [0.2026.11.02.8bf68ee]=f3a0119292df8855e4435da8130bee1873b0e6a60c306accf81a08ea687bba3c
  [0.2026.11.05.31e44e6]=4e0ab2a689645144d82e57a50190dad0bcd5524533e9c1f9f4062846deab3732
)
# The vstd each release's `cargo verus new` pins: a crates.io version for a
# non-rolling release, a git revision for a rolling one. A vstd from another
# release does not build ("unrecognized verifier attribute"), so verus_check
# rewrites the copy's dependency for the selected release.
declare -A VERUS_VSTD=(
  [0.2026.11.02.8bf68ee]='"=0.0.0-2026-11-01-0251"'
  [0.2026.11.05.31e44e6]='{ git = "https://github.com/verus-lang/verus.git", rev = "31e44e600408242839ff456e84550e9f849344e3" }'
)
declare -A VERUS_TAG=(
  [0.2026.11.02.8bf68ee]=release/0.2026.11.02.8bf68ee
  [0.2026.11.05.31e44e6]=release/rolling/0.2026.11.05.31e44e6
)
VERUS_HOME="$TOOLS/verus-$VERUS_RELEASE"
VERUS_RUSTUP_HOME="$TOOLS/verus-rustup"
VERUS_CARGO_HOME="$TOOLS/verus-cargo"
VERUS_MODELS="$MODELS/verus"
# The commit every copy under formal/evaluation/verus/proofs/ was taken from.
VERUS_COPY_REV=85758eaf8fb8190439719dd6926a5b2b3ed21fb0
VERUS_DRIFT_REV=${VERUS_DRIFT_REV:-$VERUS_COPY_REV}
VERUS_THREADS=16
# heavy.sh's memory cap per check (FORMAL_EVAL_HEAVY_MEM): 16G by default;
# FORMAL_EVAL_MEM_MB must then stay under it.
HEAVY=("$REPO_ROOT/scripts/heavy.sh" --mem "${FORMAL_EVAL_HEAVY_MEM:-16G}" --)

verus_rustc() { # the rustc the release pins, from its version.json
  sed -n 's/.*"toolchain": "\([0-9.]*\)-.*/\1/p' "$VERUS_HOME/version.json"
}

require_verus() {
  local missing=()
  [[ -x $VERUS_HOME/verus && -x $VERUS_HOME/cargo-verus ]] || missing+=("verus $VERUS_RELEASE")
  [[ -x $VERUS_HOME/z3 ]] || missing+=("z3 (bundled with verus $VERUS_RELEASE)")
  if [[ -f $VERUS_HOME/version.json ]] &&
    ! [[ -d $VERUS_RUSTUP_HOME/toolchains/$(verus_rustc)-x86_64-unknown-linux-gnu ]]; then
    missing+=("rustc $(verus_rustc) under $VERUS_RUSTUP_HOME")
  fi
  if ((${#missing[@]})); then
    echo "formal-evaluation: missing tools: ${missing[*]}" >&2
    echo "Run: scripts/formal-evaluation.sh verus-install   (or: invowk cmd kani formal-eval --target verus-install)" >&2
    exit 2
  fi
}

# Run CMD with Verus's toolchain, selected explicitly (never by
# rust-toolchain.toml lookup), with the private rustup and cargo homes.
verus_env() {
  env RUSTUP_HOME="$VERUS_RUSTUP_HOME" CARGO_HOME="$VERUS_CARGO_HOME" \
    RUSTUP_TOOLCHAIN="$(verus_rustc)" PATH="$VERUS_HOME:$PATH" "$@"
}

# Run CMD with the repository's own pinned toolchain.
workspace_env() {
  env RUSTUP_TOOLCHAIN="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$REPO_ROOT/rust-toolchain.toml")" "$@"
}

cmd_verus_install() {
  local tag=${VERUS_TAG[$VERUS_RELEASE]:-} want=${VERUS_SHA256[$VERUS_RELEASE]:-}
  [[ -n $tag && -n $want ]] || die "no recorded tag and checksum for verus $VERUS_RELEASE"
  command -v unzip >/dev/null || die "unzip is required"
  command -v rustup >/dev/null || die "rustup is required (it installs Verus's rustc into $VERUS_RUSTUP_HOME)"
  mkdir -p "$TOOLS"
  local start=$SECONDS zip="$TOOLS/verus-$VERUS_RELEASE-x86-linux.zip" unpack got
  if [[ ! -x $VERUS_HOME/verus ]]; then
    fetch "https://github.com/verus-lang/verus/releases/download/${tag//\//%2F}/verus-$VERUS_RELEASE-x86-linux.zip" "$zip"
    got=$(sha256sum "$zip" | cut -d' ' -f1)
    [[ $got == "$want" ]] || die "checksum mismatch for verus $VERUS_RELEASE: $got (expected $want)"
    echo "downloaded $(stat -c %s "$zip") bytes in $((SECONDS - start)) s"
    unpack=$(mktemp -d "$TOOLS/verus-unpack.XXXXXX")
    unzip -q "$zip" -d "$unpack"
    rm -rf "$VERUS_HOME"
    mv "$unpack/verus-x86-linux" "$VERUS_HOME"
    rm -rf "$unpack" "$zip"
  fi
  # The 0.2026.09.06 release shipped without z3 (verus-lang/verus#2914).
  [[ -x $VERUS_HOME/z3 ]] || die "verus $VERUS_RELEASE has no bundled z3 (verus-lang/verus#2914)"
  RUSTUP_HOME="$VERUS_RUSTUP_HOME" CARGO_HOME="$VERUS_CARGO_HOME" \
    rustup toolchain install "$(verus_rustc)" --profile minimal --no-self-update
  echo "installed in $((SECONDS - start)) s; $(du -sh "$VERUS_HOME" | cut -f1) under $VERUS_HOME," \
    "$(du -sh "$VERUS_RUSTUP_HOME" | cut -f1) under $VERUS_RUSTUP_HOME"
  cmd_verus_versions
}

cmd_verus_versions() {
  require_verus
  verus_env verus --version | sed -n 's/^ *Version: /verus /p'
  echo "verus commit $(sed -n 's/.*"commit": "\(.*\)".*/\1/p' "$VERUS_HOME/version.json")"
  echo "verus rustc $(verus_env rustc --version)"
  "$VERUS_HOME/z3" --version
  echo "vstd ${VERUS_VSTD[$VERUS_RELEASE]:-unrecorded}"
  echo "workspace rustc $(workspace_env rustc --version)"
}

# One Verus check, in its own heavy.sh call, measured with the evaluation's
# ceilings: verus_check NAME EXPECT DIR [VERUS-ARGS...]. DIR is a copy of
# proofs/ (a mutant's) or proofs/ itself. `cargo verus focus` is the subcommand
# partial verification (`--verify-module`) requires; it forwards the Verus
# arguments to the root crate only, so vstd is not re-verified.
verus_check() {
  local name=$1 expect=$2 dir=$3
  shift 3
  # Cargo (through cargo-verus) skips a crate whose contents it has already
  # checked, which would report no verification at all; neither touching the
  # sources nor a fresh copy at the same path changes that. So the copy's root
  # module gets a unique trailing comment, and its dependencies (vstd) stay
  # cached in the shared target directory.
  # The copy keeps proofs/ beside table/, which src/bin/table.rs includes.
  local fresh="$EVAL_DIR/verus-checks/$name"
  rm -rf "$fresh"
  mkdir -p "$fresh/proofs"
  cp -r "$dir/." "$fresh/proofs/"
  cp -r "$VERUS_MODELS/table" "$fresh/"
  printf '\n// verus check %s %s\n' "$name" "${EPOCHREALTIME/[.,]/}" >>"$fresh/proofs/src/lib.rs"
  local vstd=${VERUS_VSTD[$VERUS_RELEASE]:-}
  [[ -n $vstd ]] || die "no recorded vstd for verus $VERUS_RELEASE"
  VSTD=$vstd awk '/^vstd = / {print "vstd = " ENVIRON["VSTD"]; next} {print}' \
    "$fresh/proofs/Cargo.toml" >"$fresh/proofs/Cargo.toml.new"
  mv "$fresh/proofs/Cargo.toml.new" "$fresh/proofs/Cargo.toml"
  dir=$fresh/proofs
  "${HEAVY[@]}" "$0" verus-measure "$name" "$expect" -- \
    env RUSTUP_HOME="$VERUS_RUSTUP_HOME" CARGO_HOME="$VERUS_CARGO_HOME" \
    RUSTUP_TOOLCHAIN="$(verus_rustc)" PATH="$VERUS_HOME:$PATH" \
    CARGO_TARGET_DIR="$EVAL_DIR/target-verus" \
    cargo-verus verus focus --manifest-path "$dir/Cargo.toml" --lib -- \
    --num-threads "$VERUS_THREADS" --time "$@"
}

# A copy of proofs/ with MUTANT.patch applied, for one mutant check.
mutant_tree() { # mutant -> prints the directory
  local mutant=$1 dir="$EVAL_DIR/verus-mutants/$1"
  rm -rf "$dir"
  mkdir -p "$dir/proofs"
  cp -r "$VERUS_MODELS/proofs/." "$dir/proofs/"
  cp -r "$VERUS_MODELS/table" "$dir/"
  patch -s -p1 -d "$dir/proofs" <"$VERUS_MODELS/mutants/$mutant.patch" ||
    die "mutant $mutant no longer applies"
  printf '%s\n' "$dir/proofs"
}

# Each mutants/*.patch names, on `# module:` and `# obligation:` header lines,
# the module it verifies and the obligation that must fail.
verus_mutants() { # prefix
  local patch mutant module obligation ok=0
  for patch in "$VERUS_MODELS/mutants/$1"*.patch; do
    [[ -e $patch ]] || continue
    mutant=$(basename "$patch" .patch)
    module=$(sed -n 's/^# module: //p' "$patch")
    obligation=$(sed -n 's/^# obligation: //p' "$patch")
    [[ -n $module && -n $obligation ]] || die "$patch lacks a '# module:' or '# obligation:' header"
    FORMAL_EVAL_OBLIGATION=$obligation verus_check "$mutant" violation "$(mutant_tree "$mutant")" \
      --verify-module "$module" || ok=1
  done
  return $ok
}

cmd_verus_v1() {
  require_verus
  local ok=0
  verus_check "verus-$VERUS_RELEASE-v1" pass "$VERUS_MODELS/proofs" --verify-module preview_width || ok=1
  verus_mutants v1- || ok=1
  return $ok
}

# classify on a resource stop and on a build error, so neither is ever read
# as a proof or a refutation (task 1.4): a nonlinear goal under a tiny rlimit,
# and a copy that does not compile.
cmd_verus_classify() {
  require_verus
  local ok=0
  verus_check "verus-classify-rlimit" rlimit "$(mutant_tree classify-rlimit)" --verify-module preview_width || ok=1
  verus_check "verus-classify-build-error" "build-error(101)" "$(mutant_tree classify-build-error)" \
    --verify-module preview_width || ok=1
  return $ok
}

# V2 (the unbounded journal invariant) and V3 (L1 from every reachable state)
# were not completed: V2 stopped after scoping (report §5) and the maintainer
# closed both unattempted on 2026-11-15 (report §13). The targets stay so a
# revisit on one of the report's triggers has a home: each verifies its module
# once proofs/src/ has it, and says so plainly until then.
verus_target_module() { # target module
  local target=$1 module=$2
  require_verus
  if [[ ! -f $VERUS_MODELS/proofs/src/$module.rs ]]; then
    echo "formal-evaluation: $target: proofs/src/$module.rs does not exist; $target was closed unattempted" \
      "(maintainer decision 2026-11-15; docs/next/formal-verification-verus.md §5, §6, §13). Nothing to verify." >&2
    return 0
  fi
  local ok=0
  verus_check "verus-$VERUS_RELEASE-$target" pass "$VERUS_MODELS/proofs" --verify-module "$module" || ok=1
  verus_mutants "$target-" || ok=1
  return $ok
}

cmd_verus_v2() { verus_target_module v2 journal_model; }

cmd_verus_v3() { verus_target_module v3 journal_liveness; }

# Print FUNCTION's text from FILE at REV: the item from its signature line to
# the first line that is exactly `}`. Fails unless the signature occurs once.
extract_fn() { # rev file signature-regex
  local text count
  text=$(git -C "$REPO_ROOT" show "$1:$2") || die "cannot read $2 at $1"
  count=$(grep -cE "$3" <<<"$text" || true)
  ((count == 1)) || die "drift: '$3' occurs $count times in $2 at $1 (expected once)"
  # The pattern goes through the environment: `awk -v` would eat its escapes.
  RE=$3 awk '$0 ~ ENVIRON["RE"] {on = 1} on {print} on && /^}$/ {exit}' <<<"$text"
}

extract_const() { # rev file name
  local text count
  text=$(git -C "$REPO_ROOT" show "$1:$2") || die "cannot read $2 at $1"
  count=$(grep -cE "const $3: " <<<"$text" || true)
  ((count == 1)) || die "drift: const $3 occurs $count times in $2 at $1 (expected once)"
  grep -E "const $3: " <<<"$text"
}

# The copy's text of a function kept with the production body: the
# `#[verus_spec(...)]` attribute removed, and nothing else.
copy_fn_without_spec() { # file signature-regex
  RE=$2 awk '
    /^#\[verus_spec/ {skip = 1}
    skip && /^\)\]$/ {skip = 0; next}
    skip {next}
    $0 ~ ENVIRON["RE"] {on = 1}
    on {print}
    on && /^}$/ {exit}' "$1"
}

cmd_verus_drift() {
  require_verus
  local dir="$EVAL_DIR/verus-drift" rev policy="crates/lushtext-ui/src/ui/markdown_preview/policy.rs"
  local sig='^pub\(crate\) fn clamped_preview_width\(' tree ok=0 copy="$VERUS_MODELS/proofs"
  # VERUS_DRIFT_MUTANT=<mutants/NAME.patch> checks a deliberately changed copy
  # instead: the failing-first proof that the exchange sees a one-line change.
  [[ -z ${VERUS_DRIFT_MUTANT:-} ]] || copy=$(mutant_tree "$VERUS_DRIFT_MUTANT")
  rev=$(git -C "$REPO_ROOT" rev-parse "$VERUS_DRIFT_REV^{commit}") || die "unknown revision $VERUS_DRIFT_REV"
  mkdir -p "$dir" "$RUNS"
  # 1. The integer functions, extracted from the revision.
  {
    extract_const "$rev" "$policy" PREVIEW_MIN_WIDTH_SP
    extract_const "$rev" "$policy" PREVIEW_MAX_WIDTH_DIVISOR
    extract_fn "$rev" "$policy" "$sig"
  } >"$dir/extracted.rs"
  # 2. Text identity where the copy keeps the production body.
  extract_fn "$rev" "$policy" "$sig" | sed 's/^pub(crate) fn/pub fn/' | rustfmt --edition 2024 --emit stdout >"$dir/production-body.rs"
  copy_fn_without_spec "$copy/src/preview_width.rs" '^pub fn clamped_preview_width\(' |
    rustfmt --edition 2024 --emit stdout >"$dir/copy-body.rs"
  if diff -u "$dir/production-body.rs" "$dir/copy-body.rs"; then
    echo "drift: clamped_preview_width body identical to $rev (rustfmt-normalised)"
  else
    echo "drift: clamped_preview_width body differs from $rev" >&2
    ok=1
  fi
  # 3. The production table, in a detached scratch worktree at the revision,
  # with the workspace's own toolchain.
  tree="$dir/tree-${rev:0:12}"
  if [[ ! -d $tree ]]; then
    git -C "$REPO_ROOT" worktree add --detach "$tree" "$rev" >/dev/null
  fi
  mkdir -p "$tree/formal/evaluation/verus"
  rm -rf "$tree/formal/evaluation/verus/drift" "$tree/formal/evaluation/verus/table"
  cp -r "$VERUS_MODELS/drift" "$VERUS_MODELS/table" "$tree/formal/evaluation/verus/"
  # Resolve exactly the dependency versions production builds with at the
  # revision: a fresh resolution picks newer gtk-rs patch releases, which do
  # not build lushtext-core at older revisions.
  cp "$tree/Cargo.lock" "$tree/formal/evaluation/verus/drift/Cargo.lock"
  local built=0
  "${HEAVY[@]}" env VERUS_DRIFT_EXTRACTED="$dir/extracted.rs" CARGO_TARGET_DIR="$EVAL_DIR/target-verus-drift" \
    RUSTUP_TOOLCHAIN="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$tree/rust-toolchain.toml")" \
    cargo run --quiet --release --manifest-path "$tree/formal/evaluation/verus/drift/Cargo.toml" \
    >"$dir/production.tsv" || built=1
  [[ $rev != "$VERUS_COPY_REV" ]] || cp "$tree/formal/evaluation/verus/drift/Cargo.lock" "$VERUS_MODELS/drift/"
  git -C "$REPO_ROOT" worktree remove --force "$tree"
  ((built == 0)) || die "the production table did not build or run"
  # 4. The copy's table, built by `cargo verus build` with Verus's toolchain
  # (verification itself is the verus-v1/v2/v3 targets' job).
  "${HEAVY[@]}" env RUSTUP_HOME="$VERUS_RUSTUP_HOME" CARGO_HOME="$VERUS_CARGO_HOME" \
    RUSTUP_TOOLCHAIN="$(verus_rustc)" PATH="$VERUS_HOME:$PATH" CARGO_TARGET_DIR="$EVAL_DIR/target-verus" \
    cargo-verus verus build --manifest-path "$copy/Cargo.toml" --release --bin table -- \
    --no-verify >"$dir/copy-build.log" 2>&1 ||
    { cat "$dir/copy-build.log" >&2; die "the copy's table did not build"; }
  "$EVAL_DIR/target-verus/release/table" >"$dir/copy.tsv"
  # 5. The exchange.
  if diff -u "$dir/production.tsv" "$dir/copy.tsv" >"$dir/table.diff"; then
    echo "drift: $(wc -l <"$dir/copy.tsv") table lines identical to $rev"
  else
    echo "drift: the copy's table differs from $rev ($dir/table.diff):" >&2
    head -n 40 "$dir/table.diff" >&2
    ok=1
  fi
  printf '%s\t%s\t%s\t%s\n' "verus-drift" "$rev" "${VERUS_DRIFT_MUTANT:-copy}" \
    "$( ((ok == 0)) && echo pass || echo drift)" | tee -a "$RUNS/drift.tsv"
  return $ok
}

# --- Phase B (evaluate-complementary-verification-lanes) ----------------------

ESBMC_VERSION=8.8
ESBMC_URL="https://github.com/esbmc/esbmc/releases/download/v${ESBMC_VERSION}/esbmc-linux.zip"
ESBMC_HOME="$TOOLS/esbmc"
ESBMC_BIN="$ESBMC_HOME/bin/esbmc"
ESBMC_GOTO_DIR="$EVAL_DIR/esbmc-goto"
ESBMC_TIMEOUT=${FORMAL_EVAL_ESBMC_TIMEOUT:-180}
ESBMC_MEM_MB=${FORMAL_EVAL_ESBMC_MEM_MB:-$((MEM_MB > 14336 ? 14336 : MEM_MB))}
ESBMC_MEMLIMIT=${FORMAL_EVAL_ESBMC_MEMLIMIT:-${ESBMC_MEM_MB}m}

require_esbmc() {
  local missing=()
  [[ -x $ESBMC_BIN ]] || missing+=("esbmc $ESBMC_VERSION")
  command -v cargo-kani >/dev/null || missing+=("cargo-kani")
  if ((${#missing[@]})); then
    echo "formal-evaluation: missing tools: ${missing[*]}" >&2
    echo "Run: invowk cmd formal eval --target esbmc-install  (or: scripts/formal-evaluation.sh esbmc-install)" >&2
    exit 2
  fi
}

cmd_esbmc_install() {
  command -v unzip >/dev/null || die "unzip is required"
  mkdir -p "$TOOLS"
  local start=$SECONDS zip="$TOOLS/esbmc-linux.zip" unpack
  if [[ ! -x $ESBMC_BIN ]]; then
    if [[ ! -f $zip ]]; then
      fetch "$ESBMC_URL" "$zip"
    fi
    verify_sha "$zip" esbmc-linux.zip
    unpack=$(mktemp -d "$TOOLS/esbmc-unpack.XXXXXX")
    unzip -q "$zip" -d "$unpack"
    rm -rf "$ESBMC_HOME"
    mv "$unpack/release" "$ESBMC_HOME"
    rm -rf "$unpack"
  fi
  echo "installed in $((SECONDS - start)) s; $(du -sh "$ESBMC_HOME" | cut -f1) under $ESBMC_HOME"
  cmd_esbmc_versions
}

cmd_esbmc_versions() {
  require_esbmc
  echo "esbmc $("$ESBMC_BIN" --version 2>&1)"
  echo "esbmc archive $ESBMC_URL (sha256 ${SHA256[esbmc-linux.zip]})"
  echo "kani $(cargo kani --version 2>&1 | tr '\n' ' ')"
}

esbmc_run_harness() { # name expect substring [extra-esbmc-args...]
  validate_eval_budgets
  local name=$1 expect=$2 substr=$3
  shift 3
  local out func
  out=$(find "$ESBMC_GOTO_DIR/build" -type f -name "*${substr}*.out" ! -name "*.symtab.out" | sort | head -n 1 || true)
  [[ -n $out ]] || die "no GOTO binary matching '$substr' under $ESBMC_GOTO_DIR/build"
  local sym
  sym=$(basename "$out" .out)
  func="_${sym#*__}"
  "${HEAVY[@]}" env FORMAL_EVAL_TIMEOUT="$ESBMC_TIMEOUT" FORMAL_EVAL_MEM_MB="$ESBMC_MEM_MB" \
    "$0" b-measure "$name" "$expect" -- \
    "$ESBMC_BIN" --binary --ignore-property-class reachability_check --ignore-property-class cover \
    --memlimit "$ESBMC_MEMLIMIT" --timeout "${ESBMC_TIMEOUT}s" \
    --function "$func" "$@" "$out"
}

cmd_esbmc_check() {
  require_esbmc
  mkdir -p "$ESBMC_GOTO_DIR/build" "$RUNS"
  local ok=0

  # Emit Kani 0.68.0 GOTO binaries for widgets-geometry, core-replace-protocol,
  # core-minimap-binning, core-replace-stream, and core-second-writer (settings_write_batch).
  "${HEAVY[@]}" env LUSHTEXT_RUSTC_FRONTEND_THREADS=0 \
    CARGO_BUILD_BUILD_DIR="$ESBMC_GOTO_DIR/build" \
    cargo kani --only-codegen --keep-temps --target-dir "$ESBMC_GOTO_DIR" \
    -p gtk-lush-widgets \
    --harness kani_proofs::no_input_panics \
    --harness kani_proofs::whole_pixel_band_stays_inside_the_widget \
    --harness kani_proofs::resting_bin_never_requests \
    --harness kani_proofs::requests_are_at_least_epsilon \
    --harness kani_proofs::slice_lies_inside_content_on_whole_pixels \
    --harness kani_proofs::slice_covers_the_visible_intersection_on_whole_pixels \
    --harness kani_proofs::slice_containment_fails_for_general_f64 \
    --harness kani_proofs::request_landing_fails_for_general_f64 || ok=1

  "${HEAVY[@]}" env LUSHTEXT_RUSTC_FRONTEND_THREADS=0 \
    CARGO_BUILD_BUILD_DIR="$ESBMC_GOTO_DIR/build" \
    cargo kani --only-codegen --keep-temps --target-dir "$ESBMC_GOTO_DIR" \
    -p lushtext-services \
    --harness search::content_search::replace::protocol::kani_proofs:: \
    --harness search::content_search::replace::stream::utf8::kani_proofs:: || ok=1

  "${HEAVY[@]}" env LUSHTEXT_RUSTC_FRONTEND_THREADS=0 \
    CARGO_BUILD_BUILD_DIR="$ESBMC_GOTO_DIR/build" \
    cargo kani --only-codegen --keep-temps --target-dir "$ESBMC_GOTO_DIR" \
    -p lushtext-model \
    --harness persistence::settings_write_batch::kani_proofs:: || ok=1

  "${HEAVY[@]}" env LUSHTEXT_RUSTC_FRONTEND_THREADS=0 \
    CARGO_BUILD_BUILD_DIR="$ESBMC_GOTO_DIR/build" \
    cargo kani --only-codegen --keep-temps --target-dir "$ESBMC_GOTO_DIR" \
    -p lushtext-ui \
    --harness ui::editor_page::minimap::policy::kani_proofs::marker_rows_groups_partition_the_band_three_rows || ok=1

  # Calibration: widgets-geometry
  esbmc_run_harness b1-widgets-no-input-panics pass 15no_input_panics || ok=1
  esbmc_run_harness b1-widgets-whole-pixel-band pass 40whole_pixel_band_stays_inside_the_widget || ok=1
  esbmc_run_harness b1-widgets-resting-bin pass 26resting_bin_never_requests || ok=1
  esbmc_run_harness b1-widgets-epsilon pass 29requests_are_at_least_epsilon || ok=1
  esbmc_run_harness b1-widgets-slice-lies pass 41slice_lies_inside_content_on_whole_pixels || ok=1
  esbmc_run_harness b1-widgets-slice-covers pass 53slice_covers_the_visible_intersection_on_whole_pixels || ok=1
  esbmc_run_harness b1-widgets-slice-f64-fail violation 39slice_containment_fails_for_general_f64 || ok=1
  esbmc_run_harness b1-widgets-request-f64-fail violation 37request_landing_fails_for_general_f64 || ok=1

  # Calibration: core-replace-protocol
  esbmc_run_harness b1-replace-shrink pass 40shrink_removes_the_entry_before_the_body || ok=1
  esbmc_run_harness b1-replace-undo pass 53undo_writes_only_to_a_file_holding_the_replaced_bytes || ok=1
  esbmc_run_harness b1-replace-apply pass 43an_apply_run_keeps_every_target_recoverable || ok=1

  # CBMC-ceiling / induction probes (bounded by ESBMC_TIMEOUT)
  esbmc_run_harness b1-minimap-3row-groups pass marker_rows_groups_partition_the_band_three_rows || ok=1
  esbmc_run_harness b1-replace-stream-byte-scan pass the_byte_scan_matches_core_from_utf8 || ok=1
  esbmc_run_harness b1-replace-stream-utf8-seams pass utf8_seams_do_not_depend_on_the_chunk_size || ok=1
  esbmc_run_harness b1-settings-write-batch pass a_flush_never_drops_the_latest_value_or_re_emits_a_persisted_one --k-induction || ok=1
  return $ok
}

# --- Track B2: stateright-shared + tasks-concurrency --------------------------

cleanup_b2_scratch() {
  local scratch="$EVAL_DIR/scratch/b2-shared"
  if [[ -d $scratch ]]; then
    git -C "$REPO_ROOT" worktree remove --force "$scratch" >/dev/null 2>&1 || rm -rf -- "$scratch"
  fi
}

cmd_b2_shared() {
  local scratch="$EVAL_DIR/scratch/b2-shared"
  local pkg_src="$MODELS/stateright-shared"
  local target_dir="$EVAL_DIR/target-stateright-shared"
  local bin="$target_dir/release/lushtext-journal-stateright-shared"
  mkdir -p "$EVAL_DIR/scratch" "$RUNS"
  cleanup_b2_scratch
  trap cleanup_b2_scratch EXIT INT TERM

  git -C "$REPO_ROOT" worktree add --detach "$scratch" HEAD >/dev/null
  git -C "$scratch" apply "$pkg_src/journal_model_pub.patch" || die "journal_model_pub.patch failed to apply"
  mkdir -p "$scratch/formal/evaluation/stateright-shared"
  cp -r "$pkg_src/." "$scratch/formal/evaluation/stateright-shared/"

  "${HEAVY[@]}" env CARGO_TARGET_DIR="$target_dir" \
    cargo build --release --manifest-path "$scratch/formal/evaluation/stateright-shared/Cargo.toml"

  if [[ ! -f $pkg_src/Cargo.lock && -f $scratch/formal/evaluation/stateright-shared/Cargo.lock ]]; then
    cp "$scratch/formal/evaluation/stateright-shared/Cargo.lock" "$pkg_src/Cargo.lock"
  fi

  local ok=0
  "${HEAVY[@]}" "$0" b-measure b2-shared-l1-6 violation -- "$bin" --mode l1 --l1-steps 6 || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-shared-l1-7 pass -- "$bin" --mode l1 --l1-steps 7 || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-shared-k3-k8-6-dfs violation -- "$bin" --mode k3-k8 --max-steps 6 --threads 8 --strategy dfs --finish-when-k8 || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-shared-k3-k8-7-dfs violation -- "$bin" --mode k3-k8 --max-steps 7 --threads 8 --strategy dfs --finish-when-k8 || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-shared-single-window-8 pass -- "$bin" --mode single-window --max-steps 8 --threads 8 --strategy dfs || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-shared-two-window-7 pass -- "$bin" --mode two-window --max-steps 7 --threads 8 --strategy dfs || ok=1

  cleanup_b2_scratch
  trap - EXIT INT TERM
  return $ok
}

cmd_b2_tasks() {
  local pkg="$MODELS/tasks-concurrency"
  local target_dir="$EVAL_DIR/target-tasks-concurrency"
  local bin="$target_dir/release/gtk-lush-tasks-concurrency-eval"
  mkdir -p "$RUNS"

  "${HEAVY[@]}" env CARGO_TARGET_DIR="$target_dir" \
    cargo build --release --manifest-path "$pkg/Cargo.toml"

  local ok=0
  "${HEAVY[@]}" "$0" b-measure b2-tasks-loom pass -- \
    env CARGO_TARGET_DIR="$target_dir" \
    cargo test --release --manifest-path "$pkg/Cargo.toml" --test loom_protocol -- --nocapture || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-tasks-stateright-clean-3 pass -- \
    "$bin" --mutant none --limit 2 --spawns 3 --before-yield 2 || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-tasks-stateright-clean-5 pass -- \
    "$bin" --mutant none --limit 2 --spawns 5 --before-yield 2 || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-tasks-stateright-chained pass -- \
    "$bin" --mutant none --limit 2 --spawns 3 --before-yield 2 --chained || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-tasks-stateright-skip-unwind violation -- \
    "$bin" --mutant skip-unwind-guard --limit 2 --spawns 3 --before-yield 2 || ok=1
  "${HEAVY[@]}" "$0" b-measure b2-tasks-stateright-worker-slab violation -- \
    "$bin" --mutant worker-slab --limit 2 --spawns 3 --before-yield 2 || ok=1
  return $ok
}

# --- Track B3: ASan/LSan on C/FFI GTK boundary -------------------------------

asan_nightly_pin() {
  python3 -I - "$REPO_ROOT/scripts/tooling-pins.toml" <<'PY'
import sys, tomllib
from pathlib import Path
rust = tomllib.loads(Path(sys.argv[1]).read_text(encoding="utf-8")).get("rust", {})
pin = rust.get("miri_toolchain") or rust.get("cranelift_toolchain") or ""
if not pin:
    raise SystemExit("missing [rust].miri_toolchain / cranelift_toolchain in scripts/tooling-pins.toml")
print(pin)
PY
}

extract_test_bin() { # target-name
  python3 -I -c '
import json, sys
want = sys.argv[1].replace("-", "_")
exe = ""
for line in sys.stdin:
    try:
        msg = json.loads(line)
    except json.JSONDecodeError:
        continue
    if msg.get("reason") == "compiler-artifact" and msg.get("target", {}).get("name", "").replace("-", "_") == want and msg.get("executable"):
        exe = msg["executable"]
if not exe:
    sys.exit(f"executable for target {want!r} not found in cargo json output")
print(exe)
' "$1"
}

cmd_asan_probe() {
  command -v rustup >/dev/null || die "rustup is required"
  local nightly supp target_asan target_base ok=0
  nightly=$(asan_nightly_pin)
  supp="$MODELS/asan/lsan.supp"
  target_asan="$EVAL_DIR/target-asan"
  target_base="$EVAL_DIR/target-asan-baseline"
  mkdir -p "$EVAL_DIR/asan-oob-probe" "$RUNS"

  # Never run ASan under RLIMIT_AS / --address-space: ASan reserves ~20 TiB virtual shadow memory.
  # Wrap each build and each check inside its own heavy.sh --mem 16G call.
  cat >"$EVAL_DIR/asan-oob-probe/probe.rs" <<'EOF'
use std::alloc::{Layout, alloc, dealloc};

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| String::from("oob"));
    let layout = Layout::from_size_align(8, 1).expect("valid layout");
    unsafe {
        let ptr = alloc(layout);
        if mode == "uaf" {
            dealloc(ptr, layout);
            std::ptr::write_volatile(ptr, 0x42);
        } else {
            std::ptr::write_volatile(ptr.add(8), 0x42);
            dealloc(ptr, layout);
        }
    }
}
EOF
  "${HEAVY[@]}" rustc "+$nightly" -Z sanitizer=address -g -O \
    "$EVAL_DIR/asan-oob-probe/probe.rs" -o "$EVAL_DIR/asan-oob-probe/probe"

  "${HEAVY[@]}" "$0" b-measure b3-asan-calibration-oob violation -- \
    "$EVAL_DIR/asan-oob-probe/probe" oob || ok=1
  "${HEAVY[@]}" "$0" b-measure b3-asan-calibration-uaf violation -- \
    "$EVAL_DIR/asan-oob-probe/probe" uaf || ok=1

  # Build unsanitized gtk-lush-session once so headless-session helpers stay unsanitized.
  local session_bin
  session_bin=$("${HEAVY[@]}" env CARGO_TARGET_DIR="$target_base" \
    cargo build -p gtk-lush-proof-harness --bin gtk-lush-session --message-format=json-render-diagnostics --quiet | extract_test_bin gtk-lush-session)

  # Build baseline binaries (pinned workspace toolchain) and ASan binaries (pinned nightly).
  local ui_base_bin ui_asan_bin widget_base_bin widget_asan_bin axiom_base_bin axiom_asan_bin
  ui_base_bin=$("${HEAVY[@]}" env CARGO_TARGET_DIR="$target_base" \
    cargo test -p lushtext-ui --lib --no-run --message-format=json-render-diagnostics --quiet | extract_test_bin lushtext-ui)
  ui_asan_bin=$("${HEAVY[@]}" env -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER \
    CARGO_TARGET_DIR="$target_asan" RUSTFLAGS="-Z sanitizer=address" \
    cargo "+$nightly" test --target x86_64-unknown-linux-gnu -p lushtext-ui --lib --no-run --message-format=json-render-diagnostics --quiet | extract_test_bin lushtext-ui)

  widget_base_bin=$("${HEAVY[@]}" env CARGO_TARGET_DIR="$target_base" \
    cargo test -p lushtext --test widget --no-run --message-format=json-render-diagnostics --quiet | extract_test_bin widget)
  widget_asan_bin=$("${HEAVY[@]}" env -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER \
    CARGO_TARGET_DIR="$target_asan" RUSTFLAGS="-Z sanitizer=address" \
    cargo "+$nightly" test --target x86_64-unknown-linux-gnu -p lushtext --test widget --no-run --message-format=json-render-diagnostics --quiet | extract_test_bin widget)

  axiom_base_bin=$("${HEAVY[@]}" env CARGO_TARGET_DIR="$target_base" \
    cargo build -p gtk-lush-axioms --example sample --message-format=json-render-diagnostics --quiet | extract_test_bin sample)
  axiom_asan_bin=$("${HEAVY[@]}" env -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER \
    CARGO_TARGET_DIR="$target_asan" RUSTFLAGS="-Z sanitizer=address" \
    cargo "+$nightly" build --target x86_64-unknown-linux-gnu -p gtk-lush-axioms --example sample --message-format=json-render-diagnostics --quiet | extract_test_bin sample)

  # Target 1: responsiveness_probe watchdog GSource FFI tests
  "${HEAVY[@]}" "$0" b-measure b3-baseline-responsiveness-probe pass -- \
    "$ui_base_bin" ui::responsiveness_probe::watchdog::tests || ok=1
  "${HEAVY[@]}" "$0" b-measure b3-asan-responsiveness-probe pass -- \
    env "LSAN_OPTIONS=suppressions=$supp" \
    "$ui_asan_bin" ui::responsiveness_probe::watchdog::tests || ok=1

  # Target 2: surrounding_text widget test under headless session (LSAN/ASAN scoped to test binary only)
  "${HEAVY[@]}" "$0" b-measure b3-baseline-surrounding-text pass -- \
    env -u DISPLAY -u WAYLAND_DISPLAY \
    GTK_LUSH_SESSION_BIN="$session_bin" \
    GDK_BACKEND=wayland \
    LUSHTEXT_WIDGET_HEADLESS_RUNNER=1 \
    LUSHTEXT_WIDGET_HEADLESS_MONITOR=2560x1600 \
    "$REPO_ROOT/scripts/with-temp-scope.sh" --session-runtime widget -- \
    "$REPO_ROOT/scripts/headless-session" run --profile widget --inherit-runtime-dir --monitor 2560x1600 -- \
    "$widget_base_bin" --exact document_scale::test_surrounding_text_is_a_bounded_window_around_the_cursor || ok=1
  "${HEAVY[@]}" "$0" b-measure b3-asan-surrounding-text pass -- \
    env -u DISPLAY -u WAYLAND_DISPLAY \
    GTK_LUSH_SESSION_BIN="$session_bin" \
    GDK_BACKEND=wayland \
    LUSHTEXT_WIDGET_HEADLESS_RUNNER=1 \
    LUSHTEXT_WIDGET_HEADLESS_MONITOR=2560x1600 \
    "$REPO_ROOT/scripts/with-temp-scope.sh" --session-runtime widget -- \
    "$REPO_ROOT/scripts/headless-session" run --profile widget --inherit-runtime-dir --monitor 2560x1600 -- \
    env "LSAN_OPTIONS=suppressions=$supp" \
    "$widget_asan_bin" --exact document_scale::test_surrounding_text_is_a_bounded_window_around_the_cursor || ok=1

  # Target 3: gtk-axioms sample --axiom a37 --check under headless session
  "${HEAVY[@]}" "$0" b-measure b3-baseline-gtk-axioms-a37 pass -- \
    env -u DISPLAY -u WAYLAND_DISPLAY \
    GTK_LUSH_SESSION_BIN="$session_bin" \
    GTK_LUSH_AXIOMS_HEADLESS=1 \
    NO_AT_BRIDGE=1 \
    GTK_A11Y=test \
    ADW_DISABLE_PORTAL=1 \
    GDK_DEBUG=no-portals \
    GTK_USE_PORTAL=0 \
    GTK_IM_MODULE=gtk-im-context-simple \
    GSK_RENDERER=cairo \
    GTK_LUSH_AXIOMS_INCLUDE_SLOW=0 \
    GDK_BACKEND=wayland \
    "$REPO_ROOT/scripts/with-temp-scope.sh" --session-runtime axioms -- \
    "$REPO_ROOT/scripts/headless-session" run --profile widget --inherit-runtime-dir --monitor 1280x1024 -- \
    "$axiom_base_bin" --axiom a37 --check || ok=1
  "${HEAVY[@]}" "$0" b-measure b3-asan-gtk-axioms-a37 pass -- \
    env -u DISPLAY -u WAYLAND_DISPLAY \
    GTK_LUSH_SESSION_BIN="$session_bin" \
    GTK_LUSH_AXIOMS_HEADLESS=1 \
    NO_AT_BRIDGE=1 \
    GTK_A11Y=test \
    ADW_DISABLE_PORTAL=1 \
    GDK_DEBUG=no-portals \
    GTK_USE_PORTAL=0 \
    GTK_IM_MODULE=gtk-im-context-simple \
    GSK_RENDERER=cairo \
    GTK_LUSH_AXIOMS_INCLUDE_SLOW=0 \
    GDK_BACKEND=wayland \
    "$REPO_ROOT/scripts/with-temp-scope.sh" --session-runtime axioms -- \
    "$REPO_ROOT/scripts/headless-session" run --profile widget --inherit-runtime-dir --monitor 1280x1024 -- \
    env "LSAN_OPTIONS=suppressions=$supp" \
    "$axiom_asan_bin" --axiom a37 --check || ok=1

  return $ok
}

eval_target=
if [[ ${1:-} == --target ]]; then
  (($# >= 2)) || { echo "formal-evaluation: missing value for --target" >&2; exit 64; }
  eval_target=$2
  shift 2
  (($# == 0)) || { echo "formal-evaluation: unexpected arguments after --target: $*" >&2; exit 64; }
elif (($# == 0)); then
  eval_target=${INVOWK_FLAG_TARGET:-${FORMAL_EVAL_TARGET:-}}
  if [[ -z $eval_target && -n ${INVOWK_CMD_NAME:-} ]]; then
    eval_target=t1
  fi
fi

if [[ -n $eval_target ]]; then
  set -- "$eval_target"
fi

cmd_self_test() {
  validate_eval_budgets
  [[ ${MEM_MB} == 14336 && ${TLC_HEAP_MB} == 10752 && ${ESBMC_MEMLIMIT} == 14336m && ${ESBMC_TIMEOUT} == 180 ]] ||
    die "self-test: unexpected default ceilings (MEM_MB=$MEM_MB TLC_HEAP_MB=$TLC_HEAP_MB ESBMC_MEMLIMIT=$ESBMC_MEMLIMIT ESBMC_TIMEOUT=$ESBMC_TIMEOUT)"
  [[ " ${TLC[*]} " == *" -Xmx10752m "* ]] || die "self-test: TLC prefix missing -Xmx"
  [[ " ${JVM_HEAP_ENV[*]} " == *"JVM_ARGS=-Xmx10752m"* && " ${JVM_HEAP_ENV[*]} " == *"JAVA_TOOL_OPTIONS=-Xmx10752m"* ]] ||
    die "self-test: JVM_HEAP_ENV missing -Xmx"
  if (WORKERS=auto; validate_eval_budgets 2>/dev/null); then
    die "self-test: FORMAL_EVAL_WORKERS=auto must be rejected"
  fi
  if (WORKERS=5; validate_eval_budgets 2>/dev/null); then
    die "self-test: FORMAL_EVAL_WORKERS=5 must be rejected"
  fi
  local self_tmp status=0
  self_tmp=$(mktemp -d "${TMPDIR:-/tmp}/lushtext-formal-eval-selftest-XXXXXX")
  trap 'rm -rf -- "${self_tmp:-}"' RETURN
  env -u LUSHTEXT_MEMORY_CAP_KIB CI=false FORMAL_EVAL_ALLOW_UNCAPPED=0 FORMAL_EVAL_DIR="$self_tmp" \
    "$0" b-measure self-test pass -- true >/dev/null 2>&1 || status=$?
  ((status != 0)) || die "self-test: uncapped measure succeeded without LUSHTEXT_MEMORY_CAP_KIB"
  echo "formal-evaluation self-test: ok (MEM_MB=$MEM_MB TLC_HEAP_MB=$TLC_HEAP_MB ESBMC_MEMLIMIT=$ESBMC_MEMLIMIT WORKERS=1..4 HEAVY_ENFORCED)"
}

case ${1:-} in
  --self-test) cmd_self_test ;;
  install) cmd_install ;;
  versions) cmd_versions ;;
  t1) cmd_t1 ;;
  t2) cmd_t2 ;;
  t3) cmd_t3 ;;
  all)
    status=0
    cmd_t1 || status=1
    cmd_t2 || status=1
    cmd_t3 || status=1
    exit $status
    ;;
  report-data) cmd_report_data ;;
  verus-install) cmd_verus_install ;;
  verus-versions) cmd_verus_versions ;;
  verus-v1) cmd_verus_v1 ;;
  verus-v2) cmd_verus_v2 ;;
  verus-v3) cmd_verus_v3 ;;
  verus-drift) cmd_verus_drift ;;
  verus-classify) cmd_verus_classify ;;
  verus-all)
    status=0
    cmd_verus_drift || status=1
    cmd_verus_v1 || status=1
    cmd_verus_v2 || status=1
    cmd_verus_v3 || status=1
    exit $status
    ;;
  esbmc-install) cmd_esbmc_install ;;
  esbmc-versions) cmd_esbmc_versions ;;
  esbmc-check) cmd_esbmc_check ;;
  b2-shared) cmd_b2_shared ;;
  b2-tasks) cmd_b2_tasks ;;
  b2-all)
    status=0
    cmd_b2_shared || status=1
    cmd_b2_tasks || status=1
    exit $status
    ;;
  asan-probe) cmd_asan_probe ;;
  phase-b-all)
    status=0
    cmd_esbmc_check || status=1
    cmd_b2_shared || status=1
    cmd_b2_tasks || status=1
    cmd_asan_probe || status=1
    exit $status
    ;;
  tla-measure)
    shift
    validate_eval_budgets
    prepare
    measure "$@"
    ;;
  # The measured run verus_check / Phase B checks wrap in heavy.sh: 14336 MiB
  # RSS ceiling, no Quint/TLA+ tools required.
  verus-measure|b-measure)
    shift
    validate_eval_budgets
    mkdir -p "$RUNS"
    measure "$@"
    ;;
  # Ad-hoc measured run with the same ceilings: measure NAME EXPECT -- CMD...
  # prepare writes $TLC_CONFIG, so "${QUINT_TLC[@]}"-shaped commands work here.
  measure)
    shift
    validate_eval_budgets
    prepare
    measure "$@"
    ;;
  *)
    echo "usage: $0 {--self-test|install|versions|t1|t2|t3|all|report-data}" >&2
    echo "       $0 {verus-install|verus-versions|verus-v1|verus-v2|verus-v3|verus-drift|verus-classify|verus-all}" >&2
    echo "       $0 {esbmc-install|esbmc-versions|esbmc-check|b2-shared|b2-tasks|b2-all|asan-probe|phase-b-all}" >&2
    echo "       $0 measure NAME pass|violation -- CMD..." >&2
    echo "       $0 tla-measure NAME pass|violation -- CMD..." >&2
    echo "       $0 verus-measure NAME pass|violation -- CMD..." >&2
    echo "       $0 b-measure NAME pass|violation -- CMD..." >&2
    exit 64
    ;;
esac
