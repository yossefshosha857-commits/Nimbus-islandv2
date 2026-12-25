// GDI+ drawing helpers. Everything is drawn into a 32-bit premultiplied DIB
// that is shared with UpdateLayeredWindow, so the window needs no renderer
// process or web runtime.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;

use windows::core::GUID;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HPALETTE, RGBQUAD,
};
use windows::Win32::Graphics::GdiPlus::{
    BitmapData, GdipBitmapLockBits, GdipBitmapUnlockBits, GdipCreateBitmapFromHBITMAP, GdipSaveImageToStream,
    ImageLockModeRead, Rect,
};
use windows::Win32::Graphics::GdiPlus::{
    CombineModeExclude, CombineModeReplace, FillModeWinding, FlushIntentionSync, GpBitmap, GpBrush, GpGraphics,
    GpImage, GpPath, GpPen, GpSolidFill, GpTexture, InterpolationModeBilinear, InterpolationModeHighQualityBicubic,
    LineCapRound, LineJoinRound, Matrix, PixelOffsetModeHighQuality, PointF, SmoothingModeAntiAlias,
    Status, UnitPixel, UnitWorld, WrapModeClamp,
};
use windows::Win32::Graphics::GdiPlus::{
    GdipAddPathArc, GdipAddPathLine, GdipAddPathLine2, GdipAddPathRectangle, GdipClosePathFigure,
    GdipCreateBitmapFromScan0, GdipCreateBitmapFromStream,
    GdipCreateMatrix2, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipCreateTexture, GdipDeleteBrush,
    GdipDeleteGraphics, GdipDeleteMatrix, GdipDeletePath, GdipDeletePen,
    GdipDisposeImage, GdipDrawArc, GdipDrawEllipse, GdipDrawImageRect, GdipDrawImageRectRect, GdipDrawLine, GdipDrawPath,
    GdipFillEllipse, GdipFillPath, GdipFillRectangle, GdipFlush, GdipGetImageGraphicsContext,
    GdipGetImageHeight, GdipGetImageWidth, GdipResetClip, GdipResetWorldTransform,
    GdipSetClipPath, GdipSetClipRect, GdipSetInterpolationMode, GdipSetPenEndCap, GdipSetPenLineJoin, GdipSetPenStartCap,
    GdipSetPixelOffsetMode, GdipSetSmoothingMode,
    GdipSetWorldTransform, GdipStartPathFigure,
};
use windows::Win32::System::Com::{STREAM_SEEK_END, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::text::{Clip, Fonts, Surface};

pub const PIXEL_FORMAT_PARGB: i32 = 0x000E_200B;

pub fn status_ok(s: Status) -> bool {
    s.0 == 0
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// A GDI+ bitmap + memory DC pair backed by a DIB section whose bits are
/// handed straight to UpdateLayeredWindow.
pub struct GdiTarget {
    pub hdc: HDC,
    pub hbmp: HBITMAP,
    old_obj: HGDIOBJ,
    pub bits: *mut u8,
    pub max_w: i32,
    pub max_h: i32,
    pub bitmap: *mut GpBitmap,
    pub graphics: *mut GpGraphics,
    /// Scale and offset of the last `set_transform`.
    transform: (f32, f32, f32),
}

impl GdiTarget {
    pub fn new(max_w: i32, max_h: i32) -> Option<Self> {
        unsafe {
            let screen_dc = windows::Win32::Graphics::Gdi::GetDC(None);
            let hdc = CreateCompatibleDC(Some(screen_dc));
            windows::Win32::Graphics::Gdi::ReleaseDC(None, screen_dc);
            if hdc.0.is_null() {
                return None;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: max_w,
                biHeight: -max_h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            bmi.bmiColors = [RGBQUAD::default()];
            let mut bits: *mut c_void = null_mut();
            let hbmp = match CreateDIBSection(
                Some(hdc),
                &bmi,
                DIB_RGB_COLORS,
                &mut bits,
                None,
                0,
            ) {
                Ok(b) => b,
                Err(_) => {
                    let _ = DeleteDC(hdc);
                    return None;
                }
            };
            let old_obj = SelectObject(hdc, HGDIOBJ(hbmp.0));
            let mut bitmap: *mut GpBitmap = null_mut();
            let st = GdipCreateBitmapFromScan0(
                max_w,
                max_h,
                max_w * 4,
                PIXEL_FORMAT_PARGB,
                Some(bits as *const u8),
                &mut bitmap,
            );
            if !status_ok(st) || bitmap.is_null() {
                SelectObject(hdc, old_obj);
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
                let _ = DeleteDC(hdc);
                return None;
            }
            let mut graphics: *mut GpGraphics = null_mut();
            if !status_ok(GdipGetImageGraphicsContext(
                bitmap as *mut GpImage,
                &mut graphics,
            )) || graphics.is_null()
            {
                GdipDisposeImage(bitmap as *mut GpImage);
                SelectObject(hdc, old_obj);
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
                let _ = DeleteDC(hdc);
                return None;
            }
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(graphics, PixelOffsetModeHighQuality);
            GdipSetInterpolationMode(graphics, InterpolationModeBilinear);
            Some(GdiTarget {
                hdc,
                hbmp,
                old_obj,
                bits: bits as *mut u8,
                max_w,
                max_h,
                bitmap,
                graphics,
                transform: (1.0, 0.0, 0.0),
            })
        }
    }

    /// Clear the top-left `w` x `h` pixels, the only part that is shown.
    pub fn clear(&mut self, w: i32, h: i32) {
        let stride = self.max_w as usize * 4;
        let row = w.clamp(0, self.max_w) as usize * 4;
        for y in 0..h.clamp(0, self.max_h) as usize {
            unsafe { std::ptr::write_bytes(self.bits.add(y * stride), 0, row) };
        }
    }

    /// Copy the top-left `w` x `h` pixels of another surface of the same size.
    pub fn copy_from(&mut self, src: &GdiTarget, w: i32, h: i32) {
        debug_assert!(self.max_w == src.max_w && self.max_h == src.max_h);
        let stride = self.max_w as usize * 4;
        let row = w.clamp(0, self.max_w) as usize * 4;
        for y in 0..h.clamp(0, self.max_h) as usize {
            unsafe {
                std::ptr::copy_nonoverlapping(
                    src.bits.add(y * stride),
                    self.bits.add(y * stride),
                    row,
                )
            };
        }
    }

    /// Set the world transform: physical = logical * scale + offset.
    pub fn set_transform(&mut self, scale: f32, dx_px: f32, dy_px: f32) {
        self.transform = (scale, dx_px, dy_px);
        unsafe {
            GdipResetWorldTransform(self.graphics);
            let mut m: *mut Matrix = null_mut();
            if status_ok(GdipCreateMatrix2(
                scale,
                0.0,
                0.0,
                scale,
                dx_px,
                dy_px,
                &mut m,
            )) {
                GdipSetWorldTransform(self.graphics, m);
                GdipDeleteMatrix(m);
            }
        }
    }
}

impl GdiTarget {
    /// A canvas that draws on this surface, `ox` logical units from its left.
    pub fn canvas(&mut self, fonts: *mut Fonts, ox: f32) -> Canvas {
        let (scale, dx, dy) = self.transform;
        Canvas {
            g: self.graphics,
            alpha: 1.0,
            ox,
            oy: 0.0,
            fonts,
            surface: Some(Surface { bits: self.bits, width: self.max_w, height: self.max_h, scale, dx, dy }),
            clip: None,
        }
    }
}

impl Drop for GdiTarget {
    fn drop(&mut self) {
        unsafe {
            if !self.graphics.is_null() {
                GdipDeleteGraphics(self.graphics);
            }
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap as *mut GpImage);
            }
            if !self.hdc.0.is_null() {
                SelectObject(self.hdc, self.old_obj);
                let _ = DeleteObject(HGDIOBJ(self.hbmp.0));
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

/// Decode PNG/JPEG bytes into a GDI+ bitmap for album art.
pub unsafe fn bitmap_from_bytes(bytes: &[u8]) -> Option<*mut GpBitmap> {
    let stream = SHCreateMemStream(Some(bytes))?;
    let mut bmp: *mut GpBitmap = null_mut();
    if status_ok(GdipCreateBitmapFromStream(&stream, &mut bmp)) && !bmp.is_null() {
        Some(bmp)
    } else {
        None
    }
}

/// A bitmap of its own.
pub struct Picture(*mut GpBitmap);

// Created on a background thread and then moved to the UI thread; only one
// thread uses it at a time.
unsafe impl Send for Picture {}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            GdipDisposeImage(self.0 as *mut GpImage);
        }
    }
}

const PIXEL_FORMAT_RGB32: i32 = 0x0002_2009;
/// The PNG writer of GDI+.
const PNG_ENCODER: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);

impl Picture {
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        unsafe { bitmap_from_bytes(bytes).map(Picture) }
    }

    /// A copy of a Windows bitmap, which stays with its owner.
    ///
    /// # Safety
    /// `source` must be a valid bitmap.
    pub unsafe fn from_hbitmap(source: HBITMAP) -> Option<Self> {
        let mut bmp: *mut GpBitmap = null_mut();
        let done = status_ok(GdipCreateBitmapFromHBITMAP(source, HPALETTE::default(), &mut bmp));
        (done && !bmp.is_null()).then(|| Picture(bmp))
    }

    pub fn size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        unsafe {
            GdipGetImageWidth(self.0 as *mut GpImage, &mut w);
            GdipGetImageHeight(self.0 as *mut GpImage, &mut h);
        }
        (w, h)
    }

    pub fn to_png(&self) -> Option<Vec<u8>> {
        unsafe {
            let stream = SHCreateMemStream(None)?;
            if !status_ok(GdipSaveImageToStream(self.0 as *mut GpImage, &stream, &PNG_ENCODER, std::ptr::null())) {
                return None;
            }
            let mut size = 0u64;
            stream.Seek(0, STREAM_SEEK_END, Some(&mut size)).ok()?;
            stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
            let mut bytes = vec![0u8; size as usize];
            let mut read = 0u32;
            stream.Read(bytes.as_mut_ptr() as *mut c_void, bytes.len() as u32, Some(&mut read)).ok().ok()?;
            (read as usize == bytes.len()).then_some(bytes)
        }
    }

    /// The picture as the clipboard wants it: a header, then the rows from the
    /// bottom up.
    pub fn to_dib(&self) -> Option<Vec<u8>> {
        let (w, h) = self.size();
        let row = w as usize * 4;
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: h as i32,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: (row * h as usize) as u32,
            ..Default::default()
        };
        let mut out = Vec::with_capacity(header.biSize as usize + row * h as usize);
        unsafe {
            let head = &header as *const BITMAPINFOHEADER as *const u8;
            out.extend_from_slice(std::slice::from_raw_parts(head, header.biSize as usize));
            let area = Rect { X: 0, Y: 0, Width: w as i32, Height: h as i32 };
            let mut data: BitmapData = std::mem::zeroed();
            let read = ImageLockModeRead.0 as u32;
            if !status_ok(GdipBitmapLockBits(self.0, &area, read, PIXEL_FORMAT_RGB32, &mut data)) {
                return None;
            }
            for y in (0..h as isize).rev() {
                let from = (data.Scan0 as *const u8).offset(y * data.Stride as isize);
                out.extend_from_slice(std::slice::from_raw_parts(from, row));
            }
            GdipBitmapUnlockBits(self.0, &mut data);
        }
        Some(out)
    }

    /// The middle of the picture, scaled to `w` x `h` pixels with round corners.
    pub fn thumb(&self, w: f32, h: f32, radius: f32) -> Option<Picture> {
        let bmp = unsafe { rounded_thumb(self.0, w, h, radius) };
        (!bmp.is_null()).then(|| Picture(bmp))
    }

    #[cfg(test)]
    pub fn sample(w: i32, h: i32) -> Self {
        let mut bmp: *mut GpBitmap = null_mut();
        unsafe {
            GdipCreateBitmapFromScan0(w, h, 0, PIXEL_FORMAT_RGB32, None, &mut bmp);
            for (x, y) in (0..w).flat_map(|x| (0..h).map(move |y| (x, y))) {
                let color = 0xFF00_0000 | (x * 30) as u32 | ((y * 40) as u32) << 8 | 0x0050_0000;
                windows::Win32::Graphics::GdiPlus::GdipBitmapSetPixel(bmp, x, y, color);
            }
        }
        Picture(bmp)
    }
}

