//! Read-only hardware list. Only the fan editor can connect to a controller.
use super::*;
use crate::{
    hub::{LIVE_ROWS, sensors::GROUPS},
    units::Unit,
};

impl View<'_> {
    pub(super) fn sensors(&mut self) {
        let (a, c) = (self.a, self.c);
        let h = &a.hub;
        let l = &h.live;
        let counts = h.sensors.groups.each_ref().map(Vec::len);
        let total = counts.iter().sum::<usize>();
        let access = l.gpu_only && !crate::link::legacy();
        let width = if access { 561. } else { 722. };
        let title = if a.machine.cpu.is_empty() {
            "This computer"
        } else {
            a.machine.cpu.as_str()
        };
        c.text([32., 89., width, 34.], title, 20., FG, true, LEFT);
        let info = if access {
            "Limited readings. Allow sensor access to check for more."
        } else if l.gpu_only {
            "Limited readings. Open the native app for sensor access."
        } else if l.stale() {
            "Waiting for new readings. Try rescanning."
        } else if !l.status.is_empty() {
            &l.status
        } else if a.machine.board.is_empty() {
            "Live readings from your hardware."
        } else {
            &a.machine.board
        };
        c.text(
            [32., 121., width, 24.],
            info,
            14.,
            if l.gpu_only || l.stale() { GOLD } else { DIM },
            false,
            LEFT,
        );
        #[cfg(windows)]
        if access {
            self.button(
                [605., 99., 152., 37.],
                "Sensor access",
                if a.guide_available() {
                    Access(crate::access::Request::Show)
                } else {
                    Nothing
                },
                DEEP,
            );
        }
        self.button(
            [769., 99., 125., 37.],
            "Setup guide",
            if a.guide_available() {
                Guide(crate::guide::Command::Open)
            } else {
                Nothing
            },
            EDGE,
        );
        self.button(
            [905., 99., 103., 37.],
            "Rescan",
            if !a.guide_available() {
                Nothing
            } else {
                Go(Nav::Rescan)
            },
            EDGE,
        );
        if total == 0 {
            self.panel([32., 165., 976., 510.]);
            c.dot([520., 315.], 65., DEEP);
            c.logo(520., 315., 43., MINT);
            let loading = !l.status.is_empty() && l.error.is_empty();
            c.text(
                [65., 403., 910., 45.],
                if loading {
                    "Looking for sensors…"
                } else {
                    "No readings available yet"
                },
                26.,
                FG,
                true,
                CENTER,
            );
            let hint = if access {
                "Open Sensor access above to check your driver and permissions."
            } else if loading {
                "Fans and temperatures will appear here."
            } else {
                "Check your sensor drivers and permissions, then choose Rescan."
            };
            c.text([60., 453., 920., 34.], hint, 16., DIM, false, CENTER);
            self.notice();
            return;
        }

        let stale = l.stale();
        for (k, (unit, title)) in GROUPS.into_iter().enumerate() {
            let fans = unit == Unit::Rpm;
            let x = 32. + 496. * k as f32;
            let col = if fans { MINT } else { GOLD };
            self.panel([x, 165., 480., 513.]);
            c.text([x + 24., 178., 254., 39.], title, 19., FG, true, LEFT);
            let channels = &h.sensors.groups[k];
            let pages = channels.len().div_ceil(LIVE_ROWS);
            let page = h.pages[k].min(pages.saturating_sub(1));
            self.pager(
                x + 324.,
                182.,
                page,
                pages,
                Nav::LivePage(k, page.saturating_sub(1)),
                Nav::LivePage(k, page + 1),
            );
            c.rect([x + 22., 228., 436., 1.], 0., LINE);
            if channels.is_empty() {
                let text = if fans {
                    "No fan speeds available"
                } else {
                    "No temperatures available"
                };
                c.text([x + 12., 407., 456., 42.], text, 16., DIM, false, CENTER);
            }
            for (j, &i) in channels
                .iter()
                .skip(page * LIVE_ROWS)
                .take(LIVE_ROWS)
                .enumerate()
            {
                let y = 235. + j as f32 * 43.;
                let value = l
                    .values
                    .get(i)
                    .copied()
                    .flatten()
                    .filter(|_| !stale)
                    .map_or(f32::NAN, |n| n as f32);
                let ink = if !value.is_finite() || (fans && value == 0.) {
                    FAINT
                } else {
                    col
                };
                if fans {
                    c.logo(x + 33., y + 18., 9., ink);
                } else {
                    c.dot([x + 33., y + 18.], 4., ink);
                }
                let pump = fans
                    && !stale
                    && (l.risks.contains(&l.names[i])
                        || l.likely_pump.as_deref().is_some_and(|p| {
                            let name = &l.names[i];
                            name.strip_suffix("_RPM")
                                .or_else(|| name.strip_suffix(" RPM"))
                                == Some(p)
                        }));
                let checking = fans && !stale && l.risks.waiting(&l.names[i]);
                if pump || checking {
                    c.text(
                        [x + 218., y, 108., 36.],
                        if pump {
                            "Possible pump"
                        } else {
                            "Checking RPM"
                        },
                        13.,
                        GOLD,
                        true,
                        RIGHT,
                    );
                }
                c.text(
                    [x + 55., y, if pump || checking { 160. } else { 270. }, 36.],
                    &h.sensors.labels[i],
                    15.,
                    FG,
                    false,
                    LEFT,
                );
                c.text(
                    [x + 330., y, 126., 36.],
                    &unit.format(value),
                    16.,
                    ink,
                    true,
                    RIGHT,
                );
            }
        }
        self.notice();
    }
    fn notice(&self) {
        let a = self.a;
        let l = &a.hub.live;
        let (note, col) = if !l.error.is_empty() {
            (l.error.as_str(), ALERT)
        } else if l.stale() {
            ("Readings are out of date.", GOLD)
        } else if a.guide.save_failed {
            (
                "Couldn’t save setup answers. They’ll last for this session.",
                GOLD,
            )
        } else if let Some(usb) = l.risks.usb.as_deref() {
            (usb, GOLD)
        } else if !l.hint.is_empty() && !l.gpu_only && !a.hub.sensors.groups[0].is_empty() {
            (l.hint.as_str(), DIM)
        } else {
            (
                "Choose a fan on the Fan curve tab to change its speed.",
                FAINT,
            )
        };
        self.c
            .text([32., 694., 976., 36.], note, 14., col, false, LEFT);
    }
}
