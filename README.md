# RFlow

A lightweight fan-curve editor for Windows and Linux. Smooth short CPU spikes, respond to sustained heat and compare your target with live RPM while gaming.

[Download the preview builds](https://github.com/spp0770/RFlow/releases) · [Report a compatibility issue](https://github.com/spp0770/RFlow/issues)

![RFlow's Quiet profile, response sliders and simulated CPU spikes](https://raw.githubusercontent.com/spp0770/RFlow/main/docs/rflow.png)

## Start here

1. Extract the archive and run **RFlow.exe** on Windows or **./rflow** on Linux. Simulation needs no device access or network. A dash in the RPM field means there is no speed reading.
2. Select a profile and try **Quiet**, **Balanced** or **Cool**. Drag the green points or press Tab and use the arrow keys. Use **Test spike**, **Test load** and **Test heat** to compare how the curve reacts. These buttons only change sample data.
3. Save all four curve slots with **Ctrl+S**. Revert discards unsaved edits. Version 0.1 profiles retain their order. The four former CPU_FAN and SYS_FAN slots are now Profile 1 through Profile 4. They never bind to physical headers automatically.
4. After the platform setup below, choose **Connect hardware → Scan hardware**. Select a fan and **Monitor selection**. The first connection is read-only. You can compare the current temperature, smoothed reading, target and speed with a game running.
5. For a case fan, try **Gaming** when available. It uses the maximum of the selected CPU and GPU temperature readings. CPU protection remains active. GPU fans are monitor-only. If the graphics driver exposes no supported temperature, the app offers CPU-only operation.

## Compatibility

**Physical control is experimental.** The app discovers devices on each PC. Driver access, sensor names, firmware and wiring determine which fans can be controlled. It can monitor temperatures even when no fan tachometer is exposed. Control requires a supported CPU sensor, a verified cooling fan, matching output and healthy RPM. Only one selected fan is controlled at a time.

| Platform | Monitoring | Eligible outputs |
| --- | --- | --- |
| Windows x64 | LibreHardwareMonitor CPU package, Core Max, CPU Cores, Tctl/Tdie and GPU Core sensors when present | Super I/O channels whose fan and control indexes and normalized labels match on the same controller |
| Linux x64 and ARM64 | Linux hwmon, including coretemp, k10temp, zenpower, supported CPU thermal zones and selected GPU drivers | Supported Nuvoton NCT and ITE IT87 family chips exposing writable numbered PWM and mode files in a recognized automatic mode |

**Monitor only** means RFlow will decline writes. Reasons include missing PWM access, conflicting names, an existing manual setting on Linux or a reserved header. Many laptops, USB hubs, embedded controllers, virtual machines and vendor-specific boards restrict access. Drivers can expose generic names or number fan and PWM channels differently. A matching number alone cannot confirm physical wiring. Never use an unidentified header or a pump.

### Windows

Use a trusted folder on 64-bit Windows 10 or 11. Run `./Get-Hardware.ps1` from PowerShell as a normal user in the extracted folder. It checks the SHA-256 of [LibreHardwareMonitor 0.9.6](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/tag/v0.9.6) and compiles the optional adapter with the Windows .NET Framework compiler. Skip this if you built with Build.ps1. Install the official signed [PawnIO driver](https://pawnio.eu/) separately, then run RFlow as administrator for live access. RFlow does not install drivers or services. The preview executables are unsigned.

### Linux

The desktop app uses SDL2 and Cairo with a graphical session (X11 or Wayland as supported by SDL). On Debian or Ubuntu, install the runtime libraries with `sudo apt install libsdl2-2.0-0 libcairo2`. The binaries are built on Ubuntu 22.04 x64 and Ubuntu 24.04 ARM64. Build from source for older or different distributions if needed.

Use `./rflow --list` for a read-only inventory without a display. The first line lists CPU and GPU sources. Each fan line lists a temporary index, device, RPM and reason for read-only access. A dash in the last field means eligible for manual confirmation. Indexes expire after each scan.

Linux reads the [kernel hwmon interface](https://docs.kernel.org/hwmon/sysfs-interface.html) under `/sys/class/hwmon`. Real control requires read and write access to the selected device's `pwmN` and `pwmN_enable` files. Have the administrator grant access only to the verified channel using a device-specific rule. Keep the GUI unprivileged. Never grant global write access to sysfs. The adapter holds open device files to avoid following renumbered devices and requests an advisory lock before taking control. Existing manual modes and unknown control protocols are left alone.

## Before enabling control

- Check the fan's physical connection, firmware control mode and baseline RPM. Keep a working firmware cooling curve. Close other controllers. Confirm reliable operation at 40% duty, and verify that the thermal limits below suit your processor and cooler.
- After three healthy readings, **Enable control** opens a separate confirmation screen. Watch temperatures and verify that the correct fan responds. The first request is 100% before a gradual reduction.
- Minimize to keep control active (Windows uses the tray). **Esc**, **Restore & stop** and normal exit request restoration. A lost pipe or 2.2-second request timeout also triggers a restore attempt. Windows requests release on suspend. Linux checks for time gaps on resume.
- The adapter rejects unsafe commands, missing readings, stalls and mismatched duty readback. A driver hang, stale sensor, forced adapter termination or system crash can leave a manual setting in place. If restoration is uncertain, check cooling and reboot. Do not rely on software alone for thermal protection.

## Quiet profile

Every 500 ms the controller takes the median of three temperature readings and applies a seven-second exponential filter. It interpolates six curve points and limits changes to five percentage points per second going up and two going down. After an increase, it waits eight seconds before slowing down. A one-point deadband reduces small downward corrections.

Raw heat overrides acoustic settings. These are fixed RFlow defaults, not hardware-specific limits. The Linux backend blocks control when a detected CPU critical threshold is below 89°C. Other thresholds may be unavailable.

| Raw temperature | Minimum requested duty |
| --- | --- |
| Below 78°C | 40% |
| 78°C to under 80°C | 75% |
| 80°C to under 83°C | 90% |
| 83°C and above | 100%, held until below 76°C, then normal release rules |

Settings live in `%LOCALAPPDATA%\RFlow\profiles.json` or `$XDG_CONFIG_HOME/rflow/profiles.json` (default `~/.config/rflow/profiles.json`). Control permission is never saved.

## Build and test

Use current stable Rust. On Windows use MSVC, Visual Studio C++ Build Tools, the Windows SDK and .NET Framework 4.8. On Debian or Ubuntu install `build-essential pkg-config libsdl2-dev libcairo2-dev`.

```sh
cargo build --release --locked
cargo test --locked
cargo run --release --example bench
```

On Windows, `./Build.ps1` prepares the local app with its optional hardware adapter, runs the mock adapter and pipe tests, and produces the lightweight zip. On Linux, `bash package-linux.sh` packages the release executable and licenses using Python 3. The benchmark excludes rendering and device I/O. Tests use temporary hwmon fixtures and a simulated fan. They cannot validate physical wiring or restoration.

The controller, UI state and protocol are shared Rust code. Windows uses Win32/GDI+ with an optional C# hardware helper. Linux runs a separate Rust hwmon worker. No embedded browser or telemetry.

## License

RFlow is [MIT licensed](LICENSE). The optional [LibreHardwareMonitor library](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/tree/v0.9.6) is distributed by its authors under MPL 2.0. Its dependencies and [PawnIO](https://github.com/namazso/PawnIO) retain their own licenses.
