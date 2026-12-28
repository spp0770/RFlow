//! First run and optional sensor setup share the same single-column canvas.
use super::*;
use crate::guide::{Answer, Command, FINAL_STEP};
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
                    "Leave pumps and unfamiliar fans alone. Speed alone can’t tell them apart.",
                    GOLD,
                );
            }
            1 => {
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
                        "Keep that app in charge while you design your curve in RFlow."
                    }
                    Some(Answer::No) => "You can build and save a curve before connecting a fan.",
                    _ => "Check for other cooling apps before enabling fan control.",
                };
                self.guide_note("Only one app should control a given fan.", hint, GOLD);
            }
            _ => self.curve_tips(),
        }

        if step > 0 {
            self.button([152., 671., 112., 46.], "Back", Guide(Command::Back), EDGE);
        }
        let hint = match g.step {
            FINAL_STEP => "Your answers stay on this computer.",
            _ => "Choose with 1–3 or ↑ ↓, then press Enter.",
        };
        c.text([268., 671., 400., 46.], hint, 14., DIM, false, CENTER);
        let label = if g.step == FINAL_STEP {
            "Open Fan curve"
        } else {
            "Continue"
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
            let x = if self.a.guide.step == 0 {
                if i < 2 {
                    self.cooler_icon(cy, i == 0);
                } else {
                    c.text([194., cy - 25., 48., 48.], "?", 28., BLUE, true, CENTER);
                }
                284.
            } else {
                177.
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

    fn curve_tips(&self) {
        let c = self.c;
        self.guide_intro(
            "Choose how your fan responds",
            "On the next screen, pick a preset and drag the points to adjust the speed.",
        );
        self.panel([152., 226., 736., 279.]);
        // Draw the same six settings as the editor. These are presets, never sensor samples.
        for (i, caption) in [
            "Waits longer before speeding up.",
            "Builds speed steadily as your PC warms up.",
            "Speeds up sooner for more airflow.",
        ]
        .into_iter()
        .enumerate()
        {
            let y = 273. + i as f32 * 92.;
            let color = [MINT, BLUE, GOLD][i];
            let points = Curve::preset(i).points.map(|[temp, duty]| {
                [
                    182. + (temp as f32 - 30.) * 1.4,
                    y + 18. - (duty - rflow::MIN_DUTY) as f32 * 0.6,
                ]
            });
            c.line(&points, 2.5, color);
            for point in points {
                c.dot(point, 3., color);
            }
            c.text([286., y - 21., 122., 42.], PRESETS[i], 18., FG, true, LEFT);
            c.text([409., y - 21., 462., 42.], caption, 16., DIM, false, LEFT);
            if i < 2 {
                c.rect([177., y + 45., 686., 1.], 0., LINE);
            }
        }
        let caution = match (self.a.guide.other_app, self.a.guide.liquid) {
            (Some(Answer::No), Some(Answer::No)) => {
                "Connect a fan you recognize and check its speed before enabling control."
            }
            (Some(Answer::No), _) => "Only connect a fan you can identify. Leave the pump alone.",
            _ => "Check that no other app controls the same fan. Leave pumps alone.",
        };
        self.guide_note("Saving a curve won’t change fan speeds.", caution, MINT);
    }
}
