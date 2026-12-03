#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Bounded driver and policy checker for the isolated `formal/models/` workspace
# (`stateright-journal` and `tasks-concurrency`).

set -euo pipefail

script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd -- "$script_dir/.." && pwd)
cd "$repo_root"

TEMP_SCOPE=./scripts/with-temp-scope.sh
MEM_CAP=./scripts/with-memory-cap.sh

usage() {
    cat <<'EOF'
Usage: scripts/formal-models.sh stateright [--full] [--workers N] [--target-dir DIR]
       scripts/formal-models.sh loom [--workers N] [--target-dir DIR]
       scripts/formal-models.sh --check-policy
       scripts/formal-models.sh --self-test

Options:
  --full                Run exhaustive 8-step SingleWindowScope in addition to fast checks
  --workers N           Bounded stateright worker threads (integer 1..4, default: 4)
  --target-dir DIR      Isolated Cargo target dir (default: target/formal-models)
  --check-policy        Verify formal/models isolation and non-shipping formal-models gating
  --self-test           Run offline self-tests for bounds, wiring, and policy checks
  -h, --help            Show this help message

Environment overrides:
  FORMAL_MODELS_FULL         Set to 1 or true to enable --full
  FORMAL_MODELS_WORKERS      Default worker count when --workers is unset (1..4, default: 4)
  FORMAL_MODELS_TARGET_DIR   Default target dir when --target-dir is unset
  FORMAL_MODELS_MEMORY_MAX   Memory cap passed to with-memory-cap.sh (default: 16G)
EOF
}

die_usage() {
    echo "formal-models: $*" >&2
    exit 2
}

validate_args() {
    case "$mode" in
        stateright|loom) ;;
        *) die_usage "expected subcommand 'stateright' or 'loom' (got '${mode:-none}')" ;;
    esac
    if ! [[ "$workers" =~ ^[1-4]$ ]]; then
        die_usage "--workers must be an integer 1..4 (got '$workers'; 'auto' and >4 are disallowed)"
    fi
    [[ -n "$target_dir" ]] || die_usage "--target-dir must not be empty"
}

