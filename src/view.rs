use crate::{app::*, paint::*};
use Action::*;
use rflow::{CHANNELS, Curve, LIMITS, PRESETS};

const BG: u32 = 0xff101416;
const PANEL: u32 = 0xff191f22;
const EDGE: u32 = 0xff2b3337;
const LINE: u32 = 0xff30393d;
const LIT: u32 = 0xff344044;
const FG: u32 = 0xffedf4f4;
const DIM: u32 = 0xffa4b1b8;
const FAINT: u32 = 0xff86969e;
const MINT: u32 = 0xff5ae5bc;
const DEEP: u32 = 0xff193e36;
const BLUE: u32 = 0xff82baff;
const GOLD: u32 = 0xffffbd74;
const ALERT: u32 = 0xffff8c78;

pub fn draw(app: &mut App, c: &Canvas) {
    let mut v = View {
        c,
        zones: std::mem::take(&mut app.zones),
        a: app,
    };
    v.zones.clear();
    if app.modal == Modal::Recorder {
        c.rect([0., 0., WIDTH, HEIGHT], 0., BG);
        v.recorder();
        app.zones = v.zones;
        return;
    }
    v.header();
    v.metrics();
    v.curve();
    v.response();
    v.history();
    v.footer();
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
        self.c.rect([x, y, w, h], 13., EDGE);
        self.c.rect([x + 1., y + 1., w - 2., h - 2.], 12., PANEL);
    }
    fn button(&mut self, b: Box2, label: &str, act: Action, color: u32) {
        let c = self.c;
        let enabled = act != Nothing;
        let hover = enabled && act == self.a.hover;
        let (bg, fg) = match color {
            _ if !enabled => (EDGE, FAINT),
            MINT => (if hover { 0xff87f1d2 } else { MINT }, BG),
            ALERT => (if hover { 0xff633832 } else { 0xff482e2b }, ALERT),
            DEEP => (if hover { 0xff235448 } else { DEEP }, MINT),
            _ => (if hover { LIT } else { EDGE }, FG),
        };
        c.rect(b, 7., bg);
        c.text(b, label, 14., fg, true, CENTER);
        if enabled {
            self.zones.push((b, act));
        }
    }
    fn header(&mut self) {
        let (c, a) = (self.c, self.a);
        c.clear(BG);
        c.logo(46., 35., 19., MINT);
        c.text([72., 11., 96., 46.], "RFlow", 26., FG, true, LEFT);
        c.text(
            [156., 22., 60., 30.],
            concat!("v", env!("CARGO_PKG_VERSION")),
            13.,
            FAINT,
            false,
            LEFT,
        );
        c.rect([224., 19., 1., 32.], 0., LINE);
        let b = [246., 16., if a.link.is_some() { 406. } else { 156. }, 38.];
        c.rect(b, 8., if a.hover == Pick { LIT } else { PANEL });
        c.text(
            [258., 16., b[2] - 32., 38.],
            a.header(),
            14.,
            FG,
            true,
            LEFT,
        );
        if a.link.is_none() {
            self.zones.push((b, Pick));
            c.line(&[[376., 33.], [381., 38.], [386., 33.]], 1.6, DIM);
        }
        let (word, color) = match &a.link {
            None => ("Simulation", GOLD),
            Some(l) if l.reads == 0 => ("Connecting", BLUE),
            Some(l) if !l.armed => ("Read only", BLUE),
            Some(_) => ("Control active", MINT),
        };
        c.dot([687., 35.], 4., color);
        c.text([698., 15., 116., 39.], word, 14., color, true, LEFT);
        let (label, act, fill) = if a.active() {
            ("Restore & stop", Disconnect, ALERT)
        } else if a.link.is_some() {
            ("Disconnect", Disconnect, EDGE)
        } else {
            ("Connect hardware", Connect, DEEP)
        };
        self.button([826., 15., 186., 40.], label, act, fill);
        c.rect([0., 69., WIDTH, 1.], 0., EDGE);
    }

    fn metrics(&self) {
        let (a, c) = (self.a, self.c);
        let r = a.ctl.reading;
        let missing = a.history.is_empty();
        let fmt = |v: f32| {
            if missing {
                "—".to_owned()
            } else {
                format!("{v:.1}")
            }
        };
        let values = [
            (
                if a.link.as_ref().is_some_and(|l| l.gaming) {
                    "Hottest of CPU + GPU"
                } else {
                    "CPU temperature"
                },
                fmt(r.raw),
                "°C",
                GOLD,
            ),
            ("Filtered temperature", fmt(r.filtered), "°C", BLUE),
            (
                if a.active() {
                    "Applied duty"
                } else {
                    "Fan target"
                },
                if missing || (a.active() && a.applied == 0) {
                    "—".into()
                } else if a.active() {
                    a.applied.to_string()
                } else {
                    format!("{:.0}", r.duty)
                },
                "%",
                MINT,
            ),
            (
                "Fan speed",
                if a.rpm == 0 {
                    "—".into()
                } else {
                    a.rpm.to_string()
                },
                "RPM",
                FG,
            ),
        ];
        for (i, (label, value, unit, color)) in values.iter().enumerate() {
            let x = 30. + i as f32 * 254.;
            if i != 0 {
                c.rect([x - 27., 98., 1., 58.], 0., EDGE);
            }
            c.text([x, 88., 220., 26.], label, 14., DIM, false, LEFT);
            c.text(
                [x - 3., 109., 218., 54.],
                &format!("{value} {unit}"),
                32.,
                *color,
                true,
                LEFT,
            );
        }
    }

    fn curve(&mut self) {
        let (c, a) = (self.c, self.a);
        self.panel([28., 180., 646., 351.]);
        c.text([50., 193., 220., 40.], "Fan curve", 20., FG, true, LEFT);
        let curve = a.curve();
        c.rect([354., 196., 296., 35.], 9., BG);
        for (i, label) in PRESETS.iter().enumerate() {
            let b = [357. + 97. * i as f32, 199., 96., 29.];
            let selected = curve == Curve::preset(i);
            if selected || a.hover == Preset(i) {
                c.rect(b, 7., if selected { DEEP } else { EDGE });
            }
            c.text(
                b,
                label,
                14.,
                if selected { MINT } else { DIM },
                true,
                CENTER,
            );
            if !a.active() {
                self.zones.push((b, Preset(i)));
            }
        }
        let [x, y, w, h] = PLOT;
        let end = xy(83., 100.)[0];
        c.rect([end, y, x + w - end, h], 0., 0x10ffbd74);
        for i in 0..=4 {
            let duty = 100 - 15 * i;
            let py = y + h * i as f32 / 4.;
            c.text(
                [36., py - 12., 44., 24.],
                &format!("{duty}%"),
                12.,
                FAINT,
                false,
                RIGHT,
            );
            c.line(&[[x, py], [x + w, py]], 1., LINE);
        }
        for i in 0..=6 {
            let px = x + w * i as f32 / 6.;
            c.line(&[[px, y], [px, y + h]], 1., EDGE);
            c.text(
                [px - 24., y + h + 5., 48., 23.],
                &format!("{}°", 30 + 10 * i),
                12.,
                FAINT,
                false,
                CENTER,
            );
        }
        let mut points = curve.points.map(|[t, d]| xy(t as f32, d as f32)).to_vec();
        points.push([x + w, y]);
        points.extend([[x + w, y + h], [x, y + h]]);
        c.area(&points, y, y + h);
        c.line(&points[..7], 2.7, MINT);
        let r = a.ctl.reading;
        if !a.history.is_empty() {
            let t = r.filtered.clamp(30., 90.);
            let [u, v] = xy(t, curve.duty_at(t));
            for i in (0..=((y + h - v) / 7.) as i32).rev() {
                let b = y + h - i as f32 * 7.;
                c.line(&[[u, b], [u, b - 3.]], 1.3, BLUE);
            }
            c.dot([u, v], 10., 0x3382baff);
            c.dot([u, v], 4.5, BLUE);
        }
        let focus = match (a.drag, a.hover) {
            (Point(i), _) | (_, Point(i)) => Point(i),
            _ => a.selected,
        };
        for (i, p) in points[..6].iter().enumerate() {
            let hot = focus == Point(i);
            if hot {
                c.dot(*p, 12., 0x445ae5bc);
            }
            c.dot(
                *p,
                if hot { 7. } else { 6. },
                if i == 5 { GOLD } else { MINT },
            );
            if !hot && i != 5 {
                c.dot(*p, 3.5, PANEL);
            }
            if i != 5 && !a.active() {
                self.zones
                    .push(([p[0] - 11., p[1] - 11., 22., 22.], Point(i)));
            }
        }
        let hint = if a.active() {
            "Stop control before editing."
        } else {
            "Drag a point or select it and use the arrow keys."
        };
        c.text([50., 494., 425., 25.], hint, 13., FAINT, false, LEFT);
        let info = if let Point(i) = focus {
            format!("{}°C   /   {}%", curve.points[i][0], curve.points[i][1])
        } else {
            "100% at 83°C".into()
        };
        c.text(
            [482., 494., 170., 25.],
            &info,
            13.,
            if matches!(focus, Point(_)) {
                MINT
            } else {
                GOLD
            },
            true,
            RIGHT,
        );
    }

    fn response(&mut self) {
        let (c, a) = (self.c, self.a);
        self.panel([690., 180., 322., 351.]);
        c.text([713., 193., 220., 40.], "Response", 20., FG, true, LEFT);
        let names = [
            "Spike filter",
            "Hold before slowing",
            "Ramp up",
            "Ramp down",
        ];
        for i in 0..4 {
            let y = 245. + i as f32 * 59.;
            let n = a.curve().response[i];
            let (lo, hi) = LIMITS[i];
            let progress = (n - lo) as f32 / (hi - lo) as f32;
            let v = if i < 2 {
                format!("{n} s")
            } else {
                format!("{n}% / s")
            };
            c.text([714., y, 190., 23.], names[i], 14., DIM, false, LEFT);
            c.text([898., y, 94., 23.], &v, 14., FG, true, RIGHT);
            let u = SLIDER_X + SLIDER_W * progress;
            let v = y + 36.;
            c.rect([SLIDER_X, v - 2., SLIDER_W, 4.], 2., LIT);
            if progress > 0. {
                c.rect([SLIDER_X, v - 2., SLIDER_W * progress, 4.], 2., MINT);
            }
            if a.hover == Slider(i) || a.selected == Slider(i) {
                c.dot([u, v], 11., 0x335ae5bc);
            }
            c.dot([u, v], 6., MINT);
            if !a.active() {
                self.zones
                    .push(([SLIDER_X - 9., v - 12., SLIDER_W + 18., 24.], Slider(i)));
            }
        }
        c.rect([714., 485., 274., 1.], 0., LINE);
        let hot = a.ctl.reading.guard;
        c.dot([721., 506.], 3.7, if hot { GOLD } else { MINT });
        c.text(
            [731., 492., 265., 27.],
            if hot {
                "Thermal override active"
            } else {
                "Heat bypass starts at 78°C"
            },
            13.,
            if hot { GOLD } else { DIM },
            false,
            LEFT,
        );
    }

    fn history(&mut self) {
        let (c, a) = (self.c, self.a);
        self.panel([28., 547., 984., 138.]);
        c.text(
            [50., 557., 180., 32.],
            "Last 60 seconds",
            17.,
            FG,
            true,
            LEFT,
        );
        for (i, (name, color)) in [("Raw", GOLD), ("Filtered", BLUE), ("Target", MINT)]
            .iter()
            .enumerate()
        {
            let x = 254. + i as f32 * 102.;
            c.line(&[[x, 574.], [x + 14., 574.]], 2.5, *color);
            c.text([x + 20., 560., 72., 27.], name, 13., DIM, false, LEFT);
        }
        if a.link.is_none() {
            self.button(
                [615., 559., 118., 30.],
                if a.spike > 0 {
                    "Spiking…"
                } else {
                    "Test spike"
                },
                Spike,
                EDGE,
            );
            self.button(
                [743., 559., 118., 30.],
                if a.load { "End load" } else { "Test load" },
                Load,
                if a.load { DEEP } else { EDGE },
            );
            self.button(
                [871., 559., 118., 30.],
                if a.heat > 0 { "84°C" } else { "Test heat" },
                Heat,
                if a.heat > 0 { ALERT } else { EDGE },
            );
        } else {
            c.text(
                [628., 560., 360., 27.],
                CHANNELS[a.profiles.selected],
                13.,
                DIM,
                false,
                RIGHT,
            );
        }
        let [x, y, w, h] = [53., 601., 934., 65.];
        for i in 0..=6 {
            let px = x + w * i as f32 / 6.;
            c.line(&[[px, y], [px, y + h]], 1., EDGE);
        }
        for i in 0..=2 {
            let py = y + h * i as f32 / 2.;
            c.line(&[[x, py], [x + w, py]], 1., EDGE);
        }
        for (i, color) in [GOLD, BLUE, MINT].iter().enumerate() {
            let pts: Vec<_> = a
                .history
                .iter()
                .enumerate()
                .map(|(j, r)| {
                    let v = [r.raw, r.filtered, r.duty][i];
                    let u = (SAMPLES - a.history.len() + j) as f32 / (SAMPLES - 1) as f32;
                    [x + u * w, y + h * (1. - ((v - 35.) / 65.).clamp(0., 1.))]
                })
                .collect();
            c.line(&pts, 1.8, *color);
            if let Some(p) = pts.last() {
                c.dot(*p, 3., *color);
            }
        }
    }

    fn footer(&mut self) {
        let (c, a) = (self.c, self.a);
        let msg = if !a.message.is_empty() {
            a.message.as_str()
        } else if a.active() {
            "Control active. Esc or closing RFlow requests the previous setting."
        } else if let Some(l) = &a.link
            && !l.fan.writable()
        {
            &l.fan.reason
        } else if a.link.is_some() {
            "Read-only preview. Verify RPM and cooling before enabling control."
        } else if a.dirty() {
            "Unsaved profile changes. Simulation uses sample temperatures."
        } else {
            "Simulation uses sample temperatures. No fan settings are changed."
        };
        c.text([28., 699., 646., 38.], msg, 14., DIM, false, LEFT);
        if let Some(l) = &a.link
            && !l.armed
        {
            self.button([700., 699., 125., 38.], "Save profile", Save, EDGE);
            self.button(
                [836., 699., 176., 38.],
                if l.fan.writable() {
                    "Enable control"
                } else {
                    "Monitor only"
                },
                if l.can_arm() { Confirm } else { Nothing },
                MINT,
            );
        } else if a.active() {
            self.button([810., 699., 202., 38.], "Restore & stop", Disconnect, ALERT);
        } else {
            self.button(
                [728., 699., 121., 38.],
                "Revert",
                if a.dirty() { Revert } else { Nothing },
                EDGE,
            );
            self.button([861., 699., 151., 38.], "Save profile", Save, MINT);
        }
    }

    fn devices(&mut self) {
        let (a, c) = (self.a, self.c);
        let panel = [135., 83., 770., 586.];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        c.text(
            [164., 103., 540., 42.],
            "Choose a fan to monitor",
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
            "Gaming · max CPU / GPU",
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
            None => "Choose a channel. Reading sensors will not change its speed.",
            Some(f) if f.writable() => {
                "Verify the physical PWM and RPM pairing before enabling control. Never select a pump."
            }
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
            "Monitor selection",
            if a.fan.is_some() { Monitor } else { Nothing },
            MINT,
        );
    }

    fn recorder(&mut self) {
        let (a, c) = (self.a, self.c);
        let Some(log) = a.recording.as_ref() else {
            return;
        };
        self.panel([52., 30., 936., 694.]);
        let done = log.done;
        let stopping = log.stopping;
        let status = if done {
            "Recording saved"
        } else if stopping {
            "Finishing…"
        } else if log.names.is_empty() {
            "Reading sensors…"
        } else {
            "Recording sensors"
        };
        c.dot([88., 68.], 5., if done { MINT } else { GOLD });
        c.text([104., 47., 595., 42.], status, 23., FG, true, LEFT);
        c.text(
            [716., 47., 240., 42.],
            &format!("{:02}:{:02}  /  05:00", log.elapsed / 60, log.elapsed % 60),
            17.,
            MINT,
            true,
            RIGHT,
        );
        c.text(
            [82., 87., 892., 30.],
            "Read only   ·   One row every 250 ms   ·   Fan settings unchanged",
            14.,
            DIM,
            false,
            LEFT,
        );
        c.rect([82., 127., 874., 3.], 1., EDGE);
        let progress = if done {
            1.
        } else {
            (log.elapsed as f32 / 300.).clamp(0.001, 1.)
        };
        c.rect([82., 127., 874. * progress, 3.], 1., MINT);
        let pages = log.names.len().div_ceil(28);
        for (i, (name, value)) in log
            .names
            .iter()
            .zip(&log.values)
            .skip(a.page * 28)
            .take(28)
            .enumerate()
        {
            let x = 82. + (i / 14) as f32 * 449.;
            let y = 143. + (i % 14) as f32 * 32.;
            let (suffix, unit, precision, color) =
                if name.ends_with("_RPM") || name.ends_with(" RPM") {
                    (4, " RPM", 0, MINT)
                } else if name.ends_with("_pct") {
                    (4, "%", 0, DIM)
                } else {
                    (2, "°C", 1, BLUE)
                };
            let key = name
                .get(..name.len().saturating_sub(suffix))
                .unwrap_or(name)
                .replace('_', " ");
            let val = value.map_or_else(|| "—".into(), |v| format!("{v:.precision$}{unit}"));
            c.text([x, y, 328., 30.], &key, 13., FG, false, LEFT);
            c.text([x + 330., y, 94., 30.], &val, 14., color, true, RIGHT);
            c.rect([x, y + 31., 424., 1.], 0., LINE);
        }
        let folder = if cfg!(windows) {
            r"%LOCALAPPDATA%\RFlow\logs"
        } else {
            "RFlow config folder / logs"
        };
        c.text(
            [82., 598., 870., 28.],
            &format!("{folder}   ·   {}", log.name),
            14.,
            DIM,
            false,
            LEFT,
        );
        if pages > 1 {
            self.button(
                [82., 651., 98., 39.],
                "Previous",
                if a.page > 0 {
                    Page(a.page - 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            self.button(
                [193., 651., 82., 39.],
                "Next",
                if a.page + 1 < pages {
                    Page(a.page + 1)
                } else {
                    Nothing
                },
                EDGE,
            );
            c.text(
                [288., 651., 132., 39.],
                &format!("{} / {pages}", a.page + 1),
                14.,
                DIM,
                false,
                LEFT,
            );
        }
        if !done && !stopping && !log.names.is_empty() {
            self.button([571., 651., 188., 39.], "Mark burst", MarkBurst, DEEP);
        }
        if log.marks > 0 {
            c.text(
                [403., 651., 149., 39.],
                &format!("{} marked", log.marks),
                14.,
                GOLD,
                true,
                RIGHT,
            );
        }
        self.button(
            [775., 651., 181., 39.],
            if done { "Close" } else { "Stop and save" },
            if stopping && !done {
                Nothing
            } else {
                EndRecord
            },
            MINT,
        );
    }

    fn overlay(&mut self) {
        let (a, c) = (self.a, self.c);
        self.zones.push(([0., 0., WIDTH, HEIGHT], Cancel));
        if a.modal == Modal::Headers {
            self.panel([246., 59., 176., 176.]);
            self.zones.push(([246., 59., 176., 176.], Nothing));
            for (i, name) in CHANNELS.iter().enumerate() {
                let b = [253., 66. + 41. * i as f32, 162., 39.];
                let on = a.profiles.selected == i;
                if on || a.hover == Channel(i) {
                    c.rect(b, 6., if on { DEEP } else { LIT });
                }
                c.text(b, name, 14., if on { MINT } else { FG }, true, CENTER);
                self.zones.push((b, Channel(i)));
            }
            return;
        }
        c.rect([0., 0., WIDTH, HEIGHT], 0., 0xb9070b0c);
        if a.modal == Modal::Devices {
            self.devices();
            return;
        }
        let panel = [212., 157., 616., 430.];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        let title = match a.modal {
            Modal::Arm => "Enable fan control?",
            Modal::Error => "Hardware or profile warning",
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
                    "The first connection only reads sensors. Control requires a second step.",
                    DIM,
                );
                row(0., "Motherboard", &m.board, FG);
                row(1., "Processor", &m.cpu, FG);
                row(2., "Curve slot", a.header(), MINT);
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
                    } else if m.driver.is_empty() {
                        "Install PawnIO, then reopen RFlow as administrator to read sensors."
                    } else if !m.admin {
                        "Close RFlow, then right-click RFlow.exe and run as administrator."
                    } else {
                        "Close other fan controllers. Verify the header before taking control."
                    };
                    line(481., hint, GOLD);
                }
                if !crate::link::legacy() && (m.ready() || cfg!(windows)) {
                    self.button(
                        [379., 523., 190., 39.],
                        if m.ready() {
                            "Record 5 minutes"
                        } else {
                            "Record GPUs only"
                        },
                        Record,
                        DEEP,
                    );
                }
                if m.ready() {
                    self.button([611., 523., 182., 39.], "Scan hardware", Scan, MINT);
                } else if cfg!(windows) && m.driver.is_empty() {
                    self.button([581., 523., 212., 39.], "Open PawnIO website", Driver, DEEP);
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
