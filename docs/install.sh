#!/bin/sh
# RFlow per-user installer. No root privileges or fan control required.
# Source and downloads: https://github.com/spp0770/RFlow
install_rflow() (
    set -eu
    fail() { printf '%s\n' "$*" >&2; exit 1; }
    version=v0.8.0
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64)
            arch=x64
            digest=1b410309de5e3e2fde85ea079b94ba47178213feb09a849b883d6c171df8a9fd
            app_hash=3110999a82a06567487e7b56580cf063b6896c4a55c9aec0c8838d6800119bc9 ;;
        Linux-aarch64|Linux-arm64)
            arch=arm64
            digest=f9a0c4a7aa8d6c1732bc17056aec5bd84251abb52b48705fc4f8787659fe943b
            app_hash=326d5737fb485faea421c8370f875fe2ded50ff94571ca1cf308e27e6501f39b ;;
        *) fail "Use this installer on Linux x86_64 or ARM64." ;;
    esac
    [ "$(id -u)" != 0 ] || fail "Run as your desktop user, without sudo."
    for tool in curl sha256sum tar mktemp readlink cmp; do
        command -v "$tool" >/dev/null || fail "Install $tool and try again."
    done
    case "$HOME" in /*) ;; *) fail "HOME must be an absolute path." ;; esac
    case "${XDG_DATA_HOME:-}" in /*) data=$XDG_DATA_HOME ;; *) data="$HOME/.local/share" ;; esac
    base="$data/rflow"
    folder="$base/$version-$arch"
    bin="$HOME/.local/bin"
    menu="$data/applications"
    launcher="$menu/rflow.desktop"
    icons="$data/icons/hicolor/scalable/apps"
    if [ -L "$bin/rflow" ]; then
        case "$(readlink "$bin/rflow")" in "$base"/v*/rflow) ;; *) fail "Unrelated link at $bin/rflow." ;; esac
    elif [ -e "$bin/rflow" ]; then
        fail "Existing file at $bin/rflow was left alone."
    fi
    if [ -L "$launcher" ] || { [ -e "$launcher" ] && ! grep -Fxq 'X-RFlow-Installer=true' "$launcher"; }; then
        fail "Existing launcher at $launcher was left alone."
    fi
    mkdir -p "$base" "$bin" "$menu"
    temp=$(mktemp -d "$base/.install.XXXXXXXX")
    trap 'rm -rf -- "$temp"' EXIT
    trap 'exit 1' INT TERM HUP

    # This installer also works when piped into sh. CI compares the embedded
    # desktop artwork against the SVG used to build the app.
    cat > "$temp/rflow.svg" <<'RFLOW_ICON'
<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
  <polygon fill="#101119" points="0,14 14,0 60,0 64,4 64,50 50,64 4,64 0,60"/>
  <polygon fill="#f1f3fc" points="59.5,5.1 32.9,4.4 27.5,9.8 27.1,27.6 37,17.9 48.9,18.8"/>
  <polygon fill="#97efbc" points="43.8,59.6 57.7,36.8 55.8,29.4 40.6,20.2 44,33.7 37.2,43.5"/>
  <polygon fill="#54cfa7" points="4.5,18.7 17.2,42.1 24.6,44.1 40.2,35.6 26.8,31.8 21.7,21.1"/>
  <polygon fill="#97efbc" points="39.7,27.5 38.1,30.8 34.4,31.2 32.2,28.1 33.8,24.7 37.5,24.4"/>
</svg>
RFLOW_ICON
    verify() {
        actual=$(sha256sum < "$1")
        [ "${actual%% *}" = "$2" ] || fail "SHA-256 verification failed for $1."
    }
    if [ ! -e "$folder" ]; then
        printf 'Downloading RFlow %s for Linux %s...\n' "$version" "$arch"
        asset="RFlow-$version-linux-$arch.tar.gz"
        curl -fsSL --proto '=https' --max-time 90 --retry 2 -o "$temp/download" \
            "https://github.com/spp0770/RFlow/releases/download/$version/$asset"
        verify "$temp/download" "$digest"
        tar -xzf "$temp/download" -C "$temp" --no-same-owner
        verify "$temp/RFlow/rflow" "$app_hash"
        chmod 755 "$temp/RFlow/rflow"
        mv -Tn "$temp/RFlow" "$folder"
    fi
    verify "$folder/rflow" "$app_hash"
    [ -x "$folder/rflow" ] || fail "Cannot run $folder/rflow. Check directory permissions."
    if command -v ldd >/dev/null; then
        if ! libs=$(LC_ALL=C ldd "$folder/rflow") || printf '%s\n' "$libs" | grep -q 'not found'; then
            printf '%s\n' "$libs" >&2
            fail "RFlow needs SDL2 and Cairo. On Debian/Ubuntu install libsdl2-2.0-0 and libcairo2, then rerun."
        fi
    fi
    mkdir -p "$icons"
    icon="$icons/rflow.svg"
    if [ -L "$icon" ] || { [ -e "$icon" ] && [ ! -f "$icon" ]; }; then
        fail "Existing icon at $icon was left alone."
    elif [ ! -e "$icon" ]; then
        mv -Tn "$temp/rflow.svg" "$icon"
    elif ! cmp -s "$temp/rflow.svg" "$icon"; then
        # Restore the original artwork only over known preview icons.
        old=$(sha256sum < "$icon")
        case "${old%% *}" in
            d0bcea420fac7ecd60e13693b2293715987f33ccdfa064f206023cf6cce11480) ;;
            642c6b1e1db7f57e0dd7c4529b9eefd7056b5e418e5932adc63d52fa898fec85) ;;
            *) fail "Existing icon at $icon was left alone." ;;
        esac
        mv -Tf "$temp/rflow.svg" "$icon"
    fi
    ln -sfnT "$folder/rflow" "$bin/rflow"
    # Desktop Entry quoting is separate from shell quoting.
    case "$bin" in *'
'*) fail "Cannot create a menu item with a newline in HOME." ;; esac
    escaped=$(printf '%s' "$bin/rflow" | sed 's/[\\"$`]/\\\\&/g; s/%/%%/g')
    {
        printf '%s\n' '[Desktop Entry]' 'Type=Application' 'Name=RFlow' 'Terminal=false'
        printf 'Exec="%s"\n' "$escaped"
        printf '%s\n' 'Icon=rflow' 'Categories=System;Monitor;' 'X-RFlow-Installer=true'
    } > "$temp/rflow.desktop"
    mv -Tf "$temp/rflow.desktop" "$launcher"
    printf 'RFlow %s installed. Open RFlow in the applications menu or run:\n' "$version"
    case ":$PATH:" in *":$bin:"*) printf 'rflow\n' ;; *) printf '"$HOME/.local/bin/rflow"\n' ;; esac
)
install_rflow
