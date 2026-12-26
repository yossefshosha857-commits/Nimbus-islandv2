// The body of the island, drawn pixel by pixel: glass that shows what is behind
// it, or a painted surface. GDI+ can neither bend light at an edge
// nor soften a shadow.

use std::arch::x86_64::*;
use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

use crate::glass::{blend, brightness, shade, Backdrop, Shade};
use crate::text::Surface;
use crate::theme::{channels, Body, Look};
use crate::util::lerp;

/// Everything is in pixels of the surface.
pub struct Panel<'a> {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    pub scale: f32,
    pub look: &'a Look,
    /// The screen behind it, and where the surface is on the screen.
    pub back: Option<(&'a Backdrop, i32, i32)>,
    pub alpha: f32,
    /// Strength of the shadow and of the outline, 0 to 1.
    pub shadow: f32,
    pub line: f32,
    /// Grows out of the edge of the screen instead of floating below it.
    pub hang: bool,
    /// The corners are cut off instead of round.
    pub cut: bool,
}

impl Panel<'_> {
    /// How far the top corners of a hanging island curve outwards.
    fn flare(&self) -> f32 {
        if !self.hang {
            return 0.0;
        }
        (self.h * 0.28).min(8.0 * self.scale).min(self.look.corner * self.scale)
    }
}

/// How far the shadow reaches, how far it moves down and how dark it is.
const SHADOW: (f32, f32, f32) = (9.0, 2.0, 0.34);
/// Width of the edge where the glass bends the light, and by how much.
const BEND: (f32, f32) = (13.0, 20.0);

/// Glass in front of the colour `c`. Bright things are dimmed more.
#[inline(always)]
fn through(tint: Shade, dark: f32, bright: f32, c: Shade) -> Shade {
    blend(c, tint, lerp(dark, bright, brightness(c) / 255.0))
}

fn paint(color: u32) -> Shade {
    let [r, g, b] = channels(color);
    shade(b, g, r)
}

const fn opacity(color: u32) -> f32 {
    (color >> 24) as f32 / 255.0
}

/// The soft part of the body as a coarse picture, which is stretched smoothly.
struct Plate {
    /// Centre of the first cell and the distance between two.
    x: f32,
    y: f32,
    step: f32,
    per_step: f32,
    w: usize,
    h: usize,
    cells: Vec<Shade>,
    alpha: f32,
}

impl Plate {
    fn new(p: &Panel) -> Plate {
        match &p.look.body {
            Body::Glass { tint, dark, bright, alone } => {
                let (tint, white) = (paint(*tint), shade(255.0, 255.0, 255.0));
                let Some((back, sx, sy)) = p.back else {
                    let cells = vec![tint; 4];
                    let step = p.w.max(p.h);
                    return Plate { x: p.x, y: p.y, step, per_step: 1.0 / step, w: 2, h: 2, cells, alpha: *alone };
                };
                let deep = &back.deep;
                // Only the part that is under the panel.
                let (ox, oy) = ((back.left - sx) as f32, (back.top - sy) as f32);
                let first = |from: f32, o: f32, n: usize| (((from - o) / deep.step - 1.5).max(0.0) as usize).min(n - 1);
                let last = |to: f32, o: f32, n: usize| (((to - o) / deep.step + 1.5).max(0.0) as usize).min(n - 1);
                let flare = p.flare();
                let (x0, x1) = (first(p.x - flare, ox, deep.w), last(p.x + p.w + flare, ox, deep.w));
                let (y0, y1) = (first(p.y, oy, deep.h), last(p.y + p.h, oy, deep.h));
                let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
                let mut cells = Vec::with_capacity(w * h);
                let y = oy + (y0 as f32 + 0.5) * deep.step;
                for row in 0..h {
                    // The upper half catches some light.
                    let place = (y + row as f32 * deep.step - p.y) / p.h;
                    let sheen = (1.0 - place * 1.8).clamp(0.0, 1.0) * if p.look.light { 0.25 } else { 0.07 };
                    for c in &deep.cells[(y0 + row) * deep.w + x0..][..w] {
                        cells.push(blend(through(tint, *dark, *bright, *c), white, sheen));
                    }
                }
                let (x, step) = (ox + (x0 as f32 + 0.5) * deep.step, deep.step);
                Plate { x, y, step, per_step: 1.0 / step, w, h, cells, alpha: 1.0 }
            }
            Body::Paint { top, bottom, glows } => {
                let step = 4.0 * p.scale;
                let (w, h) = ((p.w / step) as usize + 2, (p.h / step) as usize + 2);
                let (top, bottom) = (paint(*top), paint(*bottom));
                let mut cells = Vec::with_capacity(w * h);
                for row in 0..h {
                    let fy = (row as f32 * step / p.h).min(1.0);
                    for col in 0..w {
                        let fx = col as f32 * step / p.w;
                        let mut c = blend(top, bottom, fy);
                        for g in *glows {
                            let (dx, dy) = ((fx - g.at.0) / g.size.0, (fy - g.at.1) / g.size.1);
                            let k = (1.0 - dx * dx - dy * dy).max(0.0);
                            if k > 0.0 {
                                c = blend(c, paint(g.color), k * k * opacity(g.color));
                            }
                        }
                        cells.push(c);
                    }
                }
                Plate { x: p.x, y: p.y, step, per_step: 1.0 / step, w, h, cells, alpha: 1.0 }
            }
        }
    }

