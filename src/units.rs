//! Display labels and units for live hardware readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Rpm,
    Celsius,
}
impl Unit {
    pub fn parse(name: &str) -> Option<Self> {
        if name.ends_with("_RPM") || name.ends_with(" RPM") {
            Some(Self::Rpm)
        } else if name.ends_with("_C") || name.ends_with(" C") {
            Some(Self::Celsius)
        } else {
            None
        }
    }
    pub fn format(self, v: f32) -> String {
        if !v.is_finite() {
            return "—".into();
        }
        match self {
            Self::Rpm => format!("{v:.0} RPM"),
            Self::Celsius => format!("{v:.1}°C"),
        }
    }
}
pub fn label(name: &str) -> String {
    let base = ["_RPM", " RPM", "_C", " C"]
        .iter()
        .find_map(|s| name.strip_suffix(s))
        .unwrap_or(name);
    let mut name = base
        .replace("NVIDIA GeForce ", "")
        .replace("AMD Radeon(TM) Graphics", "Radeon")
        .replace("memory_junction", "memory junction")
        .replace("hotspot", "hot spot");
    if name.starts_with("GPU") || !name.contains("FAN") && !name.contains("OPT") {
        name = name.replace('_', " ");
    }
    name
}
