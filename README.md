# <img src="docs/rflow.svg" width="38" height="38" align="absmiddle" alt=""> RFlow

RFlow is a lightweight fan curve manager for Windows and Linux, built in Rust. Use **Fan curve** to set how a fan responds to temperature. Open **Sensors** to see live fan speeds and temperatures. RFlow starts read-only on a normal launch.

[**Download the newest preview**](https://github.com/spp0770/RFlow/releases) · [Installation guide](https://spp0770.github.io/RFlow/) · [Report a compatibility issue](https://github.com/spp0770/RFlow/issues)

## Get RFlow

This guide covers v0.13.0. Open [GitHub Releases](https://github.com/spp0770/RFlow/releases) and expand **Assets** under the newest preview. The APT packages and one-command installers still provide **v0.8.0**, which requires a manual upgrade.

### Windows x64

On [GitHub Releases](https://github.com/spp0770/RFlow/releases), download the file ending in `windows-x64.zip`. Right-click the ZIP, choose **Extract All**, then open **RFlow.exe** in the extracted folder. The first launch walks you through sensor access.

If you need the older **v0.8.0** build, use its [ZIP](https://github.com/spp0770/RFlow/releases/download/v0.8.0/RFlow-v0.8.0-windows-x64.zip) or [PowerShell installer](#install-with-one-command).

### Linux x64 and ARM64

On [GitHub Releases](https://github.com/spp0770/RFlow/releases), download the file ending in `linux-x64.tar.gz` or `linux-arm64.tar.gz` for your computer. Extract it to a folder you own, then run `./rflow` inside the extracted **RFlow** folder. The desktop app needs [SDL2 and Cairo](#linux).

### Debian and Ubuntu

The signed APT repository currently provides **v0.8.0**. For newer builds, use the [portable Linux download](#linux-x64-and-arm64).

**Once per computer**, [download rflow-repo.deb](https://spp0770.github.io/RFlow/apt/setup/v1/rflow-repo.deb) and open a terminal in the folder containing it. This adds the package source, a key scoped to that source and an APT preference allowing only `rflow` and `rflow-repo` from the host. See [package verification](packaging/README.md) for the setup file checksum and key fingerprint.

```sh
sudo apt install ./rflow-repo.deb && sudo apt update
```

Install RFlow and its dependencies with the usual command.

```sh
sudo apt install rflow
```

Launch **RFlow** from Applications or run `rflow`. Update with your system packages. To uninstall the app and remove the package source, use `sudo apt purge rflow rflow-repo`. This leaves your settings and saved curves in place.

| Build | Minimum glibc | Standalone package without repository setup |
| --- | --- | --- |
| x64 (amd64) | 2.34 | [Download .deb](https://spp0770.github.io/RFlow/apt/pool/amd64/rflow_0.8.0-1_amd64.deb) |
| ARM64 | 2.39 | [Download .deb](https://spp0770.github.io/RFlow/apt/pool/arm64/rflow_0.8.0-1_arm64.deb) |

Choose one installation method. A previous per-user Linux installation in `~/.local/bin` can take priority over the APT copy at `/usr/bin/rflow`.

## Install with one command

These commands install **v0.8.0** for the current user. For the newest preview, [download a release archive](#get-rflow). Use a regular terminal and review the [PowerShell script](docs/install.ps1) or [Linux script](docs/install.sh) before running it. Both check the release archive and executable against pinned SHA-256 values.

**Windows x64** · Paste into PowerShell, then open **RFlow** from Start.

```powershell
Invoke-RestMethod https://spp0770.github.io/RFlow/install.ps1 | Invoke-Expression
```

**Linux x64 and ARM64** · Paste into a terminal, then launch **RFlow** from Applications or run `~/.local/bin/rflow`. The app uses [SDL2 and Cairo](#linux).

```sh
curl -fsSL https://spp0770.github.io/RFlow/install.sh | sh
```

The installers use versioned folders under `%LOCALAPPDATA%\Programs\RFlow` or `$XDG_DATA_HOME/rflow` (default `~/.local/share/rflow`). They leave profiles, drivers and sign-in settings alone. If RFlow already starts with Windows, open it from the notification area.

## Start here

Open **RFlow.exe** on Windows or **./rflow** on Linux. On Windows, setup starts by checking [PawnIO and sensor access](#windows).

1. Choose **Water cooling**, **Air cooling** or **I’m not sure**. A water cooler usually has two tubes leading to a radiator.
2. Choose **CPU**, **GPU**, **Both** or **I’m not sure**. With **CPU** or **Both**, [**Include case fans**](docs/setup-fans.png) is checked by default. Clear it to leave case fans alone. Setup suggests clearly labeled, spinning case fans on a separate curve following CPU temperature. Graphics fans follow the hottest selected GPU. Suspected pumps stay off the list.
3. Choose **Quiet**, **Balanced** (recommended) or **Cool**. [**Review fans**](docs/setup-review.png) shows the actual fan names, temperatures and speeds before anything changes.
4. [Check the cooling limits](#before-enabling-control). If the listed fans are correct, check the box and choose **Enable Control**. RFlow starts the preset immediately. **Restore & stop** releases the fans. The preset applies for this session and leaves your saved profiles, groups and Windows sign-in choices intact. You can [enable Windows startup](#start-minimized-with-windows) separately.

![RFlow setup with Balanced selected](docs/setup.png)

If you choose **I’m not sure** for fan control, you can finish without changing fan speeds. Setup requires a clearly identified CPU_FAN. For water or unknown cooling, it also checks for a separate, fast, read-only pump signal. A speed pattern cannot prove wiring. Setup lists supported spinning graphics fans only. When a requested fan type is unavailable, choose **Check again**, go back, or finish without control.

Use the mouse or arrow keys to choose, **Enter** to continue and the left arrow to go back. On the Fans step, **Space** toggles case fans when available. On the final review, **Space** toggles the safety check and **Enter** enables control only after that check. **Skip guide** exits without enabling control. To revisit setup, stop or disconnect the current selection and choose **Setup guide** in the top menu.

Setup opens on first launch. Once you finish or skip it, updates keep that choice. Closing RFlow midway through the first setup leaves it pending. RFlow stores completion and cooling answers in `guide.json` and preferences in `guide-choices.json` beside `profiles.json`. It can read earlier setup preferences. Reopening setup always requires a fresh review to enable control. Tray startup and command-line tasks never open a window for setup. Opening a monitor-only tray session can show a pending guide.

## Fan curve

Drag any window edge or corner to resize RFlow. You can also maximize it or snap it beside another app. A [wide window](docs/wide.png) gives the graph more room. In a [tall window](docs/tall.png), the controls move below the graph. Both examples use simulated readings.

**Fan curve** opens by default. You can edit and save a profile before connecting a fan. The top menu highlights the current screen in mint. The status at the upper right shows whether RFlow is monitoring, previewing a curve or controlling fans.

1. Choose one of four profiles and start with **Quiet**, **Balanced** or **Cool**. Drag a green point up for more speed or down for less. Use **Tab** and the arrow keys to fine-tune.
2. Use **Smoothing** to keep a brief temperature spike from causing a sudden burst of fan noise. Adjust how quickly the fan speeds up and how long it waits before slowing down.
3. Choose **Save profile** or press **Ctrl+S** to save all four profiles. **Revert** discards unsaved edits. Saving a profile doesn’t link it to a physical fan.
4. Choose **Enable Control** and check up to eight fans, including supported graphics card fans. Only select fans you recognize. Protected and read-only devices cannot join a control group.
5. Click a curve number to group fans. Each number has its own temperature source, speed target and smoothing. For example, put the radiator fans on Curve 1 and select **CPU**. Put the intake fans on Curve 3 and select **CPU + GPU** on either intake. Both intakes will follow whichever is hotter. You can leave the graphics card fans on automatic.
6. Choose **Preview fans** to check the readings without changing speeds. If a saved curve needs GPU temperature and RFlow can't read it, reconnect the GPU or explicitly choose **CPU** for that curve.
7. Select a fan in **Readings** or use the arrows beside its name. Edit the curve and smoothing, then choose **Save curves** to remember the sources and assignments in `groups.json` beside your profiles. Saved suggestions are matched by name. Check every selection again after a rescan or a hardware change.
8. [Check the cooling limits](#before-enabling-control), then choose **Review & enable** and review the full list. **Restore & stop** releases the whole selection. If Windows already started your saved fans, stop that session before choosing a different set of fans in the same window.

![CPU_FAN follows CPU temperature while two intake fans share the hotter CPU or GPU reading. CPU_OPT stays read-only. Simulated readings.](docs/sources.png)

**Live editing** becomes available after the fan response checks pass. Drag any of the six points, change a preset, or adjust smoothing. The active curve updates on the next 750 ms control cycle and keeps its temperature history. The fan still follows its ramp limits. A shared curve changes all fans using that curve together. Hover over or select an **i** beside a slider for an explanation.

**Revert** undoes unsaved edits across the current curves. Choose **Save profile** or **Save curves**, or press **Ctrl+S**. With **Apply these curve settings at Windows sign-in** checked for the active fans, one save updates the local settings and Windows startup together, including smoothing. Edits take effect live. They reach disk only when you save. Until then, automatic recovery is paused.

In the manual editor, a single motherboard fan uses the four original profiles unless you load a saved startup group. Multiple fans and GPU fans use eight separate curve slots. Curve 1 initially copies the profile you had open. GPU fans start on Curve 2 and recognized system fans on Curve 3. Saving offline profiles, previews or an unchecked selection never enables control at sign-in.

Graphics fans always contribute their own GPU temperature. If a curve includes both motherboard and graphics fans, **CPU + linked** uses the CPU and the linked GPUs. **CPU + all** also includes other reporting GPUs. A shared curve follows its hottest input. If a member hits a thermal override, the worker applies the higher minimum to the entire group.

![Preview of a CPU fan, case fan and two GPU fans on three curves using test readings](docs/groups.png)

![RFlow Fan curve editor with the temperature curve and presets](docs/curve.png)

### Calibrate CPU and case fans

1. Enable control for known motherboard fans, or open a running Windows startup session. Let the PC idle. Under **Fan curve**, choose **Calibrate fans**. Uncheck any connection you cannot identify. Pumps, protected headers and graphics fans are excluded.
2. Choose **Start test**. Stay nearby and allow about 40 seconds per header. RFlow changes one speed at a time. If several fans share a splitter, watch all of them because RFlow may receive only one speed reading. **Stop test** returns to the curves. **Esc** returns all selected fans to their original controls.
3. Review each minimum. RFlow adds five percentage points to the lowest steady step, down to a 30% minimum. The test measures an already spinning fan. Initial takeover still starts at full speed. Shared curves use the highest minimum of their members.
4. Choose **Done**. To reduce idle noise, lower the first one or two points on the curve and **Save**. Calibration alone leaves the points unchanged. To reuse these results at Windows sign-in, save with the startup checkbox enabled. RFlow checks the saved board, CPU and header and compares RPM at 40–42% with the measured reference before using the lower range. Manual connections, including Linux, require a fresh test to unlock lower speeds.

The test steps through 50, 40, 37, 34, 31, 28 and 25% only while the readings allow it. It waits three seconds per step before collecting four readings. The test checks for an RPM response and stops stepping down on excessive variation, a sharp speed loss or a predicted drop near 500 RPM on CPU fans or 350 RPM on case fans. At 68°C or a requested speed above 60%, testing ends and normal curves take over. Emergency protection stays active. A stopped fan or an invalid required reading still triggers the existing restoration procedure. If a running fan loses its measured speed margin, the original floor returns. Check the hardware before retesting.

## Sensors

Open **Sensors** for two live lists. **Fans** shows speeds in revolutions per minute (RPM), with spinning fans listed first at the initial scan. **Temperatures** shows readings in °C. Use the page arrows to browse either list.

The lists stack in a tall window. As the number of rows changes, RFlow keeps the first reading from each selected page in view.

A dash means the reading is unavailable. Zero RPM can mean a stopped fan, a disabled speed sensor or an unused connector. A [possible pump](#passive-pump-detection) label is an estimate. To refresh the list, disconnect any selected fan in **Fan curve** and choose **Sensors → Rescan**.

![RFlow Sensors showing live fan speeds and temperatures](docs/rflow.png)

## Check for updates

Choose **Check for updates** (**Updates** in a narrow window) at the top right of either tab. This checks GitHub for newer releases including previews while monitoring and control continue. Save or revert any edits first. If an update is available, the dialog explains what will pause. **No** closes it. **Yes, update** downloads the archive, verifies its SHA-256 digest and replaces the app. Older versions label this button **Update now**. Versions through 0.8.2 need one [manual upgrade](#get-rflow).

RFlow returns fans to automatic cooling before restarting itself. You can stay signed in to Windows. Manual sessions reopen in monitoring mode. Choose **Enable Control** again when ready. If you quit during the download, RFlow finishes installing and stays closed. If the restart fails, use **Retry restart** or reopen the app. RFlow keeps the previous executable alongside the new one.

**Updating from v0.8.3 or v0.8.4?** The older updater may still ask you to wait until sign-in. Once it says the update is installed, close and reopen RFlow once. You don’t need to restart Windows.

When the sign-in controller performs the update, it releases all selected fans before restarting. The new copy repeats the checks below before resuming the approved curves. A separate dashboard never starts fan control on its own. Elevated portable copies without a protected startup image reopen through the Windows desktop and may need sensor access again.

After a manual Windows upgrade, open the new **RFlow.exe** and choose **Check for updates**. If Windows still starts an older copy, **Yes, update** can use the current signed app to bring it up to date. You can leave the existing session running.

If you turned off **Windows startup** while running the sign-in copy, that session can keep controlling your fans. To update, open **RFlow.exe** from your extracted folder and choose **Check for updates** there. If you no longer have that folder, [download the newest Windows ZIP](#get-rflow). Startup stays off.

- **Windows** also checks RFlow’s release signature and version. If you enabled fan control at sign-in, RFlow updates the protected copy too. Windows may ask for administrator permission. The same task and approved curves run at your next sign-in. Monitor-only startup follows the updated app. The button updates the executable, leaving WinGet’s package registration alone.
- **Linux** can update a portable copy you own using `curl`, `sha256sum`, `tar` and `gzip`. For an APT or system installation, use your software manager.

## Start minimized with Windows

You can have RFlow apply up to eight fans at **Windows sign-in**. Setup is optional. Each fan can use its own curve or share a curve with a group.

1. Open a signed release as administrator once. If you already enabled the desired preset in setup, go to step 4. Choose **Restore & stop** before changing an active selection.
2. On **Fan curve**, choose **Enable Control**. Select every fan you want at sign-in, choose their curve numbers and preview the readings. Leave pumps and any uncertain connections out.
3. Save your curves, then choose **Review & enable** and **Confirm & enable**. Watch the speeds and check that all the intended fans respond.
4. Check **Apply these curve settings at Windows sign-in** below the graph to save the active curves locally and for startup. If a different set is already saved, choose **Replace Windows startup curve settings**. Wait for the saved message. No further confirmation is needed at sign-in.

![Windows sign-in checkbox below a four-fan selection with two graphics fans sharing Curve 2, using simulated readings](docs/startup.png)

With no fans connected, **Start minimized with Windows · Monitor only** opens the tray app without taking control. Click its tray icon to reopen it. Clearing a checked startup box disables future launches. **Restore & stop** releases the fans for this session.

To change just the temperature source on an existing Windows fan group, choose **Restore & stop** if active, then **Enable Control → Load startup fans**. This loads the approved assignments, curves and smoothing for review. Change the source, preview the readings, then choose **Review & enable → Confirm & enable** if the list looks right. Check **Replace Windows startup curve settings** to use the change at sign-in.

The checkbox stays checked while you edit curves for the same fans, groups and temperature sources, even when you selected the fans manually in a different order. If an older version saved different curves locally and for startup, open the set you want, enable control and choose **Save curves** with the box checked. You can do this without moving a point. RFlow keeps the displayed curves in both places. If saving fails, review the message and retry or revert the edits.

The approved settings under Program Files protect which fans can run at sign-in. Editing `profiles.json` or `groups.json` outside RFlow cannot grant control. Changing fans, groups or sources requires an explicit startup selection. An existing CPU_FAN-only task keeps its original profile checks. If that profile changed, **Load startup curve** lets you review the old curve and use **Save profile** to restore it, or **Revert** to keep your current profile.

### What happens at sign-in

The [Windows logon task](https://learn.microsoft.com/en-us/windows/win32/taskschd/logon-trigger-example--xml-) starts minimized about 15 seconds after you sign in. The signed controller checks the computer, controller and header names, graphics driver IDs, fan channels, control modes, temperatures and speeds again. A missing, ambiguous or protected output prevents the set from starting. A stopped graphics fan stays under automatic control until it spins and supplies healthy readings. Expect a brief full-speed ramp when a fan first comes under control.

**NVIDIA automatic after 0 RPM.** If a fan under RFlow control reports zero, RFlow checks its speed, temperature and control mode again after 100 ms. A heat alarm skips the delay. A second zero returns the selected fans on that card to NVIDIA. RFlow verifies automatic mode and keeps checking the card while your other fans follow their curves. A failed reset, lost ownership, invalid reading or missing required sensor still stops the session and triggers restoration. Other types of fan stalls still trigger immediate restoration.

The card stays on automatic for the rest of the session, even if its fans start spinning again. Check cooling if you see this warning, especially if the GPU is hot. Use **Esc** and reconnect to try manual control again. This leaves saved Windows startup settings intact.

**CPU_OPT and reserved pump headers stay read-only.** On Gigabyte X870 AORUS ELITE WIFI7 and ICE boards, motherboard startup also requires the separate fast CPU_OPT signal. CPU_FAN waits for at least 32 samples and an idle interval, then must respond to the initial speed increase. Its startup group has a 42% minimum until a lower speed is verified. Speed readings cannot prove wiring. Disable startup before changing cooling hardware.

Starting with 0.8.1, the sign-in task runs a short local check before starting the controller. After a WinGet upgrade, the next sign-in can use the newer RFlow release from the default user or machine portable package folder. The protected helper verifies the RFlow release signature, keeps the previous executable as `RFlow.previous.exe` and replaces only the program. It leaves the approved fans and curves intact. Older, unsigned or damaged packages are ignored. There is no background updater or network request at sign-in. Custom WinGet package roots require a manual upgrade.

Tasks created before 0.8.1 lack this helper. To migrate one manually, disable the old sign-in entry, restore and exit, then enable sign-in from a verified newer build with your selected fans running. Recheck the selected profile before enabling it.

## If control stops

Once the first settings and any Windows startup checks are verified, a dedicated Rust thread runs the active curves every **750 ms**, even when minimized. The hardware worker checks fresh readings, pump protection, emergency cooling and the connection independently. The control thread checks approved Windows fan speeds and settings on every sample.

The visible dashboard and the full sensor list refresh once a second. When minimized, RFlow pauses the sensor overview and stops the dashboard timer once startup, previews and other pending tasks finish. A control fault wakes the dashboard for recovery or an alert. On Windows, hover over the tray icon to see the latest reading without requesting another hardware sample.

**If GPU temperature drops out** during active **CPU + GPU** control, your motherboard fans follow CPU temperature on the same curve. On a PC with several GPUs, RFlow keeps using the hottest available CPU or GPU reading. Your smoothing and speed limits stay in effect, even if the outage lasts. RFlow includes the GPU again automatically as soon as its readings return.

A missing reading alone never triggers full speed. If a GPU already reached its emergency limit before its reading disappeared, RFlow keeps emergency cooling active on the affected group until that GPU reports a safe temperature. CPU heat protection stays active throughout.

RFlow requires valid temperatures before taking control. A directly controlled graphics fan still requires its own live temperature and RPM. A stalled fan, missing required sensor, lost communication or a pump warning can stop the session. High temperature normally raises fan demand to 100%. The last control error stays visible on **Fan curve** after you dismiss it. RFlow also saves one local fault report with the time, reason, last readings, session type and whether an automatic retry was scheduled in `last-stop.json` beside `profiles.json` (on Windows, `%LOCALAPPDATA%\RFlow`). Each new control fault replaces the previous report. Normal stops and choosing to exit do not erase it.

**If the system clock changes**, control keeps running. RFlow measures the time between requests and the age of sensor readings with a timer that includes sleep and ignores changes to the time of day. A real request gap over 2.2 seconds or a batch older than one second before a write still triggers a restore attempt.

**Automatic recovery on Windows** works for saved curves that the protected sign-in copy was already running and had verified. After sleep or a temporary timing or hardware bus interruption, RFlow waits for confirmation that the original fan settings were restored. It then waits ten seconds after wake or interruption and scans the saved hardware again, even in the tray. Choose **Cancel retry** or press **Esc** to keep control off.

Before resuming, RFlow repeats its startup checks and waits for ten consecutive readings below 75°C across the selected temperature sources with healthy fan speeds. Approved idle GPU fans can still wait for the graphics driver. The X870 CPU_FAN check takes at least 32 readings, so allow about 45 seconds in total on those boards. The initial full-speed response check still applies. Repeated communication interruptions back off to 30 and 90 seconds, then require manual review until a new session. Ten minutes of verified operation resets the retry limit.

A deliberate stop, an unconfirmed restore, a stalled fan, a pump warning, changed hardware or settings, and failed safety checks keep control off. A manual or monitor-only session cannot restart itself. The retry exists only while RFlow is open. Linux sessions have no Windows sign-in selection and remain manual.

When **Windows startup** shows saved fans but control is off, the elevated startup copy offers **Resume saved fans**. Check the last error first. The button rechecks the approved hardware, curves, pump signals and current fan speeds before applying anything. It cannot bypass safety checks. A failed check leaves the fans under their existing control.

## Passive pump detection

**Possible pump** in Sensors means RFlow leaves that output alone. Setup, manual selection, groups and Windows sign-in all use the same safety checks. Choosing **Air cooling** cannot override them. The detector never sends a speed change to identify a device.

- **USB cooling.** RFlow checks connected devices using Windows Configuration Manager or Linux sysfs. It recognizes [specific model IDs](src/usb.rs) from NZXT Kraken, Corsair Hydro and Elite RGB families and the Aqua Computer D5 NEXT. Windows can read unsolicited pump speed reports on supported Kraken X models. Linux uses pump readings already exposed by hwmon. No extra service, USB driver installation, HID commands or external tool is required for identification. To see the recognized devices, run `.\RFlow.exe --coolers | Out-Host` in PowerShell or `./rflow --coolers` on Linux.
- **Uncertain wiring.** USB cannot establish which motherboard output drives the pump. A recognized USB cooler or an unsuccessful USB inventory keeps **all motherboard outputs** read-only. Independent graphics fans can still be selected separately. RFlow also excludes graphics outputs identified as potential liquid cooling. It rechecks USB before takeover and about every ten seconds during control. A new veto stops the entire affected session and requests restoration of every output it touched.
- **Checking RPM.** RFlow watches at least ten healthy motherboard fan readings before enabling control. A fan that stays at or above 1,700 RPM, or at or above 1,200 RPM with at most 4% variation, can look like a pump. A gradual climb from low idle helps distinguish a fan ramp. If you see **Checking RPM**, leave the PC idle. RFlow keeps watching in preview and can clear the hold after ten consecutive readings between 300 and 1,000 RPM. A single dip, stall or rescan cannot clear it. Speeds of 2,400 RPM or more keep control locked for the session. See the [rolling window](src/pattern.rs).
- **Previously approved fans.** On Windows with an X870 AORUS ELITE WIFI7 or ICE and the primary IT8696E controller, RFlow can recognize CPU_FAN and case fans from an approved Windows startup selection that includes CPU_FAN. The board, CPU and exact headers must match. A full window of 300–2,150 RPM can pass the speed check when the separate, protected CPU_OPT signal is present at 2,350–3,400 RPM. RFlow rechecks that signal before taking control and monitors it during operation. USB protection and startup idle checks still apply. CPU_OPT stays read-only.
- **Additional clues.** Sensors can flag a slower header tracking a separate pump reading within 5% for six samples. It can also identify a likely pair of radiator fans and a faster pump over a longer observation. See the [matching rules](src/identify.rs). Suspicions stay in effect through rescans for the current app session. A new session checks again.

**RPM cannot prove wiring.** A splitter can hide a pump, a fast fan can resemble one and a slow or unsupported pump can go undetected. A PWM-only cooler can appear without a USB device. Leave unfamiliar connections under firmware control. Turn off automatic control before changing cooling hardware.

USB references include the Linux [Kraken X2](https://github.com/torvalds/linux/blob/master/drivers/hwmon/nzxt-kraken2.c), [Kraken X3](https://github.com/torvalds/linux/blob/master/drivers/hwmon/nzxt-kraken3.c) and [D5 NEXT](https://github.com/torvalds/linux/blob/master/drivers/hwmon/aquacomputer_d5next.c) drivers and the [liquidctl device tables](https://github.com/liquidctl/liquidctl/tree/main/liquidctl/driver).

## Compatibility

**Physical control is experimental.** The app discovers devices on each PC. Driver access, sensor names, firmware and wiring determine which fans can be controlled. It can monitor temperatures even when no fan tachometer is exposed. Control requires a supported temperature sensor, a verified cooling fan, matching output and healthy RPM. A session supports up to eight fans and eight independent curves.

| Platform | Monitoring | Eligible outputs |
| --- | --- | --- |
| Windows x64 | AMD Tctl or Intel package temperature, WDDM GPU telemetry, selected ITE and Nuvoton tachometers | Exact board, controller and header matches in the [native map](src/pawn/fan.rs) with recognized automatic modes, plus eligible NVIDIA and AMD graphics fans |
| Linux x64 and ARM64 | Linux hwmon, including coretemp, k10temp, zenpower, supported CPU thermal zones and selected GPU drivers | Supported Nuvoton NCT and ITE IT87 family chips exposing clearly labeled CPU, chassis or system fans with writable numbered PWM and mode files in a recognized automatic mode, plus eligible NVIDIA and AMD graphics fans |

**Monitor only** means RFlow will decline writes. Reasons include missing PWM access, conflicting names, an existing manual setting on Linux or a reserved header. Many laptops, USB hubs, embedded controllers, virtual machines and vendor-specific boards restrict access. Drivers can expose generic names or number fan and PWM channels differently. A matching number alone cannot confirm physical wiring. Never use an unidentified header or a pump.

On Windows, board and graphics discovery can still work when CPU temperature is unavailable. For selected chips without a board-specific temperature map, **Sensors** labels common [ITE](https://github.com/torvalds/linux/blob/master/drivers/hwmon/it87.c) and [Nuvoton](https://github.com/torvalds/linux/blob/master/drivers/hwmon/nct6775-core.c) inputs by index. These inputs can be unconnected, duplicate another sensor or have unknown placement. They are for observation only. Automatic discovery never expands the supported set of writable outputs.

### Graphics card fans

- NVIDIA on Windows and Linux uses the installed [NVML driver library](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html). Each exposed channel needs a readable RPM, fan policy, target speed and temperature, plus the manual and default control functions. Some older drivers lack the RPM function.
- AMD on Windows uses [ADL2 Overdrive 5](https://gpuopen-librariesandsdks.github.io/adl/group__OVERDRIVE5API.html) where a Radeon driver exposes a readable automatic mode, controllable percent duty, RPM, temperature and reset. Cards that expose only newer tuning APIs stay read-only.
- AMD on Linux uses the [amdgpu hwmon interface](https://docs.kernel.org/gpu/amdgpu/thermal.html). It requires a working fan1 tachometer, writable pwm1 and pwm1_enable, automatic mode and a local GPU temperature. The hottest available edge, junction or memory reading drives this fan.
- Driver channels may control several physical fans together. A stopped GPU fan stays read-only. Wait for normal operation to spin it up, then rescan. The driver may still decline a write or require additional permissions. On Windows, **Enable board sensors** opens the separate PawnIO access guide.
- RFlow checks the requested duty and mode during control. A stall, missing reading, failed write or lost heartbeat triggers a restore attempt on every channel it touched. Verify the response on your hardware. Some drivers do not expose memory or hotspot readings.

### Windows

On Windows 10 or 11 x64, **RFlow.exe is the entire app**. The UI, fan curves, watchdog and hardware worker are Rust. The default build uses the installed drivers directly. It needs no .NET runtime, PowerShell setup, extra monitoring application or background RFlow service. Recent releases carry RFlow’s own update signature. They have no Windows Authenticode certificate, so Windows may show an unknown publisher.

1. Extract the ZIP into a trusted folder and open RFlow. **Sensor access** checks the [PawnIO driver](https://pawnio.eu/), the current app permissions and whether RFlow can open the device. You can continue with limited readings. If you finished the guide in an earlier build, use **Sensors → Sensor access** when readings are limited, or reopen **Setup guide** in the top menu.
2. If prompted, save or revert unsaved curve edits first. Choose **Reopen as administrator** and review the Windows prompt for your copy of RFlow. Approving reopens the entire app with administrator rights for this session and scans again. Canceling leaves the original window open. Using credentials for a different Windows account opens that account’s settings. There is no automatic permission prompt at normal launch.
3. If PawnIO is missing, choose **Install PawnIO** to install the signed driver for all users on this computer. Other applications can also use this driver. RFlow downloads the [official 2.2.0 installer](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0) over HTTPS, verifies its size, pinned SHA-256 and Windows signature, then runs the [standard install command](https://github.com/microsoft/winget-pkgs/blob/master/manifests/n/namazso/PawnIO/2.2.0/namazso.PawnIO.installer.yaml) without a second wizard. You can cancel the download before installation starts. RFlow does not install the unrestricted edition, replace an existing driver or restart Windows.
4. RFlow rescans after setup. If a restart is requested, restart Windows when convenient. Use **Check again** after a manual install or repair. A working driver does not guarantee every sensor is exposed. Windows setup is separate from Linux hardware discovery and the optional sign-in task.
5. To consider fan control, close competing controllers, use **Fan curve → Enable Control** and compare readings with the firmware and your wiring. Scanning selects configuration devices and register banks but never changes fan settings. RFlow embeds the [signed hardware modules](vendor/pawnio).

**Diagnostics** work in PowerShell with output redirected because RFlow is a GUI executable. Use `.\RFlow.exe --sensors | Out-Host` for a single set of readings. `.\RFlow.exe --list-gpus | Out-Host` reads Windows graphics driver telemetry without PawnIO or elevation. `.\RFlow.exe --list | Out-Host` inventories fans. Each F (motherboard or monitoring) or G (graphics) row shows the temporary index, device, RPM and eligibility. A dash in the final column means the header is eligible for confirmation.

On Gigabyte X870 AORUS ELITE WIFI7 and ICE boards, the IT8696E and optional [IT87952E](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/v0.9.6/LibreHardwareMonitorLib/Hardware/Motherboard/Lpc/LpcIO.cs) maps cover eight headers and seven temperatures. CPU_OPT, SYS_FAN4, FAN5_PUMP and FAN6_PUMP stay read-only. Header names cannot identify the attached device.

The native worker targets single-socket desktops with AMD families 17h through 1Ah or an Intel package thermal sensor. It uses [Windows graphics driver queries](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/d3dkmthk/nf-d3dkmthk-d3dkmtqueryadapterinfo) for GPU temperatures and optional fan RPM. Availability depends on WDDM and the installed graphics driver. **CPU + GPU** uses the hottest reading across the CPU and reporting adapters. Each cycle shares one set of GPU readings across all motherboard fans using **CPU + GPU**. If a Windows query fails, RFlow retries the same adapter. It can reopen that adapter by its Windows ID without changing the fan assignments. During a [GPU sensor outage](#if-control-stops), the curve uses the remaining live readings.

| Native Windows controller | Boards eligible for control | Eligible headers |
| --- | --- | --- |
| IT8696E | Gigabyte X870 AORUS ELITE WIFI7 including ICE, X870E AORUS PRO including ICE, X870E AORUS XTREME AI TOP | CPU_FAN and SYS_FAN1–3 |
| IT8689E | Selected Gigabyte B650, B650M, B650E, X670E, Z690 and Z790 models listed in [fan.rs](src/pawn/fan.rs) | CPU_FAN and SYS_FAN1–2, plus SYS_FAN3 where mapped as a fan only |
| NCT6799D or NCT6701D | ASUS PRIME B650-PLUS or PRIME X870-P respectively | CPU_FAN and CHA_FAN1–3 |

These are candidate routes based on [published motherboard mappings](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/v0.9.6/LibreHardwareMonitorLib/Hardware/Motherboard/SuperIOHardware.cs). They have been tested with simulated registers. Hardware revisions and wiring still need physical verification. Unmapped channels, auxiliary Gigabyte controllers, pump headers, CPU_OPT and firmware locks are never enabled by the native Windows worker. RPM monitoring may still be available on [other chips](src/pawn/lpc.rs).

**Optional compatibility mode** is for users with the older [v0.2.0 adapter](https://github.com/spp0770/RFlow/releases/tag/v0.2.0). If you need its broader discovery, prepare that version separately using its instructions, place its trusted `hardware` folder next to the new executable, and launch `RFlow.exe --legacy`. RFlow uses the old .NET and LibreHardwareMonitor worker for monitoring only. It cannot enforce the native pump checks. It is never downloaded or launched automatically. Always verify its header labels independently.

### Linux

The desktop app uses SDL2 and Cairo with a graphical session (X11 or Wayland as supported by SDL). On Debian or Ubuntu, install the runtime libraries with `sudo apt install libsdl2-2.0-0 libcairo2`. The binaries are built on Ubuntu 22.04 x64 and Ubuntu 24.04 ARM64. Build from source for older or different distributions if needed.

Use `./rflow --sensors` for a single set of readings or `./rflow --list` for a read-only inventory. Neither requires a display. The inventory lists CPU and GPU sources first. Each fan line lists a temporary index, device, RPM and reason for read-only access. A dash in the last field means eligible for manual confirmation. Indexes expire after each scan.

Linux reads the [kernel hwmon interface](https://docs.kernel.org/hwmon/sysfs-interface.html) under `/sys/class/hwmon`. Control through hwmon requires read and write access to the selected device's `pwmN` and `pwmN_enable` files. Have the administrator grant access only to the verified channel using a device-specific rule. Keep the GUI unprivileged. Never grant global write access to sysfs. The adapter holds open device files to avoid following renumbered devices and requests an advisory lock before taking control. Existing manual modes and unknown control protocols are left alone.

## Before enabling control

- Check the fan's physical connection, firmware control mode and baseline RPM. Keep a working firmware cooling curve. Close other controllers. Confirm reliable operation at the lowest speed you choose, and verify that the thermal limits below suit each processor, graphics card and cooler.
- After the speed and pump checks, **Review & enable** opens a separate confirmation screen. Watch temperatures and verify that the correct fan responds. The first request is 100% before a gradual reduction.
- Minimize to keep control active (Windows uses the tray). **Restore & stop** and normal exit request restoration. **Esc** also restores cooling outside the update dialog. In that dialog it closes the prompt. A lost pipe or 2.2-second request timeout also triggers a restore attempt. Windows requests release on suspend. The Rust worker also checks for time gaps on resume.
- The adapter rejects unsafe commands, missing mandatory readings, stalls and mismatched duty readback. A driver hang, stale sensor, forced adapter termination or system crash can leave a manual setting in place. If restoration is uncertain, check cooling and reboot. Do not rely on software alone for thermal protection.

## Quiet profile

Every 750 ms the active controller takes the median of three temperature readings and applies a seven-second exponential filter. It interpolates six curve points and limits changes to five percentage points per second going up and two going down. After an increase, it waits eight seconds before slowing down. A one-point deadband reduces small downward corrections.

## Emergency cooling

During normal operation the smoothed temperature sets the target. There are no extra steps at 78°C or 80°C. The six points can span 30–100°C. Beyond the last point the target stays at its last value. Existing profiles keep their original points, including a 100% target at 83°C if saved. New presets put the last point at 87°C.

**Lower idle speeds.** Percent is the speed command. RPM is the reported rotation rate. Assign NVIDIA fans to a separate curve and drag the leftmost point down. RFlow uses the [driver's reported minimum](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceQueries.html), with a lower bound of 30%. Automatic fan stop remains under [NVIDIA control](https://docs.nvidia.com/deploy/nvml-api/latest/api/group__nvmlDeviceCommands.html). Motherboard fans normally use 40%, or 42% for the protected X870 startup CPU fan. [Calibration](#calibrate-cpu-and-case-fans) can unlock a lower minimum. A group uses its highest required minimum.

The editor shows the emergency limit for connected fans. The independent worker checks **raw** temperatures before every write. At the limit the whole affected group immediately requests 100%. When temperatures fall more than 4°C below their limits, the usual wait and slowdown settings apply. CPU and GPU temperatures keep separate limits even in a shared group.

- With a recognized CPU limit, RFlow uses a 2°C margin and caps the emergency threshold at 98°C. These are RFlow design choices. For example, AMD specifies 89°C for the [Ryzen 7 7800X3D](https://www.amd.com/en/products/processors/desktops/ryzen/7000-series/amd-ryzen-7-7800x3d.html), so its emergency threshold is 87°C.
- Windows reads Intel’s temperature target and conservatively accounts for the [activation offset](https://github.com/torvalds/linux/blob/master/drivers/thermal/intel/intel_tcc.c). Linux uses the critical readings from [coretemp](https://docs.kernel.org/hwmon/coretemp.html) and [k10temp](https://docs.kernel.org/hwmon/k10temp.html) when available. A detected CPU critical limit below 89°C still blocks motherboard control.
- On both platforms the Ryzen model table also covers AMD’s 89°C [7900X3D](https://www.amd.com/en/products/processors/desktops/ryzen/7000-series/amd-ryzen-9-7900x3d.html) and [7950X3D](https://www.amd.com/en/products/processors/desktops/ryzen/7000-series/amd-ryzen-9-7950x3d.html), 90°C [5800X3D](https://www.amd.com/en/products/processors/desktops/ryzen/5000-series/amd-ryzen-7-5800x3d.html), and 95°C [7600X](https://www.amd.com/en/products/processors/desktops/ryzen/7000-series/amd-ryzen-5-7600x.html), [7700X](https://www.amd.com/en/products/processors/desktops/ryzen/7000-series/amd-ryzen-7-7700x.html), [7950X](https://www.amd.com/en/products/processors/desktops/ryzen/7000-series/amd-ryzen-9-7950x.html), [9800X3D](https://www.amd.com/en/products/processors/desktops/ryzen/9000-series/amd-ryzen-7-9800x3d.html), [9900X3D](https://www.amd.com/en/products/processors/desktops/ryzen/9000-series/amd-ryzen-9-9900x3d.html), [9950X3D](https://www.amd.com/en/products/processors/desktops/ryzen/9000-series/amd-ryzen-9-9950x3d.html). The lower limit wins when both hardware and model data are available.
- GPUs and CPU sources without a recognized limit keep the 83°C emergency threshold. Check the displayed limit against the hardware before enabling control.

Settings live in `%LOCALAPPDATA%\RFlow\profiles.json` or `$XDG_CONFIG_HOME/rflow/profiles.json` (default `~/.config/rflow/profiles.json`). Saving a profile alone never grants control. The optional Windows sign-in selection is stored separately.

## Build and test

Use current stable Rust. On Windows use the MSVC Rust toolchain, Visual Studio C++ Build Tools and the Windows SDK. On Debian or Ubuntu install `build-essential pkg-config libsdl2-dev libcairo2-dev`.

```sh
cargo build --release --locked
cargo test --locked
cargo run --release --example bench
```

On Windows, `./Build.ps1` checks the pinned modules, runs all tests including a Rust pipe fixture, and produces the portable ZIP. On Linux, `bash package-linux.sh` packages the release executable and licenses using Python 3. The benchmark excludes rendering and device I/O. Tests use temporary hwmon fixtures and a simulated fan. They cannot validate physical wiring or restoration.

Both platforms share the controller, UI state and protocol in Rust. A background thread supplies the sensor overview once a second. It sleeps while the window is minimized. All selected fans share one dedicated watchdog process. The Windows UI uses Win32/GDI+ and the Linux UI uses SDL2/Cairo. RFlow has no embedded browser or remote telemetry.

## License

RFlow’s own code is [MIT licensed](LICENSE). The unmodified [PawnIO modules](vendor/pawnio) are LGPL-2.1-or-later. Their sources, headers, license and rebuild instructions are included in this repository. The separately installed [PawnIO driver](https://github.com/namazso/PawnIO) and the optional legacy adapter’s dependencies retain their own licenses.
