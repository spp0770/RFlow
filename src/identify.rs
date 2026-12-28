//! Passive classification only. Tachometers have no device ID. No finding grants
//! write access, binds a channel, or emits a trial PWM command.
use crate::worker::Result;
use std::{io::BufRead, path::Path};

#[derive(Default)]
struct Range {
    min: u32,
    max: u32,
    valid: u32,
    low: u32,
    high: u32,
    fast: u32,
    peaks: u32,
    run: u32,
    below: u32,
    primed: bool,
}
impl Range {
    fn observe(&mut self, value: Option<f64>) {
        let Some(v) = value.filter(|v| (100.0..=30000.0).contains(v)) else {
            self.run = 0;
            self.below = 0;
            self.primed = false;
            return;
        };
        let v = v.round() as u32;
        self.min = if self.valid == 0 { v } else { self.min.min(v) };
        self.max = self.max.max(v);
        self.valid += 1;
        self.low += u32::from(v <= 1000);
        self.high += u32::from(v >= crate::worker::FAST_TACH);
        self.fast += u32::from(v >= 2900);
        if v < 1300 {
            self.below += 1;
            self.primed |= self.below >= 8;
        } else {
            self.below = 0;
        }
        if v >= 1800 {
            self.run += 1;
            if self.run >= 3 && self.primed {
                self.peaks += 1;
                self.primed = false;
            }
        } else {
            self.run = 0;
        }
    }
    fn wide(&self, n: u32) -> bool {
        self.valid == n
            && self.min >= 300
            && self.low >= 20
            && (1850..=2310).contains(&self.max)
            && self.peaks >= 2
    }
    fn fast(&self, n: u32) -> bool {
        self.valid == n
            && self.high == n
            && self.fast >= 12
            && self.max <= 4000
            && self.max - self.min <= self.max / 3
    }
}
struct Header {
    index: usize,
    name: String,
    cpu: bool,
    pump: bool,
    rpm: Range,
}
#[derive(Default)]
pub struct Detector {
    channels: Vec<Header>,
    samples: u32,
}
impl Detector {
    pub fn new(names: &[String]) -> Self {
        let mut channels = vec![];
        for (index, column) in names.iter().enumerate() {
            let Some(name) = column
                .strip_suffix("_RPM")
                .or_else(|| column.strip_suffix(" RPM"))
            else {
                continue;
            };
            let key = name.to_ascii_uppercase().replace([' ', '-'], "_");
            if key.starts_with("GPU")
                || ["NVIDIA", "AMDGPU", "RADEON", "NOUVEAU", "INTEL_GPU"]
                    .iter()
                    .any(|s| key.contains(s))
            {
                continue;
            }
            channels.push(Header {
                index,
                name: name.into(),
                cpu: key.ends_with("CPU_FAN")
                    || key.ends_with("CPU_FAN1")
                    || key.ends_with("CPU_OPT"),
                pump: key.contains("PUMP") || key.contains("AIO"),
                rpm: Range::default(),
            });
        }
        Self {
            channels,
            samples: 0,
        }
    }
    pub fn observe(&mut self, values: &[Option<f64>]) {
        self.samples += 1;
        for ch in &mut self.channels {
            ch.rpm.observe(values.get(ch.index).copied().flatten());
        }
    }
    // Require two independent signals and a unique candidate. The speed bands
    // describe a 2100 RPM class radiator and a faster pump, not all coolers.
    fn pair(&self) -> Option<(&Header, &Header)> {
        let n = self.samples;
        if n < 120 {
            return None;
        }
        let mut fast = self
            .channels
            .iter()
            .filter(|h| h.rpm.high >= 8 || h.pump && h.rpm.valid > 0);
        let pump = fast.next()?;
        if fast.next().is_some() || !(pump.pump || pump.cpu) || !pump.rpm.fast(n) {
            return None;
        }
        let mut wide = self
            .channels
            .iter()
            .filter(|h| h.cpu && !h.pump && h.rpm.wide(n));
        let fan = wide.next()?;
        if wide.next().is_some() || fan.name == pump.name || fan.rpm.max + 150 >= pump.rpm.min {
            return None;
        }
        Some((pump, fan))
    }
    pub fn message(&self) -> String {
        self.guidance().0
    }
    pub fn guidance(&self) -> (String, Option<&str>) {
        if let Some((pump, fan)) = self.pair() {
            return (
                format!(
                    "Likely pump on {}   ·   Fan pattern on {}   ·   Estimated from RPM",
                    pump.name, fan.name
                ),
                Some(&pump.name),
            );
        }
        let message = if self
            .channels
            .iter()
            .any(|h| h.rpm.high >= 8 || h.pump && h.rpm.valid > 0)
        {
            "Possible pump or high-speed fan. Wiring unresolved. Keep unknown headers read-only."
                .into()
        } else if self.channels.is_empty() {
            "No motherboard RPM channels in this recording.".into()
        } else {
            "No distinct pump signature yet. Keep unknown headers read-only.".into()
        };
        (message, None)
    }
}

