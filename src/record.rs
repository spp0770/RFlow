//! Finite, read-only capture. Never starts the control protocol or applies a profile.
use crate::worker::Result;
use std::{
    ffi::OsString,
    fs::OpenOptions,
    io::{self, BufWriter, Write},
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub const INTERVAL: Duration = Duration::from_millis(250);
pub trait Sensors {
    fn columns(&self) -> Vec<String>;
    fn read(&mut self, values: &mut Vec<Option<f64>>);
}

pub fn write_header(mut writer: impl Write, names: &[String]) -> Result<()> {
    if names.is_empty() {
        return Err("No readable sensors".into());
    }

    let io_err = |e: io::Error| e.to_string();
    write!(writer, "unix_ms,elapsed_ms,scan_ms").map_err(io_err)?;
    for name in names {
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

    Ok(())
}
pub fn write_row(
    mut writer: impl Write,
    unix: u128,
    elapsed: u128,
    span: u128,
    values: &[Option<f64>],
) -> Result<()> {
    let io_err = |e: io::Error| e.to_string();
    write!(writer, "{unix},{},{:.3}", elapsed, span as f64 / 1000.).map_err(io_err)?;
    for v in values {
        write!(writer, ",").map_err(io_err)?;
        if let Some(value) = v.filter(|n| n.is_finite()) {
            write!(writer, "{value:.3}").map_err(io_err)?;
        }
    }
    writeln!(writer).map_err(io_err)?;
    writer.flush().map_err(io_err)?;

    Ok(())
}
pub fn discover(gpu_only: bool) -> Result<impl Sensors> {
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
    write_header(&mut writer, &names)?;
    let mut values = Vec::with_capacity(names.len());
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
        write_row(
            &mut writer,
            unix,
            now.duration_since(start).as_millis(),
            span,
            &values,
        )?;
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
