//! First-run preferences are advice only. They are never a hardware binding.
use crate::{hub::Tab, profile};
use rflow::{Controller, Curve, Reading};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Open,
    Pick(usize),
    Move(bool),
    Next,
    Back,
    Skip,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    Noise,
    Gaming,
    Curves,
    Explore,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    No,
    Unsure,
}

const GOALS: [Goal; 4] = [Goal::Noise, Goal::Gaming, Goal::Curves, Goal::Explore];
const ANSWERS: [Answer; 3] = [Answer::Yes, Answer::No, Answer::Unsure];

// Keep answers compatible with older builds. Each release line has its own
// marker so patch updates and switching back to a known line stay quiet.
const SEEN_FILE: &str = concat!(
    "guide-seen-",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR"),
    ".json"
);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Saved {
    Skipped,
    Complete {
        goal: Goal,
        liquid: Answer,
        other_app: Answer,
    },
}

#[derive(Default)]
pub struct Guide {
    path: Option<PathBuf>,
    saved: Option<Saved>,
    seen: bool,
    pub step: usize,
    pub goal: Option<Goal>,
    pub liquid: Option<Answer>,
    pub other_app: Option<Answer>,
    pub example: usize,
    pub save_failed: bool,
}

impl Guide {
    pub fn load() -> Self {
        Self::from_path(profile::path().ok().map(|p| p.with_file_name("guide.json")))
    }

    fn from_path(path: Option<PathBuf>) -> Self {
        let saved = path.as_ref().and_then(|p| {
            if fs::metadata(p).ok()?.len() > 4096 {
                return None;
            }
            serde_json::from_slice(&fs::read(p).ok()?).ok()
        });
        let seen = saved.is_some()
            && path
                .as_ref()
                .is_some_and(|p| p.with_file_name(SEEN_FILE).is_file());
        Self {
            path,
            saved,
            seen,
            ..Self::default()
        }
    }

    pub fn first_run(&self) -> bool {
        !self.seen
    }

    pub fn open(&mut self) {
        self.step = 0;
        self.example = 0;
        (self.goal, self.liquid, self.other_app) = match self.saved {
            Some(Saved::Complete {
                goal,
                liquid,
                other_app,
            }) => (Some(goal), Some(liquid), Some(other_app)),
            _ => (None, None, None),
        };
    }

    pub fn selection(&self) -> Option<usize> {
        match self.step {
            0 => GOALS.iter().position(|g| Some(*g) == self.goal),
            1 => ANSWERS.iter().position(|a| Some(*a) == self.liquid),
            2 => ANSWERS.iter().position(|a| Some(*a) == self.other_app),
            3 => Some(self.example),
            _ => None,
        }
    }

    pub fn can_advance(&self) -> bool {
        self.step == 4 || self.selection().is_some()
    }

    pub fn destination(&self, speeds_available: bool) -> Tab {
        match self.goal {
            Some(Goal::Noise) if speeds_available => Tab::Sessions,
            Some(Goal::Curves) => Tab::Curves,
            _ => Tab::Live,
        }
    }

    fn save(&mut self, value: Saved) {
        // Skipping a new walkthrough must not replace earlier answers.
        let keep_answers = value == Saved::Skipped && self.saved.is_some();
        self.save_failed = !self.path.as_ref().is_some_and(|p| {
            (keep_answers || profile::write_json(p, &value).is_ok())
                && profile::write_json(&p.with_file_name(SEEN_FILE), &true).is_ok()
        });
        if !keep_answers {
            self.saved = Some(value);
        }
        self.seen = true;
    }

