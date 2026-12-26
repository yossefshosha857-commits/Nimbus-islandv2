// What is behind the island, softened as if seen through thick glass. A
// background thread takes the picture, so the island never waits for it.
//
// The picture comes from the magnifier of Windows. It can leave a window out,
// so the island does not see itself and still shows in screenshots and videos.

use std::arch::x86_64::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{w, BOOL};
use windows::Win32::Foundation::{COLORREF, HANDLE, HWND, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Gdi::HRGN;
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::Magnification::{
    MagInitialize, MagSetImageScalingCallback, MagSetWindowFilterList, MagSetWindowSource, MAGIMAGEHEADER,
    MW_FILTERMODE_EXCLUDE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, SetLayeredWindowAttributes,
    SetWindowPos, LWA_ALPHA, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, WINDOW_EX_STYLE, WS_CHILD, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

/// Blue, green, red and 255, worked on together. Every 64-bit PC can do this.
pub type Shade = __m128;

#[inline(always)]
pub fn shade(b: f32, g: f32, r: f32) -> Shade {
    unsafe { _mm_setr_ps(b, g, r, 255.0) }
}

/// `a` moved towards `b` by `t` (0..=1).
#[inline(always)]
pub fn blend(a: Shade, b: Shade, t: f32) -> Shade {
    unsafe { _mm_add_ps(a, _mm_mul_ps(_mm_sub_ps(b, a), _mm_set1_ps(t))) }
}

/// How bright it looks, 0 to 255.
#[inline(always)]
pub fn brightness(c: Shade) -> f32 {
    unsafe {
        let v = _mm_mul_ps(c, _mm_setr_ps(0.0722, 0.7152, 0.2126, 0.0));
        let v = _mm_add_ps(v, _mm_movehl_ps(v, v));
        _mm_cvtss_f32(_mm_add_ss(v, _mm_shuffle_ps::<1>(v, v)))
    }
}

/// A small picture. Every cell stands for `step` x `step` pixels of the screen.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub step: f32,
    pub cells: Vec<Shade>,
}

impl Image {
    /// Half the size, every cell the average of four.
    fn half(&self) -> Image {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let mut cells = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let at = |dx: usize, dy: usize| {
                    self.cells[(y * 2 + dy).min(self.h - 1) * self.w + (x * 2 + dx).min(self.w - 1)]
                };
                let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
                cells.push(blend(blend(a, b, 0.5), blend(c, d, 0.5), 0.5));
            }
        }
        Image { w, h, step: self.step * 2.0, cells }
    }

    /// Several box blurs in a row are as smooth as a real lens.
    fn blur(&mut self, radius: usize, times: usize) {
        let mut line = Vec::new();
        for _ in 0..times {
            for y in 0..self.h {
                blur_line(&mut self.cells, y * self.w, 1, self.w, radius, &mut line);
            }
            for x in 0..self.w {
                blur_line(&mut self.cells, x, self.w, self.h, radius, &mut line);
            }
        }
    }

    /// Colour at a place given in screen pixels from the corner of the picture.
    #[inline]
    pub fn at(&self, x: f32, y: f32) -> Shade {
        let gx = (x / self.step - 0.5).clamp(0.0, (self.w - 1) as f32);
        let gy = (y / self.step - 0.5).clamp(0.0, (self.h - 1) as f32);
        let (ix, iy) = (gx as usize, gy as usize);
        let (fx, fy) = (gx - ix as f32, gy - iy as f32);
        let (jx, jy) = ((ix + 1).min(self.w - 1), (iy + 1).min(self.h - 1));
        let (a, b) = (self.cells[iy * self.w + ix], self.cells[iy * self.w + jx]);
        let (c, d) = (self.cells[jy * self.w + ix], self.cells[jy * self.w + jx]);
        blend(blend(a, b, fx), blend(c, d, fx), fy)
    }
}

