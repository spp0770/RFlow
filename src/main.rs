#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod hub;
mod identify;
mod link;
mod live;
mod logs;
mod profile;
mod record;
mod view;
mod worker;

#[cfg(windows)]
mod paint;
#[cfg(windows)]
mod pawn;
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
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|v| v.to_str())
    {
        Some("--record" | "--record-gpus" | "--sensors" | "--identify") => {
            if let Err(e) = record::run(std::env::args_os().skip(1).collect()) {
                println!("ERROR {e}");
                std::process::exit(1);
            }
        }
        Some("--discover") => {
            let _ = pawn::run(false);
        }
        Some("--list") => {
            if pawn::run(true).is_err() {
                std::process::exit(1);
            }
        }
        Some("--list-gpus") => pawn::list_gpus(),
        Some("--legacy") | None => windows::run(),
        _ => std::process::exit(2),
    }
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    match std::env::args().nth(1).as_deref() {
        Some("--record" | "--sensors" | "--identify") => {
            record::run(std::env::args_os().skip(1).collect())
        }
        Some("--discover") => hwmon::run(false),
        Some("--list") => hwmon::run(true),
        Some("--smoke-test") => linux::run(true),
        Some(_) => Err("Usage: rflow [--list | --sensors | --record SECONDS NEW_FILE.csv]".into()),
        None => linux::run(false),
    }
}
