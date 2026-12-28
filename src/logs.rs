//! Streaming analysis. Keep whole-session statistics and a bounded min/max
//! envelope, including gaps, so a long gaming trace never needs to live in RAM.
use crate::worker::Result;
use std::{
    fs::File,
    io::{BufRead, BufReader, Read},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Rpm,
    Celsius,
    Percent,
}
impl Unit {
    pub fn parse(name: &str) -> Option<Self> {
        if name.ends_with("_RPM") || name.ends_with(" RPM") {
            Some(Self::Rpm)
        } else if name.ends_with("_C") || name.ends_with(" C") {
            Some(Self::Celsius)
        } else if name.ends_with("_pct") {
            Some(Self::Percent)
        } else {
            None
        }
    }
    pub fn format(self, v: f32) -> String {
        if !v.is_finite() {
            return "—".into();
        }
        match self {
            Self::Rpm => format!("{v:.0} RPM"),
            Self::Celsius => format!("{v:.1}°C"),
            Self::Percent => format!("{v:.0}%"),
        }
    }
}
pub fn label(name: &str) -> String {
    let base = ["_RPM", " RPM", "_C", " C", "_pct"]
        .iter()
        .find_map(|s| name.strip_suffix(s))
        .unwrap_or(name);
    let mut name = base
        .replace("NVIDIA GeForce ", "")
        .replace("AMD Radeon(TM) Graphics", "Radeon")
        .replace("memory_junction", "memory junction")
        .replace("hotspot", "hot spot");
    if name.starts_with("GPU") || !name.contains("FAN") && !name.contains("OPT") {
        name = name.replace('_', " ");
    }
    name
}
#[derive(Clone, Copy)]
pub struct Bin {
    pub lo: f32,
    pub hi: f32,
    pub last: f32,
}
impl Bin {
    const EMPTY: Self = Self {
        lo: f32::NAN,
        hi: f32::NAN,
        last: f32::NAN,
    };
    fn merge(&mut self, other: Self) {
        self.lo = self.lo.min(other.lo);
        self.hi = self.hi.max(other.hi);
        if other.last.is_finite() {
            self.last = other.last
        }
    }
}
pub struct Signal {
    pub name: String,
    pub unit: Unit,
    pub bins: Vec<Bin>,
    pub min: f32,
    pub max: f32,
    pub count: u32,
    pub bursts: u32,
    pub sum: f64,
    last_high: Option<u64>,
}
impl Signal {
    fn new(name: String, unit: Unit) -> Self {
        Self {
            name,
            unit,
            bins: vec![],
            min: f32::NAN,
            max: f32::NAN,
            count: 0,
            bursts: 0,
            sum: 0.,
            last_high: None,
        }
    }
    pub fn mean(&self) -> f32 {
        (self.sum / self.count as f64) as f32
    }
    fn update(&mut self, i: usize, ms: u64, value: f32) {
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.sum += value as f64;
        self.count += 1;
        if self.unit == Unit::Rpm && value >= 1800. {
            if self.last_high.is_none_or(|t| ms - t > 2000) {
                self.bursts += 1;
            }
            self.last_high = Some(ms);
        }
        self.bins.resize(i + 1, Bin::EMPTY);
        self.bins[i].merge(Bin {
            lo: value,
            hi: value,
            last: value,
        });
    }
    fn shrink(&mut self) {
        let size = self.bins.len().div_ceil(2);
        for i in 0..size {
            let mut item = self.bins[2 * i];
            if let Some(other) = self.bins.get(2 * i + 1) {
                item.merge(*other)
            }
            self.bins[i] = item;
        }
        self.bins.truncate(size);
    }
}
pub struct Log {
    pub title: String,
    pub step: u64,
    pub duration: u64,
    pub samples: u32,
    pub signals: Vec<Signal>,
    pub marks: Vec<u64>,
    pub hint: String,
}
fn number(s: &str) -> Result<f64> {
    s.parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() < 1e15)
        .ok_or("Invalid CSV value".into())
}
fn line(reader: &mut impl BufRead, buf: &mut String) -> Result<bool> {
    buf.clear();
    let n = reader
        .take(65537)
        .read_line(buf)
        .map_err(|e| e.to_string())?;
    if n > 65536 {
        return Err("CSV row exceeds 64 KiB".into());
    }
    Ok(n > 0)
}
impl Log {
    pub fn open(path: &Path) -> Result<Self> {
        let meta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if !meta.is_file() || meta.len() > 512 * 1024 * 1024 {
            return Err("Choose a local RFlow CSV under 512 MiB".into());
        }
        let f = File::open(path).map_err(|e| e.to_string())?;
        let title = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        Self::read(title, &mut BufReader::new(f))
    }
    fn read(title: String, reader: &mut impl BufRead) -> Result<Self> {
        let mut buf = String::new();
        line(reader, &mut buf)?;
        let names = crate::identify::header(buf.trim_end())?;
        let mut result = Self {
            title,
            step: 250,
            duration: 0,
            samples: 0,
            signals: vec![],
            marks: vec![],
            hint: String::new(),
        };
        let mut map = Vec::new();
        let mut detector = crate::identify::Detector::new(&names);
        for name in &names {
            if let Some(unit) = Unit::parse(name) {
                map.push(Some(result.signals.len()));
                result.signals.push(Signal::new(name.clone(), unit));
            } else {
                map.push(None)
            }
        }
        if result.signals.is_empty() {
            return Err("No temperature, fan or load columns".into());
        }
        let cap = (131072 / result.signals.len()).min(4096);
        let mut values = Vec::with_capacity(names.len());
        while line(reader, &mut buf)? {
            let row = buf.trim_end();
            if row.is_empty() {
                continue;
            }
            values.clear();
            for s in row.split(',') {
                if values.len() == names.len() {
                    return Err("Too many CSV fields".into());
                }
                values.push(if s.is_empty() { None } else { Some(number(s)?) });
            }
            if values.len() != names.len() {
                return Err("Incomplete CSV row".into());
            }
            let time = values[1].ok_or("Missing elapsed time")?;
            if !(0.0..=604800000.).contains(&time)
                || time.fract() != 0.
                || (result.samples > 0 && time <= result.duration as f64)
            {
                return Err("Invalid elapsed timestamps".into());
            }
            let ms = time as u64;
            detector.observe(&values);
            result.duration = ms;
            result.samples += 1;
            while ms / result.step >= cap as u64 {
                for signal in &mut result.signals {
                    signal.shrink()
                }
                result.step *= 2;
            }
            let bin = (ms / result.step) as usize;
            for (i, &item) in values.iter().enumerate() {
                let Some(v) = item else { continue };
                if let Some(idx) = map[i] {
                    if !(-1000.0..=1000000.0).contains(&v) {
                        return Err("Invalid sensor range".into());
                    }
                    result.signals[idx].update(bin, ms, v as f32);
                } else if names[i] == "burst_marker" && v > 0. && result.marks.len() < 4096 {
                    result.marks.push(ms);
                }
            }
        }
        result.signals.retain(|s| s.count > 0);
        if result.signals.is_empty() {
            return Err("No samples with sensor readings".into());
        }
        result.hint = detector.message();
        Ok(result)
    }
    pub fn default_signal(&self, second: bool) -> usize {
        let expected = if second {
            "CPU_package_C"
        } else {
            "CPU_FAN_RPM"
        };
        let unit = if second { Unit::Celsius } else { Unit::Rpm };
        self.signals
            .iter()
            .position(|s| s.name == expected)
            .or_else(|| {
                self.signals
                    .iter()
                    .position(|s| s.unit == unit && s.max > 0.)
            })
            .unwrap_or(usize::from(second && self.signals.len() > 1))
    }
    pub fn matching(&self, s: &Signal) -> Option<usize> {
        let mut matches = self
            .signals
            .iter()
            .enumerate()
            .filter(|(_, other)| other.name == s.name);
        let i = matches.next()?.0;
        matches.next().is_none().then_some(i)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_peak_and_gaps() {
        let mut csv = String::from(
            "unix_ms,elapsed_ms,scan_ms,\"CPU_FAN_RPM\",\"CPU_package_C\",burst_marker\n",
        );
        for i in 0..9000 {
            let rpm = if i == 2 || i == 10 || i == 200 {
                2100
            } else {
                600
            };
            let t = if i < 8 { "" } else { "70" };
            csv.push_str(&format!(
                "1,{},1,{rpm},{t},{}\n",
                i * 250,
                usize::from(i == 30)
            ));
        }
        let log = Log::read(String::new(), &mut csv.as_bytes()).unwrap();
        assert_eq!(log.step, 1000);
        assert_eq!(log.signals[0].bursts, 2);
        assert_eq!(log.signals[0].bins[0].hi, 2100.);
        assert_eq!(log.signals[0].bins[0].lo, 600.);
        assert!(log.signals[1].bins[1].last.is_nan());
        assert_eq!(log.marks, vec![7500]);
    }
    #[test]
    fn reject_invalid_inputs() {
        for data in [
            "",
            "1,0,1,NaN\n",
            "1,0,1,30\n2,0,1,40\n",
            "1,1,1\n",
            "1,9999999999,1,70\n",
        ] {
            let text = format!("unix_ms,elapsed_ms,scan_ms,temp_C\n{data}");
            assert!(Log::read("test".into(), &mut text.as_bytes()).is_err())
        }
    }
}