pub(crate) fn header(line: &str) -> Result<Vec<String>> {
    let mut fields = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut field)),
            c if c.is_control() => return Err("Invalid column name".into()),
            _ => field.push(c),
        }
    }
    fields.push(field);
    if quoted || !line.starts_with("unix_ms,elapsed_ms,scan_ms,") || fields.len() > 1024 {
        return Err("Expected an RFlow CSV".into());
    }
    Ok(fields)
}

pub fn report(path: &Path) -> Result<String> {
    let io_err = |e: std::io::Error| e.to_string();
    let file = std::fs::File::open(path).map_err(io_err)?;
    let meta = file.metadata().map_err(io_err)?;
    if !meta.is_file() || meta.len() > 128 * 1024 * 1024 {
        return Err("Choose an RFlow log below 128 MiB".into());
    }
    let mut lines = std::io::BufReader::new(file).lines();
    let names = header(&lines.next().ok_or("Missing CSV header")?.map_err(io_err)?)?;
    let mut detector = Detector::new(&names);
    let mut values = Vec::with_capacity(names.len());
    let mut previous = None;
    for line in lines {
        let line = line.map_err(io_err)?;
        values.clear();
        for field in line.split(',') {
            values.push(if field.is_empty() {
                None
            } else {
                Some(
                    field
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .ok_or("Invalid number")?,
                )
            });
            if values.len() > names.len() {
                return Err("Unexpected field".into());
            }
        }
        if values.len() != names.len() {
            return Err("Incomplete CSV row".into());
        }
        let time = values[1].ok_or("Missing timestamp")?;
        if previous.is_some_and(|p| !(150.0..=850.0).contains(&(time - p))) {
            return Err("Expected a continuous 4 Hz RFlow log".into());
        }
        previous = Some(time);
        detector.observe(&values);
    }
    let mut out = format!("{} samples\n{}\n", detector.samples, detector.message());
    for h in &detector.channels {
        let r = &h.rpm;
        out.push_str(&format!(
            "{}  {}-{} RPM  {} spinning samples  {} rises\n",
            h.name, r.min, r.max, r.valid, r.peaks
        ));
    }
    out.push_str("Estimates only. A splitter can hide devices. No hardware commands issued.\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn detect(names: &[&str], mut values: impl FnMut(usize) -> Vec<Option<f64>>) -> Detector {
        let mut d = Detector::new(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for i in 0..160 {
            d.observe(&values(i));
        }
        d
    }
    fn fan(i: usize) -> Option<f64> {
        Some(if i % 60 < 45 { 800. } else { 2050. })
    }
    #[test]
    fn roles_can_reverse_and_gpu_is_ignored() {
        let d = detect(&["CPU_FAN_RPM", "CPU_OPT_RPM", "GPU2 fast_RPM"], |i| {
            vec![Some(3050.), fan(i), Some(3300.)]
        });
        assert_eq!(d.pair().unwrap().0.name, "CPU_FAN");
        assert_eq!(d.guidance().1, Some("CPU_FAN"));
        let d = detect(
            &[
                "hwmon1 it87 fan1 CPU FAN RPM",
                "hwmon1 it87 fan2 AIO_PUMP RPM",
            ],
            |i| vec![fan(i), Some(3100.)],
        );
        assert_eq!(d.pair().unwrap().1.index, 0);
    }
    #[test]
    fn reject_overlap_dropouts_flat_single_and_competing_signals() {
        for n in 0..5 {
            let d = detect(&["CPU_FAN_RPM", "CPU_OPT_RPM", "SYS_FAN3_RPM"], |i| {
                vec![
                    if n == 0 { Some(800.) } else { fan(i) },
                    if n == 1 && i == 60 {
                        None
                    } else if n == 2 {
                        Some(2100.)
                    } else if n == 3 {
                        Some(0.)
                    } else {
                        Some(3000.)
                    },
                    if n == 4 { Some(3100.) } else { Some(0.) },
                ]
            });
            assert!(d.pair().is_none());
            assert_eq!(d.guidance().1, None);
        }
    }
    #[test]
    fn csv_quoted_fields_stay_aligned() {
        let cols = header("unix_ms,elapsed_ms,scan_ms,\"X, Y\",\"CPU_OPT_RPM\"").unwrap();
        assert_eq!(cols[4], "CPU_OPT_RPM");
        assert!(header("unix_ms,elapsed_ms,scan_ms,\"x").is_err());
    }
}
