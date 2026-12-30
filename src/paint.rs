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

#[derive(Clone, Copy, PartialEq)]
enum Face {
    Body,
    Bold,
    Display,
}

pub struct Canvas {
    g: *mut GpGraphics,
    format: *mut GpStringFormat,
    families: [*mut GpFontFamily; 3],
    fonts: RefCell<Vec<(f32, Face, *mut GpFont)>>,
    utf16: RefCell<Vec<u16>>,
    brush: *mut GpSolidFill,
    pen: *mut GpPen,
    path: *mut GpPath,
}

impl Canvas {
    pub fn render(
        dc: HDC,
        width: i32,
        height: i32,
        layout: crate::layout::Layout,
        draw: impl FnOnce(&Self),
    ) {
        if dc.is_null() || width <= 0 || height <= 0 {
            return;
        }
        unsafe {
            let buffer = CreateCompatibleDC(dc);
            let bitmap = if buffer.is_null() {
                null_mut()
            } else {
                CreateCompatibleBitmap(dc, width, height)
            };
            let prev = if bitmap.is_null() {
                null_mut()
            } else {
                SelectObject(buffer, bitmap)
            };
            // If a large back buffer doesn't fit, draw into the paint DC.
            let surface = if prev.is_null() { dc } else { buffer };
            let mut graphics = null_mut();
            GdipCreateFromHDC(surface, &mut graphics);
            if !graphics.is_null() {
                GdipTranslateWorldTransform(
                    graphics,
                    layout.origin[0],
                    layout.origin[1],
                    MatrixOrderPrepend,
                );
                GdipScaleWorldTransform(graphics, layout.scale, layout.scale, MatrixOrderPrepend);
                Self::draw(graphics, draw);
                GdipDeleteGraphics(graphics);
                if !prev.is_null() {
                    BitBlt(dc, 0, 0, width, height, buffer, 0, 0, SRCCOPY);
                }
            }
            if !prev.is_null() {
                SelectObject(buffer, prev);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !buffer.is_null() {
                DeleteDC(buffer);
            }
        }
    }

    fn draw(graphics: *mut GpGraphics, draw: impl FnOnce(&Self)) {
        unsafe {
            let mut c = Canvas {
                g: graphics,
                format: null_mut(),
                families: [null_mut(); 3],
                fonts: RefCell::new(Vec::with_capacity(16)),
                utf16: RefCell::new(Vec::with_capacity(128)),
                brush: null_mut(),
                pen: null_mut(),
                path: null_mut(),
            };
            GdipSetSmoothingMode(c.g, SmoothingModeAntiAlias);
            GdipSetTextRenderingHint(c.g, TextRenderingHintClearTypeGridFit);
            GdipCreateStringFormat(StringFormatFlagsNoWrap, 0, &mut c.format);
            GdipSetStringFormatLineAlign(c.format, CENTER);
            GdipSetStringFormatTrimming(c.format, StringTrimmingEllipsisCharacter);
            for (family, name) in
                c.families
                    .iter_mut()
                    .zip([w!("Segoe UI"), w!("Arial"), w!("Arial Black")])
            {
                GdipCreateFontFamilyFromName(name, null_mut(), family);
            }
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
                if !f.is_null() {
                    GdipDeleteFontFamily(f);
                }
            }
            GdipDeleteStringFormat(c.format);
        }
    }

    pub fn placed(&self, [x, y]: Pos, scale: f32, draw: impl FnOnce()) {
        unsafe {
            let mut state = 0;
            if GdipSaveGraphics(self.g, &mut state) != 0 {
                return;
            }
            GdipTranslateWorldTransform(self.g, x, y, MatrixOrderPrepend);
            GdipScaleWorldTransform(self.g, scale, scale, MatrixOrderPrepend);
            draw();
            GdipRestoreGraphics(self.g, state);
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
    pub fn line(&self, points: &[Pos], width: f32, color: u32) {
        if points.len() < 2 {
            return;
        }
        self.stroke(width, color);
        unsafe {
            GdipDrawLines(self.g, self.pen, points_ptr(points), points.len() as i32);
        }
    }
    pub fn poly(&self, points: &[Pos], color: u32) {
        if points.len() >= 3 {
            unsafe {
                GdipFillPolygon2(
                    self.g,
                    self.fill(color),
                    points_ptr(points),
                    points.len() as i32,
                );
            }
        }
    }
    pub fn mesh(&self, [x, y, w, h]: Box2, color: u32) {
        if w < 2. || h < 2. {
            return;
        }
        let cols = ((w - 2.) / 7.) as usize + 1;
        let rows = ((h - 2.) / 7.) as usize + 1;
        // Keep the scratch space bounded even for a full-window field.
        let brush = self.fill(color);
        let mut batch = [RectF::default(); 128];
        let mut count = 0;
        for row in 0..rows {
            for col in 0..cols {
                batch[count] = RectF {
                    X: x + 7. * col as f32,
                    Y: y + 7. * row as f32,
                    Width: 2.,
                    Height: 2.,
                };
                count += 1;
                if count == batch.len() {
                    unsafe {
                        GdipFillRectangles(self.g, brush, batch.as_ptr(), count as i32);
                    }
                    count = 0;
                }
            }
        }
        if count > 0 {
            unsafe {
                GdipFillRectangles(self.g, brush, batch.as_ptr(), count as i32);
            }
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
    fn font(&self, size: f32, face: Face) -> *mut GpFont {
        let fonts = self.fonts.borrow();
        for &(s, weight, font) in fonts.iter() {
            if s == size && weight == face {
                return font;
            }
        }
        drop(fonts);
        let mut font = null_mut();
        let family = self.families[face as usize];
        if !family.is_null() {
            // Arial Black has a separate regular face.
            let style = if face == Face::Bold {
                FontStyleBold
            } else {
                FontStyleRegular
            };
            unsafe {
                GdipCreateFont(family, size, style, UnitPixel, &mut font);
            }
        }
        if !font.is_null() {
            self.fonts.borrow_mut().push((size, face, font));
        } else {
            return match face {
                Face::Display => self.font(size, Face::Bold),
                Face::Bold => self.font(size, Face::Body),
                Face::Body => null_mut(),
            };
        }
        font
    }
    pub fn head(&self, b: Box2, label: &str, size: f32, color: u32, align: i32) {
        self.label(b, label, size, color, Face::Display, align);
    }
    pub fn text(&self, b: Box2, text: &str, size: f32, color: u32, bold: bool, align: i32) {
        let face = if bold { Face::Bold } else { Face::Body };
        self.label(b, text, size, color, face, align);
    }
    fn label(&self, [x, y, w, h]: Box2, text: &str, size: f32, color: u32, face: Face, align: i32) {
        if text.is_empty() || w <= 0. || h <= 0. {
            return;
        }
        let f = self.font(size, face);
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
}