fn blur_line(cells: &mut [Shade], start: usize, stride: usize, len: usize, radius: usize, line: &mut Vec<Shade>) {
    line.clear();
    line.extend((0..len).map(|i| cells[start + i * stride]));
    let last = len - 1;
    let (share, mut sum) = unsafe { (_mm_set1_ps(1.0 / (2 * radius + 1) as f32), _mm_setzero_ps()) };
    // The edge is repeated outwards.
    for k in 0..=2 * radius {
        let c = line[k.saturating_sub(radius).min(last)];
        sum = unsafe { _mm_add_ps(sum, c) };
    }
    for n in 0..len {
        cells[start + n * stride] = unsafe { _mm_mul_ps(sum, share) };
        let (new, old) = (line[(n + radius + 1).min(last)], line[n.saturating_sub(radius)]);
        sum = unsafe { _mm_add_ps(sum, _mm_sub_ps(new, old)) };
    }
}

/// The screen behind the island.
pub struct Backdrop {
    /// Its top left corner on the screen, in pixels.
    pub left: i32,
    pub top: i32,
    /// Slightly soft, for the edge of the glass, where the light is bent.
    pub soft: Image,
    /// Very soft, for everything under the text.
    pub deep: Image,
}

impl Backdrop {
    /// `pixels` are blue, green, red and one unused byte, without gaps.
    pub fn new(pixels: &[u8], w: usize, h: usize, left: i32, top: i32, scale: f32) -> Option<Backdrop> {
        if w < 8 || h < 8 || pixels.len() < w * h * 4 {
            return None;
        }
        let (hw, hh) = (w / 2, h / 2);
        let mut cells = Vec::with_capacity(hw * hh);
        for y in 0..hh {
            let (a, b) = (&pixels[y * 2 * w * 4..], &pixels[(y * 2 + 1) * w * 4..]);
            for x in 0..hw {
                // Two pixels of two rows become one cell.
                let (a, b) = (&a[x * 8..x * 8 + 8], &b[x * 8..x * 8 + 8]);
                cells.push(vivid(unsafe {
                    let none = _mm_setzero_si128();
                    let two = |p: &[u8]| _mm_unpacklo_epi8(_mm_loadl_epi64(p.as_ptr() as *const __m128i), none);
                    let sum = _mm_add_epi16(two(a), two(b));
                    let sum = _mm_add_epi16(sum, _mm_srli_si128::<8>(sum));
                    _mm_mul_ps(_mm_cvtepi32_ps(_mm_unpacklo_epi16(sum, none)), _mm_set1_ps(0.25))
                }));
            }
        }
        let mut soft = Image { w: hw, h: hh, step: 2.0, cells };
        let mut deep = soft.half();
        soft.blur(scale.round().max(1.0) as usize, 2);
        deep.blur((4.0 * scale).round() as usize, 3);
        Some(Backdrop { left, top, soft, deep })
    }
}

/// Stronger colours, a little darker. Blurring alone looks washed out.
#[inline(always)]
fn vivid(c: Shade) -> Shade {
    unsafe {
        let grey = _mm_set1_ps(brightness(c));
        let v = _mm_add_ps(grey, _mm_mul_ps(_mm_sub_ps(c, grey), _mm_set1_ps(1.7)));
        let v = _mm_min_ps(_mm_mul_ps(v, _mm_set1_ps(0.94)), _mm_set1_ps(255.0));
        // The fourth number is always 255.
        _mm_max_ps(v, shade(0.0, 0.0, 0.0))
    }
}

// ---------------------------------------------------------------------------
// Taking the picture
// ---------------------------------------------------------------------------

/// What the island wants to see.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Want {
    /// Part of the screen, in pixels.
    pub area: RECT,
    pub scale: f32,
    /// Time between two pictures while things move, and while they do not.
    pub fast: Duration,
    pub slow: Duration,
    /// Another number asks for a new picture at once.
    pub turn: u32,
    /// After that the picture stays, whatever happens behind the island.
    pub still: bool,
}

/// Shared with the background thread.
#[derive(Clone)]
pub struct Wish {
    want: Arc<Mutex<Option<Want>>>,
    changed: isize,
}

