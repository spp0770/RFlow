//! Saved setup choices never authorize writes. Control requires a fresh review.
mod review;
use crate::{hub::Tab, profile};
pub use review::Review;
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
    ToggleCase,
    Verify,
    Enable,
    Rescan,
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
pub const FINAL_STEP: usize = 3;

// guide.json records completion or a deliberate skip across all releases.
// Versions 0.10–0.12.0 kept optional preferences in release-specific files.
const CHOICES_FILE: &str = "guide-choices.json";
const CHOICE_PATHS: [&str; 4] = [
    CHOICES_FILE,
    "guide-seen-0.12.json",
    "guide-seen-0.11.json",
    "guide-seen-0.10.json",
];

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

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Cpu,
    Gpu,
    Both,
    Unsure,
}
impl Control {
    pub fn cpu(self) -> bool {
        matches!(self, Self::Cpu | Self::Both)
    }
    pub fn gpu(self) -> bool {
        matches!(self, Self::Gpu | Self::Both)
    }
}
const CONTROLS: [Control; 4] = [Control::Cpu, Control::Gpu, Control::Both, Control::Unsure];

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Choices {
    control: Control,
    preset: usize,
    #[serde(default)]
    cpu_only: bool,
}

pub struct Guide {
    path: Option<PathBuf>,
    saved: Option<Saved>,
    choices: Option<Choices>,
    pub step: usize,
    pub liquid: Option<Answer>,
    pub control: Option<Control>,
    pub include_case: bool,
    pub preset: usize,
    pub review: Review,
    pub verified: bool,
    pub save_failed: bool,
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            path: None,
            saved: None,
            choices: None,
            step: 0,
            liquid: None,
            control: None,
            include_case: true,
            preset: 1,
            review: Review::Idle,
            verified: false,
            save_failed: false,
        }
    }
}
impl Guide {
    pub fn load() -> Self {
        Self::from_path(profile::path().ok().map(|p| p.with_file_name("guide.json")))
    }
    fn from_path(path: Option<PathBuf>) -> Self {
        fn read<T: serde::de::DeserializeOwned>(p: &std::path::Path) -> Option<T> {
            if fs::metadata(p).ok()?.len() > 4096 {
                return None;
            }
            serde_json::from_slice(&fs::read(p).ok()?).ok()
        }
        let saved = path.as_deref().and_then(read);
        let choices = path
            .as_ref()
            .filter(|_| matches!(saved, Some(Saved::Complete { .. })))
            .and_then(|p| {
                CHOICE_PATHS
                    .iter()
                    .find_map(|name| read::<Choices>(&p.with_file_name(name)))
            })
            .filter(|c| c.preset < rflow::PRESETS.len());
        Self {
            path,
            saved,
            choices,
            ..Self::default()
        }
    }
    pub fn first_run(&self) -> bool {
        self.saved.is_none()
    }
    pub fn open(&mut self) {
        self.step = 0;
        self.cancel_review();
        self.liquid = match self.saved {
            Some(Saved::Complete { liquid, .. }) => Some(liquid),
            _ => None,
        };
        self.control = self.choices.map(|c| c.control);
        self.include_case = self.choices.is_none_or(|c| !c.cpu_only);
        self.preset = self.choices.map_or(1, |c| c.preset);
    }
    pub fn selection(&self) -> Option<usize> {
        match self.step {
            0 => ANSWERS.iter().position(|a| Some(*a) == self.liquid),
            1 => CONTROLS.iter().position(|c| Some(*c) == self.control),
            2 => Some(self.preset),
            _ => None,
        }
    }
    pub fn can_advance(&self) -> bool {
        match self.step {
            FINAL_STEP => {
                self.control == Some(Control::Unsure)
                    || matches!(self.review, Review::Unavailable(_))
            }
            _ => self.selection().is_some(),
        }
    }
    pub fn can_enable(&self) -> bool {
        self.step == FINAL_STEP && self.verified && self.review.ready()
    }
    pub fn enter(&self) -> Command {
        if self.can_enable() {
            Command::Enable
        } else {
            Command::Next
        }
    }
    fn save(&mut self, value: Saved) {
        if value != Saved::Skipped {
            self.choices = self.control.map(|control| Choices {
                control,
                preset: self.preset,
                cpu_only: !self.include_case,
            });
        }
        self.save_failed = !self.path.as_ref().is_some_and(|p| {
            profile::write_json(p, &value).is_ok()
                && profile::write_json(&p.with_file_name(CHOICES_FILE), &self.choices).is_ok()
        });
        self.saved = Some(value);
    }
    fn cancel_review(&mut self) {
        self.review = Review::Idle;
        self.verified = false;
    }
    pub fn start_review(&mut self, path: PathBuf) {
        self.cancel_review();
        if self.step == FINAL_STEP && self.control.is_some_and(|c| c != Control::Unsure) {
            self.review = Review::start(path);
        }
    }
    pub fn poll(&mut self, live: &mut crate::live::Live) {
        if let Some(pump) = live.likely_pump.as_deref() {
            // Apply the same veto to every suggested header, including a
            // case fan that becomes suspect after the review was opened.
            live.risks.remember(pump);
        }
        if let (Some(control), Some(cooling)) = (self.control, self.liquid)
            && let Err(e) = self
                .review
                .poll(control, cooling, self.include_case, &mut live.risks)
        {
            self.verified = false;
            self.review = Review::Unavailable(e);
        }
        if !self.review.ready() {
            self.verified = false;
        }
    }
    pub fn handle(&mut self, cmd: Command) -> Option<Tab> {
        match cmd {
            Command::Skip => {
                self.cancel_review();
                if self.first_run() {
                    self.save(Saved::Skipped);
                }
                return Some(Tab::Curves);
            }
            Command::Back => {
                self.cancel_review();
                self.step = self.step.saturating_sub(1);
            }
            Command::Move(forward) if self.step < FINAL_STEP => {
                let count = if self.step == 1 { CONTROLS.len() } else { 3 };
                let i = match (self.selection(), forward) {
                    (None, true) => 0,
                    (None, false) => count - 1,
                    (Some(i), true) => (i + 1) % count,
                    (Some(i), false) => (i + count - 1) % count,
                };
                return self.handle(Command::Pick(i));
            }
            Command::Pick(i) => match self.step {
                0 if i < ANSWERS.len() => self.liquid = Some(ANSWERS[i]),
                1 if i < CONTROLS.len() => self.control = Some(CONTROLS[i]),
                2 if i < rflow::PRESETS.len() => self.preset = i,
                _ => {}
            },
            Command::ToggleCase if self.step == 1 && self.control.is_some_and(Control::cpu) => {
                self.include_case = !self.include_case;
            }
            Command::Verify if self.review.ready() => self.verified = !self.verified,
            Command::Next if self.step < FINAL_STEP && self.can_advance() => self.step += 1,
            Command::Enable | Command::Next
                if self.step == FINAL_STEP
                    && (cmd == Command::Enable && self.can_enable()
                        || cmd == Command::Next && self.can_advance()) =>
            {
                let (goal, other_app) = match self.saved {
                    Some(Saved::Complete {
                        goal, other_app, ..
                    }) => (goal, other_app),
                    _ => (LegacyGoal::Curves, Answer::Unsure),
                };
                self.save(Saved::Complete {
                    goal,
                    liquid: self.liquid?,
                    other_app,
                });
                self.verified = false;
                return Some(Tab::Curves);
            }
            _ => {}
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
    fn questions_require_an_answer_then_default_to_balanced() {
        let mut g = Guide::default();
        for index in 0..2 {
            assert_eq!(g.selection(), None);
            g.handle(Pick(4));
            g.handle(Next);
            assert_eq!(g.step, index);
            g.handle(Move(false));
            assert_eq!(g.selection(), Some(index + 2));
            g.handle(Next);
        }
        assert_eq!(g.preset, 1);
        assert!(g.can_advance());
        g.handle(Back);
        assert_eq!(g.control, Some(Control::Unsure));
        g.handle(Move(true));
        assert_eq!(g.control, Some(Control::Cpu));
        assert_eq!(g.liquid, Some(Answer::Unsure));
    }
    fn complete(g: &mut Guide, picks: [usize; 2]) -> Tab {
        g.open();
        for i in picks {
            g.handle(Pick(i));
            assert_eq!(g.handle(Next), None);
        }
        assert_eq!(g.handle(Next), None);
        assert_eq!(g.step, FINAL_STEP);
        if g.control != Some(Control::Unsure) {
            assert_eq!(g.handle(Next), None);
            g.review = Review::Unavailable("Missing".into());
        }
        assert_eq!(g.handle(Enable), None);
        g.handle(Next).unwrap()
    }
    #[test]
    fn unavailable_or_unsure_finishes_without_enabling() {
        for liquid in 0..3 {
            for scope in 0..4 {
                assert_eq!(
                    complete(&mut Guide::default(), [liquid, scope]),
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
    fn upgrades_keep_setup_complete_and_read_legacy_answers_without_permission() {
        let dir = test_dir("upgrade");
        let file = dir.join("guide.json");
        let old = dir.join("guide-seen-0.11.json");
        let recent = dir.join("guide-seen-0.12.json");
        let current = dir.join(CHOICES_FILE);
        let load = || Guide::from_path(Some(file.clone()));
        fs::write(&old, br#"{"control":"cpu","preset":0}"#).unwrap();
        assert!(load().first_run());
        let legacy = br#"{"complete":{"goal":"gaming","liquid":"yes","other_app":"unsure"}}"#;
        fs::write(&file, legacy).unwrap();

        assert!(!load().first_run());
        let mut g = load();
        g.open();
        assert_eq!(g.liquid, Some(Answer::Yes));
        assert_eq!(g.control, Some(Control::Cpu));
        assert!(g.include_case && !g.can_enable());
        assert_eq!(g.preset, 0);
        fs::write(&recent, br#"{"control":"both","preset":2}"#).unwrap();
        let mut g = load();
        g.open();
        assert_eq!(g.control, Some(Control::Both));
        assert_eq!(g.preset, 2);
        g.handle(Pick(2));
        g.handle(Skip);
        assert_eq!(fs::read(&file).unwrap(), legacy);
        assert!(old.exists() && !current.exists());
        assert!(!load().first_run());
        assert_eq!(complete(&mut g, [1, 0]), Tab::Curves);
        let mut reopened = load();
        reopened.open();
        assert_eq!(reopened.control, Some(Control::Cpu));
        assert!(matches!(
            load().saved,
            Some(Saved::Complete {
                goal: LegacyGoal::Gaming,
                ..
            })
        ));

        // A deliberate skip remains valid even when preferences are missing.
        fs::remove_file(&current).unwrap();
        fs::write(&file, br#""skipped""#).unwrap();
        let mut g = load();
        assert!(!g.first_run() && g.saved == Some(Saved::Skipped));
        assert!(g.choices.is_none());
        complete(&mut g, [0, 2]);
        assert!(!load().first_run());
        assert_eq!(load().saved, g.saved);

        fs::remove_file(current).unwrap();
        fs::remove_file(recent).unwrap();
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
        assert_eq!(reopened.control, Some(Control::Both));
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
        fs::remove_file(dir.join(CHOICES_FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn revisiting_setup_restores_preferences_but_never_permission() {
        let dir = test_dir("choices");
        let p = dir.join("guide.json");
        let mut g = Guide::from_path(Some(p.clone()));
        for cmd in [
            Pick(0),
            Next,
            Pick(0),
            ToggleCase,
            Pick(3),
            Next,
            Pick(2),
            Next,
        ] {
            assert_eq!(g.handle(cmd), None);
        }
        assert_eq!(g.handle(Next), Some(Tab::Curves));
        let mut reopened = Guide::from_path(Some(p.clone()));
        reopened.open();
        assert_eq!(reopened.control, Some(Control::Unsure));
        assert_eq!(reopened.preset, 2);
        assert!(!reopened.include_case);
        assert!(!reopened.can_enable());
        assert_eq!(reopened.handle(Enable), None);
        fs::remove_file(p).unwrap();
        fs::remove_file(dir.join(CHOICES_FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
#[cfg(test)]
mod session_tests {
    use super::*;
    use crate::app::{Action, App, Modal};
    use Command::*;
    use rflow::Curve;
    use std::{
        thread,
        time::{Duration, Instant},
    };
    fn mock() -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/debug/examples")
            .join(format!("mock{}", std::env::consts::EXE_SUFFIX))
    }
    fn begin(scope: usize, preset: usize) -> App {
        let mut a = App::new();
        a.modal = Modal::Guide;
        a.guide.open();
        for cmd in [Pick(0), Next, Pick(scope), Next, Pick(preset), Next] {
            a.setup_action(cmd, mock);
        }
        assert_eq!(a.guide.step, FINAL_STEP);
        assert!(a.link.is_none());
        a
    }
    fn wait(a: &mut App, predicate: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !predicate(a) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "fixture did not respond: {}",
                a.message
            );
            thread::sleep(Duration::from_millis(20));
            a.tick();
        }
    }
    #[test]
    #[ignore = "Uses the offline motherboard fixture"]
    fn long_setup_with_fresh_readings_can_start_the_reviewed_fans() {
        let mut a = App::new();
        a.modal = Modal::Guide;
        a.guide.open();
        for cmd in [Pick(0), Next, Pick(0), Next, Pick(0), Next] {
            a.guide.handle(cmd);
        }
        a.guide.review = Review::Scanning(crate::link::Scan::fixture("--saved-calibration"));
        let started = Instant::now();
        wait(&mut a, |a| {
            a.guide.review.ready() && started.elapsed() > Duration::from_secs(3)
        });
        a.action(Action::Guide(Verify));
        a.action(Action::Guide(Enable));
        assert!(a.active());
        wait(&mut a, |a| {
            !a.active() || a.link.as_ref().is_some_and(|link| link.acknowledged())
        });
        assert!(a.active(), "{}", a.message);
        let link = a.link.as_ref().unwrap();
        assert!(link.targets.iter().all(|t| t.sample.applied > 0));
        assert_eq!(
            link.targets
                .iter()
                .map(|t| (t.fan.name.as_str(), t.group))
                .collect::<Vec<_>>(),
            [
                ("IT8696E / CPU_FAN", 0),
                ("IT8696E / SYS_FAN2", 2),
                ("IT8696E / SYS_FAN3", 2)
            ]
        );
        assert_eq!(a.groups.curve(2), Curve::preset(0));
        assert_eq!(link.source(2), "CPU temperature");
        a.stop();
    }
    #[test]
    #[ignore = "Uses the offline Rust mock worker"]
    fn expired_reply_still_blocks_control_after_confirmation() {
        let mut a = begin(0, 0);
        wait(&mut a, |a| a.guide.review.ready());
        a.action(Action::Guide(Verify));
        a.action(Action::Guide(Enable));
        assert!(a.active());
        thread::sleep(Duration::from_millis(2100));
        a.tick();
        assert!(!a.active());
        assert!(
            a.message.contains(crate::link::SAMPLE_TIMEOUT),
            "{}",
            a.message
        );
    }
    #[test]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn only_a_verified_finish_arms_the_previewed_fans_and_preset() {
        for (scope, preset, ids) in [
            (0, 2, vec![0, 2]),
            (1, 0, vec![1, 1]),
            (2, 1, vec![0, 2, 1, 1]),
        ] {
            let mut a = begin(scope, preset);
            let profiles = a.profiles;
            let previous = [a.groups.curve(0), a.groups.curve(1)];
            a.action(Action::Guide(Verify));
            a.action(Action::Guide(Enable));
            assert!(!a.guide.verified && !a.active());
            wait(&mut a, |a| a.guide.review.ready());
            a.action(Action::Guide(Next));
            a.action(Action::Guide(Enable));
            assert!(!a.active() && a.modal == Modal::Guide);
            a.action(Action::Guide(Verify));
            assert!(a.guide.can_enable());
            a.action(Action::Guide(Next));
            assert!(a.modal == Modal::Guide && !a.active());
            a.action(Action::Guide(a.guide.enter()));
            assert!(a.active() && a.modal == Modal::None);
            wait(&mut a, |a| {
                a.link
                    .as_ref()
                    .is_some_and(|l| l.targets.iter().all(|t| t.sample.applied > 0))
            });
            let l = a.link.as_ref().unwrap();
            assert!(l.guided && l.grouped() && !l.automatic);
            assert_eq!(l.targets.iter().map(|t| t.group).collect::<Vec<_>>(), ids);
            for t in &l.targets {
                assert!(t.fan.gpu || matches!(t.fan.name.as_str(), "CPU_FAN" | "SYS_FAN2"));
                assert_eq!(a.groups.curve(t.group), Curve::preset(preset));
            }
            assert_eq!(a.curve(), Curve::preset(preset));
            assert_eq!(a.profiles, profiles);
            assert!(!a.dirty());
            #[cfg(windows)]
            {
                assert_eq!(a.startup.mode, crate::startup::Mode::Off);
                assert_eq!(
                    a.startup.checkbox(&a).2,
                    "Apply these curve settings at Windows sign-in"
                );
            }
            a.stop();
            assert!(!a.active() && a.link.is_none());
            assert_eq!(a.profiles, profiles);
            assert_eq!([a.groups.curve(0), a.groups.curve(1)], previous);
        }
    }
    #[test]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn detecting_usb_after_preview_revokes_cpu_confirmation_but_allows_gpu_only() {
        let mut a = begin(2, 1);
        wait(&mut a, |a| a.guide.review.ready());
        a.action(Action::Guide(Verify));
        assert!(a.guide.can_enable());
        a.hub.live.risks.usb = Some(crate::usb::AMBIGUOUS.into());
        wait(&mut a, |a| matches!(a.guide.review, Review::Unavailable(_)));
        a.action(Action::Guide(Enable));
        assert!(!a.active());
        let mut a = begin(1, 1);
        a.hub.live.risks.usb = Some(crate::usb::AMBIGUOUS.into());
        wait(&mut a, |a| a.guide.review.ready());
    }
    #[test]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn pump_signal_revokes_a_pending_confirmation() {
        for header in ["IT8696E / CPU_FAN", "SYS_FAN2_RPM"] {
            let mut a = begin(2, 1);
            wait(&mut a, |a| a.guide.review.ready());
            a.action(Action::Guide(Verify));
            assert!(a.guide.can_enable());
            a.hub.live.likely_pump = Some(header.into());
            assert!(a.refresh());
            assert!(matches!(a.guide.review, Review::Unavailable(_)));
            assert!(a.hub.live.risks.contains(header));
            a.action(Action::Guide(Enable));
            assert!(!a.guide.verified && a.link.is_none());
        }
    }
    #[test]
    #[ignore = "Build the Rust mock with cargo build --example mock first"]
    fn review_back_retry_skip_and_unsure_keep_fans_read_only() {
        let mut a = begin(3, 1);
        assert!(matches!(a.guide.review, Review::Idle));
        a.action(Action::Guide(Next));
        assert!(a.link.is_none() && a.modal == Modal::None);
        let mut a = begin(2, 1);
        wait(&mut a, |a| a.guide.review.ready());
        a.action(Action::Guide(Verify));
        a.action(Action::Guide(Back));
        assert!(!a.guide.verified && matches!(a.guide.review, Review::Idle));
        a.setup_action(Next, || mock().with_file_name("no-such-rflow-fixture.exe"));
        assert!(matches!(a.guide.review, Review::Unavailable(_)));
        a.setup_action(Rescan, mock);
        wait(&mut a, |a| a.guide.review.ready());
        assert!(!a.guide.can_enable());
        a.action(Action::Guide(Verify));
        a.action(Action::Cancel);
        assert!(a.link.is_none() && a.modal == Modal::None && !a.guide.verified);
    }
}
