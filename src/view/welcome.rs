//! Setup uses the same step rail and bottom controls on both platforms.
use super::*;
use crate::guide::{Answer, Command, Control, FINAL_STEP, Review};
use crate::layout::{HEIGHT, Layout, STACK_HEIGHT, WIDTH};
use crate::units::Unit;

// Keep text and controls at native size. Only the illustration scales, moving
// below the options in a tall window. The footer is shared by all guide steps.
impl Layout {
    pub(super) fn guide_column(self) -> f32 {
        if self.stacked {
            self.width - 64.
        } else {
            590. + (self.width - WIDTH) * 0.62
        }
    }

    pub(super) fn guide_extra(self) -> f32 {
        if self.stacked {
            (self.height - STACK_HEIGHT) * 0.5
        } else {
            self.height - HEIGHT
        }
    }

    pub(super) fn guide_note_y(self) -> f32 {
        self.height - if self.stacked { 210. } else { 204. }
    }

    pub(super) fn guide_buttons(self) -> f32 {
        self.height - if self.stacked { 74. } else { 83. }
    }

    fn guide_footer(self) -> f32 {
        self.height - if self.stacked { 130. } else { 104. }
    }

    fn guide_review(self, count: usize) -> (f32, f32) {
        let row = if self.stacked {
            ((self.height - 500.) / count.max(1) as f32).min(98.)
        } else {
            let base = if count > 5 { 34. } else { 48. };
            base + self.guide_extra() / crate::worker::MAX_FANS as f32
        };
        (row, (262. + row * count as f32).max(self.height - 308.))
    }

    pub(super) fn guide_hint(self, x: f32, width: f32) -> Box2 {
        if self.stacked {
            [32., self.height - 125., self.width - 64., 42.]
        } else {
            [x, self.guide_buttons(), width, 46.]
        }
    }

    fn guide_art(self, stacked_top: f32) -> (Pos, f32) {
        let [x, y, w, h] = if self.stacked {
            let y = stacked_top + self.guide_extra();
            [32., y, self.width - 64., self.guide_note_y() - y - 12.]
        } else {
            let x = 62. + self.guide_column();
            [x, 198., self.width - 32. - x, 319. + self.guide_extra()]
        };
        // The illustration source bounds are [652, 198, 356, 319].
        let scale = (w / 356.).min(h / 319.);
        (
            [x + w * 0.5 - 830. * scale, y + h * 0.5 - 357.5 * scale],
            scale,
        )
    }
}

