#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod link;
mod profile;
mod view;

#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::machine;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
#[path = "cairo.rs"]
mod paint;
#[cfg(target_os = "linux")]
use linux::machine;
#[cfg(any(test, target_os = "linux"))]
#[cfg_attr(windows, allow(dead_code))]
mod hwmon;

#[cfg(windows)]
fn main() {
    windows::run()
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    match std::env::args().nth(1).as_deref() {
        Some("--discover") => hwmon::run(false),
        Some("--list") => hwmon::run(true),
        Some("--smoke-test") => linux::run(true),
        Some(_) => Err("Usage: rflow [--list]".into()),
        None => linux::run(false),
    }
}
