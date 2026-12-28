use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
#[test]
fn platform_inputs_work_without_pwm_or_hwmon() {
    use crate::record::Sensors;
    let lab = Lab::new();
    fs::create_dir_all(lab.0.join("thermal/thermal_zone0")).unwrap();
    fs::create_dir_all(lab.0.join("drm/card1/device")).unwrap();
    lab.put("thermal/thermal_zone0/temp", "53250");
    lab.put("thermal/thermal_zone0/type", "soc");
    lab.put("drm/card1/device/gpu_busy_percent", "92");
    lab.put("stat", "cpu 100 0 0 100 0 0 0 0");
    let mut trace = Inputs(vec![]);
    append_platform_inputs(&lab.0, &lab.0.join("stat"), &mut trace.0);
    let mut v = vec![];
    trace.read(&mut v);
    assert_eq!(v, [Some(53.25), Some(92.), None]);
    lab.put("stat", "cpu 110 0 0 130 0 0 0 0");
    lab.put("thermal/thermal_zone0/temp", "err");
    v.clear();
    trace.read(&mut v);
    assert_eq!(v, [None, Some(92.), Some(25.)]);
    v.clear();
    trace.read(&mut v);
    assert_eq!(v[2], None);
}

struct Lab(PathBuf);
impl Lab {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "rflow-lab-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let lab = Self(root);
        for (dir, chip) in [
            ("hwmon4", "k10temp"),
            ("hwmon13", "nct6798"),
            ("hwmon8", "amdgpu"),
        ] {
            fs::create_dir(lab.0.join(dir)).unwrap();
            lab.put(&format!("{dir}/name"), chip);
        }
        for (path, v) in [
            ("hwmon4/temp1_input", "53000"),
            ("hwmon8/temp1_input", "79000"),
            ("hwmon13/fan6_input", "950"),
            ("hwmon13/pwm6", "160"),
            ("hwmon13/pwm6_enable", "5"),
        ] {
            lab.put(path, v);
        }
        lab
    }
    fn put(&self, file: &str, v: &str) {
        fs::write(self.0.join(file), format!("{v}\n")).unwrap()
    }
    fn scan(&self) -> Inventory {
        Inventory::discover(&self.0).unwrap()
    }
    fn state(&self) -> (String, String) {
        (
            text(&self.0.join("hwmon13/pwm6_enable")),
            text(&self.0.join("hwmon13/pwm6")),
        )
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn exchange(inv: &mut Inventory, open: &str, cmds: &[&str]) -> Result<Vec<String>> {
    let mut it = cmds.iter();
    let mut lines = vec![];
    inv.serve(
        open,
        || Ok(it.next().map(|s| s.to_string())),
        |s| {
            lines.push(s);
            Ok(())
        },
    )?;
    Ok(lines)
}

#[test]
fn protect_fast_tach_at_discovery_or_during_monitoring() {
    let lab = Lab::new();
    let mut before_rise = lab.scan();
    lab.put("hwmon13/fan6_input", "2850");
    assert!(lab.scan().describe().contains(worker::FAST_WARNING));
    let result = exchange(
        &mut before_rise,
        "OPEN 0 0",
        &["READ", "READ", "READ", "SET 50"],
    );
    assert_eq!(result.unwrap_err(), worker::FAST_WARNING);
    assert_eq!(lab.state(), ("5".into(), "160".into()));
}
#[test]
fn sparse_ids_cpu_vs_gaming_read_only() {
    let lab = Lab::new();
    let mut inv = lab.scan();
    assert!(inv.describe().contains("fan6"));
    assert_eq!(
        exchange(&mut inv, "OPEN 0 0", &["READ"]).unwrap(),
        ["S 53.000 950 0"]
    );
    assert_eq!(
        exchange(&mut inv, "OPEN 0 1", &["READ"]).unwrap(),
        ["S 79.000 950 0"]
    );
    assert_eq!(lab.state(), ("5".into(), "160".into()));
}
#[test]
fn intel_package_and_ite_automatic() {
    let lab = Lab::new();
    lab.put("hwmon4/name", "coretemp");
    lab.put("hwmon4/temp1_label", "Package id 0");
    lab.put("hwmon13/name", "it8688");
    lab.put("hwmon13/pwm6_enable", "2");
    let mut inv = lab.scan();
    let out = exchange(
        &mut inv,
        "OPEN 0 0",
        &["READ", "READ", "READ", "SET 44", "SET 44", "STOP"],
    )
    .unwrap();
    assert_eq!(&out[3..], ["S 53.000 950 100", "S 53.000 950 44"]);
    assert_eq!(lab.state(), ("2".into(), "255".into()));
}
#[test]
fn restoration_on_stall_and_lost_heartbeat() {
    let lab = Lab::new();
    for stall in [true, false] {
        lab.put("hwmon13/fan6_input", "950");
        let mut inv = lab.scan();
        let mut n = 0;
        let err = inv.serve(
            "OPEN 0 1",
            || {
                n += 1;
                if n == 6 {
                    assert_eq!(lab.state(), ("1".into(), "191".into()));
                    if !stall {
                        return Err("Lost pipe".into());
                    }
                    lab.put("hwmon13/fan6_input", "0");
                }
                Ok(Some(if n <= 3 { "READ" } else { "SET 50" }.into()))
            },
            |_| Ok(()),
        );
        assert!(err.is_err());
        assert_eq!(lab.state(), ("5".into(), "255".into()));
    }
}
#[test]
fn unsupported_devices_stay_read_only() {
    for (field, val) in [
        ("hwmon13/name", "amdgpu"),
        ("hwmon13/name", "pwm-fan"),
        ("hwmon13/fan6_label", "CPU_OPT"),
        ("hwmon13/fan6_label", "AIO PUMP"),
        ("hwmon13/pwm6_enable", "1"),
        ("hwmon13/pwm6_enable", "17"),
        ("hwmon4/temp1_crit", "82000"),
    ] {
        let lab = Lab::new();
        lab.put(field, val);
        let mut inv = lab.scan();
        assert!(inv.fans[0].control.is_err());
        let before = lab.state();
        assert!(exchange(&mut inv, "OPEN 0 0", &["READ", "READ", "READ", "SET 50"]).is_err());
        assert_eq!(lab.state(), before);
    }
}
#[test]
fn missing_sensor_or_wrong_selection_cannot_start() {
    let lab = Lab::new();
    fs::remove_file(lab.0.join("hwmon8/temp1_input")).unwrap();
    let mut inv = lab.scan();
    for open in ["OPEN 1 0", "OPEN 0 1", "OPEN -1 0", "OPEN 0 0 trailing"] {
        assert!(exchange(&mut inv, open, &["READ"]).is_err());
    }
    assert!(exchange(&mut inv, "OPEN 0 0", &["READ", "SET 65"]).is_err());
    lab.put("hwmon4/temp1_input", "bad");
    assert!(exchange(&mut inv, "OPEN 0 0", &["READ"]).is_err());
    assert!(Inventory::discover(&lab.0).is_err());
}
#[test]
fn mode_changed_after_scan_is_not_overwritten() {
    let lab = Lab::new();
    let mut inv = lab.scan();
    lab.put("hwmon13/pwm6_enable", "1");
    assert!(exchange(&mut inv, "OPEN 0 0", &["READ", "READ", "READ", "SET 65"]).is_err());
    assert_eq!(lab.state(), ("1".into(), "160".into()));
}
#[test]
fn temperature_only_monitoring_works() {
    let lab = Lab::new();
    fs::remove_file(lab.0.join("hwmon13/fan6_input")).unwrap();
    let mut inv = lab.scan();
    assert!(inv.fans[0].control.is_err());
    assert_eq!(
        exchange(&mut inv, "OPEN 0 0", &["READ"]).unwrap(),
        ["S 53.000 0 0"]
    );
}

#[test]
#[cfg(target_os = "linux")]
fn competing_writer_is_rejected() {
    let lab = Lab::new();
    let mut inv = lab.scan();
    let lock = File::open(lab.0.join("hwmon13/pwm6_enable")).unwrap();
    lock.try_lock().unwrap();
    let err = exchange(&mut inv, "OPEN 0 0", &["READ", "READ", "READ", "SET 44"]).unwrap_err();
    assert!(err.contains("lock"));
    assert_eq!(lab.state(), ("5".into(), "160".into()));
}

#[test]
fn worker_enforces_thermal_hysteresis_without_ui() {
    let lab = Lab::new();
    let mut inv = lab.scan();
    let mut input = [
        53000, 53000, 53000, 53000, 78000, 80000, 83000, 76000, 75999,
    ]
    .into_iter()
    .enumerate();
    let mut applied = vec![];
    inv.serve(
        "OPEN 0 0",
        || {
            let Some((i, temp)) = input.next() else {
                return Ok(None);
            };
            lab.put("hwmon4/temp1_input", &temp.to_string());
            Ok(Some(if i < 3 { "READ" } else { "SET 42" }.into()))
        },
        |line| {
            applied.push(
                line.split_whitespace()
                    .last()
                    .unwrap()
                    .parse::<u32>()
                    .unwrap(),
            );
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(applied, [0, 0, 0, 100, 75, 90, 100, 100, 42]);
    assert_eq!(lab.state(), ("5".into(), "255".into()));
}

#[test]
fn invalid_command_or_lost_reply_restores_after_takeover() {
    for fault in ["SET 39", "SET 101", "SET -1", "READ", "UNKNOWN", "pipe"] {
        let lab = Lab::new();
        let mut inv = lab.scan();
        let mut input = ["READ", "READ", "READ", "SET 60", fault].into_iter();
        let result = inv.serve(
            "OPEN 0 0",
            || Ok(input.next().map(String::from)),
            |msg| {
                if fault == "pipe" && msg.ends_with(" 100") {
                    return Err("Broken pipe".into());
                }
                Ok(())
            },
        );
        assert!(result.unwrap_err().starts_with("RESTORED "));
        assert_eq!(lab.state(), ("5".into(), "255".into()));
    }
}

#[test]
fn recording_includes_extra_temperatures_and_preserves_zero_rpm() {
    use crate::record::Sensors;
    let lab = Lab::new();
    lab.put("hwmon4/temp2_input", "58625");
    lab.put("hwmon4/temp2_label", "Tccd1");
    lab.put("hwmon13/fan6_input", "0");
    lab.put("hwmon13/fan6_label", "CPU_OPT");
    let before = lab.state();
    let mut trace = sensors(&lab.0).unwrap();
    let names = trace.columns();
    let mut values = vec![];
    trace.read(&mut values);
    let at = |tag: &str| names.iter().position(|v| v.contains(tag)).unwrap();
    assert_eq!(values[at("Tccd1")], Some(58.625));
    assert_eq!(values[at("CPU_OPT")], Some(0.));
    lab.put("hwmon13/fan6_input", "error");
    values.clear();
    trace.read(&mut values);
    assert_eq!(values[at("CPU_OPT")], None);
    assert_eq!(names.len(), values.len());
    assert_eq!(before, lab.state());
}
