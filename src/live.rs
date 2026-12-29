//! The sensor worker publishes only its newest reading. The UI never waits for a driver.
use crate::{
    identify::{Detector, Risks},
    sensors::{self, Sensors},
    units::Unit,
    worker::Result,
};
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

const INTERVAL: Duration = Duration::from_millis(crate::app::REFRESH_MS as u64);

struct Frame {
    sampled: Instant,
    values: Vec<Option<f64>>,
    usb: Option<String>,
    pump_speed: Option<u32>,
}

#[derive(Default)]
struct Latest {
    names: Option<Vec<String>>,
    frame: Option<Frame>,
    paused: bool,
    pending: usize,
}

struct Source {
    pause: Sender<bool>,
    newest: Arc<Mutex<Latest>>,
    worker: std::thread::JoinHandle<Result<()>>,
}

impl Source {
    fn connect(gpu_only: bool) -> Result<Self> {
        let (pause, commands) = mpsc::channel();
        let newest = Arc::new(Mutex::new(Latest::default()));
        let out = newest.clone();
        let worker = std::thread::Builder::new()
            .name("RFlow sensors".into())
            .spawn(move || stream(&mut sensors::discover(gpu_only)?, commands, &out))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            pause,
            newest,
            worker,
        })
    }
}

fn stream(reader: &mut impl Sensors, rx: Receiver<bool>, latest: &Mutex<Latest>) -> Result<()> {
    let names = reader.columns();
    let count = names.len();
    if count == 0 {
        return Err("No sensor inputs found. Check drivers and permissions.".into());
    }
    let mut usb = crate::usb::Monitor::new();
    latest.lock().map_err(|_| "Sensor stream stopped")?.names = Some(names);
    let mut paused = false;
    let mut due = Instant::now();
    loop {
        // Dropping the sender stops the worker even when minimized.
        let command = if paused {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(due.saturating_duration_since(Instant::now()))
        };
        match command {
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(pause) => {
                paused = pause;
                let mut slot = latest.lock().map_err(|_| "Sensor stream stopped")?;
                slot.paused = paused;
                slot.pending = slot.pending.saturating_sub(1);
                due = Instant::now();
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let mut values = Vec::with_capacity(count);
        reader.read(&mut values);
        if values.len() != count {
            return Err("Sensor layout changed. Rescan to continue.".into());
        }
        let frame = Frame {
            sampled: Instant::now(),
            values,
            usb: usb.status(),
            pump_speed: usb.speed,
        };
        latest.lock().map_err(|_| "Sensor stream stopped")?.frame = Some(frame);
        due += INTERVAL;
        if due < Instant::now() {
            due = Instant::now() + INTERVAL;
        }
    }
}

#[derive(Default)]
pub struct Live {
    source: Option<Source>,
    detector: Detector,
    pub risks: Risks,
    pub names: Vec<String>,
    pub values: Vec<Option<f64>>,
    pub hint: String,
    pub likely_pump: Option<String>,
    pub status: String,
    pub error: String,
    pub gpu_only: bool,
    pub last: Option<Instant>,
}

impl Live {
    /// Count available readings, not devices. A splitter may report one speed.
    pub fn count(&self, unit: Unit) -> usize {
        if self.stale() {
            return 0;
        }
        self.names
            .iter()
            .zip(&self.values)
            .filter(|(name, val)| {
                Unit::parse(name) == Some(unit) && val.is_some_and(f64::is_finite)
            })
            .count()
    }

    pub fn connect(&mut self, gpu_only: bool) {
        *self = Self {
            risks: std::mem::take(&mut self.risks),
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

    pub fn ready(&self) -> bool {
        self.source.is_some() && self.last.is_some() && !self.stale()
    }

    pub fn stale(&self) -> bool {
        self.last
            .is_some_and(|t| t.elapsed() > Duration::from_secs(3))
    }

    pub fn pause(&self, paused: bool) {
        if let Some(source) = &self.source
            && let Ok(mut slot) = source.newest.lock()
        {
            // A fast restore/minimize pair can leave an earlier pause
            // acknowledged while a resume is still queued.
            slot.pending += 1;
            let _ = source.pause.send(paused);
        }
    }

    // Let the final in-flight overview (including any pump veto) reach
    // Live::poll before the minimized dashboard stops waking up.
    pub fn parked(&self) -> bool {
        self.source.as_ref().is_none_or(|s| {
            s.newest
                .try_lock()
                .is_ok_and(|latest| latest.paused && latest.pending == 0 && latest.frame.is_none())
        })
    }

    pub fn shutdown(&mut self) {
        self.source.take();
    }

    pub fn poll(&mut self, link: Option<&crate::link::Link>) {
        let Some(source) = self.source.as_ref() else {
            return;
        };
        if let Ok(mut slot) = source.newest.try_lock() {
            if let Some(names) = slot.names.take() {
                self.detector = Detector::new(&names);
                self.names = names;
            }
            if let Some(frame) = slot.frame.take() {
                self.last = Some(frame.sampled);
                self.values = frame.values;
                if let Some(message) = frame.usb {
                    self.risks.usb = Some(message);
                } else if self.risks.usb.is_some() {
                    self.risks.usb=Some("Earlier USB check was inconclusive. Motherboard fans stay read-only this session.".into());
                }
                self.detector
                    .observe(&self.values, &mut self.risks, link, frame.pump_speed);
                let (hint, pump) = self.detector.guidance();
                self.likely_pump = pump.map(str::to_owned);
                self.hint = if self
                    .names
                    .iter()
                    .any(|n| self.risks.waiting(n) && !self.risks.contains(n))
                {
                    "High or steady speed. Let the PC idle while RFlow rechecks the affected fans."
                        .into()
                } else if pump.is_none()
                    && self
                        .names
                        .iter()
                        .any(|n| Unit::parse(n) == Some(Unit::Rpm) && self.risks.contains(n))
                {
                    "Possible pumps and high-speed fans stay read-only.".into()
                } else {
                    hint
                };
                self.status.clear();
            }
        }
        if source.worker.is_finished() {
            let error = self
                .source
                .take()
                .unwrap()
                .worker
                .join()
                .ok()
                .and_then(|r| r.err())
                .unwrap_or_else(|| "Sensor worker stopped".into());
            *self = Self {
                error,
                risks: std::mem::take(&mut self.risks),
                gpu_only: self.gpu_only,
                ..Self::default()
            };
        }
    }
}