/// Album art scaled to its two display sizes, with the rounded corners already
/// cut. Scaling the original cover on every frame was one of the slowest steps.
pub struct ArtImages {
    small: Picture,
    large: Picture,
}

pub const ART_SMALL: f32 = 20.0;
pub const ART_LARGE: f32 = 48.0;

pub fn bake_art(bytes: &[u8], scale: f32) -> Option<ArtImages> {
    let src = Picture::from_bytes(bytes)?;
    let square = |size: f32, radius: f32| src.thumb(size * scale, size * scale, radius * scale);
    Some(ArtImages { small: square(ART_SMALL, 6.0)?, large: square(ART_LARGE, 12.0)? })
}

unsafe fn new_bitmap(w: i32, h: i32) -> Option<(*mut GpBitmap, *mut GpGraphics)> {
    let mut bmp: *mut GpBitmap = null_mut();
    if !status_ok(GdipCreateBitmapFromScan0(w, h, 0, PIXEL_FORMAT_PARGB, None, &mut bmp)) {
        return None;
    }
    let mut g: *mut GpGraphics = null_mut();
    if !status_ok(GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g)) {
        GdipDisposeImage(bmp as *mut GpImage);
        return None;
    }
    GdipSetPixelOffsetMode(g, PixelOffsetModeHighQuality);
    GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
    GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
    Some((bmp, g))
}

