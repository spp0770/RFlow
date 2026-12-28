//! One read-only sensor stream shared by every page and by the optional CSV sink.
//! Slow drivers and file I/O never block the control heartbeat.
use crate::{
    identify::Detector,
    record::{self, Sensors},
    worker::Result,
};
use std::{
    collections::VecDeque,
    fs::File,
    io::BufWriter,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub fn folder() -> Result<PathBuf> {
    crate::profile::path()
        .map(|p| p.with_file_name("logs"))
        .map_err(|e| e.to_string())
}
pub fn clock(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}
fn now() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

enum Command {
    Start(u64),
    Stop,
    Mark,
    Pause(bool),
}
enum Event {
    Ready(Vec<String>),
    Started(PathBuf),
    Saved(PathBuf),
    Warning(String),
}
#[cfg(test)]
mod tests;
#[derive(Default)]
struct Frame {
    values: Vec<Option<f64>>,
    hint: String,
    likely_pump: Option<String>,
    seconds: u64,
    marks: u32,
}
struct Source {
    send: Sender<Command>,
    events: Receiver<Event>,
    newest: Arc<Mutex<Option<Frame>>>,
    target: Arc<AtomicU32>,
    worker: std::thread::JoinHandle<Result<()>>,
}
impl Source {
    fn connect(gpu: bool) -> Result<Self> {
        let (send, commands) = mpsc::channel();
        let (notify, events) = mpsc::channel();
        let newest = Arc::new(Mutex::new(None));
        let out = newest.clone();
        let target = Arc::new(AtomicU32::new(0));
        let meter = target.clone();
        let worker = std::thread::Builder::new()
            .name("RFlow sensors".into())
            .spawn(move || {
                let mut reader = record::discover(gpu)?;
                stream(&mut reader, commands, notify, &out, &meter, folder())
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            send,
            events,
            newest,
            target,
            worker,
        })
    }
}
struct Disk {
    file: BufWriter<File>,
    path: PathBuf,
    limit: Duration,
    started: Instant,
    marks: u32,
    pending: u32,
}
impl Disk {
    fn open(cols: &[String], seconds: u64, dir: &std::path::Path) -> Result<Self> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("RFlow-{}.csv", now()));
        let mut file = BufWriter::new(File::create_new(&path).map_err(|e| e.to_string())?);
        let mut names = cols.to_vec();
        names.extend(["RFlow_filtered_C", "RFlow_duty_pct", "burst_marker"].map(String::from));
        record::write_header(&mut file, &names)?;
        Ok(Self {
            file,
            path,
            limit: Duration::from_secs(seconds),
            started: Instant::now(),
            marks: 0,
            pending: 0,
        })
    }
    fn row(
        &mut self,
        instant: Instant,
        unix: u128,
        scan: u128,
        data: &mut Vec<Option<f64>>,
        target: u32,
    ) -> Result<()> {
        let n = data.len();
        data.extend([
            (target != 0).then_some((target >> 8) as f64 / 100.),
            (target != 0).then_some((target & 255) as f64),
            Some(self.pending as f64),
        ]);
        let result = record::write_row(
            &mut self.file,
            unix,
            instant.duration_since(self.started).as_millis(),
            scan,
            data,
        );
        data.truncate(n);
        self.pending = 0;
        result
    }
}
fn stream(
    reader: &mut impl Sensors,
    rx: Receiver<Command>,
    tx: Sender<Event>,
    latest: &Mutex<Option<Frame>>,
    meter: &AtomicU32,
    dir: Result<PathBuf>,
) -> Result<()> {
    let names = reader.columns();
    if names.is_empty() {
        return Err("No sensor inputs found. Check drivers and permissions.".into());
    }
    let mut detector = Detector::new(&names);
    let _ = tx.send(Event::Ready(names.clone()));
    let mut log: Option<Disk> = None;
    let mut due = Instant::now();
    let mut paused = false;
    let mut finish = false;
    let mut data = Vec::with_capacity(names.len() + 3);
    loop {
        let wait = if paused && log.is_none() {
            Duration::from_secs(60)
        } else {
            due.saturating_duration_since(Instant::now())
        };
        match rx.recv_timeout(wait) {
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Command::Start(duration)) if log.is_none() => {
                match dir
                    .as_deref()
                    .map_err(Clone::clone)
                    .and_then(|path| Disk::open(&names, duration, path))
                {
                    Ok(d) => {
                        let _ = tx.send(Event::Started(d.path.clone()));
                        log = Some(d);
                        due = Instant::now();
                    }
                    Err(e) => {
                        let _ = tx.send(Event::Warning(e));
                    }
                }
                continue;
            }
            Ok(Command::Stop) => {
                finish = log.is_some();
                continue;
            }
            Ok(Command::Pause(p)) => {
                paused = p;
                if !p && log.is_none() {
                    due = Instant::now()
                }
                continue;
            }
            Ok(Command::Mark) => {
                if let Some(d) = &mut log {
                    d.pending += 1;
                    d.marks += 1;
                }
                continue;
            }
            Ok(_) => continue,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if paused && log.is_none() {
            continue;
        }
        let instant = Instant::now();
        let unix = now();
        data.clear();
        reader.read(&mut data);
        let scan = instant.elapsed().as_micros();
        if data.len() != names.len() {
            return Err("Sensor layout changed. Rescan to continue.".into());
        }
        detector.observe(&data);
        let (hint, pump) = detector.guidance();
        let mut frame = Frame {
            values: data.clone(),
            hint,
            likely_pump: pump.map(str::to_owned),
            ..Frame::default()
        };
        if let Some(d) = &mut log {
            frame.seconds = instant.duration_since(d.started).as_secs();
            frame.marks = d.marks;
            finish |= instant.duration_since(d.started) + record::INTERVAL >= d.limit;
            if let Err(e) = d.row(
                instant,
                unix,
                scan,
                &mut data,
                meter.load(Ordering::Relaxed),
            ) {
                let _ = tx.send(Event::Warning(e));
                log = None;
                finish = false;
            }
        }
        if let Ok(mut slot) = latest.try_lock() {
            *slot = Some(frame)
        }
        if finish && let Some(d) = log.take() {
            drop(d.file);
            let _ = tx.send(Event::Saved(d.path));
            finish = false;
        }
        let interval = if log.is_some() {
            record::INTERVAL
        } else {
            Duration::from_millis(500)
        };
        due += interval;
        if due < Instant::now() {
            due = Instant::now() + interval;
        }
    }
}

