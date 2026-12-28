//! First-run preferences are advice only. They are never a hardware binding.
use crate::{hub::Tab, profile};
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

// Older versions require this field. Preserve it when editing saved answers,
// but never let it choose a screen or change the user's curve.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LegacyGoal {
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

const ANSWERS: [Answer; 3] = [Answer::Yes, Answer::No, Answer::Unsure];
pub const FINAL_STEP: usize = 2;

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
        goal: LegacyGoal,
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
    pub liquid: Option<Answer>,
    pub other_app: Option<Answer>,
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
        (self.liquid, self.other_app) = match self.saved {
            Some(Saved::Complete {
                liquid, other_app, ..
            }) => (Some(liquid), Some(other_app)),
            _ => (None, None),
        };
    }

    pub fn selection(&self) -> Option<usize> {
        let answer = match self.step {
            0 => self.liquid?,
            1 => self.other_app?,
            _ => return None,
        };
        ANSWERS.iter().position(|a| *a == answer)
    }

    pub fn can_advance(&self) -> bool {
        self.step == FINAL_STEP || self.selection().is_some()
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
    pub fn handle(&mut self, cmd: Command) -> Option<Tab> {
        match cmd {
            Command::Open => {}
            Command::Skip => {
                if self.first_run() {
                    self.save(Saved::Skipped);
                }
                return Some(Tab::Curves);
            }
            Command::Back => self.step = self.step.saturating_sub(1),
            Command::Move(forward) if self.step < FINAL_STEP => {
                let count = ANSWERS.len();
                let i = match (self.selection(), forward) {
                    (None, true) => 0,
                    (None, false) => count - 1,
                    (Some(i), true) => (i + 1) % count,
                    (Some(i), false) => (i + count - 1) % count,
                };
                return self.handle(Command::Pick(i));
            }
            Command::Move(_) => {}
            Command::Pick(i) => match self.step {
                0 if i < ANSWERS.len() => self.liquid = Some(ANSWERS[i]),
                1 if i < ANSWERS.len() => self.other_app = Some(ANSWERS[i]),
                _ => {}
            },
            Command::Next if self.can_advance() => {
                if self.step == FINAL_STEP {
                    self.save(Saved::Complete {
                        goal: match self.saved {
                            Some(Saved::Complete { goal, .. }) => goal,
                            _ => LegacyGoal::Curves,
                        },
                        liquid: self.liquid?,
                        other_app: self.other_app?,
                    });
                    return Some(Tab::Curves);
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
            }) => "Only one app should control a fan. Leave pumps and unfamiliar fans alone.",
            Some(Saved::Complete {
                liquid: Answer::Yes | Answer::Unsure,
                ..
            }) => "Check the cable first. Never choose a pump or a fan you can't identify.",
            _ => {
                "Check that the speed reading and control belong to the same fan. Never choose a pump."
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;

    #[test]
    fn all_answers_are_optional_until_explicitly_chosen() {
        let mut g = Guide::default();
        for index in 0..FINAL_STEP {
            assert_eq!(g.selection(), None);
            g.handle(Pick(3));
            g.handle(Next);
            assert_eq!(g.step, index);
            g.handle(Move(false));
            assert_eq!(g.selection(), Some(2));
            g.handle(Next);
        }
        g.handle(Back);
        assert_eq!(g.other_app, Some(Answer::Unsure));
        g.handle(Move(true));
        assert_eq!(g.other_app, Some(Answer::Yes));
        assert_eq!(g.liquid, Some(Answer::Unsure));
    }

    fn complete(g: &mut Guide, picks: [usize; 2]) -> Tab {
        g.open();
        for i in picks {
            g.handle(Pick(i));
            assert_eq!(g.handle(Next), None);
        }
        assert_eq!(g.step, FINAL_STEP);
        g.handle(Next).unwrap()
    }

    #[test]
    fn every_answer_combination_leads_to_the_curve_editor() {
        for liquid in 0..3 {
            for other in 0..3 {
                assert_eq!(
                    complete(&mut Guide::default(), [liquid, other]),
                    Tab::Curves
                );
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
        assert_eq!(g.liquid, Some(Answer::Yes));
        assert_eq!(g.other_app, Some(Answer::Unsure));
        assert!(!current.exists() && load().first_run());
        g.handle(Pick(2));
        g.handle(Skip);
        assert_eq!(fs::read(&file).unwrap(), legacy);
        assert!(old.exists() && current.exists());
        assert!(!load().first_run());
        assert_eq!(complete(&mut g, [1, 0]), Tab::Curves);
        assert!(matches!(
            load().saved,
            Some(Saved::Complete {
                goal: LegacyGoal::Gaming,
                ..
            })
        ));

        // A previous skip also needs an explicit decision on this line.
        fs::remove_file(&current).unwrap();
        fs::write(&file, br#""skipped""#).unwrap();
        let mut g = load();
        assert!(g.first_run() && g.saved == Some(Saved::Skipped));
        complete(&mut g, [0, 2]);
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
        g.handle(Pick(2));
        assert!(!file.exists() && g.first_run());
        assert_eq!(g.handle(Skip), Some(Tab::Curves));
        assert_eq!(load().saved, Some(Saved::Skipped));
        assert!(!load().first_run());

        let mut g = load();
        complete(&mut g, [0, 2]);
        assert!(!g.save_failed);
        let mut reopened = load();
        reopened.open();
        assert_eq!(reopened.liquid, Some(Answer::Yes));
        assert_eq!(reopened.other_app, Some(Answer::Unsure));
        reopened.handle(Pick(2));
        reopened.handle(Skip);
        assert_eq!(load().saved, g.saved);
        complete(&mut reopened, [1, 1]);
        assert_ne!(load().saved, g.saved);
        assert_eq!(fs::read(&profiles).unwrap(), b"unchanged");

        fs::write(&file, b"{").unwrap();
        assert!(load().first_run());
        fs::write(&file, [b' '; 4097]).unwrap();
        assert!(load().first_run());
        let mut blocked = Guide::from_path(Some(profiles.join("guide.json")));
        assert_eq!(complete(&mut blocked, [2, 2]), Tab::Curves);
        assert!(blocked.save_failed && !blocked.first_run());
        fs::remove_file(profiles).unwrap();
        fs::remove_file(file).unwrap();
        fs::remove_file(dir.join(SEEN_FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn curve_tips_follow_two_questions_and_accept_no_selection() {
        let mut g = Guide::default();
        for i in [1, 0] {
            g.handle(Pick(i));
            assert_eq!(g.handle(Next), None);
        }
        assert_eq!(g.step, FINAL_STEP);
        assert!(g.can_advance() && g.first_run());
        for cmd in [Pick(1), Move(true), Move(false)] {
            assert_eq!(g.handle(cmd), None);
            assert_eq!(g.selection(), None);
        }
        g.handle(Back);
        assert_eq!(g.step, 1);
        assert_eq!(g.selection(), Some(0));
        g.handle(Pick(2));
        assert_eq!(g.handle(Next), None);
        assert_eq!(g.step, FINAL_STEP);
        assert!(g.first_run());
        assert_eq!(g.handle(Next), Some(Tab::Curves));
        assert_eq!(
            g.saved,
            Some(Saved::Complete {
                goal: LegacyGoal::Curves,
                liquid: Answer::No,
                other_app: Answer::Unsure,
            })
        );
    }
}
