#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Install checksum-pinned CI/developer tools declared in scripts/tooling-pins.toml.
#
# Usage:
#   scripts/install-ci-tool.sh <tool>...
#   scripts/install-ci-tool.sh --self-test
#
# Environment:
#   INSTALL_DIR                 Target bin dir (default: ~/.local/bin)
#   LUSHTEXT_TOOLING_PINS       Override pins TOML path (used by --self-test)
#   LUSHTEXT_TOOL_ARCHIVE_FILE  Local .tar.gz path instead of downloading (offline/--self-test)
#   LUSHTEXT_TOOL_FORCE=1       Reinstall even if target binary already reports pinned version

set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
DEFAULT_PINS="$SCRIPT_DIR/tooling-pins.toml"

die() {
    echo "install-ci-tool: $*" >&2
    exit 1
}

work_dir=""
cleanup() {
    if [[ -n "$work_dir" ]]; then
        rm -rf -- "$work_dir"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

read_pin_spec() {
    local pins=$1 tool=$2 arch=$3
    python3 -I - "$pins" "$tool" "$arch" <<'PY'
import sys
import tomllib
from pathlib import Path

pins_path = Path(sys.argv[1])
tool = sys.argv[2]
arch = sys.argv[3]
data = tomllib.loads(pins_path.read_text(encoding="utf-8"))
tools = data.get("tools", {})
if tool not in tools:
    print(f"unknown tool {tool!r}", file=sys.stderr)
    sys.exit(2)
entry = tools[tool]
url_key = f"url_{arch}"
sha_key = f"sha256_{arch}"
if url_key not in entry or sha_key not in entry:
    print(f"unsupported arch {arch!r} for tool {tool!r}", file=sys.stderr)
    sys.exit(2)
for k in ("version", "binary", "version_flag", "version_prefix", url_key, sha_key):
    val = str(entry.get(k, "")).strip()
    if not val or "\n" in val or "\t" in val:
        print(f"invalid {k!r} for tool {tool!r}", file=sys.stderr)
        sys.exit(2)
print(
    "\t".join(
        [
            entry["version"],
            entry["binary"],
            entry["version_flag"],
            entry["version_prefix"],
            entry[url_key],
            entry[sha_key],
        ]
    )
)
PY
}

host_arch() {
    case "$(uname -m)" in
        x86_64|amd64) echo "x86_64" ;;
        aarch64|arm64) echo "aarch64" ;;
        *) echo "unsupported architecture: $(uname -m)" >&2; exit 2 ;;
    esac
}

install_one() {
    local pins=$1 tool=$2 install_dir=$3 arch=$4
    local spec version binary version_flag version_prefix url sha256
    spec=$(read_pin_spec "$pins" "$tool" "$arch") || exit 1
    IFS=$'\t' read -r version binary version_flag version_prefix url sha256 <<<"$spec"

    local dest="$install_dir/$binary"
    if [[ "${LUSHTEXT_TOOL_FORCE:-0}" != "1" && -x "$dest" ]]; then
        local current=""
        current=$("$dest" "$version_flag" 2>/dev/null || true)
        current=${current%%$'\n'*}
        if [[ "$current" == "$version_prefix"* ]]; then
            echo "install-ci-tool: $tool ($current) already installed at $dest"
            return 0
        fi
    fi

    work_dir=$(mktemp -d "${TMPDIR:-/tmp}/install-ci-tool.XXXXXX")
    local archive="$work_dir/archive.tar.gz"
    if [[ -n "${LUSHTEXT_TOOL_ARCHIVE_FILE:-}" ]]; then
        [[ -f "$LUSHTEXT_TOOL_ARCHIVE_FILE" ]] || die "archive file not found: $LUSHTEXT_TOOL_ARCHIVE_FILE"
        cp -- "$LUSHTEXT_TOOL_ARCHIVE_FILE" "$archive"
    else
        curl --proto '=https' --proto-redir '=https' --tlsv1.2 \
            --fail --silent --show-error --location --retry 3 \
            "$url" -o "$archive"
    fi

    echo "$sha256  $archive" | sha256sum --check --status \
        || die "checksum mismatch for $tool $version (expected $sha256)"

    local unpack="$work_dir/unpack"
    mkdir -p "$unpack"
    tar -xzf "$archive" -C "$unpack"
    local extracted=""
    extracted=$(find "$unpack" -type f -name "$binary" | head -n1 || true)
    [[ -n "$extracted" && -f "$extracted" ]] || die "binary '$binary' not found inside $tool archive"

    mkdir -p "$install_dir"
    local tmp_dest="$install_dir/.$binary.tmp.$$"
    install -m 755 "$extracted" "$tmp_dest"
    mv -f "$tmp_dest" "$dest"

    local installed_ver=""
    installed_ver=$("$dest" "$version_flag" 2>/dev/null || true)
    installed_ver=${installed_ver%%$'\n'*}
    [[ "$installed_ver" == "$version_prefix"* ]] \
        || die "installed $dest reported '$installed_ver', expected prefix '$version_prefix'"
    echo "install-ci-tool: installed $tool ($installed_ver) to $dest"
    rm -rf -- "$work_dir"
    work_dir=""
}

