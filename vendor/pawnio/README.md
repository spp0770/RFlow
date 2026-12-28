# Embedded PawnIO modules

RFlow uses the unmodified signed AMDFamily17, IntelMSR and LpcIO modules from [PawnIO.Modules 0.2.12](https://github.com/namazso/PawnIO.Modules/releases/tag/0.2.12) by namazso and contributors. The modules are covered by [LGPL 2.1 or later](COPYING) and the headers retain their individual licenses. The Windows driver is installed separately.

The SHA-256 digest of release_0_2_12.zip is 09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d. The contributor packaging script checks each extracted binary against its pinned SHA-256 digest. The corresponding Pawn sources and include directory are from [commit 40a95f0](https://github.com/namazso/PawnIO.Modules/tree/40a95f0c812b09f78e05b2d5aa4614cbcef67b0a). See the [upstream build instructions](https://github.com/namazso/PawnIO.Modules/blob/0.2.12/.github/workflows/ci.yml) for the Pawn compiler and flags.

To relink the application with replacement modules, replace the relevant .bin files here and run `cargo build --release --locked` from the repository root. No code signing key is needed to rebuild RFlow. The official PawnIO driver checks module signatures independently. A locally compiled Pawn module will need an upstream signature for use with this driver. Do not disable driver signature enforcement.
