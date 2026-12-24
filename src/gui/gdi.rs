//! Minimal GDI+ drawing canvas. Everything is rendered into a 32-bit ARGB
//! bitmap, then blitted to the window DC, which gives us flicker-free paint
//! and an exact PNG export of the same pixels for documentation/screenshots.

use super::theme::map_color;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Once;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, DeleteDC, DeleteObject, SelectObject, HBITMAP, HDC, HGDIOBJ,
    SRCCOPY,
};
use windows::Win32::Graphics::GdiPlus::*;

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}
pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}
pub fn alpha(color: u32, a: u8) -> u32 {
    (color & 0x00FF_FFFF) | ((a as u32) << 24)
}
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |sh: u32| -> u32 {
        let x = ((a >> sh) & 0xFF) as f32;
        let y = ((b >> sh) & 0xFF) as f32;
        (x + (y - x) * t) as u32
    };
    (0xFF00_0000) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

fn rounded_radius(w: f32, h: f32, r: f32) -> f32 {
    r.min(w / 2.0).min(h / 2.0).max(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontKind {
    Sans,
    Num,
}

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}
impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    fn gdip(self) -> PointF {
        PointF {
            X: self.x,
            Y: self.y,
        }
    }
}

static STARTUP: Once = Once::new();
static mut TOKEN: usize = 0;

fn startup() {
    STARTUP.call_once(|| unsafe {
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        let mut token = 0usize;
        let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        TOKEN = token;
    });
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

const PNG_ENCODER: windows::core::GUID =
    windows::core::GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);

