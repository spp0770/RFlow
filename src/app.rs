use crate::{
    guide::{Command, FINAL_STEP, Review},
    link::{self, Link},
    paint::{Box2, Pos, inside},
    profile,
};
use rflow::{CHANNELS, Controller, Curve, LIMITS, Profiles, Reading};
use std::time::Instant;

pub use crate::layout::{HEIGHT, Layout, WIDTH};
// Dashboard, live sensors and read-only previews. Once verified, the
// controller has its own deadline and never waits on the UI.
pub const REFRESH_MS: u32 = 1000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Calibrate,
    Include(usize),
    StartCalibration,
    Guide(Command),
    Updates,
    CheckUpdates,
    InstallUpdate,
    RestartUpdated,
    OpenRelease,
    Point(usize),
    Slider(usize),
    Info(usize),
    Smoothing(bool),
    Preset(usize),
    Pick,
    Channel(usize),
    Save,
    Revert,
    Connect,
    Cancel,
    Fan(usize),
    GroupMenu(usize),
    Assign(usize),
    Focus(usize),
    #[cfg(windows)]
    SensorSetup,
    Source(usize, bool),
    #[cfg(windows)]
    LoadFans,
    Page(usize),
    Monitor,
    #[cfg(windows)]
    Access(crate::access::Request),
    #[cfg(windows)]
    Startup,
    #[cfg(windows)]
    LoadStartup,
    #[cfg(windows)]
    ResumeSaved,
    Go(crate::hub::Nav),
    Disconnect,
    Confirm,
    Arm,
    Nothing,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Modal {
    Calibration,
    None,
    Guide,
    Updates,
    Headers,
    Devices,
    Arm,
    Error,
}

#[derive(Default)]
pub struct Machine {
    #[cfg(windows)]
    pub probe: crate::access::Probe,
    pub board: String,
    pub cpu: String,
    pub driver: String,
    pub admin: bool,
    pub installed: bool,
}
impl Machine {
    pub fn ready(&self) -> bool {
        #[cfg(windows)]
        if self.probe != crate::access::Probe::Ready {
            return false;
        }
        self.admin && !self.driver.is_empty() && self.installed
    }
    pub fn limited(&self) -> bool {
        #[cfg(windows)]
        {
            self.probe != crate::access::Probe::Ready || link::legacy()
        }
        #[cfg(target_os = "linux")]
        {
            false
        }
    }
}

pub struct App {
    #[cfg(windows)]
    pub access: crate::access::State,
    pub guide: crate::guide::Guide,
    pub updates: crate::updates::State,
    #[cfg(windows)]
    pub startup: crate::startup::State,
    pub profiles: Profiles,
    pub(crate) saved: Profiles,
    pub message: String,
    pub machine: Machine,
    pub hub: crate::hub::Hub,
    pub ctl: Controller,
    pub latest: Option<Reading>,
    pub modal: Modal,
    pub test_mask: u8,
    pub testing: bool,
    pub link: Option<Link>,
    control: Option<crate::control::Session>,
    pub wake: Option<crate::control::Wake>,
    pub last_fault: Option<String>,
    pub scan: Option<link::Scan>,
    pub fan: Option<usize>,
    pub groups: crate::groups::Groups,
    pub page: usize,
    pub rpm: u32,
    pub applied: u8,
    pub drag: Action,
    pub selected: Action,
    pub smoothing: bool,
    stream_status: (bool, bool, bool),
    pub hover: Action,
    pub zones: Vec<(Box2, Action)>,
    pub layout: Layout,
    last: Instant,
}

impl App {
    pub fn new() -> Self {
        let saved = profile::load();
        let msg = if saved.is_err() {
            "Invalid settings. Using the Quiet preset."
        } else {
            ""
        };
        let saved = saved.unwrap_or_default();
        Self {
            #[cfg(windows)]
            access: Default::default(),
            guide: Default::default(),
            updates: Default::default(),
            #[cfg(windows)]
            startup: Default::default(),
            saved,
            profiles: saved,
            message: msg.into(),
            machine: Machine::default(),
            hub: Default::default(),
            ctl: Controller::default(),
            latest: None,
            modal: Modal::None,
            test_mask: 0,
            testing: false,
            link: None,
            control: None,
            wake: None,
            last_fault: None,
            scan: None,
            fan: None,
            groups: crate::groups::Groups::new(saved.curves[saved.selected]),
            page: 0,
            rpm: 0,
            applied: 0,
            drag: Action::Nothing,
            selected: Action::Nothing,
            smoothing: false,
            stream_status: (false, false, false),
            hover: Action::Nothing,
            zones: Vec::new(),
            layout: Layout::default(),
            last: Instant::now(),
        }
    }
    pub fn initialize(&mut self, interactive: bool) {
        self.machine = crate::machine();
        self.hub.init(self.machine.limited());
        self.guide = crate::guide::Guide::load();
        self.offer_guide(interactive);
    }
    pub(crate) fn offer_guide(&mut self, interactive: bool) {
        if interactive && self.guide.first_run() {
            self.action(Action::Guide(Command::Open));
        }
    }
    pub fn guide_available(&self) -> bool {
        #[cfg(windows)]
        if self.startup.job.is_some()
            || self.startup.guard.is_some()
            || self.startup.retry_pending()
            || self.access.busy()
        {
            return false;
        }
        self.modal == Modal::None
            && self.link.is_none()
            && self.scan.is_none()
            && !self.updates.installing()
    }

