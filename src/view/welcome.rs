use super::*;
use crate::{
    guide::{self, Answer, Command, Goal},
    logs::Unit,
};

const STEPS: &[&str] = &[
    "Your goal",
    "Cooling system",
    "Other fan apps",
    "Try a fan curve",
    "Your next step",
];

impl View<'_> {
    pub(super) fn welcome(&mut self) {
        let (a, c) = (self.a, self.c);
        let g = &a.guide;
        let live = &a.hub.live;
        let speeds = live.count(Unit::Rpm);
        let temps = live.count(Unit::Celsius);
        let target = g.destination(speeds > 0);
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
        let total = STEPS.len() + usize::from(has_setup);
        c.clear(BG);
        c.logo(46., 34., 18., MINT);
        c.text([72., 11., 92., 44.], "RFlow", 25., FG, true, LEFT);
        c.rect([162., 22., 1., 24.], 0., LINE);
        c.text(
            [182., 11., 200., 44.],
            if shortcut {
                "Sensor access"
            } else {
                "Setup guide"
            },
            17.,
            DIM,
            true,
            LEFT,
        );
        c.dot([667., 34.], 4., MINT);
        c.text(
            [678., 14., 184., 39.],
            "Fans unchanged",
            15.,
            MINT,
            true,
            LEFT,
        );
        self.button(
            [870., 14., 142., 39.],
            if shortcut {
                "Close"
            } else if g.first_run() {
                "Skip guide"
            } else {
                "Close guide"
            },
            if busy { Nothing } else { Guide(Command::Skip) },
            EDGE,
        );
        c.rect([0., 65., WIDTH, 1.], 0., LINE);

        self.panel([28., 94., 275., 551.]);
        c.text(
            [50., 112., 225., 30.],
            &if shortcut {
                "WINDOWS SETUP".into()
            } else {
                format!("STEP {} OF {total}", step + 1)
            },
            13.,
            MINT,
            true,
            LEFT,
        );
        #[cfg(windows)]
        if shortcut {
            self.access_sidebar()
        }
        let labels = has_setup
            .then_some("Sensor access")
            .into_iter()
            .chain(STEPS.iter().copied());
        for (i, label) in labels.take(if shortcut { 0 } else { total }).enumerate() {
            let gap = if has_setup { 44. } else { 52. };
            let y = 176. + gap * i as f32;
            let (done, on) = (i < step, i == step);
            if i > 0 {
                c.rect(
                    [67., y - gap + 15., 2., gap - 30.],
                    0.,
                    if i <= step { MINT } else { LIT },
                );
            }
            c.dot(
                [68., y],
                15.,
                if on {
                    MINT
                } else if done {
                    DEEP
                } else {
                    EDGE
                },
            );
            if done && i == 0 && has_setup && live.gpu_only {
                c.rect([62., y - 1., 12., 2.], 1., GOLD);
            } else if done {
                c.line(&[[62., y], [66., y + 4.], [74., y - 5.]], 2., MINT);
            } else {
                c.text(
                    [53., y - 16., 30., 30.],
                    &(i + 1).to_string(),
                    14.,
                    if on { BG } else { DIM },
                    true,
                    CENTER,
                );
            }
            c.text(
                [98., y - 18., 190., 36.],
                label,
                16.,
                if on { FG } else { DIM },
                on,
                LEFT,
            );
        }
        c.rect([52., 428., 227., 1.], 0., LINE);
        c.text(
            [50., 446., 230., 26.],
            "THIS COMPUTER",
            13.,
            FAINT,
            true,
            LEFT,
        );
        let cpu = a.machine.cpu.trim_end_matches(" Processor");
        for (i, value) in [cpu, a.machine.board.as_str()].into_iter().enumerate() {
            let fallback = ["Processor unknown", "Board unknown"][i];
            c.text(
                [50., 477. + i as f32 * 25., 233., 24.],
                if value.is_empty() { fallback } else { value },
                14.,
                FG,
                i == 0,
                LEFT,
            );
        }
        let status = if live.stale() {
            "Waiting for fresh readings".into()
        } else if !live.error.is_empty() && live.history.is_empty() {
            "Sensors unavailable".into()
        } else if live.history.is_empty() {
            "Looking for sensors…".into()
        } else {
            format!("Speed ({speeds})  ·  Temperature ({temps})")
        };
        c.text([50., 545., 232., 27.], &status, 14., DIM, false, LEFT);
        let (state, col) = if live.gpu_only {
            ("Limited sensor access", GOLD)
        } else if speeds + temps == 0 {
            ("No readings yet", FAINT)
        } else {
            ("Live readings", MINT)
        };
        c.dot([58., 600.], 4., col);
        c.text([69., 584., 208., 32.], state, 14., col, true, LEFT);
        #[cfg(windows)]
        if let Some(origin) = a.access.page {
            self.sensor_access(origin);
            return;
        }

        match g.step {
            0 => {
                self.intro(
                    if has_setup {
                        "Choose a starting point"
                    } else {
                        "Welcome to RFlow"
                    },
                    "What would you like to do first?",
                    "Three quick questions and a demo. Your answers stay on this PC.",
                );
                self.choices(&[
                    (
                        "Find a noisy fan",
                        "See which fan speeds up when you hear a burst.",
                    ),
                    (
                        "Watch temperatures while gaming",
                        "Follow heat and fan speed during a game.",
                    ),
                    (
                        "Learn how fan curves work",
                        "Try a virtual fan before changing any settings.",
                    ),
                    ("I’m not sure yet", "Start with a tour of the basics."),
                ]);
            }
            1 => {
                self.intro(
                    "Does your PC use liquid cooling?",
                    "A liquid cooler uses a pump to move coolant through tubes to a radiator.",
                    "It may be listed as water cooling, an AIO or a custom loop.",
                );
                self.choices(&[
                    (
                        "Yes, I use liquid cooling",
                        "I have tubes running to a radiator with fans.",
                    ),
                    (
                        "No, I use air cooling",
                        "My cooler has metal fins and no liquid loop.",
                    ),
                    ("I’m not sure", "No need to open the case or guess."),
                ]);
                self.cooler_examples();
                let hint = self.pump_hint();
                self.tip(&hint, "Leave pumps and unidentified fans alone. Speed alone can’t confirm the wiring.");
            }
            2 => {
                self.intro(
                    "Does another app control your fans?",
                    "Think of a cooling app or a utility that came with your computer.",
                    "The built-in controls in your PC’s BIOS don’t count as another app.",
                );
                self.choices(&[
                    (
                        "Yes, I use another app",
                        "I set fan speeds or choose cooling modes in another program.",
                    ),
                    (
                        "No, I don’t use one",
                        "I only use the built-in settings or haven’t changed them.",
                    ),
                    ("I’m not sure", "I don’t know what runs in the background."),
                ]);
                let note = match g.other_app {
                    Some(Answer::Yes) => {
                        "Keep your current app in charge while you monitor with RFlow."
                    }
                    Some(Answer::No) => {
                        "You can watch and record readings without changing how fans run."
                    }
                    _ => "You can start by watching readings. No need to close anything now.",
                };
                self.tip(
                    note,
                    "Two apps trying to set the same fan speed can interfere with each other.",
                );
            }
            3 => self.guide_demo(),
            _ => self.recommendation(target),
        }

        c.rect([28., 670., 984., 1.], 0., LINE);
        if step > 0 {
            self.button([28., 691., 114., 42.], "Back", Guide(Command::Back), EDGE);
        }
        let keys = match g.step {
            0 => "Choose 1–4 or use ↑ ↓     ·     Enter to continue",
            4 => "You can revisit this from Live → Setup guide.",
            _ => "Choose 1–3 or use ↑ ↓     ·     Enter to continue",
        };
        c.text([166., 691., 603., 42.], keys, 14., DIM, false, LEFT);
        let label = match (g.step, target) {
            (4, Tab::Curves) => "Open Curves",
            (4, Tab::Sessions) => "Open Sessions",
            (4, _) => "Open Live",
            _ => "Continue",
        };
        self.button(
            [802., 691., 210., 42.],
            label,
            if g.can_advance() {
                Guide(Command::Next)
            } else {
                Nothing
            },
            MINT,
        );
    }

    pub(super) fn intro(&self, title: &str, line1: &str, line2: &str) {
        self.c
            .text([342., 95., 670., 49.], title, 29., FG, true, LEFT);
        self.c
            .text([343., 151., 668., 28.], line1, 17., FG, false, LEFT);
        self.c
            .text([343., 179., 668., 26.], line2, 16., DIM, false, LEFT);
    }

    fn choices(&mut self, items: &[(&str, &str)]) {
        let c = self.c;
        for (i, (title, caption)) in items.iter().enumerate() {
            let y = 232. + 103. * i as f32;
            let rect = [344., y, 668., 88.];
            let act = Guide(Command::Pick(i));
            let on = self.a.guide.selection() == Some(i);
            let hover = self.a.hover == act;
            c.rect(
                rect,
                12.,
                if on {
                    MINT
                } else if hover {
                    DIM
                } else {
                    LINE
                },
            );
            c.rect(
                [345., y + 1., 666., 86.],
                11.,
                if on {
                    DEEP
                } else if hover {
                    EDGE
                } else {
                    PANEL
                },
            );
            c.dot([381., y + 44.], 10., if on { MINT } else { FAINT });
            c.dot([381., y + 44.], 8., if on { DEEP } else { PANEL });
            if on {
                c.dot([381., y + 44.], 5., MINT);
            }
            c.text(
                [408., y + 13., 581., 29.],
                title,
                18.,
                if on { MINT } else { FG },
                true,
                LEFT,
            );
            c.text(
                [
                    408.,
                    y + 44.,
                    if self.a.guide.step == 1 { 422. } else { 581. },
                    27.,
                ],
                caption,
                15.,
                if on { FG } else { DIM },
                false,
                LEFT,
            );
            self.zones.push((rect, act));
        }
    }

    // Keep the two examples legible at the same scale without loading assets.
    fn cooler_examples(&self) {
        let c = self.c;
        // A pump block, two hoses and a dual-fan radiator.
        for offset in [0., 8.] {
            c.line(
                &[
                    [875., 279. + offset],
                    [875., 268. + offset],
                    [883., 260. + offset],
                    [903., 260. + offset],
                    [914., 271. + offset],
                ],
                3.,
                BLUE,
            );
        }
        c.rect([859., 274., 32., 26.], 5., DIM);
        c.dot([875., 287.], 10., BG);
        c.dot([875., 287.], 6., BLUE);
        c.rect([912., 254., 78., 44.], 5., DIM);
        for x in [933., 969.] {
            c.dot([x, 276.], 17., BG);
            c.logo(x, 276., 15., BLUE);
        }
        // The fin stack extends behind the front fan on an air cooler.
        for row in 0..10 {
            c.rect([892., 353. + row as f32 * 5., 65., 3.], 1., DIM);
        }
        c.rect([905., 351., 49., 53.], 4., FAINT);
        c.dot([930., 377.], 23., BG);
        c.logo(930., 377., 20., MINT);
        c.rect([915., 404., 30., 5.], 1., DIM);
    }

    fn pump_hint(&self) -> String {
        let live = &self.a.hub.live;
        match (
            self.a.guide.liquid,
            live.likely_pump.as_deref().filter(|_| !live.stale()),
        ) {
            (Some(Answer::No), Some(name)) => {
                format!("{name} runs like a pump, but it may be a fast fan.")
            }
            (_, Some(name)) => format!("Possible pump on {name}, based on its speed pattern."),
            (Some(Answer::Yes), _) => {
                "Plan for a pump even if its speed doesn’t appear here.".into()
            }
            (Some(Answer::No), _) => "A fast fan can look like a pump in the readings.".into(),
            _ => "A pump may be present even if RFlow can’t see it.".into(),
        }
    }

    fn tip(&self, heading: &str, body: &str) {
        self.c.rect([344., 548., 668., 94.], 11., PANEL);
        self.c.rect([344., 568., 3., 54.], 1., GOLD);
        self.c
            .text([364., 563., 629., 30.], heading, 16., FG, true, LEFT);
        self.c
            .text([364., 593., 629., 29.], body, 15., DIM, false, LEFT);
    }

    fn guide_demo(&mut self) {
        self.intro(
            "Try a virtual fan",
            "A fan curve tells the fan how hard to run at each temperature.",
            "Choose an example to see how the Quiet preset responds. This is a simulation.",
        );
        let c = self.c;
        let example = self.a.guide.example;
        for (i, name) in ["Brief spike", "Sustained load", "High heat"]
            .iter()
            .enumerate()
        {
            self.button(
                [344. + i as f32 * 226., 231., 216., 42.],
                name,
                Guide(Command::Pick(i)),
                if i == example { MINT } else { EDGE },
            );
        }
        let trace = guide::simulation(example);
        self.panel([344., 291., 668., 239.]);
        for (i, (label, suffix, color, min, max)) in [
            ("Temperature", "°C", GOLD, 45., 90.),
            ("Fan target", "%", MINT, 35., 105.),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 311. + i as f32 * 94.;
            let mut peak = 0f32;
            let mut j = 0;
            let points = trace.map(|r| {
                let v = if i == 0 { r.raw } else { r.duty };
                peak = peak.max(v);
                let x = 531. + j as f32 * 5.7;
                j += 1;
                [x, y + 72. - (v - min) / (max - min) * 72.]
            });
            c.text([366., y + 6., 154., 27.], label, 15., DIM, false, LEFT);
            c.text(
                [366., y + 33., 154., 29.],
                &format!("{peak:.0}{suffix} peak"),
                18.,
                color,
                true,
                LEFT,
            );
            c.rect([531., y + 72., 456., 1.], 0., LINE);
            for k in 0..=4 {
                let x = 531. + 114. * k as f32;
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
                "One second of heat barely moves the fan target.",
                "Smoothing filters short spikes so the fan doesn’t rush up and down.",
            ),
            1 => (
                "When the heat lasts, the target climbs.",
                "The fan ramps up gradually and waits before slowing back down.",
            ),
            _ => (
                "At high heat the target jumps straight to 100%.",
                "RFlow’s heat protection takes priority over smoothing.",
            ),
        };
        self.tip(heading, body);
    }

    fn recommendation(&self, target: Tab) {
        let c = self.c;
        let g = &self.a.guide;
        let live = &self.a.hub.live;
        self.intro(
            "Your next step",
            "Your fans and curves are unchanged.",
            "Finishing saves these answers on this PC. You can change them later.",
        );
        let (title, first, second) = match (g.goal, target) {
            (Some(Goal::Noise), Tab::Sessions) if live.gpu_only => (
                "Check your graphics card fans",
                "Only graphics card fan speeds are available. Click Record, then",
                "Mark burst when you hear noise. Check for a speed jump in Compare.",
            ),
            (Some(Goal::Noise), Tab::Sessions) => (
                "Record a noisy moment",
                "In Sessions, choose a duration and click Record. Click Mark burst",
                "when you hear the noise. Compare two recordings to spot changes.",
            ),
            (Some(Goal::Noise), _) => (
                "Look for speed readings in Live",
                "No fan speeds are visible yet. Try Rescan in Live. Once you see",
                "speeds in RPM, record a session and click Mark burst when it gets loud.",
            ),
            (Some(Goal::Gaming), _) if live.count(Unit::Celsius) == 0 => (
                "Look for temperatures in Live",
                "No temperatures are visible yet. Try Rescan in Live. Once you",
                "see readings in °C, click Record before starting a game.",
            ),
            (Some(Goal::Gaming), _) => (
                "Watch your game in Live",
                "Select a temperature to see its recent history. To review a longer",
                "game, click Record before you play. Find the log in Sessions.",
            ),
            (Some(Goal::Curves), _) => (
                "Experiment in Curves",
                "Drag a point to change the virtual fan target. Try a short spike,",
                "then a longer load. You can explore without connecting a fan.",
            ),
            _ => (
                "Explore your readings in Live",
                "Select a sensor to see its recent history. RPM means revolutions",
                "per minute. Zero can mean a stopped fan or an unused connector.",
            ),
        };
        c.rect([344., 231., 668., 134.], 12., DEEP);
        c.text([365., 246., 620., 34.], title, 20., MINT, true, LEFT);
        c.text([365., 288., 620., 26.], first, 16., FG, false, LEFT);
        c.text([365., 314., 620., 26.], second, 16., FG, false, LEFT);
        let other = match g.other_app {
            Some(Answer::Yes) => "Keep using your current fan app. Use RFlow to watch and record.",
            Some(Answer::No) => "Only one program should set the speed of any given fan.",
            _ => "Check for other cooling apps before letting RFlow control a fan.",
        };
        let access = if live.gpu_only {
            "For CPU and board readings, choose Sensor access on Live."
        } else if live.count(Unit::Rpm) == 0 || live.count(Unit::Celsius) == 0 {
            "Check sensor access and try Rescan in Live if readings are missing."
        } else {
            "One speed reading can represent several fans connected together."
        };
        for (i, (label, body)) in [
            ("Cooling system", self.pump_hint().as_str()),
            ("Other fan apps", other),
            ("Sensor access", access),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 388. + i as f32 * 85.;
            c.text([344., y, 666., 26.], label, 15., DIM, true, LEFT);
            c.text([344., y + 27., 666., 30.], body, 16., FG, false, LEFT);
            if i < 2 {
                c.rect([344., y + 69., 668., 1.], 0., LINE);
            }
        }
    }
}
