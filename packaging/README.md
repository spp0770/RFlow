# RFlow packages

## Verify the APT setup download

Run this in the folder where you saved [rflow-repo.deb](https://spp0770.github.io/RFlow/apt/setup/v1/rflow-repo.deb). Compare the checksum before installing the file. The setup package adds a third-party source for RFlow and its configuration package. It does not install a service or run maintainer scripts.

```sh
echo '3adee14ae89d49dafc5cd16682b39b8e55875ddc819896ceb8b9bfe3b55a2316  rflow-repo.deb' | sha256sum -c -
dpkg-deb --contents rflow-repo.deb
```

The OpenPGP signing key fingerprint is **26FB 11F3 FBE7 F319 F5FB 0670 1D16 3687 37ED F577**. You can [inspect the public key](apt/rflow-archive-keyring.gpg) or display the installed fingerprint with `gpg --show-keys --fingerprint /usr/share/keyrings/rflow-archive-keyring.gpg`. The current key expires on 27 December 2029.

The source uses [Signed-By](https://wiki.debian.org/DebianRepository/UseThirdParty) with a dedicated keyring. The APT preference blocks other packages from the same host, `spp0770.github.io`. Purge `rflow-repo` to remove this source, preference and key. For installation commands see the [install page](https://spp0770.github.io/RFlow/#apt).

## Release checklist

For new WinGet manifests and Debian packages, describe RFlow as a lightweight fan curve manager. The default **Fan curve** tab lets users tune fan response. **Sensors** shows live fan speeds and temperatures. Keep published package descriptions with their original versions.

- For the official Windows ZIP, use `./Build.ps1 -SignRelease` from a reviewed checkout in elevated PowerShell 7 under the signing account. The default development build is unsigned and will be ignored by the sign-in helper. The maintainer's P-256 private key is stored outside Git and CI in a DPAPI-protected, administrator-readable file. Keep a secure backup independent of the public verification key in `windows/release.pub`.
- The last 70 bytes of a signed executable hold three little-endian 16-bit version numbers and a 64-byte P1363 signature over the domain separator, version and executable. This RFlow signature is independent of Windows Authenticode. Verify the archive hash before launching the extracted binary. Its `--verify-release` self-test must return exit code 0. Check the installed file under WinGet's default package root before publishing the manifest.

- Update [the WinGet files](winget/0.7.0) using the immutable versioned URL and the SHA-256 of the Windows archive. Update the version and executable checks in the [Packages workflow](../.github/workflows/packages.yml). Validate and install on a disposable runner before submitting the three files to [WinGet](https://learn.microsoft.com/en-us/windows/package-manager/package/repository).
- Update the version, release timestamp, minimum libc versions and Linux archive hashes in [build.sh](apt/build.sh). Update the expected versions and executable hashes in [test.sh](apt/test.sh). Never replace a published package with different contents under the same version. Increment the Debian revision for packaging changes.
- On a clean Ubuntu build host run `bash packaging/apt/build.sh`, or use the verified `unsigned-apt` artifact for a trusted commit of the Packages workflow. Check each package's contents, control data, permissions, executable and embedded public key against the intended release before signing. Compare the package hashes to both indexes and the index hashes to `Release`.
- Sign `dist/apt/dists/stable/Release` with the archive key offline. Create a SHA-256 clear signature named `InRelease` and an armored detached signature named `Release.gpg`. Keep private key material out of Git and CI. Verify both signatures against the published key before copying the archive into `docs/apt/`. Preserve older package URLs for cached indexes.
- Run the Packages workflow on the checked-in repository. After Pages deploys, run it again with **Test the public APT repository** selected. The install jobs make system changes and belong on disposable runners only. The [first public test](https://github.com/spp0770/RFlow/actions/runs/52283587711) covers Debian 12 x64, Ubuntu 22.04 x64, Ubuntu 24.04 ARM64 and the Windows x64 WinGet manifest.
- Before the signing key expires, ship a new version of `rflow-repo` containing both public keys, signed through the current repository. Allow time for users to upgrade before switching the signing key. Keep the setup download, fingerprint, checksums and install page in sync.
