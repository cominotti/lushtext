#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Daily dev loop, formatting, scoped package checks, manual drills, dependency cooldowns, and release driver.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh

pin_rust() {
    python3 -I - "$1" <<'PY'
import sys, tomllib
from pathlib import Path
print(tomllib.loads(Path("scripts/tooling-pins.toml").read_text(encoding="utf-8"))["rust"][sys.argv[1]])
PY
}

collect_widget_sources() {
    shopt -s nullglob
    WIDGET_TEST_SOURCES=(crates/lushtext/tests/widget/*.rs)
    shopt -u nullglob
    if [[ ${#WIDGET_TEST_SOURCES[@]} -eq 0 ]]; then
        echo "WIDGET_TEST_SOURCES is empty: crates/lushtext/tests/widget/*.rs matched nothing, so widget-test formatting would silently do nothing" >&2
        exit 1
    fi
}

mode=${1-}
[[ -n "$mode" ]] || { echo "usage: $0 fmt | check-fmt | build-fast | test-fast | clippy-pkg | check-pkg | run | refresh-icon | clear-xdg | manual-format-upgrade | manual-palette-notes | dev-tools | install-hooks | update-deps-cooldown | release | release-bump [flags...]" >&2; exit 2; }
shift

pkg=${INVOWK_FLAG_PKG:-${PKG:-lushtext-ui}}
filter=${INVOWK_FLAG_FILTER:-${FILTER:-}}
cranelift_tc=${INVOWK_FLAG_TOOLCHAIN:-${CRANELIFT_TOOLCHAIN:-$(pin_rust cranelift_toolchain)}}
manual_mode=${INVOWK_FLAG_MODE:-newer}
format_upgrade_home=${INVOWK_FLAG_HOME:-${FORMAT_UPGRADE_TEST_HOME:-}}
palette_notes_home=${INVOWK_FLAG_HOME:-${COMMAND_PALETTE_NOTES_MANUAL_HOME:-}}
manual_query=${INVOWK_FLAG_QUERY:-${COMMAND_PALETTE_NOTES_QUERY:-palette}}
yes_flag=${YES:-}
if [[ "${INVOWK_FLAG_YES:-false}" == "true" ]]; then
    yes_flag=1
fi
dry_run=${DRY_RUN:-}
if [[ "${INVOWK_FLAG_DRY_RUN:-false}" == "true" ]]; then
    dry_run=1
fi
release_version=${INVOWK_FLAG_RELEASE_VERSION:-${VERSION:-}}
release_notes_file=${INVOWK_FLAG_RELEASE_NOTES_FILE:-${RELEASE_NOTES_FILE:-}}
bump_type=${INVOWK_FLAG_TYPE:-${TYPE:-}}
prerelease=${INVOWK_FLAG_PRERELEASE:-${PRERELEASE:-}}
promote=${PROMOTE:-}
if [[ "${INVOWK_FLAG_PROMOTE:-false}" == "true" ]]; then
    promote=1
fi
cooldown_tc=${INVOWK_FLAG_TOOLCHAIN:-${UPDATE_DEPS_COOLDOWN_TOOLCHAIN:-$(pin_rust update_deps_cooldown_toolchain)}}
cooldown_age=${INVOWK_FLAG_AGE:-${UPDATE_DEPS_COOLDOWN_AGE:-$(pin_rust update_deps_cooldown_age)}}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --pkg) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; pkg=${1-}; shift ;;
        --filter) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; filter=${1-}; shift ;;
        --toolchain) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; cranelift_tc=${1-}; cooldown_tc=${1-}; shift ;;
        --age) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; cooldown_age=${1-}; shift ;;
        --mode) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; manual_mode=${1-}; shift ;;
        --home) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; format_upgrade_home=${1-}; palette_notes_home=${1-}; shift ;;
        --query) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; manual_query=${1-}; shift ;;
        --yes) yes_flag=1; shift ;;
        --dry-run) dry_run=1; shift ;;
        --release-version) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; release_version=${1-}; shift ;;
        --release-notes-file) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; release_notes_file=${1-}; shift ;;
        --type) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; bump_type=${1-}; shift ;;
        --prerelease) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; prerelease=${1-}; shift ;;
        --promote) promote=1; shift ;;
        *) echo "unknown flag '$1' for dev-tasks.sh $mode" >&2; exit 2 ;;
    esac
done

cranelift_guard() {
    rustup component list --installed --toolchain "$cranelift_tc" 2>/dev/null | grep -q '^rustc-codegen-cranelift' || {
        echo "dev-tasks $mode needs Cranelift on $cranelift_tc. Install with:" >&2
        echo "  rustup component add rustc-codegen-cranelift-preview --toolchain $cranelift_tc" >&2
        exit 1
    }
}

case "$mode" in
    check-fmt)
        echo "Checking formatting..."
        cargo fmt --all -- --check
        collect_widget_sources
        echo "Checking widget-test formatting (outside cargo fmt's module walk)..."
        rustfmt --edition 2024 --check "${WIDGET_TEST_SOURCES[@]}"
        ;;
    fmt)
        collect_widget_sources
        cargo fmt --all
        rustfmt --edition 2024 "${WIDGET_TEST_SOURCES[@]}"
        ;;
    build-fast)
        cranelift_guard
        cache_dir=$(./scripts/build-cache.sh checkout)/cranelift
        echo "Building lushtext with Cranelift ($cranelift_tc)..."
        CARGO_TARGET_DIR="$cache_dir" CARGO_BUILD_BUILD_DIR="$cache_dir/build" \
            RUSTC_WRAPPER="" RUSTFLAGS="-Zcodegen-backend=cranelift" \
            cargo "+$cranelift_tc" build -p lushtext
        ;;
    test-fast)
        cranelift_guard
        cache_dir=$(./scripts/build-cache.sh checkout)/cranelift
        echo "Running $pkg unit tests with Cranelift ($cranelift_tc)${filter:+ matching [$filter]}..."
        runner=(test)
        if command -v cargo-nextest >/dev/null 2>&1; then
            runner=(nextest run)
        fi
        extra=()
        if [[ -n "$filter" ]]; then
            extra=(-- "$filter")
        fi
        CARGO_TARGET_DIR="$cache_dir" CARGO_BUILD_BUILD_DIR="$cache_dir/build" \
            RUSTC_WRAPPER="" RUSTFLAGS="-Zcodegen-backend=cranelift" \
            "$TEMP_SCOPE" fast-test -- cargo "+$cranelift_tc" "${runner[@]}" -p "$pkg" --lib "${extra[@]}"
        ;;
    clippy-pkg)
        echo "Running clippy on package $pkg..."
        cargo clippy -p "$pkg" --all-targets --all-features -- -D warnings
        ;;
    check-pkg)
        "$0" check-fmt
        "$0" clippy-pkg --pkg "$pkg"
        ;;
    run)
        echo "Building LushText (debug)..."
        cargo build
        echo "Running LushText..."
        LUSHTEXT_DEV_RUN_FORCE_RESTART=1 ./scripts/run-dev-app.sh
        ;;
    refresh-icon)
        echo "Regenerating LushText app icon assets..."
        rsvg-convert -w 32 -h 32 data/icons/dev.cominotti.lushtext.svg -o data/icons/hicolor/32x32/apps/dev.cominotti.lushtext.png
        rsvg-convert -w 64 -h 64 data/icons/dev.cominotti.lushtext.svg -o data/icons/hicolor/64x64/apps/dev.cominotti.lushtext.png
        rsvg-convert -w 128 -h 128 data/icons/dev.cominotti.lushtext.svg -o data/icons/hicolor/128x128/apps/dev.cominotti.lushtext.png
        echo "Building LushText (debug)..."
        cargo build
        echo "Refreshing the LushText GNOME Shell dock icon..."
        LUSHTEXT_DEV_RUN_FORCE_RESTART=1 LUSHTEXT_DEV_RUN_TERMINATE_STALE=1 ./scripts/run-dev-app.sh
        ;;
    clear-xdg)
        DRY_RUN="$dry_run" \
            INCLUDE_FLATPAK="${INCLUDE_FLATPAK:-}" \
            RESET_GSETTINGS="${RESET_GSETTINGS:-}" \
            ALLOW_RUNNING="${ALLOW_RUNNING:-}" \
            ASSUME_YES="$yes_flag" \
            ./scripts/clear-lushtext-xdg.sh
        ;;
    manual-format-upgrade)
        case "$manual_mode" in
            newer)
                cargo build
                FORMAT_UPGRADE_TEST_HOME="$format_upgrade_home" \
                    FORMAT_UPGRADE_TEST_VERSION="${FORMAT_UPGRADE_TEST_VERSION:-999}" \
                    bash ./scripts/run-format-upgrade-manual-test.sh newer
                ;;
            older)
                echo "Building LushText with manual format-upgrade fixtures..."
                cargo build -p lushtext --features manual-format-upgrade-fixtures
                FORMAT_UPGRADE_TEST_HOME="$format_upgrade_home" \
                    FORMAT_UPGRADE_TEST_VERSION=0 \
                    bash ./scripts/run-format-upgrade-manual-test.sh older
                ;;
            *)
                echo "unknown manual-format-upgrade mode '$manual_mode' (expected newer or older)" >&2
                exit 2
                ;;
        esac
        ;;
    manual-palette-notes)
        cargo build
        COMMAND_PALETTE_NOTES_MANUAL_HOME="$palette_notes_home" \
            COMMAND_PALETTE_NOTES_QUERY="$manual_query" \
            bash ./scripts/run-command-palette-notes-manual-test.sh
        ;;
    dev-tools)
        ./scripts/flatpak-tasks.sh flatpak-deps
        echo "Installing local development helper tools..."
        ./scripts/setup-dev-tools.sh
        ;;
    install-hooks)
        echo "Configuring core.hooksPath to use .githooks..."
        git config core.hooksPath .githooks
        chmod +x .githooks/pre-commit .githooks/pre-push
        echo "Git hooks installed."
        ;;
    update-deps-cooldown)
        cargo "+$cooldown_tc" --version >/dev/null 2>&1 || {
            echo "update-deps-cooldown: needs the Rust $cooldown_tc toolchain (registry.global-min-publish-age is stable from cargo 1.100); install it with: rustup toolchain install $cooldown_tc --profile minimal" >&2
            exit 1
        }
        echo "1/5 cargo update under a $cooldown_age publish-age cooldown, MSRV fallback"
        CARGO_REGISTRY_GLOBAL_MIN_PUBLISH_AGE="$cooldown_age" \
            CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback \
            cargo "+$cooldown_tc" update
        echo "2/5 cargo hakari generate"
        cargo hakari generate
        echo "3/5 flatpak cargo-sources"
        ./scripts/flatpak-tasks.sh cargo-sources
        echo "4/5 the refreshed graph builds on the pinned toolchain"
        cargo +1.98.0 check --workspace --all-targets --all-features --locked
        echo "5/5 the whole dependency policy"
        cargo deny check advisories bans sources licenses
        ;;
    release)
        [[ -n "$release_version" ]] || { echo "release-version is required. Usage: invowk cmd release --release-version v0.2.0 --release-notes-file release-notes.md" >&2; exit 2; }
        if [[ -n "$release_notes_file" ]]; then
            export RELEASE_NOTES_FILE="$release_notes_file"
        fi
        ./scripts/release.sh tag "$release_version" "$yes_flag" "$dry_run"
        ;;
    release-bump)
        [[ -n "$bump_type" ]] || { echo "type is required (major, minor, or patch). Usage: invowk cmd release bump --type minor" >&2; exit 2; }
        if [[ -n "$release_notes_file" ]]; then
            export RELEASE_NOTES_FILE="$release_notes_file"
        fi
        ./scripts/release.sh bump "$bump_type" "$prerelease" "$promote" "$yes_flag" "$dry_run"
        ;;
    *)
        echo "unknown dev-tasks mode '$mode'" >&2
        exit 2
        ;;
esac
