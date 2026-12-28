//! First run and optional sensor setup share the same single-column canvas.
use super::*;
use crate::{
    guide::{self, Answer, Command, Goal},
    logs::Unit,
};

impl View<'_> {
    pub(super) fn welcome(&mut self) {
        let (a, c) = (self.a, self.c);
        let g = &a.guide;
        let has_setup = cfg!(windows) && !crate::link::legacy();
        #[cfg(windows)]
        let (access, shortcut, busy) = (
            a.access.page.is_some(),
            matches!(
                a.access.page,
                Some(crate::access::Origin::Live | crate::access::Origin::Curves)
            ),
            a.access.busy(),
        );
        #[cfg(not(windows))]
        let (access, shortcut, busy) = (false, false, false);
        let step = if access {
            0
        } else {
            g.step + usize::from(has_setup)
        };
        let total = 5 + usize::from(has_setup);
        c.clear(BG);
        c.logo(49., 44., 18., MINT);
        c.text([75., 22., 106., 44.], "RFlow", 25., FG, true, LEFT);
        if !shortcut {
            c.text(
                [366., 14., 308., 29.],
                &format!("Setup   ·   {} of {total}", step + 1),
                14.,
                DIM,
                true,
                CENTER,
            );
            let stride = 300. / total as f32;
            for i in 0..total {
                let x = 373. + i as f32 * stride;
                c.rect(
                    [x, 51., stride - 6., 5.],
                    2.5,
                    if i <= step { MINT } else { LIT },
                );
            }
        }
        self.button(
            [880., 25., 128., 38.],
            if shortcut {
                "Close"
            } else if g.first_run() {
                "Skip guide"
            } else {
                "Close guide"
            },
            if busy { Nothing } else { Guide(Command::Skip) },
            PANEL,
        );
        #[cfg(windows)]
        if let Some(origin) = a.access.page {
            self.sensor_access(origin);
            return;
        }

        let target = g.destination(g.step == 4 && a.hub.live.count(Unit::Rpm) > 0);
        match g.step {
            0 => {
                self.guide_intro(
                    "What brings you to RFlow?",
                    "Choose a starting point. Your answers stay on this computer.",
                );
                self.choices(&[
                    (
                        "Find a noisy fan",
                        "See which fan speeds up when you hear a burst.",
                    ),
                    (
                        "Watch temperatures while gaming",
                        "Record a game and check the heat afterwards.",
                    ),
                    (
                        "Learn about fan curves",
                        "Try changing the speed of a virtual fan.",
                    ),
                    ("I’m not sure yet", "Show me the basics."),
                ]);
            }
            1 => {
                self.guide_intro(
                    "Does your PC use liquid cooling?",
                    "Look for two tubes leading to a radiator. You may also know it as an AIO.",
                );
                self.choices(&[
                    (
                        "Yes, liquid cooling",
                        "A pump moves liquid through tubes to a radiator.",
                    ),
                    (
                        "No, air cooling",
                        "A fan blows air through a stack of metal fins.",
                    ),
                    ("I’m not sure", "You can leave the case closed."),
                ]);
                self.guide_note(
                    &self.pump_hint(),
                    "Leave pumps and unidentified fans alone. Speed cannot confirm the wiring.",
                    GOLD,
                );
            }
            2 => {
                self.guide_intro(
                    "Does another app control your fans?",
                    "Include apps that came with your PC. You can ignore the built-in BIOS settings.",
                );
                self.choices(&[
                    (
                        "Yes",
                        "I choose cooling modes or set fan speeds in another app.",
                    ),
                    ("No", "I use the built-in settings."),
                    ("I’m not sure", "I don’t know what runs in the background."),
                ]);
                let hint = match g.other_app {
                    Some(Answer::Yes) => {
                        "Keep your current app in charge. You can still record with RFlow."
                    }
                    Some(Answer::No) => {
                        "You can check readings before deciding whether to change anything."
                    }
                    _ => "Keep your current settings while you explore. No need to close anything.",
                };
                self.guide_note("Only one app should control a given fan.", hint, GOLD);
            }
            3 => self.guide_demo(),
            _ => self.recommendation(target),
        }

        if step > 0 {
            self.button([152., 671., 112., 46.], "Back", Guide(Command::Back), EDGE);
        }
        let hint = match g.step {
            4 => "Your answers will be saved on this computer.",
            3 => "This demo leaves your fans unchanged.",
            0 => "Choose with 1–4 or ↑ ↓, then press Enter.",
            _ => "Choose with 1–3 or ↑ ↓, then press Enter.",
        };
        c.text([268., 671., 400., 46.], hint, 14., DIM, false, CENTER);
        let label = match (g.step, target) {
            (4, Tab::Curves) => "Open Fan curve",
            (4, Tab::Sessions) => "Open Recordings",
            (4, _) => "Open Overview",
            _ => "Continue",
        };
        self.button(
            [684., 671., 204., 46.],
            label,
            if g.can_advance() {
                Guide(Command::Next)
            } else {
                Nothing
            },
            MINT,
        );
    }

    pub(super) fn guide_intro(&self, title: &str, subtitle: &str) {
        self.c
            .text([148., 108., 744., 54.], title, 32., FG, true, LEFT);
        self.c
            .text([150., 164., 740., 32.], subtitle, 17., DIM, false, LEFT);
    }

    fn choices(&mut self, items: &[(&str, &str)]) {
        let c = self.c;
        for (i, (title, caption)) in items.iter().enumerate() {
            let y = 228. + 102. * i as f32;
            let rect = [152., y, 736., 88.];
            let act = Guide(Command::Pick(i));
            let on = self.a.guide.selection() == Some(i);
            let hover = self.a.hover == act;
            let bg = if on {
                DEEP
            } else if hover {
                EDGE
            } else {
                PANEL
            };
            let border = if on {
                MINT
            } else if hover {
                FAINT
            } else {
                LINE
            };
            c.rect(rect, 14., border);
            c.rect([153., y + 1., 734., 86.], 13., bg);
            let cy = y + 44.;
            let x = match self.a.guide.step {
                0 => {
                    self.goal_icon(i, cy, if on { MINT } else { BLUE });
                    236.
                }
                1 => {
                    if i < 2 {
                        self.cooler_icon(cy, i == 0);
                    } else {
                        c.text([194., cy - 25., 48., 48.], "?", 28., BLUE, true, CENTER);
                    }
                    284.
                }
                _ => 177.,
            };
            c.text(
                [x, y + 12., 816. - x, 31.],
                title,
                18.,
                if on { MINT } else { FG },
                true,
                LEFT,
            );
            c.text(
                [x, y + 44., 816. - x, 27.],
                caption,
                15.,
                if on { FG } else { DIM },
                false,
                LEFT,
            );
            c.dot([848., cy], 11., if on { MINT } else { FAINT });
            if on {
                c.line(&[[843., cy], [847., cy + 4.], [854., cy - 4.]], 2., BG);
            } else {
                c.dot([848., cy], 9.5, bg);
            }
            self.zones.push((rect, act));
        }
    }

    fn goal_icon(&self, goal: usize, y: f32, color: u32) {
        let c = self.c;
        c.rect([174., y - 22., 44., 44.], 12., BG);
        match goal {
            0 => {
                for (i, h) in [7., 13., 23., 16., 8.].into_iter().enumerate() {
                    c.rect([184.5 + i as f32 * 5., y - h / 2., 3., h], 1.5, color);
                }
            }
            1 => {
                c.rect([182., y - 9., 28., 18.], 7., color);
                c.rect([186., y - 1., 8., 2.], 1., BG);
                c.rect([189., y - 4., 2., 8.], 1., BG);
                c.dot([200., y + 2.], 1.7, BG);
                c.dot([204., y - 2.], 1.7, BG);
            }
            2 => {
                let points = [[185., y + 8.], [195., y + 4.], [206., y - 9.]];
                c.line(&points, 2., color);
                for p in points {
                    c.dot(p, 3., color);
                }
            }
            _ => c.text([174., y - 23., 44., 44.], "?", 23., color, true, CENTER),
        }
    }

    // Tubes and a radiator, or a stack of fins. No external icon assets.
    fn cooler_icon(&self, y: f32, liquid: bool) {
        let c = self.c;
        if liquid {
            for offset in [0., 7.] {
                c.line(
                    &[
                        [187. + offset, y + 4.],
                        [187. + offset, y - 10. + offset],
                        [195. + offset, y - 18. + offset],
                        [226., y - 18. + offset],
                    ],
                    2.5,
                    BLUE,
                );
            }
            c.rect([176., y + 1., 29., 23.], 5., FAINT);
            c.dot([190.5, y + 12.5], 8., BG);
            c.dot([190.5, y + 12.5], 4., BLUE);
            c.rect([220., y - 25., 36., 50.], 5., FAINT);
            for cy in [y - 11., y + 11.] {
                c.dot([238., cy], 10.5, BG);
                c.logo(238., cy, 9., BLUE);
            }
        } else {
            for row in 0..9 {
                c.rect([185., y - 21. + row as f32 * 5., 66., 3.], 1., DIM);
            }
            c.rect([194., y - 24., 48., 48.], 5., FAINT);
            c.dot([218., y], 22., BG);
            c.logo(218., y, 19., MINT);
        }
    }

    fn pump_hint(&self) -> String {
        let live = &self.a.hub.live;
        match (
            self.a.guide.liquid,
            live.likely_pump.as_deref().filter(|_| !live.stale()),
        ) {
            (Some(Answer::No), Some(name)) => {
                format!("{name} runs like a pump, but may be a fast fan.")
            }
            (_, Some(name)) => format!("Possible pump on {name}, based on its speed pattern."),
            (Some(Answer::Yes), _) => "Your pump may have no visible speed reading.".into(),
            (Some(Answer::No), _) => "A fast fan can look like a pump in the readings.".into(),
            _ => "Your PC may have a pump even if RFlow can’t see it.".into(),
        }
    }

    fn guide_note(&self, heading: &str, body: &str, color: u32) {
        let c = self.c;
        c.rect([152., 554., 4., 52.], 2., color);
        c.text([174., 549., 714., 30.], heading, 16., FG, true, LEFT);
        c.text([174., 580., 714., 29.], body, 15., DIM, false, LEFT);
    }

    fn guide_demo(&mut self) {
        self.guide_intro(
            "Try a virtual fan",
            "A curve sets fan speed for each temperature. Try the Quiet preset.",
        );
        let c = self.c;
        let example = self.a.guide.example;
        for (i, name) in ["Brief spike", "Sustained load", "High heat"]
            .iter()
            .enumerate()
        {
            self.button(
                [152. + i as f32 * 248., 228., 240., 42.],
                name,
                Guide(Command::Pick(i)),
                if i == example { MINT } else { EDGE },
            );
        }
        let trace = guide::simulation(example);
        self.panel([152., 287., 736., 240.]);
        for (i, (label, suffix, color, min, max)) in [
            ("Peak temperature", "°C", GOLD, 45., 90.),
            ("Peak fan target", "%", MINT, 35., 105.),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 307. + i as f32 * 94.;
            let mut peak = 0f32;
            let mut j = 0;
            let points = trace.map(|r| {
                let v = if i == 0 { r.raw } else { r.duty };
                peak = peak.max(v);
                let x = 352. + j as f32 * 6.3;
                j += 1;
                [x, y + 72. - (v - min) / (max - min) * 72.]
            });
            c.text([176., y + 2., 164., 27.], label, 15., DIM, false, LEFT);
            c.text(
                [174., y + 27., 170., 40.],
                &format!("{peak:.0}{suffix}"),
                26.,
                color,
                true,
                LEFT,
            );
            c.rect([352., y + 72., 504., 1.], 0., LINE);
            for k in 0..=4 {
                let x = 352. + 126. * k as f32;
                c.rect([x, y, 1., 72.], 0., EDGE);
                if i == 1 {
                    c.text(
                        [x - 25., y + 78., 50., 26.],
                        &format!("{} s", k * 10),
                        13.,
                        DIM,
                        false,
                        CENTER,
                    );
                }
            }
            c.line(&points, 2.5, color);
        }
        let (heading, body) = match example {
            0 => (
                "A short spike barely moves the fan.",
                "Smoothing filters brief temperature jumps to keep the fan quiet.",
            ),
            1 => (
                "The fan speeds up when the heat lasts.",
                "The fan ramps up gradually and waits before slowing down.",
            ),
            _ => (
                "At high heat the fan jumps straight to 100%.",
                "Heat protection takes priority over smoothing.",
            ),
        };
        self.guide_note(heading, body, MINT);
    }

    fn recommendation(&self, target: Tab) {
        let c = self.c;
        let g = &self.a.guide;
        let live = &self.a.hub.live;
        self.guide_intro(
            "Ready to explore",
            "Your fans and curves are unchanged. You can revisit this guide anytime.",
        );
        let (title, first, second) = match (g.goal, target) {
            (Some(Goal::Noise), Tab::Sessions) if live.gpu_only => (
                "Check your graphics card fans",
                "RFlow can currently see only graphics card fans.",
                "Start a recording and mark the moment you hear a burst.",
            ),
            (Some(Goal::Noise), Tab::Sessions) => (
                "Find the fan behind a burst",
                "Start a recording and mark the moment you hear the noise.",
                "Look for a jump in fan speed at that time.",
            ),
            (Some(Goal::Noise), _) => (
                "Check for fan speeds",
                "No fan speeds are visible yet. Try scanning again in Overview.",
                "Once speeds appear, start a recording and mark any bursts.",
            ),
            (Some(Goal::Gaming), _) if live.count(Unit::Celsius) == 0 => (
                "Check for temperatures",
                "No temperatures are visible yet. Try scanning again in Overview.",
                "When readings appear, start a recording before playing.",
            ),
            (Some(Goal::Gaming), _) => (
                "Follow temperatures during a game",
                "Select a temperature in Overview to see its recent history.",
                "For a longer game, start a recording before you play.",
            ),
            (Some(Goal::Curves), _) => (
                "Experiment with a virtual fan",
                "Drag a point to change the fan target. Try a short spike, then a longer load.",
                "You can experiment without connecting a real fan.",
            ),
            _ => (
                "Explore your readings",
                "Select a sensor to see its recent history. RPM means revolutions per minute.",
                "Zero can mean a stopped fan or an unused connector.",
            ),
        };
        c.rect([152., 228., 736., 159.], 16., DEEP);
        c.text([177., 246., 684., 44.], title, 23., MINT, true, LEFT);
        c.text([178., 296., 682., 29.], first, 16., FG, false, LEFT);
        c.text([178., 326., 682., 29.], second, 16., FG, false, LEFT);
        let other = match g.other_app {
            Some(Answer::Yes) => "Keep using your current fan app. RFlow can still record.",
            Some(Answer::No) => "Only one app should control a given fan.",
            _ => "Check for other cooling apps before changing a fan.",
        };
        let access = if live.gpu_only {
            "Use Sensor access in Overview for more readings.".into()
        } else if !live.ready() {
            "Check Overview for the latest readings.".into()
        } else {
            format!(
                "{} speed readings   ·   {} temperatures",
                live.count(Unit::Rpm),
                live.count(Unit::Celsius)
            )
        };
        for (i, (label, body)) in [
            ("Cooling", self.pump_hint().as_str()),
            ("Other apps", other),
            ("Sensors", access.as_str()),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 412. + i as f32 * 68.;
            c.text([153., y, 132., 65.], label, 15., DIM, true, LEFT);
            c.text([288., y, 601., 65.], body, 16., FG, false, LEFT);
            if i < 2 {
                c.rect([152., y + 66., 736., 1.], 0., LINE);
            }
        }
    }
}
