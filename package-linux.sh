#!/usr/bin/env bash
set -euo pipefail
case "$(uname -m)" in
  x86_64) arch=x64 ;;
  aarch64) arch=arm64 ;;
  *) arch="$(uname -m)" ;;
esac
mkdir -p dist/RFlow
install -m 755 target/release/rflow dist/RFlow/rflow
cp README.md LICENSE dist/RFlow/
python3 - <<'PY'
import json
from pathlib import Path
import subprocess

packages = json.loads(subprocess.check_output(["cargo","metadata","--format-version","1","--locked"]))["packages"]
names = {"cairo-rs","cairo-sys-rs","bitflags","sdl2","sdl2-sys","libc",
         "itoa","memchr","serde","serde_core","serde_json","zmij"}
with open("dist/RFlow/THIRD-PARTY.txt","w") as out:
    for package in packages:
        name = package["name"]
        if name not in names:
            continue
        root = Path(package["manifest_path"]).parent
        print(name,package["version"],file=out)
        if name=="sdl2-sys":
            print("Rust bindings under the sdl2 license above.",file=out)
            license_path=root/"SDL"/"LICENSE.txt"
        else:
            license_path=root/"LICENSE-MIT"
            if not license_path.exists():
                license_path=root/"LICENSE"
        print(license_path.read_text(),file=out)
PY
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
tar -czf "dist/RFlow-v$version-linux-$arch.tar.gz" -C dist RFlow
sha256sum dist/*.tar.gz
