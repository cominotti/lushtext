#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Aggregate and per-rule policy audits (replacing Makefile check-policy* targets).

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh
FLATPAK_MANIFEST=build-aux/dev.cominotti.lushtext.Flatpak.json

resolve_policy_jobs() {
    local raw="${LUSHTEXT_POLICY_JOBS:-4}"
    if ! [[ "$raw" =~ ^[1-9][0-9]*$ ]]; then
        echo "check-policy: invalid LUSHTEXT_POLICY_JOBS='$raw' (expected positive integer)" >&2
        exit 2
    fi
    POLICY_JOBS=$raw
}

resolve_policy_jobs
POLICY_TMP_ROOT=""
POLICY_COORD_PID=""
POLICY_PIDS=()

cleanup_policy_tmp() {
    local pid
    if [[ -n "${POLICY_COORD_PID:-}" ]]; then
        pkill -TERM -P "$POLICY_COORD_PID" 2>/dev/null || true
        kill -TERM "$POLICY_COORD_PID" 2>/dev/null || true
        wait "$POLICY_COORD_PID" 2>/dev/null || true
        POLICY_COORD_PID=""
    fi
    if (( ${#POLICY_PIDS[@]} > 0 )); then
        for pid in "${POLICY_PIDS[@]}"; do
            pkill -TERM -P "$pid" 2>/dev/null || true
            kill -TERM "$pid" 2>/dev/null || true
        done
        for pid in "${POLICY_PIDS[@]}"; do
            wait "$pid" 2>/dev/null || true
        done
    fi
    POLICY_PIDS=()
    if [[ -n "$POLICY_TMP_ROOT" && -d "$POLICY_TMP_ROOT" ]]; then
        rm -rf -- "$POLICY_TMP_ROOT"
    fi
    POLICY_TMP_ROOT=""
}

on_policy_signal() {
    local sig_rc=$1
    cleanup_policy_tmp
    exit "$sig_rc"
}

run_shellcheck() {
    if command -v shellcheck >/dev/null 2>&1; then
        shellcheck -x "$@"
    else
        echo "shellcheck not installed; skipping the lint half"
    fi
}

run_one() {
    local name=$1
    shift || true
    case "$name" in
        filesystem-boundary)
            echo "Checking filesystem boundary policy..."
            ./scripts/check-filesystem-boundary.sh --self-test
            ;;
        hexagonal-boundaries)
            echo "Checking hexagonal crate boundaries..."
            python3 ./scripts/check-hexagonal-boundaries.py --self-test
            python3 ./scripts/check-hexagonal-boundaries.py
            ;;
        domain-value-types)
            echo "Checking domain value types..."
            python3 ./scripts/check-domain-value-types.py --self-test
            python3 ./scripts/check-domain-value-types.py
            ;;
        error-contracts)
            echo "Checking typed error contracts..." >&2
            python3 ./scripts/check-error-contracts.py --self-test
            python3 ./scripts/check-error-contracts.py
            ;;
        idiomatic-state)
            echo "Checking idiomatic state machines and C-ism ceilings..."
            python3 ./scripts/check-idiomatic-state.py --self-test
            python3 ./scripts/check-idiomatic-state.py
            ;;
        arc-safety)
            echo "Checking Two-Zone Arc safety and cold generic-Fn ceilings..."
            python3 ./scripts/check-arc-safety.py --self-test
            python3 ./scripts/check-arc-safety.py
            ;;
        temp-scope)
            echo "Checking the temporary-file scope and the bounded warning scan..."
            run_shellcheck scripts/bounded-log-scan.sh scripts/run-widget-tests.sh
            ./scripts/run-widget-tests.sh --self-test
            ;;
        rustc-frontend-threads)
            echo "Checking the rustc front-end threads wrapper..."
            run_shellcheck scripts/rustc-frontend-threads.sh scripts/test-rustc-frontend-threads.sh
            "$TEMP_SCOPE" rustc-frontend-threads -- ./scripts/test-rustc-frontend-threads.sh
            python3 -I ./scripts/next-rustc-wrapper.py --self-test
            ;;
        flatpak-install-origin)
            echo "Testing the Flatpak install-origin guard..."
            "$TEMP_SCOPE" flatpak-install-origin -- ./scripts/test-flatpak-install-origin.sh
            ;;
        flatpak-source-tree)
            echo "Checking the Flatpak source staging..."
            run_shellcheck scripts/flatpak-source-tree.sh
            "$TEMP_SCOPE" flatpak-source-tree -- ./scripts/flatpak-source-tree.sh --self-test
            ;;
        flatpak-identity-verifier)
            echo "Testing Flatpak identity verifier..."
            "$TEMP_SCOPE" flatpak-identity-verifier -- ./scripts/test-flatpak-identity-verifier.sh
            ;;
        flatpak-deps-only)
            echo "Checking Flatpak deps-only installation flag..."
            check_flatpak_deps_only
            ;;
        agent-helpers)
            echo "Checking the shared-machine agent helpers..."
            run_shellcheck scripts/agent-locks.sh scripts/cpu-lists.sh scripts/heavy.sh scripts/measure.sh scripts/wait-for.sh scripts/with-memory-cap.sh scripts/ci-image-widget-test.sh scripts/impl-slots.sh scripts/gate-trees.sh
            ./scripts/with-memory-cap.sh --self-test
            LUSHTEXT_REFERENCE_CPUS=$(( $(sed 's/.*[-,]//' /sys/devices/system/cpu/possible) + 1 )) ./scripts/heavy.sh --self-test
            LUSHTEXT_AGENT_LOCK_HELD="shared:$$" LUSHTEXT_MEMORY_CAP_KIB=1 LUSHTEXT_ADMISSION_NOWAIT=1 ./scripts/measure.sh --self-test
            LUSHTEXT_AGENT_LOCK_HELD="exclusive:$$" ./scripts/wait-for.sh --self-test
            ./scripts/ci-image-widget-test.sh --self-test
            ./scripts/impl-slots.sh --self-test
            ./scripts/gate-trees.sh --self-test
            PYTHONDONTWRITEBYTECODE=1 python3 -I ./scripts/quiet-gate.py --self-test
            PYTHONDONTWRITEBYTECODE=1 python3 -I ./scripts/check-fast-lane.py --self-test
            ;;
        wait-for-audit)
            echo "Checking banned process-pattern wait usage..."
            ./scripts/wait-for.sh --audit-repo
            ;;
        fast-lane-audit)
            echo "Checking fast-lane exclusions against Kani harnesses and ORACLES..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-fast-lane.py --audit-repo
            ;;
        build-cache-audit)
            echo "Auditing single-helper build cache discipline..."
            ./scripts/build-cache.sh audit
            ;;
        build-cache-helpers)
            echo "Checking the build-cache helpers..."
            run_shellcheck scripts/build-cache.sh scripts/test-address-space-runner.sh scripts/rustc-passthrough.sh scripts/run-mutants.sh scripts/test-git-hooks.sh .githooks/pre-commit .githooks/pre-push
            ./scripts/build-cache.sh --self-test
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/mutants-mirror.py --self-test
            ./scripts/test-address-space-runner.sh --self-test
            ./scripts/run-mutants.sh --self-test
            ;;
        precommit-scope)
            echo "Checking the pre-commit scope allowlist invariants..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/precommit-scope.py check-includes
            ;;
        git-hooks-self-tests)
            echo "Checking pre-commit scope classifier, policy runner, and git hooks..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/precommit-scope.py --self-test
            ./scripts/test-git-hooks.sh
            ./scripts/check-policy.sh --self-test
            ;;
        python-hygiene)
            ./scripts/check-python-hygiene.sh "$@"
            ;;
        hakari)
            echo "Checking cargo-hakari unification..."
            if command -v cargo-hakari >/dev/null 2>&1; then
                cargo hakari generate --diff --quiet && cargo hakari verify
            else
                echo "cargo-hakari not installed; skipping hakari verification"
            fi
            ;;
        session-hygiene)
            echo "Checking that headless sessions start only through the session helper..."
            ./scripts/check-session-hygiene.py --self-test
            ./scripts/check-session-hygiene.py
            python3 -I ./scripts/smoke_runtime_dir.py --self-test
            ;;
        cargo-public-api-install)
            echo "Checking the cargo-public-api install script..."
            run_shellcheck scripts/install-cargo-public-api.sh
            "$TEMP_SCOPE" install-api -- ./scripts/install-cargo-public-api.sh --self-test
            ;;
        settings-writes)
            echo "Checking that GSettings writes go through the settings writer..."
            ./scripts/check-settings-writes.py --self-test
            ./scripts/check-settings-writes.py
            ;;
        font-zoom-registration)
            echo "Checking that monospace widgets follow the editor font..."
            ./scripts/check-font-zoom-registration.py --self-test
            ./scripts/check-font-zoom-registration.py
            ;;
        signal-connections)
            echo "Checking that string-named signal connections check their return type..."
            ./scripts/check-signal-connections.py --self-test
            ./scripts/check-signal-connections.py
            ;;
        thresholds)
            echo "Checking the threshold inventory..."
            ./scripts/check-threshold-kinds.py --self-test
            ./scripts/check-threshold-kinds.py
            ;;
        json-schemas)
            echo "Checking persistent v1 JSON schemas with CUE..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-json-schemas.py --self-test
            if [[ "${CHECK_POLICY_AGGREGATE:-0}" == "1" ]]; then
                PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-json-schemas.py
            else
                PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-json-schemas.py --require-cue
            fi
            ;;
        responsiveness-policy-sync)
            echo "Checking responsiveness lane constant sync with load policy..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/responsiveness-smoke-driver.py check-policy-sync
            ;;
        responsiveness-lane)
            echo "Checking responsiveness lane fixtures and derivation..."
            ./scripts/run-responsiveness-smoke.sh --self-test
            python3 ./scripts/generate-workspace-index-fixture.py --self-test
            ;;
        kani-shards)
            echo "Checking the Kani shard table..."
            ./scripts/kani-shards.py check --self-test
            ./scripts/proof-strength.py --self-test
            ;;
        miri-lane)
            echo "Checking the Miri UB driver and formal evaluation wrapper..."
            run_shellcheck scripts/run-miri.sh scripts/formal-evaluation.sh
            ./scripts/run-miri.sh --self-test
            ./scripts/formal-evaluation.sh --self-test
            ;;
        formal-models-policy)
            echo "Checking formal/models isolation and non-shipping formal-models feature gating..."
            ./scripts/formal-models.sh --check-policy
            ;;
        formal-models-lane)
            echo "Checking the formal/models concurrency driver..."
            run_shellcheck scripts/formal-models.sh
            ./scripts/formal-models.sh --self-test
            ;;
        widget-shards)
            echo "Checking the widget shard table..."
            ./scripts/widget-shards.py check --self-test
            ;;
        gtk-axioms)
            echo "Checking the GTK axiom ledger against gtk-lush-axioms..."
            ./scripts/check-gtk-axioms.py --self-test
            ./scripts/check-gtk-axioms.py
            ./scripts/run-gtk-axioms.sh --self-test
            ;;
        blueprint)
            echo "Checking Blueprint template drift and generated UI contract..."
            ./scripts/blueprint-templates.sh check
            ;;
        ui-template-contract)
            echo "Checking generated UI template contract..."
            ./scripts/blueprint-templates.sh audit
            python3 ./scripts/check-ui-template-contract.py
            ;;
        automation-docs)
            echo "Checking automation documentation..."
            ./scripts/check-automation-docs.py --self-test
            ;;
        flatpak-permissions)
            echo "Checking Flatpak filesystem permission policy..."
            ./scripts/check-flatpak-permissions.py --self-test --manifest "$FLATPAK_MANIFEST"
            ;;
        end-user-smoke-workflow)
            echo "Checking end-user smoke workflow matrix..."
            ./scripts/check-end-user-smoke-workflow.py --self-test
            python3 scripts/smoke_warning_classifiers.py --self-test
            ;;
        workflow-timeouts)
            echo "Checking GitHub Actions job timeouts..."
            ./scripts/check-workflow-timeouts.py --self-test
            ;;
        flatpak-ci-builds)
            echo "Checking CI Flatpak builds use the shared composite action..."
            ./scripts/ci-flatpak-installation.py --self-test
            ./scripts/check-flatpak-ci-builds.py --self-test
            ;;
        explicit-simd)
            echo "Checking the explicit-SIMD policy..."
            ./scripts/check-explicit-simd.py --self-test
            ;;
        workflow-boundaries)
            echo "Checking workflow readability boundaries..."
            ./scripts/check-workflow-boundaries.py --self-test
            ;;
        accessibility-policy)
            echo "Checking accessibility static policy..."
            local a11y_args=(--self-test --strict-current-tree)
            if [[ "${1-}" != "--with-runtime" ]]; then
                a11y_args+=(--static-only)
            fi
            ./scripts/check-accessibility-policy.py "${a11y_args[@]}"
            ;;
        visual-proof-policy)
            echo "Checking visual geometry proof policy..."
            ./scripts/check-visual-proof-policy.py --self-test
            ;;
        gtk-lush-policy)
            echo "Checking GTK Lush family policy..."
            ./scripts/check-gtk-lush-policy.py --self-test
            ./scripts/check-gtk-lush-policy.py
            ;;
        gtk-lush-adoption-matrix)
            echo "Checking GTK Lush adoption matrix and evidence..."
            ./scripts/check-gtk-lush-adoption.py --self-test
            ./scripts/check-gtk-lush-adoption.py
            ;;
        automation-client)
            echo "Checking automation CLI helper..."
            ./scripts/lushtext-automation.py self-test
            ;;
        terminology)
            echo "Checking workspace folder terminology..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-terminology.py --self-test
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/check-terminology.py
            ;;
        kill-point-gating)
            echo "Checking crash-kill-points gating sites..."
            ./scripts/check-kill-point-gating.sh --self-test
            ./scripts/check-kill-point-gating.sh
            ;;
        workflow-scripts)
            echo "Checking the versioned workflow scripts..."
            run_shellcheck scripts/check-workflow-scripts.sh
            ./scripts/check-workflow-scripts.sh --self-test
            ./scripts/check-workflow-scripts.sh
            ;;
        agent-docs)
            echo "Checking agent documentation..."
            if [[ "${CHECK_POLICY_AGGREGATE:-0}" == "1" ]]; then
                ./scripts/check-agent-docs.sh --no-nested-audits
            else
                ./scripts/check-agent-docs.sh
            fi
            ;;
        agent-skills)
            echo "Checking maintained agent skills..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/test-agent-topology.py
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/test-gtk-debug-config.py
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/test-validate-agent-skills.py
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/validate-agent-skills.py
            ./scripts/agent-topology.py validate
            ;;
        release-helper)
            echo "Testing release helper..."
            ./scripts/test-release.sh
            ;;
        rust-ast-policy)
            echo "Checking Rust AST policy..."
            cargo run -p lushtext-lint --locked -- --self-test --config scripts/rust-ast-policy.toml
            ;;
        invowkfile)
            echo "Checking invowkfile.cue schema, security audit, and driver shellcheck..."
            invowk validate ./invowkfile.cue
            invowk audit --severity low ./invowkfile.cue
            run_shellcheck scripts/check-python-hygiene.sh scripts/check-policy.sh \
                scripts/smoke-kill-points-build.sh scripts/smoke-ui.sh \
                scripts/check-smoke-proof.sh scripts/verify-local.sh \
                scripts/test-tasks.sh scripts/gtk-lush-tasks.sh \
                scripts/flatpak-tasks.sh scripts/mutants-bench-fuzz.sh \
                scripts/dev-tasks.sh scripts/install-ci-tool.sh \
                scripts/formal-evaluation.sh scripts/run-miri.sh \
                scripts/formal-models.sh
            ;;
        *)
            echo "unknown policy check: $name" >&2
            exit 2
            ;;
    esac
}

