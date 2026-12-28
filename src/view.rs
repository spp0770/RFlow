//! Shared, native interface. Only the visible screen registers hit targets.
use crate::{
    app::*,
    hub::{Nav, Tab},
    logs::Unit,
    paint::*,
};
use Action::*;
use rflow::{CHANNELS, Curve, LIMITS, PRESETS};

mod dashboard;
mod editor;
mod recordings;
#[cfg(windows)]
mod sensor_access;
mod welcome;

const BG: u32 = 0xff101119;
const PANEL: u32 = 0xff1a1c28;
const EDGE: u32 = 0xff282b3c;
const LINE: u32 = 0xff303349;
const LIT: u32 = 0xff363a51;
const FG: u32 = 0xfff1f3fc;
const DIM: u32 = 0xffb5bad1;
const FAINT: u32 = 0xff9399b6;
const MINT: u32 = 0xff97efbc;
const DEEP: u32 = 0xff1d3b35;
const BLUE: u32 = 0xffaba8ff;
const GOLD: u32 = 0xffffbe80;
const ALERT: u32 = 0xffff948f;

fn tone(unit: Unit) -> u32 {
    match unit {
        Unit::Rpm => MINT,
        Unit::Percent => BLUE,
        Unit::Celsius => GOLD,
    }
}
fn bounds(lo: f32, hi: f32, unit: Unit) -> (f32, f32) {
    let pad = ((hi - lo) * 0.1).max(match unit {
        Unit::Rpm => 100.,
        Unit::Percent => 5.,
        Unit::Celsius => 2.,
    });
    (
        if lo >= 0. {
            (lo - pad).max(0.)
        } else {
            lo - pad
        },
        hi + pad,
    )
}

pub fn draw(app: &mut App, c: &Canvas) {
    app.hub.sensors.sync(&app.hub.live);
    let mut v = View {
        c,
        zones: std::mem::take(&mut app.zones),
        a: app,
    };
    v.zones.clear();
    if app.modal == Modal::Guide {
        v.welcome();
        app.zones = v.zones;
        return;
    }
    v.header();
    match app.hub.tab {
        Tab::Live => v.overview(),
        Tab::Curves => v.editor(),
        Tab::Sessions => v.sessions(),
        Tab::Compare => v.compare(),
    }
    if app.modal != Modal::None {
        v.zones.clear();
        v.overlay();
    }
    app.zones = v.zones;
}

struct View<'a> {
    c: &'a Canvas,
    a: &'a App,
    zones: Vec<(Box2, Action)>,
}

