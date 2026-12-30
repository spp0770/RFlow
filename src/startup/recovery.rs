//! A retry belongs to one previously verified Windows session. Nothing in
//! this state is persisted or sufficient to grant access to an output.
use super::{App, Plan, Result, approved_plan, approved_scan, link, open_checked, verify_saved};
use crate::{app::Modal, pawn, worker};
use std::time::{Duration, Instant};

const DELAYS: [u64; 3] = [10, 30, 90];
const STABLE: Duration = Duration::from_secs(600);
const WAITING: &str = "Your PC is handling cooling. RFlow will check your fans again shortly.";

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Sleeping,
    Waiting {
        due: Instant,
        fault: bool,
    },
    Checking(link::Scan),
}

#[derive(Default)]
pub(super) struct Recovery {
    phase: Phase,
    attempts: usize,
    verified_since: Option<Instant>,
}

impl Recovery {
    pub(super) fn pending(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    pub(super) fn verified(&mut self) {
        if self.attempts > 0 {
            self.verified_since = Some(Instant::now());
        }
    }

    fn schedule(&mut self, now: Instant) -> bool {
        if self
            .verified_since
            .take()
            .is_some_and(|t| now.duration_since(t) >= STABLE)
        {
            self.attempts = 0;
        }
        let Some(delay) = DELAYS.get(self.attempts) else {
            return false;
        };
        self.phase = Phase::Waiting {
            due: now + Duration::from_secs(*delay),
            fault: true,
        };
        true
    }
}

pub fn can_recover(a: &App) -> bool {
    a.startup.protected_copy
        && a.resumable()
        && a.startup
            .guard
            .as_ref()
            .is_some_and(|g| g.verified() && a.startup.approved.as_ref() == Some(&g.binding))
        && a.startup.job.is_none()
        && !a.dirty()
        && !a.access.busy()
        && !a.updates.installing()
        && !a.updates.installed()
        && !a.updates.restarting()
}

// Exact protocol errors only, before UI text is added. Never retry
// unknown errors, bad readings, lost ownership, pump vetoes or stalls.
fn temporary(reason: &str) -> bool {
    matches!(
        reason,
        worker::HEARTBEAT | worker::STALE_BATCH | pawn::BUS_BUSY | link::SAMPLE_TIMEOUT
    )
}

fn queue(a: &mut App) -> bool {
    if !a.startup.recovery.schedule(Instant::now()) {
        return false;
    }
    a.modal = Modal::None;
    a.message = WAITING.into();
    a.zones.clear();
    true
}

pub fn retry(a: &mut App, reason: &str) -> bool {
    temporary(reason) && queue(a)
}

pub fn suspend(a: &mut App) {
    if a.startup.retry_pending() {
        // Drop a pending read-only scan. It cannot be reused after sleep.
        a.startup.recovery.phase = Phase::Sleeping;
        return;
    }
    let resume = can_recover(a);
    let mut recovery = std::mem::take(&mut a.startup.recovery);
    a.stop();
    if resume && a.modal != Modal::Error {
        recovery.phase = Phase::Sleeping;
        a.startup.recovery = recovery;
        a.message = WAITING.into();
        a.zones.clear();
    }
}

pub fn wake(a: &mut App) {
    if matches!(a.startup.recovery.phase, Phase::Sleeping) {
        // A normal sleep/wake is not a failed reconnection.
        a.startup.recovery.phase = Phase::Waiting {
            due: Instant::now() + Duration::from_secs(10),
            fault: false,
        };
        a.startup.recovery.verified_since = None;
    }
}

pub(super) fn poll(a: &mut App) {
    let r = &mut a.startup.recovery;
    match r.phase {
        Phase::Idle | Phase::Sleeping => return,
        Phase::Waiting { due, .. } if Instant::now() < due => return,
        _ => {}
    }
    // Take the pending state out before calling the same idle-dashboard
    // checks as Resume saved fans. Scanning is cancellable between ticks.
    let phase = std::mem::take(&mut r.phase);
    if let Err(e) = advance(
        a,
        phase,
        |a| {
            let dir = verify_saved(a)?;
            let binding = approved_plan(a, &dir)?;
            Ok((dir, binding))
        },
        approved_scan,
    ) {
        failed(a, e);
    }
}

fn advance(
    a: &mut App,
    phase: Phase,
    verify: impl Fn(&App) -> Result<(std::path::PathBuf, Plan)>,
    scan: impl FnOnce(&Plan) -> Result<link::Scan>,
) -> Result<()> {
    let mut scan = match phase {
        Phase::Waiting { fault, .. } => {
            a.startup.recovery.attempts += usize::from(fault);
            let (_, plan) = verify(a)?;
            a.message = "Checking your saved fans before resuming…".into();
            scan(&plan)?
        }
        Phase::Checking(scan) => scan,
        _ => return Ok(()),
    };
    scan.poll()?;
    if !scan.ready {
        a.startup.recovery.phase = Phase::Checking(scan);
        return Ok(());
    }
    let (dir, binding) = verify(a)?;
    open_checked(a, dir, binding, scan, true)
}

fn failed(a: &mut App, reason: String) {
    if !retry(a, &reason) {
        a.startup.cancel_retry();
        let text = format!("Could not resume saved fans. {reason}");
        a.last_fault = Some(text.clone());
        a.error(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        app::Action,
        startup::{FAN, Mode},
    };
    use std::{fs, path::Path, thread};

    #[test]
    fn only_known_communication_interruptions_can_retry() {
        for reason in [
            worker::HEARTBEAT,
            worker::STALE_BATCH,
            pawn::BUS_BUSY,
            link::SAMPLE_TIMEOUT,
        ] {
            assert!(temporary(reason));
        }
        for reason in [
            worker::FAST_WARNING,
            crate::usb::UNKNOWN,
            crate::usb::AMBIGUOUS,
            "Protected CPU_OPT signal changed.",
            "Invalid temperature or RPM",
            "Fan stalled",
            "Restore unverified. Controller heartbeat expired",
            "Unknown error",
            "",
        ] {
            assert!(!temporary(reason));
        }
    }

    #[test]
    fn repeated_interruptions_back_off_and_stop_until_stable() {
        let mut r = Recovery::default();
        let now = Instant::now();
        for delay in DELAYS {
            assert!(r.schedule(now));
            assert!(
                matches!(r.phase, Phase::Waiting { due, fault: true } if due == now + Duration::from_secs(delay))
            );
            r.phase = Phase::Idle;
            r.attempts += 1;
            r.verified_since = Some(now);
        }
        assert!(!r.schedule(now + Duration::from_secs(599)));
        assert!(!r.pending());
        r.verified_since = Some(now);
        assert!(r.schedule(now + STABLE));
        assert_eq!(r.attempts, 0);
    }

    #[test]
    fn cancel_prevents_rescan_and_wake_does_not_create_permission() {
        let mut a = App::new();
        wake(&mut a);
        assert!(!a.startup.retry_pending());
        assert!(queue(&mut a));
        assert!(!a.can_park());
        assert!(!a.guide_available() && a.update_blocker().is_some());
        a.action(Action::Startup);
        a.action(Action::ResumeSaved);
        assert!(a.link.is_none() && a.startup.job.is_none());
        a.action(Action::Disconnect);
        wake(&mut a);
        assert!(!a.startup.retry_pending());
        assert!(a.guide_available());
    }

    fn plan(a: &mut App, dir: &Path, mixed: bool) -> Plan {
        a.machine.admin = true;
        a.machine.probe = crate::access::Probe::Ready;
        a.machine.installed = true;
        a.machine.driver = "fixture".into();
        a.machine.board = "X870 AORUS ELITE WIFI7 ICE".into();
        a.machine.cpu = "7800X3D".into();
        a.startup.mode = Mode::Cpu;
        a.startup.protected_copy = true;
        let mut curve = rflow::Curve::preset(0);
        curve.points[0][1] = 42;
        curve.points[1][1] = curve.points[1][1].max(42);
        let members: Vec<_> = [FAN, "IT8696E / SYS_FAN2", "IT8696E / SYS_FAN3"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                serde_json::json!({
                    "hardware":{"Header":name}, "group":if i==0 {0} else {2}, "curve":curve
                })
            })
            .collect();
        let mut sources = crate::groups::Sources::default();
        sources.set(2, mixed);
        let binding: Plan = serde_json::from_value(serde_json::json!({
            "board":a.machine.board, "cpu":a.machine.cpu, "sources":sources, "members":members
        }))
        .unwrap();
        binding.check(a).unwrap();
        fs::write(
            dir.join("resume.json"),
            serde_json::to_vec(&binding).unwrap(),
        )
        .unwrap();
        a.startup.approved = Some(binding.clone());
        binding
    }

    fn until(a: &mut App, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(a) {
            assert!(start.elapsed() < Duration::from_secs(6), "{}", a.message);
            thread::sleep(Duration::from_millis(16));
            a.tick();
        }
    }

    fn connect_with_wake(mode: &str, dir: &Path, wake: Option<crate::control::Wake>) -> App {
        let mut a = App::new();
        a.wake = wake;
        let binding = plan(&mut a, dir, mode == "--saved-gap");
        if let Plan::Fans(p) = &binding {
            a.hub.live.risks.saved = p.saved_headers();
        }
        let mut scan = link::Scan::fixture(mode);
        while !scan.ready {
            scan.poll().unwrap();
            thread::sleep(Duration::from_millis(10));
        }
        open_checked(&mut a, dir.to_owned(), binding, scan, false).unwrap();
        until(&mut a, can_recover);
        a
    }

    fn connect(mode: &str, dir: &Path) -> App {
        connect_with_wake(mode, dir, None)
    }

    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn gpu_outages_keep_the_approved_three_fan_session_and_automatically_recover() {
        use worker::GpuStatus::*;
        let dir = std::env::temp_dir().join(format!("rflow-gpu-gap-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut a = connect("--saved-gap", &dir);
        let saved = Plan::read(&dir).unwrap();
        for status in [CpuOnly, Ready, CpuOnly, Ready] {
            until(&mut a, |a| {
                a.link.as_ref().is_some_and(|l| l.gpu_status() == status)
            });
            assert!(can_recover(&a) && a.active() && a.modal != Modal::Error);
            assert!(!a.startup.retry_pending() && a.last_fault.is_none());
            let l = a.link.as_ref().unwrap();
            assert!(saved.matches(&a));
            assert_eq!(l.targets.len(), 3);
            assert!(
                l.targets
                    .iter()
                    .all(|t| !t.fan.name.contains("OPT") && t.sample.applied >= 40)
            );
            let cpu = l.targets[0].sample;
            assert_eq!(cpu.gpu_status, Ready);
            assert_eq!(cpu.raw, 53.);
            for t in &l.targets[1..] {
                assert_eq!(t.sample.gpu_status, status);
                if status == CpuOnly {
                    assert_eq!(l.source(t.group), "CPU temperature");
                    assert_eq!(t.sample.raw, cpu.raw);
                } else {
                    assert_eq!(l.source(t.group), "Hotter of CPU / GPU");
                    assert_eq!(t.sample.raw, 67.);
                }
                assert!(!a.groups.controllers[t.group].reading.guard);
            }
        }
        assert_eq!(saved, Plan::read(&dir).unwrap());
        a.stop();
        for name in ["resume.json", "session.txt"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn saved_high_speed_fans_pass_preview_and_startup_with_separate_pump() {
        let dir = std::env::temp_dir().join(format!("rflow-plateau-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut a = connect("--saved-plateau", &dir);
        let link = a.link.as_ref().unwrap();
        assert!(link.automatic && link.reads >= 32 && link.protected_pump && link.armed);
        assert_eq!(link.targets.len(), 3);
        assert!(
            link.targets
                .iter()
                .all(|t| !t.fan.name.contains("OPT") && t.sample.applied >= 40)
        );
        a.stop();
        assert!(a.hub.live.risks.contains("CPU_OPT"));
        // The same dashboard must allow an explicit manual session too.
        a.modal = Modal::Devices;
        a.scan = Some(link::Scan::fixture("--saved-plateau"));
        until(&mut a, |a| a.scan.as_ref().is_some_and(|s| s.ready));
        for n in [0, 2, 3] {
            a.action(Action::Fan(n));
        }
        a.action(Action::Monitor);
        until(&mut a, |a| a.link.as_ref().is_some_and(|l| l.reads >= 12));
        assert!(a.link.as_ref().unwrap().can_arm());
        a.action(Action::Confirm);
        a.action(Action::Arm);
        until(&mut a, |a| a.active() && a.applied > 0);
        assert!(a.active() && a.link.as_ref().unwrap().targets.len() == 3);
        a.stop();
        for name in ["resume.json", "session.txt"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn single_manual_fan_saves_its_profile_and_approved_curve_together() {
        let dir = std::env::temp_dir().join(format!("rflow-profile-save-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut a = App::new();
        a.startup.test_dir = Some(dir.clone());
        plan(&mut a, &dir, false);
        let mut scan = link::Scan::fixture("--saved-normal");
        while !scan.ready {
            scan.poll().unwrap();
            thread::sleep(Duration::from_millis(10));
        }
        a.link = Some(scan.open(0).unwrap());
        until(&mut a, |a| a.link.as_ref().is_some_and(|l| l.can_arm()));
        a.action(Action::Confirm);
        a.action(Action::Arm);
        until(&mut a, |a| a.active() && a.can_edit());
        let plan = Plan::Fans(crate::startup::Selection::capture(&a).unwrap());
        fs::write(dir.join("resume.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
        a.startup.approved = Some(plan);
        let old = a.profiles;
        a.action(Action::Preset(usize::from(
            a.curve() == rflow::Curve::preset(0),
        )));
        assert!(a.dirty() && a.startup.checkbox(&a).0);
        a.action(Action::Save);
        until(&mut a, |a| a.startup.job.is_none());
        let profiles: rflow::Profiles =
            serde_json::from_slice(&fs::read(dir.join("profiles.json")).unwrap()).unwrap();
        assert_ne!(old, profiles);
        assert_eq!(profiles, a.profiles);
        assert!(Plan::read(&dir).unwrap().matches(&a));
        assert!(!a.dirty() && a.active());
        a.stop();
        for name in ["resume.json", "profiles.json"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn manual_save_links_only_the_same_fans_and_reconciles_older_curves() {
        let dir = std::env::temp_dir().join(format!("rflow-manual-save-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut a = App::new();
        a.startup.test_dir = Some(dir.clone());
        let original = plan(&mut a, &dir, true);
        a.scan = Some(link::Scan::fixture("--saved-normal"));
        a.modal = Modal::Devices;
        until(&mut a, |a| a.scan.as_ref().is_some_and(|s| s.ready));
        a.groups.picks = vec![(3, 2), (0, 0), (2, 2)];
        a.groups.sources.set(2, true);
        a.action(Action::Monitor);
        until(&mut a, |a| a.link.as_ref().is_some_and(|l| l.can_arm()));
        assert!(!a.startup.linked(&a)); // preview grants no permission
        a.action(Action::Confirm);
        a.action(Action::Arm);
        until(&mut a, |a| a.active() && a.can_edit());
        assert!(!a.dirty() && a.startup.checkbox(&a).0 && a.startup.needs_sync(&a));
        a.action(Action::Save);
        until(&mut a, |a| a.startup.job.is_none());
        let saved = Plan::read(&dir).unwrap();
        assert_ne!(original, saved);
        assert!(saved.linked(&a) && saved.curves_match(&a) && !a.startup.needs_sync(&a));
        assert!(!can_recover(&a)); // Saving a manual session never arms automatic recovery.
        a.action(Action::Preset(2));
        a.action(Action::Smoothing(true));
        a.action(Action::Slider(0));
        a.adjust(1, 0);
        assert!(a.startup.checkbox(&a).0 && a.dirty());
        a.link.as_mut().unwrap().protected_pump = false;
        a.action(Action::Save);
        assert!(a.startup.job.is_none() && a.dirty() && a.message.contains("CPU_OPT"));
        assert_eq!(Plan::read(&dir).unwrap(), saved);
        a.link.as_mut().unwrap().protected_pump = true;
        a.action(Action::Save);
        until(&mut a, |a| a.startup.job.is_none());
        let data: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("groups.json")).unwrap()).unwrap();
        let protected = serde_json::to_value(Plan::read(&dir).unwrap()).unwrap();
        assert_eq!(data["curves"][2], serde_json::to_value(a.curve()).unwrap());
        assert_eq!(data["sources"][2], true);
        for i in [1, 2] {
            assert_eq!(protected["members"][i]["curve"], data["curves"][2]);
        }
        assert_eq!(protected["members"][0]["curve"], data["curves"][0]);
        assert_eq!(protected["sources"], data["sources"]);
        assert!(!a.dirty() && a.startup.checkbox(&a).0);
        for mode in [Mode::Monitor, Mode::Off] {
            a.startup.mode = mode;
            assert!(!a.startup.linked(&a));
        }
        a.startup.mode = Mode::Cpu;
        a.link.as_mut().unwrap().sources.set(2, false);
        assert!(!a.startup.linked(&a));
        a.link.as_mut().unwrap().sources.set(2, true);
        a.link.as_mut().unwrap().targets[0].group = 1;
        assert!(!a.startup.linked(&a));
        a.link.as_mut().unwrap().targets[0].group = 2;
        a.link.as_mut().unwrap().targets[0].fan.name = crate::startup::OPT.into();
        assert!(!a.startup.linked(&a));
        a.stop();
        for name in ["resume.json", "groups.json"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "RFLOW_LONG_CALIBRATION=1 tests the Windows guard and startup save with a simulated CPU fan"]
    fn calibrated_cpu_limit_survives_explicit_startup_save_and_keeps_the_pump_out() {
        if std::env::var_os("RFLOW_LONG_CALIBRATION").is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("rflow-calibration-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut a = connect("--saved-calibration", &dir);
        a.startup.test_dir = Some(dir.clone());
        let saved = Plan::read(&dir).unwrap();
        let start = Instant::now();
        a.action(Action::Calibrate);
        assert_eq!(a.test_mask, 7);
        a.action(Action::Include(1));
        a.action(Action::Include(2));
        while !a.ready_for_test() {
            assert!(start.elapsed() < Duration::from_secs(30));
            thread::sleep(Duration::from_millis(300));
            a.tick();
        }
        a.action(Action::StartCalibration);
        while !a.test_finished() {
            thread::sleep(Duration::from_millis(500));
            a.tick();
            assert!(
                a.active() && start.elapsed() < Duration::from_secs(80),
                "{}",
                a.message
            );
        }
        a.action(Action::Cancel);
        assert!(a.startup.needs_sync(&a) && a.startup.checkbox(&a).0);
        assert_eq!(a.minimum(), 30);
        assert_eq!(Plan::read(&dir).unwrap(), saved);
        for i in [0, 1] {
            a.action(Action::Point(i));
            a.adjust(0, -50);
        }
        assert_eq!(a.curve().points[0], [30, 30]);
        a.action(Action::Save);
        until(&mut a, can_recover);
        let Plan::Fans(next) = Plan::read(&dir).unwrap() else {
            panic!()
        };
        let limits = next.limits();
        assert_eq!(limits.len(), 1);
        assert_eq!(limits[0].0, FAN);
        assert_eq!(limits[0].1.minimum(), 30);
        assert!(next.curves_match(&a.groups));
        assert!(!a.startup.needs_sync(&a));
        until(&mut a, |a| a.applied < 40);
        assert!(a.active() && a.applied >= 30 && a.rpm >= 500);
        a.stop();
        for name in ["resume.json", "session.txt", "groups.json"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn editing_saved_fans_keeps_the_guard_and_only_explicit_saves_change_resume() {
        let dir = std::env::temp_dir().join(format!("rflow-edits-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut a = connect("--saved-normal", &dir);
        a.startup.test_dir = Some(dir.clone());
        let before = Plan::read(&dir).unwrap();
        let cpu = a.curve();
        a.action(Action::Focus(1));
        a.action(Action::Preset(2));
        let next = a.curve();
        a.action(Action::Focus(2));
        assert_eq!(a.curve(), next);
        assert!(a.saving_automatic() && !can_recover(&a) && a.update_blocker().is_some());
        assert_eq!(a.groups.curve(0), cpu);
        assert_eq!(Plan::read(&dir).unwrap(), before);
        a.action(Action::Revert);
        assert!(can_recover(&a) && !a.dirty());
        a.action(Action::Preset(2));
        let next_plan = Plan::Fans(crate::startup::Selection::capture(&a).unwrap());
        assert_ne!(before, next_plan);
        assert!(a.startup.checkbox(&a).0 && a.startup.needs_sync(&a));
        // Deny the second write. The local file must return to its original
        // contents and the session must retain its live, unsaved edits.
        let local = dir.join("groups.json");
        fs::write(&local, b"old layout").unwrap();
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
        let blocked = fs::File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join("resume.json"))
            .unwrap();
        a.action(Action::Save);
        assert!(a.startup.job.is_some() && !a.can_edit());
        a.action(Action::Save);
        until(&mut a, |a| a.startup.job.is_none());
        assert!(a.saving_automatic() && a.dirty() && !a.resumable() && a.active());
        assert_eq!(fs::read(&local).unwrap(), b"old layout");
        assert_eq!(Plan::read(&dir).unwrap(), before);
        drop(blocked);
        a.action(Action::Save);
        until(&mut a, can_recover);
        assert!(!a.startup.needs_sync(&a));
        assert_eq!(Plan::read(&dir).unwrap(), next_plan);
        let data: serde_json::Value = serde_json::from_slice(&fs::read(local).unwrap()).unwrap();
        assert_eq!(data["curves"][2], serde_json::to_value(next).unwrap());
        assert_eq!(data["curves"][0], serde_json::to_value(cpu).unwrap());
        assert_eq!(data["assignments"].as_array().unwrap().len(), 3);
        assert!(a.startup.checkbox(&a).0 && !a.dirty() && a.update_blocker().is_none());
        assert_eq!(
            a.startup.approved.as_ref(),
            Some(&Plan::read(&dir).unwrap())
        );
        let reads = a.link.as_ref().unwrap().reads;
        until(&mut a, |a| {
            a.link.as_ref().is_some_and(|l| l.reads >= reads + 3)
        });
        let fan = &a.link.as_ref().unwrap().targets;
        assert!(fan[1].sample.applied < fan[0].sample.applied);
        assert_eq!(fan[1].sample.applied, fan[2].sample.applied);
        assert_eq!(fan.len(), 3);
        assert!(fan.iter().all(|t| !t.fan.name.contains("OPT")));
        a.action(Action::Preset(0));
        a.action(Action::Revert);
        assert_eq!(a.curve(), next);
        assert!(can_recover(&a));
        a.stop();
        for name in ["resume.json", "session.txt", "groups.json"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn sleeping_dashboard_keeps_the_approved_speed_guard_and_wakes_for_recovery() {
        let dir = std::env::temp_dir().join(format!("rflow-wake-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        for mode in ["--saved-low", "--saved-timeout"] {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut a = connect_with_wake(
                mode,
                &dir,
                Some(std::sync::Arc::new(move || {
                    let _ = tx.send(());
                })),
            );
            // 300 RPM passes the generic worker threshold but fails the
            // approved X870 CPU_FAN minimum on the first independent tick.
            assert!(a.can_park());
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(a.control_ended());
            a.refresh();
            assert!(!a.active() && !a.can_park());
            if mode == "--saved-low" {
                assert!(a.modal == Modal::Error && a.message.contains("CPU_FAN speed"));
                assert!(!a.startup.retry_pending());
            } else {
                assert!(a.modal == Modal::None && a.startup.retry_pending());
                a.action(Action::Disconnect);
                assert!(a.can_park());
            }
        }
        for name in ["resume.json", "session.txt"] {
            fs::remove_file(dir.join(name)).unwrap();
        }
        fs::remove_dir(dir).unwrap();
    }

    fn recheck(a: &mut App, dir: &Path) -> Result<()> {
        for _ in 0..200 {
            let phase = std::mem::take(&mut a.startup.recovery.phase);
            advance(
                a,
                phase,
                |a| {
                    assert!(a.startup.can_start(a));
                    let p = Plan::read(dir)?;
                    assert_eq!(Some(&p), a.startup.approved.as_ref());
                    p.check(a)?;
                    Ok((dir.to_owned(), p))
                },
                |_| Ok(link::Scan::fixture("--saved-normal")),
            )?;
            if a.link.is_some() {
                assert!(!a.active());
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("no response from mock");
    }

    #[test]
    #[ignore = "Requires the isolated Rust mock worker"]
    fn timeout_and_sleep_restore_and_recheck_only_the_approved_group() {
        let dir = std::env::temp_dir().join(format!("rflow-recovery-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut a = connect("--saved-timeout", &dir);
        until(&mut a, |a| a.link.is_none());
        assert!(
            a.startup.retry_pending() && a.modal == Modal::None,
            "{}",
            a.message
        );
        assert!(a.last_fault.as_ref().unwrap().contains(worker::HEARTBEAT));
        poll(&mut a);
        assert!(matches!(a.startup.recovery.phase, Phase::Waiting { .. }));
        recheck(&mut a, &dir).unwrap();
        until(&mut a, |a| a.link.as_ref().unwrap().reads >= 12);
        assert!(!a.active());
        let guard = a.startup.guard.as_mut().unwrap();
        let link = a.link.as_mut().unwrap();
        link.targets[1].sample.raw = 85.;
        assert!(!guard.ready_to_take_over(link));
        link.targets[1].sample.raw = 50.;
        for _ in 1..worker::READS {
            assert!(!guard.ready_to_take_over(link));
        }
        assert!(guard.ready_to_take_over(link));
        until(&mut a, can_recover);
        assert!(a.last_fault.is_none());
        let l = a.link.as_ref().unwrap();
        assert!(
            l.protected_pump
                && l.targets.len() == 3
                && l.targets.iter().all(|t| t.fan.name != crate::startup::OPT)
        );
        assert_eq!(l.targets[1].group, l.targets[2].group);
        suspend(&mut a);
        assert!(a.link.is_none() && matches!(a.startup.recovery.phase, Phase::Sleeping));
        poll(&mut a);
        assert!(matches!(a.startup.recovery.phase, Phase::Sleeping));
        wake(&mut a);
        recheck(&mut a, &dir).unwrap();
        until(&mut a, can_recover);
        a.stop();
        wake(&mut a);
        assert!(!a.startup.retry_pending() && a.link.is_none());
        for mode in ["--saved-pump", "--saved-stall", "--saved-unrestored"] {
            let mut a = connect(mode, &dir);
            until(&mut a, |a| a.link.is_none());
            assert!(
                !a.startup.retry_pending() && a.modal == Modal::Error,
                "{mode}"
            );
        }
        let mut a = connect("--saved-normal", &dir);
        suspend(&mut a);
        wake(&mut a);
        recheck(&mut a, &dir).unwrap();
        fs::remove_file(dir.join("resume.json")).unwrap();
        until(&mut a, |a| a.link.is_none());
        assert!(!a.startup.retry_pending() && a.message.contains("changed during recovery"));
        fs::remove_file(dir.join("session.txt")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
