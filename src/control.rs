//! An active session has one owner. UI refresh, drawing, and the tray never
//! clock an established control loop. The child still enforces its watchdog.
use crate::{
    groups::{Groups, tick_curve},
    link::{Link, Sample},
    worker::{MAX_FANS, Result},
};
use rflow::{Controller, Curve, Reading};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const PERIOD: Duration = Duration::from_millis(750);
pub const FAILED: &str = "Fan control thread stopped. Check cooling.";
struct Frame {
    samples: [(Sample, bool); MAX_FANS],
    readings: [Reading; MAX_FANS],
    reads: usize,
}
type Edits = [Option<Curve>; MAX_FANS];
#[derive(Default)]
struct Exchange {
    calibrate: u8,
    frame: Option<Frame>,
    edits: Option<Edits>,
}
type Latest = Arc<Mutex<Exchange>>;
pub type Wake = Arc<dyn Fn() + Send + Sync>;

// An idle window needs just one notification, after the hardware worker
// has finished restoring control. Mark completion before posting the event:
// the event loop may see it before the thread's JoinHandle is signalled.
struct Completion {
    done: Arc<AtomicBool>,
    wake: Option<Wake>,
}
impl Drop for Completion {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

pub struct Session {
    cancel: Sender<()>,
    latest: Latest,
    done: Arc<AtomicBool>,
    worker: JoinHandle<(Option<String>, Result<()>)>,
}
struct Drive {
    link: Link,
    groups: Groups,
    ctl: Controller,
    curve: Curve,
    last: Instant,
    #[cfg(windows)]
    guard: Option<crate::startup::Guard>,
}

impl Session {
    pub fn start(
        link: &mut Link,
        groups: &Groups,
        ctl: &Controller,
        curve: Curve,
        last: Instant,
        wake: Option<Wake>,
        #[cfg(windows)] guard: Option<crate::startup::Guard>,
    ) -> Result<Self> {
        let (cancel, rx) = mpsc::channel();
        let latest = Latest::default();
        let publish = latest.clone();
        let done = Arc::new(AtomicBool::new(false));
        let completion = Completion {
            done: done.clone(),
            wake,
        };
        // Allocate the thread first. If spawning fails the caller still owns
        // the connection and can explicitly request firmware restoration.
        let (start, init) = mpsc::sync_channel::<Box<Drive>>(1);
        let worker = thread::Builder::new()
            .name("RFlow control".into())
            .spawn(move || {
                let _completion = completion;
                let Ok(mut drive) = init.recv() else {
                    return (None, Err(FAILED.into()));
                };
                let mut fault = drive.run(rx, &publish).err();
                let restored = drive.link.close(&mut fault);
                (fault, restored)
            })
            .map_err(|e| e.to_string())?;
        let drive = Drive {
            link: link.detach(),
            groups: groups.clone(),
            ctl: ctl.clone(),
            curve,
            last,
            #[cfg(windows)]
            guard,
        };
        start.send(Box::new(drive)).map_err(|_| FAILED)?;
        Ok(Self {
            cancel,
            latest,
            done,
            worker,
        })
    }

    // A drag replaces one small snapshot. Only existing curve slots cross
    // this boundary, never fan identities, group assignments or permissions.
    pub fn edit(&self, link: &Link, groups: &Groups, curve: Curve) {
        let mut edits = [None; MAX_FANS];
        if link.grouped() {
            for target in &link.targets {
                edits[target.group] = Some(groups.curve(target.group));
            }
        } else {
            edits[0] = Some(curve);
        }
        if let Ok(mut slot) = self.latest.lock() {
            slot.edits = Some(edits);
        }
    }

