//! Overview is a read-only view of the existing stream. Never infer a control target here.
use super::*;
use crate::{hub::LIVE_ROWS, logs::label};

use crate::hub::sensors::GROUPS;

impl View<'_> {
    pub(super) fn overview(&mut self) {
        let (a, c) = (self.a, self.c);
        let h = &a.hub;
        let l = &h.live;
        if let Some(i) = h.detail
            && let Some(unit) = l.names.get(i).and_then(|n| Unit::parse(n))
        {
            self.detail(i, unit);
            self.notice();
            return;
        }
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
            "Select a reading to see its history."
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
            if l.busy() || a.link.is_some() {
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
        let picks = h.sensors.featured;
        let cols = total.min(3) as f32;
        let width = (976. - (cols - 1.) * 16.) / cols;
        for (j, i) in picks.into_iter().flatten().enumerate() {
            self.highlight(i, 32. + j as f32 * (width + 16.), width);
        }

        self.panel([32., 321., 976., 363.]);
        let group = h
            .group
            .unwrap_or_else(|| GROUPS[counts.iter().position(|&n| n > 0).unwrap_or(0)].0);
        let mut channels: &[usize] = &[];
        for (k, (u, name)) in GROUPS.into_iter().enumerate() {
            let (x, w) = [(49., 107.), (162., 181.), (348., 122.)][k];
            self.choice(
                [x, 336., w, 36.],
                &format!("{name}  {}", counts[k]),
                Go(Nav::Group(u)),
                u == group,
            );
            if u == group {
                channels = &h.sensors.groups[k];
            }
        }
        let pages = channels.len().div_ceil(LIVE_ROWS);
        let page = h.live_page.min(pages.saturating_sub(1));
        self.pager(
            852.,
            338.,
            page,
            pages,
            Nav::LivePage(page.saturating_sub(1)),
            Nav::LivePage(page + 1),
        );
        c.rect([53., 386., 933., 1.], 0., LINE);
        if channels.is_empty() {
            let msg = match group {
                Unit::Rpm => "No fan speed sensors reported",
                Unit::Celsius => "No temperature sensors reported",
                Unit::Percent => "No activity sensors reported",
            };
            c.text([62., 504., 916., 45.], msg, 18., DIM, true, CENTER);
        }
        for (j, &i) in channels
            .iter()
            .skip(page * LIVE_ROWS)
            .take(LIVE_ROWS)
            .enumerate()
        {
            let name = &l.names[i];
            let y = 393. + j as f32 * 40.;
            let b = [43., y, 954., 39.];
            let act = Go(Nav::Detail(i));
            let hover = a.hover == act;
            if hover {
                c.rect(b, 8., EDGE);
            }
            self.zones.push((b, act));
            let value = self.current(i);
            let col = if value == 0. || !value.is_finite() {
                FAINT
            } else {
                tone(group)
            };
            let text = label(name);
            if group == Unit::Rpm {
                c.logo(70., y + 19., 10., col);
            } else {
                c.dot([70., y + 19.], 4., col);
            }
            c.text(
                [91., y, 445., 39.],
                &text,
                15.,
                if col == FAINT { DIM } else { FG },
                false,
                LEFT,
            );
            if group == Unit::Rpm
                && !l.stale()
                && l.likely_pump.as_deref().is_some_and(|p| {
                    name.strip_suffix("_RPM")
                        .or_else(|| name.strip_suffix(" RPM"))
                        == Some(p)
                })
            {
                c.text([536., y, 110., 39.], "Likely pump", 13., GOLD, true, RIGHT)
            }
            if value.is_finite() {
                self.spark(i, group, [680., y + 10., 115., 19.], col);
            }
            c.text(
                [815., y, 130., 39.],
                &group.format(value),
                16.,
                if col == FAINT { FAINT } else { FG },
                true,
                RIGHT,
            );
            c.line(
                &[[969., y + 15.], [974., y + 20.], [969., y + 25.]],
                1.6,
                if hover { MINT } else { FAINT },
            );
        }
        self.notice();
    }
    fn notice(&mut self) {
        let a = self.a;
        let l = &a.hub.live;
        let version = [750., 696., 78., 36.];
        self.c.text(
            version,
            concat!("v", env!("CARGO_PKG_VERSION")),
            14.,
            if a.hover == Updates { MINT } else { FAINT },
            false,
            CENTER,
        );
        self.zones.push((version, Updates));
        let (label, action, color) = if a.updates.installing() {
            ("Updating…", Updates, DEEP)
        } else if a.updates.installed() {
            ("Update installed", Updates, DEEP)
        } else if a.updates.busy() {
            ("Checking…", Updates, EDGE)
        } else if a.updates.failed() {
            ("Review update", Updates, EDGE)
        } else if a.updates.available() {
            ("Update available", Updates, DEEP)
        } else {
            ("Check for updates", CheckUpdates, EDGE)
        };
        self.button([834., 696., 174., 36.], label, action, color);
        let area = [32., 696., 710., 36.];
        let (note, col) = if !l.error.is_empty() {
            (l.error.as_str(), ALERT)
        } else if l.stale() {
            ("Readings are out of date.", GOLD)
        } else if a.guide.save_failed {
            (
                "Couldn’t save setup answers. They’ll last for this session.",
                GOLD,
            )
        } else if l.busy() {
            return self.c.text(
                area,
                &format!("Recording   ·   {} burst marks", l.marks),
                14.,
                DIM,
                false,
                LEFT,
            );
        } else if !l.hint.is_empty()
            && !l.gpu_only
            && a.hub.group.unwrap_or(Unit::Rpm) == Unit::Rpm
            && l.count(Unit::Rpm) > 0
        {
            (l.hint.as_str(), DIM)
        } else if a.hub.detail.is_none() && !l.names.is_empty() {
            ("Select a reading to see the last minute.", FAINT)
        } else {
            return;
        };
        self.c.text(area, note, 14., col, false, LEFT);
    }
    fn highlight(&mut self, i: usize, x: f32, w: f32) {
        let (a, c) = (self.a, self.c);
        let name = &a.hub.live.names[i];
        let Some(unit) = Unit::parse(name) else {
            return;
        };
        let act = Go(Nav::Detail(i));
        let b = [x, 162., w, 143.];
        let key = name.to_ascii_lowercase();
        let gpu = unit == Unit::Celsius
            && ["gpu", "radeon", "nvidia", "nouveau"]
                .iter()
                .any(|pattern| key.contains(pattern));
        let col = if gpu { BLUE } else { tone(unit) };
        let v = self.current(i);
        let on = a.hover == act;
        let bg = match unit {
            Unit::Rpm => 0xff182d29,
            Unit::Celsius if !gpu => 0xff2b2223,
            _ => 0xff23213a,
        };
        c.rect(b, 16., if on { LIT } else { bg });
        self.zones.push((b, act));
        let label = label(name);
        c.text([x + 20., 174., w - 64., 28.], &label, 15., DIM, true, LEFT);
        if unit == Unit::Celsius
            && (gpu
                || ["cpu", "package", "tctl", "tdie", "coretemp"]
                    .iter()
                    .any(|k| key.contains(k)))
        {
            // Small schematic outlines keep the CPU and GPU distinguishable without color.
            let (cx, cy) = (x + w - 34., 189.);
            if gpu {
                c.rect([cx - 15., cy - 8., 29., 16.], 3., col);
                c.rect([cx - 13., cy - 6., 25., 12.], 2., if on { LIT } else { bg });
                for dx in [-6., 5.] {
                    c.logo(cx + dx, cy, 4.6, col);
                }
                c.line(&[[cx - 11., cy + 11.], [cx + 1., cy + 11.]], 2., col);
            } else {
                for j in [-5., 0., 5.] {
                    c.line(&[[cx + j, cy - 12.], [cx + j, cy + 12.]], 1.6, col);
                    c.line(&[[cx - 12., cy + j], [cx + 12., cy + j]], 1.6, col);
                }
                c.rect([cx - 9., cy - 9., 18., 18.], 3., col);
                c.rect([cx - 7., cy - 7., 14., 14.], 2., if on { LIT } else { bg });
                c.rect([cx - 4., cy - 4., 8., 8.], 1., col);
            }
        }
        let display = unit.format(v);
        c.text(
            [x + 18., 201., w - 38., 49.],
            &display,
            32.,
            if v.is_finite() { col } else { FAINT },
            true,
            LEFT,
        );
        if unit == Unit::Rpm {
            let center = [x + w - 61., 244.];
            let ink = if !v.is_finite() || v == 0. {
                FAINT
            } else {
                MINT
            };
            for j in 0..3 {
                c.arc(center, 39., j as f32 * 120. - 48., 96., 2., 0x6697efbc);
            }
            c.logo(center[0], center[1], 29., ink);
            self.spark(i, unit, [x + 24., 258., w - 140., 27.], ink);
        } else {
            self.spark(i, unit, [x + 24., 256., w - 48., 30.], col);
        }
    }
    fn current(&self, i: usize) -> f32 {
        let l = &self.a.hub.live;
        if l.stale() {
            return f32::NAN;
        }
        l.history
            .back()
            .and_then(|row| row.get(i))
            .copied()
            .flatten()
            .map_or(f32::NAN, |v| v as f32)
    }
    fn spark(&self, i: usize, unit: Unit, [x, y, w, h]: Box2, col: u32) {
        let l = &self.a.hub.live;
        let values = || {
            l.history
                .iter()
                .map(|r| r.get(i).copied().flatten().map_or(f32::NAN, |v| v as f32))
        };
        let (lo, hi) = bounds(
            values().fold(f32::NAN, f32::min),
            values().fold(f32::NAN, f32::max),
            unit,
        );
        if !lo.is_finite() || !hi.is_finite() {
            return;
        }
        let mut pts = [[0.; 2]; 122];
        let mut n = 0;
        let detail = h > 50.;
        let end = l.history.len();
        for (j, v) in values().enumerate() {
            if v.is_finite() && n < 120 {
                let u = 1. - (end - 1 - j) as f32 / 119.;
                pts[n] = [x + w * u, y + h * (hi - v) / (hi - lo)];
                n += 1;
            }
            if (!v.is_finite() || j + 1 == end) && n > 0 {
                let last = pts[n - 1];
                if h > 20. && n > 1 {
                    pts[n] = [last[0], y + h];
                    pts[n + 1] = [pts[0][0], y + h];
                    self.c.area_tint(&pts[..n + 2], y, y + h, col);
                }
                self.c.line(&pts[..n], if detail { 2.6 } else { 1.6 }, col);
                if n == 1 || j + 1 == end && v.is_finite() {
                    self.c.dot(last, if detail { 4. } else { 2.2 }, col);
                }
                n = 0;
            }
        }
    }
    fn detail(&mut self, i: usize, unit: Unit) {
        let l = &self.a.hub.live;
        let c = self.c;
        self.button([28., 88., 126., 37.], "‹   Overview", Go(Nav::Back), EDGE);
        c.text(
            [174., 82., 835., 50.],
            &label(&l.names[i]),
            24.,
            FG,
            true,
            LEFT,
        );
        self.panel([28., 147., 984., 502.]);
        let mut n = 0;
        let mut sum = 0.;
        let (mut min, mut max) = (f32::NAN, f32::NAN);
        for row in &l.history {
            if let Some(v) = row.get(i).copied().flatten() {
                let v = v as f32;
                min = min.min(v);
                max = max.max(v);
                n += 1;
                sum += v;
            }
        }
        for (j, (word, v)) in [
            ("Now", self.current(i)),
            ("Minimum", min),
            ("Average", sum / n as f32),
            ("Maximum", max),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 55. + j as f32 * 237.;
            c.text([x, 165., 210., 30.], word, 14., DIM, false, LEFT);
            c.text(
                [x, 193., 218., 43.],
                &unit.format(v),
                25.,
                if j == 0 { tone(unit) } else { FG },
                true,
                LEFT,
            );
        }
        if n > 0 {
            let (lo, hi) = bounds(min, max, unit);
            for j in 0..=4 {
                let t = j as f32 / 4.;
                c.text(
                    [40., 253. + 320. * t, 110., 30.],
                    &unit.format(hi - (hi - lo) * t),
                    13.,
                    DIM,
                    false,
                    RIGHT,
                );
                c.rect([164., 268. + 320. * t, 818., 1.], 0., LINE);
            }
            self.spark(i, unit, [164., 268., 818., 320.], tone(unit));
        } else {
            c.text(
                [55., 398., 920., 40.],
                "No recent readings",
                18.,
                DIM,
                false,
                CENTER,
            )
        }
        c.text(
            [164., 600., 720., 36.],
            "60 seconds ago",
            14.,
            DIM,
            false,
            LEFT,
        );
        c.text([892., 600., 94., 36.], "Now", 14., DIM, true, RIGHT);
    }
}
