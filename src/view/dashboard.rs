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
        let stale = l.stale();
        let access = l.gpu_only && !crate::link::legacy();
        let width = if access { 690. } else { 860. };
        let title = if a.machine.cpu.is_empty() {
            "This computer"
        } else {
            a.machine.cpu.as_str()
        };
        c.head([30., 132., width, 28.], title, 18., FG, LEFT);
        let info = if access {
            "Limited readings. Allow sensor access to check for more."
        } else if l.gpu_only {
            "Limited readings. Open the native app for sensor access."
        } else if stale {
            "Waiting for new readings. Try rescanning."
        } else if !l.status.is_empty() {
            &l.status
        } else if a.machine.board.is_empty() {
            "Live readings from your hardware."
        } else {
            &a.machine.board
        };
        c.text(
            [30., 159., width, 24.],
            info,
            14.,
            if l.gpu_only || stale { GOLD } else { DIM },
            false,
            LEFT,
        );
        #[cfg(windows)]
        if access {
            self.button(
                [741., 139., 152., 37.],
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
            [905., 139., 103., 37.],
            "Rescan",
            if !a.guide_available() {
                Nothing
            } else {
                Go(Nav::Rescan)
            },
            EDGE,
        );
        if h.sensors.groups.iter().all(Vec::is_empty) {
            let loading = !l.status.is_empty() && l.error.is_empty();
            let ink = if loading { MINT } else { FAINT };
            let target = [357., 278., 326., 175.];
            c.mesh(target, LINE);
            c.frame(target, DIM);
            c.logo(520., 365., 59., ink);
            c.head(
                [65., 477., 910., 42.],
                if loading {
                    "LOOKING FOR SENSORS…"
                } else {
                    "NO READINGS AVAILABLE YET"
                },
                24.,
                FG,
                CENTER,
            );
            let hint = if access {
                "Open Sensor access above to check your driver and permissions."
            } else if loading {
                "Fans and temperatures will appear here."
            } else {
                "Check your sensor drivers and permissions, then choose Rescan."
            };
            c.text([60., 519., 920., 32.], hint, 16., DIM, false, CENTER);
            self.notice();
            return;
        }

        for (k, (unit, title)) in GROUPS.into_iter().enumerate() {
            let fans = unit == Unit::Rpm;
            let x = 32. + 500. * k as f32;
            let col = if fans { MINT } else { GOLD };
            let tint = if fans { DEEP } else { 0x20ffbe80 };
            let channels = &h.sensors.groups[k];
            let mut heading = format!("{title}  /  {:02}", channels.len());
            heading.make_ascii_uppercase();
            c.kicker([x, 196., 325., 32.], &heading, col);
            let pages = channels.len().div_ceil(LIVE_ROWS);
            let page = h.pages[k].min(pages.saturating_sub(1));
            self.pager(
                x + 340.,
                196.,
                page,
                pages,
                Nav::LivePage(k, page.saturating_sub(1)),
                Nav::LivePage(k, page + 1),
            );
            c.rect([x, 233., 476., 1.], 0., LIT);
            if channels.is_empty() {
                let text = if fans {
                    "No fan speeds available"
                } else {
                    "No temperatures available"
                };
                c.frame([x, 243., 476., 414.], LINE);
                c.text([x, 428., 476., 44.], text, 16., DIM, false, CENTER);
            }
            for (j, &i) in channels
                .iter()
                .skip(page * LIVE_ROWS)
                .take(LIVE_ROWS)
                .enumerate()
            {
                let y = 243. + j as f32 * 42.;
                let value = l
                    .values
                    .get(i)
                    .copied()
                    .flatten()
                    .filter(|_| !stale)
                    .map_or(f32::NAN, |n| n as f32);
                let idle = !value.is_finite() || (fans && value == 0.);
                let ink = if idle { FAINT } else { col };
                c.cut([x, y, 336., 36.], 9., if idle { PANEL } else { EDGE });
                c.tab([x + 342., y, 134., 36.], if idle { PANEL } else { tint });
                if fans {
                    c.logo(x + 20., y + 18., 8., ink);
                } else {
                    c.rect([x + 18., y + 10., 4., 12.], 2., ink);
                    c.dot([x + 20., y + 22.], 4., ink);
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
                        [x + 209., y, 114., 36.],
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
                    [x + 36., y, if pump || checking { 171. } else { 286. }, 36.],
                    &h.sensors.labels[i],
                    15.,
                    if idle { DIM } else { FG },
                    true,
                    LEFT,
                );
                c.head(
                    [x + 345., y, 119., 36.],
                    &unit.format(value),
                    16.,
                    ink,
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
        self.c.rect([32., 683., 976., 2.], 0., DIM);
        self.c.rect([32., 708., 8., 8.], 0., col);
        self.c
            .text([48., 694., 960., 36.], note, 14., col, false, LEFT);
    }
}
