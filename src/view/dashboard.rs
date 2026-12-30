//! Read-only hardware list. Only the fan editor can connect to a controller.
use super::*;
use crate::{
    hub::{SensorGrid, sensors::GROUPS},
    units::Unit,
};

impl View<'_> {
    pub(super) fn sensors(&mut self) {
        let (a, c) = (self.a, self.c);
        let h = &a.hub;
        let grid = &h.grid;
        let right = a.layout.width - 32.;
        let l = &h.live;
        let stale = l.stale();
        let access = l.gpu_only && !crate::link::legacy();
        let width = right - if access { 318. } else { 148. };
        let title = if a.machine.cpu.is_empty() {
            "This computer"
        } else {
            a.machine.cpu.as_str()
        };
        c.head([30., 132., width, 28.], title, 18., FG, LEFT);
        let info = if access && width < 440. {
            "Limited readings. Check sensor access."
        } else if access {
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
                [right - 267., 139., 152., 37.],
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
            [right - 103., 139., 103., 37.],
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
            let center = a.layout.width / 2.;
            let top = (grid.footer + grid.origin(0)[1] - 273.) / 2.;
            let target = [center - 163., top, 326., 175.];
            c.mesh(target, LINE);
            c.frame(target, DIM);
            c.emblem([center, top + 87.5], 130.);
            c.head(
                [32., top + 199., right - 32., 42.],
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
            c.text(
                [32., top + 241., right - 32., 32.],
                hint,
                16.,
                DIM,
                false,
                CENTER,
            );
            self.notice();
            return;
        }

        for (k, (unit, title)) in GROUPS.into_iter().enumerate() {
            let fans = unit == Unit::Rpm;
            let [x, top] = grid.origin(k);
            let w = grid.width;
            let first = top + SensorGrid::HEADER;
            let col = if fans { MINT } else { GOLD };
            let tint = if fans { DEEP } else { 0x20ffbe80 };
            let channels = &h.sensors.groups[k];
            let mut heading = format!("{title}  /  {:02}", channels.len());
            heading.make_ascii_uppercase();
            c.kicker([x, top, w - 151., 32.], &heading, col);
            let pages = channels.len().div_ceil(grid.rows);
            let page = h.pages[k];
            self.pager(
                x + w - 136.,
                top,
                page,
                pages,
                Nav::LivePage(k, page.saturating_sub(1)),
                Nav::LivePage(k, page + 1),
            );
            c.rect([x, top + 37., w, 1.], 0., LIT);
            if channels.is_empty() {
                let text = if fans {
                    "No fan speeds available"
                } else {
                    "No temperatures available"
                };
                let area = [x, first, w, grid.rows as f32 * SensorGrid::ROW - 6.];
                c.frame(area, LINE);
                c.text(area, text, 16., DIM, false, CENTER);
            }
            for (j, &i) in channels
                .iter()
                .skip(page * grid.rows)
                .take(grid.rows)
                .enumerate()
            {
                let y = first + j as f32 * SensorGrid::ROW;
                let value = l
                    .values
                    .get(i)
                    .copied()
                    .flatten()
                    .filter(|_| !stale)
                    .map_or(f32::NAN, |n| n as f32);
                let idle = !value.is_finite() || (fans && value == 0.);
                let ink = if idle { FAINT } else { col };
                let name_width = w - 140.;
                c.cut([x, y, name_width, 36.], 9., if idle { PANEL } else { EDGE });
                let reading = [x + w - 134., y, 134., 36.];
                c.tab(reading, if idle { PANEL } else { tint });
                if fans {
                    c.rotor([x + 20., y + 18.], 9., ink);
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
                        [x + name_width - 127., y, 114., 36.],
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
                    [
                        x + 36.,
                        y,
                        name_width - if pump || checking { 165. } else { 50. },
                        36.,
                    ],
                    &h.sensors.labels[i],
                    15.,
                    if idle { DIM } else { FG },
                    true,
                    LEFT,
                );
                c.head(reading, &unit.format(value), 16., ink, CENTER);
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
        let top = a.hub.grid.footer;
        let width = a.layout.width - 64.;
        self.c.rect([32., top, width, 2.], 0., DIM);
        self.c.rect([32., top + 25., 8., 8.], 0., col);
        self.c.text(
            [48., top + 11., width - 16., 36.],
            note,
            14.,
            col,
            false,
            LEFT,
        );
    }
}
