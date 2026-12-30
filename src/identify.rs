//! Passive classification only. Tachometers have no device ID. No finding grants
//! write access, binds a channel, or emits a trial PWM command.

use crate::{
    link::{Fan, Link},
    worker::{FAST_WARNING, Pattern},
};

// A bare "fan3" or a PWM number has no information about its role.
pub fn named_fan(s: &str) -> bool {
    let name = s.trim().to_ascii_uppercase().replace([' ', '_', '-'], "");
    [
        "CPUFAN",
        "SYSFAN",
        "SYSTEMFAN",
        "CASEFAN",
        "CHAFAN",
        "CHASSISFAN",
    ]
    .iter()
    .any(|role| {
        name.strip_prefix(role)
            .is_some_and(|tail| tail.len() <= 2 && tail.bytes().all(|b| b.is_ascii_digit()))
    })
}

// Both native backends use a different display name for a controller row
// and a live sensor. Keep the full label and collapse equivalent spellings.
pub fn role(name: &str) -> Option<crate::worker::calibration::Role> {
    let label = header(name);
    if !named_fan(label) {
        return None;
    }
    Some(if label.to_ascii_uppercase().starts_with("CPU") {
        crate::worker::calibration::Role::Cpu
    } else {
        crate::worker::calibration::Role::Case
    })
}
fn header(name: &str) -> &str {
    let name = name
        .strip_suffix("_RPM")
        .or_else(|| name.strip_suffix(" RPM"))
        .unwrap_or(name);
    let name = name.rsplit(" / ").next().unwrap_or(name);
    let name = if name.starts_with("hwmon") {
        name.splitn(3, ' ').nth(2).unwrap_or(name)
    } else {
        name
    };
    if let Some((id, label)) = name.split_once(' ')
        && id
            .strip_prefix("fan")
            .is_some_and(|s| s.parse::<usize>().is_ok())
        && !label.is_empty()
    {
        return label;
    }
    name
}
pub(crate) fn same(a: &str, b: &str) -> bool {
    fn clean(c: &u8) -> bool {
        !matches!(*c, b' ' | b'_' | b'-')
    }
    header(a)
        .bytes()
        .filter(clean)
        .map(|c| c.to_ascii_uppercase())
        .eq(header(b)
            .bytes()
            .filter(clean)
            .map(|c| c.to_ascii_uppercase()))
}

