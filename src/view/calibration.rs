use super::*;
use crate::worker::calibration::Stage;

impl View<'_> {
    pub(super) fn calibration(&mut self) {
        let (a, c) = (self.a, self.c);
        let Some(link) = &a.link else { return };
        let done = a.test_finished();
        let mask = a.candidates() | a.test_mask;
        let count = mask.count_ones();
        let height = 333. + count as f32 * 46.;
        let top = (HEIGHT - height) * 0.5;
        let panel = [145., top, CALIBRATION_WIDTH, height];
        self.panel(panel);
        self.zones.push((panel, Nothing));
        c.kicker([175., top + 17., 420., 22.], "LOW SPEED TEST", MINT);
        let title = if done {
            "CALIBRATION RESULTS"
        } else if a.testing {
            "CHECKING FAN SPEED"
        } else {
            "CALIBRATE FANS"
        };
        c.head([175., top + 39., 655., 43.], title, 25., FG, LEFT);
        let line = |y, s: &str, ink| c.text([175., top + y, 692., 26.], s, 15., ink, false, LEFT);
        if done {
            line(
                87.,
                "The minimum includes a 5-point margin above the lowest steady speed we measured.",
                FG,
            );
            line(
                113.,
                "Fans sharing a curve use the highest minimum in the group.",
                DIM,
            );
        } else if a.testing {
            line(
                87.,
                "Keep the PC idle. RFlow is testing one fan at a time.",
                FG,
            );
            line(
                113.,
                "Your other fans keep following their curves. Pump headers are excluded.",
                DIM,
            );
        } else {
            line(
                87.,
                "RFlow will slow one fan at a time and check its RPM. Allow about 40 seconds per fan.",
                FG,
            );
            line(
                113.,
                "Exclude pumps. On a splitter, check every fan visually. Only one RPM is reported.",
                GOLD,
            );
        }
        let mut y = top + 157.;
        for (i, t) in link.targets.iter().enumerate() {
            if mask & (1 << i) == 0 {
                continue;
            }
            let picked = a.test_mask & (1 << i) != 0;
            let row = [175., y, 690., 40.];
            let stage = t.sample.cal.stage;
            let running = a.testing && stage == Stage::Testing;
            let accent = if running {
                MINT
            } else if picked {
                FG
            } else {
                FAINT
            };
            c.cut(
                row,
                7.,
                if running {
                    DEEP
                } else if !a.testing && a.hover == Include(i) {
                    LIT
                } else {
                    EDGE
                },
            );
            if !a.testing {
                self.zones.push((row, Include(i)));
                c.rect(
                    [187., y + 12., 16., 16.],
                    0.,
                    if picked { MINT } else { FAINT },
                );
                if picked {
                    c.line(&[[190., y + 20.], [194., y + 24.], [200., y + 16.]], 2., BG);
                } else {
                    c.rect([189., y + 14., 12., 12.], 0., EDGE);
                }
            }
            c.text(
                [216., y, 248., 40.],
                t.fan.name.rsplit(" / ").next().unwrap_or(&t.fan.name),
                15.,
                accent,
                true,
                LEFT,
            );
            c.text(
                [455., y, 111., 40.],
                &format!("{} RPM", t.sample.rpm),
                14.,
                accent,
                false,
                RIGHT,
            );
            let info = if !picked {
                "Skipped".into()
            } else if !a.testing {
                format!("{}% now", t.sample.applied)
            } else {
                match stage {
                    Stage::Idle | Stage::Waiting => "Waiting".into(),
                    Stage::Testing => format!("Testing at {}%", t.sample.applied),
                    Stage::Done => format!("{}% minimum", t.minimum()),
                    Stage::Unchanged => "No lower limit verified".into(),
                    Stage::Interrupted => "Stopped · let PC cool".into(),
                    Stage::Revoked => "Retest needed".into(),
                }
            };
            c.text(
                [577., y, 271., 40.],
                &info,
                15.,
                if a.testing && stage == Stage::Done {
                    MINT
                } else {
                    accent
                },
                true,
                RIGHT,
            );
            y += 46.;
        }
        let base = height - 158.;
        if done {
            line(
                base,
                "To run quieter, lower the leftmost points on your curve, then save.",
                FG,
            );
            #[cfg(windows)]
            line(
                base + 26.,
                "Save with Windows startup checked to keep these limits at sign-in.",
                DIM,
            );
            #[cfg(target_os = "linux")]
            line(
                base + 26.,
                "Recheck fans after reconnecting to unlock lower speeds again.",
                DIM,
            );
        } else if a.testing {
            line(
                base,
                "If cooling demand rises, RFlow ends the test and returns to your curves.",
                DIM,
            );
            line(
                base + 26.,
                "Stop test returns to your curves. Esc restores automatic control for all fans.",
                DIM,
            );
        } else {
            line(
                base,
                "Keep your PC idle. The test changes speeds temporarily. It won’t edit your curves.",
                DIM,
            );
            if a.test_mask == 0 {
                line(base + 26., "Choose at least one fan.", GOLD);
            } else if !a.ready_for_test() {
                line(
                    base + 26.,
                    "Wait for steady cooling below 68°C and fan speeds at or below 60%.",
                    GOLD,
                );
            } else {
                line(
                    base + 26.,
                    "Start only if every selected header controls a fan. Leave unknown connections out.",
                    DIM,
                );
            }
        }
        let bottom = top + height - 74.;
        if a.testing {
            self.button(
                [672., bottom, 193., 43.],
                if done { "Done" } else { "Stop test" },
                Cancel,
                if done { MINT } else { EDGE },
            );
        } else {
            self.button([175., bottom, 116., 43.], "Back", Cancel, EDGE);
            self.button(
                [672., bottom, 193., 43.],
                "Start test",
                if a.ready_for_test() {
                    StartCalibration
                } else {
                    Nothing
                },
                MINT,
            );
        }
    }
}