pub struct Canvas {
    /// Logical width in DIPs; drawing APIs and layout use this coordinate space.
    pub w: i32,
    pub h: i32,
    /// Actual pixel dimensions of the backing bitmap.
    px_w: i32,
    px_h: i32,
    pub scale: f32,
    bmp: *mut GpBitmap,
    g: *mut GpGraphics,
    fmt: *mut GpStringFormat,
    fam_sans: *mut GpFontFamily,
    fam_num: *mut GpFontFamily,
    fonts: HashMap<(i32, bool, u8), *mut GpFont>,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        Self::new_scaled(w, h, 1.0)
    }

    /// Create a logical canvas rendered at `scale` physical pixels per DIP.
    /// All drawing calls stay in familiar layout coordinates while GDI+ maps
    /// them into a native-resolution bitmap, keeping text and strokes crisp on
    /// 125%/150%/200% Windows displays instead of bitmap-scaling a small window.
    pub fn new_scaled(w: i32, h: i32, scale: f32) -> Option<Self> {
        startup();
        let w = w.max(1);
        let h = h.max(1);
        let scale = if scale.is_finite() {
            scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        let px_w = ((w as f32) * scale).round().max(1.0) as i32;
        let px_h = ((h as f32) * scale).round().max(1.0) as i32;
        unsafe {
            let mut bmp: *mut GpBitmap = std::ptr::null_mut();
            // PixelFormat32bppPARGB = 0xE200B
            let st = GdipCreateBitmapFromScan0(px_w, px_h, 0, 0x000E200B, None, &mut bmp);
            if st.0 != 0 || bmp.is_null() {
                return None;
            }
            let mut g: *mut GpGraphics = std::ptr::null_mut();
            if GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g).0 != 0 {
                GdipDisposeImage(bmp as *mut GpImage);
                return None;
            }
            let _ = GdipSetSmoothingMode(g, SmoothingMode(4));
            let _ = GdipSetPixelOffsetMode(g, PixelOffsetMode(2));
            // ClearType grid fitting keeps small CJK glyphs readable on LCDs;
            // the previous anti-alias-grid mode looked rough at 100% DPI.
            let _ = GdipSetTextRenderingHint(g, TextRenderingHint(5));
            let _ = GdipSetInterpolationMode(g, InterpolationMode(7));
            if (scale - 1.0).abs() > 0.001 {
                let _ = GdipScaleWorldTransform(g, scale, scale, MatrixOrderAppend);
            }
            let mut fmt: *mut GpStringFormat = std::ptr::null_mut();
            let _ = GdipCreateStringFormat(0, 0, &mut fmt);
            let _ = GdipSetStringFormatFlags(fmt, 0x1000); // NoWrap
            let _ = GdipSetStringFormatAlign(fmt, StringAlignment(0));
            let _ = GdipSetStringFormatLineAlign(fmt, StringAlignment(0));
            let fam_sans = load_family(&[
                "Noto Sans SC",
                "Microsoft YaHei UI",
                "Microsoft YaHei",
                "Segoe UI Variable Text",
                "Segoe UI",
            ])
            .unwrap_or(std::ptr::null_mut());
            let fam_num = load_family(&[
                "Noto Sans SC",
                "Segoe UI Variable Text",
                "Bahnschrift",
                "Cascadia Mono",
                "Microsoft YaHei UI",
            ])
            .unwrap_or(std::ptr::null_mut());
            Some(Self {
                w,
                h,
                px_w,
                px_h,
                scale,
                bmp,
                g,
                fmt,
                fam_sans,
                fam_num,
                fonts: HashMap::new(),
            })
        }
    }

    pub fn clear(&self, color: u32) {
        let color = map_color(color);
        unsafe {
            let _ = GdipGraphicsClear(self.g, color);
        }
    }

    pub fn present(&self, target: HDC) {
        unsafe {
            let mut hbm = HBITMAP::default();
            if GdipCreateHBITMAPFromBitmap(self.bmp, &mut hbm, 0xFF00_0000).0 != 0 {
                return;
            }
            let memdc = CreateCompatibleDC(Some(target));
            if !memdc.is_invalid() {
                let old = SelectObject(memdc, HGDIOBJ(hbm.0));
                let _ = BitBlt(
                    target,
                    0,
                    0,
                    self.px_w,
                    self.px_h,
                    Some(memdc),
                    0,
                    0,
                    SRCCOPY,
                );
                SelectObject(memdc, old);
                let _ = DeleteDC(memdc);
            }
            let _ = DeleteObject(HGDIOBJ(hbm.0));
        }
    }

    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let w = wide(&path.to_string_lossy());
        unsafe {
            let status = GdipSaveImageToFile(
                self.bmp as *mut GpImage,
                PCWSTR(w.as_ptr()),
                &PNG_ENCODER,
                std::ptr::null(),
            );
            if status.0 == 0 {
                std::result::Result::Ok(())
            } else {
                Err(format!("GDI+ 保存 PNG 失败：status {}", status.0))
            }
        }
    }

    // ---------- primitives ----------

    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        let color = map_color(color);
        unsafe {
            let mut b: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color, &mut b).0 == 0 {
                let _ = GdipFillRectangle(self.g, b as *mut GpBrush, x, y, w, h);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
        }
    }

    pub fn fill_rect_v(&self, x: f32, y: f32, w: f32, h: f32, top: u32, bottom: u32) {
        let (top, bottom) = (map_color(top), map_color(bottom));
        unsafe {
            let (p1, p2) = (PointF { X: x, Y: y }, PointF { X: x, Y: y + h });
            let mut b: *mut GpLineGradient = std::ptr::null_mut();
            if GdipCreateLineBrush(&p1, &p2, top, bottom, WrapMode(0), &mut b).0 == 0 {
                let _ = GdipFillRectangle(self.g, b as *mut GpBrush, x, y, w, h);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
        }
    }

    pub fn fill_rect_h(&self, x: f32, y: f32, w: f32, h: f32, left: u32, right: u32) {
        let (left, right) = (map_color(left), map_color(right));
        unsafe {
            let (p1, p2) = (PointF { X: x, Y: y }, PointF { X: x + w, Y: y });
            let mut b: *mut GpLineGradient = std::ptr::null_mut();
            if GdipCreateLineBrush(&p1, &p2, left, right, WrapMode(0), &mut b).0 == 0 {
                let _ = GdipFillRectangle(self.g, b as *mut GpBrush, x, y, w, h);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
        }
    }

    fn rounded_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        unsafe {
            let mut p: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillMode(1), &mut p).0 != 0 {
                return std::ptr::null_mut();
            }
            // Honor the radius requested by each surface, clamped only by the
            // rectangle's own half-size so rounded cards stay anti-aliased.
            let r = rounded_radius(w, h, r);
            if r <= 0.01 {
                let _ = GdipAddPathLine(p, x, y, x + w, y);
                let _ = GdipAddPathLine(p, x + w, y, x + w, y + h);
                let _ = GdipAddPathLine(p, x + w, y + h, x, y + h);
                let _ = GdipAddPathLine(p, x, y + h, x, y);
                let _ = GdipClosePathFigure(p);
                return p;
            }
            let d = r * 2.0;
            let _ = GdipAddPathArc(p, x, y, d, d, 180.0, 90.0);
            let _ = GdipAddPathArc(p, x + w - d, y, d, d, 270.0, 90.0);
            let _ = GdipAddPathArc(p, x + w - d, y + h - d, d, d, 0.0, 90.0);
            let _ = GdipAddPathArc(p, x, y + h - d, d, d, 90.0, 90.0);
            let _ = GdipClosePathFigure(p);
            p
        }
    }

    pub fn fill_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        let color = map_color(color);
        unsafe {
            let p = Self::rounded_path(x, y, w, h, r);
            if p.is_null() {
                return;
            }
            let mut b: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color, &mut b).0 == 0 {
                let _ = GdipFillPath(self.g, b as *mut GpBrush, p);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
            let _ = GdipDeletePath(p);
        }
    }

    pub fn stroke_round(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32, width: f32) {
        let color = map_color(color);
        unsafe {
            let p = Self::rounded_path(x, y, w, h, r);
            if p.is_null() {
                return;
            }
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color, width, Unit(2), &mut pen).0 == 0 {
                let _ = GdipDrawPath(self.g, pen, p);
                let _ = GdipDeletePen(pen);
            }
            let _ = GdipDeletePath(p);
        }
    }

    pub fn fill_round_v(&self, x: f32, y: f32, w: f32, h: f32, r: f32, top: u32, bottom: u32) {
        let (top, bottom) = (map_color(top), map_color(bottom));
        unsafe {
            let p = Self::rounded_path(x, y, w, h, r);
            if p.is_null() {
                return;
            }
            let (p1, p2) = (PointF { X: x, Y: y }, PointF { X: x, Y: y + h });
            let mut b: *mut GpLineGradient = std::ptr::null_mut();
            if GdipCreateLineBrush(&p1, &p2, top, bottom, WrapMode(0), &mut b).0 == 0 {
                let _ = GdipFillPath(self.g, b as *mut GpBrush, p);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
            let _ = GdipDeletePath(p);
        }
    }

    pub fn fill_round_h(&self, x: f32, y: f32, w: f32, h: f32, r: f32, left: u32, _right: u32) {
        // Flat fills are deliberate: no neon glow or decorative gradients.
        self.fill_round(x, y, w, h, r, left);
    }

    pub fn fill_round_diag(&self, x: f32, y: f32, w: f32, h: f32, r: f32, from: u32, _to: u32) {
        self.fill_round(x, y, w, h, r, from);
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, r: f32, color: u32) {
        let color = map_color(color);
        unsafe {
            let mut b: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color, &mut b).0 == 0 {
                let _ =
                    GdipFillEllipse(self.g, b as *mut GpBrush, cx - r, cy - r, r * 2.0, r * 2.0);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, r: f32, color: u32, width: f32) {
        let color = map_color(color);
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color, width, Unit(2), &mut pen).0 == 0 {
                let _ = GdipDrawEllipse(self.g, pen, cx - r, cy - r, r * 2.0, r * 2.0);
                let _ = GdipDeletePen(pen);
            }
        }
    }

    /// Draws an arc clockwise from `start` degrees (0° = 3 o'clock).
    pub fn arc(
        &self,
        cx: f32,
        cy: f32,
        r: f32,
        start: f32,
        sweep: f32,
        color: u32,
        width: f32,
        round: bool,
    ) {
        if sweep.abs() < 0.05 {
            // A round dot marks a zero-length progress value.
            if round {
                self.fill_circle(
                    cx + r * start.to_radians().cos(),
                    cy + r * start.to_radians().sin(),
                    width / 2.0,
                    color,
                );
            }
            return;
        }
        let color = map_color(color);
        unsafe {
            let mut p: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillMode(1), &mut p).0 != 0 {
                return;
            }
            let sweep = sweep.clamp(-359.98, 359.98);
            let _ = GdipAddPathArc(p, cx - r, cy - r, r * 2.0, r * 2.0, start, sweep);
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color, width, Unit(2), &mut pen).0 == 0 {
                if round {
                    let _ = GdipSetPenStartCap(pen, LineCap(2));
                    let _ = GdipSetPenEndCap(pen, LineCap(2));
                }
                let _ = GdipDrawPath(self.g, pen, p);
                let _ = GdipDeletePen(pen);
            }
            let _ = GdipDeletePath(p);
        }
    }

    fn make_pen(color: u32, width: f32, round_caps: bool) -> *mut GpPen {
        let color = map_color(color);
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color, width, Unit(2), &mut pen).0 != 0 {
                return std::ptr::null_mut();
            }
            if round_caps {
                let _ = GdipSetPenStartCap(pen, LineCap(2));
                let _ = GdipSetPenEndCap(pen, LineCap(2));
                let _ = GdipSetPenLineJoin(pen, LineJoin(2));
            }
            pen
        }
    }

    pub fn line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        unsafe {
            let pen = Self::make_pen(color, width, true);
            if pen.is_null() {
                return;
            }
            let _ = GdipDrawLine(self.g, pen, x1, y1, x2, y2);
            let _ = GdipDeletePen(pen);
        }
    }

    pub fn dashed_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: u32, width: f32) {
        unsafe {
            let pen = Self::make_pen(color, width, false);
            if pen.is_null() {
                return;
            }
            let _ = GdipSetPenDashStyle(pen, DashStyle(2));
            let _ = GdipDrawLine(self.g, pen, x1, y1, x2, y2);
            let _ = GdipDeletePen(pen);
        }
    }

    pub fn polyline(&self, pts: &[Point], color: u32, width: f32) {
        if pts.len() < 2 {
            return;
        }
        unsafe {
            let pen = Self::make_pen(color, width, true);
            if pen.is_null() {
                return;
            }
            let gp: Vec<PointF> = pts.iter().map(|p| p.gdip()).collect();
            let _ = GdipDrawLines(self.g, pen, gp.as_ptr(), gp.len() as i32);
            let _ = GdipDeletePen(pen);
        }
    }

    /// Cardinal spline through the given points (used for telemetry and fan curves).
    pub fn spline(&self, pts: &[Point], color: u32, width: f32) {
        if pts.len() < 2 {
            return;
        }
        unsafe {
            let pen = Self::make_pen(color, width, true);
            if pen.is_null() {
                return;
            }
            let gp: Vec<PointF> = pts.iter().map(|p| p.gdip()).collect();
            let _ = GdipDrawCurve(self.g, pen, gp.as_ptr(), gp.len() as i32);
            let _ = GdipDeletePen(pen);
        }
    }

    pub fn fill_polygon(&self, pts: &[Point], color: u32) {
        if pts.len() < 3 {
            return;
        }
        let color = map_color(color);
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillMode(1), &mut path).0 != 0 {
                return;
            }
            let _ = GdipAddPathLine(path, pts[0].x, pts[0].y, pts[1].x, pts[1].y);
            for i in 2..pts.len() {
                let _ = GdipAddPathLine(path, pts[i - 1].x, pts[i - 1].y, pts[i].x, pts[i].y);
            }
            let _ = GdipClosePathFigure(path);
            let mut b: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color, &mut b).0 == 0 {
                let _ = GdipFillPath(self.g, b as *mut GpBrush, path);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
            let _ = GdipDeletePath(path);
        }
    }

    /// Filled area below a smooth spline. `top`/`bottom` are ARGB colours.
    pub fn fill_area(&self, pts: &[Point], baseline: f32, top: u32, bottom: u32) {
        if pts.len() < 2 {
            return;
        }
        let (top, bottom) = (map_color(top), map_color(bottom));
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FillMode(1), &mut path).0 != 0 {
                return;
            }
            let _ = GdipAddPathLine(path, pts[0].x, baseline, pts[0].x, pts[0].y);
            let gp: Vec<PointF> = pts.iter().map(|p| p.gdip()).collect();
            let _ = GdipAddPathCurve(path, gp.as_ptr(), gp.len() as i32);
            let _ = GdipAddPathLine(
                path,
                pts[pts.len() - 1].x,
                pts[pts.len() - 1].y,
                pts[pts.len() - 1].x,
                baseline,
            );
            let _ = GdipClosePathFigure(path);
            let (p1, p2) = (
                PointF {
                    X: pts[0].x,
                    Y: pts.iter().map(|p| p.y).fold(f32::MAX, f32::min),
                },
                PointF {
                    X: pts[0].x,
                    Y: baseline,
                },
            );
            let mut b: *mut GpLineGradient = std::ptr::null_mut();
            if GdipCreateLineBrush(&p1, &p2, top, bottom, WrapMode(0), &mut b).0 == 0 {
                let _ = GdipFillPath(self.g, b as *mut GpBrush, path);
                let _ = GdipDeleteBrush(b as *mut GpBrush);
            }
            let _ = GdipDeletePath(path);
        }
    }

    pub fn clip_rect(&self, x: f32, y: f32, w: f32, h: f32) {
        unsafe {
            let _ = GdipSetClipRect(self.g, x, y, w, h, CombineMode(1));
        }
    }

    pub fn reset_clip(&self) {
        unsafe {
            let _ = GdipResetClip(self.g);
        }
    }

    // ---------- text ----------

    fn font(&mut self, size: f32, bold: bool, kind: FontKind) -> *mut GpFont {
        let key = ((size * 10.0).round() as i32, bold, kind as u8);
        if let Some(f) = self.fonts.get(&key) {
            return *f;
        }
        unsafe {
            let fam = match kind {
                FontKind::Sans => self.fam_sans,
                FontKind::Num => self.fam_num,
            };
            let mut f: *mut GpFont = std::ptr::null_mut();
            if !fam.is_null() {
                let style = if bold { 1 } else { 0 };
                if GdipCreateFont(fam, size, style, Unit(2), &mut f).0 != 0 {
                    f = std::ptr::null_mut();
                }
            }
            if f.is_null() && !self.fam_sans.is_null() && kind != FontKind::Sans {
                let _ = GdipCreateFont(
                    self.fam_sans,
                    size,
                    if bold { 1 } else { 0 },
                    Unit(2),
                    &mut f,
                );
            }
            self.fonts.insert(key, f);
            f
        }
    }

    pub fn measure(&mut self, s: &str, size: f32, bold: bool, kind: FontKind) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        unsafe {
            let font = self.font(size, bold, kind);
            if font.is_null() {
                return 0.0;
            }
            let u: Vec<u16> = s.encode_utf16().collect();
            let layout = RectF {
                X: 0.0,
                Y: 0.0,
                Width: 6000.0,
                Height: 400.0,
            };
            let mut bounds = RectF::default();
            let mut fitted = 0i32;
            let mut lines = 0i32;
            let _ = GdipMeasureString(
                self.g,
                PCWSTR(u.as_ptr()),
                u.len() as i32,
                font,
                &layout,
                self.fmt,
                &mut bounds,
                &mut fitted,
                &mut lines,
            );
            bounds.Width.max(0.0)
        }
    }

    /// Draw text with top-left anchor at `y` (GDI+ text box origin).
    pub fn text(
        &mut self,
        s: &str,
        x: f32,
        y: f32,
        size: f32,
        color: u32,
        bold: bool,
        kind: FontKind,
        align: TextAlign,
    ) -> f32 {
        if s.is_empty() {
            return x;
        }
        let color = map_color(color);
        let w = self.measure(s, size, bold, kind);
        let dx = match align {
            TextAlign::Left => x,
            TextAlign::Center => x - w / 2.0,
            TextAlign::Right => x - w,
        };
        unsafe {
            let font = self.font(size, bold, kind);
            if font.is_null() {
                return dx;
            }
            let u: Vec<u16> = s.encode_utf16().collect();
            let layout = RectF {
                X: dx,
                Y: y,
                Width: w + 24.0,
                Height: size * 2.2 + 12.0,
            };
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color, &mut brush).0 == 0 {
                let _ = GdipDrawString(
                    self.g,
                    PCWSTR(u.as_ptr()),
                    u.len() as i32,
                    font,
                    &layout,
                    self.fmt,
                    brush as *const GpBrush,
                );
                let _ = GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
        dx + w
    }

    /// Greedy character wrap for mixed CJK/Latin copy. Returns visual lines.
    pub fn wrap(
        &mut self,
        s: &str,
        size: f32,
        bold: bool,
        kind: FontKind,
        max_w: f32,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in s.split('\n') {
            let mut cur = String::new();
            for ch in paragraph.chars() {
                let mut candidate = cur.clone();
                candidate.push(ch);
                if !cur.is_empty() && self.measure(&candidate, size, bold, kind) > max_w {
                    lines.push(cur);
                    cur = ch.to_string();
                } else {
                    cur = candidate;
                }
            }
            lines.push(cur);
        }
        lines
    }
}

