use std::{
    io::{BufRead, BufReader, Write},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

pub fn adapter() -> PathBuf {
    std::env::current_exe()
        .unwrap()
        .with_file_name("hardware")
        .join("RFlow.Adapter.exe")
}

#[derive(Debug)]
pub struct Sample {
    pub raw: f32,
    pub rpm: u32,
    pub applied: u8,
}

fn parse(line: &str) -> Result<Sample, String> {
    if let Some(reason) = line.strip_prefix("ERROR ") {
        return Err(reason.to_owned());
    }
    let mut fields = line.split_whitespace();
    let raw = fields
        .nth(1)
        .and_then(|v| v.parse().ok())
        .unwrap_or(f32::NAN);
    let rpm = fields.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let applied = fields.next().and_then(|v| v.parse().ok()).unwrap_or(255);
    if line.starts_with("S ")
        && (10.0..=115.0).contains(&raw)
        && (150..=10000).contains(&rpm)
        && (applied == 0 || (40..=100).contains(&applied))
        && fields.next().is_none()
    {
        Ok(Sample { raw, rpm, applied })
    } else {
        Err("Invalid sensor response".into())
    }
}

pub struct Link {
    _child: Child,
    input: ChildStdin,
    output: Receiver<String>,
    sent: Instant,
    pub reads: usize,
    pub armed: bool,
    expecting_write: bool,
}

impl Link {
    pub fn open(header: usize) -> Result<Self, String> {
        Self::spawn(header, adapter())
    }

    pub(crate) fn spawn(header: usize, path: PathBuf) -> Result<Self, String> {
        let mut child = Command::new(&path)
            .current_dir(path.parent().unwrap())
            .arg(header.to_string())
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut input = child.stdin.take().unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, output) = mpsc::sync_channel(4);
        std::thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        writeln!(input, "READ").map_err(|e| e.to_string())?;
        Ok(Self {
            _child: child,
            input,
            output,
            sent: Instant::now(),
            reads: 0,
            armed: false,
            expecting_write: false,
        })
    }

    pub fn poll(&mut self) -> Result<Option<Sample>, String> {
        let limit = if self.reads == 0 { 15. } else { 2. };
        if self.sent.elapsed().as_secs_f32() > limit {
            return Err("Hardware sample timed out".into());
        }
        match self.output.try_recv() {
            Ok(line) => {
                let s = parse(&line)?;
                if (s.applied > 0) != self.expecting_write {
                    return Err("Unexpected control state".into());
                }
                self.reads += 1;
                Ok(Some(s))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(_) => Err("Hardware adapter disconnected".into()),
        }
    }

    pub fn request(&mut self, duty: f32) -> Result<(), String> {
        let result = if self.armed {
            if self.reads < 3 || !(40.0..=100.0).contains(&duty) {
                return Err("Unsafe control request".into());
            }
            writeln!(self.input, "SET {:.0}", duty)
        } else {
            writeln!(self.input, "READ")
        };
        result.map_err(|e| e.to_string())?;
        self.expecting_write = self.armed;
        self.sent = Instant::now();
        Ok(())
    }

    pub fn stop(mut self) -> Result<(), String> {
        let _ = writeln!(self.input, "STOP");
        drop(self.input);
        if !self.armed {
            return Ok(());
        }
        // Never kill an adapter which could still be restoring the board.
        let end = Instant::now() + Duration::from_secs(3);
        while let Ok(line) = self
            .output
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            if line == "DONE" {
                return Ok(());
            }
            parse(&line)?;
        }
        Err("Restore unverified. Check fan speed and reboot if necessary.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Build.ps1 compiles the mock .NET adapter first"]
    fn pipe_roundtrip() {
        let exe = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/RFlow.Adapter.Tests.exe");
        let mut link = Link::spawn(0, exe).unwrap();
        for expected in [0, 0, 0, 100, 51] {
            let sample = loop {
                if let Some(value) = link.poll().unwrap() {
                    break value;
                }
                std::thread::sleep(Duration::from_millis(10));
            };
            assert_eq!(sample.applied, expected);
            assert_eq!(sample.rpm, 900);
            if link.reads == 3 {
                link.armed = true
            }
            if link.reads < 5 {
                link.request(51.).unwrap();
            }
        }
        link.stop().unwrap();
    }

    #[test]
    fn rejects_bad_telemetry() {
        for line in [
            "S NaN 750 42",
            "S 51 0 42",
            "S 55 720 30",
            "S 72 990 0 junk",
            "DONE",
            "ERROR Fault",
        ] {
            assert!(parse(line).is_err());
        }
        assert_eq!(parse("S 53.5 1460 42").unwrap().applied, 42);
        assert_eq!(parse("S 53.5 1460 0").unwrap().rpm, 1460);
    }
}
