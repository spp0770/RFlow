//! A curve number is a preference, never authority to control a device.
//! The guide and sign-in controller use temporary curves over the saved layout.
use crate::{
    link::{Link, Scan},
    profile,
    worker::MAX_FANS,
};
use rflow::{Controller, Curve};
use serde::{Deserialize, Serialize};
use std::io;

// Apply the same point-by-point floor as the editor before interpolating.
// The floor can change mid-session when a calibration loses stability.
pub(crate) fn tick_curve(
    controller: &mut Controller,
    curve: Curve,
    minimum: u8,
    raw: f32,
    dt: f32,
    margin: i32,
) -> Result<rflow::Reading, &'static str> {
    // Raising points must never make an invalid source curve acceptable.
    let curve = if curve.points[0][1] < minimum && curve.valid() {
        curve.bounded(minimum)
    } else {
        curve
    };
    controller.tick_with_margin(&curve, raw, dt, margin)
}

// A board curve can include the hottest reporting GPU. Graphics fan
// channels always contribute their own temperature independently.
// Older layouts and protected selections had a single "gaming" boolean.
#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize)]
#[serde(transparent)]
pub struct Sources([bool; MAX_FANS]);

impl<'de> Deserialize<'de> for Sources {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Stored {
            Legacy(bool),
            PerCurve([bool; MAX_FANS]),
        }
        Ok(Self(match Stored::deserialize(d)? {
            Stored::Legacy(on) => [on; MAX_FANS],
            Stored::PerCurve(flags) => flags,
        }))
    }
}