#[derive(Default)]
pub struct Live {
    source: Option<Source>,
    pub names: Vec<String>,
    pub history: VecDeque<Vec<Option<f64>>>,
    pub hint: String,
    pub likely_pump: Option<String>,
    pub status: String,
    pub error: String,
    pub file: Option<PathBuf>,
    pub seconds: u64,
    pub marks: u32,
    pub pending: bool,
    pub gpu_only: bool,
    pub last: Option<Instant>,
}
impl Live {
    /// Count available readings, not devices. A splitter may report one speed.
    pub fn count(&self, unit: crate::logs::Unit) -> usize {
        if self.stale() {
            return 0;
        }
        let Some(row) = self.history.back() else {
            return 0;
        };
        self.names
            .iter()
            .zip(row)
            .filter(|(name, val)| {
                crate::logs::Unit::parse(name) == Some(unit) && val.is_some_and(f64::is_finite)
            })
            .count()
    }

    pub fn connect(&mut self, gpu_only: bool) {
        if self.busy() {
            return;
        }
        *self = Self {
            gpu_only,
            ..Self::default()
        };
        match Source::connect(gpu_only) {
            Ok(worker) => {
                self.source = Some(worker);
                self.status = "Detecting sensors…".into();
            }
            Err(e) => self.error = e,
        }
    }
    pub fn busy(&self) -> bool {
        self.file.is_some() || self.pending
    }
    pub fn ready(&self) -> bool {
        self.source.is_some() && self.last.is_some() && !self.stale()
    }
    pub fn stale(&self) -> bool {
        self.last
            .is_some_and(|t| t.elapsed() > Duration::from_secs(3))
    }
    fn command(&self, cmd: Command) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| s.send.send(cmd).is_ok())
    }
    pub fn pause(&self, p: bool) {
        self.command(Command::Pause(p));
    }
    // Called after the control link is released. Let the recording worker
    // drain the final marker, but never wait indefinitely for a stuck driver.
    pub fn shutdown(&mut self) {
        if self.busy() {
            self.command(Command::Stop);
            let deadline = Instant::now() + Duration::from_millis(750);
            while self.busy() && Instant::now() < deadline {
                self.poll(0., 0);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.source.take();
    }
    pub fn toggle(&mut self, duration: u64) {
        if self.pending {
            return;
        }
        if self.file.is_some() {
            self.pending = self.command(Command::Stop);
        } else if self.ready() {
            self.error.clear();
            self.pending = self.command(Command::Start(duration));
        }
    }
    pub fn mark(&self) {
        if self.file.is_some() {
            self.command(Command::Mark);
        }
    }
    pub fn meter(&self, filtered: f32, duty: u8) {
        let Some(s) = self.source.as_ref() else {
            return;
        };
        s.target.store(
            if duty > 0 {
                ((filtered * 100.).round() as u32) << 8 | u32::from(duty)
            } else {
                0
            },
            Ordering::Relaxed,
        );
    }
    pub fn poll(&mut self, filtered: f32, duty: u8) -> Option<PathBuf> {
        self.meter(filtered, duty);
        let s = self.source.as_ref()?;
        let mut saved = None;
        for event in s.events.try_iter() {
            match event {
                Event::Ready(names) => {
                    self.names = names;
                    self.status.clear();
                }
                Event::Started(path) => {
                    self.file = Some(path);
                    self.pending = false;
                    self.status.clear();
                }
                Event::Saved(path) => {
                    self.file = None;
                    self.pending = false;
                    self.status = "Recording saved. Open Recordings to view it.".into();
                    saved = Some(path);
                }
                Event::Warning(e) => {
                    self.error = format!("Recording failed. {e}");
                    self.pending = false;
                    self.file = None;
                }
            }
        }
        if let Some(frame) = s.newest.try_lock().ok().and_then(|mut slot| slot.take()) {
            self.last = Some(Instant::now());
            if self.history.len() >= 120 {
                self.history.pop_front();
            }
            self.history.push_back(frame.values);
            self.hint = frame.hint;
            self.likely_pump = frame.likely_pump;
            self.seconds = frame.seconds;
            self.marks = frame.marks;
        }
        if s.worker.is_finished() {
            self.error = self
                .source
                .take()
                .unwrap()
                .worker
                .join()
                .ok()
                .and_then(|r| r.err())
                .unwrap_or("Sensor worker stopped".into());
            self.file = None;
            self.pending = false;
            self.names.clear();
            self.history.clear();
            self.status.clear();
            self.last = None;
            self.hint.clear();
            self.likely_pump = None;
        }
        saved
    }
}