resolve_abs_target_dir() {
    local dir=$1
    if [[ "$dir" == /* ]]; then
        printf '%s\n' "$dir"
    else
        printf '%s/%s\n' "$repo_root" "$dir"
    fi
}

check_policy_tree() {
    local root=$1
    python3 -I - "$root" <<'PY'
import re
import sys
import tomllib
from pathlib import Path

root = Path(sys.argv[1])
problems: list[str] = []

root_manifest_path = root / "Cargo.toml"
if not root_manifest_path.is_file():
    problems.append("missing root Cargo.toml")
else:
    root_manifest = tomllib.loads(root_manifest_path.read_text(encoding="utf-8"))
    exclude = root_manifest.get("workspace", {}).get("exclude", [])
    if "formal/models" not in exclude:
        problems.append("root Cargo.toml [workspace].exclude must include 'formal/models'")

formal_manifest_path = root / "formal/models/Cargo.toml"
if not formal_manifest_path.is_file():
    problems.append("missing formal/models/Cargo.toml")
else:
    formal_manifest = tomllib.loads(formal_manifest_path.read_text(encoding="utf-8"))
    members = set(formal_manifest.get("workspace", {}).get("members", []))
    for expected in ("stateright-journal", "tasks-concurrency"):
        if expected not in members:
            problems.append(f"formal/models/Cargo.toml missing workspace member '{expected}'")

if not (root / "formal/models/Cargo.lock").is_file():
    problems.append("missing formal/models/Cargo.lock")

root_lock = root / "Cargo.lock"
if root_lock.is_file():
    lock_text = root_lock.read_text(encoding="utf-8")
    for pkg in ("stateright", "loom"):
        if re.search(rf'^name = "{pkg}"$', lock_text, re.M):
            problems.append(f"root Cargo.lock must not contain '{pkg}'")

manifests = {
    manifest.relative_to(root): tomllib.loads(manifest.read_text(encoding="utf-8"))
    for manifest in sorted([root / "Cargo.toml", *root.glob("crates/**/Cargo.toml")])
    if manifest.is_file()
}

enabling = {"formal-models"}
while True:
    implied = {
        feature
        for data in manifests.values()
        for feature, members in data.get("features", {}).items()
        if feature not in enabling and any(member.split("/")[-1] in enabling for member in members)
    }
    if not implied:
        break
    enabling |= implied

enablers_re = re.compile(r"\b(" + "|".join(sorted(map(re.escape, enabling))) + r")\b")

for relative, data in manifests.items():
    default = data.get("features", {}).get("default", [])
    if any(enablers_re.search(feature) for feature in default):
        problems.append(f"{relative}: `default` features enable formal-models: {default}")
    for section in ("dependencies", "build-dependencies"):
        for dep_name, spec in data.get(section, {}).items():
            if dep_name in ("stateright", "loom"):
                problems.append(f"{relative}: [{section}] must not depend on '{dep_name}'")
            if isinstance(spec, dict):
                features = spec.get("features", [])
                if any(enablers_re.search(feature) for feature in features):
                    problems.append(
                        f"{relative}: [{section}] {dep_name} enables {features} in a workspace crate"
                    )

shipping_files = (
    "build-aux/cargo.sh",
    "build-aux/dev.cominotti.lushtext.Flatpak.json",
    "snap/snapcraft.yaml",
    "meson.build",
    "meson_options.txt",
    "meson.options",
)
for relative in shipping_files:
    path = root / relative
    if not path.is_file():
        continue
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if enablers_re.search(line):
            problems.append(f"{relative}:{number}: shipping build enables formal-models: {line.strip()}")

draft_service = root / "crates/lushtext-services/src/persistence/draft_service.rs"
expected_gate = '#[cfg(any(kani, test, feature = "test-utils", feature = "formal-models"))]'
if not draft_service.is_file():
    problems.append("missing crates/lushtext-services/src/persistence/draft_service.rs")
else:
    lines = draft_service.read_text(encoding="utf-8").splitlines()
    decls = [i for i, line in enumerate(lines) if re.match(r"\s*pub(?:\([^)]*\))?\s+mod\s+journal_model;", line)]
    if not decls:
        problems.append("draft_service.rs: missing `mod journal_model;` declaration")
    for idx in decls:
        prev = lines[idx - 1].strip() if idx > 0 else ""
        if prev != expected_gate:
            problems.append(
                f"draft_service.rs:{idx + 1}: `journal_model` is not gated by {expected_gate}"
            )
        if not re.match(r"\s*pub\s+mod\s+journal_model;", lines[idx]):
            problems.append(
                f"draft_service.rs:{idx + 1}: `journal_model` must be `pub mod journal_model;`"
            )

for problem in problems:
    print(f"formal-models policy: {problem}", file=sys.stderr)
sys.exit(1 if problems else 0)
PY
}

run_stateright() {
    local abs_target=$1
    local manifest="$repo_root/formal/models/Cargo.toml"
    local bin="$abs_target/release/stateright-journal"

    echo "==> formal/models stateright calibration & unit tests (workers=$workers)"
    CARGO_TARGET_DIR="$abs_target" CARGO_BUILD_BUILD_DIR="$abs_target/build" \
        cargo test --release --locked --manifest-path "$manifest" -p stateright-journal

    CARGO_TARGET_DIR="$abs_target" CARGO_BUILD_BUILD_DIR="$abs_target/build" \
        cargo build --release --locked --manifest-path "$manifest" -p stateright-journal --bin stateright-journal

    echo "==> stateright-journal: l1-prefix3 (6 steps -> expect violated)"
    "$bin" --mode l1 --l1-steps 6 --workers "$workers" --expect violated

    echo "==> stateright-journal: l1-prefix3 (7 steps -> expect hold)"
    "$bin" --mode l1 --l1-steps 7 --workers "$workers" --expect hold

    echo "==> stateright-journal: K3Scope K8 (6 steps -> expect violated)"
    "$bin" --mode k3-k8 --max-steps 6 --workers "$workers" --strategy dfs --finish-when-k8 --expect violated

    echo "==> stateright-journal: TwoWindowScope (7 steps -> expect hold)"
    "$bin" --mode two-window --max-steps 7 --workers "$workers" --strategy dfs --expect hold

    if (( full == 1 )); then
        echo "==> stateright-journal: SingleWindowScope (8 steps -> expect hold)"
        "$bin" --mode single-window --max-steps 8 --workers "$workers" --strategy dfs --expect hold
    fi
}

run_loom() {
    local abs_target=$1
    local manifest="$repo_root/formal/models/Cargo.toml"
    local bin="$abs_target/release/tasks-concurrency"

    echo "==> formal/models tasks-concurrency unit + loom tests (workers=$workers)"
    CARGO_TARGET_DIR="$abs_target" CARGO_BUILD_BUILD_DIR="$abs_target/build" \
        cargo test --release --locked --manifest-path "$manifest" -p tasks-concurrency

    CARGO_TARGET_DIR="$abs_target" CARGO_BUILD_BUILD_DIR="$abs_target/build" \
        cargo build --release --locked --manifest-path "$manifest" -p tasks-concurrency --bin tasks-concurrency

    echo "==> tasks-concurrency: clean 3-spawn check"
    "$bin" --mutant none --limit 2 --spawns 3 --before-yield 2 --threads "$workers" --expect hold

    echo "==> tasks-concurrency: clean 5-spawn check"
    "$bin" --mutant none --limit 2 --spawns 5 --before-yield 2 --threads "$workers" --expect hold

    echo "==> tasks-concurrency: chained-spawn check"
    "$bin" --mutant none --limit 2 --spawns 3 --before-yield 2 --chained --threads "$workers" --expect hold

    echo "==> tasks-concurrency: mutant skip-unwind-guard (expect violated)"
    "$bin" --mutant skip-unwind-guard --limit 2 --spawns 3 --before-yield 2 --threads "$workers" --expect violated

    echo "==> tasks-concurrency: mutant worker-slab (expect violated)"
    "$bin" --mutant worker-slab --limit 2 --spawns 3 --before-yield 2 --threads "$workers" --expect violated
}

make_policy_fixture() {
    local tree=$1
    mkdir -p "$tree/formal/models/stateright-journal" \
        "$tree/formal/models/tasks-concurrency" \
        "$tree/crates/lushtext-services/src/persistence" \
        "$tree/crates/lushtext" \
        "$tree/build-aux" \
        "$tree/snap"
    printf '[workspace]\nmembers = ["crates/lushtext-services", "crates/lushtext"]\nexclude = ["formal/models"]\n' >"$tree/Cargo.toml"
    printf 'name = "lushtext"\n' >"$tree/Cargo.lock"
    printf '[workspace]\nmembers = ["stateright-journal", "tasks-concurrency"]\n' >"$tree/formal/models/Cargo.toml"
    printf 'name = "stateright"\n' >"$tree/formal/models/Cargo.lock"
    printf '[features]\nformal-models = []\n' >"$tree/crates/lushtext-services/Cargo.toml"
    printf '[dependencies]\nlushtext-services = { path = "../lushtext-services" }\n' >"$tree/crates/lushtext/Cargo.toml"
    printf '#[cfg(any(kani, test, feature = "test-utils", feature = "formal-models"))]\npub mod journal_model;\n' \
        >"$tree/crates/lushtext-services/src/persistence/draft_service.rs"
    printf 'cargo build -p lushtext\n' >"$tree/build-aux/cargo.sh"
    printf 'parts: {}\n' >"$tree/snap/snapcraft.yaml"
}

policy_fixture_case() {
    local want=$1 name=$2 rel=$3 content=$4 scratch=$5 got
    local tree="$scratch/$name"
    make_policy_fixture "$tree"
    if [[ -n "$rel" ]]; then
        printf '%s' "$content" >"$tree/$rel"
    fi
    if check_policy_tree "$tree" 2>/dev/null; then got=pass; else got=fail; fi
    if [[ "$got" != "$want" ]]; then
        echo "formal-models self-test ($name): expected $want, got $got" >&2
        return 1
    fi
}

self_test() {
    local failed=0
    local bad
    for bad in "" "invalid" "stateright --workers 0" "stateright --workers 5" "stateright --workers auto" "stateright --target-dir" "loom --unknown"; do
        # shellcheck disable=SC2086
        if "$0" $bad >/dev/null 2>&1; then
            echo "self-test: expected invalid args '$bad' to fail" >&2
            failed=1
        fi
    done

    local tmp
    tmp=$(mktemp -d "${TMPDIR:-/tmp}/lt-formal-models-selftest-$$-XXXXXX")
    # shellcheck disable=SC2064
    trap "rm -rf -- '$tmp'" RETURN

    policy_fixture_case pass good "" "" "$tmp" || failed=1
    policy_fixture_case fail missing-exclude Cargo.toml $'[workspace]\nmembers = []\nexclude = []\n' "$tmp" || failed=1
    policy_fixture_case fail root-lock-stateright Cargo.lock $'name = "stateright"\n' "$tmp" || failed=1
    policy_fixture_case fail default-formal-models crates/lushtext-services/Cargo.toml $'[features]\ndefault = ["formal-models"]\nformal-models = []\n' "$tmp" || failed=1
    policy_fixture_case fail shipped-formal-models crates/lushtext/Cargo.toml $'[dependencies]\nlushtext-services = { path = "../lushtext-services", features = ["formal-models"] }\n' "$tmp" || failed=1
    policy_fixture_case fail meson-formal-models build-aux/cargo.sh $'cargo build -p lushtext --features lushtext-services/formal-models\n' "$tmp" || failed=1
    policy_fixture_case fail ungated-journal-model crates/lushtext-services/src/persistence/draft_service.rs $'pub mod journal_model;\n' "$tmp" || failed=1

    local mock_bin="$tmp/mock-bin"
    local log="$tmp/invocations.log"
    mkdir -p "$mock_bin" "$tmp/target/release"
    cat >"$mock_bin/cargo" <<EOF
#!/usr/bin/env bash
printf 'CARGO|TARGET=%s|BUILD_DIR=%s|ARGS=%s\n' "\${CARGO_TARGET_DIR-}" "\${CARGO_BUILD_BUILD_DIR-}" "\$*" >>"$log"
EOF
    cat >"$tmp/target/release/stateright-journal" <<EOF
#!/usr/bin/env bash
printf 'STATERIGHT|ARGS=%s\n' "\$*" >>"$log"
EOF
    cat >"$tmp/target/release/tasks-concurrency" <<EOF
#!/usr/bin/env bash
printf 'TASKS|ARGS=%s\n' "\$*" >>"$log"
EOF
    chmod +x "$mock_bin/cargo" "$tmp/target/release/stateright-journal" "$tmp/target/release/tasks-concurrency"

    if ! PATH="$mock_bin:$PATH" FORMAL_MODELS_MEMORY_MAX=none \
        "$0" stateright --workers 3 --target-dir "$tmp/target" >/dev/null; then
        echo "self-test: mock stateright fast run failed" >&2
        failed=1
    fi
    if grep -q "single-window" "$log"; then
        echo "self-test: fast stateright run unexpectedly included single-window" >&2
        failed=1
    fi
    if ! grep -q "STATERIGHT|ARGS=--mode two-window --max-steps 7 --workers 3" "$log"; then
        echo "self-test: fast stateright run missed two-window with --workers 3" >&2
        failed=1
    fi

    : >"$log"
    if ! PATH="$mock_bin:$PATH" FORMAL_MODELS_MEMORY_MAX=none \
        "$0" stateright --full --workers 2 --target-dir "$tmp/target" >/dev/null; then
        echo "self-test: mock stateright --full run failed" >&2
        failed=1
    fi
    if ! grep -q "STATERIGHT|ARGS=--mode single-window --max-steps 8 --workers 2" "$log"; then
        echo "self-test: --full stateright run missed single-window" >&2
        failed=1
    fi

    : >"$log"
    if ! PATH="$mock_bin:$PATH" FORMAL_MODELS_MEMORY_MAX=none \
        "$0" loom --workers 4 --target-dir "$tmp/target" >/dev/null; then
        echo "self-test: mock loom run failed" >&2
        failed=1
    fi
    if ! grep -q "TASKS|ARGS=--mutant skip-unwind-guard" "$log" || ! grep -q "TASKS|ARGS=--mutant worker-slab" "$log"; then
        echo "self-test: loom run missed calibration mutants" >&2
        failed=1
    fi

    if ! "$MEM_CAP" --preflight 16G; then
        echo "self-test: with-memory-cap.sh --preflight 16G failed" >&2
        failed=1
    fi

    if (( failed != 0 )); then
        return 1
    fi
    echo "formal-models self-test passed (workers 1..4, fast/--full tiers, loom mutants, non-shipping formal-models policy)."
}

mode=""
full=0
if [[ "${INVOWK_FLAG_FULL:-${FORMAL_MODELS_FULL:-false}}" == "true" || "${FORMAL_MODELS_FULL:-0}" == "1" ]]; then
    full=1
fi
workers=${INVOWK_FLAG_WORKERS:-${FORMAL_MODELS_WORKERS:-4}}
target_dir=${INVOWK_FLAG_TARGET_DIR:-${FORMAL_MODELS_TARGET_DIR:-target/formal-models}}
formal_mem=${FORMAL_MODELS_MEMORY_MAX:-16G}
do_self_test=0
do_check_policy=0
inner_scoped=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        stateright|loom)
            [[ -z "$mode" ]] || die_usage "duplicate subcommand '$1'"
            mode=$1
            shift
            ;;
        --full)
            full=1
            shift
            ;;
        --workers)
            [[ $# -ge 2 ]] || die_usage "missing value for $1"
            workers=$2
            shift 2
            ;;
        --target-dir)
            [[ $# -ge 2 ]] || die_usage "missing value for $1"
            target_dir=$2
            shift 2
            ;;
        --check-policy)
            do_check_policy=1
            shift
            ;;
        --self-test)
            do_self_test=1
            shift
            ;;
        --exec-scoped)
            inner_scoped=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die_usage "unknown argument '$1'"
            ;;
    esac
done

if (( do_self_test == 1 )); then
    self_test
    exit 0
fi

if (( do_check_policy == 1 )); then
    check_policy_tree "$repo_root"
    echo "formal-models policy check passed: formal/models excluded from root Cargo.lock and formal-models absent from shipping builds."
    exit 0
fi

validate_args
abs_target=$(resolve_abs_target_dir "$target_dir")

if (( inner_scoped == 1 )); then
    case "$mode" in
        stateright) run_stateright "$abs_target" ;;
        loom) run_loom "$abs_target" ;;
    esac
    exit 0
fi

"$MEM_CAP" --preflight "$formal_mem"

extra_args=()
if (( full == 1 )); then
    extra_args+=(--full)
fi

exec "$MEM_CAP" "$formal_mem" "$TEMP_SCOPE" formal-models -- \
    "$0" --exec-scoped "$mode" \
    --workers "$workers" \
    --target-dir "$target_dir" \
    "${extra_args[@]}"
