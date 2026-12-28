//! Recording library and synchronized playback. A row is a single click target.
use super::*;
use crate::{
    hub::{DURATION_NAMES, FILE_ROWS, PICK_ROWS},
    live::clock,
    logs::{Bin, label},
};

const INKS: [u32; 2] = [MINT, BLUE];
const KEYS: [&str; 2] = ["A", "B"];

impl View<'_> {
    pub(super) fn sessions(&mut self) {
        let (h, c) = (&self.a.hub, self.c);
        let live = &h.live;
        c.text([32., 92., 342., 42.], "Recordings", 27., FG, true, LEFT);
        c.text([373., 95., 140., 38.], "Duration", 14., DIM, false, RIGHT);
        self.button(
            [523., 95., 265., 38.],
            &format!("{}    ›", DURATION_NAMES[h.duration]),
            if live.busy() {
                Nothing
            } else {
                Go(Nav::Duration)
            },
            EDGE,
        );
        self.button(
            [802., 95., 206., 38.],
            "Compare latest two",
            if !h.reading() && h.recent().nth(1).is_some() {
                Go(Nav::Latest)
            } else {
                Nothing
            },
            DEEP,
        );

        let status = if !live.error.is_empty() {
            live.error.clone()
        } else if let Some(path) = &live.file {
            format!(
                "Recording {}   ·   {} marks",
                path.file_name().unwrap_or_default().to_string_lossy(),
                live.marks
            )
        } else if live.pending {
            "Starting recording…".into()
        } else if live.ready() {
            format!(
                "Record {} sensors four times per second. Files stay on this computer.",
                live.names.len()
            )
        } else {
            "Waiting for live readings. You can still open saved recordings.".into()
        };
        c.text(
            [32., 135., 976., 30.],
            &status,
            14.,
            if live.error.is_empty() { DIM } else { ALERT },
            false,
            LEFT,
        );

        self.panel([32., 180., 976., 426.]);
        if h.in_library {
            c.text([53., 191., 337., 32.], "My recordings", 18., FG, true, LEFT);
            c.text(
                [53., 224., 473., 26.],
                "Newest first",
                14.,
                FAINT,
                false,
                LEFT,
            );
            self.button(
                [594., 202., 135., 37.],
                "Browse files",
                Go(Nav::Browse),
                EDGE,
            );
            self.button([741., 202., 99., 37.], "Refresh", Go(Nav::Refresh), EDGE);
        } else {
            for (x, w, t, cmd) in [
                (46., 145., "My recordings", Nav::Home),
                (193., 117., "User folder", Nav::Browse),
                (
                    311.,
                    95.,
                    if cfg!(windows) { "Drives" } else { "Root" },
                    Nav::Roots,
                ),
                (418., 100., "Up a level", Nav::Up),
                (532., 98., "Refresh", Nav::Refresh),
            ] {
                let b = [x, 193., w, 32.];
                let act = Go(cmd);
                if self.a.hover == act {
                    c.rect(b, 7., LIT)
                }
                c.text(
                    b,
                    t,
                    14.,
                    if cmd == Nav::Home { MINT } else { FG },
                    true,
                    CENTER,
                );
                self.zones.push((b, act));
            }
            let path = h.directory.to_string_lossy();
            c.text(
                [54., 228., 928., 27.],
                if path.is_empty() {
                    "Available drives"
                } else {
                    &path
                },
                13.,
                FAINT,
                false,
                LEFT,
            );
        }
        let p = h.page;
        self.pager(
            853.,
            if h.in_library { 204. } else { 193. },
            p,
            h.files.len().div_ceil(FILE_ROWS),
            Nav::ListPage(p.saturating_sub(1)),
            Nav::ListPage(p + 1),
        );
        c.rect([52., 258., 936., 1.], 0., LINE);
        let empty = h.files.is_empty();
        if empty {
            for (i, len) in [10., 22., 14., 36., 52., 24., 16., 32., 12.]
                .into_iter()
                .enumerate()
            {
                c.rect(
                    [482. + 9. * i as f32, 378. - len * 0.5, 5., len],
                    2.5,
                    if h.reading() { FAINT } else { BLUE },
                );
            }
            c.text(
                [80., 414., 880., 38.],
                if h.reading() {
                    "Opening folder…"
                } else {
                    "No recordings here yet"
                },
                22.,
                FG,
                true,
                CENTER,
            );
            if !h.reading() {
                c.text(
                    [80., 456., 880., 28.],
                    if live.busy() {
                        "Your recording will appear here when you stop."
                    } else if live.ready() {
                        "Start recording above or drop an RFlow CSV into this window."
                    } else {
                        "Browse to another folder or drop an RFlow CSV into this window."
                    },
                    15.,
                    DIM,
                    false,
                    CENTER,
                );
            }
        }
        let vacant = h.paths.iter().position(Option::is_none);
        for (index, e) in h
            .files
            .iter()
            .enumerate()
            .skip(p * FILE_ROWS)
            .take(FILE_ROWS)
        {
            let y = 264. + 42. * (index % FILE_ROWS) as f32;
            let row = [42., y, 956., 40.];
            let side = h.paths.iter().position(|v| v.as_ref() == Some(&e.path));
            let active = live.file.as_ref() == Some(&e.path);
            let act = if e.dir {
                Go(Nav::Enter(index))
            } else if active {
                Nothing
            } else if let Some(s) = side {
                if h.logs[s].is_some() {
                    Go(Nav::Clear(s))
                } else {
                    Nothing
                }
            } else if let Some(s) = vacant {
                Go(Nav::Choose(index, s))
            } else {
                Nothing
            };
            let hover = act != Nothing && self.a.hover == act;
            if act != Nothing {
                self.zones.push((row, act));
            }
            if hover {
                c.rect(row, 7., LIT)
            } else if let Some(s) = side {
                c.rect(row, 7., INKS[s] & 0x16ffffff)
            }
            let title = e.label();
            if e.dir {
                c.rect([57., y + 12., 9., 6.], 2., BLUE);
                c.rect([57., y + 15., 20., 13.], 2., BLUE);
                c.text([89., y, 811., 40.], &title, 15., FG, true, LEFT);
                c.text([909., y, 70., 40.], "Open  ›", 14., BLUE, true, RIGHT);
                continue;
            }
            let check = [57., y + 9., 22., 22.];
            if let Some(s) = side {
                self.recording_key(57., y + 9., s)
            } else if active {
                c.dot([68., y + 20.], 5., ALERT)
            } else {
                c.rect(check, 6., if hover { MINT } else { LIT });
                c.rect([58.5, y + 10.5, 19., 19.], 4.5, PANEL);
            }
            c.text(
                [89., y, 722., 40.],
                &title,
                15.,
                if act == Nothing && side.is_none() {
                    DIM
                } else {
                    FG
                },
                false,
                LEFT,
            );
            let detail = if active {
                "Recording…".into()
            } else if hover && side.is_some() {
                "Deselect".into()
            } else if e.size >= 1048576 {
                format!("{:.1} MiB", e.size as f64 / 1048576.)
            } else {
                format!("{} KiB", e.size.div_ceil(1024))
            };
            c.text(
                [815., y, 164., 40.],
                &detail,
                14.,
                if active { ALERT } else { DIM },
                false,
                RIGHT,
            );
        }

        let count = h.logs.iter().flatten().count();
        let hint = if !h.message.is_empty() {
            h.message.as_str()
        } else if h.reading() {
            "Reading…"
        } else if count == 2 {
            "Clear a selection to choose another recording."
        } else if count == 1 {
            "Open this recording or choose another to compare."
        } else if empty {
            ""
        } else {
            "Select one recording to explore or two to compare. You can also drop CSV files here."
        };
        c.text(
            [32., 611., 976., 33.],
            hint,
            14.,
            if h.message.is_empty() { DIM } else { GOLD },
            false,
            LEFT,
        );
        if count == 0 {
            return;
        }
        for (s, log) in h.logs.iter().enumerate() {
            let Some(log) = log else { continue };
            let y = if count == 1 {
                678.
            } else {
                657. + 39. * s as f32
            };
            self.recording_key(36., y + 6., s);
            c.text([68., y, 614., 34.], &log.title, 15., FG, true, LEFT);
            self.button([694., y + 1., 86., 32.], "Clear", Go(Nav::Clear(s)), EDGE);
        }
        self.button(
            [810., 673., 198., 45.],
            if count == 1 {
                "View recording"
            } else {
                "Compare recordings"
            },
            if h.reading() {
                Nothing
            } else {
                Go(Nav::Tab(Tab::Compare))
            },
            MINT,
        );
    }

    fn recording_key(&self, x: f32, y: f32, side: usize) {
        let b = [x, y, 22., 22.];
        self.c.rect(b, 6., INKS[side]);
        self.c.text(b, KEYS[side], 13., BG, true, CENTER);
    }

    pub(super) fn compare(&mut self) {
        let (h, c) = (&self.a.hub, self.c);
        if let Some((r, s)) = h.picker
            && let Some(log) = &h.logs[s]
        {
            c.text(
                [32., 92., 550., 42.],
                "Choose a sensor",
                27.,
                FG,
                true,
                LEFT,
            );
            self.button(
                [840., 96., 168., 36.],
                "‹   Back to charts",
                Go(Nav::Back),
                EDGE,
            );
            c.text(
                [32., 137., 788., 32.],
                &format!("Chart {}   /   {}    {}", r + 1, KEYS[s], log.title),
                15.,
                INKS[s],
                true,
                LEFT,
            );
            let p = h.pick_page;
            self.pager(
                872.,
                140.,
                p,
                log.signals.len().div_ceil(PICK_ROWS),
                Nav::PickPage(p.saturating_sub(1)),
                Nav::PickPage(p + 1),
            );
            self.panel([32., 184., 976., 510.]);
            for (i, sig) in log
                .signals
                .iter()
                .enumerate()
                .skip(p * PICK_ROWS)
                .take(PICK_ROWS)
            {
                let y = 193. + 41. * (i % PICK_ROWS) as f32;
                let b = [42., y, 956., 40.];
                let act = Go(Nav::Signal(i));
                let on = h.selected[r][s] == Some(i);
                if on || self.a.hover == act {
                    c.rect(b, 7., if on { DEEP } else { LIT })
                }
                self.zones.push((b, act));
                c.dot([62., y + 20.], 4., tone(sig.unit));
                c.text([78., y, 540., 40.], &label(&sig.name), 15., FG, true, LEFT);
                if on {
                    c.text([624., y, 96., 40.], "Selected", 13., MINT, true, CENTER);
                }
                c.text(
                    [726., y, 253., 40.],
                    &format!(
                        "{}  –  {}",
                        sig.unit.format(sig.min),
                        sig.unit.format(sig.max)
                    ),
                    14.,
                    DIM,
                    false,
                    RIGHT,
                );
            }
            let help = if h.logs.iter().all(Option::is_some) {
                "Choose A first. Matching sensors pair automatically, or pick a B sensor with the same unit."
            } else {
                "The range shows the lowest and highest reading across the recording."
            };
            c.text([32., 699., 976., 31.], help, 14., DIM, false, LEFT);
            return;
        }

        let count = h.logs.iter().flatten().count();
        if count == 0 {
            c.text(
                [60., 310., 920., 44.],
                "Choose a recording to see the charts",
                24.,
                FG,
                true,
                CENTER,
            );
            self.button(
                [420., 385., 200., 42.],
                "Back to recordings",
                Go(Nav::Back),
                MINT,
            );
            return;
        }

        c.text(
            [32., 92., 334., 42.],
            if count == 1 {
                "Recording details"
            } else {
                "Compare recordings"
            },
            27.,
            FG,
            true,
            LEFT,
        );
        self.button(
            [839., 95., 169., 38.],
            "‹    Recordings",
            Go(Nav::Back),
            EDGE,
        );
        if count == 2 {
            self.button(
                [363., 95., 119., 38.],
                "Swap A / B",
                if h.reading() { Nothing } else { Go(Nav::Swap) },
                EDGE,
            );
        }
        let marks: usize = h.logs.iter().flatten().map(|l| l.marks.len()).sum();
        if marks > 0 {
            self.button(
                [494., 95., 148., 38.],
                &format!("Next mark  ({marks})"),
                Go(Nav::NextMark),
                EDGE,
            );
        }
        self.button(
            [654., 95., 173., 38.],
            if h.zoom {
                "Full session"
            } else {
                "Zoom at cursor"
            },
            Go(Nav::Zoom),
            DEEP,
        );

        for (s, log) in h.logs.iter().enumerate() {
            let Some(log) = log else { continue };
            let x = if count == 1 {
                32.
            } else {
                32. + 492. * s as f32
            };
            self.recording_key(x + 3., 151., s);
            c.text([x + 34., 146., 444., 30.], &log.title, 15., FG, true, LEFT);
            c.text(
                [x + 34., 173., 444., 23.],
                &format!(
                    "{}   ·   {} samples",
                    clock(log.duration.div_ceil(1000)),
                    log.samples
                ),
                13.,
                DIM,
                false,
                LEFT,
            );
        }

        // A single scratch buffer serves both charts and both recordings.
        let mut points = Vec::new();
        self.recording_plot(0, 206., count, &mut points);
        self.recording_plot(1, 445., count, &mut points);
        let hint = h
            .logs
            .iter()
            .flatten()
            .find(|l| l.hint.starts_with("Likely pump"))
            .map_or(
                "Move over either chart to inspect both. Click a sensor name to change it.",
                |l| l.hint.as_str(),
            );
        c.text(
            [32., 674., 166., 30.],
            &format!("Time   {:.2} s", h.cursor as f64 / 1000.),
            15.,
            FG,
            true,
            LEFT,
        );
        c.text([202., 674., 806., 30.], hint, 14., DIM, false, LEFT);
        let legend = "Statistics cover the whole recording. Readings at 1,800 RPM or higher within two seconds count as one burst.";
        c.text([32., 703., 976., 27.], legend, 13., FAINT, false, LEFT);
    }

    fn recording_plot(&mut self, row: usize, y: f32, count: usize, points: &mut Vec<Pos>) {
        let (h, c) = (&self.a.hub, self.c);
        self.panel([32., y, 976., 221.]);
        let Some(unit) = (0..2).find_map(|s| h.signal(row, s).map(|sig| sig.unit)) else {
            return;
        };
        let (mut min, mut max) = (f32::NAN, f32::NAN);
        for (s, col) in INKS.into_iter().enumerate() {
            let Some(log) = &h.logs[s] else { continue };
            let x = if count == 1 {
                48.
            } else {
                48. + 482. * s as f32
            };
            let sig = h.signal(row, s);
            let name = sig.map_or_else(|| "Choose sensor".into(), |sig| label(&sig.name));
            self.button(
                [x, y + 12., 324., 34.],
                &format!("{}    {name}   ›", KEYS[s]),
                Go(Nav::Chart(row, s)),
                EDGE,
            );
            if let Some(sig) = sig {
                min = min.min(sig.min);
                max = max.max(sig.max);
                let current = sig
                    .bins
                    .get((h.cursor / log.step) as usize)
                    .filter(|_| h.cursor <= log.duration)
                    .map_or(f32::NAN, |b| b.last);
                c.text(
                    [x + 327., y + 11., 132., 35.],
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
                let stats = format!(
                    "Min {}   ·   Avg {}   ·   Max {}{bursts}",
                    unit.format(sig.min),
                    unit.format(sig.mean()),
                    unit.format(sig.max)
                );
                c.text([x, y + 48., 462., 24.], &stats, 13., DIM, false, LEFT);
            } else {
                c.text(
                    [x, y + 48., 462., 24.],
                    "Choose a matching sensor for this recording.",
                    13.,
                    DIM,
                    false,
                    LEFT,
                );
            }
        }

        let (lo, hi) = bounds(min, max, unit);
        let (start, end) = h.span();
        // Keep this mapping aligned with Hub::mouse.
        let px = |ms: u64| 60. + ms.saturating_sub(start) as f32 / (end - start) as f32 * 926.;
        let py = |v: f32| y + 83. + (hi - v) / (hi - lo) * 101.;
        let divisions = if end - start < 4000 { 1 } else { 4 };
        for j in 0..=divisions {
            let ms = start + (end - start) * j / divisions;
            c.rect(
                [60., y + 83. + 101. * j as f32 / divisions as f32, 926., 1.],
                0.,
                LINE,
            );
            let tick = if divisions == 1 {
                format!("{:.2} s", ms as f64 / 1000.)
            } else {
                clock(ms / 1000)
            };
            let (left, align) = if j == 0 {
                (55., LEFT)
            } else if j == divisions {
                (902., RIGHT)
            } else {
                (px(ms) - 45., CENTER)
            };
            c.text([left, y + 186., 90., 27.], &tick, 12., FAINT, false, align);
        }

        for log in h.logs.iter().flatten() {
            let mut last_mark = -1.;
            for &ms in log.marks.iter().filter(|ms| (start..=end).contains(ms)) {
                let x = px(ms).round();
                if x != last_mark {
                    c.rect([x, y + 80., 1.5, 108.], 0., ALERT);
                    last_mark = x;
                }
            }
        }
        for (s, col) in INKS.into_iter().enumerate() {
            let (Some(sig), Some(log)) = (h.signal(row, s), &h.logs[s]) else {
                continue;
            };
            let bins = sig
                .bins
                .iter()
                .enumerate()
                .skip((start / log.step) as usize)
                .map(|(i, b)| (i as u64 * log.step, b))
                .take_while(|(ms, _)| *ms <= end)
                .map(|(ms, b)| (px(ms).round(), *b));
            points.reserve(sig.bins.len().min(927) * 3);
            recording_trace(bins, py, points, |path| match path {
                [point] => c.dot(*point, 1.7, col),
                _ => c.line(path, 1.8, col),
            });
        }
        c.rect([px(h.cursor), y + 79., 1., 109.], 0., 0x99ffffff);
        for (s, col) in INKS.into_iter().enumerate() {
            if let (Some(sig), Some(log)) = (h.signal(row, s), &h.logs[s])
                && h.cursor <= log.duration
                && let Some(b) = sig.bins.get((h.cursor / log.step) as usize)
                && b.last.is_finite()
            {
                let p = [px(h.cursor), py(b.last)];
                c.dot(p, 6., PANEL);
                c.dot(p, 4., col);
            }
        }
    }
}

