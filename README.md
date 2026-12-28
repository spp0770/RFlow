# RFlow

A small native Rust app for Windows and Linux. See which fan speeds up, smooth short spikes and compare two recordings. Normal launches start read-only.

[Install RFlow](https://spp0770.github.io/RFlow/) · [Download the preview builds](https://github.com/spp0770/RFlow/releases) · [Report a compatibility issue](https://github.com/spp0770/RFlow/issues)

## Get RFlow

### Windows x64

[**Download RFlow for Windows (.zip)**](https://github.com/spp0770/RFlow/releases/download/v0.8.0/RFlow-v0.8.0-windows-x64.zip)

Right-click the downloaded ZIP, choose **Extract All**, then open **RFlow.exe** in the extracted folder. The first launch walks you through sensor access.

Want a Start menu shortcut? Use the [PowerShell installer](#install-with-one-command) instead.

### Debian and Ubuntu

RFlow provides its own signed APT repository. **Once per computer**, [download rflow-repo.deb](https://spp0770.github.io/RFlow/apt/setup/v1/rflow-repo.deb) and open a terminal in the folder containing it. This adds the package source, a key scoped to that source and an APT preference allowing only `rflow` and `rflow-repo` from the host. See [package verification](packaging/README.md) for the setup file checksum and key fingerprint.

```sh
sudo apt install ./rflow-repo.deb && sudo apt update
```

Install RFlow and its dependencies with the usual command.

```sh
sudo apt install rflow
```

Launch **RFlow** from Applications or run `rflow`. Update with your system packages. To uninstall the app and remove the package source, use `sudo apt purge rflow rflow-repo`. This leaves your own settings and recordings in place.

| Build | Minimum glibc | Standalone package without repository setup |
| --- | --- | --- |
| x64 (amd64) | 2.34 | [Download .deb](https://spp0770.github.io/RFlow/apt/pool/amd64/rflow_0.8.0-1_amd64.deb) |
| ARM64 | 2.39 | [Download .deb](https://spp0770.github.io/RFlow/apt/pool/arm64/rflow_0.8.0-1_arm64.deb) |

Choose one installation method. A previous per-user Linux installation in `~/.local/bin` can take priority over the APT copy at `/usr/bin/rflow`.

## Install with one command

Use a regular terminal. These commands run RFlow’s published installer for the current user. Review the [PowerShell script](docs/install.ps1) or [Linux script](docs/install.sh) before running it. Both check the release archive and executable against pinned SHA-256 values.

**Windows x64** · Paste into PowerShell, then open **RFlow** from Start.

```powershell
Invoke-RestMethod https://spp0770.github.io/RFlow/install.ps1 | Invoke-Expression
```

**Linux x64 and ARM64** · Paste into a terminal, then launch **RFlow** from Applications or run `~/.local/bin/rflow`. The app uses [SDL2 and Cairo](#linux).

```sh
curl -fsSL https://spp0770.github.io/RFlow/install.sh | sh
```

Run the same command again to install the version offered on the [install page](https://spp0770.github.io/RFlow/). The installers use versioned folders under `%LOCALAPPDATA%\Programs\RFlow` or `$XDG_DATA_HOME/rflow` (default `~/.local/share/rflow`). They leave profiles, recordings, drivers and sign-in settings alone. If RFlow is already controlling a fan at sign-in, open its tray icon to use that session.

![RFlow Overview showing a replay with example fan and temperature readings](docs/rflow.png)

[Fan curve editor](docs/curve.png) · [Compare two sample recordings](docs/compare.png)

## Start here

For a manual install, extract the archive and open **RFlow.exe** on Windows or **./rflow** on Linux. The first normal Windows launch includes an optional [sensor access check](#windows). The guide asks what you want to do, whether your PC uses liquid cooling and whether another app controls your fans. Choose **I’m not sure** whenever you need to. The guide then suggests one next step based on your answers and the readings available. It never sets a fan speed, changes a curve or starts a recording.

Use the mouse or the up and down arrows to choose, **Enter** to continue and the left arrow to go back. **Skip guide** or **Esc** opens Overview. Revisit **Overview → Setup guide** when you’re disconnected and not recording. A possible pump label is an estimate based on speed. Answers can change tips and which tab opens, but they never identify a device or grant permission to control it.

The first normal launch of a major or minor release opens setup, even if an older release saved answers. RFlow fills in those answers from `guide.json`. Finish or skip once to save `guide-seen-<major>.<minor>.json` beside `profiles.json`. Skipping keeps existing answers. Exiting midway leaves setup pending. Patch updates stay quiet after that. Tray startup and command-line tasks never open a window for setup. Opening a monitor-only tray session can show a pending guide.

### Check for updates

On **Overview**, choose **Check for updates**. When GitHub has a newer build for your computer, including a preview, choose **Update now**. RFlow downloads the archive, checks its SHA-256 digest and replaces the app. You keep your settings, saved curves and recordings. Updates run only when requested. Versions through 0.8.2 need one manual upgrade to a build with this button.

Save any edits and finish recording first. Choose **Restart now** when RFlow is idle, or keep using the current session until you reopen the app. Updating never stops a running fan curve. The previous executable is kept alongside the new one.

After a manual Windows upgrade, open the new **RFlow.exe** and choose **Check for updates**. If Windows still starts an older CPU_FAN copy, **Update now** can use the current signed app to bring it up to date. You can leave the existing session running.

- **Windows** also checks RFlow’s release signature and version. If you enabled CPU_FAN at sign-in, RFlow updates the protected copy too. Windows may ask for administrator permission. The same task and approved curve run at your next sign-in. Monitor-only startup follows the updated app. The button updates the executable, leaving WinGet’s package registration alone.
- **Linux** can update a portable copy you own using `curl`, `sha256sum`, `tar` and `gzip`. For an APT or system installation, use your software manager.

## Explore the dashboard

1. **Overview** highlights up to three readings. Choose **Fans**, **Temperatures** or **Activity** to see all channels. Fans spinning at the first scan appear first. Use the wheel or Page Up and Page Down to browse. Click a reading to see its recent history. A dash means no reading. Use **Rescan** after changing hardware, once you have stopped recording and disconnected the fan in the curve editor.
2. **Fan curve** lets you edit a profile before connecting a fan. Choose **Quiet**, **Balanced** or **Cool**. Drag a green point up for more speed or down for less. Use **Smoothing** to reduce sudden speed changes. Saving a profile does not start fan control.
3. Save all four curve slots with **Ctrl+S**. Revert discards unsaved edits. Version 0.1 profiles retain their order. The four former CPU_FAN and SYS_FAN slots are now Profile 1 through Profile 4. They never bind to physical headers automatically.
4. After the platform setup below, choose **Connect a fan → Scan hardware**. Select a fan and choose **Monitor this fan**. The **Readings** tab shows the measured speed in RPM and your curve’s target as a percentage. RFlow starts in read-only mode.
5. For a case fan, try **Hotter of CPU and GPU** when available. It uses the maximum of the selected CPU and GPU temperature readings. CPU protection remains active. GPU fans are monitor-only. If the graphics driver exposes no supported temperature, the app offers CPU-only operation.

## Start minimized with Windows

The checkbox on **Fan curve** is off by default. In **Monitor only** mode it opens RFlow in the notification area at sign-in without requesting elevation or applying a profile. Clear the checkbox to remove that startup entry before switching modes.

**CPU_FAN** mode is a separate opt-in for a previously tested curve. Save the profile, verify the CPU-only connection and enable control before checking the box. This first automatic control path is limited to the Ryzen 7 7800X3D, Gigabyte X870 AORUS ELITE WIFI7 or ICE, primary IT8696E CPU_FAN and a separate fast CPU_OPT signal. The curve must have a minimum duty of at least 42%. Other machines can use minimized monitoring and the regular manual controls.

RFlow registers a [Windows logon task](https://learn.microsoft.com/en-us/windows/win32/taskschd/logon-trigger-example--xml-) for the current account with administrator access to PawnIO. It stores a protected executable and the approved curve under Program Files. The task starts 15 seconds after sign-in. Firmware retains control until the CPU, motherboard, selected profile, controller, automatic fan mode, two RPM signals and idle conditions match. The startup worker waits for at least 32 fresh samples, then checks the response to an initial full-speed command. Expect a brief ramp. A mismatch prevents takeover or triggers a restore attempt. **CPU_OPT and all other channels stay read-only during this session.** Never rely on tachometer speeds alone to prove wiring. Disable startup before changing cooling hardware.

Click the tray icon to reopen RFlow. Unchecking the box removes the sign-in entry and leaves the current session alone. **Restore & stop** releases the current fan. To replace a startup curve, uncheck the box and enable it again after verifying the new profile. An edited profile or a different selected slot prevents automatic control.

Starting with 0.8.1, the CPU_FAN task runs a short local check before starting the controller. After a WinGet upgrade, the next sign-in can use the newer RFlow release from the default user or machine portable package folder. The protected helper verifies the RFlow release signature, keeps the previous executable as `RFlow.previous.exe` and replaces only the program. It leaves the hardware binding and profile intact. Older, unsigned or damaged packages are ignored. There is no background updater or network request at sign-in. Custom WinGet package roots require a manual upgrade.

Tasks created before 0.8.1 lack this helper. To migrate one manually, disable the old sign-in entry, restore and exit, then enable sign-in from a verified newer build with your saved CPU_FAN curve running. Recheck the selected profile before enabling it.

## Record a fan burst

Choose **Record** from any tab. In **Recordings**, click the duration to cycle between 5, 15, 30 and 60 minutes or manual stop with a 24-hour limit. You can switch tabs or minimize RFlow while recording. **Stop** saves early. Recording never enables control. If a curve is already controlling a fan, it keeps running. The GUI logs the latest filtered temperature and applied duty reported by that controller, leaving those columns blank otherwise.

Files stay local in `%LOCALAPPDATA%\RFlow\logs` or `$XDG_CONFIG_HOME/rflow/logs` (default `~/.config/rflow/logs`). On Windows, full recording requires PawnIO and an administrator session. Without them the GUI still reads available GPU telemetry and CPU activity.

For a custom duration, use a fresh filename and an existing directory. Redirect Windows output through the PowerShell pipeline to wait for the GUI executable and see any errors.

```powershell
.\RFlow.exe --sensors | Out-Host
.\RFlow.exe --record 300 .\session.csv | Out-Host
.\RFlow.exe --record-gpus 120 .\graphics.csv | Out-Host
```

```sh
./rflow --sensors
./rflow --record 300 ./session.csv
```

- **Timing**. Each row begins with Unix time in milliseconds, monotonic elapsed milliseconds and the time spent reading that row in milliseconds. RFlow aims for one scan every 250 ms. Devices can update more slowly. A blank means unavailable. Zero RPM can mean a stopped fan, a disabled tachometer or an empty header. The first CPU usage value needs a second sample.
- **Windows**. RFlow checks CPU package temperature, supported [AMD CCDs](https://github.com/torvalds/linux/blob/master/drivers/hwmon/k10temp.c), board RPM and graphics telemetry. On Gigabyte X870 AORUS ELITE WIFI7 and ICE boards, the IT8696E and optional [IT87952E](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/v0.9.6/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs) maps cover eight headers and seven temperatures. CPU_OPT, SYS_FAN4, FAN5_PUMP and FAN6_PUMP stay read-only. Header names cannot identify the attached device.
- **Graphics**. RFlow queries the installed drivers for Radeon SoC temperature and NVIDIA utilization, individual fan RPM and percentages. [Extended NVIDIA temperature queries](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/v0.9.6/LibreHardwareMonitorLib/Hardware/Gpu/NvidiaGpu.cs) are best effort on selected RTX families. Hot spot and memory junction are diagnostic readings only.
- **Linux**. The recorder reads accessible hwmon temperature and fan inputs, [thermal zones](https://github.com/torvalds/linux/blob/master/Documentation/ABI/testing/sysfs-class-thermal), [CPU usage counters](https://www.kernel.org/doc/html/latest/filesystems/proc.html) and [GPU activity](https://docs.kernel.org/gpu/amdgpu/thermal.html) when available. Two drivers may expose the same physical sensor. No graphical session is needed for either command.

When you hear the noise, click **Mark burst** or note the time. The desktop recorder counts clicks in the next row’s `burst_marker` field. Look for an RPM increase around that time, then compare temperatures in the preceding seconds. Check whether the pattern repeats. A temperature peak alone cannot identify the source of a sound.

## Compare recordings

1. Open **Recordings**. Click one file for **View recording** or choose a second for **Compare recordings**. Click a selected row again to clear it. **Compare latest two** opens the two most recently modified CSVs in this folder, older first. **Browse files** lets you open another folder. You can also drop CSV files into RFlow.
2. In **Compare recordings**, hover to inspect both charts at the same elapsed time. **Next mark** visits a marked sample and **Zoom at cursor** enlarges the surrounding interval. **Full session** resets the view. A and B use a shared scale for each chart. Select the sensor buttons to change channels. Identical labels pair automatically. For different PCs, pick the A sensor first, then choose a corresponding B sensor in the same unit.
3. Check whole-run minimum, mean, maximum and burst counts. A burst here is a group of readings at or above 1,800 RPM with gaps of at most two seconds. A sustained high-speed pump can count as one group. Compare equivalent workloads and fan models before drawing conclusions.

The viewer accepts RFlow sensor CSVs up to 512 MiB and retains up to 4,096 marker positions per file. It calculates statistics from all available readings and keeps bounded chart data. Long recordings group samples into wider time intervals, preserving low and high values. The cursor shows the last available reading in its interval. The CSV keeps the original samples.

## Passive pump detection

**Overview** and **Compare recordings** automatically compare motherboard RPM channels without sending a test pulse. To check a previous RFlow recording offline, use `.\RFlow.exe --identify .\session.csv | Out-Host` in PowerShell or `./rflow --identify ./session.csv` on Linux. Reading a CSV needs no administrator privileges or driver access.

The first detector covers common AIO layouts with a roughly 2,100 RPM radiator fan group and a separate, faster pump. It looks for a unique pair of named CPU or pump headers, a sustained high speed on one channel and two distinct low-to-high transitions on the other. It needs at least 120 samples. The roles can be reversed. Missing data, competing candidates and overlapping ranges can leave the result unresolved. See the [matching rules](src/identify.rs).

**Estimates cannot verify wiring.** Tachometers report speed. A splitter can hide other devices, a fast fan can resemble a pump and a slower pump may go undetected. The detector never grants control. The native worker keeps headers observed at 2,400 RPM or more during discovery or passive monitoring read-only for that connection, including fast fans. Reserved header protections still apply. An unknown connector must stay read-only.

## Compatibility

**Physical control is experimental.** The app discovers devices on each PC. Driver access, sensor names, firmware and wiring determine which fans can be controlled. It can monitor temperatures even when no fan tachometer is exposed. Control requires a supported CPU sensor, a verified cooling fan, matching output and healthy RPM. Only one selected fan is controlled at a time.

| Platform | Monitoring | Eligible outputs |
| --- | --- | --- |
| Windows x64 | AMD Tctl or Intel package temperature, WDDM GPU telemetry, selected ITE and Nuvoton tachometers | Exact board, controller and header matches in the [native map](src/pawn/fan.rs) with recognized automatic modes |
| Linux x64 and ARM64 | Linux hwmon, including coretemp, k10temp, zenpower, supported CPU thermal zones and selected GPU drivers | Supported Nuvoton NCT and ITE IT87 family chips exposing writable numbered PWM and mode files in a recognized automatic mode |

**Monitor only** means RFlow will decline writes. Reasons include missing PWM access, conflicting names, an existing manual setting on Linux or a reserved header. Many laptops, USB hubs, embedded controllers, virtual machines and vendor-specific boards restrict access. Drivers can expose generic names or number fan and PWM channels differently. A matching number alone cannot confirm physical wiring. Never use an unidentified header or a pump.

On Windows, board and graphics discovery can still work when CPU temperature is unavailable. For selected recognized chips without a board-specific temperature map, **Overview** labels common [ITE](https://github.com/torvalds/linux/blob/master/drivers/hwmon/it87.c) and [Nuvoton](https://github.com/torvalds/linux/blob/master/drivers/hwmon/nct6775-core.c) inputs by index. These inputs can be unconnected, duplicate another sensor or have unknown placement. They are for observation only. Automatic discovery never expands the supported set of writable outputs.

### Windows

On Windows 10 or 11 x64, **RFlow.exe is the entire app**. The UI, fan curves, watchdog and hardware worker are Rust. The default build uses the installed drivers directly. It needs no .NET runtime, PowerShell setup, extra monitoring application or background RFlow service. Recent releases carry RFlow’s own update signature. They have no Windows Authenticode certificate, so Windows may show an unknown publisher.

1. Extract the ZIP into a trusted folder and open RFlow. **Sensor access** checks the [PawnIO driver](https://pawnio.eu/), the current app permissions and whether RFlow can open the device. You can continue with limited readings at any time before setup. If you finished the guide in an earlier build, use **Overview → Sensor access** when readings are limited, or reopen **Overview → Setup guide**.
2. If prompted, save or revert unsaved curve edits first. Choose **Reopen as administrator** and review the Windows prompt for your copy of RFlow. Approving reopens the entire app with administrator rights for this session and scans again. Canceling leaves the original window open. Using credentials for a different Windows account opens that account’s settings. There is no automatic permission prompt at normal launch.
3. If PawnIO is missing, choose **Install PawnIO** to install the signed driver for all users on this computer. Other applications can also use this driver. RFlow downloads the [official 2.2.0 installer](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0) over HTTPS, verifies its size, pinned SHA-256 and Windows signature, then runs the [standard install command](https://github.com/microsoft/winget-pkgs/blob/master/manifests/n/namazso/PawnIO/2.2.0/namazso.PawnIO.installer.yaml) without a second wizard. You can cancel the download before installation starts. RFlow does not install the unrestricted edition, replace an existing driver or restart Windows.
4. RFlow rescans after setup. If a restart is requested, restart Windows when convenient. Use **Check again** after a manual install or repair. A working driver does not guarantee every sensor is exposed. Windows setup is separate from Linux hardware discovery and the optional sign-in task.
5. To consider fan control, close competing controllers, use **Fan curve → Connect a fan** and compare readings with the firmware and your wiring. Scanning selects configuration devices and register banks but never changes fan settings. RFlow embeds the [signed hardware modules](vendor/pawnio).

**Diagnostics** work in PowerShell with output redirected because RFlow is a GUI executable. `.\RFlow.exe --list-gpus | Out-Host` reads Windows graphics driver telemetry without PawnIO or elevation. `.\RFlow.exe --list | Out-Host` inventories live sensors with PawnIO. Each F row shows the temporary index, device, RPM and eligibility. A dash in the final column means the header is eligible for confirmation.

The native worker targets single-socket desktops with AMD families 17h through 1Ah or an Intel package thermal sensor. It uses [Windows graphics driver queries](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/d3dkmthk/nf-d3dkmthk-d3dkmtqueryadapterinfo) for GPU temperatures and optional fan RPM. Availability depends on WDDM and the installed graphics driver. Gaming mode uses the hottest reading across the CPU and reporting adapters. If a selected temperature disappears, the worker ends the session and attempts to restore control.

| Native Windows controller | Boards eligible for control | Eligible headers |
| --- | --- | --- |
| IT8696E | Gigabyte X870 AORUS ELITE WIFI7 including ICE, X870E AORUS PRO including ICE, X870E AORUS XTREME AI TOP | CPU_FAN and SYS_FAN1–3 |
| IT8689E | Selected Gigabyte B650, B650M, B650E, X670E, Z690 and Z790 models listed in [fan.rs](src/pawn/fan.rs) | CPU_FAN and SYS_FAN1–2, plus SYS_FAN3 where mapped as a fan only |
| NCT6799D or NCT6701D | ASUS PRIME B650-PLUS or PRIME X870-P respectively | CPU_FAN and CHA_FAN1–3 |

These are candidate routes based on [published motherboard mappings](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/v0.9.6/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs). They have been tested with simulated registers. Hardware revisions and wiring still need physical verification. Unmapped channels, auxiliary Gigabyte controllers, pump headers, CPU_OPT and firmware locks are never enabled by the native Windows worker. RPM monitoring may still be available on [other chips](src/pawn/lpc.rs).

**Optional compatibility mode** is for users with the older [v0.2.0 adapter](https://github.com/spp0770/RFlow/releases/tag/v0.2.0). If you need its broader discovery, prepare that version separately using its instructions, place its trusted `hardware` folder next to the new executable, and launch `RFlow.exe --legacy`. This explicitly runs the old .NET and LibreHardwareMonitor worker with its own matching rules. It is never downloaded or launched automatically. Always verify its header labels independently.

### Linux

The desktop app uses SDL2 and Cairo with a graphical session (X11 or Wayland as supported by SDL). On Debian or Ubuntu, install the runtime libraries with `sudo apt install libsdl2-2.0-0 libcairo2`. The binaries are built on Ubuntu 22.04 x64 and Ubuntu 24.04 ARM64. Build from source for older or different distributions if needed.

Use `./rflow --list` for a read-only inventory without a display. The first line lists CPU and GPU sources. Each fan line lists a temporary index, device, RPM and reason for read-only access. A dash in the last field means eligible for manual confirmation. Indexes expire after each scan.

Linux reads the [kernel hwmon interface](https://docs.kernel.org/hwmon/sysfs-interface.html) under `/sys/class/hwmon`. Real control requires read and write access to the selected device's `pwmN` and `pwmN_enable` files. Have the administrator grant access only to the verified channel using a device-specific rule. Keep the GUI unprivileged. Never grant global write access to sysfs. The adapter holds open device files to avoid following renumbered devices and requests an advisory lock before taking control. Existing manual modes and unknown control protocols are left alone.

## Before enabling control

- Check the fan's physical connection, firmware control mode and baseline RPM. Keep a working firmware cooling curve. Close other controllers. Confirm reliable operation at 40% duty, and verify that the thermal limits below suit your processor and cooler.
- After three healthy readings, **Enable control** opens a separate confirmation screen. Watch temperatures and verify that the correct fan responds. The first request is 100% before a gradual reduction.
- Minimize to keep control active (Windows uses the tray). **Esc**, **Restore & stop** and normal exit request restoration. A lost pipe or 2.2-second request timeout also triggers a restore attempt. Windows requests release on suspend. The Rust worker also checks for time gaps on resume.
- The adapter rejects unsafe commands, missing readings, stalls and mismatched duty readback. A driver hang, stale sensor, forced adapter termination or system crash can leave a manual setting in place. If restoration is uncertain, check cooling and reboot. Do not rely on software alone for thermal protection.

## Quiet profile

Every 500 ms the controller takes the median of three temperature readings and applies a seven-second exponential filter. It interpolates six curve points and limits changes to five percentage points per second going up and two going down. After an increase, it waits eight seconds before slowing down. A one-point deadband reduces small downward corrections.

Raw heat overrides acoustic settings. These are fixed RFlow defaults, not hardware-specific limits. The Linux backend blocks control when a detected CPU critical threshold is below 89°C. Native Windows does the same for an Intel thermal target below 89°C. Other thresholds may be unavailable.

| Raw temperature | Minimum requested duty |
| --- | --- |
| Below 78°C | 40% |
| 78°C to under 80°C | 75% |
| 80°C to under 83°C | 90% |
| 83°C and above | 100%, held until below 76°C, then normal release rules |

Settings live in `%LOCALAPPDATA%\RFlow\profiles.json` or `$XDG_CONFIG_HOME/rflow/profiles.json` (default `~/.config/rflow/profiles.json`). Saving a profile alone never grants control. The optional Windows CPU_FAN sign-in binding is stored separately.

## Build and test

Use current stable Rust. On Windows use the MSVC Rust toolchain, Visual Studio C++ Build Tools and the Windows SDK. On Debian or Ubuntu install `build-essential pkg-config libsdl2-dev libcairo2-dev`.

```sh
cargo build --release --locked
cargo test --locked
cargo run --release --example bench
```

On Windows, `./Build.ps1` checks the pinned modules, runs all tests including a Rust pipe fixture, and produces the portable ZIP. On Linux, `bash package-linux.sh` packages the release executable and licenses using Python 3. The benchmark excludes rendering and device I/O. Tests use temporary hwmon fixtures and a simulated fan. They cannot validate physical wiring or restoration.

The controller, UI state and protocol are shared Rust code. One background thread supplies Overview and the CSV recorder. The dashboard retains at most 120 display samples per channel. Connecting a curve launches a separate copy of the executable for the control watchdog. The Windows UI uses Win32/GDI+ and the Linux UI uses SDL2/Cairo. No embedded browser or remote telemetry.

## License

RFlow’s own code is [MIT licensed](LICENSE). The unmodified [PawnIO modules](vendor/pawnio) are LGPL-2.1-or-later. Their sources, headers, license and rebuild instructions are included in this repository. The separately installed [PawnIO driver](https://github.com/namazso/PawnIO) and the optional legacy adapter’s dependencies retain their own licenses.
