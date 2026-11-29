#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later

set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd -- "$script_dir/.." && pwd)"
tmpdir="$(mktemp -d)"
expected_mime="MimeType=text/plain;application/x-zerosize;application/json;application/json5;application/toml;application/yaml;text/markdown;"

cleanup() {
    rm -rf "$tmpdir"
}
trap cleanup EXIT

mkdir -p "$tmpdir/bin" \
    "$tmpdir/xdg/flatpak/exports/share/applications" \
    "$tmpdir/system-exports"

cat > "$tmpdir/bin/flatpak" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

# User remotes, as scripts/flatpak-install-origin.sh check lists them; the
# cases set STUB_FLATPAK_REMOTES (name<TAB>url<TAB>options lines).
if [[ "$*" == "remotes --user --show-disabled --columns=name,url,options" ]]; then
    if [[ -n "${STUB_FLATPAK_REMOTES:-}" ]]; then
        printf '%s\n' "$STUB_FLATPAK_REMOTES"
    fi
    exit 0
fi

if [[ "$1" == "info" && "$2" == "--show-metadata" && ( "$3" == "dev.cominotti.lushtext" || "$3" == "dev.cominotti.lushtext//master" ) ]]; then
    cat <<'META'
[Application]
name=dev.cominotti.lushtext
runtime=org.gnome.Platform/x86_64/51
sdk=org.gnome.Sdk/x86_64/51
command=lushtext
META
    exit 0
fi

if [[ "$1" == "info" && "$2" == "--show-permissions" && ( "$3" == "dev.cominotti.lushtext" || "$3" == "dev.cominotti.lushtext//master" ) ]]; then
    cat <<'PERMS'
[Context]
shared=ipc;
sockets=fallback-x11;wayland;
devices=dri;
filesystems=home;
PERMS
    exit 0
fi

echo "unexpected flatpak invocation: $*" >&2
exit 1
EOF
chmod +x "$tmpdir/bin/flatpak"

cat > "$tmpdir/bin/gio" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

if [[ "$1" == "mime" ]]; then
    case "$2" in
        text/plain|application/x-zerosize|application/json|application/json5|application/toml|application/yaml|text/markdown)
            cat <<'MIME'
Default application: org.gnome.TextEditor.desktop
Registered applications:
	dev.cominotti.lushtext.desktop
Recommended applications:
	dev.cominotti.lushtext.desktop
MIME
            ;;
        *)
            echo "unexpected gio mime query: $2" >&2
            exit 1
            ;;
    esac
    exit 0
fi

echo "unexpected gio invocation: $*" >&2
exit 1
EOF
chmod +x "$tmpdir/bin/gio"

export PATH="$tmpdir/bin:$PATH"
export XDG_DATA_HOME="$tmpdir/xdg"
export LUSHTEXT_SYSTEM_FLATPAK_EXPORT_DIR="$tmpdir/system-exports"

cat > "$tmpdir/xdg/flatpak/exports/share/applications/dev.cominotti.lushtext.desktop" <<'EOF'
[Desktop Entry]
Name=LushText
Exec=/usr/bin/flatpak run dev.cominotti.lushtext
Type=Application
MimeType=text/plain;application/x-zerosize;application/json;application/json5;application/toml;application/yaml;text/markdown;
X-Flatpak=dev.cominotti.lushtext
EOF

"$repo_root/scripts/verify-flatpak-identity.sh" > "$tmpdir/success.log"
grep -q "Flatpak desktop identity is usable" "$tmpdir/success.log"
grep -Fxq "$expected_mime" "$tmpdir/success.log"

mkdir -p "$tmpdir/xdg/applications"
cat > "$tmpdir/xdg/applications/dev.cominotti.lushtext.desktop" <<'EOF'
[Desktop Entry]
Name=LushText
Exec=/tmp/lushtext
Type=Application
EOF

if "$repo_root/scripts/verify-flatpak-identity.sh" > "$tmpdir/fail.log" 2>&1; then
    echo "expected verifier to fail for a same-ID non-Flatpak desktop entry" >&2
    exit 1
fi
grep -q "same-ID non-Flatpak desktop entry" "$tmpdir/fail.log"

rm -f "$tmpdir/xdg/applications/dev.cominotti.lushtext.desktop"
cat > "$tmpdir/xdg/flatpak/exports/share/applications/dev.cominotti.lushtext.desktop" <<'EOF'
[Desktop Entry]
Name=LushText
Exec=/usr/bin/flatpak run dev.cominotti.lushtext
Type=Application
MimeType=text/plain;application/x-zerosize;application/json;application/json5;application/toml;application/yaml;text/markdown;text/x-rust;
X-Flatpak=dev.cominotti.lushtext
EOF

if "$repo_root/scripts/verify-flatpak-identity.sh" > "$tmpdir/source-mime.log" 2>&1; then
    echo "expected verifier to fail for an active export with removed source MIME" >&2
    exit 1
fi
grep -q "expected '$expected_mime'" "$tmpdir/source-mime.log"

# Several installed branches: the launcher's branch selects the ref.
cat > "$tmpdir/xdg/flatpak/exports/share/applications/dev.cominotti.lushtext.desktop" <<'EOF'
[Desktop Entry]
Name=LushText
Exec=/usr/bin/flatpak run --branch=master --arch=x86_64 --command=lushtext --file-forwarding dev.cominotti.lushtext @@u %U @@
Type=Application
MimeType=text/plain;application/x-zerosize;application/json;application/json5;application/toml;application/yaml;text/markdown;
X-Flatpak=dev.cominotti.lushtext
EOF
"$repo_root/scripts/verify-flatpak-identity.sh" > "$tmpdir/branch.log"
grep -q "Flatpak app: dev.cominotti.lushtext//master" "$tmpdir/branch.log"

# A dangling development install origin (the checkout or worktree whose build
# cache it pointed at was deleted) fails verification, enabled or disabled.
for options in no-enumerate,no-gpg-verify disabled,no-enumerate,no-gpg-verify; do
    export STUB_FLATPAK_REMOTES="lushtext-origin"$'\t'"file://$tmpdir/deleted-worktree/.flatpak-builder/cache"$'\t'"$options"
    if "$repo_root/scripts/verify-flatpak-identity.sh" > "$tmpdir/origin.log" 2>&1; then
        echo "expected verifier to fail for a dangling lushtext-origin ($options)" >&2
        exit 1
    fi
    grep -q "the Flatpak remote 'lushtext-origin'" "$tmpdir/origin.log"
    grep -Fq "file://$tmpdir/deleted-worktree/.flatpak-builder/cache" "$tmpdir/origin.log"
    grep -q "invowk cmd flatpak install" "$tmpdir/origin.log"
done
unset STUB_FLATPAK_REMOTES

echo "flatpak identity verifier tests passed"
