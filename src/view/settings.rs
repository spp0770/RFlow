//! Live readings, offline presets and response controls alongside or below the plot.
use super::*;

impl View<'_> {
    pub(super) fn settings(&mut self) {
        let a = self.a;
        let (x, y, w) = if a.layout.stacked {
            (32., a.layout.height - 446., a.layout.width - 64.)
        } else {
            (a.layout.width - 358., 200., 326.)
        };
        let split = (w - 14.) / 2.;
        self.choice(
            [x, y, split, 35.],
            if a.link.is_some() {
                "Readings"
            } else {
                "Presets"
            },
            Smoothing(false),
            !a.smoothing,
        );
        self.choice(
            [x + split + 6., y, w - split - 6., 35.],
            "Smoothing",
            Smoothing(true),
            a.smoothing,
        );
        if a.smoothing {
            self.response();
        } else if let Some(link) = &a.link {
            self.readings(link, x, y + 49., w);
        } else {
            self.presets(x, y + 49., w);
        }
    }

    fn presets(&mut self, x: f32, top: f32, w: f32) {
        let c = self.c;
        let selected = PRESETS
            .iter()
            .enumerate()
            .position(|(i, _)| self.a.curve() == Curve::preset(i));
        let color = [MINT, BLUE, GOLD];
        let stacked = self.a.layout.stacked;
        if !stacked {
            c.mesh([x + 7., top + 7., w - 13., 144.], EDGE);
            c.frame([x, top, w, 155.], FAINT);
            c.rotor(
                [x + w / 2., top + 77.],
                64.,
                selected.map_or(MINT, |i| color[i]),
            );
        }
        for (i, caption) in [
            "Softens brief spikes",
            "Builds speed steadily",
            "Speeds up sooner",
        ]
        .into_iter()
        .enumerate()
        {
            let action = Preset(i);
            let on = selected == Some(i);
            let b = if stacked {
                let col = (w + 8.) / 3.;
                [x + i as f32 * col, top, col - 8., 202.]
            } else {
                [x, top + 169. + i as f32 * 72., w, 64.]
            };
            let [x, y, w, _] = b;
            let bg = if on {
                MINT
            } else if action == self.a.hover {
                LIT
            } else {
                EDGE
            };
            let ink = if on { BG } else { FG };
            let (mut text, mini) = if stacked {
                c.cut(b, 12., bg);
                (
                    [x + 14., y + 11., w - 24., 29.],
                    [x + 22., y + 163., w - 48., 77.],
                )
            } else {
                c.cut([x, y, w - 95., 64.], 10., bg);
                c.tab([x + w - 89., y, 89., 64.], bg);
                (
                    [x + 12., y + 5., w - 109., 27.],
                    [x + w - 76., y + 46., 70., 25.8],
                )
            };
            c.text(text, &PRESETS[i].to_ascii_uppercase(), 17., ink, true, LEFT);
            text[1] += 25.;
            c.text(text, caption, 14., if on { BG } else { DIM }, false, LEFT);
            let [u, v, pw, ph] = mini;
            let pts = Curve::preset(i).points.map(|[t, d]| {
                [
                    u + f32::from(t - 30) * pw / 70.,
                    v - (f32::from(d) - 40.) * ph / 60.,
                ]
            });
            c.line(&pts, 2.4, if on { BG } else { color[i] });
            self.zones.push((b, action));
        }
    }

    fn readings(&mut self, link: &crate::link::Link, x: f32, top: f32, w: f32) {
        let (a, c) = (self.a, self.c);
        let stacked = a.layout.stacked;
        let r = a.latest.unwrap_or_default();
        let temp = |v: f32| {
            if a.latest.is_none() {
                "—".to_string()
            } else {
                format!("{v:.1}°C")
            }
        };
        let speed = if link.targets[a.groups.focus].sample.driver_auto {
            "NVIDIA".into()
        } else if a.latest.is_none() || a.active() && a.applied == 0 {
            "—".into()
        } else if a.active() {
            format!("{}%", a.applied)
        } else {
            format!("{:.0}%", r.duty)
        };
        let source = link.source(link.targets[a.groups.focus].group);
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
            if stacked {
                let left = x + j as f32 * w / 3.;
                c.text([left, top, w / 3., 25.], name, 15., DIM, false, CENTER);
                c.head([left, top + 24., w / 3., 33.], &value, 21., col, CENTER);
            } else {
                let y = top + j as f32 * 40.;
                c.rect([x, y + 13., 8., 8.], 0., col);
                c.text([x + 15., y, 192., 34.], name, 15., DIM, false, LEFT);
                c.head([x + w - 121., y, 121., 34.], &value, 19., col, RIGHT);
            }
        }
        let line = top + if stacked { 63. } else { 120. };
        c.rect([x, line, w, 1.], 0., LINE);
        if link.targets.len() > 1 {
            let start = (a.groups.focus / 5) * 5;
            for (i, t) in link.targets.iter().enumerate().skip(start).take(5) {
                let j = i - start;
                let (x, y, w) = if stacked {
                    let col = (w + 8.) / 2.;
                    (
                        x + (j % 2) as f32 * col,
                        line + 10. + (j / 2) as f32 * 43.,
                        col - 8.,
                    )
                } else {
                    (x, line + 13. + j as f32 * 43., w)
                };
                let on = a.groups.focus == i;
                let bg = if on {
                    MINT
                } else if a.hover == Focus(i) {
                    LIT
                } else {
                    EDGE
                };
                let fg = if on { BG } else { FG };
                c.cut([x, y, w - 119., 38.], 10., bg);
                let speed = [x + w - 114., y, 114., 38.];
                c.tab(speed, bg);
                let short = t.fan.name.rsplit(" / ").next().unwrap_or(&t.fan.name);
                let label = if t.fan.gpu {
                    format!("GPU · {short}")
                } else {
                    short.into()
                };
                c.text([x + 9., y, w - 205., 38.], &label, 14., fg, true, LEFT);
                c.text(
                    [x + w - 197., y, 72., 38.],
                    &format!("Curve {}", t.group + 1),
                    13.,
                    if on { BG } else { DIM },
                    false,
                    CENTER,
                );
                let rpm = if t.sample.driver_auto {
                    "NVIDIA".into()
                } else if t.waiting && a.active() && t.sample.rpm == 0 {
                    "Auto · idle".into()
                } else {
                    format!("{} RPM", t.sample.rpm)
                };
                // GDI+ places the visible 14px bold digits a pixel above and left of center.
                #[cfg(windows)]
                let speed = {
                    let [x, y, w, h] = speed;
                    [x + 2., y + 2., w - 2., h - 2.]
                };
                c.text(speed, &rpm, 14., fg, true, CENTER);
                self.zones.push(([x, y, w, 38.], Focus(i)));
            }
            if !stacked {
                c.text(
                    [x, top + 349., w, 31.],
                    &format!(
                        "Fan {} of {}   ·   Select a fan to view",
                        a.groups.focus + 1,
                        link.targets.len()
                    ),
                    14.,
                    DIM,
                    false,
                    LEFT,
                );
            }
            return;
        }
        let (speed, kind) = if stacked {
            c.frame([x, line + 13., w, 123.], FAINT);
            c.rotor([x + w / 2. - 130., line + 74.], 45., MINT);
            (
                [x + w / 2. - 54., line + 29., 218., 41.],
                [x + w / 2. - 54., line + 73., 218., 34.],
            )
        } else {
            c.frame([x, line + 15., w, 188.], FAINT);
            c.mesh([x + 9., line + 22., w - 17., 137.], EDGE);
            c.rotor([x + w / 2., line + 85.], 59., MINT);
            ([x, line + 151., w, 41.], [x, line + 219., w, 34.])
        };
        let rpm = if a.rpm == 0 {
            "—".into()
        } else {
            format!("{} RPM", a.rpm)
        };
        c.head(speed, &rpm, 24., MINT, CENTER);
        c.kicker(
            kind,
            &if r.guard {
                "Heat override active"
            } else if link.targets[0].fan.gpu {
                "Graphics card fan"
            } else if link.guided {
                "Setup preset"
            } else if link.automatic {
                "Windows startup"
            } else {
                CHANNELS[a.profiles.selected]
            }
            .to_ascii_uppercase(),
            if r.guard { GOLD } else { DIM },
        );
    }

    fn response(&mut self) {
        let (a, c) = (self.a, self.c);
        let labels = [
            "Smoothing time",
            "Wait to slow down",
            "Speed increase limit",
            "Speed decrease limit",
        ];
        for i in 0..4 {
            let [sx, v, sw] = a.layout.slider(i);
            let (x, w) = if a.layout.stacked {
                (sx - 20., sw + 40.)
            } else {
                (sx - 28., sw + 60.)
            };
            let y = v - 45.;
            let n = a.curve().response[i];
            let (lo, hi) = LIMITS[i];
            let ratio = (n - lo) as f32 / (hi - lo) as f32;
            let unit = if i < 2 {
                format!("{n} sec")
            } else {
                format!("{n}% / sec")
            };
            let info = [x + 10., y + 1., 26., 26.];
            let highlight = a.hover == Info(i) || a.selected == Info(i);
            c.cut(
                [x, y, w, 68.],
                10.,
                if highlight || a.hover == Slider(i) || a.selected == Slider(i) {
                    EDGE
                } else {
                    PANEL
                },
            );
            c.dot([x + 23., y + 14.], 9., if highlight { MINT } else { LIT });
            c.text(
                info,
                "i",
                13.,
                if highlight { BG } else { FG },
                true,
                CENTER,
            );
            self.zones.push((info, Info(i)));
            c.text(
                [x + 41., y + 2., w - 145., 28.],
                labels[i],
                14.,
                FG,
                true,
                LEFT,
            );
            c.text(
                [x + w - 104., y + 2., 90., 28.],
                &unit,
                15.,
                MINT,
                true,
                RIGHT,
            );
            let u = sx + sw * ratio;
            c.rect([sx, v - 2., sw, 4.], 0., LIT);
            if ratio > 0. {
                c.rect([sx, v - 2., sw * ratio, 4.], 0., MINT);
            }
            let hot = a.hover == Slider(i) || a.selected == Slider(i);
            c.cut([u - 6., v - 9., 12., 18.], 4., if hot { FG } else { MINT });
            if a.can_edit() {
                self.zones
                    .push(([sx - 10., v - 14., sw + 20., 28.], Slider(i)));
            }
        }
        let info = match a.hover {
            Info(i) | Slider(i) => Some(i),
            _ => match a.selected {
                Info(i) | Slider(i) => Some(i),
                _ => None,
            },
        };
        let (first, second) = match info {
            Some(0) => (
                "Longer times soften brief heat spikes.",
                "Shorter times react to changes faster.",
            ),
            Some(1) => (
                "After speeding up, the fan waits this",
                "long before it can slow down again.",
            ),
            Some(2) => (
                "Limits how fast speed can rise.",
                "Higher values speed up the fan faster.",
            ),
            Some(3) => (
                "Limits how fast speed can fall.",
                "Lower values make the slowdown gentler.",
            ),
            _ => (
                "Hover over or select an info icon",
                "to learn what each slider does.",
            ),
        };
        if a.layout.stacked {
            c.text(
                [32., a.layout.height - 240., a.layout.width - 64., 52.],
                &format!("{first} {second}"),
                14.,
                if info.is_some() { MINT } else { DIM },
                false,
                CENTER,
            );
            return;
        }
        let x = a.layout.width - 358.;
        c.rect([x, 554., 326., 1.], 0., LINE);
        c.text(
            [x, 562., 326., 27.],
            first,
            14.,
            if info.is_some() { MINT } else { DIM },
            false,
            LEFT,
        );
        c.text([x, 588., 326., 27.], second, 14., DIM, false, LEFT);
    }
}
