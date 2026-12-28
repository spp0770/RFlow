//! Keep the curve visible while switching between preview and response controls.
use super::*;

impl View<'_> {
    pub(super) fn editor(&mut self) {
        let (a, c) = (self.a, self.c);
        c.text([32., 96., 171., 46.], "Fan curve", 28., FG, true, LEFT);
        if a.link.is_none() {
            self.button([206., 100., 176., 40.], a.header(), Pick, EDGE);
            c.line(&[[350., 118.], [355., 123.], [360., 118.]], 1.6, DIM);
            c.text(
                [401., 100., 388., 40.],
                "Simulation   ·   No fan changes",
                15.,
                GOLD,
                true,
                LEFT,
            );
            self.button([819., 99., 189., 42.], "Connect a fan", Connect, DEEP);
        } else {
            c.text([204., 96., 454., 46.], a.header(), 19., FG, true, LEFT);
            c.text(
                [660., 96., 184., 46.],
                if a.active() {
                    "Control active"
                } else {
                    "Live preview"
                },
                15.,
                MINT,
                true,
                CENTER,
            );
            if !a.active() {
                self.button([867., 99., 141., 40.], "Disconnect", Disconnect, EDGE);
            }
        }
        self.panel([32., 162., 626., 479.]);
        let curve = a.curve();
        c.text([56., 183., 181., 44.], "Fan speed", 19., FG, true, LEFT);
        c.rect([264., 182., 370., 45.], 10., BG);
        for (i, preset) in PRESETS.iter().enumerate() {
            let b = [268. + 121. * i as f32, 186., 120., 37.];
            self.choice(
                b,
                preset,
                if a.active() { Nothing } else { Preset(i) },
                curve == Curve::preset(i),
            );
        }
        c.text(
            [56., 237., 580., 30.],
            if a.active() {
                "Restore and stop control before editing."
            } else {
                "Choose a preset or drag the points to change the speed."
            },
            14.,
            DIM,
            false,
            LEFT,
        );
        let [x, y, w, h] = PLOT;
        let end = xy(83., 100.)[0];
        c.rect([end, y, x + w - end, h], 0., 0x10ffbd74);
        for i in 0..=4 {
            let duty = 100 - 15 * i;
            let py = y + h * i as f32 / 4.;
            c.text(
                [44., py - 12., 48., 24.],
                &format!("{duty}%"),
                13.,
                DIM,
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
        let mut points = [[0.; 2]; 9];
        points[..6].copy_from_slice(&curve.points.map(|[t, d]| xy(t as f32, d as f32)));
        points[6..].copy_from_slice(&[[x + w, y], [x + w, y + h], [x, y + h]]);
        c.area(&points, y, y + h);
        c.line(&points[..7], 3., MINT);
        let r = a.ctl.reading;
        if !a.history.is_empty() {
            let t = r.filtered.clamp(30., 90.);
            let [u, v] = xy(t, curve.duty_at(t));
            for i in (0..=((y + h - v) / 7.) as i32).rev() {
                let b = y + h - i as f32 * 7.;
                c.line(&[[u, b], [u, b - 3.]], 1.3, BLUE);
            }
            c.dot([u, v], 10., 0x44aba8ff);
            c.dot([u, v], 4.5, BLUE);
        }
        let focus = match (a.drag, a.hover) {
            (Point(i), _) | (_, Point(i)) => Point(i),
            _ => a.selected,
        };
        for (i, p) in points[..6].iter().enumerate() {
            let hot = focus == Point(i);
            if hot {
                c.dot(*p, 12., 0x4497efbc);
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

        if let Point(i) = focus {
            c.text(
                [56., 584., 370., 39.],
                "Use the arrow keys to fine-tune.",
                14.,
                DIM,
                false,
                LEFT,
            );
            c.text(
                [427., 584., 208., 39.],
                &format!("{}°C   ·   {}%", curve.points[i][0], curve.points[i][1]),
                16.,
                MINT,
                true,
                RIGHT,
            );
        } else {
            c.text(
                [55., 584., 316., 39.],
                "Temperature (°C)",
                14.,
                DIM,
                false,
                LEFT,
            );
            c.dot([474., 604.], 4., GOLD);
            c.text(
                [480., 584., 154., 39.],
                "Full speed at 83°C",
                14.,
                GOLD,
                true,
                RIGHT,
            );
        }
        self.panel([674., 162., 334., 479.]);
        c.rect([695., 182., 292., 45.], 10., BG);
        self.choice(
            [699., 186., 141., 37.],
            "Preview",
            Smoothing(false),
            !a.smoothing,
        );
        self.choice(
            [842., 186., 141., 37.],
            "Smoothing",
            Smoothing(true),
            a.smoothing,
        );
        if a.smoothing {
            self.response();
        } else {
            self.preview();
        }
        self.controls();
    }

    fn preview(&mut self) {
        let (a, c) = (self.a, self.c);
        let r = a.ctl.reading;
        let temp = |v: f32| {
            if a.history.is_empty() {
                "—".to_string()
            } else {
                format!("{v:.1}°C")
            }
        };
        let speed = if a.history.is_empty() || a.active() && a.applied == 0 {
            "—".into()
        } else if a.active() {
            format!("{}%", a.applied)
        } else {
            format!("{:.0}%", r.duty)
        };
        let source = if a.link.as_ref().is_some_and(|l| l.gaming) {
            "Hotter of CPU / GPU"
        } else if a.link.is_some() {
            "CPU temperature"
        } else {
            "Sample temperature"
        };
        for (j, (name, value, col)) in [
            (source, temp(r.raw), GOLD),
            ("After smoothing", temp(r.filtered), BLUE),
            (
                if a.active() {
                    "Applied speed"
                } else {
                    "Target speed"
                },
                speed,
                MINT,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 245. + j as f32 * 40.;
            c.dot([705., y + 18.], 4., col);
            c.text([719., y, 174., 36.], name, 15., DIM, false, LEFT);
            c.text([888., y, 96., 36.], &value, 19., col, true, RIGHT);
        }
        let [x, y, w, h] = [703., 390., 276., 96.];
        for j in 0..=2 {
            let v = y + h * j as f32 / 2.;
            c.line(&[[x, v], [x + w, v]], 1., LINE);
        }
        let mut points = [[0.; 2]; SAMPLES];
        for (k, col) in [GOLD, BLUE, MINT].into_iter().enumerate() {
            for (j, s) in a.history.iter().enumerate() {
                let u = (SAMPLES - a.history.len() + j) as f32 / (SAMPLES - 1) as f32;
                let v = [s.raw, s.filtered, s.duty][k];
                points[j] = [x + w * u, y + h * (1. - ((v - 30.) / 70.).clamp(0., 1.))];
            }
            let trace = &points[..a.history.len()];
            c.line(trace, 1.9, col);
            if let Some(&p) = trace.last() {
                c.dot(p, 3., col);
            }
        }
        c.text(
            [697., 493., 145., 26.],
            "60 seconds ago",
            13.,
            FAINT,
            false,
            LEFT,
        );
        c.text([855., 493., 130., 26.], "Now", 13., FAINT, false, RIGHT);
        if a.link.is_none() {
            c.text(
                [696., 531., 290., 32.],
                if r.guard {
                    "Heat override active"
                } else {
                    "Test the curve"
                },
                15.,
                if r.guard { GOLD } else { FG },
                true,
                LEFT,
            );
            for (i, (act, name, pressed)) in [
                (Spike, "Spike", a.spike > 0),
                (Load, if a.load { "End load" } else { "Load" }, a.load),
                (Heat, "Heat", a.heat > 0),
            ]
            .into_iter()
            .enumerate()
            {
                self.button(
                    [695. + 100. * i as f32, 573., 91., 39.],
                    name,
                    act,
                    if pressed { DEEP } else { EDGE },
                );
            }
        } else {
            c.text(
                [696., 531., 166., 34.],
                "Measured speed",
                14.,
                DIM,
                false,
                LEFT,
            );
            let rpm = if a.rpm == 0 {
                "—".into()
            } else {
                format!("{} RPM", a.rpm)
            };
            c.text([848., 531., 139., 34.], &rpm, 17., FG, true, RIGHT);
            c.text(
                [696., 571., 290., 36.],
                if r.guard {
                    "Heat override active"
                } else {
                    CHANNELS[a.profiles.selected]
                },
                14.,
                if r.guard { GOLD } else { DIM },
                true,
                LEFT,
            );
        }
    }

    fn response(&mut self) {
        let (a, c) = (self.a, self.c);
        let labels = [
            "Smooth short spikes",
            "Wait before slowing",
            "Speed up",
            "Slow down",
        ];
        for i in 0..4 {
            let y = 248. + i as f32 * 76.;
            let n = a.curve().response[i];
            let (lo, hi) = LIMITS[i];
            let ratio = (n - lo) as f32 / (hi - lo) as f32;
            let unit = if i < 2 {
                format!("{n} s")
            } else {
                format!("{n}% / s")
            };
            c.text([701., y, 200., 28.], labels[i], 15., DIM, false, LEFT);
            c.text([898., y, 84., 28.], &unit, 15., FG, true, RIGHT);
            let v = y + 45.;
            let u = SLIDER_X + SLIDER_W * ratio;
            c.rect([SLIDER_X, v - 2., SLIDER_W, 4.], 2., LIT);
            if ratio > 0. {
                c.rect([SLIDER_X, v - 2., (SLIDER_W * ratio).max(4.), 4.], 2., MINT);
            }
            if a.hover == Slider(i) || a.selected == Slider(i) {
                c.dot([u, v], 12., 0x4497efbc);
            }
            c.dot([u, v], 7., MINT);
            if !a.active() {
                self.zones
                    .push(([SLIDER_X - 10., v - 14., SLIDER_W + 20., 28.], Slider(i)));
            }
        }
        c.rect([701., 554., 278., 1.], 0., LINE);
        c.text(
            [698., 565., 290., 26.],
            if a.ctl.reading.guard {
                "Heat override active"
            } else {
                "Heat protection"
            },
            15.,
            GOLD,
            true,
            LEFT,
        );
        c.text(
            [698., 590., 290., 26.],
            "Bypasses smoothing at 78°C.",
            14.,
            DIM,
            false,
            LEFT,
        );
    }

    fn controls(&mut self) {
        let (a, c) = (self.a, self.c);
        let msg = if !a.message.is_empty() {
            &a.message
        } else if a.active() {
            "Press Esc to restore the previous fan setting."
        } else if let Some(l) = &a.link {
            if l.fan.writable() {
                "Preview only. Check that the selected fan matches its reading."
            } else {
                l.fan.reason.as_str()
            }
        } else if a.dirty() {
            "You have unsaved changes."
        } else {
            ""
        };
        c.text([32., 647., 976., 36.], msg, 14., DIM, false, LEFT);
        #[cfg(windows)]
        {
            use crate::startup::Mode;
            let checked = a.startup.mode != Mode::Off;
            let waiting = a.startup.guard.is_some() && !a.active();
            let busy = a.startup.job.is_some();
            let cpu = a.startup.mode == Mode::Cpu || (!checked && a.active());
            let title = if busy {
                "Updating Windows startup…"
            } else if waiting {
                "Checking CPU_FAN and CPU_OPT…"
            } else if cpu {
                "Start minimized with Windows  ·  CPU_FAN"
            } else {
                "Start minimized with Windows  ·  Monitor only"
            };
            let b = [32., 686., 401., 42.];
            if a.hover == Startup {
                c.rect(b, 8., PANEL);
            }
            c.rect(
                [39., 698., 18., 18.],
                5.,
                if checked { MINT } else { FAINT },
            );
            if checked {
                c.line(&[[43., 707.], [47., 711.], [54., 703.]], 2., BG);
            } else {
                c.rect([40.5, 699.5, 15., 15.], 3.5, BG);
            }
            c.text(
                [67., 686., 365., 42.],
                title,
                14.,
                if checked { MINT } else { DIM },
                true,
                LEFT,
            );
            if waiting {
                self.button([821., 685., 187., 43.], "Cancel startup", Disconnect, EDGE);
                return;
            }
            if !busy {
                self.zones.push((b, Startup));
            }
        }
        if let Some(l) = &a.link {
            if !l.armed {
                self.button([666., 685., 146., 43.], "Save profile", Save, EDGE);
                self.button(
                    [826., 685., 182., 43.],
                    if l.fan.writable() {
                        "Enable control"
                    } else {
                        "Monitor only"
                    },
                    if l.can_arm() { Confirm } else { Nothing },
                    MINT,
                );
            }
        } else {
            self.button(
                [705., 685., 123., 43.],
                "Revert",
                if a.dirty() { Revert } else { Nothing },
                EDGE,
            );
            self.button([841., 685., 167., 43.], "Save profile", Save, MINT);
        }
    }
}
