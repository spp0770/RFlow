//! Geometry for the native menus. Coordinates are in the same logical
//! space as the hit targets. No bitmap assets, background clock or GPU.
use super::*;

type Layer = (u32, &'static [Pos]);
include!(concat!(env!("OUT_DIR"), "/brand.rs"));

#[test]
fn icon_blades_and_hub_are_centered_in_the_tile() {
    // The launcher, tray and dashboard all use this 64 × 64 artwork.
    // The original swept blades have asymmetric tips. Center the rotation
    // axis, not the bounding box, and leave room for every tip at 16 px.
    let [_, a, b, c, hub] = RFLOW else {
        panic!("Expected a three-blade emblem")
    };
    assert_eq!(a.1.len(), b.1.len());
    assert_eq!(b.1.len(), c.1.len());
    for axis in 0..2 {
        for ((u, v), w) in a.1.iter().zip(b.1).zip(c.1) {
            let center = (u[axis] + v[axis] + w[axis]) / 3.;
            assert!((center - 32.).abs() < 0.1);
            for p in [u, v, w] {
                assert!((3.0..=61.0).contains(&p[axis]));
            }
        }
        let center = hub.1.iter().map(|p| p[axis]).sum::<f32>() / hub.1.len() as f32;
        assert!((center - 32.).abs() < 0.1);
    }
}

impl Canvas {
    fn artwork(&self, layers: &[Layer], x: f32, y: f32, scale: f32) {
        let mut points = [[0.; 2]; 16];
        for &(ink, shape) in layers {
            let path = &mut points[..shape.len()];
            for (p, &[u, v]) in path.iter_mut().zip(shape) {
                *p = [x + u * scale, y + v * scale];
            }
            self.poly(path, ink);
        }
    }

    pub(super) fn emblem(&self, [x, y]: Pos, size: f32) {
        self.artwork(RFLOW, x - size * 0.5, y - size * 0.5, size / 64.);
    }

    // Keep the title in exactly the same position on every screen.
    pub(super) fn masthead(&self, end: f32) {
        self.emblem([56., 37.], 56.);
        self.artwork(WORDMARK, 94., 19., 1.);
        if end >= 390. {
            self.flow([319., 10., end - 319., 53.]);
        }
    }

    pub(super) fn cut(&self, [x, y, w, h]: Box2, cut: f32, color: u32) {
        let s = cut.min(w).min(h);
        self.poly(
            &[
                [x, y],
                [x + w - s, y],
                [x + w, y + s],
                [x + w, y + h],
                [x, y + h],
            ],
            color,
        );
    }

    pub(super) fn tab(&self, [x, y, w, h]: Box2, color: u32) {
        let s = (h * 0.26).min(10.).min(w * 0.2).round();
        self.poly(
            &[
                [x, y],
                [x + w - 3. * s, y],
                [x + w - 2. * s, y + s],
                [x + w, y + s],
                [x + w, y + h],
                [x, y + h],
            ],
            color,
        );
    }

    pub(super) fn frame(&self, [x, y, w, h]: Box2, color: u32) {
        for (u, v, dx, dy) in [
            (x, y, 1., 1.),
            (x + w, y, -1., 1.),
            (x, y + h, 1., -1.),
            (x + w, y + h, -1., -1.),
        ] {
            self.line(&[[u + 7. * dx, v], [u, v], [u, v + 7. * dy]], 1.7, color);
        }
    }

    pub(super) fn kicker(&self, [x, y, w, h]: Box2, label: &str, color: u32) {
        self.rect([x, y + (h * 0.5).floor() - 4., 8., 8.], 0., color);
        self.text([x + 12., y, w - 12., h], label, 12., color, true, LEFT);
    }

    pub(super) fn pointer(&self, [x, y]: Pos, h: f32, col: u32) {
        self.poly(
            &[
                [x, y],
                [x + h * 0.50, y],
                [x + h * 0.68, y + h * 0.32],
                [x + h * 0.68, y + h * 0.68],
                [x + h * 0.50, y + h],
                [x, y + h],
            ],
            col,
        );
    }

    // Vanes drawn from one swept profile. The inset facet keeps the
    // direction legible without any animation, including on small screens.
    pub(super) fn rotor(&self, [x, y]: Pos, r: f32, ink: u32) {
        const BLADE: [Pos; 9] = [
            [0.17, -0.23],
            [0.44, -0.63],
            [0.61, -0.75],
            [0.81, -0.55],
            [0.93, -0.31],
            [0.72, -0.33],
            [0.45, -0.22],
            [0.28, -0.01],
            [0.17, -0.05],
        ];
        if r > 14. {
            self.dot([x, y], r * 1.03, BG);
        }
        for i in 0..7 {
            let (s, c) = (std::f32::consts::TAU * i as f32 / 7.).sin_cos();
            let p = BLADE.map(|[u, v]| [x + r * (u * c - v * s), y + r * (u * s + v * c)]);
            self.poly(&p, ink);
            if r > 14. {
                self.poly(&[p[0], p[2], p[5], p[6], p[7]], 0x37090f21);
            }
        }
        if r <= 14. {
            self.dot([x, y], r * 0.18, ink);
            return;
        }
        self.dot([x, y], r * 0.3, BG);
        self.dot([x, y], r * 0.245, FG);
        self.dot([x, y], r * 0.133, BG);
    }

    // Three foreshortened ducts linked by an angular bundle of streamlines.
    // The lines fold toward a shared vanishing point along the header.
    pub(super) fn flow(&self, [x, y, w, h]: Box2) {
        let at = |u: f32, v: f32| [x + u * w, y + (0.5 + v * 0.5) * h];
        let band = |k: f32| {
            [
                at(0., 0.46 * k + 0.32),
                at(0.06, 0.46 * k + 0.32),
                at(0.12, 0.78 * k),
                at(0.22, 0.78 * k),
                at(0.27, 0.48 * k + 0.12),
                at(0.39, 0.32 * k + 0.12),
                at(0.46, 0.44 * k - 0.18),
                at(0.55, 0.44 * k - 0.18),
                at(0.60, 0.28 * k + 0.05),
                at(0.80, 0.15 * k + 0.10),
                at(0.93, 0.12 * k - 0.10),
                at(1., 0.12 * k - 0.10),
            ]
        };
        for k in [-0.88, -0.70, -0.36, -0.27, 0.22, 0.33, 0.66, 0.88] {
            self.line(&band(k), 1., 0xff454e63);
        }
        self.line(&band(0.), 1.4, 0xff73b398);
        for (u, v, size) in [(0.16, 0., 0.50), (0.5, -0.18, 0.30), (0.76, 0.09, 0.14)] {
            let [cx, cy] = at(u, v);
            let ring = |shift: f32, scale: f32| {
                let t = h * size * scale;
                [
                    [-0.36, -0.55],
                    [-0.14, -1.],
                    [0.14, -1.],
                    [0.36, -0.55],
                    [0.36, 0.55],
                    [0.14, 1.],
                    [-0.14, 1.],
                    [-0.36, 0.55],
                    [-0.36, -0.55],
                ]
                .map(|[a, b]| [cx + a * t + shift, cy + b * t])
            };
            let edge = ring(0., 1.);
            let back = ring(h * size * 0.33, 0.97);
            // Solid near faces and an open bore make the direction clear.
            for j in [0, 1, 2, 3, 4, 5] {
                self.poly(
                    &[edge[j], back[j], back[j + 1], edge[j + 1]],
                    if j == 2 || j == 4 {
                        0xff495568
                    } else {
                        0xff2e3749
                    },
                );
            }
            self.line(&back, 1., 0xff586272);
            self.line(&edge, 1.35, 0xff818da0);
            self.line(&ring(0., 0.83), 1., 0xff485768);
            for j in [1, 3, 4, 6] {
                self.line(&[edge[j], back[j]], 1., 0xff606c7b);
            }
            self.line(&edge[2..4], 2., MINT);
        }
    }
}
