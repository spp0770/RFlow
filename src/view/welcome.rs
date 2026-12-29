//! First run and optional sensor setup share the same single-column canvas.
use super::*;
use crate::guide::{Answer, Command, Control, FINAL_STEP, Review};
use crate::units::Unit;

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
        let total = FINAL_STEP + 1 + usize::from(has_setup);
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

        match g.step {
            0 => {
                self.guide_intro(
                    "How is your CPU cooled?",
                    "Look for two tubes running from the processor to a radiator.",
                );
                self.choices(&[
                    (
                        "Water cooling",
                        "Tubes carry liquid to a radiator. This includes AIO coolers.",
                    ),
                    (
                        "Air cooling",
                        "A fan blows air through metal fins on the processor.",
                    ),
                    ("I’m not sure", "RFlow will check for signs of a pump."),
                ]);
                self.guide_note(
                    &self.pump_hint(),
                    "Keep pumps and unknown connections out of fan control.",
                    GOLD,
                );
            }
            1 => {
                self.guide_intro(
                    "Which fans should RFlow control?",
                    "You’ll see the exact fans before their speeds change.",
                );
                self.choices(&[
                    ("CPU", "Fans that cool the processor."),
                    ("GPU", "Fans on your graphics card."),
                    (
                        "Both",
                        "CPU and GPU fans each follow their own temperature.",
                    ),
                    (
                        "I’m not sure",
                        "Leave fan speeds alone and explore the editor first.",
                    ),
                ]);
                self.guide_note(
                    "Case fans and pump headers stay out of setup.",
                    "You can choose individual fans later in Fan curve.",
                    MINT,
                );
            }
            2 => {
                self.guide_intro(
                    "Choose a fan preset",
                    "Balanced is a good starting point for everyday use and gaming.",
                );
                self.choices(&[
                    ("Quiet", "Waits longer before speeding up to reduce noise."),
                    ("Balanced", "Increases speed steadily as temperatures rise."),
                    ("Cool", "Speeds up sooner for extra airflow."),
                ]);
                self.guide_note(
                    "All three filter brief spikes and speed up as heat builds.",
                    if g.control == Some(Control::Unsure) {
                        "You can keep this choice for later without changing any fan speeds."
                    } else {
                        "You can review the fans next. Your saved curves will stay intact."
                    },
                    MINT,
                );
            }
            _ => self.review_fans(),
        }
        if step > 0 {
            self.button([152., 671., 112., 46.], "Back", Guide(Command::Back), EDGE);
        }
        let hint = match g.step {
            1 => "Choose with 1–4 or ↑ ↓, then press Enter.",
            FINAL_STEP if g.review.ready() => "Space to check the box, Enter to enable.",
            FINAL_STEP => "You can return to setup from Sensors.",
            _ => "Choose with 1–3 or ↑ ↓, then press Enter.",
        };
        c.text([268., 671., 400., 46.], hint, 14., DIM, false, CENTER);
        let (label, action) = match g.step {
            FINAL_STEP if g.can_advance() => ("Finish without control", Guide(Command::Next)),
            FINAL_STEP => (
                "Enable Control",
                if g.can_enable() {
                    Guide(Command::Enable)
                } else {
                    Nothing
                },
            ),
            2 if g.control != Some(Control::Unsure) => ("Review fans", Guide(Command::Next)),
            _ => (
                "Continue",
                if g.can_advance() {
                    Guide(Command::Next)
                } else {
                    Nothing
                },
            ),
        };
        self.button([684., 671., 204., 46.], label, action, MINT);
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
            let short = items.len() == 4;
            let h = if short { 74. } else { 88. };
            let y = if short {
                209. + 84. * i as f32
            } else {
                228. + 102. * i as f32
            };
            let rect = [152., y, 736., h];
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
            c.rect([153., y + 1., 734., h - 2.], 13., bg);
            let cy = y + h / 2.;
            let x = if self.a.guide.step == 0 {
                if i < 2 {
                    self.cooler_icon(cy, i == 0);
                } else {
                    c.text([194., cy - 25., 48., 48.], "?", 28., BLUE, true, CENTER);
                }
                284.
            } else if self.a.guide.step == 2 {
                let color = [MINT, BLUE, GOLD][i];
                let points = Curve::preset(i).points.map(|[temp, duty]| {
                    [
                        176. + (temp as f32 - 30.) * 1.35,
                        cy + 18. - (duty - 40) as f32 * 0.6,
                    ]
                });
                c.line(&points, 2.4, color);
                for point in points {
                    c.dot(point, 3., color);
                }
                if i == 1 {
                    c.rect([384., cy - 29., 133., 25.], 7., MINT);
                    c.text(
                        [384., cy - 29., 133., 25.],
                        "Recommended",
                        13.,
                        BG,
                        true,
                        CENTER,
                    );
                }
                284.
            } else {
                177.
            };
            c.text(
                [x, cy - 32., 816. - x, 31.],
                title,
                18.,
                if on { MINT } else { FG },
                true,
                LEFT,
            );
            c.text(
                [x, cy, 816. - x, 27.],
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
        if let Some(message) = &live.risks.usb {
            return message.clone();
        }
        if live.risks.contains("CPU_FAN") {
            return "CPU_FAN could be a pump. RFlow will leave it alone.".into();
        }
        match (
            self.a.guide.liquid,
            live.likely_pump.as_deref().filter(|_| !live.stale()),
        ) {
            (Some(Answer::No), Some(name)) => {
                format!("{name} runs like a pump, but may be a fast fan.")
            }
            (_, Some(name)) => format!("Possible pump on {name}, based on its speed pattern."),
            _ if live.ready() && live.count(Unit::Rpm) == 0 => {
                "No fan speeds are visible yet. A pump may still be connected.".into()
            }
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

    fn review_fans(&mut self) {
        let c = self.c;
        let g = &self.a.guide;
        let preset = PRESETS[g.preset];
        match &g.review {
            Review::Idle | Review::Unavailable(_) => {
                let blocked = matches!(g.review, Review::Unavailable(_));
                self.guide_intro(
                    if blocked {
                        "Fan control is on hold"
                    } else {
                        "Keep automatic cooling"
                    },
                    "RFlow will leave all fan speeds unchanged.",
                );
                self.panel([152., 227., 736., 234.]);
                c.logo(207., 283., 25., if blocked { GOLD } else { MINT });
                c.text(
                    [254., 258., 600., 50.],
                    &format!("{preset} preset"),
                    22.,
                    FG,
                    true,
                    LEFT,
                );
                match &g.review {
                    Review::Unavailable(e) => {
                        let mut words = e.split_whitespace().peekable();
                        for i in 0..3 {
                            let mut line = String::new();
                            while let Some(word) = words.peek() {
                                if !line.is_empty() && line.len() + word.len() > 76 {
                                    break;
                                }
                                if !line.is_empty() {
                                    line.push(' ');
                                }
                                line.push_str(words.next().unwrap());
                            }
                            c.text(
                                [184., 318. + i as f32 * 32., 674., 31.],
                                &line,
                                16.,
                                DIM,
                                false,
                                LEFT,
                            );
                        }
                        self.button(
                            [707., 474., 181., 43.],
                            "Check again",
                            Guide(Command::Rescan),
                            EDGE,
                        );
                    }
                    _ => {
                        c.text(
                            [184., 324., 672., 34.],
                            "Your preset will be here when you return to setup.",
                            17.,
                            DIM,
                            false,
                            LEFT,
                        );
                        c.text(
                            [184., 367., 672., 34.],
                            "Open Sensors to see what’s running on your PC.",
                            17.,
                            DIM,
                            false,
                            LEFT,
                        );
                    }
                }
                self.guide_note(
                    "You can enable control later.",
                    "Open Fan curve and choose Enable Control to select fans yourself.",
                    MINT,
                );
            }
            Review::Scanning(_) => {
                self.guide_intro(
                    "Checking your fans",
                    "Reading temperatures and speeds. Nothing has changed yet.",
                );
                self.panel([152., 230., 736., 155.]);
                c.logo(209., 307., 24., MINT);
                c.text(
                    [260., 279., 585., 54.],
                    "Looking for supported fans…",
                    19.,
                    FG,
                    true,
                    LEFT,
                );
            }
            Review::Preview(link) => {
                self.guide_intro("Check your fans", &format!("{preset} will run for this session. Your saved curves and startup settings stay intact."));
                let n = link.targets.len();
                let row = if n > 5 { 34. } else { 48. };
                let h = 54. + row * n as f32;
                self.panel([152., 215., 736., h]);
                for (b, label, align) in [
                    ([174., 220., 399., 36.], "Fan", LEFT),
                    ([592., 220., 133., 36.], "Temperature", RIGHT),
                    ([735., 220., 130., 36.], "Speed", RIGHT),
                ] {
                    c.text(b, label, 14., DIM, true, align);
                }
                for (i, t) in link.targets.iter().enumerate() {
                    let y = 257. + row * i as f32;
                    c.rect([174., y, 691., 1.], 0., LINE);
                    c.dot(
                        [180., y + row / 2.],
                        4.,
                        if t.fan.gpu { BLUE } else { MINT },
                    );
                    c.text([196., y, 384., row], &t.fan.name, 15., FG, true, LEFT);
                    let temp = if link.reads == 0 {
                        "—".into()
                    } else {
                        format!("{:.1}°C", t.sample.raw)
                    };
                    let speed = if link.reads == 0 {
                        "—".into()
                    } else {
                        format!("{} RPM", t.sample.rpm)
                    };
                    c.text([592., y, 133., row], &temp, 15., GOLD, false, RIGHT);
                    c.text([735., y, 130., row], &speed, 15., FG, true, RIGHT);
                }
                let y = 215. + h + 20.;
                c.text([153.,y,735.,29.],"Fans start at full speed, then follow the preset. Press Esc to restore automatic cooling.",15.,DIM,false,LEFT);
                let b = [152., y + 38., 736., 55.];
                let ready = g.review.ready();
                let act = Guide(Command::Verify);
                c.rect(
                    b,
                    10.,
                    if g.verified {
                        DEEP
                    } else if ready && self.a.hover == act {
                        EDGE
                    } else {
                        PANEL
                    },
                );
                if ready {
                    c.rect(
                        [172., b[1] + 18., 19., 19.],
                        4.,
                        if g.verified { MINT } else { FAINT },
                    );
                    if g.verified {
                        c.line(
                            &[[176., b[1] + 27.], [180., b[1] + 31.], [187., b[1] + 23.]],
                            2.,
                            BG,
                        );
                    } else {
                        c.rect([174., b[1] + 20., 15., 15.], 3., PANEL);
                    }
                    self.zones.push((b, act));
                }
                if ready {
                    c.text(
                        [205., b[1] + 3., 671., 25.],
                        "I’ve checked the fans above.",
                        15.,
                        if g.verified { MINT } else { FG },
                        true,
                        LEFT,
                    );
                    c.text(
                        [205., b[1] + 26., 671., 25.],
                        "They can run at 40%. None is a pump or controlled by another app.",
                        14.,
                        DIM,
                        false,
                        LEFT,
                    );
                } else {
                    c.text(
                        [174., b[1], 671., 55.],
                        if link.speed_hold() {
                            "Speeds are high and steady. Let the PC idle while RFlow checks again."
                        } else {
                            "Checking fan speeds for signs of a pump…"
                        },
                        15.,
                        DIM,
                        true,
                        LEFT,
                    );
                }
            }
        }
    }
}