check_flatpak_deps_only() {
    local target=${1:-scripts/flatpak-tasks.sh}
    PYTHONDONTWRITEBYTECODE=1 python3 - "$target" <<'PY'
import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
text = path.read_text(encoding="utf-8")
match = re.search(r"run_flatpak_deps\s*\(\s*\)\s*\{(.*?)\n\}", text, re.S)
if not match:
    sys.stderr.write(f"flatpak-deps-only: missing run_flatpak_deps() in {path}\n")
    sys.exit(1)
body = match.group(1)
logical_lines: list[str] = []
cur = ""
for raw_line in body.splitlines():
    stripped = raw_line.split("#", 1)[0].rstrip()
    if stripped.endswith("\\"):
        cur += stripped[:-1] + " "
    else:
        logical_lines.append((cur + stripped).strip())
        cur = ""
if cur.strip():
    logical_lines.append(cur.strip())
has_deps_only = any(
    re.search(r"\bflatpak-builder\b", line)
    and re.search(r"(?:^|\s)--install-deps-only(?:\s|$)", line)
    for line in logical_lines
)
if not has_deps_only:
    sys.stderr.write(
        f"flatpak-deps-only: {path}::run_flatpak_deps() must invoke flatpak-builder with --install-deps-only\n"
    )
    sys.exit(1)
print(f"flatpak-deps-only: ok ({path}::run_flatpak_deps() keeps --install-deps-only)")
PY
}

