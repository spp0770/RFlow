//! Shared read-only input for the dashboard and one-shot sensor diagnostics.
use crate::{
    units::{Unit, label},
    worker::Result,
};
use std::io::{self, Write};

pub trait Sensors {
    fn columns(&self) -> Vec<String>;
    fn read(&mut self, values: &mut Vec<Option<f64>>);
}

pub fn discover(gpu_only: bool) -> Result<impl Sensors> {
    #[cfg(windows)]
    {
        crate::pawn::sensors(gpu_only)
    }
    #[cfg(target_os = "linux")]
    {
        // Linux exposes all readable inputs to the desktop user via hwmon.
        let _ = gpu_only;
        crate::hwmon::sensors(std::path::Path::new("/sys/class/hwmon"))
    }
}

pub fn list() -> Result<()> {
    snapshot(&mut discover(false)?, io::stdout().lock())
}

fn snapshot(reader: &mut impl Sensors, mut out: impl Write) -> Result<()> {
    let names = reader.columns();
    if names.is_empty() {
        return Err("No readable sensors".into());
    }
    let mut values = Vec::with_capacity(names.len());
    reader.read(&mut values);
    if values.len() != names.len() {
        return Err("Sensor layout changed. Try again.".into());
    }
    for (name, value) in names.iter().zip(values) {
        let reading = match value.filter(|v| v.is_finite()) {
            Some(v) => match Unit::parse(name) {
                Some(unit) => unit.format(v as f32),
                None => v.to_string(),
            },
            None => "Unavailable".into(),
        };
        let name = label(name).replace(char::is_control, " ");
        writeln!(out, "{name}  {reading}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Probe(usize);
    impl Sensors for Probe {
        fn columns(&self) -> Vec<String> {
            [
                "CPU_FAN_RPM",
                "CPU_OPT_RPM",
                "GPU0\ncore_C",
                "GPU0 memory_C",
            ]
            .map(String::from)
            .into()
        }
        fn read(&mut self, values: &mut Vec<Option<f64>>) {
            self.0 += 1;
            values.extend([Some(0.), None, Some(56.5), Some(43.)]);
        }
    }

    #[test]
    fn diagnostics_read_once_and_distinguish_stopped_from_unavailable() {
        let mut reader = Probe(0);
        let mut out = vec![];
        snapshot(&mut reader, &mut out).unwrap();
        assert_eq!(reader.0, 1);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "CPU_FAN  0 RPM\nCPU_OPT  Unavailable\nGPU0 core  56.5°C\nGPU0 memory  43.0°C\n"
        );
    }
}
