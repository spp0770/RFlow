use super::*;
use crate::{
    hub::{DURATION_NAMES, FILE_ROWS, LIVE_ROWS, Nav, PICK_ROWS},
    live::clock,
    logs::{Unit, label},
};

fn tone(unit: Unit) -> u32 {
    match unit {
        Unit::Rpm => MINT,
        Unit::Percent => BLUE,
        Unit::Celsius => GOLD,
    }
}
fn bounds(lo: f32, hi: f32, unit: Unit) -> (f32, f32) {
    let pad = ((hi - lo) * 0.1).max(match unit {
        Unit::Rpm => 100.,
        Unit::Percent => 5.,
        Unit::Celsius => 2.,
    });
    (
        if lo >= 0. {
            (lo - pad).max(0.)
        } else {
            lo - pad
        },
        hi + pad,
    )
}

impl View<'_> {
    pub(super) fn header(&mut self) {
        let (c, a) = (self.c, self.a);
        c.clear(BG);
        c.logo(46., 34., 18., MINT);
        c.text([72., 11., 92., 44.], "RFlow", 25., FG, true, LEFT);
        c.text(
            [153., 19., 62., 32.],
            concat!("v", env!("CARGO_PKG_VERSION")),
            13.,
            FAINT,
            false,
            LEFT,
        );
        c.rect([0., 65., WIDTH, 1.], 0., EDGE);
        for (i, (tab, text)) in [
            (Tab::Live, "Live"),
            (Tab::Curves, "Curves"),
            (Tab::Sessions, "Sessions"),
            (Tab::Compare, "Compare"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 198. + 105. * i as f32;
            let act = Go(Nav::Tab(tab));
            let on = a.hub.tab == tab;
            let b = [x, 8., 103., 50.];
            if a.hover == act {
                c.rect(b, 8., PANEL)
            }
            if on {
                c.rect([x + 13., 63., 77., 3.], 1., MINT)
            }
            c.text(b, text, 16., if on { MINT } else { FG }, true, CENTER);
            self.zones.push((b, act));
        }
        let live = &a.hub.live;
        if a.active() {
            self.button([622., 15., 135., 36.], "Restore & stop", Disconnect, ALERT);
        } else {
            let (col, state) = if live.stale() {
                (GOLD, "Stale data")
            } else if live.ready() {
                (MINT, "Read only")
            } else {
                (FAINT, "No feed")
            };
            c.dot([655., 34.], 4., col);
            c.text([665., 15., 90., 36.], state, 14., col, true, LEFT);
        }
        if live.busy() {
            self.button(
                [766., 15., 112., 36.],
                "Mark burst",
                if live.pending { Nothing } else { MarkBurst },
                DEEP,
            );
            self.button(
                [886., 15., 126., 36.],
                &format!("Stop  {}", clock(live.seconds)),
                if live.pending { Nothing } else { Record },
                ALERT,
            );
        } else {
            self.button(
                [766., 15., 246., 36.],
                &format!("Record   ·   {}", DURATION_NAMES[a.hub.duration]),
                if live.ready() { Record } else { Nothing },
                DEEP,
            );
        }
    }

    pub(super) fn profile_bar(&mut self) {
        let (c, a) = (self.c, self.a);
        #[cfg(windows)]
        {
            use crate::startup::Mode;
            let b = [490., 74., 320., 33.];
            let checked = a.startup.mode != Mode::Off;
            let waiting = a.startup.guard.is_some() && !a.active();
            let busy = a.startup.job.is_some();
            let cpu = a.startup.mode == Mode::Cpu || (!checked && a.active());
            let title = if busy {
                "Updating Windows startup…"
            } else if waiting {
                "Checking CPU_FAN and CPU_OPT…"
            } else if cpu {
                "Start minimized with Windows · CPU_FAN"
            } else {
                "Start minimized with Windows · Monitor"
            };
            if a.hover == Startup {
                c.rect(b, 6., PANEL);
            }
            c.rect(
                [497., 82., 17., 17.],
                4.,
                if checked { MINT } else { FAINT },
            );
            if checked {
                c.line(&[[501., 90.], [505., 94.], [511., 86.]], 2., BG)
            } else {
                c.rect([498.5, 83.5, 14., 14.], 3., BG)
            }
            c.text(
                [520., 74., 290., 33.],
                title,
                13.,
                if checked { MINT } else { DIM },
                true,
                LEFT,
            );
            if !waiting && !busy {
                self.zones.push((b, Startup));
            }
        }
        if a.link.is_none() {
            self.button([28., 74., 176., 33.], a.header(), Pick, EDGE);
            c.line(&[[178., 88.], [183., 93.], [188., 88.]], 1.5, DIM);
            c.text(
                [222., 74., 260., 33.],
                "Simulation   /   Sample temperatures",
                14.,
                GOLD,
                true,
                LEFT,
            );
            self.button([826., 74., 186., 33.], "Connect hardware", Connect, DEEP);
        } else {
            c.text([28., 74., 305., 33.], a.header(), 16., FG, true, LEFT);
            c.text(
                [335., 74., 137., 33.],
                if a.active() {
                    "Control active"
                } else {
                    "Live preview"
                },
                14.,
                MINT,
                true,
                RIGHT,
            );
            if !a.active() {
                self.button([826., 74., 186., 33.], "Disconnect", Disconnect, EDGE)
            }
        }
    }

    fn pager(&mut self, x: f32, y: f32, page: usize, pages: usize, prev: Nav, next: Nav) {
        if pages <= 1 {
            return;
        }
        self.button(
            [x, y, 30., 28.],
            "‹",
            if page > 0 { Go(prev) } else { Nothing },
            EDGE,
        );
        self.c.text(
            [x + 32., y, 61., 28.],
            &format!("{}/{}", page + 1, pages),
            13.,
            DIM,
            true,
            CENTER,
        );
        self.button(
            [x + 95., y, 30., 28.],
            "›",
            if page + 1 < pages { Go(next) } else { Nothing },
            EDGE,
        );
    }

    pub(super) fn overview(&mut self) {
        let (a, c) = (self.a, self.c);
        let h = &a.hub;
        let l = &h.live;
        if let Some(i) = h.detail
            && let Some(name) = l.names.get(i)
            && let Some(unit) = Unit::parse(name)
        {
            self.detail(i, unit);
        } else {
            let machine = [a.machine.cpu.as_str(), a.machine.board.as_str()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("    /    ");
            let width = if l.gpu_only { 668. } else { 830. };
            c.text([28., 75., width, 30.], &machine, 17., FG, true, LEFT);
            let subtitle = if l.gpu_only {
                if crate::link::legacy() {
                    "Open the native app to set up sensor access."
                } else {
                    "Limited readings   ·   Use Sensor access for CPU and motherboard sensors"
                }
            } else if l.stale() {
                "Readings are stale. Check your drivers and rescan."
            } else if !l.status.is_empty() {
                &l.status
            } else if l
                .names
                .iter()
                .all(|n| !n.ends_with("_C") && !n.ends_with(" C"))
            {
                "No temperature inputs detected. Check sensor drivers and permissions."
            } else {
                "Select a sensor for recent history   ·   0 RPM may mean a stopped fan or an unused header"
            };
            c.text(
                [28., 104., width, 26.],
                subtitle,
                14.,
                if l.gpu_only || l.stale() { GOLD } else { DIM },
                false,
                LEFT,
            );
            #[cfg(windows)]
            if l.gpu_only && !crate::link::legacy() {
                self.button(
                    [706., 84., 160., 36.],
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
                [877., 84., 135., 36.],
                "Rescan",
                if l.busy() || a.link.is_some() {
                    Nothing
                } else {
                    Go(Nav::Rescan)
                },
                EDGE,
            );
            for (side, &p) in h.pages.iter().enumerate() {
                let x = 28. + 498. * side as f32;
                self.panel([x, 142., 486., 507.]);
                let mut channels: Vec<_> = l
                    .names
                    .iter()
                    .enumerate()
                    .filter_map(|(i, name)| {
                        let unit = Unit::parse(name)?;
                        ((unit == Unit::Celsius) == (side == 1)).then_some((i, unit))
                    })
                    .collect();
                channels.sort_by_key(|(_, u)| *u == Unit::Percent);
                let title = if side == 0 {
                    "Fans & activity"
                } else {
                    "Temperatures"
                };
                c.dot([x + 23., 169.], 4., if side == 0 { MINT } else { GOLD });
                c.text(
                    [x + 34., 146., 296., 44.],
                    &format!("{title}   ·   {}", channels.len()),
                    18.,
                    FG,
                    true,
                    LEFT,
                );
                self.pager(
                    x + 344.,
                    156.,
                    p,
                    channels.len().div_ceil(LIVE_ROWS),
                    Nav::LivePage(side, p.saturating_sub(1)),
                    Nav::LivePage(side, p + 1),
                );
                c.rect([x + 17., 194., 452., 1.], 0., LINE);
                if channels.is_empty() {
                    c.text(
                        [x + 18., 351., 450., 30.],
                        if l.names.is_empty() && !l.status.is_empty() {
                            &l.status
                        } else {
                            "No accessible sensors in this group"
                        },
                        15.,
                        DIM,
                        false,
                        CENTER,
                    );
                }
                for (j, &(i, unit)) in channels
                    .iter()
                    .skip(p * LIVE_ROWS)
                    .take(LIVE_ROWS)
                    .enumerate()
                {
                    let b = [x + 7., 198. + 31.5 * j as f32, 472., 31.];
                    let act = Go(Nav::Detail(i));
                    if a.hover == act {
                        c.rect(b, 6., LIT)
                    } else if j % 2 == 1 {
                        c.rect(b, 4., 0xff1d2427)
                    }
                    self.zones.push((b, act));
                    let value = self.current(i);
                    let col = if value == 0. || value.is_nan() {
                        FAINT
                    } else {
                        tone(unit)
                    };
                    c.text(
                        [x + 18., b[1], 240., 31.],
                        &label(&l.names[i]),
                        14.,
                        if value == 0. { DIM } else { FG },
                        false,
                        LEFT,
                    );
                    self.spark(i, unit, [x + 266., b[1] + 5., 98., 21.], col);
                    c.text(
                        [x + 368., b[1], 100., 31.],
                        &unit.format(value),
                        15.,
                        col,
                        true,
                        RIGHT,
                    );
                }
            }
        }
        let (note, col) = if !l.error.is_empty() {
            (l.error.as_str(), ALERT)
        } else if l.stale() {
            ("Waiting for fresh sensor data", GOLD)
        } else {
            (l.hint.as_str(), DIM)
        };
        c.text([28., 663., 980., 30.], note, 15., col, false, LEFT);
        let summary = if a.guide.save_failed {
            "Couldn’t save guide answers. They’ll only last for this session.".into()
        } else if l.busy() {
            format!("Recording   ·   {} marks   ·   Target 4 Hz", l.marks)
        } else {
            format!(
                "{} sensor channels   ·   History stays in memory until you record",
                l.names.len()
            )
        };
        c.text(
            [28., 697., 575., 37.],
            &summary,
            14.,
            if a.guide.save_failed { GOLD } else { FAINT },
            false,
            LEFT,
        );
        self.button(
            [618., 697., 153., 37.],
            "Setup guide",
            if a.guide_available() {
                Guide(crate::guide::Command::Open)
            } else {
                Nothing
            },
            EDGE,
        );
        self.button(
            [781., 697., 231., 37.],
            "Recording settings",
            Go(Nav::Tab(Tab::Sessions)),
            EDGE,
        );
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
                .map(|r| r[i].map_or(f32::NAN, |v| v as f32))
        };
        let (lo, hi) = bounds(
            values().fold(f32::NAN, f32::min),
            values().fold(f32::NAN, f32::max),
            unit,
        );
        let mut pts = Vec::with_capacity(l.history.len());
        for (j, v) in values().enumerate() {
            if v.is_finite() {
                let u = 1. - (l.history.len() - 1 - j) as f32 / 119.;
                pts.push([x + w * u, y + h * (hi - v) / (hi - lo)]);
            } else {
                self.c.line(&pts, 1.4, col);
                pts.clear()
            }
        }
        self.c.line(&pts, if h > 50. { 2.4 } else { 1.4 }, col);
        if let Some(p) = pts.last() {
            self.c.dot(*p, if h > 50. { 4. } else { 2. }, col)
        }
    }
    fn detail(&mut self, i: usize, unit: Unit) {
        let l = &self.a.hub.live;
        let c = self.c;
        self.button(
            [28., 88., 126., 37.],
            "‹   All sensors",
            Go(Nav::Back),
            EDGE,
        );
        c.text([174., 82., 835., 50.], &l.names[i], 20., FG, true, LEFT);
        self.panel([28., 147., 984., 502.]);
        let mut n = 0;
        let mut sum = 0.;
        let (mut min, mut max) = (f32::NAN, f32::NAN);
        for row in &l.history {
            if let Some(v) = row[i] {
                let v = v as f32;
                min = min.min(v);
                max = max.max(v);
                n += 1;
                sum += v;
            }
        }
        for (j, (word, v)) in [
            ("Current", self.current(i)),
            ("Minimum", min),
            ("Mean", sum / n as f32),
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
            &format!(
                "Last {} display samples   ·   About 2 per second",
                l.history.len()
            ),
            14.,
            DIM,
            false,
            LEFT,
        );
        c.text([892., 600., 94., 36.], "Now", 14., DIM, true, RIGHT);
    }

    pub(super) fn sessions(&mut self) {
        let (h, c) = (&self.a.hub, self.c);
        let l = &h.live;
        self.panel([28., 82., 984., 92.]);
        c.text(
            [48., 93., 603., 32.],
            if l.busy() {
                "Recording sensors"
            } else {
                "Session recorder"
            },
            19.,
            FG,
            true,
            LEFT,
        );
        let hint = if !l.error.is_empty() {
            l.error.clone()
        } else if let Some(path) = &l.file {
            format!(
                "{} marks   ·   {}",
                l.marks,
                path.file_name().unwrap_or_default().to_string_lossy()
            )
        } else if l.ready() {
            format!(
                "{} sensor channels   ·   4 samples per second   ·   Local CSV",
                l.names.len()
            )
        } else {
            "No live data yet. You can still browse previous sessions.".into()
        };
        c.text(
            [48., 126., 624., 31.],
            &hint,
            14.,
            if l.error.is_empty() { DIM } else { ALERT },
            false,
            LEFT,
        );
        c.text([676., 107., 80., 40.], "Duration", 14., DIM, false, RIGHT);
        self.button(
            [769., 108., 221., 40.],
            DURATION_NAMES[h.duration],
            if l.busy() { Nothing } else { Go(Nav::Duration) },
            EDGE,
        );
        for (x, w, t, cmd) in [
            (28., 122., "My logs", Nav::Home),
            (159., 128., "User folder", Nav::Browse),
            (
                296.,
                94.,
                if cfg!(windows) { "Drives" } else { "Root" },
                Nav::Roots,
            ),
            (399., 76., "Up", Nav::Up),
            (484., 98., "Refresh", Nav::Refresh),
        ] {
            self.button([x, 191., w, 33.], t, Go(cmd), EDGE);
        }
        self.button(
            [594., 191., 200., 33.],
            "Compare latest two",
            if !h.reading() && h.recent().nth(1).is_some() {
                Go(Nav::Latest)
            } else {
                Nothing
            },
            DEEP,
        );
        let p = h.page;
        self.pager(
            887.,
            194.,
            p,
            h.files.len().div_ceil(FILE_ROWS),
            Nav::ListPage(p.saturating_sub(1)),
            Nav::ListPage(p + 1),
        );
        let path = h.directory.to_string_lossy();
        c.text(
            [29., 230., 980., 30.],
            if path.is_empty() {
                "Available drives"
            } else {
                &path
            },
            14.,
            DIM,
            false,
            LEFT,
        );
        self.panel([28., 268., 984., 342.]);
        if h.files.is_empty() {
            c.text(
                [60., 388., 920., 40.],
                if h.reading() {
                    "Reading…"
                } else {
                    "No RFlow recordings here yet"
                },
                20.,
                FG,
                true,
                CENTER,
            );
            c.text(
                [60., 432., 920., 32.],
                "Record from any tab, browse another folder or drop an RFlow CSV here.",
                15.,
                DIM,
                false,
                CENTER,
            );
        }
        for (j, e) in h
            .files
            .iter()
            .enumerate()
            .skip(p * FILE_ROWS)
            .take(FILE_ROWS)
        {
            let y = 277. + 40.5 * (j % FILE_ROWS) as f32;
            let active = l.file.as_ref() == Some(&e.path);
            if j % 2 == 1 {
                c.rect([36., y, 968., 40.], 4., 0xff1d2427)
            }
            if e.dir {
                let b = [36., y, 968., 40.];
                let act = Go(Nav::Enter(j));
                if self.a.hover == act {
                    c.rect(b, 5., LIT)
                }
                self.zones.push((b, act));
                c.text([48., y, 782., 40.], &e.label(), 15., BLUE, true, LEFT);
                c.text(
                    [847., y, 143., 40.],
                    "Open folder   ›",
                    14.,
                    BLUE,
                    true,
                    RIGHT,
                );
            } else {
                c.text([48., y, 596., 40.], &e.label(), 15., FG, true, LEFT);
                let bytes = if e.size > 1048576 {
                    format!("{:.1} MiB", e.size as f64 / 1048576.)
                } else {
                    format!("{} KiB", e.size.div_ceil(1024))
                };
                c.text([649., y, 100., 40.], &bytes, 14., DIM, false, RIGHT);
                if active {
                    c.text([762., y, 222., 40.], "Recording…", 14., ALERT, true, RIGHT);
                    continue;
                }
                for (s, key) in ["A", "B"].into_iter().enumerate() {
                    let on = h.paths[s].as_ref() == Some(&e.path);
                    self.button(
                        [780. + 109. * s as f32, y + 5., 101., 30.],
                        &format!("{key}   {}", if on { "Selected" } else { "Select" }),
                        Go(Nav::Choose(j, s)),
                        if on { DEEP } else { EDGE },
                    );
                }
            }
        }
        c.text([28.,616.,980.,31.],if h.reading(){"Reading…"}else if h.message.is_empty(){"Choose A for the baseline and B for the comparison. You can also view a single log."}else{&h.message},14.,if h.message.is_empty(){DIM}else{GOLD},false,LEFT);
        for (s, key) in ["A", "B"].into_iter().enumerate() {
            let y = 652. + 39. * s as f32;
            c.dot([39., y + 17.], 5., [MINT, GOLD][s]);
            c.text(
                [55., y, 620., 34.],
                &format!(
                    "{key}    {}",
                    h.logs[s]
                        .as_ref()
                        .map_or("Choose a recording", |log| &log.title)
                ),
                15.,
                FG,
                true,
                LEFT,
            );
            if h.logs[s].is_some() {
                self.button([680., y + 1., 75., 32.], "Clear", Go(Nav::Clear(s)), EDGE)
            }
        }
        self.button(
            [785., 663., 227., 49.],
            "View comparison   ›",
            if h.logs.iter().any(Option::is_some) {
                Go(Nav::Tab(Tab::Compare))
            } else {
                Nothing
            },
            MINT,
        );
    }

    pub(super) fn compare(&mut self) {
        let (h, c) = (&self.a.hub, self.c);
        if let Some((r, s)) = h.picker
            && let Some(log) = &h.logs[s]
        {
            self.button([28., 87., 111., 36.], "‹   Back", Go(Nav::Back), EDGE);
            c.text(
                [158., 82., 690., 46.],
                &format!(
                    "Chart {}   /   {}   /   {}",
                    r + 1,
                    ["A", "B"][s],
                    log.title
                ),
                17.,
                FG,
                true,
                LEFT,
            );
            let p = h.pick_page;
            self.pager(
                887.,
                90.,
                p,
                log.signals.len().div_ceil(PICK_ROWS),
                Nav::PickPage(p.saturating_sub(1)),
                Nav::PickPage(p + 1),
            );
            self.panel([28., 144., 984., 532.]);
            for (i, sig) in log
                .signals
                .iter()
                .enumerate()
                .skip(p * PICK_ROWS)
                .take(PICK_ROWS)
            {
                let b = [37., 152. + 43. * (i % PICK_ROWS) as f32, 966., 41.];
                let act = Go(Nav::Signal(i));
                let on = h.selected[r][s] == Some(i);
                if on || self.a.hover == act {
                    c.rect(b, 7., if on { DEEP } else { LIT })
                }
                self.zones.push((b, act));
                c.dot([57., b[1] + 21.], 4., tone(sig.unit));
                c.text(
                    [73., b[1], 603., 41.],
                    &label(&sig.name),
                    15.,
                    FG,
                    true,
                    LEFT,
                );
                c.text(
                    [684., b[1], 300., 41.],
                    &format!(
                        "{}   –   {}",
                        sig.unit.format(sig.min),
                        sig.unit.format(sig.max)
                    ),
                    14.,
                    tone(sig.unit),
                    true,
                    RIGHT,
                );
            }
            c.text([28.,686.,980.,40.],"Matching labels pair automatically. For other hardware, select a sensor with the same unit on the other side.",14.,DIM,false,LEFT);
            return;
        }
        if h.logs.iter().all(Option::is_none) {
            c.text(
                [80., 286., 880., 50.],
                "Compare your recordings",
                26.,
                FG,
                true,
                CENTER,
            );
            c.text(
                [80., 341., 880., 32.],
                "Select a baseline and a second run to line up RPM, temperature and load.",
                16.,
                DIM,
                false,
                CENTER,
            );
            self.button(
                [411., 399., 218., 43.],
                "Choose recordings",
                Go(Nav::Tab(Tab::Sessions)),
                MINT,
            );
            return;
        }
        for (s, key) in ["A", "B"].into_iter().enumerate() {
            let y = 78. + 33. * s as f32;
            let info = h.logs[s]
                .as_ref()
                .map_or("No session selected".into(), |l| {
                    format!(
                        "{}    /    {} samples    /    {}",
                        l.title,
                        l.samples,
                        clock(l.duration.div_ceil(1000))
                    )
                });
            c.text(
                [29., y, 640., 32.],
                &format!("{key}     {info}"),
                15.,
                [MINT, GOLD][s],
                true,
                LEFT,
            );
        }
        self.button(
            [688., 84., 140., 36.],
            "Change logs",
            Go(Nav::Tab(Tab::Sessions)),
            EDGE,
        );
        self.button([838., 84., 174., 36.], "Swap A and B", Go(Nav::Swap), EDGE);
        let marks: usize = h.logs.iter().flatten().map(|l| l.marks.len()).sum();
        let (start, end) = h.span();
        c.text(
            [28., 147., 630., 34.],
            &format!(
                "{} – {}   /   Cursor  {:.2} s    ·    {} marks",
                clock(start / 1000),
                clock(end.div_ceil(1000)),
                h.cursor as f64 / 1000.,
                marks
            ),
            15.,
            DIM,
            false,
            LEFT,
        );
        self.button(
            [688., 140., 140., 35.],
            "Next mark",
            if marks > 0 {
                Go(Nav::NextMark)
            } else {
                Nothing
            },
            EDGE,
        );
        self.button(
            [838., 140., 174., 35.],
            if h.zoom {
                "Full session"
            } else {
                "Zoom at cursor"
            },
            Go(Nav::Zoom),
            DEEP,
        );
        self.plot(0, 191.);
        self.plot(1, 442.);
        let hint=h.logs.iter().flatten().find(|l|l.hint.starts_with("Likely pump")).map_or("Choose sensors above each chart. Hover to inspect both charts at the same elapsed time.",|l|l.hint.as_str());
        c.text([28., 688., 984., 26.], hint, 14., DIM, false, LEFT);
        c.text([28.,714.,984.,26.],"Statistics cover the whole run. RPM bursts count periods at or above 1,800 RPM, grouped within 2 seconds.",13.,FAINT,false,LEFT);
    }

    fn plot(&mut self, row: usize, y: f32) {
        let (h, c) = (&self.a.hub, self.c);
        self.panel([28., y, 984., 240.]);
        let Some(unit) = (0..2).find_map(|s| h.signal(row, s).map(|sig| sig.unit)) else {
            return;
        };
        let (mut min, mut max) = (f32::NAN, f32::NAN);
        for (s, key) in ["A", "B"].into_iter().enumerate() {
            let x = 46. + 483. * s as f32;
            let col = [MINT, GOLD][s];
            let sig = h.signal(row, s);
            let name = sig.map_or_else(|| "Choose sensor".to_string(), |sig| label(&sig.name));
            self.button(
                [x, y + 11., 318., 32.],
                &format!("{key}    {name}   ›"),
                if h.logs[s].is_some() {
                    Go(Nav::Chart(row, s))
                } else {
                    Nothing
                },
                EDGE,
            );
            if let (Some(sig), Some(log)) = (sig, &h.logs[s]) {
                min = min.min(sig.min);
                max = max.max(sig.max);
                let current = sig
                    .bins
                    .get((h.cursor / log.step) as usize)
                    .filter(|_| h.cursor <= log.duration)
                    .map_or(f32::NAN, |b| b.last);
                c.text(
                    [x + 322., y + 10., 135., 33.],
                    &unit.format(current),
                    17.,
                    col,
                    true,
                    RIGHT,
                );
                let bursts = if unit == Unit::Rpm {
                    format!("   ·   {} bursts", sig.bursts)
                } else {
                    String::new()
                };
                let summary = format!(
                    "Min {}   ·   Avg {}   ·   Max {}{bursts}",
                    unit.format(sig.min),
                    unit.format(sig.mean()),
                    unit.format(sig.max)
                );
                c.text([x, y + 44., 467., 26.], &summary, 13., col, false, LEFT);
            }
        }
        let (lo, hi) = bounds(min, max, unit);
        let (start, end) = h.span();
        let px = |ms: u64| 60. + (ms - start) as f32 / (end - start) as f32 * 926.;
        let py = |v: f32| y + 83. + (hi - v) / (hi - lo) * 122.;
        for j in 0..=4 {
            let t = j as f32 / 4.;
            c.rect([60., y + 83. + 122. * t, 926., 1.], 0., LINE);
            let ms = start + (end - start) * j / 4;
            c.text(
                [37. + 226. * j as f32, y + 207., 68., 27.],
                &clock(ms.div_ceil(1000)),
                12.,
                FAINT,
                false,
                CENTER,
            );
        }
        for (s, col) in [MINT, GOLD].into_iter().enumerate() {
            let (Some(sig), Some(log)) = (h.signal(row, s), &h.logs[s]) else {
                continue;
            };
            for &ms in log.marks.iter().filter(|ms| (start..=end).contains(ms)) {
                c.rect([px(ms), y + 79., 1.5, 128.], 0., ALERT);
            }
            let mut pts = Vec::with_capacity(sig.bins.len().min(4096));
            let flush = |pts: &mut Vec<Pos>| {
                if pts.len() == 1 {
                    c.dot(pts[0], 1.7, col)
                } else {
                    c.line(pts, 1.5, col)
                }
                pts.clear();
            };
            for (i, b) in sig
                .bins
                .iter()
                .enumerate()
                .skip((start / log.step) as usize)
            {
                let ms = i as u64 * log.step;
                if ms > end {
                    break;
                }
                if !b.last.is_finite() {
                    flush(&mut pts);
                    continue;
                }
                let x = px(ms.max(start));
                if b.lo != b.hi {
                    pts.push([x, py(b.lo)]);
                    pts.push([x, py(b.hi)]);
                }
                pts.push([x, py(b.last)]);
            }
            flush(&mut pts);
            if let Some(b) = sig.bins.get((h.cursor / log.step) as usize)
                && b.last.is_finite()
                && h.cursor <= log.duration
            {
                c.dot([px(h.cursor), py(b.last)], 4., col);
            }
        }
        c.rect([px(h.cursor), y + 77., 1., 131.], 0., 0x99ffffff);
    }
}