    /// The only possible effect on the dashboard is navigation.
    pub fn handle(&mut self, cmd: Command, speeds_available: bool) -> Option<Tab> {
        match cmd {
            Command::Open => {}
            Command::Skip => {
                if self.first_run() {
                    self.save(Saved::Skipped);
                }
                return Some(Tab::Live);
            }
            Command::Back => self.step = self.step.saturating_sub(1),
            Command::Move(forward) if self.step < 4 => {
                let count = if self.step == 0 { GOALS.len() } else { 3 };
                let i = match (self.selection(), forward) {
                    (None, true) => 0,
                    (None, false) => count - 1,
                    (Some(i), true) => (i + 1) % count,
                    (Some(i), false) => (i + count - 1) % count,
                };
                return self.handle(Command::Pick(i), speeds_available);
            }
            Command::Move(_) => {}
            Command::Pick(i) => match self.step {
                0 if i < GOALS.len() => self.goal = Some(GOALS[i]),
                1 if i < ANSWERS.len() => self.liquid = Some(ANSWERS[i]),
                2 if i < ANSWERS.len() => self.other_app = Some(ANSWERS[i]),
                3 if i < 3 => self.example = i,
                _ => {}
            },
            Command::Next if self.can_advance() => {
                if self.step == 4 {
                    self.save(Saved::Complete {
                        goal: self.goal?,
                        liquid: self.liquid?,
                        other_app: self.other_app?,
                    });
                    return Some(self.destination(speeds_available));
                }
                self.step += 1;
            }
            Command::Next => {}
        }
        None
    }

    pub fn device_advice(&self) -> &'static str {
        match self.saved {
            Some(Saved::Complete {
                other_app: Answer::Yes | Answer::Unsure,
                ..
            }) => "Check for other fan apps first. Keep unknown fans and pumps read-only.",
            Some(Saved::Complete {
                liquid: Answer::Yes | Answer::Unsure,
                ..
            }) => "Check the wiring first. Never control a pump or an unidentified fan.",
            _ => {
                "Verify the physical PWM and RPM pairing before enabling control. Never select a pump."
            }
        }
    }
}

