//! Small GDI+ canvas. All handles are owned by one paint and released before returning.
use std::ptr::null_mut;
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

pub struct Canvas {
    g: *mut GpGraphics,
    format: *mut GpStringFormat,
    families: [*mut GpFontFamily; 2],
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
            draw(&c);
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

    fn fill(&self, color: u32, op: impl FnOnce(*mut GpBrush)) {
        unsafe {
            let mut brush = null_mut();
            GdipCreateSolidFill(color, &mut brush);
            op(brush.cast());
            GdipDeleteBrush(brush.cast());
        }
    }
    pub fn clear(&self, color: u32) {
        unsafe {
            GdipGraphicsClear(self.g, color);
        }
    }
    pub fn rect(&self, [x, y, w, h]: Box2, r: f32, color: u32) {
        self.fill(color, |b| unsafe {
            if r == 0. {
                GdipFillRectangle(self.g, b, x, y, w, h);
                return;
            }
            let d = 2. * r;
            let mut path = null_mut();
            GdipCreatePath(FillModeWinding, &mut path);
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
            GdipDeletePath(path);
        });
    }
    pub fn dot(&self, [x, y]: Pos, r: f32, color: u32) {
        self.fill(color, |b| unsafe {
            GdipFillEllipse(self.g, b, x - r, y - r, 2. * r, 2. * r);
        });
    }
    pub fn line(&self, points: &[Pos], width: f32, color: u32) {
        if points.len() < 2 {
            return;
        }
        let pts: Vec<_> = points.iter().copied().map(point).collect();
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(color, width, UnitPixel, &mut pen);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawLines(self.g, pen, pts.as_ptr(), pts.len() as i32);
            GdipDeletePen(pen);
        }
    }
    pub fn area(&self, points: &[Pos], top: f32, bottom: f32) {
        let pts: Vec<_> = points.iter().copied().map(point).collect();
        unsafe {
            let mut b = null_mut();
            GdipCreateLineBrush(
                &point([0., top]),
                &point([0., bottom]),
                0x505ae5bc,
                0x065ae5bc,
                WrapModeTileFlipY,
                &mut b,
            );
            GdipFillPolygon2(self.g, b.cast(), pts.as_ptr(), pts.len() as i32);
            GdipDeleteBrush(b.cast());
        }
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
        let utf: Vec<_> = text.encode_utf16().collect();
        self.fill(color, |b| unsafe {
            let mut f = null_mut();
            GdipCreateFont(
                self.families[bold as usize],
                size,
                FontStyleRegular,
                UnitPixel,
                &mut f,
            );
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
                b,
            );
            GdipDeleteFont(f);
        });
    }
    pub fn logo(&self, x: f32, y: f32, r: f32, color: u32) {
        self.dot([x, y], 0.18 * r, color);
        for i in 0..6 {
            let mut pts = Vec::new();
            for j in 0..32 {
                let phi = j as f32 * std::f32::consts::TAU / 32.;
                let dist = 0.61 + 0.36 * phi.cos();
                let a = i as f32 * std::f32::consts::PI / 3. + 0.4 + 0.38 * phi.sin() - dist * 0.95;
                pts.push(point([x + dist * r * a.cos(), y + dist * r * a.sin()]));
            }
            self.fill(color, |b| unsafe {
                GdipFillPolygon2(self.g, b, pts.as_ptr(), pts.len() as i32);
            });
        }
    }
}