    // Both the buttons and the action handler use these checks. The live
    // controller can keep running through an install, never through a relaunch.
    pub fn update_blocker(&self) -> Option<&'static str> {
        if self.dirty() {
            return Some("Save or revert your changes on the Fan curve tab first.");
        }
        if self.scan.is_some() {
            return Some("Finish the hardware scan first.");
        }
        #[cfg(windows)]
        {
            if self.startup.job.is_some() {
                return Some("Wait for Windows startup settings to finish saving.");
            }
            if self.startup.retry_pending() || self.startup.guard.is_some() && !self.active() {
                return Some("Wait for the startup fan checks to finish.");
            }
            if self.access.busy() || self.access.page.is_some() || self.access.reopened {
                return Some("Finish sensor setup first.");
            }
        }
        if self.active() && self.control.is_none() {
            return Some("Wait for the fan response check to finish.");
        }
        #[cfg(windows)]
        if self.startup.guard.is_some()
            && self.startup.mode == crate::startup::Mode::Cpu
            && !self.resumable()
        {
            return Some("Review your Windows startup settings before updating.");
        }
        None
    }

    pub fn resumable(&self) -> bool {
        #[cfg(windows)]
        {
            self.startup
                .guard
                .as_ref()
                .is_some_and(|guard| guard.can_resume(self))
        }
        #[cfg(target_os = "linux")]
        {
            false
        }
    }

    pub fn restart_blocker(&self) -> Option<&'static str> {
        self.update_blocker()
    }

    fn restart_updated(&mut self) {
        if self.updates.busy()
            || self.updates.reopening
            || !matches!(self.modal, Modal::None | Modal::Updates)
            || self.restart_blocker().is_some()
        {
            return;
        }
        let resume = self.resumable();
        #[cfg(windows)]
        if resume
            && !self
                .startup
                .guard
                .as_ref()
                .is_some_and(|guard| guard.check_restart(self))
        {
            self.updates
                .restart_error("Startup settings changed. Restore & stop before restarting.");
            self.modal = Modal::Updates;
            return;
        }
        // Verify the exact replacement while the original controller still
        // owns the fan. Do not start a child unless STOP was acknowledged.
        let plan = match self.updates.prepare_restart(resume) {
            Ok(plan) => plan,
            Err(error) => {
                self.updates.restart_error(error);
                self.modal = Modal::Updates;
                return;
            }
        };
        if self.link.is_some() {
            self.stop();
            if self.modal == Modal::Error {
                return;
            }
        }
        self.modal = Modal::Updates;
        self.zones.clear();
        self.updates.reopen(plan);
    }

    pub fn can_view_release(&self) -> bool {
        self.updates.available()
            && !self.updates.startup_only()
            && !self.updates.busy()
            && !(cfg!(windows) && self.machine.admin)
    }
    pub fn editing(&self) -> bool {
        self.hub.tab == crate::hub::Tab::Curves && self.modal == Modal::None
    }
    pub fn can_edit(&self) -> bool {
        if self.driver_only() || self.testing {
            return false;
        }
        #[cfg(windows)]
        if self.startup.job.is_some()
            || self.startup.retry_pending()
            || self.startup.guard.is_some() && self.control.is_none()
        {
            return false;
        }
        !self.updates.installing()
            && (!self.active() || self.control.as_ref().is_some_and(|s| !s.ended()))
    }
    fn publish_curve(&self) {
        if let (Some(control), Some(link)) = (&self.control, &self.link) {
            control.edit(link, &self.groups, self.curve());
        }
    }
    #[cfg(windows)]
    pub fn saving_automatic(&self) -> bool {
        self.startup.linked(self)
            && self.startup.guard.is_some()
            && self.link.as_ref().is_some_and(|l| l.automatic)
    }
    pub fn header(&self) -> &str {
        self.link
            .as_ref()
            .map_or(CHANNELS[self.profiles.selected], |l| {
                l.targets[self.groups.focus].fan.name.as_str()
            })
    }
    pub fn minimum(&self) -> u8 {
        self.link.as_ref().map_or(rflow::MIN_DUTY, |l| {
            l.group_minimum(l.targets[self.groups.focus].group)
        })
    }
    pub fn driver_only(&self) -> bool {
        self.link.as_ref().is_some_and(|l| {
            let focused = &l.targets[self.groups.focus];
            focused.sample.driver_auto
                && l.targets
                    .iter()
                    .all(|t| t.group != focused.group || t.sample.driver_auto)
        })
    }
    pub fn curve(&self) -> Curve {
        if let Some(slot) = self.slot() {
            return self.groups.curve(slot).bounded(self.minimum());
        }
        self.profiles.curves[self.profiles.selected].bounded(self.minimum())
    }
    pub fn slot(&self) -> Option<usize> {
        self.link
            .as_ref()
            .filter(|l| l.grouped())
            .map(|l| l.targets[self.groups.focus].group)
    }
    fn edit_curve(&mut self) -> &mut Curve {
        let min = self.minimum();
        let curve = if let Some(slot) = self.slot() {
            self.groups.edit(slot)
        } else {
            &mut self.profiles.curves[self.profiles.selected]
        };
        *curve = curve.bounded(min);
        curve
    }
    fn focused_reading(&mut self) {
        if let Some(link) = &self.link
            && link.reads > 0
        {
            let t = &link.targets[self.groups.focus];
            self.latest = Some(self.groups.controllers[t.group].reading);
            self.rpm = t.sample.rpm;
            self.applied = t.sample.applied;
        }
    }
    pub fn dirty(&self) -> bool {
        self.profiles != self.saved || self.groups.dirty()
    }
    pub fn active(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.armed)
    }
    pub fn candidates(&self) -> u8 {
        let Some(link) = self.link.as_ref().filter(|l| l.armed && !l.handed_off()) else {
            return 0;
        };
        if !self.control.as_ref().is_some_and(|s| !s.ended()) || self.updates.installing() {
            return 0;
        }
        #[cfg(windows)]
        if self.startup.job.is_some()
            || self.startup.guard.is_some() && !link.automatic
            || self.startup.previous_curve(self).is_some()
        {
            return 0;
        }
        let mut mask = 0;
        for (i, t) in link.targets.iter().enumerate() {
            if t.role.is_some()
                && t.fan.writable()
                && !t.fan.gpu
                && t.sample.applied > 0
                && !self.hub.live.risks.contains(&t.fan.name)
            {
                mask |= 1 << i;
            }
        }
        mask
    }
    pub fn ready_for_test(&self) -> bool {
        self.test_mask != 0
            && self.test_mask & !self.candidates() == 0
            && self.link.as_ref().is_some_and(|l| {
                l.gpu_status() == crate::worker::GpuStatus::Ready
                    && l.targets.iter().all(|t| {
                        t.sample.raw < 68.
                            && t.sample.applied <= 60
                            && matches!(
                                t.sample.cal.stage,
                                crate::worker::calibration::Stage::Idle
                                    | crate::worker::calibration::Stage::Revoked
                            )
                    })
            })
    }
    pub fn test_finished(&self) -> bool {
        use crate::worker::calibration::Stage;
        self.testing
            && self.link.as_ref().is_some_and(|l| {
                l.targets.iter().enumerate().all(|(i, t)| {
                    self.test_mask & (1 << i) == 0
                        || matches!(
                            t.sample.cal.stage,
                            Stage::Done | Stage::Interrupted | Stage::Unchanged | Stage::Revoked
                        )
                })
            })
    }
    pub fn reset_pointer(&mut self) {
        self.drag = Action::Nothing;
        self.hover = Action::Nothing;
    }
    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return;
        }
        let next = Layout::new(w, h);
        if self.layout != next {
            self.layout = next;
            self.reset_pointer();
            self.zones.clear();
        }
    }
    pub fn press(&mut self, p: Pos) -> Action {
        let act = self.hit(p);
        self.action(act);
        if matches!(act, Action::Slider(_)) {
            self.drag_to(p);
        }
        act
    }
    pub fn motion(&mut self, p: Pos) -> bool {
        let previous = self.hover;
        self.hover = self.hit(p);
        self.drag_to(p);
        previous != self.hover || self.drag != Action::Nothing
    }
    pub fn hit(&self, p: Pos) -> Action {
        self.zones
            .iter()
            .rev()
            .find(|(b, _)| inside(*b, p))
            .map_or(Action::Nothing, |v| v.1)
    }
    // Only follow an enabled pager on the current screen. Scrolling over
    // the editor must never adjust a curve or change the selected hardware.
    pub fn turn_page(&mut self, forward: bool) -> bool {
        use crate::hub::Nav;
        if self.modal != Modal::None || self.drag != Action::Nothing {
            return false;
        }
        let next = self.zones.iter().find_map(|(_, action)| {
            let (page, current) = match *action {
                Action::Go(Nav::LivePage(k, p)) => (p, *self.hub.pages.get(k)?),
                _ => return None,
            };
            (page != current && (page > current) == forward).then_some(*action)
        });
        if let Some(action) = next {
            self.action(action);
            self.zones.clear();
            return true;
        }
        false
    }
    pub fn restart(&mut self) {
        self.ctl = Controller::default();
        self.latest = None;
        self.rpm = 0;
        self.applied = 0;
        self.smoothing = false;
    }
    // Only the established control loop is independent. Preview reads,
    // startup, retries and asynchronous tasks still need their heartbeat.
    pub fn can_park(&self) -> bool {
        #[cfg(windows)]
        if self.startup.retry_pending()
            || self.startup.job.is_some()
            || self.access.busy()
            || self.access.reopened
        {
            return false;
        }
        self.modal != Modal::Error
            && !self.updates.busy()
            && !self.updates.reopening
            && self.scan.is_none()
            && !matches!(self.guide.review, Review::Scanning(_) | Review::Preview(_))
            && (self.link.is_none() || self.wake.is_some() && self.control.is_some())
            && self.hub.live.parked()
    }

    pub fn control_ended(&self) -> bool {
        self.control
            .as_ref()
            .is_some_and(crate::control::Session::ended)
    }

    // Read the latest published frame for hover or restore. Never send
    // an extra READ/SET or advance a preview on a mouse event.
    pub fn sync_control(&mut self) {
        if self.control.is_some() {
            self.update_curve();
        }
    }

    // Poll workers on every heartbeat, but skip painting an idle editor.
    pub fn refresh(&mut self) -> bool {
        use crate::hub::Tab;
        let updating = self.scan.as_ref().is_some_and(|s| !s.ready)
            || matches!(self.guide.review, Review::Scanning(_) | Review::Preview(_));
        let controlling = self.active();
        let modal = self.modal;
        #[cfg(windows)]
        let updating = updating
            || self.access.busy()
            || self.startup.job.is_some()
            || self.startup.retry_pending();
        self.tick();
        let update_finished = self.updates.poll();
        if self.updates.take_restart() {
            self.restart_updated();
        } else if update_finished
            && self.updates.installed()
            && self.updates.failed()
            && self.modal == Modal::None
        {
            self.modal = Modal::Updates;
        }
        let l = &self.hub.live;
        let status = (l.ready(), l.stale(), !l.error.is_empty());
        let changed = self.stream_status != status;
        self.stream_status = status;
        updating
            || update_finished
            || changed
            || self.active() != controlling
            || self.modal != modal
            || self.modal == Modal::Guide && self.guide.step == 0
            || self.modal == Modal::Arm
            || self.modal == Modal::Calibration
            || self.modal == Modal::None
                && (self.hub.tab == Tab::Live
                    || (self.hub.tab == Tab::Curves && self.link.is_some()))
    }
    pub fn tick(&mut self) {
        #[cfg(windows)]
        crate::access::poll(self);
        #[cfg(windows)]
        crate::startup::poll(self);
        self.hub.live.poll(self.link.as_ref());
        if self.modal == Modal::Guide && self.guide.step == FINAL_STEP {
            self.guide.poll(&mut self.hub.live);
        }
        self.update_curve();
    }
    fn update_curve(&mut self) {
        if let Some(scan) = self.scan.as_mut() {
            if let Err(e) = scan.poll() {
                self.scan = None;
                self.error(e);
            } else if scan.ready {
                for f in &mut scan.fans {
                    self.hub.live.risks.protect(f);
                }
            }
            return;
        }
        if self.link.is_none() {
            return;
        }
        if let Err(e) = self.live_tick() {
            self.finish(Some(e));
        }
    }
    fn live_tick(&mut self) -> Result<(), String> {
        let curve = self.curve();
        let link = self.link.as_mut().unwrap();
        let next = if let Some(control) = &self.control {
            control
                .poll(link, &mut self.groups, &mut self.ctl)?
                .then(|| link.targets[0].sample)
        } else {
            link.poll()?
        };
        self.hub.live.risks.check(link)?;
        let Some(s) = next else { return Ok(()) };
        #[cfg(windows)]
        if self.control.is_none()
            && let Some(guard) = &mut self.startup.guard
        {
            if link.automatic {
                guard.update_set(link, &mut self.groups)?;
            } else {
                guard.update(link, &s, curve, &mut self.ctl)?;
            }
        }
        if self.control.is_some() {
            if link.grouped() {
                self.focused_reading();
            } else {
                self.rpm = s.rpm;
                self.applied = s.applied;
                self.latest = Some(self.ctl.reading);
            }
            return Ok(());
        }
        let dt = if link.first_controller_tick() {
            REFRESH_MS as f32 / 1000.
        } else {
            self.last.elapsed().as_secs_f32()
        };
        self.last = Instant::now();
        let grouped = link.grouped();
        let ready = link.acknowledged();
        #[cfg(windows)]
        let ready = ready
            && self
                .startup
                .guard
                .as_ref()
                .is_none_or(|guard| guard.verified());
        if grouped {
            self.groups.tick(link, dt)?;
        } else {
            self.rpm = s.rpm;
            self.applied = s.applied;
            let r = self.ctl.tick_with_margin(&curve, s.raw, dt, s.margin())?;
            link.request(r.duty.max(f32::from(link.targets[0].minimum())))?;
            self.latest = Some(r);
        }
        if ready {
            self.control = Some(crate::control::Session::start(
                link,
                &self.groups,
                &self.ctl,
                curve,
                self.last,
                self.wake.clone(),
                #[cfg(windows)]
                self.startup.guard.clone(),
            )?);
            #[cfg(windows)]
            self.startup.control_verified();
            self.last_fault = None;
        }
        if grouped {
            self.focused_reading();
        }
        Ok(())
    }
    pub fn stop(&mut self) {
        #[cfg(windows)]
        {
            if self.startup.retry_pending() {
                self.message = "Automatic retry canceled. Fans stay on automatic.".into();
                self.zones.clear();
            }
            self.startup.cancel_retry();
        }
        self.finish(None)
    }
    fn finish(&mut self, mut fault: Option<String>) {
        self.testing = false;
        self.test_mask = 0;
        if self.scan.take().is_some() {
            self.modal = Modal::None;
        }
        #[cfg(windows)]
        let eligible =
            fault.is_some() && self.control.is_some() && crate::startup::can_recover(self);
        let Some(link) = self.link.take() else { return };
        self.modal = Modal::None;
        self.message.clear();
        let was_active = link.armed;
        let session_kind = if !was_active {
            "preview"
        } else {
            #[cfg(windows)]
            let startup = self.startup.guard.is_some();
            #[cfg(target_os = "linux")]
            let startup = false;
            if startup { "windows_startup" } else { "manual" }
        };
        let count = link.targets.len();
        let mut summary = Vec::new();
        if was_active || fault.is_some() {
            for t in &link.targets {
                summary.push(serde_json::json!({
                    "fan": t.fan.name,
                    "temperature_c": t.sample.raw,
                    "rpm": t.sample.rpm,
                    "applied_percent": t.sample.applied
                }));
            }
        }
        let result = if let Some(session) = self.control.take() {
            let (reason, restored) = session.finish();
            // A concurrent UI-side veto (for example a suspected pump)
            // always wins over a retriable worker error.
            if fault.as_deref().is_none_or(|e| e == crate::control::FAILED) {
                fault = reason.or(fault);
            }
            restored
        } else {
            link.close(&mut fault)
        };
        self.groups.reset();
        #[cfg(windows)]
        if let Some(guard) = self.startup.guard.take() {
            guard.note(&format!(
                "Fan control stopped. {} Firmware restore result {result:?}",
                fault.as_deref().unwrap_or("Stop requested.")
            ));
        }
        self.restart();
        if fault.is_some() || result.is_err() {
            let reason = fault.as_deref().unwrap_or("Fan control stopped.");
            let text = match &result {
                Err(e) => format!("{reason} {e}"),
                Ok(()) if was_active => {
                    let end = if reason.ends_with(['.', '?', '!']) {
                        ""
                    } else {
                        "."
                    };
                    format!("{reason}{end} Original fan settings restored.")
                }
                Ok(()) => reason.to_owned(),
            };
            self.last_fault = Some(format!("Last stop · {text}"));
            #[cfg(windows)]
            let retry = eligible && result.is_ok() && crate::startup::retry(self, reason);
            #[cfg(target_os = "linux")]
            let retry = false;
            let _ = profile::record_fault(&text, &summary, session_kind, retry);
            if retry {
                return;
            }
            #[cfg(windows)]
            self.startup.cancel_retry();
            self.error(text);
        } else if was_active && count > 1 {
            self.message = format!("Original settings restored for {count} fans.");
        } else if was_active {
            self.message = "Original fan setting restored.".into()
        }
    }
    pub(crate) fn error(&mut self, e: String) {
        self.message = e;
        self.modal = Modal::Error;
    }
    pub fn action(&mut self, act: Action) {
        use Action::*;
        self.hover = Nothing;
        if self.updates.restarting() && act != Disconnect {
            return;
        }
        if self.modal == Modal::Calibration {
            match act {
                Disconnect => self.stop(),
                Cancel => {
                    if let Some(control) = &self.control {
                        control.calibrate(0);
                    }
                    self.testing = false;
                    self.test_mask = 0;
                    self.modal = Modal::None;
                }
                Include(i)
                    if !self.testing
                        && i < crate::worker::MAX_FANS
                        && self.candidates() & (1 << i) != 0 =>
                {
                    self.test_mask ^= 1 << i;
                }
                StartCalibration if !self.testing && self.ready_for_test() => {
                    if let Some(control) = &self.control {
                        control.calibrate(self.test_mask);
                        self.testing = true;
                    }
                }
                _ => return,
            }
            self.zones.clear();
            return;
        }
        if act == Calibrate && self.editing() && self.candidates() != 0 {
            self.test_mask = self.candidates();
            self.drag = Nothing;
            self.selected = Nothing;
            self.modal = Modal::Calibration;
            self.message.clear();
            self.zones.clear();
            return;
        }
        #[cfg(windows)]
        if self.startup.retry_pending() {
            match act {
                Cancel | Disconnect => return self.stop(),
                Go(crate::hub::Nav::Tab(_) | crate::hub::Nav::LivePage(_, _)) => {}
                _ => return,
            }
        }
        // Closing the update panel must never cancel a startup check, clear
        // hardware status or dismiss another dialog that replaced it.
        if self.modal == Modal::Updates {
            match act {
                Cancel => self.modal = Modal::None,
                Disconnect if self.link.is_some() => self.stop(),
                CheckUpdates if !self.updates.busy() && !self.updates.installed() => {
                    self.updates.check()
                }
                InstallUpdate if self.updates.can_install() && self.update_blocker().is_none() => {
                    self.updates.install()
                }
                RestartUpdated if self.updates.installed() => self.restart_updated(),
                OpenRelease if self.can_view_release() => self.updates.open_release(),
                _ => return,
            }
            self.zones.clear();
            return;
        }
        if self.modal == Modal::None && matches!(act, Updates | CheckUpdates) {
            self.drag = Nothing;
            self.modal = Modal::Updates;
            if act == CheckUpdates {
                self.updates.check();
            }
            self.zones.clear();
            return;
        }
        if self.modal == Modal::Guide {
            #[cfg(windows)]
            {
                if self.access.page.is_some() {
                    crate::access::handle(self, act);
                    return;
                }
                if act == Guide(Command::Back) && self.guide.step == 0 {
                    crate::access::show(self, crate::access::Origin::Guide);
                    return;
                }
            }
            let cmd = match act {
                Guide(cmd) => cmd,
                Cancel => Command::Skip,
                _ => return,
            };
            self.setup_action(cmd, link::adapter);
            self.zones.clear();
            return;
        }
        #[cfg(windows)]
        if self.startup.guard.is_some() && !self.active() {
            match act {
                Cancel | Disconnect => {
                    self.stop();
                    return;
                }
                Go(_) => {}
                _ => return,
            }
        }
        if self.modal == Modal::Devices && self.groups.menu.is_some() {
            match act {
                Assign(slot) => self.groups.select(slot),
                Cancel => self.groups.menu = None,
                _ => return,
            }
            self.zones.clear();
            return;
        }
        match act {
            Guide(Command::Open) if self.guide_available() => {
                self.drag = Nothing;
                self.selected = Nothing;
                self.guide.open();
                self.modal = Modal::Guide;
                #[cfg(windows)]
                if !link::legacy() {
                    crate::access::show(self, crate::access::Origin::Guide);
                }
                self.zones.clear();
            }
            #[cfg(windows)]
            Access(crate::access::Request::Show) if !link::legacy() && self.guide_available() => {
                crate::access::show(self, crate::access::Origin::Live);
            }
            #[cfg(windows)]
            Go(crate::hub::Nav::Rescan) if self.guide_available() => {
                self.machine = crate::machine();
                self.hub.live.gpu_only = self.machine.limited();
                self.hub.nav(crate::hub::Nav::Rescan)
            }
            #[cfg(windows)]
            ResumeSaved if self.startup.can_start(self) => {
                self.message.clear();
                self.zones.clear();
                if let Err(e) = crate::startup::resume_saved(self) {
                    self.error(e);
                }
            }
            #[cfg(windows)]
            LoadStartup if self.modal == Modal::None && !self.updates.installing() => {
                if let Some((slot, curve)) = self.startup.previous_curve(self) {
                    self.profiles.selected = slot;
                    self.profiles.curves[slot] = curve;
                    self.selected = Nothing;
                    self.restart();
                    self.message = "Earlier CPU_FAN curve loaded. Choose Save profile to keep it or Revert to undo.".into();
                }
            }
            #[cfg(windows)]
            Startup if self.modal == Modal::None && !self.updates.installing() => {
                if let Err(e) = crate::startup::toggle(self) {
                    self.message = e;
                }
            }
            Go(crate::hub::Nav::Rescan) if self.link.is_some() => {}
            Go(nav) if self.modal == Modal::None => {
                self.drag = Nothing;
                self.selected = Nothing;
                self.hub.nav(nav);
            }
            Cancel if self.modal == Modal::None => {}
            Cancel => {
                self.scan = None;
                self.modal = Modal::None;
                self.message.clear();
            }
            Disconnect => self.stop(),
            Pick if self.link.is_none() => self.modal = Modal::Headers,
            Channel(j) if self.link.is_none() => {
                self.profiles.selected = j;
                self.selected = Nothing;
                self.modal = Modal::None;
                self.message.clear();
                self.restart();
            }
            #[cfg(windows)]
            Save if self.can_edit() && self.startup.linked(self) => {
                if let Err(e) = crate::startup::save_curves(self) {
                    self.message = e;
                }
            }
            Save if self.active() && !self.dirty() => {}
            Save if self.can_edit() && self.slot().is_some() => {
                if let Err(e) = self.groups.save(self.link.as_ref().unwrap()) {
                    self.error(format!("Could not save fan curves. {e}"));
                } else {
                    self.message = "Curves and fan assignments saved.".into()
                }
            }
            Save if self.can_edit() => {
                if let Err(e) = profile::save(&self.profiles) {
                    self.error(format!("Could not save settings. {e}"))
                } else {
                    self.saved = self.profiles;
                    self.message = "Profiles saved on this PC.".into();
                }
            }
            Revert if self.can_edit() && self.slot().is_some() => {
                self.groups.revert();
                self.groups.constrain(self.link.as_ref().unwrap());
                self.publish_curve();
                self.message.clear();
                self.drag = Nothing;
                self.selected = Nothing;
            }
            Revert if self.can_edit() => {
                if self.link.is_none() {
                    self.profiles = self.saved;
                } else {
                    self.profiles.curves = self.saved.curves;
                    self.publish_curve();
                }
                self.message.clear();
                self.selected = Nothing;
                self.drag = Nothing;
                if self.link.is_none() {
                    self.restart();
                }
            }
            Preset(p) if self.can_edit() => {
                *self.edit_curve() = Curve::preset(p);
                self.publish_curve();
                self.message.clear();
                self.selected = Nothing;
                if self.link.is_none() {
                    self.restart();
                }
            }
            Smoothing(show) if self.editing() => {
                self.smoothing = show;
                self.selected = Nothing;
                self.drag = Nothing;
            }
            Info(i) if self.editing() && self.smoothing && i < 4 => {
                self.selected = if self.selected == act { Nothing } else { act };
                self.drag = Nothing;
            }
            Point(_) | Slider(_) if self.can_edit() => {
                self.drag = act;
                self.selected = act;
            }
            Connect if self.guide_available() => {
                self.machine = crate::machine();
                if self.machine.ready() || cfg!(windows) && !link::legacy() {
                    self.start_scan(link::adapter());
                } else {
                    #[cfg(windows)]
                    if !link::legacy() {
                        crate::access::show(self, crate::access::Origin::Curves);
                        return;
                    }
                    self.error("Fan controls are unavailable. Check your hardware and permissions on Sensors.".into());
                }
            }
            #[cfg(windows)]
            SensorSetup
                if self.modal == Modal::Devices && !self.machine.ready() && !link::legacy() =>
            {
                self.scan = None;
                self.modal = Modal::None;
                crate::access::show(self, crate::access::Origin::Curves)
            }
            Focus(n)
                if self.editing()
                    && self
                        .link
                        .as_ref()
                        .is_some_and(|l| l.grouped() && n < l.targets.len()) =>
            {
                self.groups.focus = n;
                self.selected = Nothing;
                self.drag = Nothing;
                self.focused_reading();
                self.zones.clear();
            }
            GroupMenu(id) if self.modal == Modal::Devices && self.groups.group(id).is_some() => {
                self.groups.menu = Some(id);
                self.zones.clear()
            }
            Fan(id)
                if self
                    .scan
                    .as_ref()
                    .is_some_and(|s| s.ready && id < s.fans.len()) =>
            {
                self.groups.toggle(self.scan.as_ref().unwrap(), id);
                self.fan = Some(id);
                self.zones.clear();
            }
            Page(page) if self.scan.is_some() => {
                self.page = page;
                self.zones.clear();
                self.fan = None;
            }
            Source(id, hotter) if self.modal == Modal::Devices => {
                if let Some(scan) = &self.scan
                    && scan.ready
                {
                    self.groups.set_source(scan, id, hotter);
                    self.zones.clear();
                }
            }
            #[cfg(windows)]
            LoadFans if self.modal == Modal::Devices && self.groups.picks.is_empty() => {
                if let Some(scan) = &self.scan
                    && scan.ready
                {
                    match self
                        .startup
                        .load_fans(&self.machine, scan, &mut self.groups)
                    {
                        Ok(()) => {
                            self.page = self.groups.picks[0].0 / 5;
                            self.fan = None;
                            self.message.clear();
                        }
                        Err(e) => self.message = e,
                    }
                    self.zones.clear();
                }
            }
            Monitor
                if self.modal == Modal::Devices
                    && self
                        .scan
                        .as_ref()
                        .is_some_and(|s| s.ready && !self.groups.missing_gpu(s))
                    && !self.groups.picks.is_empty() =>
            {
                match self
                    .scan
                    .take()
                    .unwrap()
                    .open_many(&self.groups.picks, self.groups.sources)
                {
                    Ok(mut l) => {
                        l.imported = self.groups.has_import();
                        self.groups.constrain(&l);
                        self.link = Some(l);
                        self.modal = Modal::None;
                        self.message.clear();
                        self.selected = Nothing;
                        self.restart();
                    }
                    Err(e) => self.error(e),
                }
            }
            Confirm
                if !self.updates.installing() && self.link.as_ref().is_some_and(Link::can_arm) =>
            {
                self.modal = Modal::Arm
            }
            Arm if self.modal == Modal::Arm && self.link.as_ref().is_some_and(Link::can_arm) => {
                self.arm();
            }
            _ => {}
        }
    }
    fn arm(&mut self) {
        self.modal = Modal::None;
        self.link.as_mut().unwrap().armed = true;
        self.groups.takeover();
        self.ctl = Controller::takeover();
        self.selected = Action::Nothing;
        self.message.clear();
    }
    pub(crate) fn setup_action(
        &mut self,
        cmd: Command,
        adapter: impl FnOnce() -> std::path::PathBuf,
    ) {
        if self.modal != Modal::Guide || self.link.is_some() || self.scan.is_some() {
            return;
        }
        let before = self.guide.step;
        if let Some(tab) = self.guide.handle(cmd) {
            self.modal = Modal::None;
            self.hub.nav(crate::hub::Nav::Tab(tab));
            let review = std::mem::take(&mut self.guide.review);
            if cmd == Command::Enable
                && let Review::Preview(link) = review
            {
                if !link.can_arm() {
                    self.error("Readings expired. Reopen setup to check the fans again.".into());
                    return;
                }
                self.groups.reset();
                for t in &link.targets {
                    self.groups
                        .use_approved(t.group, Curve::preset(self.guide.preset));
                }
                self.link = Some(link);
                self.restart();
                self.arm();
            }
        } else if self.guide.step == FINAL_STEP
            && (before != FINAL_STEP
                || cmd == Command::Rescan && matches!(self.guide.review, Review::Unavailable(_)))
        {
            self.guide.start_review(adapter());
        }
    }
    // The manual picker always starts empty.
    pub(crate) fn start_scan(&mut self, path: std::path::PathBuf) {
        match link::Scan::spawn(path) {
            Ok(scan) => {
                self.scan = Some(scan);
                self.page = 0;
                self.groups.begin(self.curve());
                self.message.clear();
                self.fan = None;
                self.drag = Action::Nothing;
                self.zones.clear();
                self.modal = Modal::Devices;
            }
            Err(e) => self.error(e),
        }
    }

    // Tab cycles through handles and reveals the matching side of the editor.
    pub fn focus_next(&mut self) {
        use Action::*;
        self.selected = match self.selected {
            Point(i) if i < 5 => Point(i + 1),
            Point(_) => Slider(0),
            Slider(i) if i < 3 => Slider(i + 1),
            _ => Point(0),
        };
        self.smoothing = matches!(self.selected, Slider(_));
    }
    pub fn drag_to(&mut self, [x, y]: Pos) {
        if !self.editable_target(self.drag) {
            return;
        }
        let drag = self.drag;
        let layout = self.layout;
        let min = self.minimum();
        let curve = self.edit_curve();
        match drag {
            Action::Point(i) => {
                let [left, top, w, h] = layout.plot();
                let t = (30. + 70. * (x - left) / w).round() as u8;
                let d = (100. - f32::from(100 - min) * (y - top) / h).round() as u8;
                curve.edit(i, t, d.max(min));
            }
            Action::Slider(i) => {
                let (lo, hi) = LIMITS[i];
                let [left, _, width] = layout.slider(i);
                let v = ((x - left) / width).clamp(0., 1.);
                curve.response[i] = lo + ((hi - lo) as f32 * v).round() as u8;
            }
            _ => return,
        }
        self.message.clear();
        self.publish_curve();
    }
    // edit_curve applies the current hardware floor, so even obtaining the
    // mutable reference must be reserved for an actual user edit.
    fn editable_target(&self, action: Action) -> bool {
        matches!(action, Action::Point(_) | Action::Slider(_)) && self.editing() && self.can_edit()
    }
    pub fn adjust(&mut self, dx: i8, dy: i8) {
        if !self.editable_target(self.selected) {
            return;
        }
        let selected = self.selected;
        let min = self.minimum();
        let c = self.edit_curve();
        match selected {
            Action::Point(i) => {
                let [x, y] = c.points[i];
                c.edit(
                    i,
                    x.saturating_add_signed(dx),
                    y.saturating_add_signed(dy).max(min),
                );
            }
            Action::Slider(i) => {
                let (lo, hi) = LIMITS[i];
                c.response[i] = c.response[i].saturating_add_signed(dx + dy).clamp(lo, hi);
            }
            _ => return,
        }
        self.message.clear();
        self.publish_curve();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_sleeps_until_needed_and_sensors_refresh() {
        use crate::hub::Tab;
        let mut a = App::new();
        assert_eq!(a.hub.tab, Tab::Curves);
        assert!(!a.refresh());
        a.hub.tab = Tab::Live;
        assert!(a.refresh());
        a.hub.tab = Tab::Curves;
        assert!(!a.refresh());
        assert!(a.latest.is_none());
    }

    #[test]
    fn hovering_and_resizing_never_normalize_a_calibrated_curve() {
        let mut a = App::new();
        a.profiles.curves[0].points[0][1] = 30;
        a.profiles.selected = 0;
        let original = a.profiles;
        assert_eq!(a.curve().points[0][1], 40);
        a.zones.push(([10., 10., 20., 20.], Action::Point(1)));
        assert!(a.motion([15., 15.]));
        a.adjust(0, 1);
        a.resize(532, 785);
        assert_eq!(a.hover, Action::Nothing);
        assert_eq!(a.profiles, original);
    }

    #[test]
    fn keyboard_reveals_sliders_and_toggling_clears_the_drag() {
        let mut a = App::new();
        a.hub.tab = crate::hub::Tab::Curves;
        for _ in 0..7 {
            a.focus_next()
        }
        assert!(a.smoothing);
        assert_eq!(a.selected, Action::Slider(0));
        a.action(Action::Slider(0));
        a.action(Action::Smoothing(false));
        let profile = a.curve();
        a.adjust(1, 0);
        a.drag_to([a.layout.slider(0)[0], 0.]);
        assert_eq!(a.curve(), profile);
        assert_eq!(a.selected, Action::Nothing);
        assert!(!a.smoothing);
    }
    #[test]
    fn update_actions_recheck_conditions_even_if_the_button_was_enabled() {
        let mut a = App::new();
        a.updates.offer_for_test();
        a.action(Action::Updates);
        assert!(a.update_blocker().is_none());
        let original = a.profiles;
        a.profiles.selected = (original.selected + 1) % CHANNELS.len();
        assert!(a.update_blocker().is_some());
        a.action(Action::InstallUpdate);
        assert!(!a.updates.busy());
        a.updates.fail_for_test();
        a.action(Action::InstallUpdate);
        assert!(a.updates.failed() && !a.updates.busy());
        a.updates = Default::default();
        a.updates.installed_for_test();
        assert!(a.restart_blocker().is_some());
        a.action(Action::RestartUpdated);
        assert!(!a.updates.reopening && !a.updates.failed());
        a.profiles = original;
        assert!(a.restart_blocker().is_none());
        a.action(Action::Cancel);
        a.action(Action::RestartUpdated);
        assert!(a.updates.installed() && !a.updates.reopening && !a.updates.failed());
    }

    #[test]
    #[cfg(windows)]
    fn admin_dashboard_with_startup_can_restart_without_requesting_fan_control() {
        let mut a = App::new();
        a.updates.offer_for_test();
        a.action(Action::Updates);
        a.access.page = Some(crate::access::Origin::Live);
        assert!(a.update_blocker().is_some());
        a.access.page = None;
        a.startup.job = Some(std::thread::spawn(|| Ok(crate::startup::Mode::Off)));
        assert!(a.update_blocker().is_some());
        a.startup.job.take().unwrap().join().unwrap().unwrap();
        assert!(a.update_blocker().is_none());
        a.machine.admin = true;
        assert!(!a.can_view_release());
        a.startup.mode = crate::startup::Mode::Cpu;
        a.updates.installed_for_test();
        assert!(a.restart_blocker().is_none());
        assert!(!a.resumable());
        a.action(Action::RestartUpdated);
        assert!(
            !a.updates.reopening && a.updates.failed(),
            "missing image must not launch"
        );
    }

    #[test]
    fn update_panel_leaves_curve_and_controller_status_untouched() {
        let mut a = App::new();
        let profiles = a.profiles;
        a.message = "Existing controller status".into();
        a.action(Action::Updates);
        assert!(a.modal == Modal::Updates && !a.updates.busy());
        for action in [
            Action::Channel(2),
            Action::Go(crate::hub::Nav::Tab(crate::hub::Tab::Live)),
            Action::Guide(Command::Open),
        ] {
            a.action(action);
            assert!(a.modal == Modal::Updates);
            assert_eq!(a.profiles, profiles);
            assert_eq!(a.hub.tab, crate::hub::Tab::Curves);
        }
        a.action(Action::Cancel);
        assert!(a.modal == Modal::None);
        assert_eq!(a.message, "Existing controller status");
        a.error("Sensor problem".into());
        a.action(Action::Updates);
        assert!(a.modal == Modal::Error && !a.updates.busy());
    }

    #[test]
    fn guide_only_opens_on_an_idle_interactive_first_launch() {
        let mut a = App::new();
        a.offer_guide(false);
        assert!(a.modal == Modal::None);
        a.offer_guide(true);
        assert!(a.modal == Modal::Guide);
        let profiles = a.profiles;
        for action in [
            Action::Updates,
            Action::Connect,
            Action::Arm,
            Action::Preset(2),
            Action::Channel(3),
        ] {
            a.action(action);
            assert!(a.modal == Modal::Guide);
            assert!(a.link.is_none() && a.scan.is_none());
            assert_eq!(profiles, a.profiles);
        }
        a.action(Action::Cancel);
        a.offer_guide(true);
        assert!(a.modal == Modal::None);
        a.action(Action::Guide(Command::Open));
        assert!(a.modal == Modal::Guide);
    }
    #[cfg(windows)]
    use std::{path::PathBuf, thread, time::Duration};

    #[test]
    fn editing_without_a_fan_never_generates_readings_or_arms_control() {
        let mut a = App::new();
        a.profiles = Profiles::default();
        a.hub.tab = crate::hub::Tab::Curves;
        a.action(Action::Channel(2));
        a.action(Action::Preset(1));
        a.action(Action::Point(2));
        a.adjust(1, 1);
        assert_eq!(a.curve().points[2], [63, 48]);
        assert_eq!(a.profiles.curves[0], Curve::preset(0));
        a.action(Action::Arm);
        for _ in 0..120 {
            a.tick();
        }
        assert!(!a.active());
        assert!(a.latest.is_none());
        assert_eq!((a.rpm, a.applied), (0, 0));
        assert_eq!(a.ctl.reading.duty, 0.);
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn gaming_selection_cannot_arm_a_monitor_only_output() {
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
        let mut a = App::new();
        a.start_scan(fake);
        assert!(a.modal == Modal::Devices && a.fan.is_none());
        while !a.scan.as_ref().unwrap().ready {
            a.tick();
            thread::sleep(Duration::from_millis(10));
        }
        a.action(Action::Monitor);
        assert!(a.link.is_none(), "No automatic fan selection");
        a.action(Action::Fan(1));
        a.action(Action::Source(1, true));
        a.action(Action::Monitor);
        while a.link.as_ref().unwrap().reads < 3 {
            thread::sleep(Duration::from_millis(20));
            a.live_tick().unwrap();
        }
        assert_eq!(a.header(), "GPU fan");
        assert_eq!(a.ctl.reading.raw, 79.);
        assert!(a.link.as_ref().unwrap().sources.hotter(0));
        a.action(Action::Confirm);
        a.action(Action::Arm);
        assert!(!a.active());
        a.stop();
        a.tick();
        assert!(a.latest.is_none());
        assert_eq!((a.rpm, a.applied), (0, 0));
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn full_session_with_fake_fan() {
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
        let mut a = App::new();
        a.profiles = Profiles::default();
        a.link = Some(Link::spawn(0, fake).unwrap());
        a.restart();
        a.action(Action::Confirm);
        a.action(Action::Arm);
        assert!(!a.active());
        let wait = |a: &mut App| {
            let len = a.link.as_ref().unwrap().reads;
            for _ in 0..100 {
                thread::sleep(Duration::from_millis(20));
                a.live_tick().unwrap();
                if a.link.as_ref().unwrap().reads > len {
                    return;
                }
            }
            panic!("Mock fan did not reply");
        };
        for _ in 0..crate::worker::READS {
            wait(&mut a)
        }
        a.action(Action::Arm);
        assert!(!a.active());
        a.action(Action::Confirm);
        a.action(Action::Arm);
        assert!(a.active());
        a.action(Action::Guide(Command::Open));
        assert!(a.active() && a.modal == Modal::None);
        a.action(Action::Updates);
        assert!(a.active() && a.modal == Modal::Updates);
        a.updates.offer_for_test();
        assert!(a.update_blocker().is_some());
        a.updates.installed_for_test();
        assert!(a.restart_blocker().is_some());
        wait(&mut a);
        a.action(Action::Cancel);
        assert!(a.active() && a.modal == Modal::None);
        a.action(Action::Preset(2));
        a.action(Action::Channel(2));
        assert_eq!(a.profiles.selected, 0);
        if a.control.is_some() {
            assert_eq!(a.curve(), Curve::preset(2));
            a.action(Action::Revert);
        } else {
            assert_eq!(a.profiles, Profiles::default());
        }
        wait(&mut a);
        wait(&mut a);
        assert_eq!(a.applied, 100);
        assert_eq!(a.rpm, 900);
        a.action(Action::Updates);
        a.action(Action::Disconnect);
        assert!(a.link.is_none() && a.modal == Modal::None);
    }
}

#[cfg(test)]
mod continuity_tests {
    use super::*;
    use std::{sync::mpsc, thread, time::Duration};
    fn engage(mode: &str, group: bool) -> (App, mpsc::Receiver<()>) {
        let mut a = App::new();
        let (wake, events) = mpsc::channel();
        a.wake = Some(std::sync::Arc::new(move || {
            let _ = wake.send(());
        }));
        let mut scan = link::Scan::fixture(mode);
        let start = Instant::now();
        while !scan.ready {
            scan.poll().unwrap();
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }
        let picks = if mode == "--saved-calibration" {
            vec![(0, 0), (2, 2), (3, 2)]
        } else if mode == "--fake-nv" {
            vec![(0, 0), (2, 0), (3, 1), (4, 1)]
        } else if group {
            vec![(0, 0), (2, 0), (3, 1)]
        } else {
            vec![(0, 0)]
        };
        a.link = Some(scan.open_many(&picks, Default::default()).unwrap());
        while a.control.is_none() {
            assert!(!a.can_park(), "preview and takeover still need servicing");
            thread::sleep(Duration::from_millis(20));
            a.tick();
            assert!(
                a.modal != Modal::Error && start.elapsed() < Duration::from_secs(5),
                "{}",
                a.message
            );
            if a.link.as_ref().unwrap().can_arm() {
                a.action(Action::Confirm);
                a.action(Action::Arm);
            }
        }
        assert!(a.can_park());
        (a, events)
    }
    #[test]
    #[ignore = "Uses a separate Rust hardware fixture. RFLOW_LONG_CALIBRATION=1 runs the full two-minute test"]
    fn calibrate_three_fans_in_the_background() {
        if std::env::var_os("RFLOW_LONG_CALIBRATION").is_none() {
            return;
        }
        let (mut a, events) = engage("--saved-calibration", true);
        let start = Instant::now();
        a.action(Action::Calibrate);
        assert!(a.modal == Modal::Calibration);
        assert_eq!(a.test_mask, 7);
        while !a.ready_for_test() {
            assert!(start.elapsed() < Duration::from_secs(30));
            thread::sleep(Duration::from_millis(300));
            a.sync_control();
        }
        a.action(Action::StartCalibration);
        assert!(!a.can_edit() && a.testing);
        let mut last = String::new();
        while !a.test_finished() {
            assert!(start.elapsed() < Duration::from_secs(160));
            assert_eq!(
                events.recv_timeout(Duration::from_secs(1)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            a.sync_control();
            let l = a.link.as_ref().unwrap();
            let state = format!(
                "{:?}",
                l.targets
                    .iter()
                    .map(|t| (t.sample.cal.stage, t.sample.applied, t.minimum()))
                    .collect::<Vec<_>>()
            );
            if state != last {
                println!("{state}");
                last = state;
            }
            assert!(
                l.targets
                    .iter()
                    .filter(|t| t.sample.cal.stage == crate::worker::calibration::Stage::Testing)
                    .count()
                    <= 1
            );
        }
        assert_eq!(
            a.link
                .as_ref()
                .unwrap()
                .targets
                .iter()
                .map(|t| t.minimum())
                .collect::<Vec<_>>(),
            [30, 30, 33]
        );
        a.action(Action::Cancel);
        assert!(a.active() && a.can_edit() && !a.dirty());
        for (i, min) in [(0, 30), (1, 33), (2, 33)] {
            a.action(Action::Focus(i));
            assert_eq!(a.minimum(), min);
            a.action(Action::Point(0));
            a.adjust(0, -50);
            assert_eq!(a.curve().points[0][1], min);
        }
        a.stop();
        assert!(a.modal == Modal::None);
    }

    #[test]
    #[ignore = "Uses a separate Rust hardware fixture"]
    fn nvidia_fallback_keeps_the_parked_cpu_and_case_session_editable() {
        let (mut a, events) = engage("--fake-nv", true);
        assert_eq!(a.minimum(), 40);
        a.action(Action::Point(0));
        a.adjust(0, -50);
        assert_eq!(a.curve().points[0][1], 40);
        a.action(Action::Focus(2));
        assert_eq!(a.minimum(), 30);
        a.action(Action::Point(0));
        a.drag_to(a.layout.xy(30., 30., a.minimum()));
        assert_eq!(a.curve().points[0][1], 30);
        a.adjust(0, -1);
        assert_eq!(a.curve().points[0][1], 30);
        assert_eq!(
            events.recv_timeout(Duration::from_millis(3300)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        a.sync_control();
        let l = a.link.as_ref().unwrap();
        assert!(a.active() && a.can_park() && l.handed_off() && a.driver_only());
        assert!(
            l.targets[..2]
                .iter()
                .all(|t| (40..100).contains(&t.sample.applied))
        );
        assert!(
            l.targets[2..]
                .iter()
                .all(|t| t.sample.driver_auto && t.sample.applied == 0 && !t.waiting)
        );
        assert_eq!(l.targets[3].sample.rpm, 0);
        assert!(!a.can_edit());
        a.action(Action::Focus(1));
        assert!(a.can_edit());
        a.action(Action::Preset(2));
        assert_eq!(a.curve(), Curve::preset(2));
        a.stop();
        assert!(a.control.is_none() && a.modal == Modal::None);
    }

    #[test]
    #[ignore = "Uses a separate Rust hardware fixture"]
    fn unresponsive_dashboard_does_not_interrupt_group_or_heat_response() {
        let (mut a, events) = engage("--fake-heat", true);
        let before = a.link.as_ref().unwrap().reads;
        // Longer than the independent watchdog. No application ticks or
        // redraws. The simulated CPU heats up partway through this pause.
        assert_eq!(
            events.recv_timeout(Duration::from_millis(3800)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        a.sync_control();
        assert!(a.active(), "{}", a.message);
        let l = a.link.as_ref().unwrap();
        assert!(l.reads >= before + 4);
        assert_eq!(l.targets[0].sample.raw, 87.);
        assert_eq!(l.targets[0].sample.applied, 100);
        assert_eq!(l.targets[1].sample.applied, 100);
        assert!(l.targets[2].sample.applied < 100);
        a.stop();
        assert!(a.control.is_none() && a.modal == Modal::None);
    }
    #[test]
    #[ignore = "Uses a separate Rust hardware fixture"]
    fn active_edits_coalesce_for_the_right_curve_without_rearming() {
        for group in [false, true] {
            let (mut a, events) = engage("--fake-normal", group);
            let original = a.curve();
            assert!(a.can_edit() && a.update_blocker().is_none());
            a.action(Action::Updates);
            a.updates.offer_for_test();
            a.action(Action::Cancel);
            assert!(a.active() && !a.updates.busy());
            a.action(Action::Preset(2));
            a.action(Action::Point(5));
            a.drag_to(a.layout.xy(90., 91., a.minimum()));
            assert_eq!(a.curve().points[5], [90, 91]);
            a.action(Action::Smoothing(true));
            for (w, h) in [(640, 960), (1600, 900), (1040, 754)] {
                a.resize(w, h);
                assert_eq!(a.drag, Action::Nothing);
                assert!(a.active());
                a.action(Action::Slider(3));
                let [left, y, width] = a.layout.slider(3);
                for i in 0..=500 {
                    a.drag_to([left + width * (i as f32 / 500.), y]);
                }
            }
            assert_eq!(a.curve().response[3], 10);
            assert!(a.update_blocker().is_some());
            if group {
                a.action(Action::Focus(1));
                assert_eq!(a.curve().response[3], 10);
            }
            assert_eq!(
                events.recv_timeout(Duration::from_millis(2400)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            a.sync_control();
            let l = a.link.as_ref().unwrap();
            assert!(a.active() && l.targets[0].sample.applied < 91);
            if group {
                assert_eq!(l.targets[0].sample.applied, l.targets[1].sample.applied);
                assert!(l.targets[2].sample.applied > l.targets[0].sample.applied);
            }
            a.action(Action::Revert);
            assert_eq!(a.curve(), original);
            assert!(!a.dirty() && a.active());
            a.stop();
        }
    }
    #[test]
    #[ignore = "Uses a separate Rust hardware fixture"]
    fn stalled_fan_stops_while_window_is_busy_and_keeps_reason() {
        let (mut a, events) = engage("--fake-stall", false);
        events
            .recv_timeout(Duration::from_secs(6))
            .expect("a fault must wake a parked dashboard");
        assert!(a.control_ended());
        a.tick();
        assert!(!a.active() && a.modal == Modal::Error);
        assert!(!a.can_park());
        assert!(
            a.message.contains("stalled") && a.message.contains("restored"),
            "{}",
            a.message
        );
        a.action(Action::Cancel);
        assert!(a.last_fault.as_deref().unwrap().contains("stalled"));
        assert!(a.control.is_none() && a.link.is_none());
    }
}
