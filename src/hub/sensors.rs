//! Build this index once on the first reading after each scan. A stopped
//! fan stays in place, so rows never move under a user's pointer.
use crate::{live::Live, logs::Unit};

pub const GROUPS: [(Unit, &str); 3] = [
    (Unit::Rpm, "Fans"),
    (Unit::Celsius, "Temperatures"),
    (Unit::Percent, "Activity"),
];

#[derive(Default)]
pub struct SensorIndex {
    pub groups: [Vec<usize>; 3],
    pub featured: [Option<usize>; 3],
    indexed: bool,
}
impl SensorIndex {
    pub fn sync(&mut self, live: &Live) {
        let Some(row) = live.history.back().filter(|_| !live.names.is_empty()) else {
            if self.indexed {
                *self = Self::default();
            }
            return;
        };
        if self.indexed {
            return;
        }
        self.indexed = true;
        for (i, n) in live.names.iter().enumerate() {
            if let Some(unit) = Unit::parse(n)
                && let Some(k) = GROUPS.iter().position(|(u, _)| *u == unit)
            {
                self.groups[k].push(i);
            }
        }
        self.groups[0].sort_by_key(|&i| !spinning(row, i));
        self.featured = highlights(&live.names, row);
    }
}
fn spinning(row: &[Option<f64>], i: usize) -> bool {
    row.get(i)
        .is_some_and(|v| v.is_some_and(|speed| speed.is_finite() && speed > 0.))
}

// Prefer package and GPU core sensors, then fill empty slots with other
// available channels. Sensor names stay visible even for unfamiliar hardware.
fn highlights(names: &[String], reading: &[Option<f64>]) -> [Option<usize>; 3] {
    let mut chosen = [None; 3];
    let mut best = [0u8; 3];
    for (i, name) in names.iter().enumerate() {
        let Some(unit) = Unit::parse(name) else {
            continue;
        };
        let key = name.to_ascii_lowercase();
        let (slot, score) = match unit {
            Unit::Rpm => (
                0,
                if key == "cpu_fan_rpm" || key.contains("cpu fan") {
                    4
                } else if key.contains("cpu") {
                    2
                } else {
                    1
                },
            ),
            Unit::Celsius
                if ["gpu", "amdgpu", "nvidia", "radeon", "nouveau"]
                    .iter()
                    .any(|k| key.contains(k)) =>
            {
                let core = key.contains("core") || key.contains("edge");
                let discrete = !key.contains("radeon(tm) graphics");
                (2, 1 + 2 * u8::from(core) + u8::from(discrete))
            }
            Unit::Celsius => (
                1,
                if ["package", "tctl", "tdie"].iter().any(|k| key.contains(k)) {
                    4
                } else if key.contains("cpu") || key.contains("coretemp") {
                    3
                } else {
                    1
                },
            ),
            Unit::Percent => continue,
        };
        // Prefer a reporting, spinning fan over a labeled empty header.
        let score = score
            + if unit == Unit::Rpm && spinning(reading, i) {
                8
            } else {
                0
            };
        if score > best[slot] {
            chosen[slot] = Some(i);
            best[slot] = score;
        }
    }
    for j in 0..3 {
        if chosen[j].is_none() {
            chosen[j] = names
                .iter()
                .enumerate()
                .position(|(idx, n)| Unit::parse(n).is_some() && !chosen.contains(&Some(idx)));
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stopped_channels_stay_visible_and_rows_dont_jump() {
        let mut live = Live::default();
        live.names = [
            "CPU_FAN_RPM",
            "CPU_package_C",
            "SYS_FAN1_RPM",
            "GPU1 AMD Radeon(TM) Graphics core_C",
            "GPU2 NVIDIA GeForce RTX 3080 core_C",
            "GPU2 fan 2_RPM",
            "CPU_busy_pct",
        ]
        .map(str::to_string)
        .to_vec();
        live.history.push_back(vec![
            Some(0.),
            Some(45.),
            Some(810.),
            Some(36.),
            Some(58.),
            Some(420.),
            None,
        ]);
        let mut index = SensorIndex::default();
        index.sync(&live);
        assert_eq!(index.featured, [Some(2), Some(1), Some(4)]);
        assert_eq!(index.groups, [vec![2, 5, 0], vec![1, 3, 4], vec![6]]);
        live.history.push_back(vec![Some(1000.); 7]);
        index.sync(&live);
        assert_eq!(index.groups[0], [2, 5, 0]);
        index.sync(&Live::default());
        assert!(index.groups.iter().all(Vec::is_empty));
    }
    #[test]
    fn unknown_and_sparse_sensor_layouts_do_not_duplicate_cards() {
        assert_eq!(highlights(&[], &[]), [None; 3]);
        assert_eq!(
            highlights(&["temp1 C".into(), "load_pct".into()], &[]),
            [Some(1), Some(0), None]
        );
    }
}