impl View<'_> {
    fn panel(&self, [x, y, w, h]: Box2) {
        self.c.rect([x, y, w, h], 16., EDGE);
        self.c.rect([x + 1., y + 1., w - 2., h - 2.], 15., PANEL);
    }
    fn button(&mut self, b: Box2, label: &str, act: Action, color: u32) {
        let c = self.c;
        let enabled = act != Nothing;
        let hover = enabled && act == self.a.hover;
        let (bg, fg) = match color {
            _ if !enabled => (EDGE, FAINT),
            MINT => (if hover { 0xffb8ffd4 } else { MINT }, BG),
            ALERT => (if hover { 0xff633832 } else { 0xff482e2b }, ALERT),
            DEEP => (if hover { 0xff295346 } else { DEEP }, MINT),
            _ => (if hover { LIT } else { EDGE }, FG),
        };
        c.rect(b, 9., bg);
        c.text(b, label, 14., fg, true, CENTER);
        if enabled {
            self.zones.push((b, act));
        }
    }

    fn pager(&mut self, x: f32, y: f32, page: usize, pages: usize, prev: Nav, next: Nav) {
        if pages <= 1 {
            return;
        }
        self.button(
            [x, y, 33., 32.],
            "‹",
            if page > 0 { Go(prev) } else { Nothing },
            EDGE,
        );
        self.c.text(
            [x + 33., y, 70., 32.],
            &format!("{} / {}", page + 1, pages),
            13.,
            DIM,
            true,
            CENTER,
        );
        self.button(
            [x + 103., y, 33., 32.],
            "›",
            if page + 1 < pages { Go(next) } else { Nothing },
            EDGE,
        );
    }
    fn choice(&mut self, b: Box2, text: &str, action: Action, on: bool) {
        if on || action != Nothing && self.a.hover == action {
            self.c.rect(b, 8., if on { DEEP } else { EDGE });
        }
        self.c
            .text(b, text, 15., if on { MINT } else { DIM }, true, CENTER);
        if action != Nothing {
            self.zones.push((b, action))
        }
    }
    fn restore_button(&mut self) {
        self.button([588., 18., 145., 38.], "Restore & stop", Disconnect, ALERT);
    }

    fn header(&mut self) {
        use crate::live::clock;
        let (a, c) = (self.a, self.c);
        c.clear(BG);
        c.logo(49., 37., 19., MINT);
        c.text([76., 15., 89., 43.], "RFlow", 25., FG, true, LEFT);
        c.rect([0., 75., WIDTH, 1.], 0., EDGE);
        let current = if a.hub.tab == Tab::Compare {
            Tab::Sessions
        } else {
            a.hub.tab
        };
        for (tab, name, x, w) in [
            (Tab::Live, "Overview", 185., 122.),
            (Tab::Curves, "Fan curve", 311., 119.),
            (Tab::Sessions, "Recordings", 434., 132.),
        ] {
            let action = Go(Nav::Tab(tab));
            let b = [x, 16., w, 42.];
            let on = current == tab;
            if a.hover == action {
                c.rect(b, 10., PANEL);
            }
            c.text(b, name, 16., if on { FG } else { DIM }, true, CENTER);
            if on {
                c.rect([x + 23., 72., w - 46., 4.], 2., MINT);
            }
            self.zones.push((b, action));
        }
        let live = &a.hub.live;
        if a.active() {
            self.restore_button();
        } else {
            let (col, state) = if live.stale() {
                (GOLD, "Stale data")
            } else if live.ready() {
                (MINT, "Monitoring")
            } else if !live.history.is_empty() && live.last.is_none() {
                (BLUE, "Replay")
            } else if live.names.is_empty() && live.error.is_empty() {
                (FAINT, "Detecting")
            } else {
                (FAINT, "Offline")
            };
            let x = if live.busy() { 623. } else { 701. };
            c.dot([x, 37.], 4., col);
            c.text([x + 12., 16., 108., 42.], state, 14., col, true, LEFT);
        }
        if live.busy() {
            self.button(
                [748., 18., 112., 38.],
                "Mark burst",
                if live.pending { Nothing } else { MarkBurst },
                DEEP,
            );
            self.button(
                [870., 18., 138., 38.],
                &format!("Stop  {}", clock(live.seconds)),
                if live.pending { Nothing } else { Record },
                ALERT,
            );
        } else {
            let duration = if a.hub.duration == crate::hub::DURATIONS.len() - 1 {
                "24 h max"
            } else {
                crate::hub::DURATION_NAMES[a.hub.duration]
            };
            self.button(
                [836., 17., 172., 40.],
                &format!("Record  ·  {duration}"),
                if live.ready() { Record } else { Nothing },
                DEEP,
            );
        }
    }

    fn devices(&mut self) {
        let (a, c) = (self.a, self.c);
        let panel = [135., 83., 770., 586.];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        c.text(
            [164., 103., 540., 42.],
            "Which fan do you want to monitor?",
            23.,
            FG,
            true,
            LEFT,
        );
        self.button([163., 608., 108., 38.], "Cancel", Cancel, EDGE);
        let Some(s) = a.scan.as_ref().filter(|s| s.ready) else {
            c.text(
                [165., 193., 705., 44.],
                "Reading temperatures, fan speeds and available controls…",
                15.,
                DIM,
                false,
                CENTER,
            );
            return;
        };
        c.text(
            [165., 148., 690., 25.],
            &format!("CPU    {}", s.cpu),
            14.,
            DIM,
            false,
            LEFT,
        );
        let gpu = s.gpu != "-";
        c.text(
            [165., 172., 690., 25.],
            &format!(
                "GPU    {}",
                if gpu {
                    &s.gpu
                } else {
                    "No compatible temperature sensor"
                }
            ),
            14.,
            DIM,
            false,
            LEFT,
        );
        self.button(
            [166., 209., 151., 36.],
            "CPU only",
            Mode(false),
            if a.gaming { EDGE } else { DEEP },
        );
        self.button(
            [326., 209., 232., 36.],
            "Hotter of CPU and GPU",
            if gpu { Mode(true) } else { Nothing },
            if a.gaming { DEEP } else { EDGE },
        );
        c.text(
            [580., 209., 295., 36.],
            CHANNELS[a.profiles.selected],
            14.,
            MINT,
            true,
            RIGHT,
        );
        let start = 5 * a.page;
        for (j, f) in s.fans.iter().enumerate().skip(start).take(5) {
            let y = 261. + (j - start) as f32 * 49.;
            let b = [163., y, 714., 44.];
            c.rect(
                b,
                7.,
                if a.fan == Some(j) {
                    DEEP
                } else if a.hover == Fan(j) {
                    LIT
                } else {
                    EDGE
                },
            );
            c.text([175., y, 427., 44.], &f.name, 14., FG, true, LEFT);
            c.text(
                [602., y, 122., 44.],
                &if f.rpm > 0 {
                    format!("{} RPM", f.rpm)
                } else {
                    "—".into()
                },
                14.,
                DIM,
                false,
                RIGHT,
            );
            c.text(
                [730., y, 134., 44.],
                if f.writable() {
                    "Control available"
                } else {
                    "Monitor only"
                },
                13.,
                if f.writable() { MINT } else { GOLD },
                true,
                RIGHT,
            );
            self.zones.push((b, Fan(j)));
        }
        let reason = match a.fan.map(|i| &s.fans[i]) {
            None => "Choose a fan. Monitoring won’t change its speed.",
            Some(f) if f.writable() => a.guide.device_advice(),
            Some(f) => &f.reason,
        };
        c.text([163., 511., 714., 36.], reason, 14., DIM, false, LEFT);
        let pages = s.fans.len().div_ceil(5);
        if pages > 1 {
            self.button(
                [165., 556., 100., 33.],
                "Previous",
                if a.page > 0 {
                    Page(a.page - 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            self.button(
                [273., 556., 84., 33.],
                "Next",
                if a.page + 1 < pages {
                    Page(a.page + 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            c.text(
                [366., 556., 149., 33.],
                &format!("{} of {pages}", a.page + 1),
                14.,
                DIM,
                false,
                LEFT,
            );
        }
        self.button(
            [675., 608., 202., 38.],
            "Monitor this fan",
            if a.fan.is_some() { Monitor } else { Nothing },
            MINT,
        );
    }

    fn updates(&mut self) {
        let (a, c) = (self.a, self.c);
        let updates = &a.updates;
        if a.active() {
            self.restore_button();
        }
        let panel = [196., 237., 648., 270.];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        c.logo(246., 284., 18., MINT);
        c.text(
            [278., 262., 280., 43.],
            "RFlow updates",
            23.,
            FG,
            true,
            LEFT,
        );
        c.text(
            [610., 262., 202., 43.],
            concat!("Running v", env!("CARGO_PKG_VERSION")),
            14.,
            DIM,
            false,
            RIGHT,
        );
        let color = if updates.failed() {
            GOLD
        } else if updates.busy() {
            BLUE
        } else if updates.available() || updates.installed() {
            MINT
        } else {
            FG
        };
        let status = updates.message();
        let split = status
            .char_indices()
            .nth(65)
            .and_then(|(i, _)| status[..i].rfind(' '));
        let (first, second) = status.split_at(split.unwrap_or(status.len()));
        c.text([228., 320., 584., 27.], first, 16., color, true, LEFT);
        c.text(
            [228., 345., 584., 27.],
            second.trim_start(),
            16.,
            color,
            true,
            LEFT,
        );

        let mut detail = if a.active() {
            "Close keeps fan control on. Esc restores the previous fan setting."
        } else {
            ""
        };
        let (button, action, note) = if updates.reopening {
            ("Restarting…", Nothing, "Opening the new version of RFlow.")
        } else if updates.installed() {
            let reason = a.restart_blocker();
            (
                if updates.failed() {
                    "Retry restart"
                } else {
                    "Restart now"
                },
                if reason.is_none() {
                    RestartUpdated
                } else {
                    Nothing
                },
                reason.unwrap_or(if updates.failed() {
                    "You can also quit RFlow and open it again later."
                } else {
                    "Restart RFlow now or use the update next time you open it."
                }),
            )
        } else if updates.installing() {
            (
                "Updating…",
                Nothing,
                "You can close this panel while the update finishes.",
            )
        } else if updates.busy() {
            (
                "Checking…",
                Nothing,
                "You can close this panel while RFlow checks GitHub.",
            )
        } else if updates.can_install() {
            let reason = a.update_blocker();
            let note = if updates.failed() {
                "Retry the download or check GitHub for a newer release."
            } else if a.active() {
                "The update takes effect the next time you open RFlow."
            } else {
                "Your saved curves stay in place. Restart RFlow when you’re ready."
            };
            #[cfg(windows)]
            let note = if updates.startup_only() {
                "Use this version at sign-in. Your saved CPU_FAN curve stays in place."
            } else if a.startup.mode == crate::startup::Mode::Cpu && !a.machine.admin {
                "Windows may ask for administrator access to update CPU_FAN startup."
            } else {
                note
            };
            if updates.failed() {
                self.button([334., 437., 137., 39.], "Check again", CheckUpdates, EDGE);
            }
            (
                if updates.failed() {
                    "Retry update"
                } else {
                    "Update now"
                },
                if reason.is_none() {
                    InstallUpdate
                } else {
                    Nothing
                },
                reason.unwrap_or(note),
            )
        } else if updates.available() {
            if !a.can_view_release() {
                detail = "Visit github.com/spp0770/RFlow/releases in your browser.";
            }
            (
                "Check again",
                CheckUpdates,
                "RFlow can’t verify this download yet. Check again later.",
            )
        } else {
            (
                if updates.failed() {
                    "Try again"
                } else {
                    "Check for updates"
                },
                CheckUpdates,
                "RFlow only checks when you ask. You decide what to install.",
            )
        };
        let y = if second.is_empty() { 354. } else { 372. };
        c.text([228., y, 584., 25.], note, 14., DIM, false, LEFT);
        c.text([228., y + 24., 584., 25.], detail, 14., DIM, false, LEFT);
        self.button([228., 437., 94., 39.], "Close", Cancel, EDGE);
        if a.can_view_release() {
            self.button([482., 437., 148., 39.], "View on GitHub", OpenRelease, EDGE);
        }
        self.button([642., 437., 170., 39.], button, action, MINT);
    }

    fn overlay(&mut self) {
        let (a, c) = (self.a, self.c);
        self.zones.push(([0., 0., WIDTH, HEIGHT], Cancel));
        if a.modal == Modal::Headers {
            self.panel([206., 145., 176., 176.]);
            self.zones.push(([206., 145., 176., 176.], Nothing));
            for (i, name) in CHANNELS.iter().enumerate() {
                let b = [213., 152. + 41. * i as f32, 162., 39.];
                let on = a.profiles.selected == i;
                if on || a.hover == Channel(i) {
                    c.rect(b, 6., if on { DEEP } else { LIT });
                }
                c.text(b, name, 14., if on { MINT } else { FG }, true, CENTER);
                self.zones.push((b, Channel(i)));
            }
            return;
        }
        c.rect([0., 0., WIDTH, HEIGHT], 0., 0xc4090a12);
        if a.modal == Modal::Updates {
            self.updates();
            return;
        }
        if a.modal == Modal::Devices {
            self.devices();
            return;
        }
        let panel = [212., 157., 616., 430.];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        let title = match a.modal {
            Modal::Arm => "Enable fan control?",
            Modal::Error => "RFlow needs your attention",
            _ => "Connect hardware",
        };
        c.text([244., 183., 540., 42.], title, 24., FG, true, LEFT);
        let row = |i: f32, label: &str, value: &str, col| {
            let y = 257. + i * 37.;
            c.text([244., y, 167., 31.], label, 14., FAINT, false, LEFT);
            c.text([402., y, 391., 31.], value, 14., col, true, RIGHT);
        };
        let line =
            |y: f32, v: &str, color| c.text([244., y, 550., 29.], v, 14., color, false, LEFT);
        match a.modal {
            Modal::Setup => {
                let m = &a.machine;
                line(
                    222.,
                    "Start by checking the fan speed. You can enable control later.",
                    DIM,
                );
                row(0., "Motherboard", &m.board, FG);
                row(1., "Processor", &m.cpu, FG);
                row(2., "Profile", a.header(), MINT);
                if cfg!(target_os = "linux") {
                    row(3., "Hardware adapter", "Linux hwmon", FG);
                    row(
                        4.,
                        "Sensor interface",
                        &m.driver,
                        if m.ready() { MINT } else { GOLD },
                    );
                    row(5., "Permissions", "Checked for each fan", DIM);
                    line(
                        481.,
                        "Read-only devices stay available for monitoring.",
                        DIM,
                    );
                } else {
                    row(
                        3.,
                        "Hardware adapter",
                        if !crate::link::legacy() {
                            "Built-in Rust worker"
                        } else if m.installed {
                            "LibreHardwareMonitor 0.9.6"
                        } else {
                            "Missing"
                        },
                        if m.installed { FG } else { GOLD },
                    );
                    row(
                        4.,
                        "PawnIO driver",
                        if m.driver.is_empty() {
                            "Not installed"
                        } else {
                            &m.driver
                        },
                        if m.driver.is_empty() { GOLD } else { FG },
                    );
                    row(
                        5.,
                        "Administrator",
                        if m.admin { "Yes" } else { "No" },
                        if m.admin { FG } else { GOLD },
                    );
                    let hint = if !m.installed {
                        "Legacy adapter missing. Reopen RFlow without --legacy."
                    } else if !m.ready() && crate::link::legacy() {
                        "Open the native RFlow app to set up sensor access."
                    } else if !m.ready() {
                        "Use Sensor access to check PawnIO and Windows permissions."
                    } else {
                        "Close other fan controllers. Verify the header before taking control."
                    };
                    line(481., hint, GOLD);
                }
                if m.ready() {
                    self.button([611., 523., 182., 39.], "Scan hardware", Scan, MINT);
                }
                #[cfg(windows)]
                if !m.ready() && !crate::link::legacy() {
                    self.button(
                        [581., 523., 212., 39.],
                        if a.updates.installing() {
                            "Wait for update"
                        } else if a.hub.live.busy() {
                            "Stop recording first"
                        } else {
                            "Sensor access"
                        },
                        if a.updates.installing() || a.hub.live.busy() {
                            Nothing
                        } else {
                            Access(crate::access::Request::Show)
                        },
                        DEEP,
                    );
                }
            }
            Modal::Arm => {
                line(
                    226.,
                    "Experimental hardware control. Confirm all of the following first.",
                    GOLD,
                );
                row(0., "Target", a.header(), MINT);
                row(1., "Current speed", &format!("{} RPM", a.rpm), FG);
                line(
                    345.,
                    "•  I verified this PWM / RPM pair is a fan and ruled out a pump.",
                    FG,
                );
                line(
                    381.,
                    "•  The fan spins reliably at 40% and other controllers are closed.",
                    FG,
                );
                line(
                    417.,
                    "•  Full speed at 83°C suits this CPU. I can verify fan response.",
                    FG,
                );
                line(
                    460.,
                    "The fan starts at 100%. Esc requests the original setting.",
                    DIM,
                );
                line(
                    484.,
                    "A driver or adapter crash can require a reboot.",
                    GOLD,
                );
                self.button(
                    [568., 523., 225., 39.],
                    "Confirm & enable",
                    if a.link.as_ref().is_some_and(|l| l.can_arm()) {
                        Arm
                    } else {
                        Nothing
                    },
                    MINT,
                );
            }
            Modal::Error => {
                line(248., "Hardware control is off in RFlow.", GOLD);
                let mut rest = a.message.as_str();
                for i in 0..5 {
                    let end = rest.char_indices().nth(65).map_or(rest.len(), |p| p.0);
                    line(292. + 27. * i as f32, &rest[..end], FG);
                    rest = &rest[end..];
                }
                line(
                    468.,
                    "If restoration is uncertain, check fan speed and reboot if necessary.",
                    GOLD,
                );
            }
            _ => {}
        }
        self.button([247., 523., 119., 39.], "Close", Cancel, EDGE);
    }
}