run_suite() {
    local check
    for check in "$@"; do
        run_one "$check"
    done
}

run_parallel_suite() {
    resolve_policy_jobs
    local runner="${POLICY_RUNNER_FN:-run_one}"
    local checks=("$@")
    local rc=0 was_errexit=0
    [[ $- == *e* ]] && was_errexit=1

    if [[ "$POLICY_JOBS" -eq 1 || "${#checks[@]}" -le 1 ]]; then
        set +e
        (
            set -euo pipefail
            local check
            for check in "${checks[@]}"; do
                "$runner" "$check"
            done
        )
        rc=$?
        if [[ "$was_errexit" -eq 1 ]]; then
            set -e
        fi
        return "$rc"
    fi

    local total=${#checks[@]}

    # Run coordinator asynchronously so parent INT/TERM interrupts wait cleanly
    # and removes POLICY_TMP_ROOT without touching caller EXIT traps (or inside $(...)).
    POLICY_TMP_ROOT=$(mktemp -d "${TMPDIR:-/tmp}/lushtext-policy-$$-XXXXXX")
    POLICY_COORD_PID=""
    set +e
    trap 'on_policy_signal 130' INT
    trap 'on_policy_signal 143' TERM

    (
        set -euo pipefail
        local idx=0 active=0 check pid job_rc=0 failed=0 i
        POLICY_PIDS=()
        trap 'cleanup_policy_tmp' EXIT INT TERM

        for check in "${checks[@]}"; do
            (
                set -euo pipefail
                # EXIT trap preserves errexit inside multi-step `run_one()` arms.
                # shellcheck disable=SC2064 # expand POLICY_TMP_ROOT and idx when spawning worker
                trap "printf '%s\n' \"\$?\" >\"$POLICY_TMP_ROOT/$idx.rc\"" EXIT
                exec >"$POLICY_TMP_ROOT/$idx.log" 2>&1
                "$runner" "$check"
            ) &
            pid=$!
            POLICY_PIDS+=("$pid")
            idx=$((idx + 1))
            active=$((active + 1))
            if [[ "$active" -ge "$POLICY_JOBS" ]]; then
                wait -n 2>/dev/null || true
                active=$((active - 1))
            fi
        done

        for pid in "${POLICY_PIDS[@]}"; do
            wait "$pid" 2>/dev/null || true
        done
        POLICY_PIDS=()

        for ((i = 0; i < total; i++)); do
            if [[ -f "$POLICY_TMP_ROOT/$i.log" ]]; then
                cat "$POLICY_TMP_ROOT/$i.log"
            fi
            if [[ -f "$POLICY_TMP_ROOT/$i.rc" ]]; then
                job_rc=$(<"$POLICY_TMP_ROOT/$i.rc")
            else
                job_rc=1
            fi
            if [[ "$job_rc" -ne 0 ]]; then
                failed=1
            fi
        done

        exit "$failed"
    ) &
    POLICY_COORD_PID=$!
    wait "$POLICY_COORD_PID"
    rc=$?
    POLICY_COORD_PID=""
    trap - INT TERM
    cleanup_policy_tmp
    if [[ "$was_errexit" -eq 1 ]]; then
        set -e
    fi
    return "$rc"
}

run_repo_ci() {
    export CHECK_POLICY_AGGREGATE=1
    run_parallel_suite \
        settings-writes font-zoom-registration signal-connections thresholds \
        kill-point-gating terminology accessibility-policy automation-docs \
        flatpak-permissions flatpak-deps-only end-user-smoke-workflow agent-docs \
        workflow-scripts precommit-scope build-cache-audit wait-for-audit \
        fast-lane-audit responsiveness-policy-sync
}

self_test_runner() {
    set -euo pipefail
    local tmp_dir
    tmp_dir=$(mktemp -d "${TMPDIR:-/tmp}/lushtext-policy-selftest-$$-XXXXXX")
    # shellcheck disable=SC2064 # expand now so exit removes this scratch root
    trap "rm -rf '$tmp_dir'" EXIT

    local order_log="$tmp_dir/order.log"
    _stub_run_one() {
        local item=$1
        printf 'start:%s\n' "$item" >>"$order_log"
        case "$item" in
            a) sleep 0.35; echo "out:a" ;;
            b) sleep 0.35; echo "out:b" ;;
            c) sleep 0.35; echo "out:c" ;;
            d) sleep 0.35; echo "out:d" ;;
            fail-item) sleep 0.05; echo "out:fail-item"; return 1 ;;
            multi-fail) echo "out:multi-fail"; false; true ;;
            *) sleep 2 ;;
        esac
        printf 'end:%s\n' "$item" >>"$order_log"
    }

    # 1. Parallel jobs=4 preserves deterministic replay order and beats serial wall time (4 * 0.35s = 1.40s).
    local t_start_ms t_end_ms elapsed_ms out_par
    : >"$order_log"
    t_start_ms=$(python3 -c 'import time; print(int(time.monotonic()*1000))')
    out_par=$(TMPDIR="$tmp_dir" LUSHTEXT_POLICY_JOBS=4 POLICY_RUNNER_FN=_stub_run_one \
        run_parallel_suite a b c d)
    t_end_ms=$(python3 -c 'import time; print(int(time.monotonic()*1000))')
    elapsed_ms=$((t_end_ms - t_start_ms))
    [[ "$elapsed_ms" -lt 1000 ]] || { echo "check-policy self-test: LUSHTEXT_POLICY_JOBS=4 was not concurrent (${elapsed_ms}ms)" >&2; return 1; }
    [[ "$out_par" == $'out:a\nout:b\nout:c\nout:d' ]] || { echo "check-policy self-test: out-of-order replay: $out_par" >&2; return 1; }
    if compgen -G "$tmp_dir/lushtext-policy-*" >/dev/null; then
        echo "check-policy self-test: leftover temp dir after parallel success" >&2
        return 1
    fi

    # 2. Single and multi-command failures preserve errexit, replay complete logs, and clean temp dir.
    local fail_out fail_rc=0 multi_rc=0
    set +e
    fail_out=$(TMPDIR="$tmp_dir" LUSHTEXT_POLICY_JOBS=4 POLICY_RUNNER_FN=_stub_run_one \
        run_parallel_suite a fail-item c 2>&1)
    fail_rc=$?
    set -e
    [[ "$fail_rc" -ne 0 ]] || { echo "check-policy self-test: worker failure did not propagate" >&2; return 1; }
    grep -Fq "out:fail-item" <<<"$fail_out" || { echo "check-policy self-test: missing failing log" >&2; return 1; }
    grep -Fq "out:c" <<<"$fail_out" || { echo "check-policy self-test: missing trailing log after failure" >&2; return 1; }
    set +e
    TMPDIR="$tmp_dir" LUSHTEXT_POLICY_JOBS=4 POLICY_RUNNER_FN=_stub_run_one \
        run_parallel_suite a multi-fail >/dev/null 2>&1
    multi_rc=$?
    set -e
    [[ "$multi_rc" -ne 0 ]] || { echo "check-policy self-test: errexit was suppressed in parallel worker (multi-fail passed)" >&2; return 1; }
    if compgen -G "$tmp_dir/lushtext-policy-*" >/dev/null; then
        echo "check-policy self-test: leftover temp dir after parallel failure" >&2
        return 1
    fi

    # 3. Serial fallback LUSHTEXT_POLICY_JOBS=1 preserves strict sequential start/end ordering and propagates failures.
    : >"$order_log"
    TMPDIR="$tmp_dir" LUSHTEXT_POLICY_JOBS=1 POLICY_RUNNER_FN=_stub_run_one \
        run_parallel_suite a b >/dev/null
    [[ "$(<"$order_log")" == $'start:a\nend:a\nstart:b\nend:b' ]] || {
        echo "check-policy self-test: LUSHTEXT_POLICY_JOBS=1 did not serialize" >&2
        return 1
    }
    local serial_fail_rc=0
    set +e
    TMPDIR="$tmp_dir" LUSHTEXT_POLICY_JOBS=1 POLICY_RUNNER_FN=_stub_run_one \
        run_parallel_suite multi-fail a >/dev/null 2>&1
    serial_fail_rc=$?
    set -e
    [[ "$serial_fail_rc" -ne 0 ]] || { echo "check-policy self-test: LUSHTEXT_POLICY_JOBS=1 masked multi-fail" >&2; return 1; }

    # 4. Invalid LUSHTEXT_POLICY_JOBS fails closed with exit 2.
    local bad_rc=0
    (LUSHTEXT_POLICY_JOBS=0 resolve_policy_jobs) >/dev/null 2>&1 || bad_rc=$?
    [[ "$bad_rc" -eq 2 ]] || { echo "check-policy self-test: invalid jobs gave $bad_rc, expected 2" >&2; return 1; }

    # 5. SIGTERM cleans temporary directories without leaking.
    bash -c '
        source "'"$repo_root"'/scripts/check-policy.sh"
        slow_stub() { sleep 5; }
        export TMPDIR="'"$tmp_dir"'" LUSHTEXT_POLICY_JOBS=2 POLICY_RUNNER_FN=slow_stub
        run_parallel_suite x y
    ' &
    local bg_pid=$!
    local wait_i=0
    while [[ "$wait_i" -lt 40 ]]; do
        if compgen -G "$tmp_dir/lushtext-policy-*" >/dev/null; then
            break
        fi
        sleep 0.05
        wait_i=$((wait_i + 1))
    done
    kill -TERM "$bg_pid" 2>/dev/null || true
    wait "$bg_pid" 2>/dev/null || true
    if compgen -G "$tmp_dir/lushtext-policy-*" >/dev/null; then
        echo "check-policy self-test: leftover temp dir after SIGTERM" >&2
        return 1
    fi

    # 6. flatpak-deps-only accepts the live script and refuses missing --install-deps-only.
    check_flatpak_deps_only "$repo_root/scripts/flatpak-tasks.sh" >/dev/null
    local bad_flatpak="$tmp_dir/flatpak-tasks-bad.sh"
    sed 's/--install-deps-only//g' "$repo_root/scripts/flatpak-tasks.sh" >"$bad_flatpak"
    local bad_flatpak_rc=0
    check_flatpak_deps_only "$bad_flatpak" >/dev/null 2>&1 || bad_flatpak_rc=$?
    [[ "$bad_flatpak_rc" -ne 0 ]] || { echo "check-policy self-test: omitted --install-deps-only was not rejected" >&2; return 1; }
    local commented_flatpak="$tmp_dir/flatpak-tasks-commented.sh"
    sed 's/--install-deps-only/# --install-deps-only/g' "$repo_root/scripts/flatpak-tasks.sh" >"$commented_flatpak"
    local commented_flatpak_rc=0
    check_flatpak_deps_only "$commented_flatpak" >/dev/null 2>&1 || commented_flatpak_rc=$?
    [[ "$commented_flatpak_rc" -ne 0 ]] || { echo "check-policy self-test: commented-out --install-deps-only was not rejected" >&2; return 1; }

    echo "check-policy self-test: ok (J=4 concurrent ordered replay, errexit multi-fail & failure propagation, J=1 serial, invalid jobs refused, SIGTERM temp cleanup, flatpak-deps-only guard)"
}

