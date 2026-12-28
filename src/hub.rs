pub mod sensors;
use crate::{
    live::{self, Live},
    logs::{Log, Signal, Unit},
    worker::Result,
};
use std::{
    path::{Path, PathBuf},
    thread::JoinHandle,
};
pub const DURATIONS: [u64; 5] = [300, 900, 1800, 3600, 86400];
pub const DURATION_NAMES: [&str; 5] = [
    "5 min",
    "15 min",
    "30 min",
    "1 hour",
    "Until stopped · 24 h max",
];
pub const FILE_ROWS: usize = 8;
pub const PICK_ROWS: usize = 12;
pub const LIVE_ROWS: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Tab {
    #[default]
    Live,
    Curves,
    Sessions,
    Compare,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nav {
    Tab(Tab),
    Rescan,
    Detail(usize),
    Group(Unit),
    LivePage(usize),
    Back,
    Browse,
    Home,
    Up,
    Roots,
    Refresh,
    Latest,
    Enter(usize),
    Choose(usize, usize),
    ListPage(usize),
    Duration,
    Chart(usize, usize),
    PickPage(usize),
    Signal(usize),
    Swap,
    Clear(usize),
    Zoom,
    NextMark,
}
pub struct Entry {
    pub path: PathBuf,
    pub dir: bool,
    pub size: u64,
    modified: Option<std::time::SystemTime>,
}
impl Entry {
    pub fn label(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .to_string()
    }
}
fn listing(path: &Path) -> Result<Vec<Entry>> {
    let mut list = vec![];
    #[cfg(windows)]
    if path.as_os_str().is_empty() {
        let mask = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        for i in 0..26 {
            if mask & (1 << i) != 0 {
                list.push(Entry {
                    path: format!("{}:\\", (b'A' + i) as char).into(),
                    dir: true,
                    size: 0,
                    modified: None,
                });
            }
        }
        return Ok(list);
    }
    for e in std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_symlink()
            || (!kind.is_dir()
                && (!kind.is_file()
                    || !e
                        .path()
                        .extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("csv"))))
        {
            continue;
        }
        let meta = e.metadata().ok();
        list.push(Entry {
            path: e.path(),
            dir: kind.is_dir(),
            size: meta.as_ref().map_or(0, |m| m.len()),
            modified: meta.and_then(|m| m.modified().ok()),
        });
        if list.len() >= 10000 {
            break;
        }
    }
    list.sort_by(|a, b| {
        b.dir.cmp(&a.dir).then_with(|| {
            if a.dir {
                a.path.cmp(&b.path)
            } else {
                b.modified
                    .cmp(&a.modified)
                    .then_with(|| b.path.cmp(&a.path))
            }
        })
    });
    Ok(list)
}
#[derive(Default)]
pub struct Hub {
    pub tab: Tab,
    pub live: Live,
    pub sensors: sensors::SensorIndex,
    pub in_library: bool,
    pub detail: Option<usize>,
    pub group: Option<Unit>,
    pub live_page: usize,
    pub duration: usize,
    pub directory: PathBuf,
    pub files: Vec<Entry>,
    pub page: usize,
    pub message: String,
    pub logs: [Option<Log>; 2],
    pub paths: [Option<PathBuf>; 2],
    pub selected: [[Option<usize>; 2]; 2],
    pub picker: Option<(usize, usize)>,
    pub pick_page: usize,
    pub cursor: u64,
    pub zoom: bool,
    pub center: u64,
    listing: Option<JoinHandle<Result<Vec<Entry>>>>,
    loading: [Option<JoinHandle<Result<Log>>>; 2],
    show_pair: bool,
}
impl Hub {
    #[cfg(test)]
    pub fn init_for_test(&mut self, path: &Path) {
        self.list(path.to_owned(), true)
    }
    pub fn init(&mut self, gpu: bool) {
        self.live.connect(gpu);
        self.home();
    }
    fn home(&mut self) {
        match live::folder() {
            Ok(path) => self.list(path, true),
            Err(e) => self.message = e,
        }
    }
    fn list(&mut self, path: PathBuf, home: bool) {
        if self.listing.is_some() {
            return;
        }
        self.in_library = home;
        self.directory = path.clone();
        self.files.clear();
        self.page = 0;
        self.message.clear();
        match std::thread::Builder::new()
            .name("Session list".into())
            .spawn(move || {
                if home && !path.exists() {
                    return Ok(vec![]);
                }
                listing(&path)
            }) {
            Ok(task) => self.listing = Some(task),
            Err(e) => self.message = e.to_string(),
        }
    }
    pub fn reading(&self) -> bool {
        self.listing.is_some() || self.loading.iter().any(Option::is_some)
    }
    pub fn recent(&self) -> impl Iterator<Item = &Entry> {
        self.files
            .iter()
            .filter(|e| !e.dir && self.live.file.as_ref() != Some(&e.path))
    }
    pub fn open(&mut self, path: PathBuf, side: usize) {
        if self.loading[side].is_some() || self.live.file.as_ref() == Some(&path) {
            return;
        }
        self.message.clear();
        self.paths[side] = Some(path.clone());
        self.logs[side] = None;
        self.picker = None;
        match std::thread::Builder::new()
            .name("Log reader".into())
            .spawn(move || Log::open(&path))
        {
            Ok(task) => self.loading[side] = Some(task),
            Err(e) => {
                self.paths[side] = None;
                self.message = e.to_string()
            }
        }
    }
    pub fn drop_file(&mut self, path: PathBuf) {
        self.show_pair = false;
        if path
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("csv"))
        {
            self.tab = Tab::Sessions;
            self.open(path, usize::from(self.paths[0].is_some()));
        }
    }
    pub fn poll(&mut self, filtered: f32, duty: u8) {
        if let Some(path) = self.live.poll(filtered, duty) {
            self.home();
            self.message = format!(
                "Saved {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            );
        }
        if self.listing.as_ref().is_some_and(|j| j.is_finished()) {
            match self
                .listing
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("Could not list files".into()))
            {
                Ok(files) => self.files = files,
                Err(e) => self.message = e,
            }
        }
        for i in 0..2 {
            if self.loading[i].as_ref().is_some_and(|j| j.is_finished()) {
                match self.loading[i]
                    .take()
                    .unwrap()
                    .join()
                    .unwrap_or_else(|_| Err("Could not read log".into()))
                {
                    Ok(log) => self.logs[i] = Some(log),
                    Err(e) => {
                        self.paths[i] = None;
                        self.message = e
                    }
                }
                self.reset_signals();
            }
        }
        if self.show_pair && !self.reading() {
            self.show_pair = false;
            if self.logs.iter().all(Option::is_some) {
                self.tab = Tab::Compare
            }
        }
    }
    fn reset_signals(&mut self) {
        self.zoom = false;
        self.picker = None;
        let base = usize::from(self.logs[0].is_none());
        for row in 0..2 {
            let Some(log) = &self.logs[base] else {
                continue;
            };
            let idx = log.default_signal(row == 1);
            self.selected[row][base] = Some(idx);
            self.selected[row][1 - base] = self.logs[1 - base]
                .as_ref()
                .and_then(|l| l.matching(&log.signals[idx]));
        }
        self.cursor = self.total() / 2;
        self.center = self.cursor;
    }
    pub fn signal(&self, row: usize, side: usize) -> Option<&Signal> {
        self.logs[side]
            .as_ref()?
            .signals
            .get(self.selected[row][side]?)
    }
    pub fn total(&self) -> u64 {
        self.logs
            .iter()
            .flatten()
            .map(|l| l.duration)
            .max()
            .unwrap_or(0)
            .max(1000)
    }
    pub fn span(&self) -> (u64, u64) {
        let max = self.total();
        if !self.zoom {
            return (0, max);
        }
        let width = (max / 4).clamp(1000, 60000);
        let start = self.center.saturating_sub(width / 2).min(max - width);
        (start, start + width)
    }
    pub fn mouse(&mut self, x: f32, y: f32) -> bool {
        if self.tab != Tab::Compare
            || self.picker.is_some()
            || !(60.0..=986.).contains(&x)
            || !((285.0..=394.).contains(&y) || (524.0..=633.).contains(&y))
        {
            return false;
        }
        let (start, end) = self.span();
        let value = (start + ((end - start) as f64 * f64::from(x - 60.) / 926.) as u64).min(end);
        let changed = value != self.cursor;
        self.cursor = value;
        changed
    }
    pub fn nav(&mut self, cmd: Nav) {
        use Nav::*;
        self.show_pair = false;
        match cmd {
            Latest => {
                let pair: Vec<_> = self.recent().take(2).map(|e| e.path.clone()).collect();
                if !self.reading()
                    && let [new, old] = pair.as_slice()
                {
                    self.open(old.clone(), 0);
                    self.open(new.clone(), 1);
                    self.show_pair = true;
                }
            }
            Tab(t) => {
                self.tab = t;
                self.detail = None;
                self.picker = None;
                if t == crate::hub::Tab::Sessions {
                    self.list(
                        self.directory.clone(),
                        live::folder().as_ref() == Ok(&self.directory),
                    )
                }
            }
            Back => {
                if self.tab == crate::hub::Tab::Compare && self.picker.is_none() {
                    self.tab = crate::hub::Tab::Sessions;
                }
                self.picker = None;
                self.detail = None;
            }
            Detail(n) => self.detail = Some(n),
            Group(unit) => {
                self.group = Some(unit);
                self.live_page = 0;
            }
            LivePage(p) => self.live_page = p,
            Rescan => {
                self.live_page = 0;
                self.group = None;
                self.detail = None;
                self.sensors = Default::default();
                self.live.connect(self.live.gpu_only)
            }
            Browse => {
                let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                    .map(PathBuf::from);
                if let Some(path) = home {
                    self.list(path, false)
                }
            }
            Home => self.home(),
            Roots => self.list(
                if cfg!(windows) {
                    PathBuf::new()
                } else {
                    PathBuf::from("/")
                },
                false,
            ),
            Up => {
                if let Some(p) = self.directory.parent() {
                    self.list(p.to_path_buf(), false)
                } else {
                    self.nav(Roots)
                }
            }
            Enter(i) => {
                if let Some(dir) = self.files.get(i).filter(|e| e.dir) {
                    self.list(dir.path.clone(), false)
                }
            }
            Refresh => self.list(
                self.directory.clone(),
                live::folder().as_ref() == Ok(&self.directory),
            ),
            ListPage(p) => self.page = p,
            Choose(i, side) => {
                if let Some(e) = self.files.get(i).filter(|e| !e.dir) {
                    self.open(e.path.clone(), side)
                }
            }
            Duration => {
                if !self.live.busy() {
                    self.duration = (self.duration + 1) % DURATIONS.len()
                }
            }
            Chart(row, side) => {
                if self.logs[side].is_some() {
                    self.pick_page = 0;
                    self.picker = Some((row, side))
                }
            }
            PickPage(p) => self.pick_page = p,
            Signal(n) => {
                if let Some((r, s)) = self.picker.take()
                    && let Some(ch) = self.logs[s].as_ref().and_then(|l| l.signals.get(n))
                {
                    self.selected[r][s] = Some(n);
                    if let Some(other) = &self.logs[1 - s] {
                        let prev = self.signal(r, 1 - s);
                        if s == 0 || prev.is_none_or(|v| v.unit != ch.unit) {
                            self.selected[r][1 - s] = other.matching(ch);
                        }
                    }
                }
            }
            Swap if !self.reading() => {
                self.logs.swap(0, 1);
                self.paths.swap(0, 1);
                for pair in &mut self.selected {
                    pair.swap(0, 1)
                }
            }
            Swap => {}
            Clear(side) => {
                if self.loading[side].is_none() {
                    self.logs[side] = None;
                    self.paths[side] = None;
                    self.reset_signals();
                }
            }
            Zoom => {
                self.center = self.cursor;
                self.zoom = !self.zoom;
            }
            NextMark => {
                let marks = || {
                    self.logs
                        .iter()
                        .flatten()
                        .flat_map(|l| l.marks.iter().copied())
                };
                if let Some(t) = marks()
                    .filter(|&t| t > self.cursor + 1)
                    .min()
                    .or_else(|| marks().min())
                {
                    self.cursor = t;
                    self.center = t;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    fn settle(h: &mut Hub) {
        let now = Instant::now();
        while h.reading() {
            assert!(now.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
            h.poll(0., 0);
        }
    }
    #[test]
    fn compare_two_machines_with_different_sensor_names() {
        let dir = std::env::temp_dir().join(format!("rflow-compare-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for (i, key) in ["CPU_FAN", "cooler"].iter().enumerate() {
            std::fs::write(dir.join(format!("record-{i}.csv")),format!("unix_ms,elapsed_ms,scan_ms,{key}_RPM,CPU_package_C,burst_marker\n1,0,1,700,70,0\n2,8000,1,1900,75,1\n")).unwrap();
        }
        std::fs::write(dir.join("ignore.txt"), "").unwrap();
        let mut h = Hub::default();
        h.init_for_test(&dir);
        settle(&mut h);
        assert_eq!(h.files.len(), 2);
        h.nav(Nav::Latest);
        settle(&mut h);
        assert_eq!(h.tab, Tab::Compare);
        assert!(h.signal(0, 1).is_none());
        assert!(h.signal(1, 1).is_some());
        h.nav(Nav::Chart(0, 1));
        h.nav(Nav::Signal(0));
        assert_eq!(h.signal(0, 1).unwrap().name, "cooler_RPM");
        assert!(h.mouse(60., 300.));
        h.nav(Nav::Zoom);
        assert_eq!(h.span(), (0, 2000));
        h.nav(Nav::NextMark);
        assert_eq!(h.span(), (6000, 8000));
        h.nav(Nav::Swap);
        assert_eq!(h.signal(0, 0).unwrap().name, "cooler_RPM");
        h.nav(Nav::Clear(0));
        assert!(h.signal(0, 0).is_none());
        for name in ["record-0.csv", "record-1.csv", "ignore.txt"] {
            std::fs::remove_file(dir.join(name)).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