impl Sources {
    pub fn hotter(self, slot: usize) -> bool {
        self.0[slot]
    }
    pub fn set(&mut self, slot: usize, hotter: bool) {
        self.0[slot] = hotter;
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layout {
    curves: [Curve; MAX_FANS],
    assignments: Vec<(String, usize)>,
    #[serde(alias = "gaming")]
    sources: Sources,
}
impl Layout {
    fn initial(cpu: Curve) -> Self {
        let mut curves = [Curve::preset(1); MAX_FANS];
        curves[0] = cpu;
        Self {
            curves,
            assignments: vec![],
            sources: Sources::default(),
        }
    }
    fn valid(&self) -> bool {
        self.curves.iter().all(Curve::valid)
            && self.assignments.len() <= 32
            && self
                .assignments
                .iter()
                .all(|(name, slot)| !name.is_empty() && name.len() <= 512 && *slot < MAX_FANS)
    }
    fn load() -> Option<Self> {
        let path = profile::path().ok()?.with_file_name("groups.json");
        if std::fs::metadata(&path).ok()?.len() > 65536 {
            return None;
        }
        let stored: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        stored.valid().then_some(stored)
    }
    fn remember(&mut self, link: &Link) {
        for t in &link.targets {
            if !t.fan.gpu {
                self.sources.set(t.group, link.sources.hotter(t.group));
            }
            self.assignments.retain(|(n, _)| n != &t.fan.name);
            if self.assignments.len() >= 32 {
                self.assignments.remove(0);
            }
            self.assignments.push((t.fan.name.clone(), t.group));
        }
    }
}

#[derive(Clone)]
pub struct Groups {
    pub picks: Vec<(usize, usize)>,
    pub menu: Option<usize>,
    pub focus: usize,
    pub sources: Sources,
    approved: [Option<Curve>; MAX_FANS],
    working: [Option<Curve>; MAX_FANS],
    layout: Layout,
    saved: Layout,
    pub controllers: [Controller; MAX_FANS],
}
impl Groups {
    pub fn new(cpu: Curve) -> Self {
        let layout = Layout::load().unwrap_or_else(|| Layout::initial(cpu));
        Self::from_layout(layout)
    }

    fn from_layout(layout: Layout) -> Self {
        Self {
            picks: vec![],
            menu: None,
            focus: 0,
            sources: layout.sources,
            approved: [None; MAX_FANS],
            working: [None; MAX_FANS],
            saved: layout.clone(),
            layout,
            controllers: Default::default(),
        }
    }
    pub fn begin(&mut self, profile: Curve) {
        self.reset();
        if self.saved.assignments.is_empty() {
            self.layout.curves[0] = profile;
            self.saved.curves[0] = profile
        }
    }
    pub fn reset(&mut self) {
        self.picks.clear();
        self.approved.fill(None);
        self.working.fill(None);
        self.menu = None;
        self.focus = 0;
        self.sources = self.saved.sources;
        self.layout = self.saved.clone();
        self.controllers = Default::default();
    }
    pub fn missing_gpu(&self, scan: &Scan) -> bool {
        !scan.has_gpu_temp()
            && self
                .picks
                .iter()
                .any(|&(id, slot)| !scan.fans[id].gpu && self.sources.hotter(slot))
    }
    pub fn set_source(&mut self, scan: &Scan, id: usize, hotter: bool) {
        if let Some(slot) = self.group(id)
            && !scan.fans[id].gpu
            && (!hotter || scan.has_gpu_temp())
        {
            self.sources.set(slot, hotter);
        }
    }
    pub fn has_import(&self) -> bool {
        self.working.iter().any(Option::is_some)
    }
    pub fn group(&self, id: usize) -> Option<usize> {
        self.picks.iter().find(|p| p.0 == id).map(|p| p.1)
    }
    pub fn toggle(&mut self, scan: &Scan, id: usize) {
        if let Some(i) = self.picks.iter().position(|p| p.0 == id) {
            self.picks.remove(i);
            if self.picks.is_empty() && self.has_import() {
                self.reset();
            }
            return;
        }
        let f = &scan.fans[id];
        // A monitor-only selection remains a standalone preview. It can never
        // be mixed into an armable batch.
        if !f.writable() && self.picks.iter().any(|p| scan.fans[p.0].writable()) {
            return;
        }
        if !f.writable()
            || crate::link::legacy()
            || self.picks.iter().any(|p| !scan.fans[p.0].writable())
        {
            self.reset()
        }
        if self.picks.len() >= MAX_FANS {
            return;
        }
        let group = self
            .saved
            .assignments
            .iter()
            .find(|(name, _)| name == &f.name)
            .map(|p| p.1)
            .unwrap_or_else(|| {
                if f.gpu {
                    1
                } else if f.name.contains("SYS_FAN") || f.name.contains("CHA_FAN") {
                    2
                } else {
                    0
                }
            });
        self.picks.push((id, group));
    }
    pub fn select(&mut self, slot: usize) {
        if slot < MAX_FANS
            && let Some(id) = self.menu.take()
            && let Some(p) = self.picks.iter_mut().find(|p| p.0 == id)
        {
            p.1 = slot;
        }
    }
    #[cfg(windows)]
    pub(crate) fn saved_matches(&self, link: &Link) -> bool {
        link.targets.iter().all(|t| {
            self.saved.curves[t.group] == self.curve(t.group)
                && (t.fan.gpu || self.saved.sources.hotter(t.group) == link.sources.hotter(t.group))
                && self
                    .saved
                    .assignments
                    .iter()
                    .any(|(name, group)| name == &t.fan.name && *group == t.group)
        })
    }

    pub(crate) fn snapshot(&self, link: &Link) -> io::Result<Layout> {
        let mut layout = self.layout.clone();
        for t in &link.targets {
            layout.curves[t.group] = self.curve(t.group).bounded(link.group_minimum(t.group));
        }
        layout.remember(link);
        if !layout.valid() {
            return Err(io::Error::other("Invalid curve assignments"));
        }
        Ok(layout)
    }
    pub(crate) fn accept(&mut self, layout: Layout, slots: impl IntoIterator<Item = usize>) {
        // A startup or guide override takes precedence over layout.curves.
        // Keep it in sync with the actual saved points after a floor change.
        // Imported groups omitted from this session are not part of this save.
        for slot in slots {
            if self.working[slot].is_some() {
                self.working[slot] = Some(layout.curves[slot]);
                self.approved[slot] = self.working[slot];
            }
        }
        self.layout = layout;
        self.saved = self.layout.clone();
    }
    pub fn save(&mut self, link: &Link) -> io::Result<()> {
        let layout = self.snapshot(link)?;
        profile::write_json(&profile::path()?.with_file_name("groups.json"), &layout)?;
        self.accept(layout, link.targets.iter().map(|t| t.group));
        Ok(())
    }
    pub fn dirty(&self) -> bool {
        self.layout.curves != self.saved.curves || self.working != self.approved
    }
    pub fn revert(&mut self) {
        self.working = self.approved;
        self.layout = self.saved.clone();
    }
    pub fn use_approved(&mut self, slot: usize, curve: Curve) {
        self.approved[slot] = Some(curve);
        self.working[slot] = Some(curve);
    }
    pub fn curve(&self, slot: usize) -> Curve {
        self.working[slot].unwrap_or(self.layout.curves[slot])
    }
    pub fn edit(&mut self, slot: usize) -> &mut Curve {
        self.working[slot]
            .as_mut()
            .unwrap_or(&mut self.layout.curves[slot])
    }
    // A saved NVIDIA curve can be reassigned to a different device. Raise
    // the preview points to the new floor before showing or sending them.
    pub fn constrain(&mut self, link: &Link) {
        for t in &link.targets {
            let min = t.minimum();
            for point in &mut self.edit(t.group).points {
                point[1] = point[1].max(min);
            }
        }
    }
    pub fn takeover(&mut self) {
        self.controllers = std::array::from_fn(|_| Controller::takeover())
    }
    pub fn tick(&mut self, link: &mut Link, dt: f32) -> Result<(), String> {
        self.tick_live(link, dt, &[None; MAX_FANS])
    }

    pub fn tick_live(
        &mut self,
        link: &mut Link,
        dt: f32,
        edits: &[Option<Curve>; MAX_FANS],
    ) -> Result<(), String> {
        let mut max = [0f32; MAX_FANS];
        let mut margin = [i32::MAX; MAX_FANS];
        let mut minimum = [0; MAX_FANS];
        for t in &link.targets {
            minimum[t.group] = minimum[t.group].max(t.minimum());
            max[t.group] = max[t.group].max(t.sample.raw);
            margin[t.group] = margin[t.group].min(t.sample.margin());
        }
        for (i, raw) in max.into_iter().enumerate() {
            if raw > 0. {
                let curve = edits[i].unwrap_or_else(|| self.curve(i));
                tick_curve(
                    &mut self.controllers[i],
                    curve,
                    minimum[i],
                    raw,
                    dt,
                    margin[i],
                )?;
            }
        }
        let mut duties = [0.; MAX_FANS];
        for (i, t) in link.targets.iter().enumerate() {
            duties[i] = self.controllers[t.group]
                .reading
                .duty
                .max(f32::from(minimum[t.group]));
        }
        link.request_batch(&duties[..link.targets.len()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepting_a_raised_floor_updates_only_saved_overrides() {
        let mut low = Curve::preset(0);
        low.points[0][1] = 30;
        let mut old = Layout::initial(Curve::preset(1));
        old.assignments.push(("Previous fan".into(), 3));
        let mut groups = Groups::from_layout(old.clone());
        groups.use_approved(2, low);
        groups.use_approved(3, Curve::preset(0));
        *groups.edit(3) = Curve::preset(2);
        let raised = low.bounded(40);
        let mut next = old;
        next.curves[2] = raised;
        groups.accept(next, [0, 2, 2]);
        assert_eq!(groups.curve(2), raised);
        assert_eq!(groups.working[0], None);
        assert_eq!(groups.curve(3), Curve::preset(2));
        assert!(groups.dirty());
        groups.revert();
        assert_eq!(groups.curve(2), raised);
        assert_eq!(groups.curve(3), Curve::preset(0));
        assert!(!groups.dirty());
    }

    #[test]
    fn raised_floor_matches_editor_before_interpolation() {
        let mut curve = Curve::preset(1);
        curve.points = [[30, 30], [50, 60], [62, 65], [71, 72], [78, 85], [87, 100]];
        let mut ctl = Controller::default();
        let read = |ctl: &mut Controller, min| tick_curve(ctl, curve, min, 40., 0.75, 43_000);
        assert_eq!(read(&mut ctl, 30).unwrap().duty, 45.);
        assert_eq!(read(&mut ctl, 40).unwrap().duty, 50.);
        assert_eq!(
            read(&mut ctl, 40).unwrap().duty,
            curve.bounded(40).duty_at(40.)
        );
        curve.points[0][1] = 0;
        assert!(tick_curve(&mut ctl, curve, 40, 40., 0.75, 43_000).is_err());
    }

    #[test]
    fn old_global_selection_migrates_to_independent_curve_sources() {
        let layout = Layout::initial(Curve::preset(0));
        for original in [true, false] {
            let mut raw = serde_json::to_value(&layout).unwrap();
            raw.as_object_mut().unwrap().remove("sources");
            raw["gaming"] = original.into();
            let mut migrated: Layout = serde_json::from_value(raw.clone()).unwrap();
            migrated.sources.set(2, !original);
            let stored = serde_json::to_value(&migrated).unwrap();
            assert!(stored.get("gaming").is_none());
            let saved: Layout = serde_json::from_value(stored.clone()).unwrap();
            for slot in 0..MAX_FANS {
                assert_eq!(saved.sources.hotter(slot), original ^ (slot == 2));
            }
            raw["sources"] = stored["sources"].clone();
            assert!(serde_json::from_value::<Layout>(raw).is_err());
            assert!(serde_json::from_str::<Sources>("[true,false]").is_err());
        }
    }

    #[test]
    fn saved_layout_is_bounded_and_never_arms_or_selects_a_fan() {
        let mut layout = Layout::initial(Curve::preset(0));
        layout.assignments.push(("GPU 1 / fan 1".into(), 7));
        let raw = serde_json::to_string(&layout).unwrap();
        let mut copy: Layout = serde_json::from_str(&raw).unwrap();
        assert!(copy == layout && copy.valid());
        copy.assignments[0].1 = MAX_FANS;
        assert!(!copy.valid());
        copy.assignments.clear();
        copy.curves[2].points[0][1] = 0;
        assert!(!copy.valid());
        let malicious = raw.replace("{", "{\"armed\":true,");
        assert!(serde_json::from_str::<Layout>(&malicious).is_err());
    }
    #[test]
    #[cfg(windows)]
    #[ignore = "Uses the offline Rust mock worker"]
    fn cpu_case_and_gpu_groups_keep_state_and_restore_together() {
        use crate::app::{Action, App, Modal};
        use std::{
            path::Path,
            thread::sleep,
            time::{Duration, Instant},
        };
        let mock = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
        let mut a = App::new();
        let original = a.profiles;
        a.start_scan(mock);
        let start = Instant::now();
        let step = |a: &mut App| {
            assert!(start.elapsed() < Duration::from_secs(8));
            sleep(Duration::from_millis(20));
            a.tick();
            assert!(a.modal != Modal::Error, "{}", a.message);
        };
        while !a.scan.as_ref().unwrap().ready {
            step(&mut a)
        }
        for id in [0, 2, 3, 4] {
            a.action(Action::Fan(id));
        }
        a.action(Action::Page(1));
        a.action(Action::Fan(5));
        assert_eq!(a.groups.picks.len(), 4);
        assert!(a.groups.group(5).is_none());
        for (i, k) in [(0, 0), (2, 1), (3, 1), (4, 2)] {
            a.action(Action::GroupMenu(i));
            a.action(Action::Assign(k));
        }
        a.action(Action::Source(0, false));
        a.action(Action::Monitor);
        assert!(a.link.is_some());
        a.action(Action::Confirm);
        assert!(a.modal == Modal::None);
        a.action(Action::Focus(1));
        a.action(Action::Preset(2));
        a.action(Action::Focus(2));
        assert_eq!(a.curve(), Curve::preset(2));
        a.action(Action::Focus(3));
        a.action(Action::Preset(0));
        while a.link.as_ref().unwrap().reads < crate::worker::READS {
            step(&mut a)
        }
        assert_eq!(a.groups.controllers[0].reading.raw, 53.);
        assert_eq!(a.groups.controllers[1].reading.raw, 67.);
        assert_eq!(a.groups.controllers[2].reading.raw, 67.);
        assert!(a.groups.controllers[1].reading.duty > a.groups.controllers[2].reading.duty);
        let mut layout = Layout::initial(a.curve());
        layout.remember(a.link.as_ref().unwrap());
        assert_eq!(layout.assignments.len(), 4);
        a.action(Action::Confirm);
        assert!(a.modal == Modal::Arm);
        a.action(Action::Arm);
        assert!(a.active() && !a.resumable());
        assert!(a.update_blocker().is_some());
        for _ in 0..6 {
            step(&mut a)
        }
        let targets = &a.link.as_ref().unwrap().targets;
        assert!(targets.iter().all(|t| t.sample.applied >= 40));
        assert_eq!(targets[1].sample.applied, targets[2].sample.applied);
        a.action(Action::Focus(2));
        a.action(Action::Preset(0));
        assert_eq!(a.curve(), Curve::preset(0));
        assert_eq!(a.groups.curve(1), Curve::preset(0));
        assert_eq!(a.rpm, 2850);
        a.action(Action::Disconnect);
        assert!(a.link.is_none() && !a.active() && a.modal == Modal::None);
        assert_eq!(a.profiles, original);
        assert!(a.groups.picks.is_empty());
    }
}