/// The middle of `src` in the shape of `w` x `h`, scaled to that many pixels,
/// with rounded corners.
unsafe fn rounded_thumb(src: *mut GpBitmap, w: f32, h: f32, radius: f32) -> *mut GpBitmap {
    let (pw, ph) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
    let (mut iw, mut ih) = (0u32, 0u32);
    GdipGetImageWidth(src as *mut GpImage, &mut iw);
    GdipGetImageHeight(src as *mut GpImage, &mut ih);
    if iw == 0 || ih == 0 {
        return null_mut();
    }
    let zoom = (iw as f32 / pw as f32).min(ih as f32 / ph as f32);
    let (cw, ch) = (pw as f32 * zoom, ph as f32 * zoom);
    let Some((square, g)) = new_bitmap(pw, ph) else {
        return null_mut();
    };
    // One extra pixel around the target hides the soft edge of the scaler.
    GdipDrawImageRectRect(
        g,
        src as *mut GpImage,
        -1.0,
        -1.0,
        pw as f32 + 2.0,
        ph as f32 + 2.0,
        (iw as f32 - cw) / 2.0,
        (ih as f32 - ch) / 2.0,
        cw,
        ch,
        UnitPixel,
        std::ptr::null(),
        0,
        null_mut(),
    );
    GdipDeleteGraphics(g);

    let mut result: *mut GpBitmap = null_mut();
    if let Some((out, g)) = new_bitmap(pw, ph) {
        let mut texture: *mut GpTexture = null_mut();
        if status_ok(GdipCreateTexture(square as *mut GpImage, WrapModeClamp, &mut texture)) {
            let c = Canvas {
                g,
                alpha: 1.0,
                ox: 0.0,
                oy: 0.0,
                fonts: null_mut(),
                surface: None,
                clip: None,
            };
            let path = c.rrect_path(0.0, 0.0, pw as f32, ph as f32, radius);
            if !path.is_null() {
                GdipFillPath(g, texture as *mut GpBrush, path);
                GdipDeletePath(path);
                result = out;
            }
            GdipDeleteBrush(texture as *mut GpBrush);
        }
        GdipDeleteGraphics(g);
        if result.is_null() {
            GdipDisposeImage(out as *mut GpImage);
        }
    }
    GdipDisposeImage(square as *mut GpImage);
    result
}

