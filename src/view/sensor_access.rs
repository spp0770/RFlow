//! Optional sensor access. Enter always continues without approving a request.
use super::*;
use crate::{
    access::{self, Origin, Probe, Request},
    guide::Command,
    units::Unit,
};

impl View<'_> {
    pub(super) fn sensor_access(&mut self, origin: Origin) {
        let (a, c) = (self.a, self.c);
        let l = a.layout;
        let column = l.guide_column();
        let extra = l.guide_extra();
        let m = &a.machine;
        let s = &a.access;
        let live = &a.hub.live;
        let limited = m.limited();
        let busy = s.busy();
        let suggested = access::suggested(m, origin);
        let needs_admin = suggested == Some(Request::Elevate);
        let dirty = needs_admin && a.dirty();
        let installing = suggested == Some(Request::Install);
        let request = suggested.filter(|_| !dirty && !s.restart);
        self.guide_intro(
            if origin == Origin::Guide && a.guide.first_run() {
                "Welcome to RFlow"
            } else if origin == Origin::Guide {
                "Sensor access"
            } else {
                "Check your hardware"
            },
            "PawnIO is an optional driver for supported sensors and motherboard fans.",
        );

        // Keep the current state separate from actions and permission prompts.
        c.kicker([32., 198., 590., 19.], "SYSTEM STATUS", DIM);
        let version = match m.probe {
            Probe::Missing => "Not detected".into(),
            _ if m.driver == "Detected" || m.driver.is_empty() => "Detected".into(),
            _ => format!("Version {}", m.driver),
        };
        let permission = if m.admin {
            "Administrator"
        } else {
            "Standard user"
        };
        let reading = if limited {
            "Limited access".into()
        } else if !live.error.is_empty() || live.stale() {
            "Check Sensors".into()
        } else if live.values.is_empty() {
            "Scanning…".into()
        } else {
            format!(
                "{} speeds · {} temps",
                live.count(Unit::Rpm),
                live.count(Unit::Celsius)
            )
        };
        for (i, (label, value, ok)) in [
            ("PAWNIO", version.as_str(), m.probe != Probe::Missing),
            ("WINDOWS", permission, !needs_admin),
            ("READINGS", reading.as_str(), !limited && live.ready()),
        ]
        .into_iter()
        .enumerate()
        {
            let h = 38. + extra * 0.2;
            let y = 224. + i as f32 * (h + 8.);
            let color = if ok { MINT } else { GOLD };
            c.cut([32., y, 222., h], 10., EDGE);
            c.tab([262., y, column - 230., h], PANEL);
            c.head([48., y, 190., h], label, 16., FG, LEFT);
            c.rect([281., y + h * 0.5 - 4., 8., 8.], 0., color);
            c.text([299., y, column - 282., h], value, 16., color, true, LEFT);
        }
        self.guide_illustration(559., |v| v.sensor_diagram());

        let (title, first, second) = if s.restart {
            (
                "Windows needs a restart",
                "Continue with the available readings for now.",
                "After restarting Windows, open Sensor access and check again.",
            )
        } else if dirty {
            (
                "Save your edits first",
                "Save or revert your changes in Fan curve, then come back here.",
                "This keeps your work safe when RFlow reopens.",
            )
        } else if needs_admin && m.probe == Probe::Missing {
            (
                "See more sensors",
                "First, let Windows reopen RFlow as administrator for this session.",
                "You’ll choose whether to install PawnIO in a separate step.",
            )
        } else if needs_admin && !limited {
            (
                "Fan control needs administrator access",
                "Your readings work. Reopen as administrator to connect motherboard fans.",
                "The permission lasts until you quit RFlow.",
            )
        } else if needs_admin {
            (
                "See more sensors",
                "Allow Windows to reopen RFlow as administrator for this session.",
                "RFlow will scan for sensors again.",
            )
        } else if installing {
            (
                "Install the signed PawnIO driver?",
                "RFlow will download PawnIO 2.2.0 from GitHub and verify its signature.",
                "This installs the driver for all users. Other apps can also use it.",
            )
        } else if limited {
            (
                "PawnIO is installed but unavailable",
                "Check again, or restart Windows and repair PawnIO if needed.",
                "RFlow won’t replace an existing driver.",
            )
        } else {
            (
                "Sensor access is ready",
                "You can design a curve without changing any fan speeds.",
                "RFlow only controls a fan after you connect it and confirm.",
            )
        };
        let y = 371. + 0.8 * extra;
        c.head(
            [30., y, column + 2., 40.],
            &title.to_uppercase(),
            20.,
            FG,
            LEFT,
        );
        c.text([32., y + 46., column, 28.], first, 16., DIM, false, LEFT);
        c.text([32., y + 75., column, 28.], second, 16., DIM, false, LEFT);

        let cancelable = s.cancelable();
        let button_y = 501. + extra;
        if cancelable {
            self.button(
                [32., button_y, 272., 46.],
                "Cancel download",
                Access(Request::Cancel),
                EDGE,
            );
        } else if let Some(cmd) = request {
            self.button(
                [32., button_y, 272., 46.],
                if installing {
                    "Install PawnIO"
                } else {
                    "Reopen as administrator"
                },
                if busy { Nothing } else { Access(cmd) },
                MINT,
            );
        }
        let x = if request.is_some() || cancelable {
            316.
        } else {
            32.
        };
        self.button(
            [x, button_y, 272., 46.],
            "Check again",
            if busy {
                Nothing
            } else {
                Access(Request::Recheck)
            },
            EDGE,
        );
        let note = s.status();
        let (message, color) = if !note.is_empty() {
            (note.as_str(), if busy || !limited { MINT } else { GOLD })
        } else if request == Some(Request::Elevate) {
            (
                "Windows may show an unknown publisher. Check RFlow’s location first.",
                GOLD,
            )
        } else if limited {
            (
                "You can continue with the available readings and return here later.",
                DIM,
            )
        } else {
            ("", DIM)
        };
        if !message.is_empty() {
            c.text(
                [32., l.guide_note_y() + 16., l.width - 64., 45.],
                message,
                15.,
                color,
                true,
                LEFT,
            );
        }
        let hint = if busy {
            "Please wait for setup to finish."
        } else if request.is_some() {
            "Optional setup   ·   Press Enter to continue without changes."
        } else {
            "Press Enter to continue."
        };
        c.text(l.guide_hint(32., 630.), hint, 14., DIM, false, LEFT);
        let dest = match origin {
            Origin::Guide if limited => "Continue with limited access",
            Origin::Guide => "Continue",
            Origin::Curves => "Back to Fan curve",
            Origin::Live => "Open Sensors",
        };
        self.button(
            [l.width - 341., l.guide_buttons(), 309., 46.],
            dest,
            if busy { Nothing } else { Guide(Command::Next) },
            if request.is_some() { EDGE } else { MINT },
        );
    }

    fn sensor_diagram(&self) {
        let c = self.c;
        self.diagram("FAN SPEED  /  TEMPERATURE");
        c.cut([684., 277., 188., 188.], 24., DIM);
        c.cut([690., 283., 176., 176.], 21., EDGE);
        for p in [[702., 295.], [702., 447.], [854., 447.]] {
            c.dot(p, 5., DIM);
        }
        c.dot([778., 371.], 83., MINT);
        c.rotor([778., 371.], 76., MINT);
        for (r, color) in [(23., FG), (17., BG)] {
            c.dot([930., 298.], r, color);
            c.rect([930. - r, 298., 2. * r, 128.], 0., color);
            c.dot([930., 431.], r + 12., color);
        }
        c.rect([923., 345., 14., 86.], 0., GOLD);
        c.dot([930., 345.], 7., GOLD);
        c.dot([930., 431.], 19., GOLD);
        for i in 0..7 {
            let w = if i % 2 == 0 { 20. } else { 11. };
            c.rect([963., 297. + i as f32 * 15., w, 4.], 0., FG);
        }
    }
}
