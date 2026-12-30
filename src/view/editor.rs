//! The same editor drives offline profiles, previews and verified live sessions.
use super::*;

impl View<'_> {
    pub(super) fn editor(&mut self) {
        #[cfg(windows)]
        if self.a.startup.retry_pending() {
            let (a, c) = (self.a, self.c);
            let layout = a.layout;
            self.placed(
                [(layout.width - WIDTH) / 2., (layout.height - HEIGHT) / 2.],
                1.,
                |v| {
                    v.panel([176., 267., 688., 218.]);
                    c.emblem([225., 318.], 40.);
                    c.text(
                        [260., 296., 557., 44.],
                        "Fan control paused",
                        23.,
                        FG,
                        true,
                        LEFT,
                    );
                    c.text([210., 357., 618., 32.], &a.message, 16., FG, false, LEFT);
                    c.text(
                        [210., 402., 618., 32.],
                        "Your saved curves will resume when all checks pass.",
                        15.,
                        DIM,
                        false,
                        LEFT,
                    );
                },
            );
            return;
        }
        self.channel();
        self.chart();
        self.settings();
        self.controls();
    }

    fn channel(&mut self) {
        let (a, c) = (self.a, self.c);
        let width = a.layout.width;
        // The channel strip always refers to a real fan or an offline profile.
        if a.link.is_none() {
            let b = [32., 140., 201., 40.];
            c.cut(b, 10., if a.hover == Pick { LIT } else { EDGE });
            c.text(
                [43., 140., 153., 40.],
                &a.header().to_ascii_uppercase(),
                16.,
                FG,
                true,
                LEFT,
            );
            c.poly(&[[202., 157.], [216., 157.], [209., 164.]], MINT);
            self.zones.push((b, Pick));
            if width >= 860. {
                c.text(
                    [248., 140., width - 716., 40.],
                    "No fan selected",
                    15.,
                    DIM,
                    false,
                    LEFT,
                );
            }
            #[cfg(windows)]
            if a.startup.can_start(a) {
                self.button(
                    [width - 458., 140., 196., 40.],
                    "Resume saved fans",
                    ResumeSaved,
                    EDGE,
                );
            }
            self.button(
                [width - 254., 140., 222., 40.],
                "Enable Control",
                if a.guide_available() {
                    Connect
                } else {
                    Nothing
                },
                MINT,
            );
        } else if let Some(l) = &a.link {
            let i = a.groups.focus;
            let n = l.targets.len();
            let solo = n == 1;
            let edge = width - if a.layout.stacked { 243. } else { 388. };
            if !solo {
                self.button([32., 140., 42., 40.], "‹", Focus((i + n - 1) % n), EDGE);
                self.button([edge - 42., 140., 42., 40.], "›", Focus((i + 1) % n), EDGE);
            }
            let x = if solo { 32. } else { 80. };
            c.cut([x, 140., edge - 48. - x, 40.], 9., PANEL);
            c.rotor([x + 21., 160.], 12., MINT);
            c.text(
                [x + 42., 140., edge - 104. - x, 40.],
                a.header(),
                18.,
                FG,
                true,
                LEFT,
            );
            if !a.layout.stacked {
                let mode = if !a.active() {
                    format!("{n} in preview")
                } else if l.targets.iter().any(|t| t.waiting || t.sample.driver_auto) {
                    format!(
                        "{} of {n} active",
                        l.targets.iter().filter(|t| t.sample.applied > 0).count()
                    )
                } else if solo {
                    "1 fan active".into()
                } else {
                    format!("{n} fans active")
                };
                c.text(
                    [width - 364., 140., 138., 40.],
                    &mode,
                    15.,
                    if a.active() { MINT } else { DIM },
                    true,
                    LEFT,
                );
            }
            if !a.active() {
                self.button(
                    [width - 190., 140., 158., 40.],
                    "Disconnect",
                    Disconnect,
                    EDGE,
                )
            } else if l.targets[i].sample.driver_auto {
                c.text(
                    [width - 232., 140., 200., 40.],
                    &format!("NVIDIA   /   {} RPM", a.rpm),
                    15.,
                    GOLD,
                    true,
                    RIGHT,
                );
            } else if a.applied > 0 {
                c.text(
                    [width - 232., 140., 200., 40.],
                    &format!("{}%   /   {} RPM", a.applied, a.rpm),
                    16.,
                    FG,
                    true,
                    RIGHT,
                );
            }
        }
    }

    fn chart(&mut self) {
        let (a, c) = (self.a, self.c);
        let plot = a.layout.plot();
        let [x, y, w, h] = plot;
        let right = x + w + 20.;
        let curve = a.curve();
        let minimum = a.minimum();
        let xy = |t, d| a.layout.xy(t, d, minimum);
        let title = a.slot().map_or_else(
            || "FAN SPEED".into(),
            |slot| format!("CURVE {:02}", slot + 1),
        );
        c.kicker([32., 199., 195., 36.], &title, DIM);
        if a.link.is_some() && a.can_edit() {
            for (i, preset) in PRESETS.iter().enumerate() {
                let b = [right - 383. + 129. * i as f32, 200., 124., 35.];
                self.choice(b, preset, Preset(i), curve == Curve::preset(i));
            }
        } else {
            let name = PRESETS
                .iter()
                .enumerate()
                .find(|(i, _)| curve == Curve::preset(*i))
                .map_or("Custom", |(_, name)| *name);
            c.text(
                [right - 252., 199., 252., 36.],
                &name.to_ascii_uppercase(),
                15.,
                MINT,
                true,
                RIGHT,
            );
        }
        c.rect([32., 240., right - 32., 1.], 0., LINE);
        let shared = a.slot().map_or(0, |slot| {
            a.link
                .as_ref()
                .unwrap()
                .targets
                .iter()
                .filter(|t| t.group == slot)
                .count()
        });
        let hint = format!("{shared} fans share this curve. Changes apply to all of them.");
        c.text(
            [30., 244., right - 30., 30.],
            if a.driver_only() {
                "NVIDIA is managing these fans. Reconnect to try this curve again."
            } else if !a.can_edit() {
                "Editing will be available when the current checks finish."
            } else if shared > 1 {
                &hint
            } else if a.active() {
                "Live editing  ·  Drag a point to change fan speed. Smoothing stays on."
            } else {
                "Drag a point up for more speed or down for less."
            },
            14.,
            DIM,
            false,
            LEFT,
        );
        c.rect(plot, 0., 0xff151823);
        let mut cpu = None;
        let mut gpu = false;
        if let Some(link) = &a.link {
            let group = link.targets[a.groups.focus].group;
            for t in link.targets.iter().filter(|t| t.group == group) {
                if !t.fan.gpu && t.sample.trip > 0 {
                    cpu = Some(t.sample.trip);
                }
                gpu |= t.fan.gpu || link.sources.hotter(group);
            }
        }
        let limit = match (cpu, gpu) {
            (Some(n), true) => format!("Emergency  ·  CPU {n}°C  /  GPU {}°C", rflow::FALLBACK),
            (Some(n), false) => format!("Emergency full speed  ·  CPU {n}°C"),
            (None, true) => format!("Emergency full speed  ·  GPU {}°C", rflow::FALLBACK),
            _ => String::new(),
        };
        if let Some(trip) = cpu.into_iter().chain(gpu.then_some(rflow::FALLBACK)).min() {
            let end = xy(trip as f32, 100.)[0];
            c.rect([end, y, x + w - end, h], 0., 0x10ffbd74);
        }
        for i in 0..=4 {
            let duty = 100 - ((u16::from(100 - minimum) * i + 2) / 4) as u8;
            let py = xy(30., f32::from(duty))[1];
            c.text(
                [32., py - 12., 51., 24.],
                &format!("{duty}%"),
                13.,
                DIM,
                false,
                RIGHT,
            );
            c.line(&[[x, py], [x + w, py]], 1., LINE);
        }
        for i in 0..=7 {
            let px = x + w * i as f32 / 7.;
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
        c.frame(plot, FAINT);
        let mut points = [[0.; 2]; 9];
        points[..6].copy_from_slice(&curve.points.map(|[t, d]| xy(t as f32, d as f32)));
        let last_y = points[5][1];
        points[6..].copy_from_slice(&[[x + w, last_y], [x + w, y + h], [x, y + h]]);
        c.area(&points, y, y + h);
        c.line(&points[..7], 3., MINT);
        if let Some(r) = a.latest {
            let t = r.filtered.clamp(30., 100.);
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
            c.cut(
                [p[0] - 6., p[1] - 6., 12., 12.],
                3.,
                if hot { FG } else { MINT },
            );
            if !hot {
                c.rect([p[0] - 3., p[1] - 3., 6., 6.], 0., BG);
            }
            if a.can_edit() {
                self.zones
                    .push(([p[0] - 11., p[1] - 11., 22., 22.], Point(i)));
            }
        }

        c.rect([32., y + h + 38., right - 32., 1.], 0., LINE);
        if let Point(i) = focus {
            c.text(
                [30., y + h + 43., 395., 39.],
                "Use the arrow keys to fine-tune.",
                14.,
                DIM,
                false,
                LEFT,
            );
            c.text(
                [right - 225., y + h + 43., 225., 39.],
                &format!("{}°C   ·   {}%", curve.points[i][0], curve.points[i][1]),
                16.,
                MINT,
                true,
                RIGHT,
            );
        } else {
            c.text(
                [30., y + h + 43., 262., 39.],
                "Temperature (°C)",
                14.,
                DIM,
                false,
                LEFT,
            );
            c.text(
                [right - 363., y + h + 43., 363., 39.],
                &limit,
                14.,
                GOLD,
                true,
                RIGHT,
            );
        }
    }
}
