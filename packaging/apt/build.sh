#!/usr/bin/env bash
# Run from the repository root with dpkg-dev, apt-utils, curl and desktop-file-utils.
set -euo pipefail
export LC_ALL=C SOURCE_DATE_EPOCH=1798416000
version=0.8.0
base=https://github.com/spp0770/RFlow/releases/download/v$version
out=$PWD/dist/apt
test ! -e "$out" || { echo "Use a clean output directory ($out)" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
mkdir -p "$out/setup/v1"

package() {
    local root=$1 dest=$2
    cat >> "$root/DEBIAN/control" <<EOF
Maintainer: RFlow contributors <spp0770@users.noreply.github.com>
Homepage: https://github.com/spp0770/RFlow
Section: utils
Priority: optional
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
EOF
    dpkg-deb --root-owner-group -Zxz --build "$root" "$dest"
}

# There are no maintainer scripts. Purging rflow-repo removes the source and key.
root=$tmp/repo
mkdir -p "$root/DEBIAN" "$root/etc/apt/"{preferences.d,sources.list.d}
install -Dm644 packaging/apt/rflow-archive-keyring.gpg "$root/usr/share/keyrings/rflow-archive-keyring.gpg"
install -Dm644 LICENSE "$root/usr/share/doc/rflow-repo/copyright"
cat > "$root/DEBIAN/control" <<EOF
Package: rflow-repo
Version: 1
Architecture: all
Description: RFlow APT repository configuration and public signing key
EOF
cat > "$root/etc/apt/sources.list.d/rflow.sources" <<EOF
Types: deb
URIs: https://spp0770.github.io/RFlow/apt/
Suites: stable
Components: main
Architectures: amd64 arm64
Signed-By: /usr/share/keyrings/rflow-archive-keyring.gpg
EOF
cat > "$root/etc/apt/preferences.d/rflow" <<EOF
Package: rflow rflow-repo
Pin: origin "spp0770.github.io"
Pin-Priority: 500

Package: *
Pin: origin "spp0770.github.io"
Pin-Priority: -1
EOF
printf '/etc/apt/%s\n' sources.list.d/rflow.sources preferences.d/rflow > "$root/DEBIAN/conffiles"
package "$root" "$out/setup/v1/rflow-repo.deb"

build_app() {
    local arch=$1 platform=$2 glibc=$3 digest=$4
    local root=$tmp/$arch
    curl -fsSL --retry 3 "$base/RFlow-v$version-linux-$platform.tar.gz" -o "$tmp/release.tar.gz"
    echo "$digest  $tmp/release.tar.gz" | sha256sum -c -
    mkdir -p "$root/DEBIAN" "$root/usr/share/applications" "$out/pool/$arch"
    tar -xzf "$tmp/release.tar.gz" -C "$root" RFlow/{rflow,LICENSE,THIRD-PARTY.txt}
    install -Dm755 "$root/RFlow/rflow" "$root/usr/bin/rflow"
    install -Dm644 docs/rflow.svg "$root/usr/share/icons/hicolor/scalable/apps/rflow.svg"
    install -Dm644 "$root/RFlow/LICENSE" "$root/usr/share/doc/rflow/copyright"
    cat "$root/RFlow/THIRD-PARTY.txt" >> "$root/usr/share/doc/rflow/copyright"
    rm -r "$root/RFlow"
    cat > "$root/usr/share/applications/rflow.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=RFlow
Exec=/usr/bin/rflow
Icon=rflow
Categories=System;Monitor;
Terminal=false
EOF
    desktop-file-validate "$root/usr/share/applications/rflow.desktop"
    cat > "$root/DEBIAN/control" <<EOF
Package: rflow
Version: $version-1
Architecture: $arch
Depends: libc6 (>= $glibc), libgcc-s1, libsdl2-2.0-0, libcairo2
Description: lightweight fan and temperature monitor
 Record sessions, compare logs and tune fan curves on supported hardware.
EOF
    package "$root" "$out/pool/$arch/rflow_${version}-1_$arch.deb"
}
build_app amd64 x64 2.34 1b410309de5e3e2fde85ea079b94ba47178213feb09a849b883d6c171df8a9fd
build_app arm64 arm64 2.39 f9a0c4a7aa8d6c1732bc17056aec5bd84251abb52b48705fc4f8787659fe943b

cd "$out"
for arch in amd64 arm64; do
    dir=dists/stable/main/binary-$arch
    mkdir -p "$dir"
    apt-ftparchive packages "pool/$arch" > "$dir/Packages"
    apt-ftparchive packages setup >> "$dir/Packages"
    gzip -n -9c "$dir/Packages" > "$dir/Packages.gz"
done
apt-ftparchive \
    -o APT::FTPArchive::Release::Origin=RFlow \
    -o APT::FTPArchive::Release::Label=RFlow \
    -o APT::FTPArchive::Release::Suite=stable \
    -o APT::FTPArchive::Release::Codename=stable \
    -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
    -o APT::FTPArchive::Release::Components=main \
    release dists/stable > "$tmp/Release"
mv "$tmp/Release" dists/stable/Release
sha256sum setup/v1/*.deb pool/*/*.deb
