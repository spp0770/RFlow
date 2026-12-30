//! Linux adapter. No direct port access or module loading. Hold opened attributes throughout
//! the session so a removed device cannot silently become a different hwmonN.
use crate::worker::{self, Hardware, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    path::Path,
};

fn text(p: &Path) -> String {
    fs::read_to_string(p)
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
fn value(f: &mut File) -> Result<u32> {
    f.rewind().map_err(|e| e.to_string())?;
    let mut s = String::new();
    f.read_to_string(&mut s).map_err(|e| e.to_string())?;
    s.trim()
        .parse()
        .map_err(|_| "Invalid or missing hwmon value".into())
}
fn put(f: &mut File, n: u32) -> Result<()> {
    f.rewind().map_err(|e| e.to_string())?;
    let data = format!("{n}\n");
    if f.write(data.as_bytes()).map_err(|e| e.to_string())? != data.len() {
        return Err("Incomplete hwmon write".into());
    }
    Ok(())
}

struct Output {
    mode: File,
    duty: File,
    original: u32,
    last: Option<u32>,
    touched: bool,
}
impl Output {
    fn check(&mut self) -> Result<()> {
        if let Some(expected) = self.last {
            let mode = value(&mut self.mode)?;
            // Some Nuvoton drivers represent a full-speed manual setting as mode zero.
            if (mode != 1 && !(mode == 0 && expected == 255))
                || value(&mut self.duty)?.abs_diff(expected) > 2
            {
                return Err("PWM readback mismatch. Check for another controller.".into());
            }
        }
        Ok(())
    }
    fn set(&mut self, percent: u32) -> Result<()> {
        if !(40..=100).contains(&percent) {
            return Err("Duty out of range".into());
        }
        self.write_pwm(percent)
    }
    fn set_low(&mut self, percent: u32) -> Result<()> {
        if self.last.is_none()
            || !(u32::from(worker::calibration::LOWEST_TEST)..40).contains(&percent)
        {
            return Err("Invalid low-speed step".into());
        }
        self.write_pwm(percent)
    }
    fn write_pwm(&mut self, percent: u32) -> Result<()> {
        if !self.touched {
            // flock is advisory on Linux. Windows file-lock semantics differ in fixture tests.
            #[cfg(target_os = "linux")]
            self.mode
                .try_lock()
                .map_err(|_| "Cannot lock the selected fan control.")?;
            if value(&mut self.mode)? != self.original {
                return Err("Fan mode changed. Rescan.".into());
            }
            self.touched = true;
            put(&mut self.mode, 1)?;
        }
        let target = (255 * percent + 50) / 100;
        if self.last != Some(target) {
            put(&mut self.duty, target)?;
            self.last = Some(target);
        }
        self.check()
    }
    fn restore(&mut self) -> Result<()> {
        if !self.touched {
            return Ok(());
        }
        // Leave maximum cooling as the fallback if the automatic mode cannot be restored.
        let _ = put(&mut self.duty, 255);
        if put(&mut self.mode, self.original).is_err() || value(&mut self.mode) != Ok(self.original)
        {
            return Err("Automatic fan mode restore unverified. Check cooling.".into());
        }
        self.touched = false;
        Ok(())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn output(
    dir: &Path,
    chip: &str,
    idx: usize,
    label: &str,
    rpm: u32,
    low_limit: bool,
) -> Result<Output> {
    if low_limit {
        return Err("CPU temperature limit is too low for this curve. Monitoring only.".into());
    }
    // Never generalize the GPU exception to other PWM drivers or channels.
    let graphics = chip == "amdgpu" && idx == 1;
    if matches!((chip, idx), ("it8696", 5..) | ("it8695", _)) {
        return Err("Protected motherboard header.".into());
    }
    if !graphics && !crate::identify::named_fan(label) {
        return Err("Unidentified or reserved header. Monitoring only.".into());
    }
    if !graphics && rpm >= worker::FAST_TACH {
        return Err(worker::FAST_WARNING.into());
    }
    let name = label.to_ascii_lowercase();
    if [
        "pump", "aio", "opt", "water", "liquid", "w_p", "/wp", "vrm", "gpu",
    ]
    .iter()
    .any(|v| name.contains(v))
    {
        return Err("Reserved or ambiguous header. Monitoring only.".into());
    }
    if !(150..=10000).contains(&rpm) {
        return Err("Check RPM and rescan with the fan spinning.".into());
    }
    // pwmN_enable is driver-specific. Do not treat arbitrary pwm files as PC fan controls.
    let nct = matches!(
        chip,
        "nct6106"
            | "nct6116"
            | "nct6775"
            | "nct6776"
            | "nct6779"
            | "nct6791"
            | "nct6792"
            | "nct6793"
            | "nct6795"
            | "nct6796"
            | "nct6797"
            | "nct6798"
            | "nct6799"
    );
    let ite = matches!(
        chip,
        "it8603"
            | "it8613"
            | "it8620"
            | "it8628"
            | "it8686"
            | "it8688"
            | "it8689"
            | "it8696"
            | "it8705"
            | "it8712"
            | "it8716"
            | "it8718"
            | "it8720"
            | "it8721"
            | "it8728"
            | "it8771"
            | "it8772"
    );
    if !nct && !ite && !graphics {
        return Err("No supported motherboard PWM driver for this device.".into());
    }
    let open = |name: String| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join(name))
            .map_err(|_| {
                format!("Missing or restricted pwm{idx} / pwm{idx}_enable. Monitoring only.")
            })
    };
    let mut mode = open(format!("pwm{idx}_enable"))?;
    let mut duty = open(format!("pwm{idx}"))?;
    let original = value(&mut mode)?;
    if !(original == 2 || nct && (matches!(original, 3 | 5) || original == 4 && chip == "nct6775"))
        || value(&mut duty)? > 255
    {
        return Err("No restorable automatic mode. Check firmware and other controllers.".into());
    }
    Ok(Output {
        mode,
        duty,
        original,
        last: None,
        touched: false,
    })
}

struct Fan {
    name: String,
    speed: Option<File>,
    gpu_temp: Vec<File>,
    initial: u32,
    control: Result<Output>,
}
#[derive(Default)]
struct Inventory {
    trip: Option<u8>,
    cpu: Vec<(String, File)>,
    gpu: Vec<(String, File)>,
    nvidia: Vec<crate::gpu_control::Fan>,
    fans: Vec<Fan>,
}
fn indices(dir: &Path, key: &str) -> Vec<usize> {
    let mut ids: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let name = e.ok()?.file_name();
            let n = name
                .to_str()?
                .strip_prefix(key)?
                .strip_suffix("_input")?
                .parse()
                .ok()?;
            (n > 0).then_some(n)
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

impl Inventory {
    fn discover(root: &Path) -> Result<Self> {
        let mut inv = Self::default();
        let mut chips: Vec<_> = fs::read_dir(root)
            .map_err(|e| e.to_string())?
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("hwmon"))
            .map(|e| e.path())
            .collect();
        chips.sort();
        let mut low_limit = false;
        let amd = if root == Path::new("/sys/class/hwmon") {
            rflow::ryzen_max(&crate::machine().cpu)
        } else {
            None
        };
        for dir in &chips {
            let chip = text(&dir.join("name"));
            let mut cores = Vec::new();
            let before = inv.cpu.len();
            for id in indices(dir, "temp") {
                let label = text(&dir.join(format!("temp{id}_label")));
                let Ok(mut f) = File::open(dir.join(format!("temp{id}_input"))) else {
                    continue;
                };
                if !matches!(value(&mut f), Ok(10000..=115000)) {
                    continue;
                }
                let name = format!(
                    "{chip} / {}",
                    if label.is_empty() {
                        format!("temp{id}")
                    } else {
                        label.clone()
                    }
                );
                match chip.as_str() {
                    "coretemp" if id == 1 || label.starts_with("Package id ") => {
                        inv.cpu.push((name, f))
                    }
                    "coretemp" if label.starts_with("Core ") => cores.push((name, f)),
                    "k10temp" | "zenpower" if id == 1 || label == "Tdie" || label == "Tctl" => {
                        inv.cpu.push((name, f))
                    }
                    "cpu_thermal" | "cpu_thermal_zone" | "cpu-thermal" | "x86_pkg_temp"
                        if id == 1 =>
                    {
                        inv.cpu.push((name, f))
                    }
                    "amdgpu" | "nouveau" | "i915" | "xe" | "nvidia" if id == 1 => {
                        inv.gpu.push((name, f));
                        continue;
                    }
                    _ => continue,
                }
                let crit = text(&dir.join(format!("temp{id}_crit")))
                    .parse::<u32>()
                    .ok();
                low_limit |= matches!(crit, Some(1..=88999));
                let reported = crit
                    .filter(|n| (89000..=115000).contains(n))
                    .map(|n| (n / 1000) as u8);
                let limit = match chip.as_str() {
                    "coretemp" => reported,
                    "k10temp" | "zenpower" => amd.into_iter().chain(reported).min(),
                    _ => None,
                };
                let trip = rflow::cpu_trip(limit);
                inv.trip = Some(inv.trip.map_or(trip, |n| n.min(trip)));
            }
            if inv.cpu.len() == before {
                inv.cpu.extend(cores);
            }
        }
        if root == Path::new("/sys/class/hwmon") {
            inv.nvidia = crate::gpu_control::nvidia();
        }
        for dir in chips {
            let chip = text(&dir.join("name"));
            if chip == "nvidia" && !inv.nvidia.is_empty() {
                continue;
            }
            let device = dir.file_name().unwrap().to_string_lossy();
            for idx in indices(&dir, "fan") {
                let Ok(mut speed) = File::open(dir.join(format!("fan{idx}_input"))) else {
                    continue;
                };
                let Ok(rpm @ 0..=30000) = value(&mut speed) else {
                    continue;
                };
                let label = text(&dir.join(format!("fan{idx}_label")));
                let pwm_label = text(&dir.join(format!("pwm{idx}_label")));
                let mut gpu_temp = vec![];
                let graphics = chip == "amdgpu" && idx == 1;
                if graphics
                    && let Ok(mut edge) = File::open(dir.join("temp1_input"))
                    && matches!(value(&mut edge), Ok(10000..=115000))
                {
                    gpu_temp.push(edge);
                    for i in [2, 3] {
                        let path = dir.join(format!("temp{i}_input"));
                        if path.exists() {
                            let Ok(f) = File::open(path) else {
                                gpu_temp.clear();
                                break;
                            };
                            gpu_temp.push(f)
                        }
                    }
                }
                let control = if graphics && gpu_temp.is_empty() {
                    Err("No GPU temperature. Monitoring only.".into())
                } else if !graphics && inv.cpu.is_empty() {
                    Err("No CPU temperature. Monitoring only.".into())
                } else if !pwm_label.is_empty() && pwm_label != label {
                    Err("Unmatched PWM and fan labels. Monitoring only.".into())
                } else {
                    output(&dir, &chip, idx, &label, rpm, low_limit && !graphics)
                };
                inv.fans.push(Fan {
                    name: format!("{chip} / {device} / fan{idx} {label}"),
                    speed: Some(speed),
                    gpu_temp,
                    initial: rpm,
                    control,
                });
            }
        }
        if inv.cpu.is_empty()
            && !inv.fans.iter().any(|f| !f.gpu_temp.is_empty())
            && inv.nvidia.is_empty()
        {
            return Err("No CPU or GPU temperature".into());
        }
        if inv.fans.is_empty() && inv.nvidia.is_empty() {
            inv.fans.push(Fan {
                name: "Temperatures only".into(),
                speed: None,
                gpu_temp: vec![],
                initial: 0,
                control: Err("No readable fan tachometers. Monitoring temperatures only.".into()),
            });
        }
        Ok(inv)
    }
}
impl Hardware for Inventory {
    fn role(&self, index: usize) -> Option<worker::calibration::Role> {
        let f = self.fans.get(index)?;
        if f.control.is_err() || !f.gpu_temp.is_empty() {
            return None;
        }
        crate::identify::role(&f.name)
    }
    fn apply_low(&mut self, index: usize, duty: u32) -> Result<()> {
        self.role(index).ok_or("Invalid calibration target")?;
        let fan = &mut self.fans[index];
        let rpm = value(fan.speed.as_mut().ok_or("Missing fan speed")?)?;
        if !(150..worker::FAST_TACH).contains(&rpm) {
            return Err("Unsafe fan speed".into());
        }
        let output = fan.control.as_mut().map_err(|e| e.clone())?;
        output.check()?;
        if duty < 40 {
            output.set_low(duty)
        } else {
            output.set(duty)
        }
    }
    fn nvidia(&self, index: usize) -> Option<worker::Nvidia> {
        self.nvidia.get(index.checked_sub(self.fans.len())?)?.nvml()
    }
    fn cpu_trip(&self) -> u8 {
        self.trip.unwrap_or(rflow::FALLBACK)
    }
    fn gpu_temperatures(&mut self, out: &mut worker::GpuTemps) {
        for fan in &self.nvidia {
            out.record(fan.sample().ok().map(|(temp, _)| temp));
        }
        for (_, file) in &mut self.gpu {
            out.record(value(file).ok());
        }
    }
    fn graphics_fan(&self, index: usize) -> bool {
        index >= self.fans.len() || !self.fans[index].gpu_temp.is_empty()
    }
    fn writable(&self, index: usize) -> Result<()> {
        if index >= self.fans.len() {
            return self.nvidia[index - self.fans.len()].check();
        }
        self.fans[index]
            .control
            .as_ref()
            .map(|_| ())
            .map_err(Clone::clone)
    }
    fn describe(&self) -> String {
        let labels = |s: &[(String, File)]| {
            s.iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let mut lines = format!(
            "T\t{}\t{}\n",
            if self.cpu.is_empty() {
                "-".into()
            } else {
                labels(&self.cpu)
            },
            if !self.nvidia.is_empty() {
                "GPU".to_string()
            } else if self.gpu.is_empty() {
                "-".into()
            } else {
                labels(&self.gpu)
            }
        );
        for (i, f) in self.fans.iter().enumerate() {
            let reason = f.control.as_ref().err().map_or("-", String::as_str);
            let kind = if self.graphics_fan(i) { "G" } else { "F" };
            lines.push_str(&format!(
                "{kind}\t{i}\t{}\t{}\t{reason}\n",
                f.name, f.initial
            ));
        }
        for (i, f) in self.nvidia.iter().enumerate() {
            f.describe(&mut lines, self.fans.len() + i);
        }
        lines.push_str("READY");
        lines
    }
    fn select(&self, index: usize, gaming: bool) -> Result<()> {
        if index >= self.fans.len() + self.nvidia.len() {
            return Err("Unknown fan".into());
        }
        if (self.cpu.is_empty() && !self.graphics_fan(index)) || gaming && self.graphics_fan(index)
        {
            return Err("Missing temperature source.".into());
        }
        if gaming && self.gpu.is_empty() && self.nvidia.is_empty() {
            return Err("GPU unavailable".into());
        }
        Ok(())
    }
    fn sample(&mut self, index: usize) -> Result<(u32, u32)> {
        let mut raw = 0;
        if index >= self.fans.len() {
            return self.nvidia[index - self.fans.len()].sample();
        }
        if self.graphics_fan(index) {
            let fan = &mut self.fans[index];
            for t in &mut fan.gpu_temp {
                let reading = value(t)?;
                if !(10000..=115000).contains(&reading) {
                    return Err("Invalid GPU temperature".into());
                }
                raw = raw.max(reading);
            }
            return Ok((raw, value(fan.speed.as_mut().ok_or("Missing GPU fan")?)?));
        }
        for (_, file) in &mut self.cpu {
            let t = value(file)?;
            if !(10000..=115000).contains(&t) {
                return Err("Invalid temperature".into());
            }
            raw = raw.max(t);
        }
        let rpm = match &mut self.fans[index].speed {
            Some(f) => value(f)?,
            None => 0,
        };
        Ok((raw, rpm))
    }
    fn apply(&mut self, index: usize, duty: u32) -> Result<()> {
        if index >= self.fans.len() {
            return self.nvidia[index - self.fans.len()].apply(duty);
        }
        let fan = &mut self.fans[index];
        if fan.gpu_temp.is_empty() {
            let rpm = value(fan.speed.as_mut().ok_or("Missing fan speed")?)?;
            if rpm >= worker::FAST_TACH {
                return Err(worker::FAST_WARNING.into());
            }
            if rpm < 150 {
                return Err("Fan stalled".into());
            }
        }
        let hw = fan.control.as_mut().map_err(|e| e.clone())?;
        hw.check()?;
        hw.set(duty)
    }
    fn restore(&mut self, index: usize) -> Result<()> {
        if index >= self.fans.len() {
            return self.nvidia[index - self.fans.len()].restore();
        }
        if let Ok(ref mut output) = self.fans[index].control {
            output.restore()?;
        }
        Ok(())
    }
}
pub fn run(list: bool) -> Result<()> {
    worker::run(Inventory::discover(Path::new("/sys/class/hwmon")), list)
}
enum InputKind {
    Temperature,
    Tach,
}
struct Inputs(Vec<(String, File, InputKind)>);
impl crate::sensors::Sensors for Inputs {
    fn columns(&self) -> Vec<String> {
        self.0.iter().map(|(name, _, _)| name.clone()).collect()
    }
    fn read(&mut self, values: &mut Vec<Option<f64>>) {
        let mut buf = [0; 512];
        for (_, file, kind) in &mut self.0 {
            let s = file
                .rewind()
                .and_then(|()| file.read(&mut buf))
                .ok()
                .and_then(|n| std::str::from_utf8(&buf[..n]).ok())
                .unwrap_or_default();
            values.push(match (kind, s.trim().parse::<i64>().ok()) {
                (InputKind::Temperature, Some(t @ -50000..=150000)) => Some(t as f64 / 1000.),
                (InputKind::Tach, Some(rpm @ 0..=100000)) => Some(rpm as f64),
                _ => None,
            });
        }
    }
}
// Read only input attributes, including channels ineligible for control.
pub fn sensors(root: &Path) -> Result<impl crate::sensors::Sensors> {
    let system = root == Path::new("/sys/class/hwmon");
    let mut sources = vec![];
    let mut dirs: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("hwmon"))
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for dir in dirs {
        let chip = text(&dir.join("name"));
        let device = dir.file_name().unwrap().to_string_lossy();
        for (key, unit) in [("temp", "C"), ("fan", "RPM")] {
            for id in indices(&dir, key) {
                let attr = format!("{key}{id}");
                let label = text(&dir.join(format!("{attr}_label")));
                if let Ok(file) = File::open(dir.join(format!("{attr}_input"))) {
                    sources.push((
                        format!("{device} {chip} {attr} {label} {unit}"),
                        file,
                        if key == "temp" {
                            InputKind::Temperature
                        } else {
                            InputKind::Tach
                        },
                    ));
                }
            }
        }
    }
    if system {
        // Some SoCs and laptops expose thermal zones independently of hwmon.
        // Keep the source name visible, even when two drivers read the same die.
        append_thermal_zones(Path::new("/sys/class/thermal"), &mut sources);
    }
    let nvidia = if system {
        crate::gpu_control::nvidia()
    } else {
        vec![]
    };
    if !nvidia.is_empty() {
        sources.retain(|(name, _, _)| !name.contains(" nvidia "));
    }
    Ok(AllInputs {
        inputs: Inputs(sources),
        nvidia,
    })
}
struct AllInputs {
    inputs: Inputs,
    nvidia: Vec<crate::gpu_control::Fan>,
}
impl crate::sensors::Sensors for AllInputs {
    fn columns(&self) -> Vec<String> {
        let mut names = self.inputs.columns();
        for f in &self.nvidia {
            if let Some(name) = f.label().strip_suffix(" / fan 1") {
                names.push(format!("{name} core_C"))
            }
            names.push(format!("{}_RPM", f.label()))
        }
        names
    }
    fn read(&mut self, values: &mut Vec<Option<f64>>) {
        self.inputs.read(values);
        for f in &self.nvidia {
            let s = f.sample().ok();
            if f.label().ends_with(" / fan 1") {
                values.push(s.map(|p| p.0 as f64 / 1000.))
            }
            values.push(s.map(|p| p.1 as f64));
        }
    }
}

fn append_thermal_zones(root: &Path, sources: &mut Vec<(String, File, InputKind)>) {
    let mut dirs: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect();
    dirs.sort();
    for dir in dirs {
        let name = dir.file_name().unwrap().to_string_lossy();
        if name
            .strip_prefix("thermal_zone")
            .and_then(|s| s.parse::<u32>().ok())
            .is_some()
            && let Ok(file) = File::open(dir.join("temp"))
        {
            sources.push((
                format!("{name} {} C", text(&dir.join("type"))),
                file,
                InputKind::Temperature,
            ));
        }
    }
}

#[cfg(test)]
mod tests;