if [[ "${BASH_SOURCE[0]}" != "$0" ]]; then
    return 0
fi

mode=${1-}
case "$mode" in
    --self-test)
        self_test_runner
        ;;
    repo)
        shift
        if [[ "${1-}" == "--ci" ]]; then
            shift
            [[ $# -eq 0 ]] || { echo "usage: $0 repo [--ci]" >&2; exit 2; }
            run_repo_ci
            exit 0
        fi
        [[ $# -eq 0 ]] || { echo "usage: $0 repo [--ci]" >&2; exit 2; }
        export CHECK_POLICY_AGGREGATE=1
        run_parallel_suite \
            invowkfile \
            filesystem-boundary domain-value-types error-contracts \
            idiomatic-state arc-safety precommit-scope python-hygiene \
            session-hygiene settings-writes font-zoom-registration \
            signal-connections thresholds json-schemas kani-shards widget-shards \
            gtk-axioms automation-docs flatpak-permissions flatpak-deps-only \
            end-user-smoke-workflow workflow-timeouts flatpak-ci-builds \
            workflow-boundaries accessibility-policy gtk-lush-policy \
            gtk-lush-adoption-matrix terminology kill-point-gating \
            workflow-scripts agent-docs build-cache-audit wait-for-audit \
            fast-lane-audit responsiveness-policy-sync formal-models-policy
        run_suite \
            rust-ast-policy hakari visual-proof-policy hexagonal-boundaries \
            explicit-simd agent-skills blueprint
        ;;
    self-tests)
        run_suite \
            temp-scope rustc-frontend-threads flatpak-install-origin \
            flatpak-source-tree flatpak-identity-verifier agent-helpers \
            build-cache-helpers git-hooks-self-tests cargo-public-api-install \
            responsiveness-lane miri-lane formal-models-lane automation-client release-helper
        ./scripts/install-ci-tool.sh --self-test
        ;;
    full)
        "$0" repo
        if python3 -B ./scripts/precommit-scope.py self-tests-needed-worktree "${SMOKE_PROOF_BASE_REF:-origin/main}"; then
            "$0" self-tests
        else
            echo "Pure app/doc diff vs ${SMOKE_PROOF_BASE_REF:-origin/main}: skipping pure tooling script --self-test suites (run 'invowk cmd check policy-self-tests' or set LUSHTEXT_FORCE_SELF_TESTS=1 to force)."
        fi
        ;;
    scripts)
        export CHECK_POLICY_AGGREGATE=1
        run_parallel_suite \
            invowkfile \
            filesystem-boundary domain-value-types error-contracts \
            idiomatic-state arc-safety precommit-scope python-hygiene \
            session-hygiene settings-writes font-zoom-registration \
            signal-connections thresholds json-schemas kani-shards widget-shards \
            gtk-axioms ui-template-contract automation-docs flatpak-permissions flatpak-deps-only \
            end-user-smoke-workflow workflow-timeouts flatpak-ci-builds \
            workflow-boundaries accessibility-policy gtk-lush-policy \
            gtk-lush-adoption-matrix terminology kill-point-gating \
            workflow-scripts agent-docs build-cache-audit wait-for-audit \
            fast-lane-audit responsiveness-policy-sync formal-models-policy
        run_suite \
            hexagonal-boundaries explicit-simd agent-skills
        export CHECK_POLICY_AGGREGATE=0
        run_suite \
            temp-scope rustc-frontend-threads flatpak-install-origin \
            flatpak-source-tree flatpak-identity-verifier agent-helpers \
            build-cache-helpers git-hooks-self-tests cargo-public-api-install \
            responsiveness-lane miri-lane formal-models-lane automation-client release-helper
        echo "Checking pure-script visual-proof policy shim and CI tool installer..."
        ./scripts/check-visual-proof-policy.py --self-test --shim-only
        ./scripts/install-ci-tool.sh --self-test
        ;;
    docs)
        export CHECK_POLICY_AGGREGATE=1
        run_parallel_suite \
            workflow-scripts agent-docs terminology thresholds \
            filesystem-boundary accessibility-policy automation-docs \
            workflow-boundaries gtk-lush-policy gtk-lush-adoption-matrix
        run_suite \
            agent-skills
        ;;
    only)
        shift
        [[ $# -ge 1 ]] || { echo "usage: $0 only <check-name> [args...]" >&2; exit 2; }
        run_one "$@"
        ;;
    *)
        echo "usage: $0 repo [--ci] | self-tests | full | scripts | docs | only <check-name> [args...] | --self-test" >&2
        exit 2
        ;;
esac