impl Wish {
    pub fn new() -> Wish {
        let changed = unsafe { CreateEventW(None, false, false, None) }.unwrap_or_default();
        Wish { want: Arc::new(Mutex::new(None)), changed: changed.0 as isize }
    }

    pub fn set(&self, want: Option<Want>) {
        if let Ok(mut now) = self.want.lock() {
            if *now == want {
                return;
            }
            *now = want;
        }
        unsafe {
            let _ = SetEvent(self.event());
        }
    }

    fn get(&self) -> Option<Want> {
        self.want.lock().ok().and_then(|w| *w)
    }

    fn event(&self) -> HANDLE {
        HANDLE(self.changed as *mut c_void)
    }
}

/// How long pictures are taken quickly after something has changed.
const LIVELY: Duration = Duration::from_millis(700);
/// A new window needs a moment until it has appeared. The last picture of a still
/// glass is taken after that.
const APPEARED: Duration = Duration::from_millis(450);
const NEVER: Duration = Duration::from_secs(24 * 3600);

/// Look at the screen for as long as the program runs. `show` gets a picture
/// whenever it differs from the one before.
pub fn watch(wish: Wish, island: isize, mut show: impl FnMut(Backdrop)) {
    let mut camera: Option<Camera> = None;
    let mut last: Option<(Want, Vec<u8>)> = None;
    let mut failures = 0;
    let mut changed_at = Instant::now();
    let mut asked_at = Instant::now();
    let mut next = Instant::now();
    loop {
        let want = wish.get().filter(|_| failures < 5);
        let left = match want {
            Some(_) => next.saturating_duration_since(Instant::now()).as_millis() as u32,
            None => u32::MAX,
        };
        if left > 0 {
            if wait(wish.event(), left) {
                // Asked for something else.
                (next, changed_at, asked_at) = (Instant::now(), Instant::now(), Instant::now());
            }
            if wish.get().is_none() {
                last = None;
            }
            continue;
        }
        let Some(want) = want else { continue };
        if camera.is_none() {
            camera = Camera::new(island);
        }
        let area = want.area;
        let (w, h) = ((area.right - area.left).max(0) as usize, (area.bottom - area.top).max(0) as usize);
        let Some(pixels) = camera.as_mut().and_then(|c| c.take(area)) else {
            // The island then uses plain tinted glass.
            failures += 1;
            next = Instant::now() + Duration::from_millis(500);
            continue;
        };
        failures = 0;
        let same = last.as_ref().is_some_and(|(before, old)| before.area == area && before.scale == want.scale && *old == pixels);
        let now = Instant::now();
        if !same {
            changed_at = now;
            if let Some(picture) = Backdrop::new(&pixels, w, h, area.left, area.top, want.scale) {
                show(picture);
            }
            last = Some((want, pixels));
        }
        next = now + match want.still {
            true if asked_at.elapsed() < APPEARED => APPEARED,
            true => NEVER,
            false if changed_at.elapsed() < LIVELY => want.fast,
            false => want.slow,
        };
    }
}

