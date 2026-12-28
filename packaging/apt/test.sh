#!/usr/bin/env bash
# Run only on a disposable, native Debian/Ubuntu test system as root.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
root=$PWD
cd "$(mktemp -d)"
chmod 755 .
setup=setup/v1/rflow-repo.deb
source_file=/etc/apt/sources.list.d/rflow.sources
key=/usr/share/keyrings/rflow-archive-keyring.gpg
test ! -e "$source_file" && test ! -e "$key" || exit 1
apt-get update -qq
apt-get install -y --no-install-recommends ca-certificates curl desktop-file-utils xvfb xauth fonts-dejavu-core
case "$1" in
    live) curl -fsSL --retry 3 "https://spp0770.github.io/RFlow/apt/$setup" -o rflow-repo.deb ;;
    checkout) cp "$root/docs/apt/$setup" rflow-repo.deb ;;
    *) exit 2 ;;
esac
cmp "$root/docs/apt/$setup" rflow-repo.deb
apt install -y ./rflow-repo.deb
cmp "$root/packaging/apt/rflow-archive-keyring.gpg" "$key"
grep -Fx "Signed-By: $key" "$source_file"
grep -Fx "URIs: https://spp0770.github.io/RFlow/apt/" "$source_file"
if [ "$1" = checkout ]; then
    cp -r "$root/docs/apt" archive
    sed -i "s|^URIs: .*|URIs: file:$PWD/archive/|" "$source_file"
fi
apt update -o APT::Update::Error-Mode=any
apt-cache policy rflow
apt install -y rflow
test "$(dpkg-query -W -f='${Version}' rflow)" = '0.7.0-1'
case "$(dpkg --print-architecture)" in
    amd64) sha=a48ad127945d6779ea9cdb17874f66dd81852439ccc535d973d4d231ed354bd3 ;;
    arm64) sha=323fbc566473644c51168aae19326d5c3dd7b558848b5a3baa1dbf795224947f ;;
    *) exit 1 ;;
esac
echo "$sha  /usr/bin/rflow" | sha256sum -c -
desktop-file-validate /usr/share/applications/rflow.desktop
runuser -u nobody -- env HOME=/tmp xvfb-run -a /usr/bin/rflow --smoke-test
apt purge -y rflow rflow-repo
for path in /usr/bin/rflow /usr/share/applications/rflow.desktop "$source_file" "$key" /etc/apt/preferences.d/rflow; do
    test ! -e "$path"
done
