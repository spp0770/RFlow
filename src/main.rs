#![cfg_attr(windows, windows_subsystem = "windows")]
mod app;
mod guide;
mod hub;
mod identify;
mod link;
mod live;
mod logs;
mod profile;
mod record;
#[cfg(windows)]
mod startup;
mod updates;
mod view;
mod worker;

#[cfg(windows)]
mod access;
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
        Some("--discover-cpu") => {
            let _ = pawn::run_cpu();
        }
        Some("--sync-startup") => startup::sync_at_logon(),
        Some("--update-startup") => {
            if startup::update_startup().is_err() {
                std::process::exit(1);
            }
        }
        Some("--verify-release") => {
            if !startup::verified_release() {
                std::process::exit(1)
            }
        }
        Some("--enable-cpu-startup") => {
            if let Err(e) = startup::install_and_run() {
                println!("ERROR {e}");
                std::process::exit(1)
            }
        }
        Some("--list") => {
            if pawn::run(true).is_err() {
                std::process::exit(1);
            }
        }
        Some("--list-gpus") => pawn::list_gpus(),
        Some("--sensor-guide") => windows::run(Some(access::Origin::Guide)),
        Some("--sensor-access") => windows::run(Some(access::Origin::Live)),
        Some("--sensor-curves") => windows::run(Some(access::Origin::Curves)),
        Some("--legacy" | "--resume-cpu" | "--tray") | None => windows::run(None),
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
