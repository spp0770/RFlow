//! The protected copy holds exactly the approved set and curves. Neither
//! profiles.json nor groups.json can authorize more fans at sign-in.
use super::{App, Binding, Curve, FAN, OPT, Result, link, root, sync};
use crate::groups::{Groups, Sources};
use crate::worker::{FAST_TACH, MAX_FANS};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
pub(super) enum Plan {
    Cpu(Binding),
    Fans(Selection),
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    board: String,
    cpu: String,
    #[serde(alias = "gaming")]
    sources: Sources,
    members: Vec<Member>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
struct Member {
    hardware: Device,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    limit: Option<crate::worker::calibration::Limit>,
    group: usize,
    curve: Curve,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
enum Device {
    Header(String),
    Graphics(String),
}

const MISMATCH: &str = "Saved fans no longer match this PC. Automatic control skipped.";
const PROTECTED: &str = "A fan is unavailable, protected or no longer safe to control.";
const NOT_READY: &str = "Wait for all selected fans to respond before saving startup.";
const NO_ID: &str = "The graphics driver did not provide a stable fan ID. Use manual control.";
pub(crate) fn pump_ok(fans: &[link::Fan]) -> bool {
    let mut possible = fans.iter().filter(|f| !f.gpu && f.name == OPT);
    possible
        .next()
        .is_some_and(|f| !f.writable() && (2350..=3400).contains(&f.rpm))
        && possible.next().is_none()
}
fn safe_header(name: &str) -> bool {
    matches!(
        name.split_once(" / "),
        Some((
            "IT8696E" | "IT8689E",
            "CPU_FAN" | "SYS_FAN1" | "SYS_FAN2" | "SYS_FAN3"
        )) | Some((
            "Nuvoton D802" | "Nuvoton D806",
            "CPU_FAN" | "CHA_FAN1" | "CHA_FAN2" | "CHA_FAN3"
        ))
    )
}
impl Device {
    fn identify(f: &link::Fan) -> Result<Self> {
        if !f.writable() {
            return Err(PROTECTED.into());
        }
        if f.gpu {
            let key = f.key.clone().ok_or(NO_ID)?;
            let id = Self::Graphics(key);
            if id.valid() {
                return Ok(id);
            }
            return Err(NO_ID.into());
        }
        if !safe_header(&f.name) || !(150..FAST_TACH).contains(&f.rpm) {
            return Err(PROTECTED.into());
        }
        Ok(Self::Header(f.name.clone()))
    }
    fn valid(&self) -> bool {
        match self {
            Self::Header(name) => safe_header(name),
            Self::Graphics(key) => {
                (key.starts_with("nv:GPU-") || key.starts_with("amd:"))
                    && (20..=540).contains(&key.len())
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-'))
            }
        }
    }
    fn is(&self, name: &str) -> bool {
        matches!(self,Self::Header(n) if n==name)
    }
    fn matches(&self, f: &link::Fan) -> bool {
        match self {
            Self::Header(name) => !f.gpu && *name == f.name,
            Self::Graphics(key) => f.gpu && f.key.as_ref() == Some(key),
        }
    }
}
impl Plan {
    // Curve edits must not clear the checkbox. Only link an active session
    // to the same hardware, groups and temperature sources. A user can pick
    // the same fans in another order without changing their identities.
    pub(super) fn linked(&self, a: &App) -> bool {
        let Some(link) = a.link.as_ref().filter(|l| l.armed) else {
            return false;
        };
        match self {
            Self::Cpu(old) => {
                old.board == a.machine.board
                    && old.cpu == a.machine.cpu
                    && old.slot == a.profiles.selected
                    && !link.grouped()
                    && link.targets.len() == 1
                    && link.targets[0].fan.name == FAN
                    && !link.targets[0].fan.gpu
                    && link.targets[0].fan.writable()
                    && !link.sources.hotter(link.targets[0].group)
            }
            Self::Fans(plan) => {
                plan.board == a.machine.board
                    && plan.cpu == a.machine.cpu
                    && plan.members.len() == link.targets.len()
                    && plan.members.iter().all(|m| {
                        link.targets.iter().any(|t| {
                            t.group == m.group
                                && t.fan.writable()
                                && m.hardware.matches(&t.fan)
                                && (t.fan.gpu
                                    || plan.sources.hotter(m.group) == link.sources.hotter(m.group))
                        })
                    })
            }
        }
    }

