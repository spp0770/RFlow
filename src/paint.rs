//! Small GDI+ canvas. All handles are owned by one paint and released before returning.
use std::{cell::RefCell, ptr::null_mut};
use windows_sys::{
    Win32::Graphics::{Gdi::*, GdiPlus::*},
    core::w,
};

pub type Box2 = [f32; 4];
pub type Pos = [f32; 2];
pub const LEFT: i32 = StringAlignmentNear;
pub const CENTER: i32 = StringAlignmentCenter;
pub const RIGHT: i32 = StringAlignmentFar;
pub fn inside([x, y, w, h]: Box2, [u, v]: Pos) -> bool {
    x <= u && u <= x + w && y <= v && v <= y + h
}
fn point([x, y]: Pos) -> PointF {
    PointF { X: x, Y: y }
}

// GDI+ reads the slice synchronously. A Pos and a C PointF are both two
// consecutive f32s in x/y order, so no conversion buffer is necessary.
fn points_ptr(points: &[Pos]) -> *const PointF {
    const {
        assert!(size_of::<Pos>() == size_of::<PointF>());
        assert!(align_of::<Pos>() == align_of::<PointF>());
    }
    points.as_ptr().cast()
}

pub struct Canvas {
    g: *mut GpGraphics,
    format: *mut GpStringFormat,
    families: [*mut GpFontFamily; 2],
    fonts: RefCell<Vec<(f32, bool, *mut GpFont)>>,
    utf16: RefCell<Vec<u16>>,
    brush: *mut GpSolidFill,
    pen: *mut GpPen,
    path: *mut GpPath,
}

impl Canvas {
    pub fn render(dc: HDC, width: i32, height: i32, scale: f32, draw: impl FnOnce(&Self)) {
        unsafe {
            let buffer = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, width, height);
            let prev = SelectObject(buffer, bitmap);
            let mut c = Canvas {
                g: null_mut(),
                format: null_mut(),
                families: [null_mut(); 2],
                fonts: RefCell::new(Vec::with_capacity(16)),
                utf16: RefCell::new(Vec::with_capacity(128)),
                brush: null_mut(),
                pen: null_mut(),
                path: null_mut(),
            };
            GdipCreateFromHDC(buffer, &mut c.g);
            GdipScaleWorldTransform(c.g, scale, scale, MatrixOrderPrepend);
            GdipSetSmoothingMode(c.g, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(c.g, TextRenderingHintClearTypeGridFit);
            GdipCreateStringFormat(StringFormatFlagsNoWrap, 0, &mut c.format);
            GdipSetStringFormatLineAlign(c.format, CENTER);
            GdipSetStringFormatTrimming(c.format, StringTrimmingEllipsisCharacter);
            GdipCreateFontFamilyFromName(w!("Segoe UI"), null_mut(), &mut c.families[0]);
            GdipCreateFontFamilyFromName(w!("Segoe UI Semibold"), null_mut(), &mut c.families[1]);
            GdipCreateSolidFill(0, &mut c.brush);
            GdipCreatePen1(0, 1., UnitPixel, &mut c.pen);
            GdipSetPenLineJoin(c.pen, LineJoinRound);
            GdipCreatePath(FillModeWinding, &mut c.path);
            draw(&c);
            GdipDeletePath(c.path);
            GdipDeletePen(c.pen);
            GdipDeleteBrush(c.brush.cast());
            for (_, _, font) in c.fonts.get_mut().drain(..) {
                GdipDeleteFont(font);
            }
            for f in c.families {
                GdipDeleteFontFamily(f);
            }
            GdipDeleteStringFormat(c.format);
            GdipDeleteGraphics(c.g);
            BitBlt(dc, 0, 0, width, height, buffer, 0, 0, SRCCOPY);
            SelectObject(buffer, prev);
            DeleteObject(bitmap);
            DeleteDC(buffer);
        }
    }