self_test() {
    local dir failures=0
    dir=$(mktemp -d "${TMPDIR:-/tmp}/install-ci-tool-self-test.XXXXXX")
    # shellcheck disable=SC2064 # expand now: the trap must remove this dir
    trap "rm -rf -- '$dir'" EXIT

    local arch
    arch=$(host_arch)

    make_archive() {
        local ver=$1 out=$2
        rm -rf "$dir/pkg"
        mkdir -p "$dir/pkg/nested"
        cat >"$dir/pkg/nested/dummytool" <<EOF
#!/usr/bin/env bash
echo "dummytool $ver"
EOF
        chmod 755 "$dir/pkg/nested/dummytool"
        tar -czf "$out" -C "$dir/pkg" nested
    }

    make_archive "1.2.3" "$dir/good.tar.gz"
    local good_sha bad_sha
    good_sha=$(sha256sum "$dir/good.tar.gz" | cut -d' ' -f1)
    bad_sha=${good_sha%?}0
    [[ "$bad_sha" != "$good_sha" ]] || bad_sha=${good_sha%?}1

    cat >"$dir/pins.toml" <<EOF
[tools.dummytool]
version = "1.2.3"
binary = "dummytool"
version_flag = "--version"
version_prefix = "dummytool 1.2.3"
url_${arch} = "https://example.invalid/dummy.tar.gz"
sha256_${arch} = "$good_sha"

[tools.badsha]
version = "1.2.3"
binary = "dummytool"
version_flag = "--version"
version_prefix = "dummytool 1.2.3"
url_${arch} = "https://example.invalid/dummy.tar.gz"
sha256_${arch} = "$bad_sha"
EOF

    run_case() {
        local label=$1 expected=$2 needle=$3 tool_arg=$4
        local rc=0
        if env TMPDIR="$dir" LUSHTEXT_TOOLING_PINS="$dir/pins.toml" \
            LUSHTEXT_TOOL_ARCHIVE_FILE="$dir/good.tar.gz" \
            INSTALL_DIR="$dir/bin" "$0" "$tool_arg" >"$dir/out" 2>&1; then
            rc=0
        else
            rc=1
        fi
        if [[ "$rc" -ne "$expected" ]] || ! grep -q -- "$needle" "$dir/out"; then
            echo "install-ci-tool self-test FAILED: $label" >&2
            cat "$dir/out" >&2
            failures=$((failures + 1))
        else
            echo "ok: $label"
        fi
        if compgen -G "$dir/install-ci-tool.*" >/dev/null; then
            echo "install-ci-tool self-test FAILED: $label leaked temp dir" >&2
            failures=$((failures + 1))
        fi
    }

    run_case "unknown tool refused" 1 "unknown tool" bogus
    run_case "tampered checksum refused" 1 "checksum mismatch" badsha
    [[ ! -e "$dir/bin/dummytool" ]] || { echo "badsha wrote binary" >&2; failures=$((failures + 1)); }
    run_case "verified archive installs" 0 "installed dummytool" dummytool
    run_case "idempotent when already installed" 0 "already installed" dummytool
    # Exercise multi-word `invowk version <ver>` prefix matching offline.
    rm -rf "$dir/pkg"
    mkdir -p "$dir/pkg"
    cat >"$dir/pkg/invowk" <<'EOF'
#!/usr/bin/env bash
echo "invowk version 0.20.0 (commit: mock, built: now)"
EOF
    chmod 755 "$dir/pkg/invowk"
    tar -czf "$dir/invowk.tar.gz" -C "$dir/pkg" invowk
    local invowk_sha
    invowk_sha=$(sha256sum "$dir/invowk.tar.gz" | cut -d' ' -f1)
    cat >>"$dir/pins.toml" <<EOF

[tools.invowk]
version = "0.20.0"
binary = "invowk"
version_flag = "--version"
version_prefix = "invowk version 0.20.0"
url_${arch} = "https://example.invalid/invowk.tar.gz"
sha256_${arch} = "$invowk_sha"
EOF
    local ivk_rc=0
    if env TMPDIR="$dir" LUSHTEXT_TOOLING_PINS="$dir/pins.toml" \
        LUSHTEXT_TOOL_ARCHIVE_FILE="$dir/invowk.tar.gz" \
        INSTALL_DIR="$dir/bin" "$0" invowk >"$dir/ivk_out" 2>&1; then
        ivk_rc=0
    else
        ivk_rc=1
    fi
    if [[ "$ivk_rc" -ne 0 ]] || ! grep -q -- "installed invowk" "$dir/ivk_out"; then
        echo "install-ci-tool self-test FAILED: invowk mock install" >&2
        cat "$dir/ivk_out" >&2
        failures=$((failures + 1))
    else
        echo "ok: invowk mock install"
    fi
    # Exercise multiline `cue version` output matching offline.
    rm -rf "$dir/pkg"
    mkdir -p "$dir/pkg"
    cat >"$dir/pkg/cue" <<'EOF'
#!/usr/bin/env bash
if [[ "${1-}" != "version" ]]; then
    echo "unexpected flag: ${1-}" >&2
    exit 2
fi
printf 'cue version v0.18.0\n\nCUE language version v0.18.0\n\nGo version go1.27.4\n'
EOF
    chmod 755 "$dir/pkg/cue"
    tar -czf "$dir/cue.tar.gz" -C "$dir/pkg" cue
    local cue_sha
    cue_sha=$(sha256sum "$dir/cue.tar.gz" | cut -d' ' -f1)
    cat >>"$dir/pins.toml" <<EOF

[tools.cue]
version = "0.18.0"
binary = "cue"
version_flag = "version"
version_prefix = "cue version v0.18.0"
url_${arch} = "https://example.invalid/cue.tar.gz"
sha256_${arch} = "$cue_sha"
EOF
    local cue_rc=0
    if env TMPDIR="$dir" LUSHTEXT_TOOLING_PINS="$dir/pins.toml" \
        LUSHTEXT_TOOL_ARCHIVE_FILE="$dir/cue.tar.gz" \
        INSTALL_DIR="$dir/bin" "$0" cue >"$dir/cue_out" 2>&1; then
        cue_rc=0
    else
        cue_rc=1
    fi
    if [[ "$cue_rc" -ne 0 ]] || ! grep -q -- "installed cue (cue version v0.18.0)" "$dir/cue_out"; then
        echo "install-ci-tool self-test FAILED: cue multiline mock install" >&2
        cat "$dir/cue_out" >&2
        failures=$((failures + 1))
    else
        echo "ok: cue multiline mock install"
    fi
    local cue_idem_rc=0
    if env TMPDIR="$dir" LUSHTEXT_TOOLING_PINS="$dir/pins.toml" \
        LUSHTEXT_TOOL_ARCHIVE_FILE="$dir/cue.tar.gz" \
        INSTALL_DIR="$dir/bin" "$0" cue >"$dir/cue_idem_out" 2>&1; then
        cue_idem_rc=0
    else
        cue_idem_rc=1
    fi
    if [[ "$cue_idem_rc" -ne 0 ]] || ! grep -q -- "already installed" "$dir/cue_idem_out"; then
        echo "install-ci-tool self-test FAILED: cue idempotent check" >&2
        cat "$dir/cue_idem_out" >&2
        failures=$((failures + 1))
    else
        echo "ok: cue idempotent check"
    fi
    # Ensure pins TOML in repo parses cleanly for invowk, ruff, ty, and cue on this arch.
    read_pin_spec "$DEFAULT_PINS" invowk "$arch" >/dev/null || failures=$((failures + 1))
    read_pin_spec "$DEFAULT_PINS" ruff "$arch" >/dev/null || failures=$((failures + 1))
    read_pin_spec "$DEFAULT_PINS" ty "$arch" >/dev/null || failures=$((failures + 1))
    read_pin_spec "$DEFAULT_PINS" cue "$arch" >/dev/null || failures=$((failures + 1))

    if [[ "$failures" -ne 0 ]]; then
        echo "install-ci-tool self-test: $failures failure(s)" >&2
        return 1
    fi
    echo "install-ci-tool self-test passed"
}

if [[ $# -eq 0 ]]; then
    echo "usage: $0 [--self-test | <tool>...]" >&2
    exit 2
fi

if [[ "$1" == "--self-test" ]]; then
    self_test
    exit 0
fi

pins="${LUSHTEXT_TOOLING_PINS:-$DEFAULT_PINS}"
install_dir="${INSTALL_DIR:-$HOME/.local/bin}"
arch=$(host_arch)
for tool in "$@"; do
    install_one "$pins" "$tool" "$install_dir" "$arch"
done