impl View<'_> {
    pub(super) fn guide_illustration(&mut self, top: f32, draw: impl FnOnce(&mut Self)) {
        let (origin, scale) = self.a.layout.guide_art(top);
        self.placed(origin, scale, draw);
    }

    pub(super) fn welcome(&mut self) {
        let (a, c) = (self.a, self.c);
        let l = a.layout;
        let width = l.width - 64.;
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
        c.masthead(l.width - if shortcut { 187. } else { 313. });
        if !shortcut {
            c.text(
                [l.width - 300., 24., 116., 38.],
                &format!("STEP {} / {total}", step + 1),
                14.,
                DIM,
                true,
                RIGHT,
            );
            let labels = ["ACCESS", "COOLING", "FANS", "PRESET", "REVIEW"];
            let stride = (width + 6.) / total as f32;
            for (i, label) in labels[labels.len() - total..].iter().enumerate() {
                let x = 32. + i as f32 * stride;
                let (bg, ink) = if i == step {
                    (MINT, BG)
                } else if i < step {
                    (DEEP, MINT)
                } else {
                    (EDGE, DIM)
                };
                c.tab([x, 82., stride - 6., 40.], bg);
                c.text(
                    [x + 11., 81., stride - 35., 40.],
                    label,
                    if stride < 145. { 15. } else { 18. },
                    ink,
                    true,
                    LEFT,
                );
                if i == step {
                    c.pointer([x + stride - 32., 96.], 14., BG);
                }
            }
        }
        c.rect([32., 73., width, 2.], 0., DIM);
        c.rect([32., l.guide_footer(), width, 2.], 0., DIM);
        self.button(
            [l.width - 160., 25., 128., 38.],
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
                    ("CPU", "The processor fan and optional case fans."),
                    ("GPU", "Fans on your graphics card."),
                    ("Both", "CPU and GPU fans, with optional case fans."),
                    (
                        "I’m not sure",
                        "Leave fan speeds alone and explore the editor first.",
                    ),
                ]);
                if g.control.is_some_and(Control::cpu) {
                    self.guide_check(
                        l.guide_note_y(),
                        Command::ToggleCase,
                        g.include_case,
                        "Include case fans",
                        "Case fans follow their own CPU curve. Suspected pumps stay off the list.",
                    );
                } else {
                    self.guide_note(
                        "Choose CPU or Both to include case fans.",
                        "RFlow excludes suspected pumps. Pick individual fans later in Fan curve.",
                        MINT,
                    );
                }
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
            self.button(
                [32., l.guide_buttons(), 136., 46.],
                "Back",
                Guide(Command::Back),
                EDGE,
            );
        }
        let hint = match g.step {
            1 if g.control.is_some_and(Control::cpu) => {
                "Space toggles case fans. Enter to continue."
            }
            1 => "Choose with 1–4 or ↑ ↓, then press Enter.",
            FINAL_STEP if g.review.ready() => "Space to check the box, Enter to enable.",
            FINAL_STEP => "You can return to setup from Sensors.",
            _ => "Choose with 1–3 or ↑ ↓, then press Enter.",
        };
        c.text(
            l.guide_hint(if step > 0 { 192. } else { 32. }, 500.),
            hint,
            14.,
            DIM,
            false,
            LEFT,
        );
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
        self.button(
            [l.width - 294., l.guide_buttons(), 262., 46.],
            label,
            action,
            MINT,
        );
    }

    pub(super) fn guide_intro(&self, title: &str, subtitle: &str) {
        let width = self.a.layout.width - 64.;
        self.c.head(
            [29., 131., width + 4., 40.],
            &title.to_uppercase(),
            27.,
            FG,
            LEFT,
        );
        self.c
            .text([32., 169., width, 25.], subtitle, 17., DIM, false, LEFT);
    }

    fn choices(&mut self, items: &[(&str, &str)]) {
        let c = self.c;
        let g = &self.a.guide;
        let selected = g.selection();
        let width = self.a.layout.guide_column();
        let stride = (300. + self.a.layout.guide_extra()) / items.len() as f32;
        c.kicker(
            [32., 198., 570., 19.],
            ["COOLING TYPE", "FAN CONTROL", "SPEED PRESET"][g.step],
            DIM,
        );
        for (i, (title, caption)) in items.iter().enumerate() {
            let h = stride - 7.;
            let y = 224. + stride * i as f32;
            let act = Guide(Command::Pick(i));
            let on = selected == Some(i);
            let hover = self.a.hover == act;
            let (bg, ink, faint) = if on {
                (MINT, BG, BG)
            } else if hover {
                (LIT, MINT, FG)
            } else {
                (EDGE, FG, DIM)
            };
            let cy = y + h / 2.;
            let key = [32., y, 53., h];
            c.cut(
                key,
                9.,
                if on {
                    FG
                } else if hover {
                    MINT
                } else {
                    LINE
                },
            );
            c.head(
                key,
                ["1", "2", "3", "4"][i],
                22.,
                if on || hover { BG } else { DIM },
                CENTER,
            );
            c.tab([91., y, width - 59., h], bg);
            c.head(
                [107., cy - 28., 370., 32.],
                &title.to_uppercase(),
                18.,
                ink,
                LEFT,
            );
            c.text(
                [108., cy + 2., width - 120., 25.],
                caption,
                15.,
                faint,
                false,
                LEFT,
            );
            if g.step == 2 && i == 1 {
                c.kicker(
                    [246., cy - 21., 200., 20.],
                    "RECOMMENDED",
                    if on { BG } else { MINT },
                );
            }
            if on {
                c.line(
                    &[
                        [width - 8., cy],
                        [width - 2., cy + 6.],
                        [width + 11., cy - 8.],
                    ],
                    3.5,
                    BG,
                );
            }
            self.zones.push(([32., y, width, h], act));
        }

        // Hovering previews a diagram without changing the saved answer.
        let preview = match self.a.hover {
            Guide(Command::Pick(i)) if i < items.len() => Some(i),
            _ => selected,
        };
        self.guide_illustration(532., |v| match g.step {
            0 => v.cooler_diagram(preview == Some(1)),
            1 => v.hardware_diagram(preview),
            _ => v.preset_diagram(preview.unwrap_or(g.preset)),
        });
    }

    pub(super) fn diagram(&self, label: &str) {
        let c = self.c;
        c.kicker([652., 198., 356., 19.], label, DIM);
        let b = [652., 224., 356., 293.];
        c.mesh(b, LINE);
        c.frame(b, FAINT);
    }

    // Built from native primitives. The pump and its two hoses distinguish the
    // water cooler from the air cooler's fin stack without needing a photo.
    fn cooler_diagram(&self, air: bool) {
        let c = self.c;
        if air {
            self.diagram("AIR COOLER  /  EXAMPLE");
            for i in 0..21 {
                c.rect([710., 271. + i as f32 * 8., 240., 5.], 0., DIM);
            }
            for x in [744., 762., 898., 916.] {
                let dx = if x < 830. { 25. } else { -25. };
                c.line(
                    &[[x, 259.], [x, 445.], [x + dx, 470.], [830., 470.]],
                    7.,
                    GOLD,
                );
            }
            c.cut([733., 255., 194., 194.], 20., EDGE);
            self.rotor(830., 352., 91., MINT);
            c.tab([775., 461., 110., 20.], FG);
        } else {
            self.diagram("WATER COOLER  /  EXAMPLE");
            c.tab([687., 247., 273., 123.], DIM);
            for i in 0..31 {
                c.rect([700. + i as f32 * 8., 254., 4., 109.], 0., EDGE);
            }
            for x in [765., 882.] {
                self.rotor(x, 309., 56., MINT);
            }
            for offset in [0., 22.] {
                let path = [
                    [936. + offset, 368. - offset],
                    [936. + offset, 419. + offset],
                    [914., 441. + offset],
                    [839., 441. + offset],
                ];
                c.line(&path, 16., BG);
                c.line(&path, 9., BLUE);
            }
            c.cut([747., 401., 96., 88.], 16., DIM);
            c.dot([795., 445.], 37., BG);
            c.dot([795., 445.], 28., BLUE);
            c.dot([795., 445.], 20., BG);
        }
    }

    fn rotor(&self, x: f32, y: f32, r: f32, ink: u32) {
        let c = self.c;
        c.dot([x, y], r, ink);
        c.dot([x, y], r - 3., BG);
        c.rotor([x, y], r * 0.88, ink);
    }

    fn hardware_diagram(&self, focus: Option<usize>) {
        self.diagram("PROCESSOR  /  GRAPHICS CARD");
        let c = self.c;
        let cpu = if matches!(focus, Some(1 | 3)) {
            FAINT
        } else {
            MINT
        };
        let gpu = if matches!(focus, Some(0 | 3)) {
            FAINT
        } else {
            MINT
        };
        for i in 0..10 {
            let t = i as f32 * 10.;
            c.rect([776., 248. + t, 108., 4.], 0., cpu);
            c.rect([783. + t, 241., 4., 108.], 0., cpu);
        }
        c.cut([781., 246., 98., 98.], 11., cpu);
        c.cut([788., 253., 84., 84.], 8., BG);
        c.head([788., 253., 84., 84.], "CPU", 24., cpu, CENTER);
        c.rect([699., 365., 6., 122.], 0., gpu);
        c.rect([685., 365., 20., 6.], 0., gpu);
        c.rect([735., 469., 103., 11.], 0., GOLD);
        c.cut([708., 370., 255., 99.], 20., gpu);
        c.cut([713., 375., 245., 89.], 17., BG);
        c.head([719., 388., 64., 62.], "GPU", 18., gpu, CENTER);
        for x in [821., 910.] {
            self.rotor(x, 419., 40., gpu);
        }
    }

    fn preset_diagram(&self, preset: usize) {
        self.diagram(
            [
                "QUIET  /  FAN SPEED",
                "BALANCED  /  FAN SPEED",
                "COOL  /  FAN SPEED",
            ][preset],
        );
        let c = self.c;
        let curve = Curve::preset(preset);
        let mut points = [[0.; 2]; 8];
        points[..6].copy_from_slice(&curve.points.map(|[temp, duty]| {
            [
                716. + (temp as f32 - 30.) * 4.5,
                457. - (duty - 40) as f32 * 3.25,
            ]
        }));
        for i in 0..=3 {
            let y = 457. - i as f32 * 65.;
            c.text(
                [655., y - 14., 52., 28.],
                &format!("{}%", 40 + i * 20),
                13.,
                DIM,
                true,
                RIGHT,
            );
            c.line(&[[716., y], [973., y]], 1., LIT);
        }
        for ([x, _], [t, _]) in points.iter().zip(curve.points) {
            c.text(
                [x - 24., 466., 48., 25.],
                &format!("{t}°"),
                13.,
                DIM,
                true,
                CENTER,
            );
        }
        points[6..].copy_from_slice(&[[973., 457.], [716., 457.]]);
        c.area(&points, 262., 457.);
        c.line(&points[..6], 3.5, MINT);
        for &p in &points[..6] {
            c.dot(p, 6., MINT);
            c.dot(p, 3., BG);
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
        let y = self.a.layout.guide_note_y();
        let width = self.a.layout.width - 126.;
        c.tab([32., y + 3., 46., 55.], color);
        c.head(
            [32., y + 3., 46., 55.],
            if color == GOLD { "!" } else { "i" },
            26.,
            BG,
            CENTER,
        );
        let size = if width < 680. && heading.chars().count() > 64 {
            14.
        } else {
            16.
        };
        c.text([94., y - 1., width, 30.], heading, size, FG, true, LEFT);
        c.text([94., y + 30., width, 29.], body, 15., DIM, false, LEFT);
    }

    fn guide_check(&mut self, y: f32, cmd: Command, checked: bool, title: &str, body: &str) {
        let c = self.c;
        let b = [32., y, self.a.layout.width - 64., 60.];
        let act = Guide(cmd);
        c.tab(
            b,
            if checked {
                MINT
            } else if self.a.hover == act {
                LIT
            } else {
                EDGE
            },
        );
        c.rect(
            [52., y + 20., 20., 20.],
            0.,
            if checked { BG } else { FAINT },
        );
        if checked {
            c.line(&[[56., y + 30.], [60., y + 34.], [68., y + 25.]], 2., MINT);
        } else {
            c.rect([54., y + 22., 16., 16.], 0., EDGE);
        }
        self.zones.push((b, act));
        c.text(
            [88., y + 4., b[2] - 80., 25.],
            title,
            15.,
            if checked { BG } else { FG },
            true,
            LEFT,
        );
        c.text(
            [88., y + 28., b[2] - 80., 25.],
            body,
            14.,
            if checked { BG } else { DIM },
            false,
            LEFT,
        );
    }

    fn review_fans(&mut self) {
        let c = self.c;
        let l = self.a.layout;
        let column = l.guide_column();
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
                c.kicker([32., 198., 570., 19.], "YOUR PRESET", DIM);
                c.tab([32., 224., column, 67.], EDGE);
                c.rotor([66., 257.], 21., if blocked { GOLD } else { MINT });
                c.head(
                    [100., 224., 470., 67.],
                    &preset.to_ascii_uppercase(),
                    22.,
                    FG,
                    LEFT,
                );
                match &g.review {
                    Review::Unavailable(e) => {
                        self.guide_illustration(482., |v| {
                            c.kicker([652., 198., 356., 19.], "CONTROL ON HOLD", GOLD);
                            let frame = [652., 224., 356., 231.];
                            c.mesh(frame, LINE);
                            c.frame(frame, FAINT);
                            c.poly(&[[830., 255.], [915., 396.], [745., 396.]], GOLD);
                            c.head([772., 292., 116., 103.], "!", 73., BG, CENTER);
                            v.button(
                                [652., 474., 356., 43.],
                                "Check again",
                                Guide(Command::Rescan),
                                EDGE,
                            );
                        });
                        let mut words = e.split_whitespace().peekable();
                        for i in 0..5 {
                            let mut line = String::new();
                            while let Some(word) = words.peek() {
                                if !line.is_empty()
                                    && line.len() + word.len() > (column / 9.5) as usize
                                {
                                    break;
                                }
                                if !line.is_empty() {
                                    line.push(' ');
                                }
                                line.push_str(words.next().unwrap());
                            }
                            if line.is_empty() {
                                break;
                            }
                            c.text(
                                [32., 312. + i as f32 * 32., column, 31.],
                                &line,
                                16.,
                                FG,
                                false,
                                LEFT,
                            );
                        }
                    }
                    _ => {
                        self.guide_illustration(420., |v| v.preset_diagram(g.preset));
                        c.text(
                            [32., 320., column, 34.],
                            "Your preset will be here when you return to setup.",
                            17.,
                            DIM,
                            false,
                            LEFT,
                        );
                        c.text(
                            [32., 362., column, 34.],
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
                self.guide_illustration(320., |v| v.hardware_diagram(None));
                c.kicker([32., 198., 590., 19.], "FAN DETECTION", DIM);
                c.tab([32., 224., column, 67.], EDGE);
                c.rotor([66., 257.], 21., MINT);
                c.text(
                    [100., 224., 470., 67.],
                    "Looking for supported fans…",
                    19.,
                    FG,
                    true,
                    LEFT,
                );
            }
            Review::Preview(link) => {
                self.guide_intro(
                    "Check your fans",
                    &format!(
                        "{preset} runs this session. Saved curves and startup settings stay intact."
                    ),
                );
                let (row, note) = l.guide_review(link.targets.len());
                let width = l.width - 64.;
                let value_width = if l.stacked {
                    width / 3.
                } else {
                    216. + (width - 976.) * 0.2
                };
                let name_width = width - 2. * value_width - 18.;
                let temperature = |y, h| [40. + name_width, y, value_width, h];
                let speed = |y, h| [48. + name_width + value_width, y, value_width + 2., h];
                c.tab([32., 199., name_width, 36.], LINE);
                if l.stacked {
                    c.head(
                        [46., 199., name_width - 20., 36.],
                        "FAN / GROUP",
                        14.,
                        FG,
                        LEFT,
                    );
                } else {
                    c.head([46., 199., 87., 36.], "GROUP", 14., FG, LEFT);
                    c.head([148., 199., 400., 36.], "FAN", 14., FG, LEFT);
                }
                for (b, label) in [
                    (temperature(199., 36.), "TEMPERATURE"),
                    (speed(199., 36.), "SPEED"),
                ] {
                    c.tab(b, LINE);
                    c.head(b, label, 14., FG, CENTER);
                }
                for (i, t) in link.targets.iter().enumerate() {
                    let mut y = 242. + row * i as f32;
                    let mut h = row - 5.;
                    let ink = if t.fan.gpu { BLUE } else { MINT };
                    // Give the full device name its own line on narrow windows.
                    // Otherwise long GPU names can hide the fan number.
                    if l.stacked {
                        c.cut([32., y, width, h], 8., PANEL);
                        h *= 0.5;
                        c.text([46., y, width - 28., h], &t.fan.name, 16., FG, true, LEFT);
                        y += h;
                    } else {
                        c.cut([32., y, name_width, h], 8., PANEL);
                        c.cut(temperature(y, h), 8., PANEL);
                        c.cut(speed(y, h), 8., PANEL);
                        c.text(
                            [148., y, name_width - 130., h],
                            &t.fan.name,
                            16.,
                            FG,
                            true,
                            LEFT,
                        );
                    }
                    let group = if t.fan.gpu {
                        "GPU"
                    } else if t.role == Some(crate::worker::calibration::Role::Case) {
                        "CASE"
                    } else {
                        "CPU"
                    };
                    c.rotor([55., y + h / 2.], 9., ink);
                    c.head([73., y, 66., h], group, 14., ink, LEFT);
                    let temp = if link.reads == 0 {
                        "—".into()
                    } else {
                        format!("{:.1}°C", t.sample.raw)
                    };
                    let rpm = if link.reads == 0 {
                        "—".into()
                    } else {
                        format!("{} RPM", t.sample.rpm)
                    };
                    c.text(temperature(y, h), &temp, 16., GOLD, true, CENTER);
                    c.text(speed(y, h), &rpm, 16., ink, true, CENTER);
                }
                c.text(
                    [32., note, width, 29.],
                    "Fans start at full speed, then follow the preset. Esc restores automatic cooling.",
                    15.,
                    DIM,
                    false,
                    LEFT,
                );
                if g.review.ready() {
                    self.guide_check(
                        note + 38.,
                        Command::Verify,
                        g.verified,
                        "I’ve checked the fans above.",
                        "They can run at 40%. None is a pump or controlled by another app.",
                    );
                } else {
                    let b = [32., note + 38., width, 60.];
                    c.tab(b, EDGE);
                    c.text(
                        [52., b[1], width - 60., 60.],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_keeps_illustrations_and_confirmations_clear_of_actions() {
        let default = Layout::default();
        assert_eq!(default.guide_art(532.), ([0., 0.], 1.));
        assert_eq!(default.guide_review(3), (48., 446.));
        for (w, h) in [
            (480, 380),
            (704, 1040),
            (480, 1200),
            (995, 996),
            (960, 960),
            (2560, 900),
        ] {
            let l = Layout::new(w, h);
            for top in [320., 420., 482., 532., 559.] {
                let ([x, y], scale) = l.guide_art(top);
                assert!(x + 1008. * scale <= l.width - 31.);
                assert!(y + 517. * scale < l.guide_note_y());
                if l.stacked {
                    assert!(y + 198. * scale >= top + l.guide_extra() - 0.01);
                } else {
                    assert!(x + 652. * scale > 32. + l.guide_column());
                }
            }
            for count in 1..=crate::worker::MAX_FANS {
                let (row, note) = l.guide_review(count);
                assert!(242. + row * (count as f32) < note);
                assert!(note + 98. < l.guide_footer());
            }
            assert!(l.guide_note_y() + 60. < l.guide_footer());
            assert!(l.guide_footer() < l.guide_buttons());
            assert!(l.guide_buttons() + 46. < l.height);
        }
    }
}