    pub(super) fn curves_match(&self, a: &App) -> bool {
        match self {
            Self::Cpu(old) => old.curve == a.curve(),
            Self::Fans(plan) => plan.members.iter().all(|m| {
                a.link.as_ref().is_some_and(|l| {
                    l.targets
                        .iter()
                        .any(|t| m.hardware.matches(&t.fan) && t.sample.cal.limit == m.limit)
                }) && m.curve
                    == if a.slot().is_some() {
                        a.groups.curve(m.group)
                    } else {
                        a.curve()
                    }
            }),
        }
    }

    // Revalidate the live set, then copy only curve data into the existing
    // approval. Never infer additional startup permissions from a local file.
    pub(super) fn edited(&self, a: &App) -> Result<Self> {
        if !self.linked(a) {
            return Err(MISMATCH.into());
        }
        let current = Selection::capture(a)?;
        let mut next = self.clone();
        match &mut next {
            Self::Cpu(old) => {
                if !super::supported(&a.machine) || a.curve().points[0][1] < 42 {
                    return Err(
                        "The original CPU_FAN startup profile requires at least 42%.".into(),
                    );
                }
                old.curve = a.curve();
            }
            Self::Fans(plan) => {
                for m in &mut plan.members {
                    let live = current
                        .members
                        .iter()
                        .find(|t| t.hardware == m.hardware)
                        .ok_or(MISMATCH)?;
                    m.curve = live.curve;
                    m.limit = live.limit;
                }
                plan.check(&a.machine)?;
            }
        }
        Ok(next)
    }
    pub(super) fn read(dir: &Path) -> Result<Self> {
        let path = dir.join("resume.json");
        if !sync::plain(&path) || fs::metadata(&path).map_err(super::err)?.len() > 32768 {
            return Err(MISMATCH.into());
        }
        serde_json::from_slice(&fs::read(path).map_err(super::err)?).map_err(|_| MISMATCH.into())
    }
    pub(super) fn check(&self, a: &App) -> Result<()> {
        match self {
            Self::Cpu(old) => old.check(a),
            Self::Fans(plan) => plan.check(&a.machine),
        }
    }
    pub(super) fn count(&self) -> usize {
        match self {
            Self::Cpu(_) => 1,
            Self::Fans(p) => p.members.len(),
        }
    }
    pub(super) fn matches(&self, a: &App) -> bool {
        let Some(link) = &a.link else { return false };
        match self {
            Self::Cpu(old) => {
                old.board == a.machine.board
                    && old.cpu == a.machine.cpu
                    && link.targets.len() == 1
                    && !link.sources.hotter(link.targets[0].group)
                    && link.targets[0].fan.name == FAN
                    && old.curve == a.curve()
                    && old.slot == a.profiles.selected
                    && old.curve == a.profiles.curves[a.profiles.selected]
            }
            Self::Fans(plan) => {
                plan.cpu == a.machine.cpu
                    && plan.board == a.machine.board
                    && plan.matches(link)
                    && self.curves_match(a)
            }
        }
    }
}
impl Selection {
    pub(super) fn capture(a: &App) -> Result<Self> {
        if !a.machine.admin {
            return Err(
                "Reopen RFlow as administrator once to set up fan control at sign-in.".into(),
            );
        }
        let link = a
            .link
            .as_ref()
            .filter(|l| l.armed && !link::legacy())
            .ok_or(NOT_READY)?;
        // Only a previously approved GPU in this exact verified set
        // may remain in firmware standby while its curve is edited.
        let existing = a.saving_automatic()
            && a.startup.guard.as_ref().is_some_and(|guard| {
                guard.verified()
                    && a.startup.approved.as_ref() == Some(&guard.binding)
                    && matches!(&guard.binding, Plan::Fans(plan) if plan.matches(link))
            });
        let mut members = vec![];
        for t in &link.targets {
            let idle = existing && t.fan.gpu && t.waiting && t.sample.applied == 0;
            if !idle
                && (!(t.minimum()..=100).contains(&t.sample.applied)
                    || !(150..=10000).contains(&t.sample.rpm))
            {
                return Err(NOT_READY.into());
            }
            let hardware = Device::identify(&t.fan)?;
            if !t.fan.gpu && t.sample.rpm >= FAST_TACH {
                return Err(PROTECTED.into());
            }
            let curve = if link.grouped() {
                a.groups.curve(t.group).bounded(link.group_minimum(t.group))
            } else {
                a.curve()
            };
            members.push(Member {
                hardware,
                limit: t.sample.cal.limit,
                group: t.group,
                curve,
            });
        }
        let selection = Self {
            board: a.machine.board.clone(),
            cpu: a.machine.cpu.clone(),
            sources: link.sources,
            members,
        };
        selection.check(&a.machine)?;
        if selection.paired_board() && !link.protected_pump {
            return Err("CPU_OPT pump check failed. Startup was not changed.".into());
        }
        Ok(selection)
    }
    pub(super) fn check(&self, m: &crate::app::Machine) -> Result<()> {
        if !m.admin
            || self.cpu != m.cpu
            || self.board != m.board
            || self.members.is_empty()
            || self.members.len() > MAX_FANS
        {
            return Err(MISMATCH.into());
        }
        if self.has_board() && (!m.ready() || m.board.is_empty() || m.cpu.is_empty()) {
            return Err("Motherboard sensors unavailable. Check PawnIO.".into());
        }
        for (i, t) in self.members.iter().enumerate() {
            let min = match (&t.hardware, t.limit) {
                (Device::Header(name), Some(l))
                    if crate::identify::role(name).is_some_and(|r| l.valid(r)) =>
                {
                    l.minimum()
                }
                (_, Some(_)) => return Err(MISMATCH.into()),
                (Device::Graphics(key), None) if key.starts_with("nv:GPU-") => {
                    rflow::NVIDIA_MIN_DUTY
                }
                _ => rflow::MIN_DUTY,
            };
            if !t.hardware.valid()
                || t.group >= MAX_FANS
                || !t.curve.valid()
                || t.curve.points[0][1] < min
                || self.members[..i].iter().any(|other| {
                    other.hardware == t.hardware || other.group == t.group && other.curve != t.curve
                })
            {
                return Err(MISMATCH.into());
            }
        }
        Ok(())
    }
    pub(super) fn curves_match(&self, groups: &crate::groups::Groups) -> bool {
        self.members
            .iter()
            .all(|m| groups.curve(m.group) == m.curve)
    }
    fn has_board(&self) -> bool {
        self.members
            .iter()
            .any(|m| matches!(m.hardware, Device::Header(_)))
    }
    pub fn limits(&self) -> Vec<(String, crate::worker::calibration::Limit)> {
        self.members
            .iter()
            .filter_map(|m| match (&m.hardware, m.limit) {
                (Device::Header(name), Some(l)) => Some((name.clone(), l)),
                _ => None,
            })
            .collect()
    }
    pub fn paired_board(&self) -> bool {
        self.has_board()
            && ["X870 AORUS ELITE WIFI7 ICE", "X870 AORUS ELITE WIFI7"]
                .iter()
                .any(|name| self.board.eq_ignore_ascii_case(name))
    }
    pub(crate) fn saved_headers(&self) -> crate::identify::SavedHeaders {
        let mut saved = crate::identify::SavedHeaders::default();
        if self.paired_cpu().is_some() {
            for (i, name) in [
                FAN,
                "IT8696E / SYS_FAN1",
                "IT8696E / SYS_FAN2",
                "IT8696E / SYS_FAN3",
            ]
            .into_iter()
            .enumerate()
            {
                saved.selected[i] = self.members.iter().any(|m| m.hardware.is(name));
            }
        }
        saved
    }
    pub(super) fn paired_cpu(&self) -> Option<usize> {
        if self.paired_board() {
            self.members.iter().position(|m| m.hardware.is(FAN))
        } else {
            None
        }
    }
    pub(super) fn matches(&self, link: &link::Link) -> bool {
        link.targets.len() == self.members.len()
            && self.members.iter().zip(&link.targets).all(|(m, t)| {
                m.group == t.group
                    && m.hardware.matches(&t.fan)
                    && t.fan.writable()
                    && (t.fan.gpu || self.sources.hotter(m.group) == link.sources.hotter(t.group))
            })
    }
    fn resolve(&self, fans: &[link::Fan]) -> Result<Vec<(usize, usize)>> {
        if self.paired_board() {
            if !pump_ok(fans) {
                return Err("CPU_OPT pump check failed. Startup skipped.".into());
            }
            if self.paired_cpu().is_some() {
                super::pair(fans)?;
            }
        }
        self.members
            .iter()
            .map(|m| {
                if m.group >= MAX_FANS {
                    return Err(MISMATCH.into());
                }
                let mut matches = fans
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| m.hardware.matches(f));
                let (i, f) = matches.next().ok_or(MISMATCH)?;
                if matches.next().is_some()
                    || Device::identify(f)? != m.hardware
                    || m.curve.points[0][1] < m.limit.map_or_else(|| f.minimum(), |l| l.minimum())
                {
                    return Err(MISMATCH.into());
                }
                Ok((i, m.group))
            })
            .collect()
    }
    // Both ends independently bind to the same scan. The watchdog accepts
    // just this command, so other channels can't be added by changing OPEN.
    pub fn authorize(&self, description: &str) -> Result<(String, Option<usize>)> {
        let mut fans = vec![];
        for row in description.lines().skip(1).take_while(|r| *r != "READY") {
            fans.push(link::Fan::from_row(
                &row.split('\t').collect::<Vec<_>>(),
                fans.len(),
            )?);
        }
        let selection = self.resolve(&fans)?;
        let gpu_available = description
            .lines()
            .next()
            .and_then(|row| row.split('\t').nth(2))
            .is_some_and(|s| !s.is_empty() && s != "-");
        let mut command = "OPEN".to_owned();
        for &(i, group) in &selection {
            let hotter = !fans[i].gpu && self.sources.hotter(group);
            if hotter && !gpu_available {
                return Err("Missing GPU temperature. Startup skipped.".into());
            }
            link::append_open(&mut command, selection.len(), i, group, hotter);
        }
        Ok((command, self.paired_cpu().map(|i| selection[i].0)))
    }
    pub(super) fn open(&self, a: &mut App, scan: link::Scan) -> Result<()> {
        let ids = self.resolve(&scan.fans)?;
        let mut link = scan.open_many(&ids, self.sources)?;
        link.automatic = true;
        for (m, t) in self.members.iter().zip(&mut link.targets) {
            a.groups.use_approved(m.group, m.curve);
            t.waiting = t.fan.gpu;
        }
        a.link = Some(link);
        Ok(())
    }
}
impl super::State {
    pub fn can_load_fans(&self) -> bool {
        self.mode == super::Mode::Cpu && matches!(self.approved, Some(Plan::Fans(_)))
    }

