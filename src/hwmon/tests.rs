use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
#[test]
fn thermal_zones_work_without_pwm_or_hwmon() {
    use crate::sensors::Sensors;
    let lab = Lab::new();
    fs::create_dir_all(lab.0.join("thermal/thermal_zone0")).unwrap();
    fs::create_dir_all(lab.0.join("thermal/cooling_device0")).unwrap();
    lab.put("thermal/thermal_zone0/temp", "53250");
    lab.put("thermal/thermal_zone0/type", "soc");
    lab.put("thermal/cooling_device0/temp", "45000");
    let mut trace = Inputs(vec![]);
    append_thermal_zones(&lab.0.join("thermal"), &mut trace.0);
    assert_eq!(trace.columns(), ["thermal_zone0 soc C"]);
    let mut v = vec![];
    trace.read(&mut v);
    assert_eq!(v, [Some(53.25)]);
    lab.put("thermal/thermal_zone0/temp", "err");
    v.clear();
    trace.read(&mut v);
    assert_eq!(v, [None]);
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
            ("hwmon13/fan6_label", "SYS_FAN2"),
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

const N: usize = worker::READS;
fn batch(after: &[&'static str]) -> Vec<&'static str> {
    [vec!["READ"; N], after.to_vec()].concat()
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
    let result = exchange(&mut before_rise, "OPEN 0 0", &batch(&["SET 50"]));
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
    let out = exchange(&mut inv, "OPEN 0 0", &batch(&["SET 44", "SET 44", "STOP"])).unwrap();
    assert_eq!(&out[N..], ["S 53.000 950 100", "S 53.000 950 44"]);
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
                if n == N + 3 {
                    assert_eq!(lab.state(), ("1".into(), "128".into()));
                    if !stall {
                        return Err("Lost pipe".into());
                    }
                    lab.put("hwmon13/fan6_input", "0");
                }
                Ok(Some(if n <= N { "READ" } else { "SET 50" }.into()))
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
        ("hwmon13/fan6_label", ""),
        ("hwmon13/fan6_label", "fan6"),
        ("hwmon13/pwm6_enable", "1"),
        ("hwmon13/pwm6_enable", "17"),
        ("hwmon4/temp1_crit", "82000"),
    ] {
        let lab = Lab::new();
        lab.put(field, val);
        let mut inv = lab.scan();
        assert!(inv.fans[0].control.is_err());
        let before = lab.state();
        assert!(exchange(&mut inv, "OPEN 0 0", &batch(&["SET 50"])).is_err());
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
    assert!(exchange(&mut inv, "OPEN 0 0", &batch(&["SET 65"])).is_err());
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
    let err = exchange(&mut inv, "OPEN 0 0", &batch(&["SET 44"])).unwrap_err();
    assert!(err.contains("lock"));
    assert_eq!(lab.state(), ("5".into(), "160".into()));
}

#[test]
fn worker_enforces_thermal_hysteresis_without_ui() {
    let lab = Lab::new();
    let mut inv = lab.scan();
    let mut input = [53000; N]
        .into_iter()
        .chain([53000, 78000, 80000, 83000, 79000, 78999])
        .enumerate();
    let mut applied = vec![];
    inv.serve(
        "OPEN 0 0",
        || {
            let Some((i, temp)) = input.next() else {
                return Ok(None);
            };
            lab.put("hwmon4/temp1_input", &temp.to_string());
            Ok(Some(if i < N { "READ" } else { "SET 42" }.into()))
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
    assert_eq!(&applied[..N], [0; N]);
    assert_eq!(&applied[N..], [100, 42, 42, 100, 100, 42]);
    assert_eq!(lab.state(), ("5".into(), "255".into()));
}

#[test]
fn cpu_limit_and_independent_gpu_protection_survive_mixed_inputs() {
    let lab = Lab::new();
    lab.put("hwmon4/temp1_crit", "89000");
    lab.put("hwmon4/temp1_input", "83000");
    let mut inv = lab.scan();
    assert_eq!(inv.cpu_trip(), 87);
    let mut i = 0;
    let mut replies = vec![];
    inv.serve(
        "OPEN 0 1",
        || {
            i += 1;
            if i > N + 6 {
                return Ok(None);
            }
            if i == N + 3 {
                lab.put("hwmon8/temp1_input", "83000");
            }
            if i == N + 4 {
                lab.put("hwmon8/temp1_input", "78000");
            }
            if i == N + 5 {
                lab.put("hwmon4/temp1_input", "82000");
            }
            if i == N + 6 {
                lab.put("hwmon4/temp1_input", "87000");
            }
            Ok(Some(if i <= N { "READ" } else { "SET 43" }.into()))
        },
        |line| {
            replies.push(line);
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(
        &replies[N..],
        [
            "S 83.000 950 100 87 79000",
            "S 83.000 950 43 87 79000",
            "S 83.000 950 100 87 83000",
            "S 83.000 950 100 87 78000",
            "S 82.000 950 43 87 78000",
            "S 87.000 950 100 87 78000",
        ]
    );
    lab.put("hwmon4/name", "coretemp");
    lab.put("hwmon4/temp1_crit", "100000");
    assert_eq!(lab.scan().cpu_trip(), 98);
    lab.put("hwmon4/temp1_crit", "999999");
    assert_eq!(lab.scan().cpu_trip(), 83);
}

#[test]
fn shared_group_goes_to_full_on_the_newest_hot_sample() {
    let lab = mixed_lab();
    lab.put("hwmon4/temp1_crit", "89000");
    lab.put("hwmon4/temp1_input", "84000");
    lab.put("hwmon8/temp1_input", "83000");
    for (open, duty) in [("OPEN 0:0 0 2:1 0", 43), ("OPEN 0:0 0 2:0 0", 100)] {
        let mut inv = lab.scan();
        let replies =
            exchange(&mut inv, open, &batch(&["SET 43 50", "SET 43 50", "STOP"])).unwrap();
        assert_eq!(
            replies[N + 1],
            format!("S 84.000 950 {duty} 87 0|S 83.000 2900 100")
        );
        assert_eq!(text(&lab.0.join("hwmon13/pwm7_enable")), "5");
    }
}
#[test]
fn calibration_requires_active_board_output_and_never_touches_pump_or_gpu() {
    for (open, cmds) in [
        ("OPEN 0 0", vec!["CAL 1 50"]),
        ("OPEN 0 0", vec!["SET 50", "CAL 2 50"]),
        ("OPEN 0 0", vec!["SET 50", "CAL 1 30"]),
        ("OPEN 1 0", vec!["SET 50", "CAL 1 50"]),
        ("OPEN 2 0", vec!["SET 50", "CAL 1 50"]),
    ] {
        let lab = mixed_lab();
        let mut inv = lab.scan();
        assert_eq!(inv.role(0), Some(worker::calibration::Role::Case));
        assert_eq!(inv.role(1), None);
        assert_eq!(inv.role(2), None);
        assert!(inv.apply_low(1, 30).is_err());
        assert!(inv.apply_low(2, 30).is_err());
        assert!(exchange(&mut inv, open, &batch(&cmds)).is_err());
        assert_eq!(text(&lab.0.join("hwmon13/pwm7")), "173");
        assert_eq!(text(&lab.0.join("hwmon13/pwm7_enable")), "5");
        assert_eq!(text(&lab.0.join("hwmon8/pwm1_enable")), "2");
    }
}
#[test]
fn calibration_cancel_restores_curve_and_heat_overrides_test() {
    let lab = Lab::new();
    let mut inv = lab.scan();
    let mut n = 0;
    let mut lines = Vec::new();
    let input = batch(&[
        "SET 48", "CAL 1 48", "SET 48", "CAL 1 48", "CAL 1 48", "STOP",
    ]);
    inv.serve(
        "OPEN 0 0",
        || {
            if n == N + 4 {
                lab.put("hwmon4/temp1_input", "85000");
            }
            let cmd = input[n];
            n += 1;
            Ok(Some(cmd.into()))
        },
        |line| {
            lines.push(line);
            Ok(())
        },
    )
    .unwrap();
    assert!(lines[N + 1].contains(" 50 CAL:Testing"));
    assert!(lines[N + 2].ends_with(" 48"));
    assert!(lines[N + 4].contains(" 100 CAL:Interrupted"));
    assert_eq!(lab.state(), ("5".into(), "255".into()));
}
#[test]
fn invalid_command_or_lost_reply_restores_after_takeover() {
    for fault in ["SET 39", "SET 101", "SET -1", "READ", "UNKNOWN", "pipe"] {
        let lab = Lab::new();
        let mut inv = lab.scan();
        let mut input = batch(&["SET 60", fault]).into_iter();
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
fn live_inputs_include_extra_temperatures_and_preserve_zero_rpm() {
    use crate::sensors::Sensors;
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

fn mixed_lab() -> Lab {
    let lab = Lab::new();
    for (name, v) in [
        ("hwmon8/fan1_input", "2900"),
        ("hwmon8/pwm1", "125"),
        ("hwmon8/pwm1_enable", "2"),
        ("hwmon13/fan7_input", "2710"),
        ("hwmon13/fan7_label", "CPU_OPT"),
        ("hwmon13/pwm7", "173"),
        ("hwmon13/pwm7_enable", "5"),
    ] {
        lab.put(name, v);
    }
    lab
}
#[test]
fn radiator_and_intake_take_independent_inputs_without_controlling_gpu_or_pump() {
    let lab = mixed_lab();
    for (name, value) in [
        ("hwmon4/temp1_crit", "89000"),
        ("hwmon13/fan1_label", "CPU_FAN"),
        ("hwmon13/fan1_input", "1000"),
        ("hwmon13/pwm1", "145"),
        ("hwmon13/pwm1_enable", "5"),
    ] {
        lab.put(name, value);
    }
    let open = "OPEN 0:0 0 1:2 1";
    assert!(exchange(&mut lab.scan(), "OPEN 0:0 0 1:0 1", &batch(&["SET 50 50"])).is_err());
    assert_eq!(text(&lab.0.join("hwmon13/pwm1")), "145");
    assert_eq!(lab.state(), ("5".into(), "160".into()));
    for (cpu, gpu, hottest, intake) in [(53, 79, 79, 48), (77, 51, 77, 48), (53, 83, 83, 100)] {
        lab.put("hwmon4/temp1_input", &format!("{cpu}000"));
        lab.put("hwmon8/temp1_input", &format!("{gpu}000"));
        let lines = exchange(
            &mut lab.scan(),
            open,
            &batch(&["SET 43 48", "SET 43 48", "STOP"]),
        )
        .unwrap();
        assert_eq!(
            lines[N + 1],
            format!("S {cpu}.000 1000 43 87 0|S {hottest}.000 950 {intake} 87 {gpu}000")
        );
        for (file, expected) in [
            ("hwmon13/pwm1_enable", "5"),
            ("hwmon13/pwm6_enable", "5"),
            ("hwmon13/pwm7", "173"),
            ("hwmon13/pwm7_enable", "5"),
            ("hwmon8/pwm1", "125"),
            ("hwmon8/pwm1_enable", "2"),
        ] {
            assert_eq!(text(&lab.0.join(file)), expected);
        }
    }
}

#[test]
fn gpu_input_gaps_follow_cpu_without_forcing_full_speed_or_erasing_real_heat() {
    let lab = mixed_lab();
    for (name, value) in [
        ("hwmon4/temp1_crit", "89000"),
        ("hwmon8/temp1_input", "61000"),
        ("hwmon13/fan1_label", "CPU_FAN"),
        ("hwmon13/fan1_input", "879"),
        ("hwmon13/pwm1", "145"),
        ("hwmon13/pwm1_enable", "5"),
        ("hwmon13/fan2_label", "SYS_FAN3"),
        ("hwmon13/fan2_input", "1011"),
        ("hwmon13/pwm2", "154"),
        ("hwmon13/pwm2_enable", "5"),
    ] {
        lab.put(name, value);
    }
    let mut inv = lab.scan();
    let mut lines = vec![];
    let mut step = 0;
    inv.serve(
        "OPEN 0:0 0 1:2 1 2:2 1",
        || {
            step += 1;
            if step <= N {
                return Ok(Some("READ".into()));
            }
            let (cpu, gpu, cmd) = match step - N {
                1 | 2 => (53, "61000", "SET 42 59 59"),
                3 => (56, "error", "SET 44 45 45"),
                4 => (56, "65000", "SET 45 46 46"),
                5 => (56, "62000", "SET 43 48 48"),
                6 => (56, "0", "SET 42 52 52"),
                7 | 8 => (56, "error", "SET 42 44 44"),
                9 | 10 => (56, "68000", "SET 42 60 60"),
                11 => (87, "error", "SET 42 50 50"),
                12 => (56, "error", "SET 42 50 50"),
                13 => (56, "82000", "SET 42 52 52"),
                14 => (56, "error", "SET 42 49 49"),
                15 => (56, "83000", "SET 42 54 54"),
                16 | 17 => (56, "error", "SET 42 45 45"),
                18 => (56, "80000", "SET 42 61 61"),
                19 => (56, "78000", "SET 42 62 62"),
                _ => return Ok(Some("STOP".into())),
            };
            lab.put("hwmon4/temp1_input", &format!("{cpu}000"));
            lab.put("hwmon8/temp1_input", gpu);
            Ok(Some(cmd.into()))
        },
        |line| {
            lines.push(line);
            Ok(())
        },
    )
    .unwrap();
    let check = |i: usize, cpu, intake, suffix: &str| {
        let fields: Vec<_> = lines[N + i - 1].split('|').collect();
        assert_eq!(fields.len(), 3);
        for (f, expected) in fields.iter().zip([cpu, intake, intake]) {
            assert_eq!(
                f.split_whitespace().nth(3).unwrap().parse::<u32>().unwrap(),
                expected,
                "{f}"
            );
        }
        assert!(!fields[0].contains("GPU_"));
        for f in &fields[1..] {
            assert!(f.ends_with(suffix), "{f}");
        }
    };
    check(2, 42, 59, "87 61000");
    check(3, 44, 45, "87 0 GPU_WAIT");
    check(4, 45, 46, "87 65000");
    check(5, 43, 48, "87 62000");
    check(6, 42, 52, "87 0 GPU_WAIT");
    check(7, 42, 44, "87 0 GPU_WAIT");
    check(8, 42, 44, "87 0 GPU_WAIT");
    check(9, 42, 60, "87 68000");
    check(10, 42, 60, "87 68000");
    check(11, 100, 100, "87 0 GPU_WAIT");
    check(12, 42, 50, "87 0 GPU_WAIT");
    check(13, 42, 52, "87 82000");
    check(14, 42, 49, "87 0 GPU_WAIT");
    check(15, 42, 100, "87 83000");
    check(16, 42, 100, "87 0 GPU_HOT");
    check(17, 42, 100, "87 0 GPU_HOT");
    check(18, 42, 100, "87 80000");
    check(19, 42, 62, "87 78000");
    assert_eq!(text(&lab.0.join("hwmon13/pwm7")), "173");
    assert_eq!(text(&lab.0.join("hwmon8/pwm1")), "125");
}

#[test]
fn missing_gpu_never_grants_control_or_hides_a_bad_cpu_stall_or_pump() {
    for (path, fault, message) in [
        ("hwmon13/fan6_input", "0", "stalled"),
        ("hwmon13/fan6_input", "3000", worker::FAST_WARNING),
        ("hwmon4/temp1_input", "9000", "Invalid temperature"),
    ] {
        let lab = Lab::new();
        lab.put("hwmon8/temp1_input", "62000");
        let mut inv = lab.scan();
        lab.put("hwmon8/temp1_input", "error");
        let e = exchange(&mut inv, "OPEN 0 1", &batch(&["SET 50"])).unwrap_err();
        assert!(e.contains("GPU temperature missing"));
        assert_eq!(lab.state(), ("5".into(), "160".into()));
        lab.put("hwmon8/temp1_input", "62000");
        let mut n = 0;
        let err = inv
            .serve(
                "OPEN 0 1",
                || {
                    n += 1;
                    if n == N + 3 {
                        lab.put("hwmon8/temp1_input", "error");
                        lab.put(path, fault);
                    }
                    if n > N + 3 {
                        return Ok(None);
                    }
                    Ok(Some(if n <= N { "READ" } else { "SET 50" }.into()))
                },
                |_| Ok(()),
            )
            .unwrap_err();
        assert!(
            err.starts_with("RESTORED ") && err.contains(message),
            "{err}"
        );
        assert_eq!(lab.state().0, "5");
    }
}

#[test]
fn independent_then_shared_gpu_and_motherboard_restore_without_touching_pump() {
    let lab = mixed_lab();
    for (open, expected) in [
        ("OPEN 0:0 0 2:1 0", "S 53.000 950 43|S 79.000 2900 48"),
        ("OPEN 0:3 0 2:3 0", "S 53.000 950 48|S 79.000 2900 48"),
    ] {
        let mut inv = lab.scan();
        assert!(inv.describe().contains("G\t2\tamdgpu"));
        let lines = exchange(&mut inv, open, &batch(&["SET 43 48", "SET 43 48", "STOP"])).unwrap();
        assert_eq!(lines[N], "S 53.000 950 100|S 79.000 2900 100");
        assert_eq!(lines[N + 1], expected);
        assert_eq!(lab.state(), ("5".into(), "255".into()));
        assert_eq!(text(&lab.0.join("hwmon8/pwm1_enable")), "2");
        assert_eq!(text(&lab.0.join("hwmon13/pwm7_enable")), "5");
        assert_eq!(text(&lab.0.join("hwmon13/pwm7")), "173");
    }
}
#[test]
fn batch_rejects_bad_requests_before_any_output_is_touched() {
    let lab = mixed_lab();
    for (open, cmd) in [
        ("OPEN 0 0 0 0", "SET 50 50"),
        ("OPEN 0:8 0", "SET 50"),
        ("OPEN 0 0 1 0", "SET 50 50"),
        ("OPEN 0 0 2 0", "SET 50 39"),
        ("OPEN 0 0 2 0", "SET 50"),
        ("OPEN 0 0 2 0", "SET 50 50 50"),
        ("OPEN 0 0 2 1", "SET 50 50"),
    ] {
        let result = exchange(&mut lab.scan(), open, &batch(&[cmd]));
        assert!(result.is_err());
        assert_eq!(lab.state(), ("5".into(), "160".into()));
        assert_eq!(text(&lab.0.join("hwmon8/pwm1")), "125");
        assert_eq!(text(&lab.0.join("hwmon13/pwm7")), "173");
    }
    // Even when a pump slows down into the fan range it remains reserved.
    lab.put("hwmon13/fan7_input", "1200");
    assert!(lab.scan().fans[1].control.is_err());
    lab.put("hwmon13/name", "it8696");
    lab.put("hwmon13/fan6_input", "1120");
    lab.put("hwmon13/pwm6_enable", "2");
    assert!(lab.scan().fans[0].control.is_err());
}
#[test]
fn gpu_sensor_loss_and_partial_batch_failure_restore_all_touched_outputs() {
    for mode_changed in [false, true] {
        let lab = mixed_lab();
        let mut inv = lab.scan();
        let mut n = 0;
        let err = inv
            .serve(
                "OPEN 0 0 2 0",
                || {
                    n += 1;
                    if n == N + 1 && mode_changed {
                        lab.put("hwmon8/pwm1_enable", "1")
                    }
                    if n == N + 2 {
                        lab.put("hwmon8/temp1_input", "bad")
                    }
                    Ok(Some(if n <= N { "READ" } else { "SET 43 45" }.into()))
                },
                |_| Ok(()),
            )
            .unwrap_err();
        assert!(err.starts_with("RESTORED "));
        assert_eq!(lab.state(), ("5".into(), "255".into()));
        assert_eq!(
            text(&lab.0.join("hwmon8/pwm1_enable")),
            if mode_changed { "1" } else { "2" }
        );
    }
}
#[test]
fn gpu_only_scan_needs_local_heat_rpm_and_restorable_firmware() {
    let lab = mixed_lab();
    lab.put("hwmon4/temp1_input", "bad");
    lab.put("hwmon8/temp2_input", "84000");
    assert_eq!(
        exchange(&mut lab.scan(), "OPEN 2 0", &["READ"]).unwrap(),
        ["S 84.000 2900 0"]
    );
    for (file, value) in [
        ("pwm1_enable", "1"),
        ("fan1_input", "0"),
        ("temp1_input", "bad"),
    ] {
        let lab = mixed_lab();
        lab.put(&format!("hwmon8/{file}"), value);
        assert!(lab.scan().fans[2].control.is_err())
    }
}