pub struct Canvas {
    pub g: *mut GpGraphics,
    /// Global opacity applied to every colour drawn on this canvas.
    pub alpha: f32,
    /// Extra logical offset (used for small slide-in effects).
    pub ox: f32,
    pub oy: f32,
    pub fonts: *mut Fonts,
    /// Pixels for text, which does not go through GDI+.
    surface: Option<Surface>,
    clip: Option<Clip>,
}

impl Canvas {
    pub fn col(&self, color: u32) -> u32 {
        let a = ((color >> 24) as f32 * self.alpha.clamp(0.0, 1.0)).round() as u32;
        (a.min(255) << 24) | (color & 0x00FF_FFFF)
    }

    fn px(&self, x: f32, y: f32) -> (f32, f32) {
        (x + self.ox, y + self.oy)
    }

    // ------------------------------------------------------------------
    // Paths and shapes
    // ------------------------------------------------------------------

    unsafe fn rrect_path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> *mut GpPath {
        self.rrect_path_ex(x, y, w, h, r, false)
    }

    unsafe fn rrect_path_ex(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        r: f32,
        top_flat: bool,
    ) -> *mut GpPath {
        let (x, y) = self.px(x, y);
        let w = w.max(0.01);
        let h = h.max(0.01);
        let r = r.max(0.0).min(w / 2.0).min(if top_flat { h } else { h / 2.0 });
        let mut path: *mut GpPath = null_mut();
        if !status_ok(GdipCreatePath(FillModeWinding, &mut path)) {
            return null_mut();
        }
        if r <= 0.01 {
            GdipAddPathRectangle(path, x, y, w, h);
            return path;
        }
        let d = r * 2.0;
        GdipStartPathFigure(path);
        if top_flat {
            // Flush with the top of the screen: square top corners, rounded bottom.
            GdipAddPathLine(path, x, y, x + w, y);
            GdipAddPathLine(path, x + w, y, x + w, y + h - r);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathLine(path, x + w - r, y + h, x + r, y + h);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipAddPathLine(path, x, y + h - r, x, y);
        } else {
            GdipAddPathLine(path, x + r, y, x + w - r, y);
            GdipAddPathArc(path, x + w - d, y, d, d, -90.0, 90.0);
            GdipAddPathLine(path, x + w, y + r, x + w, y + h - r);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathLine(path, x + w - r, y + h, x + r, y + h);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipAddPathLine(path, x, y + h - r, x, y + r);
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
        }
        GdipClosePathFigure(path);
        path
    }

