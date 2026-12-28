//! Only the fan editor and current readings share this navigation state.
pub mod sensors;
use crate::live::Live;

pub const LIVE_ROWS: usize = 10;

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
}
impl Hub {
    pub fn init(&mut self, gpu_only: bool) {
        self.pages = [0; 2];
        self.sensors = Default::default();
        self.live.connect(gpu_only);
    }
    pub fn nav(&mut self, command: Nav) {
        match command {
            Nav::Tab(tab) => self.tab = tab,
            Nav::Rescan => self.init(self.live.gpu_only),
            Nav::LivePage(group, page) => {
                if let Some(channels) = self.sensors.groups.get(group)
                    && page < channels.len().div_ceil(LIVE_ROWS)
                {
                    self.pages[group] = page;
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
        hub.sensors.groups[1] = (0..LIVE_ROWS + 1).collect();
        hub.nav(Nav::LivePage(1, 1));
        hub.nav(Nav::LivePage(0, 1));
        hub.nav(Nav::LivePage(1, 2));
        hub.nav(Nav::LivePage(9, 3));
        assert_eq!(hub.pages, [0, 1]);
        hub.nav(Nav::Tab(Tab::Curves));
        assert_eq!(hub.pages, [0, 1]);
    }
}
