//! The same editor drives offline profiles, previews and verified live sessions.
use super::*;

impl View<'_> {
    pub(super) fn editor(&mut self) {
        let (a, c) = (self.a, self.c);
        #[cfg(windows)]
        if a.startup.retry_pending() {
            self.panel([176., 267., 688., 218.]);
            c.logo(225., 318., 18., MINT);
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
            return;
        }
        c.text(
            [32., 96., 171., 46.],
            if a.slot().is_some() {
                "Fan curves"
            } else if a.link.is_some() {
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
            #[cfg(windows)]
            if a.startup.can_start(a) {
                self.button(
                    [617., 99., 190., 42.],
                    "Resume saved fans",
                    ResumeSaved,
                    EDGE,
                );
            }
            self.button(
                [819., 99., 189., 42.],
                "Enable Control",
                if a.guide_available() {
                    Connect
                } else {
                    Nothing
                },
                MINT,
            );
        } else if let Some(l) = &a.link
            && l.grouped()
        {
            let i = a.groups.focus;
            let n = l.targets.len();
            if n > 1 {
                self.button([193., 101., 38., 38.], "‹", Focus((i + n - 1) % n), EDGE);
                self.button([634., 101., 38., 38.], "›", Focus((i + 1) % n), EDGE);
            }
            c.text([243., 97., 380., 45.], a.header(), 16., FG, true, CENTER);
            c.text(
                [684., 99., 165., 40.],
                &if !a.active() {
                    format!("{n} in preview")
                } else if l.targets.iter().any(|t| t.waiting) {
                    format!(
                        "{} of {n} active",
                        l.targets.iter().filter(|t| !t.waiting).count()
                    )
                } else {
                    format!("{n} active")
                },
                15.,
                MINT,
                true,
                CENTER,
            );
            if !a.active() {
                self.button([867., 99., 141., 40.], "Disconnect", Disconnect, EDGE)
            }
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
        if a.active() && a.smoothing && a.applied > 0 {
            c.text(
                [848., 99., 158., 40.],
                &format!("{}%  ·  {} RPM", a.applied, a.rpm),
                15.,
                FG,
                true,
                RIGHT,
            );
        }
        self.panel([32., 162., 626., 479.]);
        let curve = a.curve();
        let title = a
            .slot()
            .map_or_else(|| "Fan speed".into(), |slot| format!("Curve {}", slot + 1));
        c.text([56., 183., 181., 44.], &title, 19., FG, true, LEFT);
        if a.link.is_some() && a.can_edit() {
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
            [56., 237., 580., 30.],
            if !a.can_edit() {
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
        let [x, y, w, h] = PLOT;
        let mut cpu = None;
        let mut gpu = false;
        if let Some(link) = &a.link {
            let group = link.targets[a.groups.focus].group;
            for t in link.targets.iter().filter(|t| t.group == group) {
                if !t.fan.gpu && t.sample.trip > 0 {
                    cpu = Some(t.sample.trip);
                }
                gpu |= t.fan.gpu || link.gaming;
            }
        }
        let limit = match (cpu, gpu) {
            (Some(n), true) => format!("Emergency  ·  CPU {n}°C  /  GPU {}°C", rflow::FALLBACK),
            (Some(n), false) => format!("Emergency full speed  ·  CPU {n}°C"),
            (None, true) => format!("Emergency full speed  ·  GPU {}°C", rflow::FALLBACK),
            _ => String::new(),
        };
        if let Some(trip) = cpu.or_else(|| gpu.then_some(rflow::FALLBACK)) {
            let end = xy(trip as f32, 100.)[0];
            c.rect([end, y, x + w - end, h], 0., 0x10ffbd74);
        }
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
            c.dot(*p, if hot { 7. } else { 6. }, MINT);
            if !hot {
                c.dot(*p, 3.5, PANEL);
            }
            if a.can_edit() {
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
            c.text([296., 584., 338., 39.], &limit, 14., GOLD, true, RIGHT);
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
            self.readings(link);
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

    fn readings(&mut self, link: &crate::link::Link) {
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
            let y = 245. + j as f32 * 40.;
            c.dot([705., y + 18.], 4., col);
            c.text([719., y, 174., 36.], name, 15., DIM, false, LEFT);
            c.text([888., y, 96., 36.], &value, 19., col, true, RIGHT);
        }
        if link.targets.len() > 1 {
            let start = (a.groups.focus / 5) * 5;
            for (i, t) in link.targets.iter().enumerate().skip(start).take(5) {
                let b = [695., 383. + (i - start) as f32 * 43., 292., 39.];
                let on = a.groups.focus == i;
                c.rect(
                    b,
                    8.,
                    if on {
                        DEEP
                    } else if a.hover == Focus(i) {
                        LIT
                    } else {
                        EDGE
                    },
                );
                let short = t.fan.name.rsplit(" / ").next().unwrap_or(&t.fan.name);
                let label = if t.fan.gpu {
                    format!("GPU · {short}")
                } else {
                    short.into()
                };
                c.text(
                    [705., b[1], 114., 39.],
                    &label,
                    13.,
                    if on { MINT } else { FG },
                    true,
                    LEFT,
                );
                c.text(
                    [814., b[1], 65., 39.],
                    &format!("Curve {}", t.group + 1),
                    12.,
                    DIM,
                    false,
                    CENTER,
                );
                c.text(
                    [882., b[1], 95., 39.],
                    &if t.waiting && a.active() && t.sample.rpm == 0 {
                        "Auto · idle".into()
                    } else {
                        format!("{} RPM", t.sample.rpm)
                    },
                    13.,
                    FG,
                    true,
                    RIGHT,
                );
                self.zones.push((b, Focus(i)));
            }
            c.text(
                [699., 598., 282., 31.],
                &format!(
                    "Fan {} of {}   ·   Select a fan to view",
                    a.groups.focus + 1,
                    link.targets.len()
                ),
                13.,
                DIM,
                false,
                LEFT,
            );
            return;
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
            } else if link.targets[0].fan.gpu {
                "Graphics card fan"
            } else if link.guided {
                "Setup preset"
            } else if link.automatic {
                "Windows startup"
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
            "Wait to slow down",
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
            let info = [692., y + 1., 26., 26.];
            let highlight = a.hover == Info(i) || a.selected == Info(i);
            c.dot([705., y + 14.], 9., if highlight { MINT } else { LINE });
            c.text(
                info,
                "i",
                13.,
                if highlight { BG } else { FG },
                true,
                CENTER,
            );
            self.zones.push((info, Info(i)));
            c.text([723., y, 175., 28.], labels[i], 15., DIM, false, LEFT);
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
            if a.can_edit() {
                self.zones
                    .push(([SLIDER_X - 10., v - 14., SLIDER_W + 20., 28.], Slider(i)));
            }
        }
        c.rect([701., 550., 278., 1.], 0., LINE);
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
        c.text(
            [696., 562., 293., 27.],
            first,
            14.,
            if info.is_some() { MINT } else { DIM },
            false,
            LEFT,
        );
        c.text([696., 588., 293., 27.], second, 14., DIM, false, LEFT);
    }

    fn controls(&mut self) {
        let (a, c) = (self.a, self.c);
        let msg = if !a.message.is_empty() {
            &a.message
        } else if a.active() && a.latest.is_some_and(|r| r.guard) {
            "Emergency cooling is active. The curve will resume when temperatures fall."
        } else if a.active() && a.dirty() {
            "Changes are live. Save to keep them or choose Revert to undo all edits."
        } else if a.active() {
            if a.link
                .as_ref()
                .is_some_and(|l| l.targets.iter().any(|t| t.waiting))
            {
                "Idle GPU fans stay automatic until they spin up. Esc restores all fans."
            } else {
                "Press Esc to restore automatic control for all selected fans."
            }
        } else if let Some(l) = &a.link {
            if let Some(reason) = l.reason() {
                reason
            } else if l.speed_hold() {
                "High or steady speed. Let the PC idle while RFlow checks again. Leave unknown connections alone."
            } else if l.automatic {
                "Checking saved fans. Leave the PC idle for about a minute while temperatures and speeds settle."
            } else if l.grouped() {
                "Preview only. Save curves to remember assignments. Check every fan before enabling control."
            } else {
                "Monitoring only. Check that you’ve selected the right fan before enabling control."
            }
        } else if let Some(reason) = &a.last_fault {
            reason.as_str()
        } else if a.dirty() {
            "You have unsaved changes."
        } else {
            "Choose Enable Control to select fans. You’ll review them before their speeds change."
        };
        c.text([32., 647., 976., 36.], msg, 14., DIM, false, LEFT);
        #[cfg(windows)]
        {
            if a.saving_automatic() {
                let ready = a.can_edit() && a.startup.checkbox(a).1;
                c.text(
                    [33., 685., 539., 43.],
                    "Windows startup keeps your last saved settings.",
                    14.,
                    DIM,
                    false,
                    LEFT,
                );
                self.button(
                    [663., 685., 132., 43.],
                    "Revert",
                    if a.can_edit() { Revert } else { Nothing },
                    EDGE,
                );
                self.button(
                    [808., 685., 200., 43.],
                    if a.startup.job.is_some() {
                        "Saving…"
                    } else {
                        "Save for startup"
                    },
                    if ready { Save } else { Nothing },
                    MINT,
                );
                return;
            }
            let (checked, enabled, title) = a.startup.checkbox(a);
            let waiting = a.startup.guard.is_some() && !a.active();
            if a.startup.previous_curve(a).is_some() && !a.updates.installing() {
                self.button(
                    [489., 685., 202., 43.],
                    "Load startup curve",
                    LoadStartup,
                    EDGE,
                );
            }
            let b = [32., 686., 450., 42.];
            if enabled && a.hover == Startup {
                c.rect(b, 8., PANEL);
            }
            if enabled || checked {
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
            }
            c.text(
                [67., 686., 450., 42.],
                &title,
                14.,
                if checked { MINT } else { DIM },
                true,
                LEFT,
            );
            if waiting {
                self.button([821., 685., 187., 43.], "Cancel startup", Disconnect, EDGE);
                return;
            }
            if enabled {
                self.zones.push((b, Startup));
            }
        }
        if let Some(l) = &a.link {
            if l.armed && a.can_edit() && a.dirty() {
                self.button([685., 685., 122., 43.], "Revert", Revert, EDGE);
                self.button(
                    [821., 685., 187., 43.],
                    if l.grouped() {
                        "Save curves"
                    } else {
                        "Save profile"
                    },
                    Save,
                    MINT,
                );
            } else if !l.armed {
                if l.grouped() && a.groups.dirty() {
                    self.button([534., 685., 122., 43.], "Revert", Revert, EDGE);
                }
                self.button(
                    [666., 685., 146., 43.],
                    if l.grouped() {
                        "Save curves"
                    } else {
                        "Save profile"
                    },
                    Save,
                    EDGE,
                );
                self.button(
                    [826., 685., 182., 43.],
                    if l.writable() && !l.can_arm() {
                        "Checking speeds…"
                    } else if l.writable() {
                        "Review & enable"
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
