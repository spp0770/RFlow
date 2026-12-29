//! Native USB identity is evidence of liquid cooling, never a wiring map.
//! Only known pump/cooler IDs. Generic fan hubs, LCDs and RGB controllers
//! must not be classified by vendor alone.
use std::time::{Duration, Instant};
#[cfg(any(test, target_os = "linux"))]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as native;
#[cfg(windows)]
use windows as native;

pub const AMBIGUOUS: &str = "USB cooler detected. Motherboard fan connections are uncertain.";
pub const UNKNOWN: &str = "USB check unavailable. Motherboard fans are read-only.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Cooler {
    name: &'static str,
    vid: u16,
    pid: u16,
}
fn cooler(vid: u16, pid: u16) -> Option<Cooler> {
    // IDs from the Linux nzxt-kraken2/3 and aquacomputer_d5next
    // drivers, plus the liquidctl device tables (see README).
    let name = match (vid, pid) {
        (0x1e71, 0x170e) => "NZXT Kraken X42–X72",
        (0x1e71, 0x1715) => "NZXT Kraken M22",
        (0x1e71, 0x2007 | 0x2014) => "NZXT Kraken X53–X73",
        (0x1e71, 0x3008) => "NZXT Kraken Z",
        (0x1e71, 0x300e) => "NZXT Kraken 2023",
        (0x1e71, 0x300c | 0x3012) => "NZXT Kraken Elite",
        (0x1b1c, 0x0c04) => "Corsair H110i GT",
        (0x1b1c, 0x0c12 | 0x0c13 | 0x0c15) => "Corsair Hydro Pro",
        (0x1b1c, 0x0c17..=0x0c19) => "Corsair Hydro Platinum",
        (0x1b1c, 0x0c20..=0x0c22 | 0x0c29) => "Corsair Hydro Pro XT",
        (0x1b1c, 0x0c35..=0x0c37 | 0x0c40 | 0x0c41) => "Corsair Elite RGB",
        (0x0c70, 0xf00e) => "Aqua Computer D5 NEXT",
        _ => return None,
    };
    Some(Cooler { name, vid, pid })
}

// Device trees can change while enumerating USB interfaces. Re-read
// only an incomplete inventory. A real match immediately locks the board.
fn inventory(mut probe: impl FnMut() -> Result<Vec<Cooler>, ()>) -> Result<Vec<Cooler>, ()> {
    probe().or_else(|_| {
        std::thread::sleep(Duration::from_millis(25));
        probe()
    })
}

pub fn screen() -> crate::worker::Screen {
    crate::worker::Screen::new(
        || match inventory(native::detect) {
            Ok(v) if v.is_empty() => None,
            Ok(_) => Some(AMBIGUOUS),
            Err(_) => Some(UNKNOWN),
        },
        Duration::from_millis(3500),
    )
}

// Decode only unsolicited status reports from these specific Kraken devices.
// X2 fan RPM is a separate field. X3 uses the opposite byte order.
#[cfg(any(windows, test))]
fn rpm(c: Cooler, data: &[u8]) -> Option<u32> {
    let speed = match (c.vid, c.pid, data.first()?) {
        (0x1e71, 0x170e, 0x04) if data.len() >= 7 => u16::from_be_bytes([data[5], data[6]]),
        (0x1e71, 0x2007 | 0x2014, 0x75) if data.len() >= 20 => {
            u16::from_le_bytes([data[17], data[18]])
        }
        _ => return None,
    };
    (speed <= 30000).then_some(speed.into())
}

pub struct Monitor {
    pub speed: Option<u32>,
    devices: Result<Vec<Cooler>, ()>,
    checked: Instant,
    #[cfg(windows)]
    input: Option<windows::Input>,
}
impl Monitor {
    pub fn new() -> Self {
        let devices = inventory(native::detect);
        #[cfg(windows)]
        let input = match devices.as_deref() {
            Ok([one]) => windows::Input::open(*one),
            _ => None,
        };
        Self {
            devices,
            speed: None,
            checked: Instant::now(),
            #[cfg(windows)]
            input,
        }
    }
    pub fn status(&mut self) -> Option<String> {
        if self.checked.elapsed() >= Duration::from_secs(10) {
            *self = Self::new();
        }
        match self.devices.as_deref() {
            Ok([]) => None,
            Err(_) => Some(UNKNOWN.into()),
            Ok([one]) => {
                #[cfg(windows)]
                let speed = self.input.as_mut().and_then(|i| i.read(*one));
                #[cfg(target_os = "linux")]
                let speed: Option<u32> = None; // Linux publishes pump RPM through the existing hwmon reader.
                self.speed = speed;
                let extra = speed.map_or_else(String::new, |v| format!(" · Pump {v} RPM"));
                Some(format!(
                    "{} on USB{extra} · Motherboard fans are read-only.",
                    one.name
                ))
            }
            Ok(many) => Some(format!(
                "{} USB coolers detected · Motherboard fans are read-only.",
                many.len()
            )),
        }
    }
}
pub fn list() {
    let mut m = Monitor::new();
    if let Ok(devices) = &m.devices {
        for c in devices {
            println!("USB {:04x}:{:04x}  {}", c.vid, c.pid, c.name);
        }
    }
    println!(
        "{}",
        m.status()
            .as_deref()
            .unwrap_or("No recognized USB cooler. A pump may still be connected.")
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_scans_retry_once_and_a_real_match_always_wins() {
        let pump = cooler(0x1e71, 0x170e).unwrap();
        let mut probes = [Err(()), Ok(vec![pump])].into_iter();
        assert_eq!(inventory(|| probes.next().unwrap()), Ok(vec![pump]));
        let mut probes = [Ok(vec![pump])].into_iter();
        assert_eq!(inventory(|| probes.next().unwrap()), Ok(vec![pump]));
        let mut probes = [Err(()), Err(())].into_iter();
        assert_eq!(inventory(|| probes.next().unwrap()), Err(()));
    }
    #[test]
    fn exact_models_only() {
        for id in [
            (0x1b1c, 0x0c10),
            (0x1b1c, 0x0c14),
            (0x1e71, 0x1714),
            (0x0c70, 0xf011),
            (0x1234, 0x170e),
        ] {
            assert!(cooler(id.0, id.1).is_none());
        }
        assert!(cooler(0x1b1c, 0x0c22).is_some());
        assert!(cooler(0x0c70, 0xf00e).is_some());
    }
    #[test]
    fn reject_other_models_short_wrong_or_invalid_reports() {
        let x2 = cooler(0x1e71, 0x170e).unwrap();
        let x3 = cooler(0x1e71, 0x2014).unwrap();
        let mut data = [4, 30, 1, 3, 132, 11, 184];
        assert_eq!(rpm(x2, &data), Some(3000));
        assert_eq!(rpm(x2, &data[..6]), None);
        data[5] = 255;
        assert_eq!(rpm(x2, &data), None);
        let mut data = [0u8; 20];
        data[0] = 0x75;
        data[17..19].copy_from_slice(&2730u16.to_le_bytes());
        assert_eq!(rpm(x3, &data), Some(2730));
        assert_eq!(rpm(x2, &data), None);
        assert_eq!(rpm(cooler(0x1b1c, 0x0c22).unwrap(), &data), None);
    }
}
