//! Edit the saved curve independently of hardware. Only a connected fan has readings.
use super::*;

impl View<'_> {
    pub(super) fn editor(&mut self) {
        let (a, c) = (self.a, self.c);
        c.text(
            [32., 96., 171., 46.],
            if a.link.is_some() {
                "Your fan"
            } else {
                "Fan curve"
            },
            28.,
            FG,
            true,
            LEFT,
        );
        if a.link.is_none() {
            self.button([206., 100., 176., 40.], a.header(), Pick, EDGE);
            c.line(&[[350., 118.], [355., 123.], [360., 118.]], 1.6, DIM);
            c.text(
                [401., 100., 388., 40.],
                "No fan selected",
                15.,
                DIM,
                false,
                LEFT,
            );
            self.button(
                [819., 99., 189., 42.],
                "Connect a fan",
                if a.guide_available() {
                    Connect
                } else {
                    Nothing
                },
                MINT,
            );
        } else {
            c.text([204., 96., 454., 46.], a.header(), 19., FG, true, LEFT);
            c.text(
                [660., 96., 184., 46.],
                if a.active() {
                    "Control active"
                } else {
                    "Read only"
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
        if a.link.is_some() && !a.active() {
            c.rect([264., 182., 370., 45.], 10., BG);
            for (i, preset) in PRESETS.iter().enumerate() {
                let b = [268. + 121. * i as f32, 186., 120., 37.];
                self.choice(b, preset, Preset(i), curve == Curve::preset(i));
            }
        } else {
            let name = PRESETS
                .iter()
                .enumerate()
                .find(|(i, _)| curve == Curve::preset(*i))
                .map_or("Custom", |(_, name)| *name);
            c.text([401., 183., 229., 44.], name, 16., MINT, true, RIGHT);
        }
        c.text(
            [56., 237., 580., 30.],
            if a.active() {
                "Restore and stop control before editing."
            } else {
                "Drag a point up for more speed or down for less."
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
        if let Some(r) = a.latest {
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
            if a.link.is_some() {
                "Readings"
            } else {
                "Presets"
            },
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
        } else if let Some(link) = &a.link {
            self.readings(link.gaming);
        } else {
            self.presets();
        }
        self.controls();
    }

    fn presets(&mut self) {
        let c = self.c;
        for (i, caption) in [
            "Filters out short heat spikes.",
            "Builds speed steadily.",
            "Speeds up sooner.",
        ]
        .into_iter()
        .enumerate()
        {
            let action = Preset(i);
            let on = self.a.curve() == Curve::preset(i);
            let y = 247. + i as f32 * 94.;
            let b = [695., y, 292., 83.];
            let color = [MINT, BLUE, GOLD][i];
            let bg = if on {
                DEEP
            } else if action == self.a.hover {
                LIT
            } else {
                EDGE
            };
            c.rect(b, 12., bg);
            c.dot([717., y + 26.], 7., if on { MINT } else { FAINT });
            c.dot([717., y + 26.], 5.5, bg);
            if on {
                c.dot([717., y + 26.], 3.7, MINT);
            }
            c.text([735., y + 12., 156., 28.], PRESETS[i], 17., FG, true, LEFT);
            c.text([712., y + 43., 263., 26.], caption, 14., DIM, false, LEFT);
            let pts = Curve::preset(i)
                .points
                .map(|[t, d]| [908. + (t - 30) as f32, y + 37. - (d - 40) as f32 * 0.36]);
            c.line(&pts, 2., color);
            self.zones.push((b, action));
        }
        c.text([698., 541., 288., 31.], "Smoothing", 15., FG, true, LEFT);
        c.text(
            [698., 573., 290., 27.],
            "Use it to limit sudden changes in",
            14.,
            DIM,
            false,
            LEFT,
        );
        c.text(
            [698., 597., 290., 27.],
            "fan speed when temperatures jump.",
            14.,
            DIM,
            false,
            LEFT,
        );
    }

    fn readings(&self, gaming: bool) {
        let (a, c) = (self.a, self.c);
        let r = a.latest.unwrap_or_default();
        let temp = |v: f32| {
            if a.latest.is_none() {
                "—".to_string()
            } else {
                format!("{v:.1}°C")
            }
        };
        let speed = if a.latest.is_none() || a.active() && a.applied == 0 {
            "—".into()
        } else if a.active() {
            format!("{}%", a.applied)
        } else {
            format!("{:.0}%", r.duty)
        };
        let source = if gaming {
            "Hotter of CPU / GPU"
        } else {
            "CPU temperature"
        };
        for (j, (name, value, col)) in [
            (source, temp(r.raw), GOLD),
            ("After smoothing", temp(r.filtered), BLUE),
            (
                if a.active() {
                    "Applied speed"
                } else {
                    "Curve target"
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
        c.rect([698., 389., 286., 133.], 14., DEEP);
        c.logo(751., 455., 30., MINT);
        c.text(
            [802., 407., 171., 34.],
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
        c.text([801., 440., 180., 54.], &rpm, 26., MINT, true, LEFT);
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

    fn response(&mut self) {
        let (a, c) = (self.a, self.c);
        let labels = [
            "Smoothing time",
            "Wait before slowing down",
            "Speed increase limit",
            "Speed decrease limit",
        ];
        for i in 0..4 {
            let y = 248. + i as f32 * 76.;
            let n = a.curve().response[i];
            let (lo, hi) = LIMITS[i];
            let ratio = (n - lo) as f32 / (hi - lo) as f32;
            let unit = if i < 2 {
                format!("{n} sec")
            } else {
                format!("{n}% / sec")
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
            "At 78°C, cooling takes priority.",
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
                "Monitoring only. Check that you’ve selected the right fan before enabling control."
            } else {
                l.fan.reason.as_str()
            }
        } else if a.dirty() {
            "You have unsaved changes."
        } else {
            "Connect a fan when you’re ready. You’ll confirm before its speed changes."
        };
        c.text([32., 647., 976., 36.], msg, 14., DIM, false, LEFT);
        #[cfg(windows)]
        {
            use crate::startup::Mode;
            let checked = a.startup.mode != Mode::Off;
            let waiting = a.startup.guard.is_some() && !a.active();
            let busy = a.startup.job.is_some() || a.updates.installing();
            let cpu = a.startup.mode == Mode::Cpu || (!checked && a.active());
            let title = if a.updates.installing() {
                "Startup settings paused during the update"
            } else if busy {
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
            self.button(
                [841., 685., 167., 43.],
                "Save profile",
                Save,
                if a.dirty() { MINT } else { EDGE },
            );
        }
    }
}
