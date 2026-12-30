//! A setup suggestion uses the same worker for discovery, preview and control.
//! Until the final confirmation only OPEN and READ are sent.
use super::{Answer, Control};
use crate::{
    link::{self, Fan, Link, Scan},
    worker::{FAST_TACH, MAX_FANS, Result},
};
use std::path::PathBuf;

#[derive(Default)]
pub enum Review {
    #[default]
    Idle,
    Scanning(Scan),
    Preview(Link),
    Unavailable(String),
}

fn label(name: &str) -> String {
    let name = name.rsplit(" / ").next().unwrap_or(name);
    // Linux hwmon prefixes the optional label with its fan number.
    let name = match name.split_once(' ') {
        Some((prefix, rest))
            if prefix
                .strip_prefix("fan")
                .is_some_and(|s| s.parse::<usize>().is_ok()) =>
        {
            rest
        }
        _ => name,
    };
    name.trim().replace([' ', '-'], "_").to_ascii_uppercase()
}
fn separate_pump(fans: &[Fan]) -> bool {
    fans.iter()
        .filter(|f| {
            !f.gpu
                && !f.writable()
                && matches!(
                    label(&f.name).as_str(),
                    "CPU_OPT" | "AIO_PUMP" | "W_PUMP" | "PUMP"
                )
                && (2350..=3400).contains(&f.rpm)
        })
        .count()
        == 1
}

fn suggest(fans: &[Fan], control: Control, cooling: Answer) -> Result<Vec<(usize, usize)>> {
    let mut picks = vec![];
    if control.cpu() {
        let mut cpu = fans
            .iter()
            .enumerate()
            .filter(|(_, f)| !f.gpu && label(&f.name) == "CPU_FAN");
        let Some((i, fan)) = cpu.next() else {
            return Err(
                "No clearly labeled CPU_FAN was found. Check sensor access or choose GPU only."
                    .into(),
            );
        };
        if cpu.next().is_some() || !fan.writable() || !(150..FAST_TACH).contains(&fan.rpm) {
            return Err(
                "CPU_FAN is unavailable or may be a pump. Check Sensors before trying again."
                    .into(),
            );
        }
        if cooling != Answer::No && !separate_pump(fans) {
            return Err("RFlow can’t distinguish the CPU fan from a possible pump. Choose GPU only or review the wiring.".into());
        }
        picks.push((i, 0));
    }
    if control.gpu() {
        let before = picks.len();
        for (i, f) in fans.iter().enumerate() {
            if !f.gpu || !f.writable() || !(150..=10000).contains(&f.rpm) {
                continue;
            }
            let name = label(&f.name);
            if ["PUMP", "AIO", "CPU_OPT"]
                .iter()
                .any(|word| name.contains(word))
            {
                continue;
            }
            if fans.iter().filter(|g| g.gpu && g.name == f.name).count() != 1 {
                return Err(
                    "Several GPU fans have the same name. Select them manually in Fan curve."
                        .into(),
                );
            }
            picks.push((i, 1));
        }
        if before == picks.len() {
            return Err("No controllable GPU fans are spinning. Try again when the graphics card starts its fans.".into());
        }
    }
    if picks.is_empty() || picks.len() > MAX_FANS {
        return Err("Select up to eight known fans manually in Fan curve.".into());
    }
    Ok(picks)
}

