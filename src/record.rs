//! Finite, read-only capture. Never starts the control protocol or applies a profile.
use crate::worker::Result;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};
use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::{self, BufWriter, Write},
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
const INTERVAL: Duration = Duration::from_millis(250);
pub trait Sensors {
    fn columns(&self) -> Vec<String>;
    fn read(&mut self, values: &mut Vec<Option<f64>>);
}
struct Marked<T>(T, Arc<AtomicU32>);
impl<T: Sensors> Sensors for Marked<T> {
    fn columns(&self) -> Vec<String> {
        let mut names = self.0.columns();
        if !names.is_empty() {
            names.push("burst_marker".into());
        }
        names
    }
    fn read(&mut self, values: &mut Vec<Option<f64>>) {
        self.0.read(values);
        values.push(Some(self.1.swap(0, Ordering::Relaxed) as f64));
    }
}
pub struct Session {
    pub identification: String,
    pub name: String,
    pub names: Vec<String>,
    pub values: Vec<Option<f64>>,
    pub elapsed: u64,
    pub done: bool,
    pub stopping: bool,
    pub marks: u32,
    marker: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Frame>>>,
    worker: Option<std::thread::JoinHandle<Result<()>>>,
}
struct Frame {
    identification: Option<String>,
    columns: Option<Vec<String>>,
    values: Vec<Option<f64>>,
    elapsed: u64,
}
impl Session {
    pub fn start(gpu_only: bool) -> Result<Self> {
        let dir = crate::profile::path()
            .map_err(|e| e.to_string())?
            .with_file_name("logs");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis();
        let name = format!("RFlow-{ts}.csv");
        let path = dir.join(&name);
        let stop = Arc::new(AtomicBool::new(false));
        let marker = Arc::new(AtomicU32::new(0));
        let pending = marker.clone();
        let latest = Arc::new(Mutex::new(None));
        let flag = stop.clone();
        let queue = latest.clone();
        // One latest frame for the display. A slow or minimized UI cannot delay the CSV.
        let worker = std::thread::Builder::new()
            .name("RFlow recorder".into())
            .spawn(move || {
                let reader = discover(gpu_only)?;
                let columns = reader.columns();
                let mut detector = crate::identify::Detector::new(&columns);
                let mut names = Some(columns);
                let mut last_update = None;
                let mut reader = Marked(reader, pending);
                let file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .map_err(|e| e.to_string())?;
                capture(&mut reader, BufWriter::new(file), 300, |elapsed, values| {
                    detector.observe(values);
                    if let Ok(mut slot) = queue.try_lock() {
                        let previous: Option<Frame> = slot.take();
                        let identification = if last_update != Some(elapsed) {
                            last_update = Some(elapsed);
                            Some(detector.message())
                        } else {
                            previous.as_ref().and_then(|f| f.identification.clone())
                        };
                        *slot = Some(Frame {
                            identification,
                            columns: names.take().or_else(|| previous.and_then(|f| f.columns)),
                            values: values[..values.len() - 1].to_vec(),
                            elapsed,
                        });
                    }
                    !flag.load(Ordering::Relaxed)
                })
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            identification: String::new(),
            name,
            names: vec![],
            values: vec![],
            elapsed: 0,
            done: false,
            stopping: false,
            marks: 0,
            marker,
            stop,
            latest,
            worker: Some(worker),
        })
    }
    pub fn mark(&mut self) {
        if !self.done && !self.stopping && !self.names.is_empty() {
            self.marks += 1;
            self.marker.fetch_add(1, Ordering::Relaxed);
        }
    }
    pub fn poll(&mut self) -> Result<()> {
        if let Some(frame) = self.latest.lock().map_err(|_| "Recorder failed")?.take() {
            if let Some(summary) = frame.identification {
                self.identification = summary;
            }
            if let Some(names) = frame.columns {
                self.names = names;
            }
            self.values = frame.values;
            self.elapsed = frame.elapsed;
        }
        if self.worker.as_ref().is_some_and(|job| job.is_finished()) {
            self.done = true;
            self.worker
                .take()
                .unwrap()
                .join()
                .map_err(|_| "Recorder failed")??;
        }
        Ok(())
    }
    pub fn finish(&mut self) {
        self.stopping = true;
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.finish();
    }
}
fn discover(gpu_only: bool) -> Result<impl Sensors> {
    #[cfg(windows)]
    {
        crate::pawn::sensors(gpu_only)
    }
    #[cfg(target_os = "linux")]
    {
        if gpu_only {
            return Err("Use --record on Linux".into());
        }
        crate::hwmon::sensors(Path::new("/sys/class/hwmon"))
    }
}
pub fn run(args: Vec<OsString>) -> Result<()> {
    let (seconds, path) = match args.as_slice() {
        [cmd, file] if cmd == "--identify" => {
            print!("{}", crate::identify::report(Path::new(file))?);
            return Ok(());
        }
        [cmd] if cmd == "--sensors" => (0, None),
        [cmd, sec, file]
            if (cmd == "--record" || cmd == "--record-gpus")
                && Path::new(file)
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("csv")) =>
        {
            let sec = sec
                .to_str()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|n| (1..=86400).contains(n))
                .ok_or("Duration must be between 1 and 86400 seconds")?;
            (sec, Some(file))
        }
        _ => return Err("Use --sensors or --record SECONDS NEW_FILE.csv".into()),
    };
    let mut sensors = discover(args[0] == "--record-gpus")?;
    if let Some(path) = path {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| format!("Cannot create CSV. {e}"))?;
        capture(&mut sensors, BufWriter::new(file), seconds, |_, _| true)
    } else {
        capture(&mut sensors, io::stdout().lock(), 0, |_, _| true)
    }
}