    /// Fill a shell shape: flat top corners, rounded bottom corners.
    pub fn fill_shell(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        unsafe {
            let path = self.rrect_path_ex(x, y, w, h, r, true);
            if path.is_null() {
                return;
            }
            let b = self.solid_brush(color);
            if !b.is_null() {
                GdipFillPath(self.g, b as *mut GpBrush, path);
                GdipDeleteBrush(b as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    /// Outline of the island: two small outward curves at the screen edge and
    /// round bottom corners.
    unsafe fn notch_path(&self, x: f32, w: f32, h: f32, r: f32, flare: f32, close: bool) -> *mut GpPath {
        let (x, y) = self.px(x, 0.0);
        let f = flare.max(0.01) * 2.0;
        let r = r.min(w / 2.0).min(h - flare).max(0.01) * 2.0;
        let mut path: *mut GpPath = null_mut();
        if !status_ok(GdipCreatePath(FillModeWinding, &mut path)) {
            return null_mut();
        }
        // GDI+ joins the four arcs with straight lines.
        GdipAddPathArc(path, x - f, y, f, f, -90.0, 90.0);
        GdipAddPathArc(path, x, y + h - r, r, r, 180.0, -90.0);
        GdipAddPathArc(path, x + w - r, y + h - r, r, r, 90.0, -90.0);
        GdipAddPathArc(path, x + w, y, f, f, 180.0, 90.0);
        if close {
            GdipClosePathFigure(path);
        }
        path
    }

    pub fn fill_notch(&mut self, x: f32, w: f32, h: f32, r: f32, flare: f32, color: u32) {
        unsafe {
            let path = self.notch_path(x, w, h, r, flare, true);
            if path.is_null() {
                return;
            }
            let b = self.solid_brush(color);
            if !b.is_null() {
                GdipFillPath(self.g, b as *mut GpBrush, path);
                GdipDeleteBrush(b as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    /// The same outline without its top side.
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_notch(&mut self, x: f32, w: f32, h: f32, r: f32, flare: f32, width: f32, color: u32) {
        unsafe {
            let path = self.notch_path(x, w, h, r, flare, false);
            if path.is_null() {
                return;
            }
            let mut pen: *mut GpPen = null_mut();
            if status_ok(GdipCreatePen1(self.col(color), width, UnitWorld, &mut pen)) {
                GdipDrawPath(self.g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    /// Draw only outside the given rectangle until `clip_reset`.
    pub fn clip_exclude(&mut self, x: f32, y: f32, w: f32, h: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let (x, y) = self.px(x, y);
        unsafe {
            GdipSetClipRect(self.g, x, y, w, h, CombineModeExclude);
        }
    }

    pub fn clip_shell(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        self.clip = self.surface.map(|s| {
            let (x, y) = self.px(x, y);
            Clip { x: x * s.scale + s.dx, y: y * s.scale + s.dy, w: w * s.scale, h: h * s.scale, r: r * s.scale }
        });
        unsafe {
            let path = self.rrect_path_ex(x, y, w, h, r, true);
            if !path.is_null() {
                GdipSetClipPath(self.g, path, CombineModeReplace);
                GdipDeletePath(path);
            }
        }
    }

    unsafe fn solid_brush(&self, color: u32) -> *mut GpSolidFill {
        let mut b: *mut GpSolidFill = null_mut();
        if !status_ok(GdipCreateSolidFill(self.col(color), &mut b)) {
            return null_mut();
        }
        b
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        unsafe {
            let b = self.solid_brush(color);
            if b.is_null() {
                return;
            }
            let (px, py) = self.px(x, y);
            GdipFillRectangle(self.g, b as *mut GpBrush, px, py, w, h);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    pub fn fill_round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        unsafe {
            let path = self.rrect_path(x, y, w, h, r);
            if path.is_null() {
                return;
            }
            let b = self.solid_brush(color);
            if !b.is_null() {
                GdipFillPath(self.g, b as *mut GpBrush, path);
                GdipDeleteBrush(b as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn stroke_round(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, color: u32) {
        unsafe {
            let path = self.rrect_path(x, y, w, h, r);
            if path.is_null() {
                return;
            }
            let mut pen: *mut GpPen = null_mut();
            if status_ok(GdipCreatePen1(self.col(color), width, UnitWorld, &mut pen)) {
                GdipDrawPath(self.g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_circle(&mut self, cx: f32, cy: f32, r: f32, color: u32) {
        unsafe {
            let (x, y) = self.px(cx - r, cy - r);
            let b = self.solid_brush(color);
            if !b.is_null() {
                GdipFillEllipse(self.g, b as *mut GpBrush, x, y, r * 2.0, r * 2.0);
                GdipDeleteBrush(b as *mut GpBrush);
            }
        }
    }

    pub fn stroke_circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, color: u32) {
        unsafe {
            let (x, y) = self.px(cx - r, cy - r);
            let mut pen: *mut GpPen = null_mut();
            if status_ok(GdipCreatePen1(self.col(color), width, UnitWorld, &mut pen)) {
                GdipDrawEllipse(self.g, pen, x, y, r * 2.0, r * 2.0);
                GdipDeletePen(pen);
            }
        }
    }

    /// Draw an arc. Angles are degrees clockwise from the positive x axis;
    /// the focus rings start at -90 (top).
    pub fn arc(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        width: f32,
        start_deg: f32,
        sweep_deg: f32,
        color: u32,
    ) {
        if sweep_deg <= 0.01 {
            return;
        }
        unsafe {
            let (x, y) = self.px(cx - r, cy - r);
            let mut pen: *mut GpPen = null_mut();
            if !status_ok(GdipCreatePen1(self.col(color), width, UnitWorld, &mut pen)) {
                return;
            }
            GdipSetPenStartCap(pen, LineCapRound);
            GdipSetPenEndCap(pen, LineCapRound);
            if sweep_deg >= 359.9 {
                GdipDrawEllipse(self.g, pen, x, y, r * 2.0, r * 2.0);
            } else {
                GdipDrawArc(self.g, pen, x, y, r * 2.0, r * 2.0, start_deg, sweep_deg);
            }
            GdipDeletePen(pen);
        }
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, color: u32, round: bool) {
        unsafe {
            let mut pen: *mut GpPen = null_mut();
            if !status_ok(GdipCreatePen1(self.col(color), width, UnitWorld, &mut pen)) {
                return;
            }
            if round {
                GdipSetPenStartCap(pen, LineCapRound);
                GdipSetPenEndCap(pen, LineCapRound);
            }
            let (ax, ay) = self.px(x1, y1);
            let (bx, by) = self.px(x2, y2);
            GdipDrawLine(self.g, pen, ax, ay, bx, by);
            GdipDeletePen(pen);
        }
    }

    pub fn fill_triangle(&mut self, pts: [(f32, f32); 3], color: u32) {
        self.fill_polygon(&pts, color);
    }

    pub fn fill_polygon(&mut self, pts: &[(f32, f32)], color: u32) {
        if pts.len() < 3 {
            return;
        }
        unsafe {
            let mut gpts: Vec<PointF> = pts.iter().map(|(x, y)| {
                let (px, py) = self.px(*x, *y);
                PointF { X: px, Y: py }
            }).collect();
            let mut path: *mut GpPath = null_mut();
            if !status_ok(GdipCreatePath(FillModeWinding, &mut path)) {
                return;
            }
            GdipAddPathLine2(path, gpts.as_ptr(), gpts.len() as i32);
            GdipClosePathFigure(path);
            let b = self.solid_brush(color);
            if !b.is_null() {
                GdipFillPath(self.g, b as *mut GpBrush, path);
                GdipDeleteBrush(b as *mut GpBrush);
            }
            GdipDeletePath(path);
            gpts.clear();
        }
    }

    pub fn stroke_polyline(&mut self, pts: &[(f32, f32)], width: f32, color: u32) {
        if pts.len() < 2 {
            return;
        }
        unsafe {
            let mut path: *mut GpPath = null_mut();
            if !status_ok(GdipCreatePath(FillModeWinding, &mut path)) {
                return;
            }
            let gpts: Vec<PointF> = pts.iter().map(|(x, y)| {
                let (px, py) = self.px(*x, *y);
                PointF { X: px, Y: py }
            }).collect();
            GdipAddPathLine2(path, gpts.as_ptr(), gpts.len() as i32);
            let mut pen: *mut GpPen = null_mut();
            if status_ok(GdipCreatePen1(self.col(color), width, UnitWorld, &mut pen)) {
                GdipSetPenStartCap(pen, LineCapRound);
                GdipSetPenEndCap(pen, LineCapRound);
                GdipSetPenLineJoin(pen, LineJoinRound);
                GdipDrawPath(self.g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    // ------------------------------------------------------------------
    // Clipping
    // ------------------------------------------------------------------

    pub fn clip_reset(&mut self) {
        self.clip = None;
        unsafe {
            GdipResetClip(self.g);
        }
    }

    // ------------------------------------------------------------------
    // Text
    // ------------------------------------------------------------------

    pub fn measure(&mut self, text: &str, size: f32, weight: u8) -> f32 {
        match self.surface {
            Some(s) if !text.is_empty() => unsafe { (*self.fonts).measure(text, size, weight, s.scale) },
            _ => 0.0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text(&mut self, text: &str, x: f32, y: f32, w: f32, h: f32, size: f32, weight: u8, color: u32, align: Align, wrap: bool) {
        let Some(surface) = self.surface else { return };
        if text.is_empty() || w <= 0.0 {
            return;
        }
        let (x, y) = self.px(x, y);
        let color = self.col(color);
        unsafe {
            // Shapes drawn so far must be in the bitmap before text goes on top.
            GdipFlush(self.g, FlushIntentionSync);
            (*self.fonts).draw(&surface, self.clip, text, (x, y, w, h), size, weight, color, align, wrap);
        }
    }

    /// Single-line text. `y`/`h` is the vertical box; text is centred in it.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        weight: u8,
        color: u32,
        align: Align,
    ) {
        self.draw_text(text, x, y, w, h, size, weight, color, align, false);
    }

    /// Multi-line, wrapping text aligned to the top of the box.
    #[allow(clippy::too_many_arguments)]
    pub fn text_wrap(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        size: f32,
        weight: u8,
        color: u32,
    ) {
        self.draw_text(text, x, y, w, h, size, weight, color, Align::Left, true);
    }

    // ------------------------------------------------------------------
    // Images
    // ------------------------------------------------------------------

    pub fn draw_art(&mut self, art: &ArtImages, x: f32, y: f32, size: f32) {
        self.draw_picture(if size <= ART_SMALL { &art.small } else { &art.large }, x, y, size, size);
    }

    pub fn draw_picture(&mut self, picture: &Picture, x: f32, y: f32, w: f32, h: f32) {
        let (x, y) = self.px(x, y);
        unsafe {
            GdipDrawImageRect(self.g, picture.0 as *mut GpImage, x, y, w, h);
        }
    }
}