/// Sleep, but answer Windows, because this thread owns a window. True when the
/// event was set.
fn wait(event: HANDLE, ms: u32) -> bool {
    unsafe {
        let woke = MsgWaitForMultipleObjectsEx(Some(&[event]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
        woke == WAIT_OBJECT_0
    }
}

thread_local! {
    /// Filled by `on_picture`: width, height and pixels.
    static SHOT: RefCell<(usize, usize, Vec<u8>)> = const { RefCell::new((0, 0, Vec::new())) };
}

unsafe extern "system" fn on_picture(
    _view: HWND,
    source: *mut c_void,
    header: MAGIMAGEHEADER,
    _dest: *mut c_void,
    _dest_header: MAGIMAGEHEADER,
    _unclipped: RECT,
    _clipped: RECT,
    _dirty: HRGN,
) -> BOOL {
    let (w, h, stride) = (header.width as usize, header.height as usize, header.stride as usize);
    if source.is_null() || stride < w * 4 {
        return BOOL(0);
    }
    SHOT.with_borrow_mut(|shot| {
        (shot.0, shot.1) = (w, h);
        shot.2.clear();
        shot.2.reserve(w * h * 4);
        let first = (source as *const u8).add(header.offset as usize);
        for y in 0..h {
            shot.2.extend_from_slice(std::slice::from_raw_parts(first.add(y * stride), w * 4));
        }
    });
    BOOL(1)
}

/// A magnifier window that is never shown.
struct Camera {
    host: HWND,
    view: HWND,
    size: (i32, i32),
}

impl Camera {
    fn new(island: isize) -> Option<Camera> {
        unsafe {
            if !MagInitialize().as_bool() {
                return None;
            }
            let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let host = CreateWindowExW(style, w!("Static"), w!(""), WS_POPUP, 0, 0, 16, 16, None, None, None, None).ok()?;
            let _ = SetLayeredWindowAttributes(host, COLORREF(0), 255, LWA_ALPHA);
            let kind = WS_CHILD | WS_VISIBLE;
            let view = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Magnifier"), w!(""), kind, 0, 0, 16, 16, Some(host), None, None, None).ok()?;
            let mut hidden = [HWND(island as *mut c_void)];
            let ready = MagSetImageScalingCallback(view, Some(on_picture)).as_bool()
                && MagSetWindowFilterList(view, MW_FILTERMODE_EXCLUDE, 1, hidden.as_mut_ptr()).as_bool();
            ready.then_some(Camera { host, view, size: (16, 16) })
        }
    }

    fn take(&mut self, area: RECT) -> Option<Vec<u8>> {
        let size = (area.right - area.left, area.bottom - area.top);
        SHOT.with_borrow_mut(|shot| *shot = (0, 0, std::mem::take(&mut shot.2)));
        unsafe {
            if size != self.size {
                let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOZORDER;
                SetWindowPos(self.host, None, 0, 0, size.0, size.1, flags).ok()?;
                SetWindowPos(self.view, None, 0, 0, size.0, size.1, flags).ok()?;
                self.size = size;
            }
            if !MagSetWindowSource(self.view, area).as_bool() {
                return None;
            }
        }
        SHOT.with_borrow_mut(|shot| {
            let fits = shot.0 as i32 == size.0 && shot.1 as i32 == size.1;
            fits.then(|| std::mem::take(&mut shot.2))
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn parts(c: Shade) -> [f32; 4] {
        let mut v = [0.0; 4];
        unsafe { _mm_storeu_ps(v.as_mut_ptr(), c) };
        v
    }

    #[test]
    fn a_plain_colour_stays_plain() {
        let pixels: Vec<u8> = [90u8, 90, 90, 0].repeat(64 * 48);
        let b = Backdrop::new(&pixels, 64, 48, 0, 0, 1.0).unwrap();
        for c in b.deep.cells.iter().chain(&b.soft.cells) {
            let [b, g, r, a] = parts(*c);
            assert!([b, g, r].iter().all(|v| (v - 90.0 * 0.94).abs() < 0.1) && (a - 255.0).abs() < 0.1, "{c:?}");
        }
        assert_eq!((b.soft.w, b.deep.w, b.deep.h), (32, 16, 12));
    }

    #[test]
    fn a_hard_edge_becomes_soft_and_keeps_its_side() {
        let mut pixels = Vec::new();
        for _ in 0..80 {
            for x in 0..160 {
                pixels.extend_from_slice(&if x < 80 { [0, 0, 0, 0] } else { [255, 255, 255, 0] });
            }
        }
        let b = Backdrop::new(&pixels, 160, 80, 0, 0, 1.0).unwrap();
        let row: Vec<f32> = (0..16).map(|i| parts(b.deep.at(i as f32 * 10.0 + 5.0, 40.0))[0]).collect();
        assert!(row.windows(2).all(|p| p[0] <= p[1] + 0.01), "{row:?}");
        assert!(row[0] < 3.0 && row[15] > 235.0 && row[7] > 60.0 && row[8] < 180.0, "{row:?}");
        assert!(Backdrop::new(&pixels, 4, 4, 0, 0, 1.0).is_none());
    }
}
