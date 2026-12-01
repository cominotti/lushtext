#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Aggregate and per-rule policy audits (replacing Makefile check-policy* targets).

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh
FLATPAK_MANIFEST=build-aux/dev.cominotti.lushtext.Flatpak.json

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
        build-cache-helpers)
            echo "Checking the build-cache helpers..."
            run_shellcheck scripts/build-cache.sh scripts/test-address-space-runner.sh scripts/rustc-passthrough.sh scripts/run-mutants.sh scripts/test-git-hooks.sh .githooks/pre-commit .githooks/pre-push
            ./scripts/build-cache.sh --self-test
            ./scripts/build-cache.sh audit
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/mutants-mirror.py --self-test
            ./scripts/test-address-space-runner.sh --self-test
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/precommit-scope.py --self-test
            ./scripts/run-mutants.sh --self-test
            ;;
        precommit-scope)
            echo "Checking the pre-commit scope allowlist and git hooks..."
            PYTHONDONTWRITEBYTECODE=1 python3 -B ./scripts/precommit-scope.py check-includes
            ./scripts/test-git-hooks.sh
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
            ./scripts/check-agent-docs.sh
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
                scripts/formal-evaluation.sh scripts/run-miri.sh
            ;;
        *)
            echo "unknown policy check: $name" >&2
            exit 2
            ;;
    esac
}

run_suite() {
    local check
    for check in "$@"; do
        run_one "$check"
    done
}

mode=${1-}
case "$mode" in
    full)
        run_suite \
            invowkfile \
            filesystem-boundary hexagonal-boundaries domain-value-types error-contracts \
            idiomatic-state arc-safety rust-ast-policy temp-scope rustc-frontend-threads \
            flatpak-install-origin flatpak-source-tree agent-helpers build-cache-helpers \
            precommit-scope python-hygiene hakari session-hygiene \
            cargo-public-api-install settings-writes font-zoom-registration \
            signal-connections thresholds responsiveness-lane kani-shards miri-lane \
            widget-shards gtk-axioms blueprint automation-docs flatpak-permissions \
            end-user-smoke-workflow workflow-timeouts flatpak-ci-builds \
            explicit-simd workflow-boundaries accessibility-policy \
            visual-proof-policy gtk-lush-policy gtk-lush-adoption-matrix \
            automation-client terminology kill-point-gating workflow-scripts \
            agent-docs
        ;;
    scripts)
        run_suite \
            invowkfile \
            filesystem-boundary hexagonal-boundaries domain-value-types error-contracts \
            idiomatic-state arc-safety temp-scope rustc-frontend-threads \
            flatpak-install-origin flatpak-source-tree agent-helpers build-cache-helpers \
            precommit-scope python-hygiene session-hygiene \
            cargo-public-api-install settings-writes font-zoom-registration \
            signal-connections thresholds responsiveness-lane kani-shards miri-lane \
            widget-shards gtk-axioms ui-template-contract automation-docs \
            flatpak-permissions end-user-smoke-workflow workflow-timeouts \
            flatpak-ci-builds explicit-simd workflow-boundaries \
            accessibility-policy gtk-lush-policy gtk-lush-adoption-matrix \
            automation-client terminology kill-point-gating workflow-scripts \
            agent-docs agent-skills
        echo "Checking pure-script visual-proof policy shim and CI tool installer..."
        ./scripts/check-visual-proof-policy.py --self-test --shim-only
        ./scripts/install-ci-tool.sh --self-test
        ;;
    docs)
        run_suite \
            invowkfile \
            workflow-scripts agent-docs agent-skills workflow-timeouts \
            flatpak-ci-builds precommit-scope python-hygiene terminology \
            thresholds filesystem-boundary accessibility-policy automation-docs \
            end-user-smoke-workflow workflow-boundaries gtk-axioms \
            gtk-lush-policy gtk-lush-adoption-matrix
        ;;
    only)
        shift
        [[ $# -ge 1 ]] || { echo "usage: $0 only <check-name> [args...]" >&2; exit 2; }
        run_one "$@"
        ;;
    *)
        echo "usage: $0 full | scripts | docs | only <check-name> [args...]" >&2
        exit 2
        ;;
esac
