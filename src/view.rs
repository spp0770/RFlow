//! Shared, native interface. Only the visible screen registers hit targets.
use crate::{
    app::*,
    hub::{Nav, Tab},
    paint::*,
};
use Action::*;
use rflow::{CHANNELS, Curve, LIMITS, PRESETS};

mod calibration;
mod dashboard;
mod editor;
mod graphics;
#[cfg(windows)]
mod sensor_access;
mod welcome;

const BG: u32 = 0xff101119;
const PANEL: u32 = 0xff1a1c28;
const EDGE: u32 = 0xff292e40;
const LINE: u32 = 0xff363d51;
const LIT: u32 = 0xff414c64;
const FG: u32 = 0xfff1f3fc;
const DIM: u32 = 0xffb5bad1;
const FAINT: u32 = 0xff9399b6;
const MINT: u32 = 0xff97efbc;
const DEEP: u32 = 0xff1b3d39;
const BLUE: u32 = 0xffaba8ff;
const GOLD: u32 = 0xffffbe80;
const ALERT: u32 = 0xffff948f;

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
        Tab::Live => v.sensors(),
        Tab::Curves => v.editor(),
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
        self.c.cut([x, y, w, h], 22., LIT);
        self.c.cut([x + 1., y + 1., w - 2., h - 2.], 21.5, PANEL);
        self.c.rect([x, y, (w * 0.22).min(106.), 4.], 0., MINT);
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
        c.cut(b, 9., bg);
        if matches!(label, "‹" | "›") {
            let s = if label == "‹" { -1. } else { 1. };
            let [x, y, w, h] = b;
            let (u, v) = (x + w / 2., y + h / 2.);
            c.poly(
                &[
                    [u - s * 4., v - 6.],
                    [u + s * 3., v - 6.],
                    [u + s * 7., v],
                    [u + s * 3., v + 6.],
                    [u - s * 4., v + 6.],
                ],
                fg,
            );
        } else {
            c.text(b, label, 14., fg, true, CENTER);
        }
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
        let (bg, ink) = if on {
            (MINT, BG)
        } else if action == Nothing {
            (PANEL, FAINT)
        } else if self.a.hover == action {
            (LIT, FG)
        } else {
            (EDGE, FG)
        };
        self.c.tab(b, bg);
        self.c
            .text(b, &text.to_ascii_uppercase(), 14., ink, true, CENTER);
        if action != Nothing {
            self.zones.push((b, action))
        }
    }
    fn restore_button(&mut self) {
        self.button([831., 22., 177., 38.], "Restore & stop", Disconnect, ALERT);
    }

    fn header(&mut self) {
        let (a, c) = (self.a, self.c);
        c.clear(BG);
        c.kicker([32., 11., 230., 17.], "RFLOW", MINT);
        c.pointer([32., 36.], 25., MINT);
        c.head(
            [53., 23., 307., 48.],
            match a.hub.tab {
                Tab::Curves => "FAN CURVE",
                Tab::Live => "SENSORS",
            },
            34.,
            FG,
            LEFT,
        );
        #[cfg(windows)]
        let retry = a.startup.retry_pending();
        #[cfg(not(windows))]
        let retry = false;
        let active = a.active();
        c.flow([319., 10., if active || retry { 334. } else { 478. }, 53.]);
        let (mode, ink) = if retry {
            ("PAUSED", GOLD)
        } else if active
            && a.link
                .as_ref()
                .is_some_and(|l| l.handed_off() && l.targets.iter().all(|t| t.sample.applied == 0))
        {
            ("DRIVER AUTO", GOLD)
        } else if active {
            ("CONTROL ACTIVE", MINT)
        } else if a.link.is_some() {
            ("PREVIEW", BLUE)
        } else {
            ("MONITORING", DIM)
        };
        let x = if active || retry { 660. } else { 848. };
        c.text([x, 15., 160., 26.], mode, 14., ink, true, RIGHT);
        if retry {
            self.button([831., 22., 177., 38.], "Cancel retry", Disconnect, EDGE);
        } else {
            if active {
                self.restore_button();
            }
            let b = [x + 56., 40., 104., 25.];
            c.text(
                b,
                concat!("v", env!("CARGO_PKG_VERSION")),
                14.,
                if a.hover == Updates { MINT } else { FAINT },
                true,
                RIGHT,
            );
            self.zones.push((b, Updates));
        }
        c.rect([32., 73., 976., 2.], 0., DIM);
        let (label, update, highlighted) = if a.updates.installing() {
            ("UPDATING…", Updates, true)
        } else if a.updates.installed() {
            ("UPDATE INSTALLED", Updates, true)
        } else if a.updates.busy() {
            ("CHECKING…", Updates, false)
        } else if a.updates.failed() {
            ("REVIEW UPDATE", Updates, false)
        } else if a.updates.available() {
            ("UPDATE AVAILABLE", Updates, true)
        } else {
            ("CHECK FOR UPDATES", CheckUpdates, false)
        };
        let setup = if a.guide_available() {
            Guide(crate::guide::Command::Open)
        } else {
            Nothing
        };
        for (x, w, name, action) in [
            (32., 237., "FAN CURVE", Go(Nav::Tab(Tab::Curves))),
            (275., 218., "SENSORS", Go(Nav::Tab(Tab::Live))),
            (499., 224., "SETUP GUIDE", setup),
            (729., 279., label, if retry { Nothing } else { update }),
        ] {
            let b = [x, 82., w, 40.];
            let on = action == Go(Nav::Tab(a.hub.tab));
            let (fill, ink) = if on {
                (MINT, BG)
            } else if action == Nothing {
                (PANEL, FAINT)
            } else if action == a.hover {
                (LIT, FG)
            } else if action == Updates && highlighted {
                (DEEP, MINT)
            } else {
                (EDGE, FG)
            };
            c.tab(b, fill);
            c.text([x + 11., 81., w - 29., 40.], name, 18., ink, true, LEFT);
            if on {
                c.pointer([x + w - 26., 96.], 14., BG);
            }
            if action != Nothing {
                self.zones.push((b, action));
            }
        }
    }

    fn devices(&mut self) {
        let (a, c) = (self.a, self.c);
        let panel = if a.groups.menu.is_some() {
            [135., 83., 770., 586.]
        } else {
            [75., 83., 890., 586.]
        };
        self.panel(panel);
        self.zones.push((panel, Nothing));
        if let Some(scan) = &a.scan
            && let Some(id) = a.groups.menu
        {
            c.head([161., 103., 702., 42.], "CHOOSE A CURVE", 24., FG, LEFT);
            c.text(
                [164., 151., 705., 31.],
                &scan.fans[id].name,
                17.,
                MINT,
                true,
                LEFT,
            );
            c.text([164.,185.,705.,26.],"Pick a shared curve to run fans together, or an unused curve for independent control.",15.,DIM,false,LEFT);
            for k in 0..crate::worker::MAX_FANS {
                let x = 164. + 360. * (k % 2) as f32;
                let y = 231. + 88. * (k / 2) as f32;
                let b = [x, y, 350., 79.];
                let on = a.groups.group(id) == Some(k);
                let mut names = a
                    .groups
                    .picks
                    .iter()
                    .filter(|p| p.1 == k)
                    .map(|p| scan.fans[p.0].name.as_str());
                let name = match names.next() {
                    Some(first) => {
                        let n = names.count();
                        if n > 0 {
                            format!("{} fans sharing this curve", n + 1)
                        } else {
                            first.to_string()
                        }
                    }
                    None => "Unused".to_string(),
                };
                c.tab(
                    b,
                    if on {
                        DEEP
                    } else if a.hover == Assign(k) {
                        LIT
                    } else {
                        EDGE
                    },
                );
                c.text(
                    [x + 15., y + 7., 316., 31.],
                    &format!("Curve {}", k + 1),
                    16.,
                    if on { MINT } else { FG },
                    true,
                    LEFT,
                );
                c.text([x + 15., y + 38., 316., 28.], &name, 14., DIM, false, LEFT);
                self.zones.push((b, Assign(k)));
            }
            self.button([163., 608., 108., 38.], "Back", Cancel, EDGE);
            return;
        }
        c.head([102., 103., 580., 42.], "CHOOSE FANS", 24., FG, LEFT);
        self.button([105., 608., 108., 38.], "Cancel", Cancel, EDGE);
        let Some(s) = a.scan.as_ref().filter(|s| s.ready) else {
            c.text(
                [165., 193., 705., 44.],
                "Checking fans and temperature sensors…",
                15.,
                DIM,
                false,
                CENTER,
            );
            return;
        };
        let count = a.groups.picks.len();
        let grouped = count > 1
            || a.groups.has_import()
            || a.groups.picks.first().is_some_and(|p| s.fans[p.0].gpu);
        let missing_gpu = a.groups.missing_gpu(s);
        let mixed = |slot| {
            a.groups
                .picks
                .iter()
                .any(|&(i, k)| k == slot && s.fans[i].gpu)
                && a.groups
                    .picks
                    .iter()
                    .any(|&(i, k)| k == slot && !s.fans[i].gpu)
        };
        c.text([104.,147.,827.,26.],
            "Fans on the same curve share a temperature source. Use separate curves for independent control.",
            15.,DIM,false,LEFT);
        c.text([104.,177.,827.,26.],if missing_gpu{
                "GPU temperature is unavailable. Select CPU for the affected curves or reconnect the GPU."
            } else if a.groups.picks.iter().any(|p|mixed(p.1)) {
                "Mixed curves always include their GPU fans. Choose Linked for those GPUs or All for every GPU."
            } else if s.cpu=="-"{
                "Graphics card fans use their own GPU temperature."
            } else if !s.has_gpu_temp(){
                "Only CPU temperature is available for motherboard fans."
            } else {
                "CPU + GPU uses whichever is hotter. The GPU fans can stay under automatic control."
            },14.,if missing_gpu{GOLD}else{DIM},false,LEFT);
        #[cfg(windows)]
        if !a.machine.ready() && !crate::link::legacy() {
            self.button(
                [739., 104., 196., 36.],
                "Enable board sensors",
                SensorSetup,
                EDGE,
            )
        } else if count == 0 && a.startup.can_load_fans() {
            self.button([739., 104., 196., 36.], "Load startup fans", LoadFans, DEEP)
        }
        c.kicker([105., 216., 260., 27.], "FAN", DIM);
        c.kicker([551., 216., 232., 27.], "TEMPERATURE", DIM);
        c.kicker([791., 216., 144., 27.], "CURVE", DIM);
        let start = 5 * a.page;
        for (j, f) in s.fans.iter().enumerate().skip(start).take(5) {
            let y = 253. + (j - start) as f32 * 49.;
            let slot = a.groups.group(j);
            let on = slot.is_some();
            let bg = if a.hover == Fan(j) {
                LIT
            } else if on {
                DEEP
            } else {
                EDGE
            };
            c.cut([105., y, 440., 44.], 10., bg);
            let col = if on {
                MINT
            } else if f.writable() {
                DIM
            } else {
                FAINT
            };
            c.rect([118., y + 13., 18., 18.], 0., col);
            if on {
                c.line(&[[122., y + 22.], [125., y + 25.], [132., y + 18.]], 2., BG)
            } else {
                c.rect([119.5, y + 14.5, 15., 15.], 0., bg)
            }
            c.text(
                [146., y, 286., 44.],
                &f.name,
                14.,
                if f.writable() { FG } else { DIM },
                true,
                LEFT,
            );
            c.text(
                [432., y, 113., 44.],
                &if f.rpm > 0 {
                    format!("{} RPM", f.rpm)
                } else {
                    "—".into()
                },
                14.,
                DIM,
                false,
                CENTER,
            );
            self.zones
                .push(([105., y, if on { 440. } else { 830. }, 44.], Fan(j)));
            if let Some(slot) = slot
                && !f.gpu
                && (s.has_gpu_temp() || a.groups.sources.hotter(slot))
            {
                let both = mixed(slot);
                let hotter = a.groups.sources.hotter(slot);
                self.choice(
                    [551., y, if both { 121. } else { 79. }, 44.],
                    if both { "CPU + linked" } else { "CPU" },
                    Source(j, false),
                    !hotter,
                );
                self.choice(
                    [
                        if both { 677. } else { 635. },
                        y,
                        if both { 108. } else { 150. },
                        44.,
                    ],
                    if both { "CPU + all" } else { "CPU + GPU" },
                    if s.has_gpu_temp() {
                        Source(j, true)
                    } else {
                        Nothing
                    },
                    hotter,
                );
            } else {
                c.cut([551., y, 234., 44.], 10., if on { DEEP } else { PANEL });
                let kind = if !on && !f.writable() {
                    "Read only"
                } else if slot.is_some_and(mixed) {
                    "Shared with CPU"
                } else if f.gpu {
                    "GPU"
                } else if on {
                    "CPU"
                } else {
                    "—"
                };
                c.text(
                    [551., y, 234., 44.],
                    kind,
                    14.,
                    if f.gpu { BLUE } else { DIM },
                    true,
                    CENTER,
                );
            }
            if let Some(slot) = slot
                && grouped
                && f.writable()
            {
                self.button(
                    [791., y, 144., 44.],
                    &format!("Curve {}   ›", slot + 1),
                    GroupMenu(j),
                    MINT,
                );
            } else {
                c.tab([791., y, 144., 44.], if on { DEEP } else { PANEL });
                let label = if on && !f.writable() {
                    "Read only"
                } else if on {
                    CHANNELS[a.profiles.selected]
                } else {
                    "—"
                };
                c.text(
                    [791., y, 144., 44.],
                    label,
                    14.,
                    if on { MINT } else { DIM },
                    true,
                    CENTER,
                );
            }
        }
        let reason = match a.fan.map(|i| &s.fans[i]) {
            Some(f) if !f.writable() => &f.reason,
            Some(f) if a.hub.live.risks.waiting(&f.name) => {
                "High or steady speed. Let the PC idle during preview so RFlow can check again."
            }
            _ if count == 0 && !a.message.is_empty() => &a.message,
            _ if count == crate::worker::MAX_FANS => {
                "Eight fans selected. Clear a checkmark to choose a different fan."
            }
            _ if grouped => {
                "Select a curve number to group fans. Each curve follows its hottest selected input."
            }
            Some(_) => a.guide.device_advice(),
            None => {
                "Previewing a curve won’t change fan speeds. Leave pumps and unfamiliar fans alone."
            }
        };
        c.text([103., 506., 834., 36.], reason, 14., DIM, false, LEFT);
        let pages = s.fans.len().div_ceil(5);
        if pages > 1 {
            self.button(
                [105., 552., 100., 33.],
                "Previous",
                if a.page > 0 {
                    Page(a.page - 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            self.button(
                [213., 552., 84., 33.],
                "Next",
                if a.page + 1 < pages {
                    Page(a.page + 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            c.text(
                [306., 552., 149., 33.],
                &format!("{} of {pages}", a.page + 1),
                14.,
                DIM,
                false,
                LEFT,
            );
        }
        c.text(
            [700., 551., 232., 33.],
            &format!("{count} selected"),
            14.,
            if count > 0 { MINT } else { DIM },
            true,
            RIGHT,
        );
        self.button(
            [733., 608., 202., 38.],
            if count > 1 {
                "Preview fans"
            } else {
                "Preview fan"
            },
            if count > 0 && !missing_gpu {
                Monitor
            } else {
                Nothing
            },
            MINT,
        );
    }
    fn confirm_fans(&mut self) {
        let (a, c) = (self.a, self.c);
        let Some(l) = &a.link else { return };
        let shift = (8 - l.targets.len()) as f32 * 19.5;
        let b = [149., 56. + shift, 742., 642. - 2. * shift];
        self.panel(b);
        self.zones.push((b, Nothing));
        c.head(
            [176., 77. + shift, 660., 41.],
            "ENABLE FAN CONTROL?",
            24.,
            FG,
            LEFT,
        );
        c.text(
            [179., 124. + shift, 668., 30.],
            "Check every fan below. Pumps and unknown connections must stay off this list.",
            15.,
            GOLD,
            false,
            LEFT,
        );
        for (j, t) in l.targets.iter().enumerate() {
            let y = 166. + shift + j as f32 * 39.;
            c.text([179., y, 269., 36.], &t.fan.name, 14., FG, true, LEFT);
            c.text(
                [451., y, 172., 36.],
                l.source(t.group),
                14.,
                DIM,
                false,
                LEFT,
            );
            c.text(
                [620., y, 119., 36.],
                &format!("{} RPM", t.sample.rpm),
                14.,
                DIM,
                false,
                RIGHT,
            );
            c.text(
                [744., y, 107., 36.],
                &format!("Curve {}", t.group + 1),
                14.,
                MINT,
                true,
                RIGHT,
            );
            c.rect([179., y + 37., 673., 1.], 0., LINE);
        }
        for (j,line) in [
            "I verified these fans can run at the lowest curve speed and no other app controls them.",
            "Fans start at full speed and return to full speed at the emergency limit.",
            "Esc restores automatic control for all selected fans. A driver crash may require a reboot.",
        ].iter().enumerate(){
            c.text([179.,483.-shift+j as f32*30.,680.,28.],line,14.,DIM,false,LEFT);
        }
        c.text(
            [179., 581. - shift, 675., 30.],
            if cfg!(windows) {
                "After checking these fans, you can save them for Windows startup."
            } else {
                "Your selection applies to this session."
            },
            14.,
            FG,
            true,
            LEFT,
        );
        self.button([179., 630. - shift, 112., 40.], "Back", Cancel, EDGE);
        self.button(
            [649., 630. - shift, 202., 40.],
            "Confirm & enable",
            if l.can_arm() { Arm } else { Nothing },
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
        c.rotor([246., 284.], 19., MINT);
        c.head([274., 262., 320., 43.], "RFLOW UPDATES", 23., FG, LEFT);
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
            "Esc closes this dialog. Your fans keep running."
        } else {
            ""
        };
        let (button, action, note) = if updates.restarting() {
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
                } else if a.active() && !a.resumable() {
                    "Restart pauses monitoring and stops manual control. Enable it again afterward."
                } else {
                    "Monitoring and control pause while RFlow restarts."
                }),
            )
        } else if updates.installing() {
            (
                "Updating…",
                Nothing,
                if updates.startup_only() {
                    "Updating the Windows startup copy."
                } else {
                    "RFlow will restart automatically when the update finishes."
                },
            )
        } else if updates.busy() {
            (
                "Checking…",
                Nothing,
                "You can close this panel while RFlow checks GitHub.",
            )
        } else if updates.can_install() {
            let reason = a.update_blocker();
            let note = if updates.startup_only() {
                detail = "Your current session will keep running.";
                "Update the Windows startup copy and keep your saved curves?"
            } else {
                detail = if a.resumable() {
                    "RFlow will check your saved fans again before resuming control."
                } else if a.active() {
                    "Your PC will take over cooling. Enable Control again after the restart."
                } else {
                    "RFlow will restart automatically with your saved settings."
                };
                "Update now? Monitoring and fan control will pause while RFlow restarts."
            };
            if reason.is_some() {
                detail = "";
            }
            if updates.failed() {
                self.button([334., 437., 137., 39.], "Check again", CheckUpdates, EDGE);
            }
            (
                "Yes, update",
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
        self.button(
            [228., 437., 94., 39.],
            if action == InstallUpdate {
                "No"
            } else {
                "Close"
            },
            Cancel,
            EDGE,
        );
        if a.can_view_release() {
            self.button([482., 437., 148., 39.], "View on GitHub", OpenRelease, EDGE);
        }
        self.button([642., 437., 170., 39.], button, action, MINT);
    }

    fn overlay(&mut self) {
        let (a, c) = (self.a, self.c);
        self.zones.push(([0., 0., WIDTH, HEIGHT], Cancel));
        if a.modal == Modal::Headers {
            self.panel([32., 184., 201., 178.]);
            self.zones.push(([32., 184., 201., 178.], Nothing));
            for (i, name) in CHANNELS.iter().enumerate() {
                let b = [39., 191. + 41. * i as f32, 187., 39.];
                let on = a.profiles.selected == i;
                c.cut(
                    b,
                    8.,
                    if on {
                        MINT
                    } else if a.hover == Channel(i) {
                        LIT
                    } else {
                        EDGE
                    },
                );
                c.text(
                    b,
                    &name.to_ascii_uppercase(),
                    14.,
                    if on { BG } else { FG },
                    true,
                    CENTER,
                );
                self.zones.push((b, Channel(i)));
            }
            return;
        }
        c.rect([0., 0., WIDTH, HEIGHT], 0., 0xc4090a12);
        if a.modal == Modal::Calibration {
            self.calibration();
            return;
        }
        if a.modal == Modal::Updates {
            self.updates();
            return;
        }
        if a.modal == Modal::Devices {
            self.devices();
            return;
        }
        if a.modal == Modal::Arm && a.slot().is_some() {
            self.confirm_fans();
            return;
        }
        let panel = [212., 157., 616., 430.];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        let title = match a.modal {
            Modal::Arm => "Enable fan control?",
            _ => "RFlow needs your attention",
        };
        c.head(
            [241., 183., 557., 42.],
            &title.to_ascii_uppercase(),
            23.,
            FG,
            LEFT,
        );
        let row = |i: f32, label: &str, value: &str, col| {
            let y = 257. + i * 37.;
            c.text([244., y, 167., 31.], label, 14., FAINT, false, LEFT);
            c.text([402., y, 391., 31.], value, 14., col, true, RIGHT);
        };
        let line =
            |y: f32, v: &str, color| c.text([244., y, 550., 29.], v, 14., color, false, LEFT);
        match a.modal {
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
                    "•  I’ve checked the emergency limit and can verify fan response.",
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
