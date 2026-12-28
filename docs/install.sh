#!/bin/sh
# RFlow per-user installer. No root privileges or fan control required.
# Source and downloads: https://github.com/spp0770/RFlow
install_rflow() (
    set -eu
    fail() { printf '%s\n' "$*" >&2; exit 1; }
    version=v0.7.0
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64)
            arch=x64
            digest=926549ec8660d21994667bc174045e8b907d530b8fa8abb330727c661ab69e30
            app_hash=a48ad127945d6779ea9cdb17874f66dd81852439ccc535d973d4d231ed354bd3 ;;
        Linux-aarch64|Linux-arm64)
            arch=arm64
            digest=41a4c45646c8218811019d9a68b752de30628497e36c6fbfa037e5d5743f6acb
            app_hash=323fbc566473644c51168aae19326d5c3dd7b558848b5a3baa1dbf795224947f ;;
        *) fail "Use this installer on Linux x86_64 or ARM64." ;;
    esac
    [ "$(id -u)" != 0 ] || fail "Run as your desktop user, without sudo."
    for tool in curl sha256sum tar mktemp readlink; do
        command -v "$tool" >/dev/null || fail "Install $tool and try again."
    done
    case "$HOME" in /*) ;; *) fail "HOME must be an absolute path." ;; esac
    case "${XDG_DATA_HOME:-}" in /*) data=$XDG_DATA_HOME ;; *) data="$HOME/.local/share" ;; esac
    base="$data/rflow"
    folder="$base/$version-$arch"
    bin="$HOME/.local/bin"
    menu="$data/applications"
    launcher="$menu/rflow.desktop"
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
    ln -sfnT "$folder/rflow" "$bin/rflow"
    # Desktop Entry quoting is separate from shell quoting.
    case "$bin" in *'
'*) fail "Cannot create a menu item with a newline in HOME." ;; esac
    escaped=$(printf '%s' "$bin/rflow" | sed 's/[\\"$`]/\\\\&/g; s/%/%%/g')
    {
        printf '%s\n' '[Desktop Entry]' 'Type=Application' 'Name=RFlow' 'Terminal=false'
        printf 'Exec="%s"\n' "$escaped"
        printf '%s\n' 'Icon=utilities-system-monitor' 'Categories=System;Monitor;' 'X-RFlow-Installer=true'
    } > "$temp/rflow.desktop"
    mv -Tf "$temp/rflow.desktop" "$launcher"
    printf 'RFlow %s installed. Open RFlow in the applications menu or run:\n' "$version"
    case ":$PATH:" in *":$bin:"*) printf 'rflow\n' ;; *) printf '"$HOME/.local/bin/rflow"\n' ;; esac
)
install_rflow
