//! Linux adapter. No direct port access or module loading. Hold opened attributes throughout
//! the session so a removed device cannot silently become a different hwmonN.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, Read, Seek, Write},
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;
const TIMEOUT: Duration = Duration::from_millis(2200);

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
    if !nct && !ite {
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
    initial: u32,
    control: Result<Output>,
}
#[derive(Default)]
struct Inventory {
    cpu: Vec<(String, File)>,
    gpu: Vec<(String, File)>,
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
                if let Ok(crit) = text(&dir.join(format!("temp{id}_crit"))).parse::<u32>()
                    && crit > 0
                    && crit < 89000
                {
                    low_limit = true;
                }
            }
            if inv.cpu.len() == before {
                inv.cpu.extend(cores);
            }
        }
        if inv.cpu.is_empty() {
            return Err(
                "No readable CPU temperature. Check coretemp, k10temp or CPU thermal sensors."
                    .into(),
            );
        }
        for dir in chips {
            let chip = text(&dir.join("name"));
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
                let control = if !pwm_label.is_empty() && pwm_label != label {
                    Err("Unmatched PWM and fan labels. Monitoring only.".into())
                } else {
                    output(&dir, &chip, idx, &label, rpm, low_limit)
                };
                inv.fans.push(Fan {
                    name: format!("{chip} / {device} / fan{idx} {label}"),
                    speed: Some(speed),
                    initial: rpm,
                    control,
                });
            }
        }
        if inv.fans.is_empty() {
            inv.fans.push(Fan {
                name: "Temperatures only".into(),
                speed: None,
                initial: 0,
                control: Err("No readable fan tachometers. Monitoring temperatures only.".into()),
            });
        }
        Ok(inv)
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
            labels(&self.cpu),
            if self.gpu.is_empty() {
                "-".into()
            } else {
                labels(&self.gpu)
            }
        );
        for (i, f) in self.fans.iter().enumerate() {
            let reason = f.control.as_ref().err().map_or("-", String::as_str);
            lines.push_str(&format!("F\t{i}\t{}\t{}\t{reason}\n", f.name, f.initial));
        }
        lines.push_str("READY");
        lines
    }
    fn serve(
        &mut self,
        open: &str,
        mut read: impl FnMut() -> Result<Option<String>>,
        mut send: impl FnMut(String) -> Result<()>,
    ) -> Result<()> {
        let args: Vec<_> = open.split_whitespace().collect();
        let ["OPEN", index, mix @ ("0" | "1")] = args.as_slice() else {
            return Err("Invalid sensor request".into());
        };
        let fan = self
            .fans
            .get_mut(index.parse::<usize>().map_err(|_| "Invalid fan")?)
            .ok_or("Unknown fan")?;
        if *mix == "1" && self.gpu.is_empty() {
            return Err("GPU unavailable".into());
        }
        let mut sensors = self
            .cpu
            .iter_mut()
            .chain(self.gpu.iter_mut().filter(|_| *mix == "1"))
            .collect::<Vec<_>>();
        let mut healthy = 0u32;
        let mut active = false;
        let mut last = Instant::now();
        let mut wall = std::time::SystemTime::now();
        let result = (|| {
            while let Some(cmd) = read()? {
                if cmd == "STOP" {
                    break;
                }
                // Wall time also detects suspend on Linux, where CLOCK_MONOTONIC pauses.
                if last.elapsed() > TIMEOUT || wall.elapsed().map_or(true, |d| d > TIMEOUT) {
                    return Err("Controller heartbeat expired".into());
                }
                last = Instant::now();
                wall = std::time::SystemTime::now();
                let mut raw = 0u32;
                for (_, file) in &mut sensors {
                    let t = value(file)?;
                    if !(10000..=115000).contains(&t) {
                        return Err("Invalid temperature".into());
                    }
                    raw = raw.max(t);
                }
                let rpm = match &mut fan.speed {
                    Some(f) => value(f)?,
                    None => 0,
                };
                let spinning = (150..=10000).contains(&rpm);
                let mut duty = 0;
                if cmd == "READ" && !active {
                    healthy = if spinning { healthy + 1 } else { 0 };
                } else if let Some(s) = cmd.strip_prefix("SET ")
                    && healthy >= 3
                    && spinning
                {
                    let n = s.parse::<u32>().map_err(|_| "Invalid duty")?;
                    if !(40..=100).contains(&n) || last.elapsed() > Duration::from_secs(1) {
                        return Err("Invalid or stale request".into());
                    }
                    let hw = fan.control.as_mut().map_err(|e| e.clone())?;
                    hw.check()?;
                    let floor = if !active || raw >= 83000 {
                        100
                    } else if raw >= 80000 {
                        90
                    } else if raw >= 78000 {
                        75
                    } else {
                        40
                    };
                    duty = n.max(floor);
                    hw.set(duty)?;
                    active = true;
                } else {
                    return Err("Fan stalled or invalid control request".into());
                }
                send(format!("S {:.3} {rpm} {duty}", raw as f32 / 1000.))?;
            }
            Ok(())
        })();
        if let Ok(ref mut output) = fan.control {
            output.restore()?;
        }
        result
    }
}

pub fn run(list: bool) -> Result<()> {
    let result = (|| {
        let mut inv = Inventory::discover(Path::new("/sys/class/hwmon"))?;
        println!("{}", inv.describe());
        if list {
            return Ok(());
        }
        let (tx, rx) = mpsc::sync_channel(2);
        std::thread::spawn(move || {
            for line in io::stdin().lock().lines().map_while(io::Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let receive = |limit| match rx.recv_timeout(limit) {
            Ok(cmd) => Ok(Some(cmd)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
            Err(_) => Err("Controller heartbeat expired".to_string()),
        };
        let Some(open) = receive(Duration::from_secs(120))? else {
            return Ok(());
        };
        inv.serve(
            &open,
            || receive(TIMEOUT),
            |msg| writeln!(io::stdout(), "{msg}").map_err(|e| e.to_string()),
        )?;
        let _ = writeln!(io::stdout(), "DONE");
        Ok(())
    })();
    if let Err(e) = &result {
        let _ = writeln!(io::stdout(), "ERROR {e}");
    }
    result
}

#[cfg(test)]
mod tests;