    // Only copy preferences into the manual picker. Match stable identities
    // anew, including the protected pump, before offering any selection.
    pub fn load_fans(
        &self,
        machine: &crate::app::Machine,
        scan: &link::Scan,
        groups: &mut Groups,
    ) -> Result<()> {
        let Some(Plan::Fans(plan)) = &self.approved else {
            return Err(MISMATCH.into());
        };
        if !self.can_load_fans() || !scan.ready || !groups.picks.is_empty() {
            return Err(MISMATCH.into());
        }
        plan.check(machine)?;
        let picks = plan.resolve(&scan.fans)?;
        groups.reset();
        groups.picks = picks;
        for m in &plan.members {
            groups.use_approved(m.group, m.curve);
            groups.sources.set(m.group, plan.sources.hotter(m.group));
        }
        Ok(())
    }
}

pub(crate) fn for_worker() -> Result<Selection> {
    let dir = root()?;
    if std::env::current_exe().map_err(super::err)? != dir.join("RFlow.exe")
        || !sync::verified_release()
        || !super::our_task(&dir)?
    {
        return Err(MISMATCH.into());
    }
    checked_selection(&dir)
}

// A signed interactive copy can consult a matching protected snapshot
// as one clue. Only for_worker can authorize automatic control.
pub(crate) fn saved_headers() -> Result<crate::identify::SavedHeaders> {
    let dir = root()?;
    if !dir.join("resume.json").is_file() || !sync::verified_release() || !super::our_task(&dir)? {
        return Err(MISMATCH.into());
    }
    Ok(checked_selection(&dir)?.saved_headers())
}

fn checked_selection(dir: &Path) -> Result<Selection> {
    let Plan::Fans(p) = Plan::read(dir)? else {
        return Err(MISMATCH.into());
    };
    p.check(&crate::machine())?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::super::{Guard, Mode};
    use super::*;
    use crate::app::{Action, Machine};
    use std::time::{Duration, Instant};
    const GPU: &str = "nv:GPU-0123456789abcdef:0";
    const SYS: &str = "IT8696E / SYS_FAN2";
    fn machine() -> Machine {
        Machine {
            admin: true,
            probe: crate::access::Probe::Ready,
            installed: true,
            driver: "mock".into(),
            board: "X870 AORUS ELITE WIFI7 ICE".into(),
            cpu: "Ryzen 7 7800X3D".into(),
        }
    }
    fn plan() -> Selection {
        Selection {
            board: machine().board,
            cpu: machine().cpu,
            sources: serde_json::from_str("true").unwrap(),
            members: vec![
                Member {
                    hardware: Device::Header(FAN.into()),
                    limit: None,
                    group: 0,
                    curve: Curve::preset(0),
                },
                Member {
                    hardware: Device::Header(SYS.into()),
                    limit: None,
                    group: 2,
                    curve: Curve::preset(2),
                },
                Member {
                    hardware: Device::Graphics(GPU.into()),
                    limit: None,
                    group: 2,
                    curve: Curve::preset(2),
                },
            ],
        }
    }
    #[test]
    #[ignore = "Uses the offline Rust mock worker"]
    fn edit_only_intake_sources_from_legacy_startup_without_arming_or_changing_curves() {
        use crate::app::Modal;
        let mut p = plan();
        p.sources = Sources::default();
        p.members[2].hardware = Device::Header("IT8696E / SYS_FAN3".into());
        let mut old = serde_json::to_value(&p).unwrap();
        old.as_object_mut().unwrap().remove("sources");
        old["gaming"] = false.into();
        let mut a = App::new();
        a.machine = machine();
        a.startup.mode = Mode::Cpu;
        a.startup.approved = Some(serde_json::from_value(old).unwrap());
        a.modal = Modal::Devices;
        a.scan = Some(link::Scan::fixture("--saved-sources"));
        let start = Instant::now();
        let step = |a: &mut App| {
            assert!(start.elapsed() < Duration::from_secs(8), "{}", a.message);
            std::thread::sleep(Duration::from_millis(15));
            a.tick();
            assert!(a.modal != Modal::Error, "{}", a.message);
        };
        while !a.scan.as_ref().unwrap().ready {
            step(&mut a)
        }
        a.scan.as_mut().unwrap().fans[1].rpm = 0;
        a.action(Action::LoadFans);
        assert!(a.groups.picks.is_empty() && a.link.is_none());
        a.scan.as_mut().unwrap().fans[1].rpm = 2850;
        a.action(Action::LoadFans);
        assert_eq!(a.groups.picks, [(0, 0), (2, 2), (3, 2)]);
        assert!(a.link.is_none() && !a.active());
        a.action(Action::Source(2, true));
        assert!(a.groups.sources.hotter(2) && !a.groups.sources.hotter(0));
        a.scan.as_mut().unwrap().gpu = "-".into();
        a.action(Action::Monitor);
        assert!(a.scan.is_some() && a.link.is_none());
        a.scan.as_mut().unwrap().gpu = "GPU".into();
        a.action(Action::Monitor);
        while a.link.as_ref().unwrap().reads < crate::worker::READS {
            step(&mut a)
        }
        assert_eq!(a.groups.controllers[0].reading.raw, 53.);
        assert_eq!(a.groups.controllers[2].reading.raw, 79.);
        let l = a.link.as_ref().unwrap();
        assert!(!p.matches(l));
        assert!(l.targets.iter().all(|t| t.sample.applied == 0));
        assert_eq!(l.source(0), "CPU temperature");
        assert_eq!(l.source(2), "Hotter of CPU / GPU");
        a.action(Action::Confirm);
        a.action(Action::Arm);
        while a.applied == 0 {
            step(&mut a)
        }
        assert_eq!(
            a.startup.checkbox(&a).2,
            "Replace Windows startup curve settings"
        );
        let saved = Selection::capture(&a).unwrap();
        assert_eq!(a.startup.approved, Some(Plan::Fans(p.clone())));
        p.sources.set(2, true);
        assert_eq!(p, saved);
        let Plan::Fans(next) =
            serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap()
        else {
            panic!("Expected saved fans")
        };
        let description = format!(
            "T\tCPU\tGPU\nF\t0\t{SYS}\t860\t-\nF\t1\t{OPT}\t2880\tProtected\nF\t2\tIT8696E / SYS_FAN3\t790\t-\nF\t3\t{FAN}\t990\t-\nREADY"
        );
        assert_eq!(
            next.authorize(&description).unwrap(),
            ("OPEN 3:0 0 0:2 1 2:2 1".into(), Some(3))
        );
        assert!(
            next.authorize(&description.replace("\tGPU\n", "\t-\n"))
                .is_err()
        );
        a.stop();
    }

    #[test]
    fn protected_plan_rejects_bad_curves_and_outputs() {
        let mut m = machine();
        let p = plan();
        p.check(&m).unwrap();
        let bytes = serde_json::to_vec(&p).unwrap();
        assert_eq!(
            serde_json::from_slice::<Plan>(&bytes).unwrap(),
            Plan::Fans(p.clone())
        );
        for name in [
            OPT,
            "IT8696E / SYS_FAN4_PUMP",
            "IT8696E / Fan 5",
            SYS,
            "Nuvoton D802 / AIO_PUMP",
        ] {
            let mut bad = p.clone();
            bad.members[0].hardware = Device::Header(name.into());
            assert!(bad.check(&m).is_err());
        }
        let mut q = p.clone();
        q.members[2].group = MAX_FANS;
        assert!(q.check(&m).is_err());
        q.members[2].group = 0;
        assert!(q.check(&m).is_err());
        q.members[2].group = 1;
        q.members[2].curve.points[0][1] = 0;
        assert!(q.check(&m).is_err());
        m.admin = false;
        assert!(p.check(&m).is_err());
        m.admin = true;
        m.installed = false;
        assert!(p.check(&m).is_err());
        let mut gpu = p.clone();
        gpu.members.drain(..2);
        gpu.check(&m).unwrap();
        m.cpu.push('X');
        assert!(gpu.check(&m).is_err());
    }
    #[test]
    fn calibrated_startup_binds_measurements_to_each_approved_header() {
        use crate::worker::calibration::Limit;
        let mut p = plan();
        let description = format!(
            "T\tCPU\tGPU\nG\t0\tRTX\t0\t-\t{GPU}\nF\t1\t{OPT}\t2880\tProtected\nF\t2\t{SYS}\t860\t-\nF\t3\t{FAN}\t990\t-\nREADY"
        );
        let limit = Limit {
            tested: 28,
            rpm: 590,
            reference: 850,
        };
        p.members[0].curve.points[0][1] = 33;
        assert!(p.check(&machine()).is_err());
        p.members[0].limit = Some(limit);
        let stored = serde_json::to_vec(&p).unwrap();
        let q: Selection = serde_json::from_slice(&stored).unwrap();
        q.check(&machine()).unwrap();
        q.authorize(&description).unwrap();
        assert_eq!(q.limits(), vec![(FAN.into(), limit)]);
        assert!(q.authorize(&description.replace("2880", "500")).is_err());
        p.members[0].curve.points[0][1] = 32;
        assert!(p.check(&machine()).is_err());
        p.members[0].curve.points[0][1] = 33;
        p.members[2].limit = Some(limit);
        assert!(p.check(&machine()).is_err());
        p.members[2].limit = None;
        p.members[0].limit.as_mut().unwrap().rpm = 399;
        assert!(p.check(&machine()).is_err());
    }
    #[test]
    fn low_curve_requires_a_matching_nvidia_channel_and_live_limit() {
        let mut p = plan();
        p.members[2].group = 1;
        p.members[2].curve.points[0][1] = 30;
        p.check(&machine()).unwrap();
        let description = format!(
            "T\tCPU\tGPU\nG\t0\tRTX\t0\t-\tNVML:30\t{GPU}\nF\t1\t{OPT}\t2880\tProtected\nF\t2\t{SYS}\t860\t-\nF\t3\t{FAN}\t990\t-\nREADY"
        );
        p.authorize(&description).unwrap();
        assert!(
            p.authorize(&description.replace("NVML:30", "NVML:35"))
                .is_err()
        );
        assert!(p.authorize(&description.replace("NVML:30\t", "")).is_err());
        p.members[1].curve.points[0][1] = 39;
        assert!(p.check(&machine()).is_err());
        p.members[1].curve.points[0][1] = 40;
        p.members[2].hardware = Device::Graphics("amd:0123456789abcdef:0".into());
        assert!(p.check(&machine()).is_err());
    }

    #[test]
    fn binds_exact_channels_after_reordering_and_checks_protected_pump() {
        let p = plan();
        let description = format!(
            "T\tCPU\tGPU\nG\t0\tRTX\t0\t-\t{GPU}\nF\t1\t{OPT}\t2880\tProtected\nF\t2\t{SYS}\t860\t-\nF\t3\t{FAN}\t990\t-\nREADY"
        );
        assert_eq!(
            p.authorize(&description).unwrap(),
            ("OPEN 3:0 1 2:2 1 0:2 0".into(), Some(3))
        );
        for bad in [
            description.replace(OPT, "unknown"),
            description.replace("2880", "1100"),
            description.replace("Protected", "-"),
            description.replace("860", "2800"),
            description.replace("990", "0"),
            description.replace(GPU, ""),
            description.replace(GPU, "nv:GPU-0123456789abcdef:1"),
            description.replace("RTX\t0\t-", "RTX\t0\tBusy"),
            description.replace("READY", &format!("G\t4\tDuplicate\t720\t-\t{GPU}\nREADY")),
        ] {
            assert!(p.authorize(&bad).is_err());
        }
        let mut only_sys = p.clone();
        only_sys.members = vec![p.members[1].clone()];
        assert!(
            only_sys
                .authorize(&description.replace("2880", "0"))
                .is_err()
        );
        assert_eq!(
            only_sys.authorize(&description).unwrap(),
            ("OPEN 2 1".into(), None)
        );
    }
    #[test]
    fn legacy_cpu_curve_can_be_loaded_without_changing_saved_profiles() {
        let mut a = App::new();
        a.machine = machine();
        let saved = a.profiles;
        let mut curve = Curve::preset(0);
        curve.points[0][1] = 42;
        curve.points[1][1] = 42;
        let old = Binding {
            slot: 0,
            curve,
            board: machine().board,
            cpu: machine().cpu,
        };
        let raw = serde_json::to_vec(&old).unwrap();
        let parsed: Plan = serde_json::from_slice(&raw).unwrap();
        assert_eq!(parsed, Plan::Cpu(old));
        a.startup.approved = Some(parsed);
        a.startup.mode = Mode::Cpu;
        a.action(Action::LoadStartup);
        assert_eq!(a.curve(), curve);
        assert!(!a.active() && a.startup.job.is_none());
        a.action(Action::Revert);
        assert!(a.profiles == saved);
    }
    #[test]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn sign_in_applies_saved_curves_to_independent_and_shared_fans_without_a_prompt() {
        check_group(false);
        check_group(true);
    }
    fn check_group(paired: bool) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
        let mut scan = link::Scan::spawn(path).unwrap();
        while !scan.ready {
            scan.poll().unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        scan.fans[0].name = FAN.into();
        scan.fans[2].name = SYS.into();
        scan.fans[3].key = Some(GPU.into());
        let mut a = App::new();
        a.machine = machine();
        let mut p = plan();
        if paired {
            scan.fans[5].name = OPT.into();
            p.sources = Sources::default();
            p.sources.set(2, true);
        } else {
            a.machine.board = "X870E AORUS PRO".into();
        }
        p.board = a.machine.board.clone();
        p.check(&a.machine).unwrap();
        let saved = a.profiles;
        let dir = std::env::temp_dir().join(format!("rflow-group-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        p.open(&mut a, scan).unwrap();
        a.startup.approved = Some(Plan::Fans(p.clone()));
        a.startup.mode = Mode::Cpu;
        a.startup.guard = Some(Guard {
            dir: dir.clone(),
            binding: Plan::Fans(p.clone()),
            started: Instant::now(),
            low: 0,
            armed: None,
            response: false,
            settled: false,
            recovery_reads: None,
        });
        assert!(!a.startup.checkbox(&a).1);
        let start = Instant::now();
        let threshold = if paired { 32 } else { crate::worker::READS };
        while a.link.as_ref().unwrap().reads < threshold + 4 {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(15));
            a.tick();
            assert_eq!(a.active(), a.link.as_ref().unwrap().reads >= threshold);
        }
        if paired {
            assert_eq!(a.groups.controllers[0].reading.raw, 53.);
            assert_eq!(a.groups.controllers[2].reading.raw, 79.);
            // The fixture holds CPU_FAN at 900 RPM. Require a real response
            // before a restart can take ownership of the protected session.
            assert!(!a.startup.guard.as_ref().unwrap().can_resume(&a));
            let link = a.link.as_mut().unwrap();
            link.targets[0].sample.rpm = 1700;
            a.startup
                .guard
                .as_mut()
                .unwrap()
                .update_set(link, &mut a.groups)
                .unwrap();
            a.link.as_mut().unwrap().protected_pump = false;
            assert!(Selection::capture(&a).is_err());
            a.link.as_mut().unwrap().protected_pump = true;
        }
        assert!(a.startup.guard.as_ref().unwrap().can_resume(&a));
        assert!(a.startup.checkbox(&a).0);
        assert_eq!(Selection::capture(&a).unwrap(), p);
        assert_eq!(a.groups.curve(2), Curve::preset(2));
        let targets = &a.link.as_ref().unwrap().targets;
        assert_eq!(targets[1].sample.applied, targets[2].sample.applied);
        if !paired {
            let link = a.link.as_mut().unwrap();
            let gpu = &mut link.targets[2];
            gpu.fan.nv_min = Some(30);
            gpu.sample.driver_auto = true;
            gpu.sample.applied = 0;
            gpu.sample.rpm = 0;
            a.startup
                .guard
                .as_mut()
                .unwrap()
                .update_set(link, &mut a.groups)
                .unwrap();
            assert!(!a.resumable() && Selection::capture(&a).is_err());
            let gpu = &mut a.link.as_mut().unwrap().targets[2];
            gpu.sample.driver_auto = false;
            gpu.waiting = true;
            gpu.sample.applied = 0;
            gpu.sample.rpm = 0;
            a.action(Action::Preset(1));
            assert!(a.saving_automatic() && a.startup.checkbox(&a).1);
            let edited = Selection::capture(&a).unwrap();
            assert_eq!(edited.members[0].curve, Curve::preset(1));
            assert_eq!(edited.members[2], p.members[2]);
        }
        a.link.as_mut().unwrap().targets[2].fan.key = None;
        assert!(!a.startup.guard.as_ref().unwrap().can_resume(&a));
        assert!(Selection::capture(&a).is_err());
        a.tick();
        if a.active() {
            a.stop();
        }
        assert!(a.profiles == saved && a.startup.guard.is_none());
        assert!(!a.startup.can_start(&a));
        a.machine.admin = true;
        a.startup.protected_copy = true;
        a.modal = crate::app::Modal::None;
        assert!(a.startup.can_start(&a));
        a.machine.admin = false;
        assert!(!a.startup.can_start(&a));
        fs::remove_file(dir.join("session.txt")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