/// Forty simulated seconds of the same controller used in the curve editor.
/// No live samples, profile changes, or device handles enter this path.
pub fn simulation(example: usize) -> [Reading; 81] {
    let curve = Curve::preset(0);
    let mut ctl = Controller::default();
    std::array::from_fn(|i| {
        let raw = match example {
            0 if (16..18).contains(&i) => 75.,
            1 if (16..56).contains(&i) => 75.,
            2 if (16..22).contains(&i) => 84.,
            _ => 52.,
        };
        ctl.tick(&curve, raw, 0.5).expect("valid demo samples")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;

    #[test]
    fn all_answers_are_optional_until_explicitly_chosen() {
        let mut g = Guide::default();
        for index in 0..3 {
            assert_eq!(g.selection(), None);
            g.handle(Pick(4), false);
            g.handle(Next, false);
            assert_eq!(g.step, index);
            g.handle(Move(false), false);
            assert_eq!(g.selection(), Some(if index == 0 { 3 } else { 2 }));
            g.handle(Next, false);
        }
        g.handle(Back, false);
        assert_eq!(g.other_app, Some(Answer::Unsure));
        g.handle(Move(true), false);
        assert_eq!(g.other_app, Some(Answer::Yes));
        assert_eq!(g.liquid, Some(Answer::Unsure));
    }

    fn complete(g: &mut Guide, picks: [usize; 3], speeds: bool) -> Tab {
        g.open();
        for i in picks {
            g.handle(Pick(i), speeds);
            assert_eq!(g.handle(Next, speeds), None);
        }
        assert_eq!(g.step, 3);
        g.handle(Next, speeds);
        g.handle(Next, speeds).unwrap()
    }

    #[test]
    fn every_answer_combination_leads_to_an_inactive_dashboard_tab() {
        for (i, goal) in GOALS.iter().enumerate() {
            for j in 0..3 {
                for k in 0..3 {
                    for speeds in [true, false] {
                        let tab = complete(&mut Guide::default(), [i, j, k], speeds);
                        let expected = match goal {
                            Goal::Curves => Tab::Curves,
                            Goal::Noise if speeds => Tab::Sessions,
                            _ => Tab::Live,
                        };
                        assert_eq!(tab, expected);
                    }
                }
            }
        }
    }

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rflow-guide-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn upgrades_offer_setup_without_discarding_legacy_answers() {
        let dir = test_dir("upgrade");
        let file = dir.join("guide.json");
        let old = dir.join("guide-seen-0.7.json");
        let current = dir.join(SEEN_FILE);
        let load = || Guide::from_path(Some(file.clone()));
        fs::write(&old, b"true").unwrap();
        let legacy = br#"{"complete":{"goal":"gaming","liquid":"yes","other_app":"unsure"}}"#;
        fs::write(&file, legacy).unwrap();

        // A tray start, opening setup or relaunching as admin only reads state.
        assert!(load().first_run());
        let mut g = load();
        g.open();
        assert_eq!(g.goal, Some(Goal::Gaming));
        assert_eq!(g.liquid, Some(Answer::Yes));
        assert_eq!(g.other_app, Some(Answer::Unsure));
        assert!(!current.exists() && load().first_run());
        g.handle(Pick(2), true);
        g.handle(Skip, true);
        assert_eq!(fs::read(&file).unwrap(), legacy);
        assert!(old.exists() && current.exists());
        assert!(!load().first_run());

        // A previous skip also needs an explicit decision on this line.
        fs::remove_file(&current).unwrap();
        fs::write(&file, br#""skipped""#).unwrap();
        let mut g = load();
        assert!(g.first_run() && g.saved == Some(Saved::Skipped));
        complete(&mut g, [1, 0, 2], true);
        assert!(!load().first_run());
        assert_eq!(load().saved, g.saved);

        fs::remove_file(current).unwrap();
        fs::remove_file(old).unwrap();
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn first_run_skip_finish_and_cancel_are_separate_from_profiles() {
        let dir = test_dir("fresh");
        let file = dir.join("guide.json");
        let profiles = dir.join("profiles.json");
        fs::write(&profiles, b"unchanged").unwrap();
        let load = || Guide::from_path(Some(file.clone()));
        let mut g = load();
        g.open();
        g.handle(Pick(2), false);
        assert!(!file.exists() && g.first_run());
        g.handle(Skip, false);
        assert_eq!(load().saved, Some(Saved::Skipped));
        assert!(!load().first_run());

        let mut g = load();
        complete(&mut g, [0, 0, 2], true);
        assert!(!g.save_failed);
        let mut replay = load();
        replay.open();
        assert_eq!(replay.goal, Some(Goal::Noise));
        assert_eq!(replay.liquid, Some(Answer::Yes));
        assert_eq!(replay.other_app, Some(Answer::Unsure));
        replay.handle(Pick(2), true);
        replay.handle(Skip, true);
        assert_eq!(load().saved, g.saved);
        complete(&mut replay, [2, 1, 1], false);
        assert_ne!(load().saved, g.saved);
        assert_eq!(fs::read(&profiles).unwrap(), b"unchanged");

        fs::write(&file, b"{").unwrap();
        assert!(load().first_run());
        fs::write(&file, [b' '; 4097]).unwrap();
        assert!(load().first_run());
        let mut blocked = Guide::from_path(Some(profiles.join("guide.json")));
        assert_eq!(complete(&mut blocked, [3, 2, 2], false), Tab::Live);
        assert!(blocked.save_failed && !blocked.first_run());
        fs::remove_file(profiles).unwrap();
        fs::remove_file(file).unwrap();
        fs::remove_file(dir.join(SEEN_FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn examples_show_smoothing_and_immediate_protection() {
        let peak = |example| {
            simulation(example)
                .iter()
                .map(|r| r.duty)
                .fold(0., f32::max)
        };
        assert!(peak(0) < 43.);
        assert!(peak(1) > peak(0) + 10.);
        let hot = simulation(2);
        assert!(hot[16].guard && hot[16].duty == 100.);
    }
}
