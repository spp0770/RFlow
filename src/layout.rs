//! A single coordinate system for the software canvas, pointer and editor.
//! Window dimensions are client pixels. Layout dimensions are logical units.
use crate::paint::{Box2, Pos};

pub const WIDTH: f32 = 1040.;
pub const HEIGHT: f32 = 754.;
const STACK_WIDTH: f32 = 704.;
pub const STACK_HEIGHT: f32 = 1040.;

pub fn initial_size(w: u32, h: u32, dpi: f32) -> (u32, u32) {
    let scale = dpi.min(w as f32 / WIDTH).min(h as f32 / HEIGHT);
    (
        (WIDTH * scale).round() as u32,
        (HEIGHT * scale).round() as u32,
    )
}

pub fn minimum_size(w: u32, h: u32, dpi: f32) -> (u32, u32) {
    (
        w.min((480. * dpi).round() as u32),
        h.min((380. * dpi).round() as u32),
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub origin: Pos,
    pub stacked: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self::new(WIDTH as u32, HEIGHT as u32)
    }
}

impl Layout {
    pub fn new(w: u32, h: u32) -> Self {
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        let stacked = w < h;
        let (base_w, base_h) = if stacked {
            (STACK_WIDTH, STACK_HEIGHT)
        } else {
            (WIDTH, HEIGHT)
        };
        let scale = (w / base_w).min(h / base_h);
        // Keep controls together on extreme ultrawide or portrait displays.
        let width = (w / scale).clamp(base_w, 2100.);
        let height = (h / scale).clamp(base_h, 1580.);
        let origin = [(w - width * scale) * 0.5, (h - height * scale) * 0.5];
        Self {
            width,
            height,
            scale,
            origin,
            stacked,
        }
    }

    pub fn pointer(self, x: f32, y: f32) -> Pos {
        [
            (x - self.origin[0]) / self.scale,
            (y - self.origin[1]) / self.scale,
        ]
    }

    pub fn plot(self) -> Box2 {
        let (right, below) = if self.stacked {
            (52., 544.)
        } else {
            (408., 211.)
        };
        [
            99.,
            294.,
            self.width - 99. - right,
            self.height - 294. - below,
        ]
    }

    pub fn xy(self, temp: f32, duty: f32, minimum: u8) -> Pos {
        let [x, y, w, h] = self.plot();
        [
            x + (temp - 30.) / 70. * w,
            y + (100. - duty) / f32::from(100 - minimum) * h,
        ]
    }

    pub fn slider(self, i: usize) -> [f32; 3] {
        if self.stacked {
            let stride = (self.width - 56.) / 2.;
            [
                52. + (i % 2) as f32 * stride,
                self.height - 352. + (i / 2) as f32 * 78.,
                stride - 48.,
            ]
        } else {
            [self.width - 330., 293. + i as f32 * 76., 266.]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn available_area_and_extreme_aspects() {
        assert_eq!(initial_size(1900, 1000, 1.), (1040, 754));
        assert_eq!(initial_size(2000, 1600, 1.5), (1560, 1131));
        assert_eq!(minimum_size(375, 300, 2.), (375, 300));
        for (w, h) in [
            (0, 0),
            (480, 380),
            (512, 930),
            (1920, 1080),
            (1050, 1051),
            (960, 960),
            (3840, 600),
            (600, 3840),
        ] {
            let l = Layout::new(w, h);
            assert!(l.scale.is_finite() && l.scale > 0.);
            assert!(
                l.width * l.scale <= w.max(1) as f32 + 0.01
                    && l.height * l.scale <= h.max(1) as f32 + 0.01
            );
            let [x, y, pw, ph] = l.plot();
            assert!(pw > 450. && ph > 180.);
            let p = l.pointer(
                (x + pw) * l.scale + l.origin[0],
                (y + ph) * l.scale + l.origin[1],
            );
            assert!((p[0] - x - pw).abs() < 0.01 && (p[1] - y - ph).abs() < 0.01);
            for i in 0..4 {
                let [sx, sy, sw] = l.slider(i);
                assert!(sx >= x + pw || sy >= y + ph);
                assert!(sx + sw < l.width && sy < l.height);
            }
        }
    }
}