    pub fn ended(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
    pub fn calibrate(&self, mask: u8) {
        if let Ok(mut slot) = self.latest.lock() {
            slot.calibrate = mask;
        }
    }
    pub fn poll(&self, link: &mut Link, groups: &mut Groups, ctl: &mut Controller) -> Result<bool> {
        let Some(frame) = self.latest.lock().map_err(|_| FAILED)?.frame.take() else {
            return if self.ended() {
                Err(FAILED.into())
            } else {
                Ok(false)
            };
        };
        link.reads = frame.reads;
        for (target, (sample, waiting)) in link.targets.iter_mut().zip(frame.samples) {
            target.sample = sample;
            target.waiting = waiting;
        }
        if link.grouped() {
            for (controller, reading) in groups.controllers.iter_mut().zip(frame.readings) {
                controller.reading = reading;
            }
        } else {
            ctl.reading = frame.readings[0];
        }
        if self.ended() {
            Err(FAILED.into())
        } else {
            Ok(true)
        }
    }

    pub fn finish(self) -> (Option<String>, Result<()>) {
        let _ = self.cancel.send(());
        self.worker.join().unwrap_or_else(|_| {
            (
                Some(FAILED.into()),
                Err("Firmware restoration unverified.".into()),
            )
        })
    }
}
impl Drive {
    fn run(&mut self, cancel: Receiver<()>, latest: &Latest) -> Result<()> {
        let mut live = [None; MAX_FANS];
        loop {
            let due = self.last + PERIOD;
            let sample = loop {
                // Waking for cancellation never needs a dashboard paint or
                // another sample. No new request is sent on a missed reply.
                let now = Instant::now();
                let wait = if now < due {
                    due - now
                } else {
                    Duration::from_millis(10)
                };
                if !matches!(cancel.recv_timeout(wait), Err(RecvTimeoutError::Timeout)) {
                    return Ok(());
                }
                if let Some(sample) = self.link.poll()? {
                    break sample;
                }
            };
            let now = Instant::now();
            let dt = now.duration_since(self.last).as_secs_f32();
            if dt > 2. {
                return Err(crate::link::SAMPLE_TIMEOUT.into());
            }
            self.last = now;
            // Only already-verified guards reach this thread. Keep checking
            // the live outputs against the approved plan on every sample,
            // even if the UI sleeps or is temporarily unresponsive.
            #[cfg(windows)]
            if let Some(guard) = &mut self.guard {
                if self.link.automatic {
                    guard.update_set(&mut self.link, &mut self.groups)?;
                } else {
                    guard.update(&mut self.link, &sample, self.curve, &mut self.ctl)?;
                }
            }
            let mut frame = Frame {
                samples: Default::default(),
                readings: Default::default(),
                reads: self.link.reads,
            };
            for (out, t) in frame.samples.iter_mut().zip(&self.link.targets) {
                *out = (t.sample, t.waiting);
            }
            // The guard continues checking the original authority above.
            // Overlay transient edits only after it accepts this sample.
            if let Ok(mut slot) = latest.try_lock() {
                self.link.calibrate = slot.calibrate;
                if let Some(edits) = slot.edits.take() {
                    live = edits;
                }
            }
            if self.link.grouped() {
                self.groups.tick_live(&mut self.link, dt, &live)?;
                for (out, ctl) in frame.readings.iter_mut().zip(&self.groups.controllers) {
                    *out = ctl.reading;
                }
            } else {
                let curve = live[0].unwrap_or(self.curve);
                let minimum = self.link.targets[0].minimum();
                let reading = tick_curve(
                    &mut self.ctl,
                    curve,
                    minimum,
                    sample.raw,
                    dt,
                    sample.margin(),
                )?;
                #[cfg(windows)]
                let minimum = if self.guard.is_some() {
                    minimum.max(42)
                } else {
                    minimum
                };
                self.link.request(reading.duty.max(f32::from(minimum)))?;
                frame.readings[0] = reading;
            }
            // Only keep the newest snapshot. A blocked window cannot fill
            // a queue or prevent the next thermal check.
            if let Ok(mut slot) = latest.try_lock() {
                slot.frame = Some(frame);
            }
        }
    }
}