    /// One row of cells at the height `y`.
    fn row(&self, y: f32, out: &mut Vec<Shade>) {
        let g = ((y - self.y) / self.step).clamp(0.0, (self.h - 1) as f32);
        let (i, f) = (g as usize, g.fract());
        let (a, b) = (&self.cells[i * self.w..], &self.cells[(i + 1).min(self.h - 1) * self.w..]);
        out.clear();
        out.extend((0..self.w).map(|n| blend(a[n], b[n], f)));
    }

    #[inline(always)]
    fn across(&self, row: &[Shade], x: f32) -> Shade {
        let g = ((x - self.x) * self.per_step).clamp(0.0, (self.w - 1) as f32);
        let i = g as usize;
        blend(row[i], row[(i + 1).min(self.w - 1)], g - i as f32)
    }
}

/// Smallest steps between two shades, spread so that no bands are visible.
const DITHER: [[f32; 4]; 4] = [
    [0.03, 0.53, 0.16, 0.66],
    [0.78, 0.28, 0.91, 0.41],
    [0.22, 0.72, 0.09, 0.59],
    [0.97, 0.47, 0.84, 0.34],
];

#[inline(always)]
unsafe fn pack(c: __m128) -> __m128i {
    let n = _mm_cvttps_epi32(c);
    let n = _mm_packs_epi32(n, n);
    _mm_packus_epi16(n, n)
}

/// Put a colour with an opacity on top of a pixel.
#[inline(always)]
unsafe fn put(s: &Surface, x: i32, y: i32, c: Shade, a: f32) {
    let at = s.bits.add((y as usize * s.width as usize + x as usize) * 4) as *mut i32;
    let none = _mm_setzero_si128();
    let old = _mm_unpacklo_epi16(_mm_unpacklo_epi8(_mm_cvtsi32_si128(at.read_unaligned()), none), none);
    let sum = _mm_add_ps(_mm_mul_ps(c, _mm_set1_ps(a)), _mm_mul_ps(_mm_cvtepi32_ps(old), _mm_set1_ps(1.0 - a)));
    let d = DITHER[(y & 3) as usize][(x & 3) as usize];
    let new = pack(_mm_add_ps(sum, _mm_setr_ps(d, d, d, 0.5)));
    // Rounding may not make a colour stronger than its opacity.
    let limit = _mm_shufflelo_epi16::<0>(_mm_unpacklo_epi8(_mm_srli_epi64::<24>(new), _mm_srli_epi64::<24>(new)));
    at.write_unaligned(_mm_cvtsi128_si32(_mm_min_epu8(new, limit)));
}

/// A piece of a row that covers what was there before.
#[inline(always)]
unsafe fn cover_row(s: &Surface, plate: &Plate, cells: &[Shade], y: i32, from: i32, to: i32) {
    let row = (s.bits as *mut i32).add(y as usize * s.width as usize);
    let dither = DITHER[(y & 3) as usize].map(|d| _mm_set1_ps(d));
    for x in from..to {
        let c = plate.across(cells, x as f32 + 0.5);
        let c = pack(_mm_add_ps(c, dither[(x & 3) as usize]));
        row.add(x as usize).write_unaligned(_mm_cvtsi128_si32(c) | 0xFF00_0000u32 as i32);
    }
}

