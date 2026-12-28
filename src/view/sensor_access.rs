use super::*;
use crate::{
    access::{self, Origin, Probe, Request},
    guide::Command,
    logs::Unit,
};

impl View<'_> {
    pub(super) fn access_sidebar(&self) {
        let c = self.c;
        for (i, (title, first, second)) in [
            (
                "Optional setup",
                "Keep using the available",
                "readings if you prefer.",
            ),
            (
                "This session",
                "RFlow asks before using",
                "administrator access.",
            ),
            ("Your fans", "Reading sensors doesn’t", "change fan speeds."),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 151. + i as f32 * 89.;
            c.text([50., y, 228., 25.], title, 16., FG, true, LEFT);
            c.text([50., y + 26., 228., 22.], first, 15., DIM, false, LEFT);
            c.text([50., y + 48., 228., 22.], second, 15., DIM, false, LEFT);
        }
    }

    pub(super) fn sensor_access(&mut self, origin: Origin) {
        let (a, c) = (self.a, self.c);
        let m = &a.machine;
        let s = &a.access;
        let live = &a.hub.live;
        let limited = m.limited();
        let busy = s.busy();
        let suggested = access::suggested(m, origin);
        let dirty = suggested == Some(Request::Elevate) && a.dirty();
        let installing = suggested == Some(Request::Install);
        let needs_admin = suggested == Some(Request::Elevate);
        self.intro(
            if origin == Origin::Guide && a.guide.first_run() {
                "Welcome to RFlow"
            } else if limited {
                "See more sensors"
            } else {
                "Sensor access"
            },
            "PawnIO is a Windows driver that lets RFlow read supported CPU and",
            "motherboard sensors. The readings available depend on your hardware.",
        );
        self.panel([344., 226., 668., 156.]);
        let version = match m.probe {
            Probe::Missing => "Not detected".to_string(),
            _ if m.driver == "Detected" => "Detected".into(),
            _ => format!("Installed  ·  {}", m.driver),
        };
        let permission = if m.admin {
            "Administrator"
        } else if needs_admin {
            "Standard user"
        } else {
            "Standard user  ·  Enough for readings"
        };
        let reading = if limited {
            "Limited access".into()
        } else if !live.error.is_empty() || live.stale() {
            "Check readings in Live".into()
        } else if live.history.is_empty() {
            "Scanning…".into()
        } else {
            format!(
                "{} speed  ·  {} temperature readings",
                live.count(Unit::Rpm),
                live.count(Unit::Celsius)
            )
        };
        for (i, (title, value, ok)) in [
            ("PawnIO driver", version.as_str(), m.probe != Probe::Missing),
            ("Windows permissions", permission, !needs_admin),
            (
                "Sensor readings",
                reading.as_str(),
                !limited && live.ready(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 233. + i as f32 * 47.;
            let color = if ok { MINT } else { GOLD };
            c.dot([370., y + 23.], 4., color);
            c.text([386., y, 219., 45.], title, 16., FG, true, LEFT);
            c.text([603., y, 383., 45.], value, 15., color, true, RIGHT);
            if i < 2 {
                c.rect([364., y + 46., 625., 1.], 0., LINE)
            }
        }
        let (title, first, second) = if s.restart {
            (
                "Windows needs a restart",
                "You can keep using limited readings for now.",
                "After restarting, open Sensor access and check again.",
            )
        } else if dirty {
            (
                "You have unsaved curves",
                "Save or revert your edits in Curves, then return to Sensor access.",
                "This keeps your work safe when RFlow reopens.",
            )
        } else if needs_admin && m.probe == Probe::Missing {
            (
                "First, allow administrator access",
                "Windows will ask to reopen RFlow for this session. You’ll come back",
                "here to choose whether to install PawnIO. Nothing installs yet.",
            )
        } else if needs_admin && !limited {
            (
                "Connecting a fan needs administrator access",
                "Your readings already work. Reopen RFlow as administrator only",
                "if you want to scan for fans you can connect in Curves.",
            )
        } else if needs_admin {
            (
                "Allow RFlow to read more sensors",
                "Approve the Windows prompt to reopen RFlow as administrator.",
                "RFlow will rescan automatically. This permission lasts until you quit.",
            )
        } else if installing {
            (
                "Install the signed PawnIO driver?",
                "RFlow will download PawnIO 2.2.0 from GitHub, verify it and install it",
                "for all users on this PC. Other apps can also use this driver.",
            )
        } else if limited {
            (
                "PawnIO was detected but can’t be opened",
                "Try Check again. If it stays unavailable, restart Windows or repair",
                "the signed PawnIO driver. RFlow won’t replace an existing driver.",
            )
        } else {
            (
                "PawnIO is available",
                "RFlow checks the sensors your PC exposes. Missing readings can",
                "depend on the motherboard, graphics driver or how fans are wired.",
            )
        };
        c.text([344., 401., 668., 34.], title, 20., FG, true, LEFT);
        c.text([344., 443., 668., 27.], first, 16., DIM, false, LEFT);
        c.text([344., 470., 668., 27.], second, 16., DIM, false, LEFT);
        if s.cancelable() {
            self.button(
                [344., 523., 259., 46.],
                "Cancel download",
                Access(Request::Cancel),
                EDGE,
            );
        } else if let Some(cmd) = suggested.filter(|_| !dirty && !s.restart) {
            self.button(
                [344., 523., 259., 46.],
                if installing {
                    "Install PawnIO"
                } else {
                    "Reopen as administrator"
                },
                if busy { Nothing } else { Access(cmd) },
                MINT,
            );
        }
        self.button(
            [
                if suggested.is_some() && !dirty && !s.restart {
                    616.
                } else {
                    344.
                },
                523.,
                180.,
                46.,
            ],
            "Check again",
            if busy {
                Nothing
            } else {
                Access(Request::Recheck)
            },
            if suggested.is_some() { EDGE } else { DEEP },
        );
        let note = s.status();
        let (message, col) = if !note.is_empty() {
            (note.as_str(), if busy || !limited { MINT } else { GOLD })
        } else if needs_admin && !dirty {
            (
                "This RFlow preview is unsigned. Check the app’s location in the prompt.",
                DIM,
            )
        } else if limited {
            (
                "Optional   ·   You can continue with the readings available now.",
                DIM,
            )
        } else {
            ("No installation is needed.", MINT)
        };
        c.text([344., 587., 668., 46.], message, 15., col, true, LEFT);
        c.rect([28., 670., 984., 1.], 0., LINE);
        let keys = if busy {
            "Please wait for setup to finish."
        } else if dirty || s.restart || suggested.is_none() {
            "Ctrl+R to check again    ·    Enter to continue"
        } else if installing {
            "Ctrl+I to install PawnIO    ·    Enter to continue without installing"
        } else {
            "Ctrl+A to request access    ·    Enter to continue without restarting"
        };
        c.text([28., 691., 723., 42.], keys, 14., DIM, false, LEFT);
        let dest = match origin {
            Origin::Guide if limited => "Continue with limited access",
            Origin::Guide => "Continue",
            Origin::Curves => "Back to Curves",
            Origin::Live => "Open Live",
        };
        self.button(
            [752., 691., 260., 42.],
            dest,
            if busy { Nothing } else { Guide(Command::Next) },
            if limited { EDGE } else { MINT },
        );
    }
}