// Each occupied pixel keeps its extrema and final sample. Never bridge missing data.
fn recording_trace(
    bins: impl Iterator<Item = (f32, Bin)>,
    py: impl Fn(f32) -> f32,
    points: &mut Vec<Pos>,
    mut draw: impl FnMut(&[Pos]),
) {
    let mut bins = bins.peekable();
    while let Some((x, b)) = bins.next() {
        if !b.last.is_finite() {
            if !points.is_empty() {
                draw(points);
                points.clear();
            }
            continue;
        }
        let (mut low, mut high, mut last) = (b.lo, b.hi, b.last);
        while let Some((_, b)) = bins.next_if(|(nx, b)| *nx == x && b.last.is_finite()) {
            low = low.min(b.lo);
            high = high.max(b.hi);
            last = b.last;
        }
        if low != high {
            points.push([x, py(low)]);
            points.push([x, py(high)]);
        }
        if high != last || low == high {
            points.push([x, py(last)]);
        }
    }
    if !points.is_empty() {
        draw(points);
        points.clear();
    }
}

#[test]
fn trace_keeps_a_brief_spike_and_a_gap_at_one_pixel() {
    let samples = [710., 2300., 805., f32::NAN, 811.].into_iter().map(|last| {
        (
            60.,
            Bin {
                lo: last,
                hi: last,
                last,
            },
        )
    });
    let mut segments = Vec::new();
    let mut scratch = Vec::new();
    recording_trace(
        samples,
        |v| v,
        &mut scratch,
        |path| segments.push(path.to_vec()),
    );
    assert_eq!(
        segments,
        [
            vec![[60., 710.], [60., 2300.], [60., 805.]],
            vec![[60., 811.]]
        ]
    );
    assert!(scratch.is_empty());
}