pub fn draw(s: &Surface, p: &Panel) {
    if p.w < 1.0 || p.h < 1.0 || p.alpha <= 0.0 {
        return;
    }
    let glass = p.look.is_glass() && p.back.is_some();
    let (hw, hh) = (p.w / 2.0, p.h / 2.0);
    let (cx, cy) = (p.x + hw, p.y + hh);
    let flare = p.flare();
    let r = p.r.min(hw).min(if p.hang { p.h - flare } else { hh });
    let line_w = (p.look.line_w * p.scale).max(1.0);
    let band = if glass { (BEND.0 * p.scale).min(hh * 0.8).min(r.max(1.0)) } else { (line_w + 1.0).min(hh) };
    let plate = Plate::new(p);
    let line = paint(p.look.line);
    let line_a = opacity(p.look.line) * p.line;
    let (black, white) = (shade(0.0, 0.0, 0.0), shade(255.0, 255.0, 255.0));
    let tint = match p.look.body {
        Body::Glass { tint, .. } => paint(tint),
        Body::Paint { .. } => black,
    };
    let solid = plate.alpha * p.alpha >= 1.0;
    let (reach, drop, dark) = (SHADOW.0 * p.scale, SHADOW.1 * p.scale, SHADOW.2 * p.shadow);

    // Distance to the outline (negative inside) and the direction outwards.
    let outline = |dx: f32, dy: f32| -> (f32, f32, f32) {
        let below_top = (dy + hh).max(0.0);
        if p.hang && below_top < flare {
            // The body ends at a circle that lies beside it.
            let (ex, ey) = (hw + flare - dx.abs(), flare - below_top);
            if ex < 0.0 {
                return (ex.hypot(below_top), dx.signum(), 0.0);
            }
            let len = ex.hypot(ey).max(0.001);
            return (flare - len, ex / len * dx.signum(), ey / len);
        }
        // The top of a hanging island is not an edge.
        let (qx, qy) = (dx.abs() - (hw - r), if p.hang { dy } else { dy.abs() } - (hh - r));
        if p.cut {
            let corner = (qx + qy - r) * FRAC_1_SQRT_2;
            if corner > qx.max(qy) - r {
                return (corner, FRAC_1_SQRT_2 * dx.signum(), FRAC_1_SQRT_2 * dy.signum());
            }
        } else if qx > 0.0 && qy > 0.0 {
            let len = (qx * qx + qy * qy).sqrt();
            return (len - r, qx / len * dx.signum(), qy / len * dy.signum());
        }
        if qx > qy {
            (qx - r, dx.signum(), 0.0)
        } else {
            (qy - r, 0.0, dy.signum())
        }
    };

    let room = if dark > 0.0 { reach + drop } else { 1.0 };
    let (from_x, to_x) = (((p.x - room) as i32).max(0), ((p.x + p.w + room).ceil() as i32).min(s.width));
    let (from_y, to_y) = (((p.y - room) as i32).max(0), ((p.y + p.h + room).ceil() as i32).min(s.height));
    let mut cells = Vec::new();
    for y in from_y..to_y {
        let py = y as f32 + 0.5;
        let dy = py - cy;
        plate.row(py, &mut cells);

        // The middle of the row needs neither edge nor shadow.
        let to_end = if p.hang { dy } else { dy.abs() };
        let qy = to_end - (hh - r);
        let inner = r - band;
        let half = if to_end >= hh - band {
            0.0
        } else if qy <= 0.0 && !p.cut {
            hw - band
        } else if p.cut {
            // Away from the cut corner by the same distance as from the sides.
            (hw - qy.max(0.0) - band * SQRT_2).min(hw - band)
        } else {
            hw - r + (inner * inner - qy * qy).max(0.0).sqrt()
        };
        let (mid_a, mid_b) = ((cx - half).ceil() as i32, (cx + half).floor() as i32);

        let mut x = from_x;
        while x < to_x {
            if x >= mid_a && x < mid_b {
                let end = mid_b.min(to_x);
                if solid {
                    unsafe { cover_row(s, &plate, &cells, y, x, end) };
                } else {
                    for x in x..end {
                        unsafe { put(s, x, y, plate.across(&cells, x as f32 + 0.5), plate.alpha * p.alpha) };
                    }
                }
                x = mid_b;
                continue;
            }
            let px = x as f32 + 0.5;
            let (d, nx, ny) = outline(px - cx, dy);
            let cover = (0.5 - d).clamp(0.0, 1.0);
            if cover < 1.0 && dark > 0.0 {
                let away = outline(px - cx, dy - drop).0.max(0.0);
                let k = (1.0 - away / reach).max(0.0);
                if k > 0.0 {
                    // Under see-through glass there is no shadow.
                    unsafe { put(s, x, y, black, dark * k * k * (1.0 - cover) * p.alpha) };
                }
            }
            if cover > 0.0 {
                let mut c = plate.across(&cells, px);
                let near = 1.0 - (-d / band).clamp(0.0, 1.0);
                if glass {
                    if let (Some((back, sx, sy)), Body::Glass { dark, bright, .. }) = (p.back, &p.look.body) {
                        // The rounded edge shows a piece from further inside.
                        let bend = near * near * BEND.1 * p.scale;
                        let (ox, oy) = ((back.left - sx) as f32, (back.top - sy) as f32);
                        let seen = back.soft.at(px - nx * bend - ox, py - ny * bend - oy);
                        c = blend(c, through(tint, *dark * 0.8, *bright * 0.9, seen), near * 0.9);
                    }
                }
                // Light from the upper left shines on that edge and on the
                // opposite one.
                let shine = if p.look.is_glass() && line_w < 1.5 * p.scale {
                    let facing = nx * 0.55 + ny * 0.835;
                    0.32 + 0.68 * facing * facing
                } else {
                    1.0
                };
                let glint = if p.look.is_glass() { near * near * near * 0.13 * shine } else { 0.0 };
                let on_line = (0.5 + d + line_w).clamp(0.0, 1.0) * line_a * shine;
                c = blend(blend(c, white, glint), line, on_line);
                let a = lerp(plate.alpha, 1.0, on_line);
                unsafe { put(s, x, y, c, a * cover * p.alpha) };
            }
            x += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::tests::{contrast, over};
    use crate::theme::{Palette, LOOKS, THEMES};

    /// Draw one panel in the middle of an empty surface.
    fn drawn(theme: usize, screen: Option<[u8; 3]>, w: f32, h: f32, hang: bool) -> (Vec<u8>, i32) {
        shaped(theme, screen, w, h, hang, false)
    }

    fn shaped(theme: usize, screen: Option<[u8; 3]>, w: f32, h: f32, hang: bool, cut: bool) -> (Vec<u8>, i32) {
        let (sw, sh) = (w as i32 + 40, h as i32 + 40);
        let back = screen.map(|[r, g, b]| {
            let pixels = [b, g, r, 0].repeat((sw * sh) as usize);
            Backdrop::new(&pixels, sw as usize, sh as usize, 100, 50, 1.0).unwrap()
        });
        let mut bits = vec![0u8; (sw * sh * 4) as usize];
        let s = Surface { bits: bits.as_mut_ptr(), width: sw, height: sh, scale: 1.0, dx: 0.0, dy: 0.0 };
        let look = THEMES[theme].look.unwrap();
        let back = back.as_ref().map(|b| (b, 100, 50));
        let y = if hang { 0.0 } else { 20.0 };
        draw(&s, &Panel { x: 20.0, y, w, h, r: (h / 2.0).min(28.0), scale: 1.0, look, back, alpha: 1.0, shadow: 1.0, line: 1.0, hang, cut });
        (bits, sw)
    }

    fn floating(theme: usize, screen: Option<[u8; 3]>, w: f32, h: f32) -> (Vec<u8>, i32) {
        drawn(theme, screen, w, h, false)
    }

    fn pixel((bits, sw): &(Vec<u8>, i32), x: i32, y: i32) -> [u8; 4] {
        let at = ((y * sw + x) * 4) as usize;
        [bits[at + 2], bits[at + 1], bits[at], bits[at + 3]]
    }

    #[test]
    fn a_panel_is_solid_inside_and_ends_at_its_outline() {
        for theme in 0..LOOKS {
            for (w, h) in [(150.0, 32.0), (344.0, 226.0)] {
                let d = floating(theme, Some([90, 120, 160]), w, h);
                let name = THEMES[theme].name;
                assert_eq!(pixel(&d, 20 + w as i32 / 2, 20 + h as i32 / 2)[3], 255, "{name}");
                assert_eq!(pixel(&d, 1, 1)[3], 0, "{name}");
                // The corner is round, the shadow under the panel is soft.
                assert!(pixel(&d, 21, 21)[3] < 120, "{name}");
                let under = pixel(&d, 20 + w as i32 / 2, 20 + h as i32 + 3)[3];
                assert!((10..120).contains(&under), "{name} {under}");
                // No colour may be stronger than its opacity.
                assert!(d.0.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])), "{name}");
            }
        }
    }

    #[test]
    fn a_hanging_panel_grows_out_of_the_edge_of_the_screen() {
        for theme in 0..LOOKS {
            for (w, h) in [(96.0, 5.0), (150.0, 32.0), (344.0, 226.0)] {
                let d = drawn(theme, Some([90, 120, 160]), w, h, true);
                let name = THEMES[theme].name;
                let (left, right, bottom) = (20, 20 + w as i32 - 1, h as i32);
                // Closed at the very top, also in the corners.
                assert!((left..=right).all(|x| pixel(&d, x, 0)[3] > 170), "{name}");
                // Wider at the top than below, the same on both sides.
                let width = |y: i32| (0..d.1).filter(|x| pixel(&d, *x, y)[3] > 170).count() as i32;
                if h > 20.0 {
                    assert!((w as i32 + 6..=w as i32 + 16).contains(&width(0)), "{name} {}", width(0));
                    assert!((width(14) - w as i32).abs() <= 1, "{name} {}", width(14));
                }
                for y in 0..bottom {
                    let (a, b) = (pixel(&d, left - 3, y)[3] as i32, pixel(&d, right + 3, y)[3] as i32);
                    assert!((a - b).abs() <= 2, "{name} {y}: {a} {b}");
                }
                assert!(d.0.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])), "{name}");
            }
        }
    }

    #[test]
    fn corners_can_be_cut_off() {
        for hang in [false, true] {
            for (w, h) in [(150.0, 32.0), (344.0, 226.0)] {
                let d = shaped(0, Some([90, 120, 160]), w, h, hang, true);
                let r = (h / 2.0f32).min(28.0) as i32;
                let (bottom, right) = (if hang { 0 } else { 20 } + h as i32, 20 + w as i32);
                // A straight line from one side to the other.
                for i in 1..r {
                    let inside = pixel(&d, right - r + i - 3, bottom - i - 1)[3];
                    let outside = pixel(&d, right - r + i + 3, bottom - i + 1)[3];
                    assert!(inside == 255 && outside < 130, "{w} {hang} {i}: {inside} {outside}");
                }
                let middle = pixel(&d, 20 + w as i32 / 2, bottom - h as i32 / 2);
                assert_eq!(middle[3], 255);
            }
        }
    }

    #[test]
    fn text_is_readable_on_every_look_over_any_window() {
        let screens = [[0, 0, 0], [255, 255, 255], [128, 128, 128], [255, 220, 0], [0, 120, 255], [255, 40, 40], [30, 200, 90]];
        for theme in 0..LOOKS {
            let p = Palette::new(theme);
            for screen in screens {
                for (w, h) in [(150.0, 32.0), (344.0, 226.0)] {
                    let d = floating(theme, Some(screen), w, h);
                    for (fx, fy) in [(0.15, 0.4), (0.15, 0.7), (0.5, 0.4), (0.5, 0.7), (0.85, 0.4), (0.85, 0.7)] {
                        let [r, g, b, _] = pixel(&d, 20 + (w * fx) as i32, 20 + (h * fy) as i32);
                        let back = [r, g, b].map(|v| v as f32);
                        let (one, two) = (contrast(over(back, p.text), back), contrast(over(back, p.text2), back));
                        let name = THEMES[theme].name;
                        assert!(one > 4.5 && two > 3.0, "{name} over {screen:?}: {back:?} {one} {two}");
                    }
                }
            }
        }
    }

    #[test]
    fn glass_without_a_picture_is_see_through() {
        let d = floating(0, None, 344.0, 32.0);
        let [r, g, b, a] = pixel(&d, 190, 36);
        assert!((180..200).contains(&a), "{a}");
        // Readable even over a white game.
        let seen = [r, g, b].map(|v| v as f32 + 255.0 - a as f32);
        assert!(contrast([250.0, 250.0, 252.0], seen) > 5.0, "{seen:?}");
    }
}