fn capture(
    sensors: &mut impl Sensors,
    mut writer: impl Write,
    seconds: u64,
    mut progress: impl FnMut(u64, &[Option<f64>]) -> bool,
) -> Result<()> {
    let names = sensors.columns();
    if names.is_empty() {
        return Err("No readable sensors".into());
    }
    let mut values = Vec::with_capacity(names.len());
    let io_err = |e: io::Error| e.to_string();
    write!(writer, "unix_ms,elapsed_ms,scan_ms").map_err(io_err)?;
    for name in &names {
        // Device names can contain commas or spreadsheet formula prefixes.
        let name = name.replace(['\n', '\r'], " ").replace('"', "\"\"");
        let prefix = if name.trim_start().starts_with(['=', '+', '-', '@']) {
            "'"
        } else {
            ""
        };
        write!(writer, ",\"{prefix}{name}\"").map_err(io_err)?;
    }
    writeln!(writer).map_err(io_err)?;
    let start = Instant::now();
    let mut due = start;
    let end = start + Duration::from_secs(seconds);
    loop {
        let now = Instant::now();
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_millis();
        values.clear();
        sensors.read(&mut values);
        let span = now.elapsed().as_micros();
        if values.len() != names.len() {
            return Err("Sensor layout changed".into());
        }
        write!(
            writer,
            "{unix},{},{:.3}",
            now.duration_since(start).as_millis(),
            span as f64 / 1000.
        )
        .map_err(io_err)?;
        for v in &values {
            write!(writer, ",").map_err(io_err)?;
            if let Some(value) = v.filter(|n| n.is_finite()) {
                write!(writer, "{value:.3}").map_err(io_err)?;
            }
        }
        writeln!(writer).map_err(io_err)?;
        writer.flush().map_err(io_err)?;
        if !progress(now.duration_since(start).as_secs(), &values) {
            break;
        }
        due += INTERVAL;
        if due < Instant::now() {
            due = Instant::now() + INTERVAL;
        }
        if due >= end {
            break;
        }
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        if Instant::now() >= end {
            break;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Probe;
    impl Sensors for Probe {
        fn columns(&self) -> Vec<String> {
            vec!["fan,RPM".into(), "=bad".into(), "VRM\"C".into()]
        }
        fn read(&mut self, v: &mut Vec<Option<f64>>) {
            v.extend([Some(0.), None, Some(56.5)]);
        }
    }
    #[test]
    fn markers_apply_only_to_the_next_sample() {
        let pending = Arc::new(AtomicU32::new(0));
        let mut recorder = Marked(Probe, pending.clone());
        assert_eq!(recorder.columns().last().unwrap(), "burst_marker");
        pending.fetch_add(1, Ordering::Relaxed);
        let mut values = vec![];
        for expected in [1., 0.] {
            values.clear();
            recorder.read(&mut values);
            assert_eq!(values.len(), recorder.columns().len());
            assert_eq!(values.last(), Some(&Some(expected)));
        }
    }
    #[test]
    fn stable_csv_with_missing_and_zero() {
        let mut bytes = vec![];
        capture(&mut Probe, &mut bytes, 0, |_, _| true).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("\"fan,RPM\",\"'=bad\",\"VRM\"\"C\""));
        assert!(text.ends_with(",0.000,,56.500\n"));
    }
    #[test]
    fn reject_invalid_duration_and_path_before_access() {
        for args in [["0", "test.csv"], ["86401", "test.csv"], ["5", "test.exe"]] {
            assert!(run(vec!["--record".into(), args[0].into(), args[1].into()]).is_err());
        }
    }
}