unsafe fn load_family(names: &[&str]) -> Option<*mut GpFontFamily> {
    for name in names {
        let w = wide(name);
        let mut fam: *mut GpFontFamily = std::ptr::null_mut();
        if GdipCreateFontFamilyFromName(PCWSTR(w.as_ptr()), std::ptr::null_mut(), &mut fam).0 == 0
            && !fam.is_null()
        {
            return Some(fam);
        }
    }
    None
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            for (_, f) in self.fonts.drain() {
                if !f.is_null() {
                    let _ = GdipDeleteFont(f);
                }
            }
            if !self.fmt.is_null() {
                let _ = GdipDeleteStringFormat(self.fmt);
            }
            if !self.fam_sans.is_null() {
                let _ = GdipDeleteFontFamily(self.fam_sans);
            }
            if !self.fam_num.is_null() {
                let _ = GdipDeleteFontFamily(self.fam_num);
            }
            if !self.g.is_null() {
                let _ = GdipDeleteGraphics(self.g);
            }
            if !self.bmp.is_null() {
                GdipDisposeImage(self.bmp as *mut GpImage);
            }
        }
    }
}

#[allow(dead_code)]
fn _assert_send(_: *mut c_void) {}

#[cfg(test)]
mod tests {
    use super::rounded_radius;

    #[test]
    fn cards_keep_modern_corner_radius() {
        assert_eq!(rounded_radius(420.0, 260.0, 16.0), 16.0);
        assert_eq!(rounded_radius(20.0, 20.0, 16.0), 10.0);
        assert_eq!(rounded_radius(420.0, 260.0, -4.0), 0.0);
    }
}
