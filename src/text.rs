// Text drawing with DirectWrite. GDI+ text is thin and jagged at the sizes the
// island uses, most of all in Arabic. Every string is turned into a coverage
// mask once, kept in a cache and then blended straight into the island bitmap.

use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use windows::core::{implement, w, IUnknown, IUnknownImpl, Ref, Result, BOOL, PCWSTR};
use windows::Win32::Graphics::DirectWrite::*;

use crate::gfx::Align;

/// Glyph coverage of one string, placed relative to its text box.
struct Mask {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    a: Vec<u8>,
}

/// Receives the glyphs of a text layout and turns them into masks.
#[implement(IDWriteTextRenderer)]
struct GlyphSink {
    factory: IDWriteFactory2,
    parts: Arc<Mutex<Vec<Mask>>>,
}

impl IDWritePixelSnapping_Impl for GlyphSink_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> {
        Ok(BOOL(0))
    }
    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> Result<()> {
        let identity = DWRITE_MATRIX { m11: 1.0, m12: 0.0, m21: 0.0, m22: 1.0, dx: 0.0, dy: 0.0 };
        unsafe { transform.write(identity) };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for GlyphSink_Impl {
    fn DrawGlyphRun(
        &self,
        _: *const c_void,
        x: f32,
        y: f32,
        measuring: DWRITE_MEASURING_MODE,
        run: *const DWRITE_GLYPH_RUN,
        _: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _: Ref<IUnknown>,
    ) -> Result<()> {
        unsafe {
            if (*run).glyphCount == 0 {
                return Ok(());
            }
            // A baseline on a whole pixel keeps the horizontal strokes sharp.
            let analysis = self.factory.CreateGlyphRunAnalysis(
                run,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                measuring,
                DWRITE_GRID_FIT_MODE_ENABLED,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                x,
                y.round(),
            )?;
            let r = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w > 0 && h > 0 {
                let mut a = vec![0u8; (w * h) as usize];
                analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &r, &mut a)?;
                if let Ok(mut parts) = self.parts.lock() {
                    parts.push(Mask { x: r.left, y: r.top, w, h, a });
                }
            }
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> Result<()> {
        Ok(())
    }
    /// The "…" of a shortened text.
    fn DrawInlineObject(&self, _: *const c_void, x: f32, y: f32, object: Ref<IDWriteInlineObject>, sideways: BOOL, rtl: BOOL, _: Ref<IUnknown>) -> Result<()> {
        let renderer: IDWriteTextRenderer = self.to_interface();
        if let Some(object) = object.as_ref() {
            unsafe { object.Draw(None, &renderer, x, y, sideways.as_bool(), rtl.as_bool(), None)? };
        }
        Ok(())
    }
}

/// How a string is laid out, in physical pixels.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Style {
    /// Font size in 1/64 pixel.
    size: u32,
    weight: u8,
    align: Align,
    wrap: bool,
    w: i32,
    h: i32,
}

/// The weight that stands for the icon font of Windows.
pub const ICON: u8 = 9;

/// Icons that Windows 10 may not have, and older ones that look alike.
const OLDER_ICONS: [(char, char); 5] = [
    ('\u{F5B0}', '\u{E768}'),
    ('\u{F8AE}', '\u{E769}'),
    ('\u{F8AC}', '\u{E892}'),
    ('\u{F8AD}', '\u{E893}'),
    ('\u{F0E3}', '\u{E77F}'),
];

struct Engine {
    factory: IDWriteFactory2,
    /// Name of the icon font, and the icons that it does not have.
    icons: PCWSTR,
    missing: Vec<char>,
    sink: IDWriteTextRenderer,
    parts: Arc<Mutex<Vec<Mask>>>,
    formats: HashMap<(u32, u8), (IDWriteTextFormat, IDWriteInlineObject)>,
    /// Letters of equal width.
    mono: bool,
}

impl Engine {
    fn new() -> Result<Self> {
        let factory: IDWriteFactory2 = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let parts = Arc::new(Mutex::new(Vec::new()));
        let sink = GlyphSink { factory: factory.clone(), parts: parts.clone() }.into();
        // Windows 11 has the first one, Windows 10 the second.
        let fonts = [w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets")];
        let found = fonts.into_iter().find_map(|name| Some((name, unsafe { lacks(&factory, name) }?)));
        let (icons, missing) = found.unwrap_or((fonts[1], Vec::new()));
        Ok(Engine { factory, icons, missing, sink, parts, formats: HashMap::new(), mono: false })
    }

    unsafe fn layout(&mut self, text: &str, s: Style) -> Result<IDWriteTextLayout> {
        let key = (s.size, s.weight);
        if !self.formats.contains_key(&key) {
            let weight = match s.weight {
                0 | ICON => DWRITE_FONT_WEIGHT_NORMAL,
                1 => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                _ => DWRITE_FONT_WEIGHT_BOLD,
            };
            let format = self.factory.CreateTextFormat(
                match s.weight {
                    ICON => self.icons,
                    _ if self.mono => w!("Consolas"),
                    _ => w!("Segoe UI"),
                },
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                s.size as f32 / 64.0,
                w!("en-us"),
            )?;
            let dots = self.factory.CreateEllipsisTrimmingSign(&format)?;
            self.formats.insert(key, (format, dots));
        }
        let (format, dots) = &self.formats[&key];
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = self.factory.CreateTextLayout(&wide, format, s.w as f32, s.h as f32)?;
        // Arabic and Hebrew read from the right, so a long title must lose its
        // end on the left. "Left" still means the left edge of the box.
        let rtl = is_rtl(text);
        if rtl {
            layout.SetReadingDirection(DWRITE_READING_DIRECTION_RIGHT_TO_LEFT)?;
        }
        layout.SetTextAlignment(match (s.align, rtl) {
            (Align::Center, _) => DWRITE_TEXT_ALIGNMENT_CENTER,
            (Align::Left, false) | (Align::Right, true) => DWRITE_TEXT_ALIGNMENT_LEADING,
            _ => DWRITE_TEXT_ALIGNMENT_TRAILING,
        })?;
        if !s.wrap {
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            layout.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        }
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        layout.SetTrimming(&trimming, dots)?;
        Ok(layout)
    }

    fn width(&mut self, text: &str, s: Style) -> Result<f32> {
        unsafe {
            let layout = self.layout(text, s)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok(m.widthIncludingTrailingWhitespace)
        }
    }

    fn render(&mut self, text: &str, s: Style) -> Result<Mask> {
        let drawn = unsafe { self.layout(text, s).and_then(|l| l.Draw(None, &self.sink, 0.0, 0.0)) };
        let parts = self.parts.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default();
        drawn.map(|_| join(&parts))
    }
}

/// The icons that this font does not have, or None if there is no such font.
unsafe fn lacks(factory: &IDWriteFactory2, name: PCWSTR) -> Option<Vec<char>> {
    let mut fonts = None;
    factory.GetSystemFontCollection(&mut fonts, false).ok()?;
    let fonts = fonts?;
    let (mut index, mut exists) = (0, BOOL(0));
    fonts.FindFamilyName(name, &mut index, &mut exists).ok()?;
    if !exists.as_bool() {
        return None;
    }
    let font = fonts.GetFontFamily(index).ok()?.GetFont(0).ok()?;
    let has = |icon: char| font.HasCharacter(icon as u32).is_ok_and(|b| b.as_bool());
    Some(OLDER_ICONS.iter().map(|(icon, _)| *icon).filter(|icon| !has(*icon)).collect())
}

/// One mask that covers all the glyph runs.
fn join(parts: &[Mask]) -> Mask {
    let x = parts.iter().map(|p| p.x).min().unwrap_or(0);
    let y = parts.iter().map(|p| p.y).min().unwrap_or(0);
    let w = parts.iter().map(|p| p.x + p.w).max().unwrap_or(0) - x;
    let h = parts.iter().map(|p| p.y + p.h).max().unwrap_or(0) - y;
    let mut a = vec![0u8; (w * h) as usize];
    for p in parts {
        for row in 0..p.h {
            let from = (row * p.w) as usize;
            let to = ((p.y - y + row) * w + p.x - x) as usize;
            let src = &p.a[from..from + p.w as usize];
            for (d, s) in a[to..to + p.w as usize].iter_mut().zip(src) {
                *d = (*d).max(*s);
            }
        }
    }
    Mask { x, y, w, h, a }
}

/// Direction of the first letter that has one.
pub fn is_rtl(text: &str) -> bool {
    text.chars()
        .find_map(|c| match c as u32 {
            // The mark at the start of Arabic texts that begin with a Latin word.
            0x200F => Some(true),
            0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE => Some(true),
            _ if c.is_alphabetic() => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// Area that text may touch, in pixels. The top corners can be square.
#[derive(Clone, Copy)]
pub struct Clip {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    pub round_top: bool,
}

impl Clip {
    /// Visible columns of a pixel row.
    fn row(&self, y: i32) -> (i32, i32) {
        let cy = y as f32 + 0.5;
        if cy < self.y || cy > self.y + self.h {
            return (0, 0);
        }
        let above = if self.round_top { self.y + self.r - cy } else { 0.0 };
        let past = (cy - (self.y + self.h - self.r)).max(above).max(0.0);
        let inset = self.r - (self.r * self.r - past * past).max(0.0).sqrt();
        ((self.x + inset).round() as i32, (self.x + self.w - inset).round() as i32)
    }
}

/// The pixels to draw on (premultiplied BGRA) and logical * scale + offset.
#[derive(Clone, Copy)]
pub struct Surface {
    pub bits: *mut u8,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub dx: f32,
    pub dy: f32,
}

/// Fonts, measured widths and finished masks.
pub struct Fonts {
    engine: Option<Engine>,
    widths: HashMap<(String, u32, u8), f32>,
    masks: HashMap<(String, Style), Rc<Mask>>,
}

/// The largest page (calendar) needs about 70 strings.
const CACHE_LIMIT: usize = 400;

impl Fonts {
    pub fn new() -> Self {
        Fonts { engine: Engine::new().ok(), widths: HashMap::new(), masks: HashMap::new() }
    }

    /// Switch between the usual letters and those of equal width. True when
    /// everything has to be measured again.
    pub fn set_mono(&mut self, mono: bool) -> bool {
        let Some(engine) = self.engine.as_mut().filter(|e| e.mono != mono) else { return false };
        engine.mono = mono;
        engine.formats.clear();
        self.widths.clear();
        self.masks.clear();
        true
    }

    /// This icon, or one that looks alike if the font does not have it.
    pub fn icon(&self, icon: char) -> char {
        if !self.engine.as_ref().is_some_and(|e| e.missing.contains(&icon)) {
            return icon;
        }
        OLDER_ICONS.iter().find(|(new, _)| *new == icon).map_or(icon, |(_, old)| *old)
    }

    /// Width of a single line, in logical units.
    pub fn measure(&mut self, text: &str, size: f32, weight: u8, scale: f32) -> f32 {
        let size = (size * scale * 64.0).round() as u32;
        let key = (text.to_string(), size, weight);
        if let Some(w) = self.widths.get(&key) {
            return w / scale;
        }
        let style = Style { size, weight, align: Align::Left, wrap: false, w: 100_000, h: 1000 };
        let width = self.engine.as_mut().and_then(|e| e.width(text, style).ok()).unwrap_or(0.0).ceil();
        if self.widths.len() >= CACHE_LIMIT {
            self.widths.clear();
        }
        self.widths.insert(key, width);
        width / scale
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        surface: &Surface,
        clip: Option<Clip>,
        text: &str,
        (x, y, w, h): (f32, f32, f32, f32),
        size: f32,
        weight: u8,
        color: u32,
        align: Align,
        wrap: bool,
    ) {
        let scale = surface.scale;
        let style = Style {
            size: (size * scale * 64.0).round() as u32,
            weight,
            align,
            wrap,
            w: (w * scale).round().max(1.0) as i32,
            h: (h * scale).round().max(1.0) as i32,
        };
        let key = (text.to_string(), style);
        let mask = match self.masks.get(&key) {
            Some(mask) => mask.clone(),
            None => {
                let Some(Ok(mask)) = self.engine.as_mut().map(|e| e.render(text, style)) else {
                    return;
                };
                if self.masks.len() >= CACHE_LIMIT {
                    self.masks.clear();
                }
                let mask = Rc::new(mask);
                self.masks.insert(key, mask.clone());
                mask
            }
        };
        let left = (x * scale + surface.dx).round() as i32 + mask.x;
        // Letters sit a little below the middle of a line box; lift them so
        // they look centred in buttons and pills.
        let lift = if wrap || weight == ICON { 0.0 } else { (size * scale * 0.05).round() };
        let top = (y * scale + surface.dy).round() as i32 + mask.y - lift as i32;
        unsafe { blend(surface, clip, &mask, left, top, color) };
    }
}

unsafe fn blend(s: &Surface, clip: Option<Clip>, mask: &Mask, left: i32, top: i32, color: u32) {
    let table = coverage_table(color);
    let rgb = [color & 0xFF, (color >> 8) & 0xFF, (color >> 16) & 0xFF, 255];
    for row in 0..mask.h {
        let y = top + row;
        if y < 0 || y >= s.height {
            continue;
        }
        let (min, max) = clip.map_or((0, s.width), |c| c.row(y));
        let from = left.max(min).max(0);
        let to = (left + mask.w).min(max).min(s.width);
        for x in from..to {
            let a = table[mask.a[(row * mask.w + x - left) as usize] as usize] as u32;
            if a == 0 {
                continue;
            }
            let px = s.bits.add((y as usize * s.width as usize + x as usize) * 4);
            for (k, c) in rgb.iter().enumerate() {
                let d = *px.add(k) as u32;
                *px.add(k) = ((c * a + d * (255 - a) + 127) / 255) as u8;
            }
        }
    }
}

/// Opacity for every coverage value. Like Direct2D, this evens out how heavy
/// light text on dark (most of the island) and dark text on light look.
fn coverage_table(color: u32) -> [u8; 256] {
    let c = |shift: u32| ((color >> shift) & 0xFF) as f32 / 255.0;
    let light = 0.30 * c(16) + 0.59 * c(8) + 0.11 * c(0);
    let contrast = (3.0 - 4.0 * light).clamp(0.0, 1.0);
    // Direct2D's correction curve for its default gamma of 1.8.
    let slope = 0.1469 * light - 0.8911;
    let base = 1.4644 * light - 0.3234;
    let opacity = c(24);
    std::array::from_fn(|i| {
        let a = i as f32 / 255.0;
        let a = a * (contrast + 1.0) / (a * contrast + 1.0);
        let a = a + a * (1.0 - a) * (slope * a + base);
        (a.clamp(0.0, 1.0) * opacity * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG_ARABIC: &str = "ليه لسة بنشتري بلايستيشن في السنة دي";

    fn style(size: u32, w: i32) -> Style {
        Style { size: size * 64, weight: 1, align: Align::Left, wrap: false, w, h: 20 }
    }

    #[test]
    fn text_direction_follows_the_first_letter() {
        assert!(is_rtl(LONG_ARABIC));
        assert!(is_rtl("12 - قانون كولوم (Physics)"));
        assert!(!is_rtl("Khaled - قانون كولوم"));
        assert!(!is_rtl("4:26"));
    }

    #[test]
    fn a_mask_is_smooth_and_long_text_stays_in_its_box() {
        let mut engine = Engine::new().unwrap();
        for text in ["A long title that cannot fit in here", LONG_ARABIC] {
            let full = engine.width(text, style(13, 100_000)).unwrap();
            assert!(full > 110.0, "{full}");
            let mask = engine.render(text, style(13, 100)).unwrap();
            assert!(mask.w > 80 && mask.x >= -1 && mask.x + mask.w <= 101, "{} {}", mask.x, mask.w);
            assert!(mask.y >= 0 && mask.y + mask.h <= 20);
            let soft = mask.a.iter().filter(|a| (1..255).contains(*a)).count();
            assert!(soft > 50 && mask.a.iter().any(|a| *a > 230));
        }
    }

    #[test]
    fn icons_come_from_the_icon_font() {
        let mut fonts = Fonts::new();
        for (new, old) in OLDER_ICONS {
            assert!([new, old].contains(&fonts.icon(new)));
        }
        // Icons are as wide as their size. Boxes for unknown letters are not.
        for icon in ['\u{E80F}', '\u{E713}', fonts.icon('\u{F5B0}')] {
            assert_eq!(fonts.measure(&icon.to_string(), 16.0, ICON, 1.0), 16.0);
        }
    }

    #[test]
    fn full_and_empty_coverage_are_kept() {
        for color in [0xFFFF_FFFF, 0xFF00_0000, 0xFF7C_D8FF] {
            let t = coverage_table(color);
            assert_eq!((t[0], t[255]), (0, 255));
            assert!(t.windows(2).all(|p| p[0] <= p[1]));
        }
        assert_eq!(coverage_table(0x80FF_FFFF)[255], 128);
    }
}
