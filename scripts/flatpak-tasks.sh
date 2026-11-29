#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Packaging and repository publication lanes: Meson, Flatpak, Flathub, Cominotti Flatpak, and Snap.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

FLATPAK_MANIFEST=build-aux/dev.cominotti.lushtext.Flatpak.json

mode=${1-}
[[ -n "$mode" ]] || { echo "usage: $0 meson-build | meson-test | flatpak-deps | flatpak-build | flatpak-install | flatpak-verify-identity | cargo-sources | flathub-manifest | flathub-verify | flathub-verify-domain | flathub-test | cominotti-repo | cominotti-verify | cominotti-limits | cominotti-smoke | cominotti-test | snap-build | snap-smoke | snap-verify-identity | snap-readiness [flags...]" >&2; exit 2; }
shift

remote=${INVOWK_FLAG_REMOTE:-${FLATPAK_REMOTE:-flathub}}
remote_url=${INVOWK_FLAG_REMOTE_URL:-${FLATPAK_REMOTE_URL:-https://dl.flathub.org/repo/flathub.flatpakrepo}}
release_version=${INVOWK_FLAG_RELEASE_VERSION:-${VERSION:-}}
commit=${INVOWK_FLAG_COMMIT:-}
out_dir=${INVOWK_FLAG_OUT_DIR:-}
token=${INVOWK_FLAG_TOKEN:-${FLATHUB_VERIFICATION_TOKEN:-}}
snap_args=${INVOWK_FLAG_ARGS:-${ARGS:-}}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --remote) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; remote=${1-}; shift ;;
        --remote-url) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; remote_url=${1-}; shift ;;
        --release-version) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; release_version=${1-}; shift ;;
        --commit) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; commit=${1-}; shift ;;
        --out-dir) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; out_dir=${1-}; shift ;;
        --token) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; token=${1-}; shift ;;
        --args) [[ $# -ge 2 ]] || { echo "missing value for $1" >&2; exit 2; }; shift; snap_args=${1-}; shift ;;
        *) echo "unknown flag '$1' for flatpak-tasks.sh $mode" >&2; exit 2 ;;
    esac
done

flatpak_paths() {
    build_cache_checkout=$(./scripts/build-cache.sh checkout-path)
    state_dir=${FLATPAK_STATE_DIR:-$build_cache_checkout/flatpak-builder}
    app_dir=${FLATPAK_BUILD_DIR:-$build_cache_checkout/flatpak-app}
    source_dir=${FLATPAK_SOURCE_DIR:-$build_cache_checkout/flatpak-source}
    staged_manifest="$source_dir/tree/$FLATPAK_MANIFEST"
    builder_flags=(--disable-rofiles-fuse --force-clean --delete-build-dirs --user "--state-dir=$state_dir")
}

run_flatpak_deps() {
    flatpak_paths
    echo "Ensuring Flathub remote is available for user Flatpak builds..."
    flatpak remote-add --if-not-exists --user "$remote" "$remote_url"
    echo "Installing Flatpak runtime dependencies from $remote..."
    ./scripts/build-cache.sh checkout >/dev/null
    flatpak-builder "${builder_flags[@]}" --assumeyes "--install-deps-from=$remote" "$app_dir" "$FLATPAK_MANIFEST"
}

case "$mode" in
    meson-build)
        echo "Building with Meson..."
        meson setup _build -Dprofile=release
        meson compile -C _build
        ;;
    meson-test)
        command -v desktop-file-validate >/dev/null || { echo "desktop-file-validate is required for meson-test."; exit 1; }
        command -v appstreamcli >/dev/null || { echo "appstreamcli is required for meson-test."; exit 1; }
        meson setup _build --reconfigure -Dprofile=release
        meson compile -C _build
        tests=$(meson test -C _build --list)
        for expected in lushtext:validate-desktop-file lushtext:validate-metainfo; do
            printf '%s\n' "$tests" | grep -Fx "$expected" >/dev/null || { echo "Missing required Meson test: $expected"; exit 1; }
        done
        echo "Running Meson packaging metadata tests..."
        meson test -C _build --print-errorlogs
        ;;
    flatpak-deps)
        run_flatpak_deps
        ;;
    flatpak-build)
        run_flatpak_deps
        echo "Building Flatpak..."
        ./scripts/build-cache.sh checkout >/dev/null
        ./scripts/flatpak-source-tree.sh stage . "$source_dir" >/dev/null
        flatpak-builder "${builder_flags[@]}" "$app_dir" "$staged_manifest"
        ;;
    flatpak-install)
        run_flatpak_deps
        echo "Building and installing Flatpak..."
        ./scripts/build-cache.sh checkout >/dev/null
        ./scripts/flatpak-source-tree.sh stage . "$source_dir" >/dev/null
        repo=$(./scripts/flatpak-install-origin.sh path)
        ./scripts/flatpak-install-origin.sh install "$repo" "dev.cominotti.lushtext/$(flatpak --default-arch)/master" -- \
            flatpak-builder "${builder_flags[@]}" "--repo=$repo" "$app_dir" "$staged_manifest"
        ;;
    flatpak-verify-identity)
        echo "Verifying Flatpak desktop identity..."
        ./scripts/verify-flatpak-identity.sh
        ;;
    cargo-sources)
        echo "Generating cargo-sources.json..."
        flatpak-cargo-generator Cargo.lock -o build-aux/cargo-sources.json
        ;;
    flathub-manifest)
        [[ -n "$release_version" ]] || { echo "release-version is required. Usage: invowk cmd flathub manifest --release-version v0.2.0" >&2; exit 2; }
        commit=${commit:-${FLATHUB_MANIFEST_COMMIT:-$(git rev-parse HEAD 2>/dev/null || echo unknown)}}
        out_dir=${out_dir:-${FLATHUB_MANIFEST_OUT_DIR:-build-aux/flathub}}
        echo "Generating Flathub manifest for $release_version..."
        ./scripts/generate-flathub-manifest.sh "$release_version" "$commit" "$out_dir"
        ;;
    flathub-verify)
        out_dir=${out_dir:-${FLATHUB_MANIFEST_OUT_DIR:-build-aux/flathub}}
        echo "Verifying Flathub manifest..."
        ./scripts/verify-flathub-manifest.sh "$out_dir/dev.cominotti.lushtext.json"
        ;;
    flathub-verify-domain)
        echo "Verifying Flathub domain ownership endpoint..."
        ./scripts/verify-flathub-domain.sh "$token"
        ;;
    flathub-test)
        echo "Testing Flathub manifest generation..."
        ./scripts/test-flathub-manifest.sh
        ;;
    cominotti-repo)
        [[ -n "$release_version" ]] || { echo "release-version is required. Usage: invowk cmd cominotti-flatpak repo --release-version v0.2.0" >&2; exit 2; }
        commit=${commit:-${COMINOTTI_FLATPAK_COMMIT:-$(git rev-parse HEAD 2>/dev/null || echo unknown)}}
        out_dir=${out_dir:-${COMINOTTI_FLATPAK_OUT_DIR:-build-aux/cominotti-flatpak}}
        echo "Generating Cominotti Flatpak repository artifacts for $release_version..."
        ./scripts/generate-cominotti-flatpak-repo.sh "$release_version" "$commit" "$out_dir"
        ;;
    cominotti-verify)
        out_dir=${out_dir:-${COMINOTTI_FLATPAK_OUT_DIR:-build-aux/cominotti-flatpak}}
        echo "Verifying Cominotti Flatpak repository artifacts..."
        ./scripts/verify-cominotti-flatpak-repo.sh "$out_dir"
        ;;
    cominotti-limits)
        out_dir=${out_dir:-${COMINOTTI_FLATPAK_OUT_DIR:-build-aux/cominotti-flatpak}}
        echo "Verifying Cominotti Flatpak Cloudflare Pages limits..."
        ./scripts/verify-cominotti-pages-limits.sh "$out_dir/flatpak"
        ;;
    cominotti-smoke)
        out_dir=${out_dir:-${COMINOTTI_FLATPAK_OUT_DIR:-build-aux/cominotti-flatpak}}
        echo "Smoke-testing Cominotti Flatpak repository artifacts..."
        COMINOTTI_FLATPAK_VERIFY_INSTALL=1 ./scripts/verify-cominotti-flatpak-repo.sh "$out_dir"
        ;;
    cominotti-test)
        echo "Testing Cominotti Flatpak repository tooling..."
        ./scripts/test-cominotti-flatpak-repo.sh
        ;;
    snap-build)
        echo "Building Snap (LXD backend)..."
        snapcraft pack --use-lxd
        ;;
    snap-smoke)
        echo "Running Snap confined smoke test..."
        ./scripts/run-snap-smoke.sh
        ;;
    snap-verify-identity)
        echo "Verifying Snap identity and permissions..."
        # shellcheck disable=SC2086 # snap_args mirrors Make's $(ARGS) token expansion
        ./scripts/verify-snap-identity.sh $snap_args
        ;;
    snap-readiness)
        echo "Checking Snap Store and platform readiness..."
        ./scripts/check-snap-store-readiness.sh
        ;;
    *)
        echo "unknown flatpak-tasks mode '$mode'" >&2
        exit 2
        ;;
esac