// The only supported saved pairing uses the primary IT8696E controller.
// No editable profile or curve slot contributes to this evidence.
#[derive(Default, Clone, Copy)]
pub struct SavedHeaders {
    #[cfg(windows)]
    pub(crate) selected: [bool; 4],
}
impl SavedHeaders {
    pub fn matches(self, name: &str) -> bool {
        #[cfg(windows)]
        {
            let name = name.strip_prefix("IT8696E / ").unwrap_or(name);
            ["CPU_FAN", "SYS_FAN1", "SYS_FAN2", "SYS_FAN3"]
                .iter()
                .zip(self.selected)
                .any(|(&label, enabled)| enabled && name == label)
        }
        #[cfg(not(windows))]
        {
            let _ = name;
            false
        }
    }
}
#[derive(Default)]
pub struct Risks {
    // Lives for the entire app session, including rescans and reconnects.
    names: Vec<String>,
    // A speed plateau prevents takeover but is not a pump identification.
    // Keep it across rescans until we see a complete, healthy idle window.
    waiting: Vec<String>,
    pub saved: SavedHeaders,
    pub usb: Option<String>,
}
impl Risks {
    pub fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|n| same(n, name))
    }
    pub fn waiting(&self, name: &str) -> bool {
        self.waiting.iter().any(|n| same(n, name))
    }
    fn speed(&mut self, name: &str, pattern: &Pattern, separate: bool) -> bool {
        let paired = separate && self.saved.matches(name);
        if pattern.blocked(paired) {
            if !self.waiting(name) {
                self.waiting.push(header(name).to_owned());
            }
            true
        } else if pattern.settled() || paired && pattern.pair_window() {
            self.waiting.retain(|n| !same(n, name));
            false
        } else {
            self.waiting(name)
        }
    }
    pub(crate) fn remember(&mut self, name: &str) {
        if !self.contains(name) {
            self.names.push(header(name).to_owned());
        }
    }
    pub fn protect(&mut self, fan: &mut Fan) {
        if fan.gpu {
            return;
        }
        if matches!(
            fan.reason.as_str(),
            crate::usb::AMBIGUOUS | crate::usb::UNKNOWN
        ) && self.usb.is_none()
        {
            self.usb = Some(fan.reason.clone());
        }
        if fan.reason == FAST_WARNING || fan.rpm >= crate::worker::FAST_TACH {
            self.remember(&fan.name);
        }
        if fan.writable() {
            if self.contains(&fan.name) {
                fan.reason = FAST_WARNING.into();
            } else if let Some(message) = &self.usb {
                fan.reason = if message == crate::usb::UNKNOWN {
                    crate::usb::UNKNOWN
                } else {
                    crate::usb::AMBIGUOUS
                }
                .into();
            }
        }
    }
    pub fn check(&mut self, link: &mut Link) -> Result<(), String> {
        #[cfg(windows)]
        let separate = link.protected_pump;
        #[cfg(not(windows))]
        let separate = false;
        for target in &mut link.targets {
            self.protect(&mut target.fan);
            if target.sample.applied == 0 && !target.fan.gpu && target.fan.writable() {
                target.speed_hold = self.speed(&target.fan.name, &target.pattern, separate);
            }
        }
        if (link.armed || link.automatic || link.guided)
            && let Some(reason) = link.reason()
        {
            return Err(reason.to_owned());
        }
        Ok(())
    }
}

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
    fan: bool,
    pump: bool,
    rpm: Range,
    pattern: Pattern,
    matched: u8,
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
                fan: named_fan(header(name)),
                pump: key.contains("PUMP") || key.contains("AIO"),
                rpm: Range::default(),
                pattern: Pattern::default(),
                matched: 0,
            });
        }
        Self {
            channels,
            samples: 0,
        }
    }
    pub fn observe(
        &mut self,
        values: &[Option<f64>],
        risks: &mut Risks,
        link: Option<&Link>,
        usb_speed: Option<u32>,
    ) {
        self.samples += 1;
        // Linux exports dedicated USB pump readings through hwmon, Windows
        // can also supply a passive HID reading. A match can only add a veto.
        let reference = usb_speed.or_else(|| {
            let mut pumps = self.channels.iter().filter(|ch| ch.pump).filter_map(|ch| {
                let v = values.get(ch.index).copied().flatten()?;
                (150.0..=30000.0).contains(&v).then_some(v.round() as u32)
            });
            let one = pumps.next()?;
            pumps.next().is_none().then_some(one)
        });
        let mut opt = self.channels.iter().filter(|ch| ch.name == "CPU_OPT");
        let separate = opt
            .next()
            .and_then(|ch| values.get(ch.index).copied().flatten())
            .is_some_and(|rpm| (2350.0..=3400.0).contains(&rpm))
            && opt.next().is_none();
        for ch in &mut self.channels {
            let value = values.get(ch.index).copied().flatten();
            let speed = value.unwrap_or_default().round() as u32;
            let driven = link.is_some_and(|l| {
                l.armed
                    && l.targets
                        .iter()
                        .any(|t| !t.fan.gpu && same(&ch.name, &t.fan.name))
            });
            ch.rpm.observe(if driven { None } else { value });
            ch.matched = if !driven
                && !ch.pump
                && speed >= 150
                && reference.is_some_and(|p| speed.abs_diff(p) <= p / 20)
            {
                ch.matched.saturating_add(1)
            } else {
                0
            };
            ch.pattern.observe(if driven { 0 } else { speed });
            if ch.matched >= 6
                || speed >= crate::worker::FAST_TACH
                || speed > 0 && (ch.pump || same(&ch.name, "CPU_OPT"))
            {
                risks.remember(&ch.name);
            } else if !driven && ch.fan {
                risks.speed(&ch.name, &ch.pattern, separate);
            }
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
            "No motherboard fan speeds detected.".into()
        } else {
            "No distinct pump signature yet. Keep unknown headers read-only.".into()
        };
        (message, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn high_plateaus_are_rechecked_without_losing_hard_evidence() {
        let names =
            ["CPU_FAN_RPM", "SYS_FAN2_RPM", "SYS_FAN3_RPM", "CPU_OPT_RPM"].map(String::from);
        let mut d = Detector::new(&names);
        let mut r = Risks::default();
        for _ in 0..15 {
            d.observe(
                &[Some(2090.), Some(1709.), Some(1709.), Some(3111.)],
                &mut r,
                None,
                None,
            );
        }
        for f in &names[..3] {
            assert!(r.waiting(f) && !r.contains(f));
        }
        assert!(r.contains("CPU_OPT"));
        let mut d = Detector::new(&names);
        for i in 0..10 {
            d.observe(
                &[Some(750.), Some(435.), Some(436.), Some(790.)],
                &mut r,
                None,
                None,
            );
            assert_eq!(r.waiting("IT8696E / CPU_FAN"), i < 9);
            assert!(r.contains("CPU_OPT"));
        }
        assert!(!r.waiting("SYS_FAN2") && !r.waiting("SYS_FAN3"));
    }
    #[test]
    #[cfg(windows)]
    fn saved_header_needs_a_separate_pump_and_never_escapes_a_stronger_veto() {
        let names = [
            "CPU_FAN_RPM",
            "SYS_FAN2_RPM",
            "SYS_FAN3_RPM",
            "CPU_OPT_RPM",
            "SYS_FAN1_RPM",
        ]
        .map(String::from);
        let mut d = Detector::new(&names);
        let mut r = Risks::default();
        r.saved.selected = [true, false, true, true];
        for _ in 0..20 {
            d.observe(
                &[
                    Some(2090.),
                    Some(1709.),
                    Some(1709.),
                    Some(3111.),
                    Some(1709.),
                ],
                &mut r,
                None,
                None,
            );
        }
        for f in &names[..3] {
            assert!(!r.waiting(f) && !r.contains(f));
        }
        assert!(r.contains("CPU_OPT") && r.waiting("SYS_FAN1"));
        assert!(!r.saved.matches("Nuvoton D802 / CPU_FAN"));
        assert!(!r.saved.matches("IT8696E / CPU_OPT"));
        d.observe(
            &[Some(2090.), Some(1709.), Some(1709.), None, None],
            &mut r,
            None,
            None,
        );
        assert!(r.waiting("CPU_FAN") && r.waiting("SYS_FAN2"));
        for _ in 0..10 {
            d.observe(
                &[Some(2090.), Some(1709.), Some(2440.), Some(3111.), None],
                &mut r,
                None,
                Some(1700),
            );
        }
        assert!(r.contains("SYS_FAN2") && r.contains("SYS_FAN3"));
        assert!(!r.waiting("CPU_FAN"));
        for name in ["SYS_FAN2", "SYS_FAN3"] {
            let mut fan = Fan::from_row(&["F", "0", name, "650", "-"], 0).unwrap();
            r.protect(&mut fan);
            assert!(!fan.writable());
        }
    }
    #[test]
    fn slow_pump_matches_a_tach_only_over_repeated_samples() {
        for hid in [true, false] {
            let names = [
                "hwmon1 it87 fan1 CPU FAN RPM",
                "hwmon4 kraken2 fan2 Pump RPM",
                "GPU0 fan_RPM",
                "SYS_FAN2_RPM",
            ]
            .map(String::from);
            let mut detector = Detector::new(&names);
            let mut risks = Risks::default();
            for i in 0..6 {
                assert!(!risks.contains("CPU_FAN"));
                let speed = 900. + i as f64 * 15.;
                detector.observe(
                    &[
                        Some(speed + 18.),
                        (!hid).then_some(speed),
                        Some(3000.),
                        Some(455.),
                    ],
                    &mut risks,
                    None,
                    hid.then_some(speed as u32),
                );
            }
            assert!(risks.contains("IT8696E / CPU_FAN"));
            assert!(risks.contains("it87 / hwmon1 / fan1 CPU-FAN"));
            assert!(!risks.contains("GPU0 fan"));
            assert!(!risks.contains("SYS_FAN2"));
        }
    }
    #[test]
    fn multiple_suspects_stay_read_only_between_scans() {
        let mut detector =
            Detector::new(&["CPU_FAN_RPM", "SYS_FAN1_RPM", "CPU_OPT_RPM"].map(String::from));
        let mut risks = Risks::default();
        for _ in 0..10 {
            detector.observe(
                &[Some(2800.), Some(1370.), Some(900.)],
                &mut risks,
                None,
                None,
            );
        }
        assert!(risks.waiting("SYS_FAN1") && !risks.contains("SYS_FAN1"));
        for name in ["IT8696E / CPU_FAN", "CPU_OPT"] {
            let mut fan = Fan::from_row(&["F", "0", name, "650", "-"], 0).unwrap();
            risks.protect(&mut fan);
            assert!(!fan.writable());
        }
    }
    fn detect(names: &[&str], mut values: impl FnMut(usize) -> Vec<Option<f64>>) -> Detector {
        let mut d = Detector::new(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        for i in 0..160 {
            d.observe(&values(i), &mut Risks::default(), None, None);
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
}
