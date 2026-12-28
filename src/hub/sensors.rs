//! Index the two lists once per scan. Moving and stopped fans stay in
//! place until the next scan even as their RPM changes.
use crate::{
    live::Live,
    units::{Unit, label},
};

pub const GROUPS: [(Unit, &str); 2] = [(Unit::Rpm, "Fans"), (Unit::Celsius, "Temperatures")];
#[derive(Default)]
pub struct SensorIndex {
    pub groups: [Vec<usize>; 2],
    pub labels: Vec<String>,
}
impl SensorIndex {
    pub fn sync(&mut self, live: &Live) {
        if live.values.is_empty() || live.names.is_empty() {
            if !self.labels.is_empty() {
                *self = Self::default();
            }
            return;
        }
        if !self.labels.is_empty() {
            return;
        }
        for (i, name) in live.names.iter().enumerate() {
            self.labels.push(label(name));
            if let Some(k) = GROUPS
                .iter()
                .position(|(u, _)| Some(*u) == Unit::parse(name))
            {
                self.groups[k].push(i);
            }
        }
        self.groups[0].sort_by_key(|&i| {
            !live
                .values
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|speed| speed.is_finite() && speed > 0.)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spinning_fans_first_with_stable_rows_and_only_cooling_data() {
        let mut index = SensorIndex::default();
        let mut live = Live::default();
        live.names = [
            "SYS_FAN1_RPM",
            "CPU_package_C",
            "CPU_FAN_RPM",
            "load_pct",
            "case RPM",
            "GPU C",
        ]
        .map(String::from)
        .to_vec();
        index.sync(&live);
        assert!(index.labels.is_empty());
        live.values = vec![Some(0.), Some(45.), Some(911.), Some(44.), None, Some(50.)];
        index.sync(&live);
        assert_eq!(index.groups, [vec![2, 0, 4], vec![1, 5]]);
        assert_eq!(index.labels[2], "CPU_FAN");
        live.values.fill(Some(1000.));
        index.sync(&live);
        assert_eq!(index.groups[0], [2, 0, 4]);
    }
}
