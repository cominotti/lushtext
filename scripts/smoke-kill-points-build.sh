#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Build the crash-kill-points smoke victim binary in its isolated target dir.
# scripts/check-kill-point-gating.sh requires the crash-kill-points feature flag to
# appear only on the single build line below.

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

SMOKE_TARGET_DIR=${SMOKE_TARGET_DIR:-target/smoke}
SMOKE_PROFILE_DEBUG=${SMOKE_PROFILE_DEBUG:-0}

echo "Building the crash-kill-points smoke binary..."
mkdir -p "$(dirname -- "$SMOKE_TARGET_DIR")"
exec 9>"${SMOKE_TARGET_DIR}.lock"
flock 9
CARGO_PROFILE_DEV_DEBUG="$SMOKE_PROFILE_DEBUG" cargo build -p lushtext --features crash-kill-points --target-dir "$SMOKE_TARGET_DIR" && \
    install -Dm755 "$SMOKE_TARGET_DIR/debug/lushtext" "target/crash-kill-points/debug/lushtext"
