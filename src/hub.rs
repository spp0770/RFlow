//! Only the fan editor and current readings share this navigation state.
pub mod sensors;
use crate::{layout::Layout, live::Live};

/// Drawing and navigation must agree on how many readings fit on a page.
pub struct SensorGrid {
    pub rows: usize,
    pub width: f32,
    pub footer: f32,
    step: [f32; 2],
}

impl SensorGrid {
    const TOP: f32 = 196.;
    pub const HEADER: f32 = 47.;
    pub const ROW: f32 = 42.;

    fn new(layout: Layout) -> Self {
        let footer = layout.height - 71.;
        let span = footer - Self::TOP;
        let width = layout.width - 64.;
        let (width, height, step) = if layout.stacked {
            (width, span / 2., [0., span / 2.])
        } else {
            let column = (width - 24.) / 2.;
            (column, span, [column + 24., 0.])
        };
        let rows = ((height - Self::HEADER - 12.) / Self::ROW) as usize;
        Self {
            rows: rows.max(1),
            width,
            footer,
            step,
        }
    }

    pub fn origin(&self, group: usize) -> [f32; 2] {
        [
            32. + group as f32 * self.step[0],
            Self::TOP + group as f32 * self.step[1],
        ]
    }
}

impl Default for SensorGrid {
    fn default() -> Self {
        Self::new(Layout::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Tab {
    #[default]
    Curves,
    Live,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nav {
    Tab(Tab),
    Rescan,
    LivePage(usize, usize),
}

#[derive(Default)]
pub struct Hub {
    pub tab: Tab,
    pub live: Live,
    pub sensors: sensors::SensorIndex,
    pub pages: [usize; 2],
    pub grid: SensorGrid,
    // Keep an item visible through a series of resizes. Repeatedly rounding
    // the old page to the next page size would drift toward page one.
    anchors: [usize; 2],
}
impl Hub {
    pub fn resize(&mut self, layout: Layout) {
        self.grid = SensorGrid::new(layout);
        for (i, channels) in self.sensors.groups.iter().enumerate() {
            let anchor = self.anchors[i].min(channels.len().saturating_sub(1));
            self.pages[i] = anchor / self.grid.rows;
        }
    }

    pub fn init(&mut self, gpu_only: bool) {
        self.pages = [0; 2];
        self.anchors = [0; 2];
        self.sensors = Default::default();
        self.live.connect(gpu_only);
    }
    pub fn nav(&mut self, command: Nav) {
        match command {
            Nav::Tab(tab) => self.tab = tab,
            Nav::Rescan => self.init(self.live.gpu_only),
            Nav::LivePage(group, page) => {
                if let Some(channels) = self.sensors.groups.get(group)
                    && page < channels.len().div_ceil(self.grid.rows)
                {
                    self.pages[group] = page;
                    self.anchors[group] = page * self.grid.rows;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_first_and_sensor_lists_page_independently() {
        let mut hub = Hub::default();
        assert_eq!(hub.tab, Tab::Curves);
        hub.nav(Nav::Tab(Tab::Live));
        hub.sensors.groups[1] = (0..hub.grid.rows + 1).collect();
        hub.nav(Nav::LivePage(1, 1));
        hub.nav(Nav::LivePage(0, 1));
        hub.nav(Nav::LivePage(1, 2));
        hub.nav(Nav::LivePage(9, 3));
        assert_eq!(hub.pages, [0, 1]);
        hub.nav(Nav::Tab(Tab::Curves));
        assert_eq!(hub.pages, [0, 1]);
    }

    #[test]
    fn resizes_keep_both_page_anchors_visible_and_respect_the_footer() {
        let mut hub = Hub::default();
        assert_eq!(hub.grid.rows, 10);
        assert_eq!(hub.grid.origin(1), [532., 196.]);
        assert_eq!(hub.grid.width, 476.);
        hub.sensors.groups = [(0..41).collect(), (0..26).collect()];
        hub.nav(Nav::LivePage(0, 4));
        hub.nav(Nav::LivePage(1, 2));
        for (width, height) in [
            (704, 1040),
            (704, 2000),
            (1920, 1080),
            (950, 950),
            (1040, 754),
        ] {
            let layout = Layout::new(width, height);
            hub.resize(layout);
            let grid = &hub.grid;
            let [x, y] = grid.origin(1);
            assert!((x + grid.width - (layout.width - 32.)).abs() < 0.01);
            let used = SensorGrid::HEADER + grid.rows as f32 * SensorGrid::ROW;
            assert!(y + used <= grid.footer);
            if layout.stacked {
                assert!(grid.origin(0)[1] + used <= y);
                assert_eq!(x, 32.);
            }
            assert_eq!(hub.pages, [40 / grid.rows, 20 / grid.rows]);
        }
        assert_eq!(hub.pages, [4, 2]);
    }

    #[test]
    fn pagination_uses_the_visible_row_count() {
        let mut hub = Hub::default();
        hub.sensors.groups[0] = (0..10).collect();
        hub.resize(Layout::new(704, 1040));
        hub.nav(Nav::LivePage(0, 1));
        assert_eq!(hub.pages, [1, 0]);
        hub.resize(Layout::default());
        assert_eq!(hub.pages, [0, 0]);
        hub.resize(Layout::new(704, 1040));
        assert_eq!(hub.pages, [1, 0]);
        hub.nav(Nav::LivePage(0, 0));
        assert_eq!(hub.pages, [0, 0]);
    }
}
