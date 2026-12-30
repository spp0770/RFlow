//! The same editor drives offline profiles, previews and verified live sessions.
use super::*;

impl View<'_> {
    pub(super) fn editor(&mut self) {
        let (a, c) = (self.a, self.c);
        #[cfg(windows)]
        if a.startup.retry_pending() {
            self.panel([176., 267., 688., 218.]);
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
            return;
        }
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
            c.text(
                [248., 140., 315., 40.],
                "No fan selected",
                15.,
                DIM,
                false,
                LEFT,
            );
            #[cfg(windows)]
            if a.startup.can_start(a) {
                self.button(
                    [582., 140., 196., 40.],
                    "Resume saved fans",
                    ResumeSaved,
                    EDGE,
                );
            }
            self.button(
                [786., 140., 222., 40.],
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
            if !solo {
                self.button([32., 140., 42., 40.], "‹", Focus((i + n - 1) % n), EDGE);
                self.button([610., 140., 42., 40.], "›", Focus((i + 1) % n), EDGE);
            }
            let x = if solo { 32. } else { 80. };
            c.cut([x, 140., 604. - x, 40.], 9., PANEL);
            c.rotor([x + 21., 160.], 12., MINT);
            c.text(
                [x + 42., 140., 548. - x, 40.],
                a.header(),
                18.,
                FG,
                true,
                LEFT,
            );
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
                [676., 140., 161., 40.],
                &mode,
                15.,
                if a.active() { MINT } else { DIM },
                true,
                LEFT,
            );
            if !a.active() {
                self.button([850., 140., 158., 40.], "Disconnect", Disconnect, EDGE)
            } else if l.targets[i].sample.driver_auto {
                c.text(
                    [808., 140., 200., 40.],
                    &format!("NVIDIA   /   {} RPM", a.rpm),
                    15.,
                    GOLD,
                    true,
                    RIGHT,
                );
            } else if a.applied > 0 {
                c.text(
                    [808., 140., 200., 40.],
                    &format!("{}%   /   {} RPM", a.applied, a.rpm),
                    16.,
                    FG,
                    true,
                    RIGHT,
                );
            }
        }
        let curve = a.curve();
        let minimum = a.minimum();
        let xy = |t, d| crate::app::xy(t, d, minimum);
        let title = a.slot().map_or_else(
            || "FAN SPEED".into(),
            |slot| format!("CURVE {:02}", slot + 1),
        );
        c.kicker([32., 199., 195., 36.], &title, DIM);
        if a.link.is_some() && a.can_edit() {
            for (i, preset) in PRESETS.iter().enumerate() {
                let b = [269. + 129. * i as f32, 200., 124., 35.];
                self.choice(b, preset, Preset(i), curve == Curve::preset(i));
            }
        } else {
            let name = PRESETS
                .iter()
                .enumerate()
                .find(|(i, _)| curve == Curve::preset(*i))
                .map_or("Custom", |(_, name)| *name);
            c.text(
                [400., 199., 252., 36.],
                &name.to_ascii_uppercase(),
                15.,
                MINT,
                true,
                RIGHT,
            );
        }
        c.rect([32., 240., 620., 1.], 0., LINE);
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
            [30., 244., 627., 30.],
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
        let [x, y, w, h] = PLOT;
        c.rect(PLOT, 0., 0xff151823);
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
        c.frame(PLOT, FAINT);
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

        c.rect([32., 581., 620., 1.], 0., LINE);
        if let Point(i) = focus {
            c.text(
                [30., 586., 395., 39.],
                "Use the arrow keys to fine-tune.",
                14.,
                DIM,
                false,
                LEFT,
            );
            c.text(
                [427., 586., 225., 39.],
                &format!("{}°C   ·   {}%", curve.points[i][0], curve.points[i][1]),
                16.,
                MINT,
                true,
                RIGHT,
            );
        } else {
            c.text(
                [30., 586., 262., 39.],
                "Temperature (°C)",
                14.,
                DIM,
                false,
                LEFT,
            );
            c.text([289., 586., 363., 39.], &limit, 14., GOLD, true, RIGHT);
        }

        self.choice(
            [682., 200., 156., 35.],
            if a.link.is_some() {
                "Readings"
            } else {
                "Presets"
            },
            Smoothing(false),
            !a.smoothing,
        );
        self.choice(
            [844., 200., 164., 35.],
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
        let selected = PRESETS
            .iter()
            .enumerate()
            .position(|(i, _)| self.a.curve() == Curve::preset(i));
        let color = [MINT, BLUE, GOLD];
        let tint = selected.map_or(MINT, |i| color[i]);
        c.mesh([689., 256., 313., 144.], EDGE);
        c.frame([682., 249., 326., 155.], FAINT);
        c.rotor([845., 326.], 64., tint);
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
            let y = 418. + i as f32 * 72.;
            let b = [682., y, 326., 64.];
            let bg = if on {
                MINT
            } else if action == self.a.hover {
                LIT
            } else {
                EDGE
            };
            c.cut([682., y, 231., 64.], 10., bg);
            c.tab([919., y, 89., 64.], bg);
            let ink = if on { BG } else { FG };
            c.text(
                [694., y + 5., 212., 27.],
                &PRESETS[i].to_ascii_uppercase(),
                17.,
                ink,
                true,
                LEFT,
            );
            c.text(
                [694., y + 30., 217., 27.],
                caption,
                14.,
                if on { BG } else { DIM },
                false,
                LEFT,
            );
            let pts = Curve::preset(i)
                .points
                .map(|[t, d]| [932. + (t - 30) as f32, y + 46. - (d - 40) as f32 * 0.43]);
            c.line(&pts, 2.4, if on { BG } else { color[i] });
            self.zones.push((b, action));
        }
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
            let y = 249. + j as f32 * 40.;
            c.rect([682., y + 13., 8., 8.], 0., col);
            c.text([697., y, 192., 34.], name, 15., DIM, false, LEFT);
            c.head([887., y, 121., 34.], &value, 19., col, RIGHT);
        }
        c.rect([682., 369., 326., 1.], 0., LINE);
        if link.targets.len() > 1 {
            let start = (a.groups.focus / 5) * 5;
            for (i, t) in link.targets.iter().enumerate().skip(start).take(5) {
                let y = 382. + (i - start) as f32 * 43.;
                let on = a.groups.focus == i;
                let bg = if on {
                    MINT
                } else if a.hover == Focus(i) {
                    LIT
                } else {
                    EDGE
                };
                let fg = if on { BG } else { FG };
                c.cut([682., y, 207., 38.], 10., bg);
                let speed = [894., y, 114., 38.];
                c.tab(speed, bg);
                let short = t.fan.name.rsplit(" / ").next().unwrap_or(&t.fan.name);
                let label = if t.fan.gpu {
                    format!("GPU · {short}")
                } else {
                    short.into()
                };
                c.text([691., y, 121., 38.], &label, 14., fg, true, LEFT);
                c.text(
                    [811., y, 72., 38.],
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
                self.zones.push(([682., y, 326., 38.], Focus(i)));
            }
            c.text(
                [680., 598., 328., 31.],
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
            return;
        }
        c.frame([682., 384., 326., 188.], FAINT);
        c.mesh([691., 391., 309., 137.], EDGE);
        c.rotor([845., 454.], 59., MINT);
        let rpm = if a.rpm == 0 {
            "—".into()
        } else {
            format!("{} RPM", a.rpm)
        };
        c.head([682., 520., 326., 41.], &rpm, 24., MINT, CENTER);
        c.kicker(
            [682., 588., 326., 34.],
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
            c.cut(
                [682., y, 326., 68.],
                10.,
                if highlight || a.hover == Slider(i) || a.selected == Slider(i) {
                    EDGE
                } else {
                    PANEL
                },
            );
            c.dot([705., y + 14.], 9., if highlight { MINT } else { LIT });
            c.text(
                info,
                "i",
                13.,
                if highlight { BG } else { FG },
                true,
                CENTER,
            );
            self.zones.push((info, Info(i)));
            c.text([723., y + 2., 175., 28.], labels[i], 14., FG, true, LEFT);
            c.text([898., y + 2., 84., 28.], &unit, 15., MINT, true, RIGHT);
            let v = y + 45.;
            let u = SLIDER_X + SLIDER_W * ratio;
            c.rect([SLIDER_X, v - 2., SLIDER_W, 4.], 0., LIT);
            if ratio > 0. {
                c.rect([SLIDER_X, v - 2., SLIDER_W * ratio, 4.], 0., MINT);
            }
            let hot = a.hover == Slider(i) || a.selected == Slider(i);
            c.cut([u - 6., v - 9., 12., 18.], 4., if hot { FG } else { MINT });
            if a.can_edit() {
                self.zones
                    .push(([SLIDER_X - 10., v - 14., SLIDER_W + 20., 28.], Slider(i)));
            }
        }
        c.rect([682., 554., 326., 1.], 0., LINE);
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
            [680., 562., 328., 27.],
            first,
            14.,
            if info.is_some() { MINT } else { DIM },
            false,
            LEFT,
        );
        c.text([680., 588., 328., 27.], second, 14., DIM, false, LEFT);
    }

    fn controls(&mut self) {
        let (a, c) = (self.a, self.c);
        #[cfg(windows)]
        let sync = a.startup.needs_sync(a);
        #[cfg(target_os = "linux")]
        let sync = false;
        let gpu = a.link.as_ref().map(|l| l.gpu_status()).unwrap_or_default();
        let handed_off = a.link.as_ref().is_some_and(|l| l.handed_off());
        let msg = if !a.active() && gpu != crate::worker::GpuStatus::Ready {
            "Waiting for GPU temperature. Control will stay off until readings recover."
        } else if gpu == crate::worker::GpuStatus::HotMissing {
            "A hot GPU stopped reporting. Emergency cooling stays on until it reports a lower temperature."
        } else if handed_off
            && a.link.as_ref().is_some_and(|l| {
                l.targets
                    .iter()
                    .any(|t| t.sample.driver_auto && t.sample.raw >= f32::from(rflow::FALLBACK))
            })
        {
            "GPU is hot after a 0 RPM reading. NVIDIA has control. Check GPU cooling now."
        } else if a.active() && a.latest.is_some_and(|r| r.guard) {
            "Emergency cooling is active. The curve will resume when temperatures fall."
        } else if gpu == crate::worker::GpuStatus::CpuOnly {
            "GPU temperature unavailable. Using CPU temperature until the GPU reports again."
        } else if gpu == crate::worker::GpuStatus::Partial {
            "One or more GPU readings are missing. Using the hottest available CPU or GPU reading."
        } else if handed_off {
            "GPU fan reported 0 RPM twice. NVIDIA now controls that card’s fans for this session."
        } else if a.link.as_ref().is_some_and(|l| {
            l.targets
                .iter()
                .any(|t| t.sample.cal.stage == crate::worker::calibration::Stage::Revoked)
        }) {
            "Fan speed changed. RFlow restored the original minimum. Check your fans before calibrating again."
        } else if !a.message.is_empty() {
            &a.message
        } else if sync {
            "Save to use the curves shown here both now and at Windows sign-in."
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
        c.pointer(
            [32., 654.],
            14.,
            if handed_off || a.last_fault.is_some() || gpu != crate::worker::GpuStatus::Ready {
                GOLD
            } else {
                MINT
            },
        );
        c.text([49., 643., 959., 36.], msg, 14., DIM, false, LEFT);
        c.rect([32., 677., 976., 2.], 0., DIM);
        #[cfg(windows)]
        {
            let (checked, enabled, title) = a.startup.checkbox(a);
            let waiting = a.startup.guard.is_some() && !a.active();
            if a.startup.previous_curve(a).is_some() && !a.updates.installing() {
                self.button(
                    [489., 690., 202., 43.],
                    "Load startup curve",
                    LoadStartup,
                    EDGE,
                );
            }
            let b = [32., 691., 450., 42.];
            if enabled && a.hover == Startup {
                c.cut(b, 8., PANEL);
            }
            if enabled || checked {
                c.rect(
                    [32., 703., 18., 18.],
                    0.,
                    if checked { MINT } else { FAINT },
                );
                if checked {
                    c.line(&[[36., 712.], [40., 716.], [47., 708.]], 2., BG);
                } else {
                    c.rect([33.5, 704.5, 15., 15.], 0., BG);
                }
            }
            c.text(
                [if checked || enabled { 60. } else { 30. }, 691., 447., 42.],
                &title,
                14.,
                if checked { MINT } else { DIM },
                true,
                LEFT,
            );
            if waiting {
                self.button([821., 690., 187., 43.], "Cancel startup", Disconnect, EDGE);
                return;
            }
            if enabled {
                self.zones.push((b, Startup));
            }
        }
        if let Some(l) = &a.link {
            if a.candidates() != 0 {
                self.button([509., 690., 164., 43.], "Calibrate fans", Calibrate, DEEP);
            }
            if l.armed && a.can_edit() && (a.dirty() || sync) {
                if a.dirty() {
                    self.button([685., 690., 122., 43.], "Revert", Revert, EDGE);
                }
                self.button(
                    [821., 690., 187., 43.],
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
                    self.button([534., 690., 122., 43.], "Revert", Revert, EDGE);
                }
                self.button(
                    [666., 690., 146., 43.],
                    if l.grouped() {
                        "Save curves"
                    } else {
                        "Save profile"
                    },
                    Save,
                    EDGE,
                );
                self.button(
                    [826., 690., 182., 43.],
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
                [705., 690., 123., 43.],
                "Revert",
                if a.dirty() { Revert } else { Nothing },
                EDGE,
            );
            self.button(
                [841., 690., 167., 43.],
                "Save profile",
                Save,
                if a.dirty() { MINT } else { EDGE },
            );
        }
    }
}
