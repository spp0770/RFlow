//! Linux canvas. The editor uses the same dimensions, colors and hit zones on both platforms.
use cairo::{Context, FontSlant, FontWeight, LinearGradient};
use std::borrow::Cow;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
pub type Box2 = [f32; 4];
pub type Pos = [f32; 2];
pub const LEFT: i32 = 0;
pub const CENTER: i32 = 1;
pub const RIGHT: i32 = 2;
pub fn inside([x, y, w, h]: Box2, [u, v]: Pos) -> bool {
    x <= u && u <= x + w && y <= v && v <= y + h
}

enum Face {
    Body,
    Bold,
    Display,
}

pub struct Canvas(pub Context);
impl Canvas {
    fn color(&self, n: u32) {
        let part = |shift: u32| f64::from((n >> shift) & 255) / 255.;
        self.0.set_source_rgba(part(16), part(8), part(0), part(24));
    }
    pub fn clear(&self, n: u32) {
        self.color(n);
        let _ = self.0.paint();
    }
    pub fn rect(&self, b: Box2, r: f32, n: u32) {
        let [x, y, w, h] = b.map(f64::from);
        if w <= 0. || h <= 0. {
            return;
        }
        let r = (r as f64).min(w / 2.).min(h / 2.);
        let c = &self.0;
        self.color(n);
        if r <= 0. {
            c.rectangle(x, y, w, h)
        } else {
            for (u, v, a) in [
                (x + r, y + r, PI),
                (x + w - r, y + r, PI + FRAC_PI_2),
                (x + w - r, y + h - r, 0.),
                (x + r, y + h - r, FRAC_PI_2),
            ] {
                c.arc(u, v, r, a, a + FRAC_PI_2);
            }
            c.close_path();
        }
        let _ = c.fill();
    }
    pub fn dot(&self, [x, y]: Pos, r: f32, n: u32) {
        self.color(n);
        self.0.arc(x as f64, y as f64, r as f64, 0., TAU);
        let _ = self.0.fill();
    }
    fn path(&self, points: &[Pos]) {
        for [x, y] in points {
            self.0.line_to(*x as f64, *y as f64);
        }
    }
    pub fn line(&self, points: &[Pos], width: f32, n: u32) {
        self.color(n);
        self.0.set_line_width(width as f64);
        self.0.set_line_join(cairo::LineJoin::Round);
        self.path(points);
        let _ = self.0.stroke();
    }
    pub fn poly(&self, points: &[Pos], color: u32) {
        if points.len() >= 3 {
            self.color(color);
            self.path(points);
            let _ = self.0.fill();
        }
    }
    pub fn mesh(&self, b: Box2, color: u32) {
        let [x, y, w, h] = b.map(f64::from);
        if w < 2. || h < 2. {
            return;
        }
        // A 2 px butt-capped dash draws each square in a single stroke.
        let c = &self.0;
        let _ = c.save();
        self.color(color);
        c.set_line_width(2.);
        c.set_line_cap(cairo::LineCap::Butt);
        c.set_dash(&[2., 5.], 0.);
        let end = x + ((w - 2.) / 7.).floor() * 7. + 2.;
        let mut row = y + 1.;
        while row <= y + h - 1. {
            c.move_to(x, row);
            c.line_to(end, row);
            row += 7.;
        }
        let _ = c.stroke();
        let _ = c.restore();
    }
    pub fn area(&self, points: &[Pos], top: f32, bottom: f32) {
        self.area_tint(points, top, bottom, 0xff97efbc);
    }
    pub fn area_tint(&self, points: &[Pos], top: f32, bottom: f32, color: u32) {
        if points.len() < 3 || top == bottom {
            return;
        }
        let [red, green, blue] =
            [16, 8, 0].map(|shift| f64::from((color >> shift) & 255u32) / 255.);
        let gradient = LinearGradient::new(0., top as f64, 0., bottom as f64);
        gradient.add_color_stop_rgba(0., red, green, blue, 66. / 255.);
        gradient.add_color_stop_rgba(1., red, green, blue, 0.);
        let _ = self.0.set_source(&gradient);
        self.path(points);
        let _ = self.0.fill();
    }
    pub fn head(&self, b: Box2, label: &str, size: f32, color: u32, align: i32) {
        self.label(b, label, size, color, Face::Display, align);
    }
    pub fn text(&self, b: Box2, s: &str, size: f32, n: u32, bold: bool, align: i32) {
        let face = if bold { Face::Bold } else { Face::Body };
        self.label(b, s, size, n, face, align);
    }
    fn label(&self, b: Box2, s: &str, size: f32, n: u32, face: Face, align: i32) {
        let [x, y, w, h] = b.map(f64::from);
        if s.is_empty() || w <= 0. || h <= 0. {
            return;
        }
        let c = &self.0;
        let _ = c.save();
        c.rectangle(x, y, w, h);
        c.clip();
        self.color(n);
        let (family, weight) = match face {
            Face::Body => ("sans-serif", FontWeight::Normal),
            Face::Bold => ("Arial", FontWeight::Bold),
            Face::Display => ("DejaVu Sans", FontWeight::Bold),
        };
        c.select_font_face(family, FontSlant::Normal, weight);
        let mut size = f64::from(size) * 0.94;
        c.set_font_size(size);
        let width = |s: &str| c.text_extents(s).map_or(0., |e| e.x_advance());
        let mut text = if s.contains('\0') {
            Cow::Owned(s.replace('\0', ""))
        } else {
            Cow::Borrowed(s)
        };
        let mut span = width(&text);
        if span > w - 6. {
            size = (size * (w - 6.) / span).max(10.);
            c.set_font_size(size);
            span = width(&text);
            if span > w - 6. {
                // Long sensor labels and filenames can need many characters
                // removed. Measure a logarithmic number of UTF-8 prefixes.
                let (mut lo, mut hi) = (0, text.len());
                while lo < hi {
                    let mid = text.ceil_char_boundary(lo + (hi - lo).div_ceil(2));
                    if width(&text[..mid]) <= w - 21. {
                        lo = mid;
                    } else {
                        hi = text.floor_char_boundary(mid - 1);
                    }
                }
                text = Cow::Owned(format!("{}…", &text[..lo]));
                span = width(&text);
            }
        }
        let start = match align {
            RIGHT => x + w - span - 3.,
            CENTER => x + (w - span) / 2.,
            _ => x + 3.,
        };
        c.move_to(start.round(), (y + h / 2. + size * 0.35).round());
        let _ = c.show_text(&text);
        // Cairo's graphics state does not include the current path. A later
        // arc or line must not start from the end of the last string.
        c.new_path();
        let _ = c.restore();
    }
    pub fn logo(&self, x: f32, y: f32, r: f32, n: u32) {
        self.dot([x, y], 0.18 * r, n);
        for i in 0..6 {
            for j in 0..32 {
                let t = j as f32 * std::f32::consts::TAU / 32.;
                let d = 0.61 + 0.36 * t.cos();
                let a = i as f32 * std::f32::consts::PI / 3. + 0.4 + 0.38 * t.sin() - d * 0.95;
                self.0
                    .line_to((x + d * r * a.cos()) as f64, (y + d * r * a.sin()) as f64);
            }
            let _ = self.0.fill();
        }
    }
}