impl Review {
    pub fn start(path: PathBuf) -> Self {
        if link::legacy() {
            return Self::Unavailable(
                "Use the native RFlow app for automatic fan selection.".into(),
            );
        }
        match Scan::spawn(path) {
            Ok(scan) => Self::Scanning(scan),
            Err(e) => Self::Unavailable(e),
        }
    }
    pub fn ready(&self) -> bool {
        matches!(self, Self::Preview(link) if link.can_arm())
    }
    pub fn poll(
        &mut self,
        control: Control,
        cooling: Answer,
        risks: &mut crate::identify::Risks,
    ) -> Result<()> {
        match self {
            Self::Scanning(scan) => {
                scan.poll()?;
                if !scan.ready {
                    return Ok(());
                }
                for f in &mut scan.fans {
                    risks.protect(f);
                }
                if control.cpu() && risks.usb.is_some() {
                    return Err("Motherboard control is locked by the USB pump check. Choose GPU only or finish without control.".into());
                }
                let picks = suggest(&scan.fans, control, cooling)?;
                let Self::Scanning(scan) = std::mem::take(self) else {
                    unreachable!()
                };
                let mut link = scan.open_many(&picks, Default::default())?;
                link.guided = true;
                *self = Self::Preview(link);
            }
            Self::Preview(link) => {
                let next = link.poll()?;
                risks.check(link)?;
                if next.is_some() {
                    if !link.writable()
                        || link
                            .targets
                            .iter()
                            .any(|t| !(150..=10000).contains(&t.sample.rpm))
                    {
                        return Err("A fan stopped or its speed changed unexpectedly. Check the readings and try again.".into());
                    }
                    // READ has no duty fields, even when previewing several fans.
                    link.request_batch(&[])?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fan(name: &str, rpm: u32, gpu: bool, writable: bool) -> Fan {
        Fan {
            nv_min: None,
            name: name.into(),
            rpm,
            gpu,
            reason: if writable { "-" } else { "Protected" }.into(),
            #[cfg(windows)]
            key: None,
        }
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn setup_checks_fast_cpu_fan_without_ever_selecting_cpu_opt() {
        for saved in [false, true] {
            let mut review = Review::Scanning(Scan::fixture("--saved-plateau"));
            let mut risks = crate::identify::Risks::default();
            risks.saved.selected[0] = saved;
            let start = std::time::Instant::now();
            loop {
                review.poll(Control::Cpu, Answer::Yes, &mut risks).unwrap();
                if let Review::Preview(l) = &review
                    && l.reads >= 12
                {
                    assert_eq!(l.targets.len(), 1);
                    assert_eq!(l.targets[0].fan.name, "IT8696E / CPU_FAN");
                    assert_eq!(l.targets[0].sample.applied, 0);
                    assert_eq!(l.speed_hold(), !saved);
                    assert_eq!(review.ready(), saved);
                    assert!(risks.contains("CPU_OPT"));
                    break;
                }
                assert!(start.elapsed().as_secs() < 5);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
    #[test]
    fn exact_fan_roles_and_separate_temperature_groups() {
        let fans = [
            fan("IT8696E / CPU_OPT", 2800, false, false),
            fan("IT8696E / SYS_FAN2", 720, false, true),
            fan("IT8696E / CPU_FAN", 940, false, true),
            fan("RTX / fan 1", 2900, true, true),
            fan("RTX / fan 2", 2700, true, true),
            fan("RTX / fan 3", 0, true, false),
        ];
        for answer in [Answer::Yes, Answer::No, Answer::Unsure] {
            assert_eq!(
                suggest(&fans, Control::Both, answer).unwrap(),
                [(2, 0), (3, 1), (4, 1)]
            );
            assert_eq!(suggest(&fans, Control::Cpu, answer).unwrap(), [(2, 0)]);
            assert_eq!(
                suggest(&fans, Control::Gpu, answer).unwrap(),
                [(3, 1), (4, 1)]
            );
            assert!(suggest(&fans, Control::Unsure, answer).is_err());
        }
        assert!(suggest(&fans[1..], Control::Both, Answer::Yes).is_err());
        assert!(suggest(&fans[..3], Control::Both, Answer::No).is_err());
        assert!(suggest(&fans[3..], Control::Both, Answer::No).is_err());
    }
    #[test]
    fn unverified_or_ambiguous_outputs_never_become_cpu_fans() {
        for name in [
            "CPU_OPT",
            "AIO_PUMP",
            "CPU_FAN / PUMP",
            "fan1",
            "fan1 CPU_FAN2",
            "fan1 Water Pump",
            "fan2 CPU Fan Pump",
        ] {
            assert!(suggest(&[fan(name, 810, false, true)], Control::Cpu, Answer::No).is_err());
        }
        let cpu = fan("it8696 / hwmon0 / fan1 CPU Fan", 810, false, true);
        assert!(suggest(std::slice::from_ref(&cpu), Control::Cpu, Answer::No).is_ok());
        assert!(suggest(std::slice::from_ref(&cpu), Control::Cpu, Answer::Unsure).is_err());
        assert!(suggest(&[cpu.clone(), cpu], Control::Cpu, Answer::No).is_err());
        for (rpm, writable) in [(0, true), (2400, true), (1200, false)] {
            assert!(
                suggest(
                    &[fan("CPU_FAN", rpm, false, writable)],
                    Control::Cpu,
                    Answer::No
                )
                .is_err()
            );
        }
        let mislabeled = fan("GPU / AIO pump", 800, true, true);
        assert!(suggest(&[mislabeled], Control::Gpu, Answer::No).is_err());
        let gpu = fan("GPU", 800, true, true);
        assert!(suggest(&[gpu.clone(), gpu], Control::Gpu, Answer::No).is_err());
    }
}