    fn fill(&self, color: u32) -> *mut GpBrush {
        unsafe {
            GdipSetSolidFillColor(self.brush, color);
            self.brush.cast()
        }
    }
    fn stroke(&self, width: f32, color: u32) {
        unsafe {
            GdipSetPenColor(self.pen, color);
            GdipSetPenWidth(self.pen, width);
        }
    }
    pub fn clear(&self, color: u32) {
        unsafe {
            GdipGraphicsClear(self.g, color);
        }
    }
    pub fn rect(&self, [x, y, w, h]: Box2, r: f32, color: u32) {
        if w <= 0. || h <= 0. {
            return;
        }
        unsafe {
            let b = self.fill(color);
            if r <= 0. {
                GdipFillRectangle(self.g, b, x, y, w, h);
                return;
            }
            let d = (2. * r).min(w).min(h);
            let path = self.path;
            GdipResetPath(path);
            for (px, py, a) in [
                (x, y, 180.),
                (x + w - d, y, 270.),
                (x + w - d, y + h - d, 0.),
                (x, y + h - d, 90.),
            ] {
                GdipAddPathArc(path, px, py, d, d, a, 90.);
            }
            GdipClosePathFigure(path);
            GdipFillPath(self.g, b, path);
        }
    }
    pub fn dot(&self, [x, y]: Pos, r: f32, color: u32) {
        unsafe {
            GdipFillEllipse(self.g, self.fill(color), x - r, y - r, 2. * r, 2. * r);
        }
    }
    pub fn arc(&self, [x, y]: Pos, r: f32, start: f32, sweep: f32, width: f32, color: u32) {
        if sweep == 0. || r <= 0. || width <= 0. {
            return;
        }
        self.stroke(width, color);
        unsafe {
            GdipSetPenLineCap197819(self.pen, LineCapRound, LineCapRound, DashCapFlat);
            GdipDrawArc(self.g, self.pen, x - r, y - r, 2. * r, 2. * r, start, sweep);
            GdipSetPenLineCap197819(self.pen, LineCapFlat, LineCapFlat, DashCapFlat);
        }
    }
    pub fn line(&self, points: &[Pos], width: f32, color: u32) {
        if points.len() < 2 {
            return;
        }
        self.stroke(width, color);
        unsafe {
            GdipDrawLines(self.g, self.pen, points_ptr(points), points.len() as i32);
        }
    }
    pub fn area(&self, points: &[Pos], top: f32, bottom: f32) {
        self.area_tint(points, top, bottom, 0xff97efbc);
    }
    pub fn area_tint(&self, points: &[Pos], top: f32, bottom: f32, color: u32) {
        if points.len() < 3 || top == bottom {
            return;
        }
        let rgb = color & 0x00ff_ffff;
        unsafe {
            let mut b = null_mut();
            GdipCreateLineBrush(
                &point([0., top]),
                &point([0., bottom]),
                0x4200_0000 | rgb,
                rgb,
                WrapModeTileFlipY,
                &mut b,
            );
            GdipFillPolygon2(self.g, b.cast(), points_ptr(points), points.len() as i32);
            GdipDeleteBrush(b.cast());
        }
    }
    fn font(&self, size: f32, bold: bool) -> *mut GpFont {
        let mut fonts = self.fonts.borrow_mut();
        for &(s, weight, font) in fonts.iter() {
            if s == size && weight == bold {
                return font;
            }
        }
        let mut font = null_mut();
        unsafe {
            GdipCreateFont(
                self.families[bold as usize],
                size,
                FontStyleRegular,
                UnitPixel,
                &mut font,
            );
        }
        if !font.is_null() {
            fonts.push((size, bold, font));
        }
        font
    }
    pub fn text(
        &self,
        [x, y, w, h]: Box2,
        text: &str,
        size: f32,
        color: u32,
        bold: bool,
        align: i32,
    ) {
        if text.is_empty() || w <= 0. || h <= 0. {
            return;
        }
        let f = self.font(size, bold);
        if f.is_null() {
            return;
        }
        let mut utf = self.utf16.borrow_mut();
        utf.clear();
        utf.extend(text.encode_utf16());
        unsafe {
            GdipSetStringFormatAlign(self.format, align);
            let rect = RectF {
                X: x,
                Y: y,
                Width: w,
                Height: h,
            };
            GdipDrawString(
                self.g,
                utf.as_ptr(),
                utf.len() as i32,
                f,
                &rect,
                self.format,
                self.fill(color),
            );
        }
    }
    pub fn logo(&self, x: f32, y: f32, r: f32, color: u32) {
        self.dot([x, y], 0.18 * r, color);
        let b = self.fill(color);
        for i in 0..6 {
            let pts: [PointF; 32] = std::array::from_fn(|j| {
                let phi = j as f32 * std::f32::consts::TAU / 32.;
                let dist = 0.61 + 0.36 * phi.cos();
                let a = i as f32 * std::f32::consts::PI / 3. + 0.4 + 0.38 * phi.sin() - dist * 0.95;
                point([x + dist * r * a.cos(), y + dist * r * a.sin()])
            });
            unsafe {
                GdipFillPolygon2(self.g, b, pts.as_ptr(), pts.len() as i32);
            }
        }
    }
}
