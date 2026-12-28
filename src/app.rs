use crate::{
    guide::Command,
    link::{self, Link},
    paint::{Box2, Pos, inside},
    profile,
};
use rflow::{CHANNELS, Controller, Curve, LIMITS, Profiles, Reading};
use std::{collections::VecDeque, time::Instant};

pub const WIDTH: f32 = 1040.;
pub const HEIGHT: f32 = 754.;
pub const PLOT: Box2 = [108., 293., 517., 250.];
pub const SLIDER_X: f32 = 710.;
pub const SLIDER_W: f32 = 266.;
pub const SAMPLES: usize = 121;

pub fn xy(t: f32, duty: f32) -> Pos {
    let [x, y, w, h] = PLOT;
    [x + (t - 30.) / 60. * w, y + (100. - duty) / 60. * h]
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Guide(Command),
    Updates,
    CheckUpdates,
    InstallUpdate,
    RestartUpdated,
    OpenRelease,
    Point(usize),
    Slider(usize),
    Smoothing(bool),
    Preset(usize),
    Pick,
    Channel(usize),
    Save,
    Revert,
    Connect,
    Cancel,
    Scan,
    Fan(usize),
    Mode(bool),
    Page(usize),
    Monitor,
    #[cfg(windows)]
    Access(crate::access::Request),
    Record,
    #[cfg(windows)]
    Startup,
    MarkBurst,
    Go(crate::hub::Nav),
    Disconnect,
    Confirm,
    Arm,
    Nothing,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Modal {
    None,
    Guide,
    Updates,
    Headers,
    Setup,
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
    saved: Profiles,
    pub message: String,
    pub machine: Machine,
    pub hub: crate::hub::Hub,
    pub ctl: Controller,
    pub history: VecDeque<Reading>,
    pub modal: Modal,
    pub link: Option<Link>,
    pub scan: Option<link::Scan>,
    pub fan: Option<usize>,
    pub page: usize,
    pub gaming: bool,
    pub rpm: u32,
    pub applied: u8,
    pub drag: Action,
    pub selected: Action,
    pub smoothing: bool,
    stream_status: (bool, bool, bool),
    pub hover: Action,
    pub zones: Vec<(Box2, Action)>,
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
            history: VecDeque::new(),
            modal: Modal::None,
            link: None,
            scan: None,
            fan: None,
            page: 0,
            gaming: false,
            rpm: 0,
            applied: 0,
            drag: Action::Nothing,
            selected: Action::Nothing,
            smoothing: false,
            stream_status: (false, false, false),
            hover: Action::Nothing,
            zones: Vec::new(),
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
        if self.startup.job.is_some() || self.startup.guard.is_some() || self.access.busy() {
            return false;
        }
        self.modal == Modal::None
            && self.link.is_none()
            && self.scan.is_none()
            && !self.updates.installing()
            && !self.hub.live.busy()
    }

    // Both the buttons and the action handler use these checks. The live
    // controller can keep running through an install, never through a relaunch.
    pub fn update_blocker(&self) -> Option<&'static str> {
        if self.dirty() {
            return Some(if self.active() {
                "When ready, stop control and save the profile on the Fan curve tab."
            } else {
                "Save or revert your changes on the Fan curve tab first."
            });
        }
        if self.hub.live.busy() {
            return Some("Finish recording first.");
        }
        if self.scan.is_some() {
            return Some("Finish the hardware scan first.");
        }
        #[cfg(windows)]
        {
            if self.startup.job.is_some() {
                return Some("Wait for Windows startup settings to finish saving.");
            }
            if self.startup.guard.is_some() && !self.active() {
                return Some("Wait for RFlow to finish checking CPU_FAN at startup.");
            }
            if self.access.busy() || self.access.page.is_some() || self.access.reopened {
                return Some("Finish sensor setup first.");
            }
        }
        None
    }

    pub fn restart_blocker(&self) -> Option<&'static str> {
        if let Some(reason) = self.update_blocker() {
            return Some(reason);
        }
        #[cfg(windows)]
        if self.startup.mode == crate::startup::Mode::Cpu && (self.active() || self.machine.admin) {
            return Some("Your new version will start the next time you sign in to Windows.");
        }
        if self.active() {
            return Some("Fan control stays on. Use the update next time you open RFlow.");
        }
        if self.link.is_some() {
            return Some("Disconnect the fan on the Fan curve tab before restarting.");
        }
        if self.hub.reading() {
            return Some("Wait for your recordings to finish loading.");
        }
        if cfg!(windows) && self.machine.admin {
            return Some("Close RFlow and open it again to use the new version.");
        }
        None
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
    pub fn header(&self) -> &str {
        self.link
            .as_ref()
            .map_or(CHANNELS[self.profiles.selected], |l| l.fan.name.as_str())
    }
    pub fn curve(&self) -> Curve {
        self.profiles.curves[self.profiles.selected]
    }
    pub fn dirty(&self) -> bool {
        self.profiles != self.saved
    }
    pub fn active(&self) -> bool {
        self.link.as_ref().is_some_and(|l| l.armed)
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
                Action::Go(Nav::LivePage(p)) => (p, self.hub.live_page),
                Action::Go(Nav::ListPage(p)) => (p, self.hub.page),
                Action::Go(Nav::PickPage(p)) => (p, self.hub.pick_page),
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
        self.history.clear();
        self.rpm = 0;
        self.applied = 0;
        self.smoothing = false;
        if self.link.is_some() {
            self.history.reserve(SAMPLES);
        }
    }
    fn push(&mut self, r: Reading) {
        if self.history.len() == SAMPLES {
            self.history.pop_front();
        }
        self.history.push_back(r);
    }
    // Poll workers on every heartbeat, but skip painting idle log and setup screens.
    pub fn refresh(&mut self) -> bool {
        use crate::hub::Tab;
        let updating = self.hub.reading()
            || self.hub.live.busy()
            || self.scan.as_ref().is_some_and(|s| !s.ready);
        let controlling = self.active();
        let modal = self.modal;
        #[cfg(windows)]
        let updating = updating || self.access.busy() || self.startup.job.is_some();
        self.tick();
        let update_finished = self.updates.poll();
        let l = &self.hub.live;
        let status = (l.ready(), l.stale(), !l.error.is_empty());
        let changed = self.stream_status != status;
        self.stream_status = status;
        updating
            || update_finished
            || changed
            || self.active() != controlling
            || self.modal != modal
            || self.modal == Modal::Guide && matches!(self.guide.step, 1 | crate::guide::FINAL_STEP)
            || self.modal == Modal::Arm
            || self.modal == Modal::None
                && (self.hub.tab == Tab::Live
                    || (self.hub.tab == Tab::Curves && self.link.is_some()))
    }
    pub fn tick(&mut self) {
        #[cfg(windows)]
        crate::access::poll(self);
        #[cfg(windows)]
        crate::startup::poll(self);
        self.update_curve();
        self.hub.poll(
            self.ctl.reading.filtered,
            if self.active() { self.applied } else { 0 },
        );
    }
    fn update_curve(&mut self) {
        if let Some(scan) = self.scan.as_mut() {
            if let Err(e) = scan.poll() {
                self.scan = None;
                self.error(e);
            }
            return;
        }
        if self.link.is_none() {
            return;
        }
        if let Err(e) = self.live_tick() {
            self.stop();
            if self.modal == Modal::Error {
                self.message = format!("{e} {}", self.message);
            } else {
                self.error(e);
            }
        }
    }
    fn live_tick(&mut self) -> Result<(), String> {
        let curve = self.curve();
        let link = self.link.as_mut().unwrap();
        let Some(s) = link.poll()? else { return Ok(()) };
        #[cfg(windows)]
        if let Some(guard) = &mut self.startup.guard {
            guard.update(link, &s, curve, &mut self.ctl)?;
        }
        let dt = if link.reads == 1 {
            0.5
        } else {
            self.last.elapsed().as_secs_f32()
        };
        self.last = Instant::now();
        self.rpm = s.rpm;
        self.applied = s.applied;
        let r = self.ctl.tick(&curve, s.raw, dt)?;
        link.request(r.duty)?;
        self.push(r);
        Ok(())
    }
    pub fn stop(&mut self) {
        if self.scan.take().is_some() {
            self.modal = Modal::None;
        }
        let Some(link) = self.link.take() else { return };
        self.hub.live.meter(0., 0);
        self.modal = Modal::None;
        self.message.clear();
        let was_active = link.armed;
        let result = link.stop();
        #[cfg(windows)]
        if let Some(guard) = self.startup.guard.take() {
            guard.note(&format!(
                "CPU_FAN stopped. Firmware restore result {result:?}"
            ));
        }
        self.restart();
        if let Err(e) = result {
            self.error(e)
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
        let i = self.profiles.selected;
        self.hover = Nothing;
        if self.updates.reopening && act != Disconnect {
            return;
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
                RestartUpdated
                    if self.updates.installed()
                        && !self.updates.busy()
                        && self.restart_blocker().is_none() =>
                {
                    self.updates.reopen()
                }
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
            let speeds = self.hub.live.ready() && self.hub.live.count(crate::logs::Unit::Rpm) > 0;
            if let Some(tab) = self.guide.handle(cmd, speeds) {
                self.modal = Modal::None;
                self.hub.nav(crate::hub::Nav::Tab(tab));
            }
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
                Go(_) | Record | MarkBurst => {}
                _ => return,
            }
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
            Access(crate::access::Request::Show)
                if !link::legacy()
                    && !self.updates.installing()
                    && (self.guide_available()
                        || (self.modal == Modal::Setup
                            && !self.hub.live.busy()
                            && self.link.is_none()
                            && self.scan.is_none()
                            && self.startup.job.is_none()
                            && self.startup.guard.is_none())) =>
            {
                let origin = if self.modal == Modal::Setup {
                    crate::access::Origin::Curves
                } else {
                    crate::access::Origin::Live
                };
                crate::access::show(self, origin);
            }
            #[cfg(windows)]
            Go(crate::hub::Nav::Rescan) if self.guide_available() => {
                self.machine = crate::machine();
                self.hub.live.gpu_only = self.machine.limited();
                self.hub.nav(crate::hub::Nav::Rescan)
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
            Record if self.modal == Modal::None => self
                .hub
                .live
                .toggle(crate::hub::DURATIONS[self.hub.duration]),
            MarkBurst if self.modal == Modal::None => self.hub.live.mark(),
            Cancel if self.modal == Modal::None => self.hub.nav(crate::hub::Nav::Back),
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
            Save if !self.active() => {
                if let Err(e) = profile::save(&self.profiles) {
                    self.error(format!("Could not save settings. {e}"))
                } else {
                    self.saved = self.profiles;
                    self.message = "Profiles saved on this PC.".into();
                }
            }
            Revert if !self.active() => {
                if self.link.is_none() {
                    self.profiles = self.saved;
                } else {
                    self.profiles.curves = self.saved.curves;
                }
                self.message.clear();
                self.selected = Nothing;
                if self.link.is_none() {
                    self.restart();
                }
            }
            Preset(p) if !self.active() => {
                self.profiles.curves[i] = Curve::preset(p);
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
            Point(_) | Slider(_) if !self.active() => {
                self.drag = act;
                self.selected = act;
            }
            Connect if self.link.is_none() => {
                self.machine = crate::machine();
                self.modal = Modal::Setup;
            }
            Scan if self.machine.ready() && self.link.is_none() => {
                match link::Scan::spawn(link::adapter()) {
                    Ok(scan) => {
                        self.scan = Some(scan);
                        self.page = 0;
                        self.gaming = false;
                        self.fan = None;
                        self.modal = Modal::Devices;
                    }
                    Err(e) => self.error(e),
                }
            }
            Fan(id)
                if self
                    .scan
                    .as_ref()
                    .is_some_and(|s| s.ready && id < s.fans.len()) =>
            {
                self.fan = Some(id)
            }
            Page(page) if self.scan.is_some() => {
                self.page = page;
                self.fan = None;
            }
            Mode(on) if self.scan.as_ref().is_some_and(|s| !on || s.gpu != "-") => self.gaming = on,
            Monitor
                if self.modal == Modal::Devices && self.scan.is_some() && self.fan.is_some() =>
            {
                match self
                    .scan
                    .take()
                    .unwrap()
                    .open(self.fan.unwrap(), self.gaming)
                {
                    Ok(l) => {
                        self.link = Some(l);
                        self.modal = Modal::None;
                        self.message.clear();
                        self.selected = Nothing;
                        self.restart();
                    }
                    Err(e) => self.error(e),
                }
            }
            Confirm if self.link.as_ref().is_some_and(Link::can_arm) => self.modal = Modal::Arm,
            Arm if self.modal == Modal::Arm && self.link.as_ref().is_some_and(Link::can_arm) => {
                self.modal = Modal::None;
                self.link.as_mut().unwrap().armed = true;
                self.ctl = Controller::takeover();
                self.selected = Nothing;
                self.message.clear();
            }
            _ => {}
        }
    }
    // Tab cycles through handles and reveals the matching side of the editor.
    pub fn focus_next(&mut self) {
        use Action::*;
        self.selected = match self.selected {
            Point(i) if i < 4 => Point(i + 1),
            Point(_) => Slider(0),
            Slider(i) if i < 3 => Slider(i + 1),
            _ => Point(0),
        };
        self.smoothing = matches!(self.selected, Slider(_));
    }
    pub fn drag_to(&mut self, [x, y]: Pos) {
        if self.active() || !self.editing() {
            return;
        }
        let curve = &mut self.profiles.curves[self.profiles.selected];
        match self.drag {
            Action::Point(i) => {
                let [left, top, w, h] = PLOT;
                let t = (30. + 60. * (x - left) / w).round() as u8;
                let d = (100. - 60. * (y - top) / h).round() as u8;
                curve.edit(i, t, d);
            }
            Action::Slider(i) => {
                let (lo, hi) = LIMITS[i];
                let v = ((x - SLIDER_X) / SLIDER_W).clamp(0., 1.);
                curve.response[i] = lo + ((hi - lo) as f32 * v).round() as u8;
            }
            _ => return,
        }
        self.message.clear();
    }
    pub fn adjust(&mut self, dx: i8, dy: i8) {
        #[cfg(windows)]
        if self.startup.guard.is_some() {
            return;
        }
        if self.active() || !self.editing() {
            return;
        }
        let c = &mut self.profiles.curves[self.profiles.selected];
        match self.selected {
            Action::Point(i) => {
                let [x, y] = c.points[i];
                c.edit(i, x.saturating_add_signed(dx), y.saturating_add_signed(dy));
            }
            Action::Slider(i) => {
                let (lo, hi) = LIMITS[i];
                c.response[i] = c.response[i].saturating_add_signed(dx + dy).clamp(lo, hi);
            }
            _ => return,
        }
        self.message.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quiet_pages_sleep_and_live_charts_refresh() {
        use crate::hub::Tab;
        let mut a = App::new();
        assert!(a.refresh());
        a.hub.tab = Tab::Sessions;
        assert!(!a.refresh());
        a.hub.tab = Tab::Compare;
        assert!(!a.refresh());
        a.hub.live.pending = true;
        assert!(a.refresh());
        a.hub.live.pending = false;
        a.hub.tab = Tab::Curves;
        assert!(!a.refresh());
        assert!(a.history.is_empty());
    }

    #[test]
    fn keyboard_reveals_sliders_and_toggling_clears_the_drag() {
        let mut a = App::new();
        a.hub.tab = crate::hub::Tab::Curves;
        for _ in 0..6 {
            a.focus_next()
        }
        assert!(a.smoothing);
        assert_eq!(a.selected, Action::Slider(0));
        a.action(Action::Slider(0));
        a.action(Action::Smoothing(false));
        let profile = a.curve();
        a.adjust(1, 0);
        a.drag_to([SLIDER_X, 0.]);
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
        a.profiles = original;
        a.hub.live.pending = true;
        a.updates.fail_for_test();
        a.action(Action::InstallUpdate);
        assert!(a.updates.failed() && !a.updates.busy());
        a.updates = Default::default();
        a.updates.installed_for_test();
        assert!(a.restart_blocker().is_some());
        a.action(Action::RestartUpdated);
        assert!(!a.updates.reopening && !a.updates.failed());
        a.hub.live.pending = false;
        assert!(a.restart_blocker().is_none());
        a.action(Action::Cancel);
        a.action(Action::RestartUpdated);
        assert!(a.updates.installed() && !a.updates.reopening && !a.updates.failed());
    }

    #[test]
    #[cfg(windows)]
    fn update_waits_for_windows_setup_and_never_relaunches_elevated() {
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
        a.updates.installed_for_test();
        assert!(a.restart_blocker().is_some());
        a.action(Action::RestartUpdated);
        assert!(!a.updates.reopening && !a.updates.failed());
    }

    #[test]
    fn update_panel_keeps_existing_recording_and_settings() {
        let mut a = App::new();
        let profiles = a.profiles;
        a.hub.live.pending = true;
        a.message = "Existing controller status".into();
        a.action(Action::Updates);
        assert!(a.modal == Modal::Updates && !a.updates.busy());
        for action in [
            Action::Record,
            Action::Channel(2),
            Action::Go(crate::hub::Nav::Tab(crate::hub::Tab::Curves)),
            Action::Guide(Command::Open),
        ] {
            a.action(action);
            assert!(a.modal == Modal::Updates);
            assert!(a.hub.live.pending);
            assert_eq!(a.profiles, profiles);
            assert_eq!(a.hub.tab, crate::hub::Tab::Live);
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
        a.hub.live.pending = true;
        a.action(Action::Guide(Command::Open));
        assert!(a.modal == Modal::None);
        a.hub.live.pending = false;
        a.offer_guide(true);
        assert!(a.modal == Modal::Guide);
        let profiles = a.profiles;
        for action in [
            Action::Updates,
            Action::Connect,
            Action::Record,
            Action::Arm,
            Action::Preset(2),
            Action::Channel(3),
        ] {
            a.action(action);
            assert!(a.modal == Modal::Guide);
            assert!(a.link.is_none() && a.scan.is_none() && !a.hub.live.busy());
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
        for _ in 0..SAMPLES {
            a.tick();
        }
        assert!(!a.active());
        assert!(a.history.is_empty());
        assert_eq!((a.rpm, a.applied), (0, 0));
        assert_eq!(a.ctl.reading.duty, 0.);
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn gaming_selection_cannot_arm_a_monitor_only_output() {
        let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
        let mut a = App::new();
        a.scan = Some(link::Scan::spawn(fake).unwrap());
        a.modal = Modal::Devices;
        while !a.scan.as_ref().unwrap().ready {
            a.tick();
            thread::sleep(Duration::from_millis(10));
        }
        a.action(Action::Monitor);
        assert!(a.link.is_none(), "No automatic fan selection");
        a.action(Action::Fan(1));
        a.action(Action::Mode(true));
        a.action(Action::Monitor);
        while a.history.len() < 3 {
            thread::sleep(Duration::from_millis(20));
            a.live_tick().unwrap();
        }
        assert_eq!(a.header(), "GPU fan");
        assert_eq!(a.ctl.reading.raw, 79.);
        assert!(a.link.as_ref().unwrap().gaming);
        a.action(Action::Confirm);
        a.action(Action::Arm);
        assert!(!a.active());
        a.stop();
        a.tick();
        assert!(a.history.is_empty());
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
            let len = a.history.len();
            for _ in 0..100 {
                thread::sleep(Duration::from_millis(20));
                a.live_tick().unwrap();
                if a.history.len() > len {
                    return;
                }
            }
            panic!("Mock fan did not reply");
        };
        for _ in 0..3 {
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
        assert!(a.update_blocker().is_none());
        a.updates.installed_for_test();
        assert!(a.restart_blocker().is_some());
        wait(&mut a);
        a.action(Action::Cancel);
        assert!(a.active() && a.modal == Modal::None);
        a.action(Action::Preset(2));
        a.action(Action::Channel(2));
        assert_eq!(a.profiles, Profiles::default());
        wait(&mut a);
        wait(&mut a);
        assert_eq!(a.applied, 100);
        assert_eq!(a.rpm, 900);
        a.action(Action::Updates);
        a.action(Action::Disconnect);
        assert!(a.link.is_none() && a.modal == Modal::None);
    }
}
