//! Optional sensor access. Enter always continues without approving a request.
use super::*;
use crate::{
    access::{self, Origin, Probe, Request},
    guide::Command,
    logs::Unit,
};

impl View<'_> {
    pub(super) fn sensor_access(&mut self, origin: Origin) {
        let (a, c) = (self.a, self.c);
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
            } else {
                "Sensor access"
            },
            "PawnIO is an optional driver for supported CPU and motherboard sensors.",
        );

        // Keep the current state separate from actions and permission prompts.
        self.panel([152., 224., 736., 108.]);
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
            "Check Overview".into()
        } else if live.history.is_empty() {
            "Scanning…".into()
        } else {
            format!(
                "{} speeds · {} temps",
                live.count(Unit::Rpm),
                live.count(Unit::Celsius)
            )
        };
        for (i, (label, value, ok)) in [
            ("PawnIO", version.as_str(), m.probe != Probe::Missing),
            ("Windows", permission, !needs_admin),
            ("Readings", reading.as_str(), !limited && live.ready()),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 174. + i as f32 * 244.;
            if i > 0 {
                c.rect([x - 21., 247., 1., 62.], 0., LINE);
            }
            c.text([x, 242., 208., 30.], label, 15., DIM, false, LEFT);
            c.dot([x + 8., 292.], 4., if ok { MINT } else { GOLD });
            c.text([x + 19., 274., 190., 34.], value, 17., FG, true, LEFT);
        }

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
                "Your readings already work. Reopen as administrator to connect a fan.",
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
                "You can monitor your PC without changing fan speeds.",
                "Available readings depend on the hardware and how fans are connected.",
            )
        };
        c.text([150., 363., 740., 40.], title, 23., FG, true, LEFT);
        c.text([151., 418., 738., 28.], first, 17., DIM, false, LEFT);
        c.text([151., 447., 738., 28.], second, 17., DIM, false, LEFT);

        let cancelable = s.cancelable();
        if cancelable {
            self.button(
                [152., 510., 260., 46.],
                "Cancel download",
                Access(Request::Cancel),
                EDGE,
            );
        } else if let Some(cmd) = request {
            self.button(
                [152., 510., 260., 46.],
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
            426.
        } else {
            152.
        };
        self.button(
            [x, 510., 180., 46.],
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
                "This preview is unsigned. Check RFlow’s location in the Windows prompt.",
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
            c.text([150., 572., 740., 45.], message, 15., color, true, LEFT);
        }
        let hint = if busy {
            "Please wait for setup to finish."
        } else if request.is_some() {
            "Optional setup   ·   Press Enter to continue without changes."
        } else {
            "Press Enter to continue."
        };
        c.text([150., 671., 480., 46.], hint, 14., DIM, false, LEFT);
        let dest = match origin {
            Origin::Guide if limited => "Continue with limited access",
            Origin::Guide => "Continue",
            Origin::Curves => "Back to Fan curve",
            Origin::Live => "Open Overview",
        };
        self.button(
            [634., 671., 254., 46.],
            dest,
            if busy { Nothing } else { Guide(Command::Next) },
            if request.is_some() { EDGE } else { MINT },
        );
    }
}
