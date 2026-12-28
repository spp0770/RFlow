# RFlow

A small native Windows fan controller for people whose fans surge every time the CPU gets busy for a second. Draw a curve, try it against a repeatable temperature trace, then compare it with real sensor readings before enabling a fan.

[Download the Windows x64 preview](https://github.com/spp0770/RFlow/releases/tag/v0.1.0) · [Report a problem](https://github.com/spp0770/RFlow/issues)

![RFlow's Quiet profile, response sliders and simulated CPU spikes](https://raw.githubusercontent.com/spp0770/RFlow/main/docs/rflow.png)

## Try it without hardware

Extract the zip and launch **RFlow.exe**. Simulation runs without elevation, drivers or a network connection. No header is controlled at startup. The missing RPM value is intentional.

1. Choose a header and start with **Quiet**, **Balanced** or **Cool**. Each header has its own curve.
2. Drag the green points or press Tab and use the arrow keys. The first point stays at 30°C. The last point stays at 100% at 83°C. The editor keeps the points ordered and prevents duties below 40%.
3. Compare **Test spike** (one second at 77°C), **Test load** (sustained heat around 74°C) and **Test heat** (two seconds at 84°C). These only change the simulation.
4. Save all four profiles with **Ctrl+S**. Revert discards unsaved edits. Profiles live in `%LOCALAPPDATA%\RFlow\profiles.json`. Hardware permission is never saved.

## What the Quiet profile does

Every 500 ms, Rust takes the median of the last three temperatures and smooths that value using a seven-second time constant. It interpolates the six curve points and limits changes to five percentage points per second going up and two going down. After an increase, it waits eight seconds before slowing down. A one-point deadband reduces small downward corrections.

Raw temperature overrides smoothing and rate limits when needed. These are RFlow's conservative defaults for the [Ryzen 7 7800X3D](https://www.amd.com/en/products/processors/desktops/ryzen/7000-series/amd-ryzen-7-7800x3d.html).

| Raw CPU temperature | Minimum requested duty |
| --- | --- |
| Below 78°C | 40% |
| 78°C to under 80°C | 75% |
| 80°C to under 83°C | 90% |
| 83°C and above | 100%, held until below 76°C, then normal release rules |

A fan's minimum reliable duty depends on its motor, header and control mode. Confirm that yours can start and run reliably at the configured minimum.

## Optional hardware control · experimental

**Physical control and restoration still need validation on a real cooling system.** The current allowlist is intentionally narrow. It requires a Gigabyte X870 AORUS ELITE WIFI7 or WIFI7 ICE, an ITE IT8696E and a Ryzen 7 7800X3D. The source is Core (Tctl/Tdie). RFlow can control one of CPU_FAN, SYS_FAN1, SYS_FAN2 or SYS_FAN3 at a time. CPU_OPT, pump headers, GPUs and other controllers are excluded. Never select a header that powers a pump.

1. In the portable release folder, run `./Get-Hardware.ps1` from PowerShell as a normal user. It checks the SHA-256 of the [LibreHardwareMonitor 0.9.6 release](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/releases/tag/v0.9.6) and compiles the small C# adapter using the Windows .NET Framework compiler. Skip this step if you used Build.ps1.
2. Hardware access requires the official signed [PawnIO driver](https://pawnio.eu/). RFlow does not install a driver or a service. Keep a working firmware cooling curve as fallback. Verify the header, fan type and baseline RPM in firmware, then close other fan controllers.
3. Launch RFlow as administrator from a trusted folder. Choose the correct header, then **Connect hardware → Read sensors**. Check temperatures and RPM. After at least three readings, **Enable control** opens a separate confirmation screen. Watch the fan and CPU during the first session. The initial command requests full speed before ramping down.
4. Minimize to keep control in the tray. Click the tray icon to reopen. **Esc** in the window, **Restore & stop**, exit or suspend requests the previous setting. Reconnect manually after suspend.

The adapter checks duty readback and rejects invalid sensors, unexpected control states and out-of-range commands. It requests restoration after a lost pipe or 2.2 seconds without a request. Unchanged temperature and RPM together for 30 seconds also end the session. These checks cannot detect every stale sensor. A blocked driver, forced adapter termination or system crash can leave a manual setting in place. If restoration is uncertain, check cooling and reboot. Do not rely on software alone for thermal protection.

## Build and test

Use Windows x64, stable Rust with MSVC, Visual Studio C++ Build Tools, the Windows SDK and .NET Framework 4.8. The GUI uses Win32 and GDI+ directly. The optional helper runs in a separate process only during sensor access. No embedded browser, background service or telemetry.

```powershell
cargo build --release --locked
cargo test --locked
cargo run --release --example bench
./Build.ps1
```

The first command produces the standalone simulator. The benchmark measures just the Rust controller, excluding sampling, rendering and device I/O. The full script prepares `dist\RFlow`, tests the adapter against a fake fan and exercises the real pipe protocol. It also creates a portable zip that downloads the optional upstream libraries only when you run Get-Hardware.ps1. Tests never write to a physical header.

| File | Purpose |
| --- | --- |
| `src/lib.rs` | Curve validation, interpolation, smoothing and raw temperature limits |
| `src/app.rs`, `src/view.rs`, `src/paint.rs`, `src/main.rs` | Editor, simulation, native drawing and Windows tray |
| `src/link.rs`, `bridge/Adapter.cs` | Pipe protocol, device allowlist, monitoring and restoration |
| `bridge/Tests.cs` | Fault injection and simulated hardware for end-to-end testing |

## License

RFlow is [MIT licensed](LICENSE). The optional [LibreHardwareMonitor library](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/tree/v0.9.6) is distributed by its authors under MPL 2.0. Its dependencies and [PawnIO](https://github.com/namazso/PawnIO) retain their own licenses.
