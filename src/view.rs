//! Shared, native interface. Only the visible screen registers hit targets.
use crate::{
    app::*,
    hub::{Nav, Tab},
    paint::*,
};
use Action::*;
use rflow::{CHANNELS, Curve, LIMITS, PRESETS};

mod calibration;
mod controls;
mod dashboard;
mod devices;
mod editor;
mod graphics;
#[cfg(windows)]
mod sensor_access;
mod settings;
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
const PICKER_WIDTH: f32 = 890.;
const ASSIGN_WIDTH: f32 = 770.;
const CONFIRM_WIDTH: f32 = 742.;
const CALIBRATION_WIDTH: f32 = 750.;
const UPDATES_WIDTH: f32 = 648.;
const NOTICE_WIDTH: f32 = 616.;

// Break at a word boundary where possible. Driver messages may contain
// Unicode or a single long device path, so always make progress.
fn split_line(text: &str, limit: usize) -> (&str, &str) {
    let Some((end, next)) = text.char_indices().nth(limit.max(1)) else {
        return (text, "");
    };
    let cut = text[..end + next.len_utf8()]
        .rfind(char::is_whitespace)
        .filter(|i| *i > 0)
        .unwrap_or(end);
    (&text[..cut], text[cut..].trim_start())
}

#[test]
fn wrapping_keeps_words_and_unicode_intact() {
    assert_eq!(split_line("Hot GPU recovered", 7), ("Hot GPU", "recovered"));
    assert_eq!(split_line("GPU 50°C steady", 9), ("GPU 50°C", "steady"));
    assert_eq!(split_line("éèèé", 2), ("éè", "èé"));
}

pub fn draw(app: &mut App, c: &Canvas) {
    if app.hub.tab == Tab::Live {
        app.hub.sensors.sync(&app.hub.live);
        app.hub.resize(app.layout);
    }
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
        let layout = app.layout;
        let bounds = [0., 0., layout.width, layout.height];
        v.zones.push((bounds, Cancel));
        if app.modal == Modal::Headers {
            v.overlay();
        } else {
            c.rect(bounds, 0., 0xc4090a12);
            if app.modal == Modal::Updates && app.active() {
                v.restore_button();
            }
            // Fit only the actual dialog, not the unused margins of its
            // original canvas. Small notices stay legible in portrait.
            let width = match app.modal {
                Modal::Devices if app.groups.menu.is_some() => ASSIGN_WIDTH,
                Modal::Devices => PICKER_WIDTH,
                Modal::Arm if app.slot().is_some() => CONFIRM_WIDTH,
                Modal::Calibration => CALIBRATION_WIDTH,
                Modal::Updates => UPDATES_WIDTH,
                _ => NOTICE_WIDTH,
            };
            let scale = ((layout.width - 40.) / width).min(1.);
            let origin = [
                (layout.width - WIDTH * scale) / 2.,
                (layout.height - HEIGHT * scale) / 2.,
            ];
            v.placed(origin, scale, |v| v.overlay());
        }
    }
    app.zones = v.zones;
}

struct View<'a> {
    c: &'a Canvas,
    a: &'a App,
    zones: Vec<(Box2, Action)>,
}

impl View<'_> {
    // Transform hit targets together with their drawing, including nested sections.
    fn placed(&mut self, origin: Pos, scale: f32, draw: impl FnOnce(&mut Self)) {
        if origin == [0., 0.] && scale == 1. {
            draw(self);
            return;
        }
        let first = self.zones.len();
        self.c.placed(origin, scale, || draw(self));
        for ([x, y, w, h], _) in &mut self.zones[first..] {
            *x = *x * scale + origin[0];
            *y = *y * scale + origin[1];
            *w *= scale;
            *h *= scale;
        }
    }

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
        self.button(
            [self.a.layout.width - 209., 22., 177., 38.],
            "Restore & stop",
            Disconnect,
            ALERT,
        );
    }

    fn header(&mut self) {
        let (a, c) = (self.a, self.c);
        c.clear(BG);
        #[cfg(windows)]
        let retry = a.startup.retry_pending();
        #[cfg(not(windows))]
        let retry = false;
        let active = a.active();
        let width = a.layout.width;
        c.masthead(width - if active || retry { 387. } else { 243. });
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
        let x = width - if active || retry { 380. } else { 192. };
        c.text([x, 15., 160., 26.], mode, 14., ink, true, RIGHT);
        if retry {
            self.button(
                [width - 209., 22., 177., 38.],
                "Cancel retry",
                Disconnect,
                EDGE,
            );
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
        c.rect([32., 73., width - 64., 2.], 0., DIM);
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
        let small = width < 960.;
        let factor = (width - 58.) / 982.;
        let mut x = 32.;
        for (span, name, action) in [
            (243., "FAN CURVE", Go(Nav::Tab(Tab::Curves))),
            (224., "SENSORS", Go(Nav::Tab(Tab::Live))),
            (230., if small { "SETUP" } else { "SETUP GUIDE" }, setup),
            (
                285.,
                if small && !highlighted && !a.updates.busy() {
                    "UPDATES"
                } else {
                    label
                },
                if retry { Nothing } else { update },
            ),
        ] {
            let w = span * factor - 6.;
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
            c.text(
                [x + 11., 81., w - 29., 40.],
                name,
                if small { 14. } else { 18. },
                ink,
                true,
                LEFT,
            );
            if on {
                c.pointer([x + w - 26., 96.], 14., BG);
            }
            if action != Nothing {
                self.zones.push((b, action));
            }
            x += span * factor;
        }
    }

    fn updates(&mut self) {
        let (a, c) = (self.a, self.c);
        let updates = &a.updates;
        let panel = [196., 237., UPDATES_WIDTH, 270.];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        c.emblem([246., 284.], 42.);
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
        let (first, second) = split_line(status, 65);
        c.text([228., 320., 584., 27.], first, 16., color, true, LEFT);
        c.text([228., 345., 584., 27.], second, 16., color, true, LEFT);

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
        let panel = [212., 157., NOTICE_WIDTH, 430.];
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
                    let (part, next) = split_line(rest, 65);
                    line(292. + 27. * i as f32, part, FG);
                    rest = next;
                    if rest.is_empty() {
                        break;
                    }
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
