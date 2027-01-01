// The clock on the desktop itself: above the wallpaper and below every window. On the
// wallpapers of the island the mountains stand in front of it. And these wallpapers.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::time::{Duration, Instant, UNIX_EPOCH};

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetSystemMetrics, GetWindowLongW, LoadCursorW, SetCursor, SetWindowLongW, SetWindowPos,
    ShowWindow, GWL_EXSTYLE, IDC_SIZEALL, MA_NOACTIVATE, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SW_HIDE, WM_CAPTURECHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WS_EX_NOACTIVATE,
    WS_EX_TRANSPARENT,
};

use crate::app::{App, Drag, Hit, RectF, LOOK_ROW};
use crate::bigclock::{self, soften, Glass};
use crate::control::{own_window, show_picture};
use crate::gfx::{strongest, Align, Canvas, GdiTarget, Picture};
use crate::settings::{settings_path, Settings, Switch};
use crate::system;
use crate::theme;
use crate::util::{argb, ease_out, rgb, smoothstep};
use crate::widgets::{add_hit, card, icon, place, slider, two_switches, MARGIN};

/// The resting screen is measured on a screen of this height. This clock is larger.
pub const HIGH: f32 = 1080.0;
const LARGER: f32 = 1.2;
/// The size of the window, and where the digits begin in it. The date is above them.
const BOX: (f32, f32) = (460.0, 270.0);
const DIGITS: f32 = 52.0;
const DATE_H: f32 = 44.0;
/// Where the digits begin on the screen, and how far up and down they go to stand behind
/// the mountains.
const USUAL: f32 = 155.0;
const PLACES: (f32, f32) = (130.0, 330.0);
/// So much of the digits stands behind the mountains: of all of them, and of any place.
/// Where the user has put it a little more is allowed, or nothing hides it at all.
const HIDDEN: (f32, f32) = (0.25, 0.5);
const HIDDEN_THERE: (f32, f32) = (0.4, 0.62);
/// Darker glass where it is brighter than this. The thin letters of the date need it
/// sooner.
const BRIGHT: u32 = 186;
const BRIGHT_DATE: u32 = 176;
/// It comes a moment after the first line of "hello" is written.
pub const AFTER_HELLO: Duration = Duration::from_millis(350);
/// How long the date and the digits need to appear, and how much later the digits come.
const COMES: f32 = 0.55;
const LATER: f32 = 0.12;
/// A new minute needs so long: the digits change, and a light runs over the glass.
const TURNS: f32 = 1.1;
/// The two buttons while it can be pulled: back to where it stands best, and the lock.
const HOME: (f32, f32) = (26.0, 24.0);
const LOCK: (f32, f32) = (BOX.0 - 26.0, 24.0);

/// The colours of iOS that can be told apart by their hue.
const IOS: [u32; 11] = [
    rgb(255, 56, 60),
    rgb(255, 141, 40),
    rgb(255, 204, 0),
    rgb(52, 199, 89),
    rgb(0, 200, 179),
    rgb(0, 195, 208),
    rgb(0, 192, 232),
    BLUE,
    rgb(97, 85, 245),
    rgb(203, 48, 224),
    rgb(255, 45, 85),
];
const BLUE: u32 = rgb(0, 136, 255);

const WALLS: [(&str, &[u8]); 10] = [
    ("peaks.jpg", include_bytes!("../assets/wallpapers/small/peaks.jpg")),
    ("lake.jpg", include_bytes!("../assets/wallpapers/small/lake.jpg")),
    ("valley.jpg", include_bytes!("../assets/wallpapers/small/valley.jpg")),
    ("meadow.jpg", include_bytes!("../assets/wallpapers/small/meadow.jpg")),
    ("fjord.jpg", include_bytes!("../assets/wallpapers/small/fjord.jpg")),
    ("mirror.jpg", include_bytes!("../assets/wallpapers/small/mirror.jpg")),
    ("wave.jpg", include_bytes!("../assets/wallpapers/small/wave.jpg")),
    ("shore.jpg", include_bytes!("../assets/wallpapers/small/shore.jpg")),
    ("rock.jpg", include_bytes!("../assets/wallpapers/small/rock.jpg")),
    ("dunes.jpg", include_bytes!("../assets/wallpapers/small/dunes.jpg")),
];
/// The page shows them in rows of three, with the picture of the user as the first.
const COLUMNS: usize = 3;
const TILE_H: f32 = 54.0;
const GAP: f32 = 8.0;
const TOP: f32 = 128.0;

fn scene(path: &Path) -> Option<usize> {
    if !is_ours(path) {
        return None;
    }
    let name = path.file_stem()?.to_str()?.to_ascii_lowercase();
    theme::theme_index(match name.as_str() {
        "peaks" => "Mountains",
        "lake" => "Dawn",
        "valley" => "Forest",
        "meadow" => "Meadow",
        "fjord" => "Ice",
        "mirror" => "Aurora",
        "wave" => "Ocean",
        "shore" => "Sunset",
        "rock" => "Storm",
        "dunes" => "Desert",
        _ => return None,
    })
}

fn matched(mut settings: Settings, path: &Path) -> Settings {
    if let Some(next) = scene(path) {
        if settings.scenes {
            settings.before_scene.get_or_insert(settings.theme);
            settings.theme = next;
        }
    } else if let Some(previous) = settings.before_scene.take() {
        settings.theme = previous;
    }
    settings
}

/// A wallpaper that can be chosen, and its small picture once it is made.
pub struct Wall {
    path: PathBuf,
    picture: Option<Picture>,
}

#[derive(Default)]
pub struct Desktop {
    clock: Option<Box<DeskClock>>,
    /// The wallpaper that was looked at last, and in which minute.
    asked: Option<Shown>,
    minute: u16,
    /// Windows tells that something has changed.
    pub look: bool,
    /// The clock does not come before this.
    pub from: Option<Instant>,
    pub walls: Vec<Wall>,
    /// The one that is on the desktop.
    chosen: PathBuf,
    pending: Option<(PathBuf, usize, bool)>,
    failed: bool,
    /// The slider of the clearness of the clock, where it is seen on its page.
    pub track: Option<RectF>,
}

/// The wallpaper, when it was written, and the size of the screen.
#[derive(Clone, PartialEq, Debug)]
pub struct Shown {
    path: PathBuf,
    written: u64,
    screen: (i32, i32),
    /// Where the user has put the clock, as in the settings.
    spot: Option<(i16, i16)>,
}

impl Shown {
    fn now(spot: Option<(i16, i16)>) -> Shown {
        let path = system::wallpaper();
        let written = std::fs::metadata(&path).and_then(|about| about.modified()).ok();
        let written = written.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis() as u64);
        Shown { path, written, screen: unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }, spot }
    }
}

/// The settings for a window of this place, and the other way round. It never leaves the
/// screen.
fn spot_of((x, y, w, _): (i32, i32, i32, i32), screen: (i32, i32)) -> (i16, i16) {
    let (middle, top) = ((x as f32 + w as f32 / 2.0) / screen.0 as f32 - 0.5, y as f32 / screen.1 as f32);
    ((middle * 10_000.0).round() as i16, (top * 10_000.0).round() as i16)
}

fn place_of((x, y): (i16, i16), (w, h): (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    let (middle, top) = ((x as f32 / 10_000.0 + 0.5) * screen.0 as f32, y as f32 / 10_000.0 * screen.1 as f32);
    inside(((middle - w as f32 / 2.0).round() as i32, top.round() as i32), (w, h), screen)
}

fn inside((x, y): (i32, i32), (w, h): (i32, i32), screen: (i32, i32)) -> (i32, i32) {
    (x.clamp(0, (screen.0 - w).max(0)), y.clamp(0, (screen.1 - h).max(0)))
}

/// The place of a colour in the rainbow, from 0 to 6.
fn hue(color: u32) -> f32 {
    let [r, g, b] = [16, 8, 0].map(|k| (color >> k & 255) as f32);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let strong = (most - least).max(1.0);
    match most {
        m if m == r => ((g - b) / strong).rem_euclid(6.0),
        m if m == g => (b - r) / strong + 2.0,
        _ => (r - g) / strong + 4.0,
    }
}

/// All of them together, or None if that is grey.
fn mean(pixels: &[u32]) -> Option<u32> {
    let [r, g, b] = [16, 8, 0].map(|k| pixels.iter().map(|p| (p >> k & 255) as u64).sum::<u64>() / pixels.len().max(1) as u64);
    (r.max(g).max(b) - r.min(g).min(b) >= 6).then(|| rgb(r as u8, g as u8, b as u8))
}

/// The glass that suits these pixels: the colour of iOS that is nearest to the strongest
/// one there. Light glass has less of it the brighter the ground is, so it can be read.
pub fn glass_on(pixels: &[u32], dark: bool) -> Glass {
    let some: Vec<u32> = pixels.iter().copied().step_by(23).collect();
    // Without a strong one, whatever all of them are together.
    let near = strongest(&some).or_else(|| mean(&some)).and_then(|tone| {
        let far = |color: u32| ((hue(color) - hue(tone) + 9.0).rem_euclid(6.0) - 3.0).abs();
        IOS.into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b)))
    });
    let white = rgb(255, 255, 255);
    let tint = match near {
        Some(color) if !dark => theme::mix(color, white, (0.68 + 0.3 * light(some.iter().copied()) as f32 / BRIGHT as f32).min(1.0)),
        None if !dark => white,
        color => color.unwrap_or(BLUE),
    };
    Glass { dark, tint, clear: 0.5 }
}

/// What lies behind the clock.
pub struct Ground {
    of: Shown,
    /// Left, top, width and height on the screen.
    place: (i32, i32, i32, i32),
    pixels: Vec<u32>,
    /// The row in which the mountains begin, for each column.
    line: Option<Vec<f32>>,
    /// The date has something bright behind it.
    bright: bool,
    glass: Glass,
}

/// Where a picture lies that fills the screen. What is too much is cut off on both sides.
pub fn filling(picture: (u32, u32), screen: (i32, i32)) -> (f32, f32, f32, f32) {
    let (pw, ph, w, h) = (picture.0.max(1) as f32, picture.1.max(1) as f32, screen.0 as f32, screen.1 as f32);
    let part = (w / pw).max(h / ph);
    ((w - pw * part) / 2.0, (h - ph * part) / 2.0, pw * part, ph * part)
}

impl Ground {
    /// Takes a moment, because a large picture is read. Not for the UI thread.
    // shortcut: a program that moves the wallpaper is not followed, the glass shows the
    // picture that Windows knows. Copy the screen if someone needs that.
    pub fn of(of: Shown) -> Option<Ground> {
        let screen = of.screen;
        let scale = screen.1 as f32 / HIGH * LARGER;
        let (w, h) = ((BOX.0 * scale) as i32, (BOX.1 * scale) as i32);
        // The mountains are looked for in the upper part only.
        let upper = (screen.1 as f32 * 0.75) as i32;
        if w > screen.0 || upper <= h {
            return None;
        }
        let spot = of.spot.map(|spot| place_of(spot, (w, h), screen));
        let left = spot.map_or((screen.0 - w) / 2, |(x, _)| x);
        let tall = if spot.is_some() { screen.1 } else { upper };
        let mut part = GdiTarget::new(w, tall)?;
        part.clear(w, tall);
        let mut c = part.canvas(null_mut(), 0.0);
        c.fill_rect(0.0, 0.0, w as f32, tall as f32, system::desktop_colour());
        if let Some(picture) = std::fs::read(&of.path).ok().and_then(|bytes| Picture::from_bytes(&bytes)) {
            let (x, y, pw, ph) = filling(picture.size(), screen);
            c.draw_picture(&picture, x - left as f32, y, pw, ph);
        }
        drop(c);
        let all = unsafe { std::slice::from_raw_parts(part.bits as *const u32, (w * tall) as usize) };

        let line = skyline(&all[..(w * upper) as usize], w as usize, upper as usize, scale, if is_ours(&of.path) { f32::MAX } else { PLAIN });
        let top = spot.map_or_else(
            || ((line.as_deref().and_then(|line| place_behind(line, scale)).unwrap_or(USUAL) - DIGITS) * scale) as i32,
            |(_, y)| y,
        );
        let most = if spot.is_some() { HIDDEN_THERE } else { HIDDEN };
        let line = line.filter(|line| is_read(line, top as f32 / scale + DIGITS, scale, most));
        let from = (top * w) as usize;
        let pixels = all[from..from + (w * h) as usize].to_vec();
        // The date is as wide as the middle half of the window.
        let date = (0..(DATE_H * scale) as usize * w as usize).filter(|i| (w / 4..w * 3 / 4).contains(&(*i as i32 % w)));
        let bright = light(date.map(|i| pixels[i])) > BRIGHT_DATE;
        let glass = glass_on(&pixels, light(pixels.iter().copied()) > BRIGHT);
        let line = line.map(|line| line.iter().map(|row| row - top as f32).collect());
        Some(Ground { of, place: (left, top, w, h), pixels, line, bright, glass })
    }
}

/// How bright these pixels are together, from 0 to 255.
fn light(pixels: impl Iterator<Item = u32>) -> u32 {
    let one = |p: u32| ((p & 255) + (p >> 8 & 255) * 6 + (p >> 16 & 255) * 3) / 10;
    let (sum, count) = pixels.step_by(7).fold((0, 0), |(sum, count), p| (sum + one(p), count + 1));
    sum / count.max(1)
}

impl Ground {
    fn scale(&self) -> f32 {
        self.of.screen.1 as f32 / HIGH * LARGER
    }

    /// Take away what stands behind the mountains.
    fn hide(&self, clock: &mut GdiTarget) {
        let Some(line) = &self.line else { return };
        let w = line.len();
        let pixels = unsafe { std::slice::from_raw_parts_mut(clock.bits as *mut u32, self.pixels.len()) };
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i % w, (i / w) as f32);
            // Between two columns, so that a steep side has no stairs.
            let near = &line[x.saturating_sub(1)..(x + 2).min(w)];
            let seen = near.iter().map(|row| (row - y + 0.5).clamp(0.0, 1.0)).sum::<f32>() / near.len() as f32;
            *pixel = faded(*pixel, seen);
        }
    }
}

/// No more than this of the digits is behind the line if they begin at `top`: of all of
/// them, and of any place.
fn is_read(line: &[f32], top: f32, scale: f32, (all, any): (f32, f32)) -> bool {
    let side = ((BOX.0 / 2.0 - 180.0) * scale) as usize;
    let line = &line[side..line.len() - side];
    let hidden = |row: &f32| ((top + bigclock::TALL - row / scale) / bigclock::TALL).clamp(0.0, 1.0);
    line.iter().map(hidden).sum::<f32>() / line.len() as f32 <= all && line.iter().map(hidden).fold(0.0, f32::max) <= any
}

/// How far down the digits can stand so that they are read although their feet are behind
/// this line. None if too much of them would be hidden everywhere.
fn place_behind(line: &[f32], scale: f32) -> Option<f32> {
    (PLACES.0 as i32..=PLACES.1 as i32).rev().map(|top| top as f32).find(|top| is_read(line, *top, scale, HIDDEN))
}

/// On a picture that is not ours only a sky is trusted that is as plain as this. The
/// digits could end somewhere in the middle otherwise.
const PLAIN: f32 = 2.0;

/// The line along which the sky ends, as a row for each column. None without a clear one,
/// or if the sky is not plain enough.
fn skyline(pixels: &[u32], w: usize, h: usize, scale: f32, plain: f32) -> Option<Vec<f32>> {
    let near = (3.0 * scale).max(2.0) as usize;
    let part = |p: u32, i: usize| (p >> (16 - 8 * i) & 255) as i32;
    // For every place: how different it is above and below, less what was seen above it
    // already. A cloud is soft, a mountain is not.
    let mut score = vec![f32::MIN / 4.0; w * h];
    let mut edge = vec![0.0; w * h];
    for x in 0..w {
        let mut seen = 0.0;
        for y in near..h - near {
            let most = (0..3).map(|i| {
                let sum = |rows: std::ops::Range<usize>| rows.map(|row| part(pixels[row * w + x], i)).sum::<i32>();
                (sum(y..y + near) - sum(y - near..y)).abs()
            });
            let here = most.max().unwrap_or(0) as f32 / near as f32;
            edge[y * w + x] = here;
            score[y * w + x] = here.min(70.0) - seen;
            seen += (here - 14.0).max(0.0) * 0.06 / scale;
        }
    }
    // The best way from the left to the right, on which a step up or down costs a little.
    const STEP: i32 = 5;
    let mut from = vec![0i8; w * h];
    for x in 1..w {
        for y in 0..h {
            let before = (-STEP..=STEP).filter_map(|by| {
                let row = y as i32 + by;
                (0..h as i32).contains(&row).then(|| (score[row as usize * w + x - 1] - by.abs() as f32 * 1.5, by))
            });
            let (best, by) = before.max_by(|a, b| a.0.total_cmp(&b.0))?;
            score[y * w + x] += best;
            from[y * w + x] = by as i8;
        }
    }
    let mut y = (0..h).max_by(|a, b| score[a * w + w - 1].total_cmp(&score[b * w + w - 1]))?;
    let (mut line, mut clear) = (vec![0.0; w], 0.0);
    let (mut above, mut count) = (0.0, 1.0);
    for x in (0..w).rev() {
        line[x] = y as f32;
        clear += edge[y * w + x] / w as f32;
        for row in 0..y.saturating_sub(near * 2) {
            (above, count) = (above + edge[row * w + x], count + 1.0);
        }
        y = (y as i32 + from[y * w + x] as i32) as usize;
    }
    (clear > 20.0 && above / count < plain).then_some(line)
}

struct DeskClock {
    hwnd: HWND,
    ground: Ground,
    /// All of it, and what is shown while it appears.
    still: GdiTarget,
    target: GdiTarget,
    key: u64,
    /// It has its place above the desktop.
    placed: bool,
    /// Since when it appears, None when it is all there.
    comes: Option<Instant>,
    /// What it showed before, and since when that changes.
    turns: Option<(GdiTarget, Instant)>,
    /// It is not locked. Where the mouse holds it, and it was pulled already.
    open: bool,
    held: Option<(i32, i32)>,
    pulled: bool,
}

impl DeskClock {
    fn new(ground: Ground, comes: Instant) -> Option<Box<DeskClock>> {
        let (.., w, h) = ground.place;
        let (still, target) = (GdiTarget::new(w, h)?, GdiTarget::new(w, h)?);
        let hwnd = own_window(w!("NimbusDeskClock"), desk_proc, WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, ground.place)?;
        let (comes, turns, held) = (Some(comes), None, None);
        Some(Box::new(DeskClock { hwnd, ground, still, target, key: 0, placed: false, comes, turns, open: false, held, pulled: false }))
    }

    /// Clicks reach it only while it is not locked. They go through to the desktop
    /// otherwise.
    fn set_open(&mut self, open: bool) {
        if self.open != open {
            self.open = open;
            unsafe {
                let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32 & !WS_EX_TRANSPARENT.0;
                SetWindowLongW(self.hwnd, GWL_EXSTYLE, (style | if open { 0 } else { WS_EX_TRANSPARENT.0 }) as i32);
            }
        }
    }

    fn paint(&mut self, app: &mut App) {
        let (.., w, h) = self.ground.place;
        let scale = self.ground.scale();
        self.still.clear(w, h);
        self.still.set_transform(scale, 0.0, 0.0);
        let mut c = self.still.canvas(&mut app.fonts, 0.0);
        draw_date(app, &mut c, 0.0, BOX.0, self.ground.bright);
        drop(c);
        let behind = Some(&self.ground.pixels[..]);
        let glass = Glass { clear: app.settings.clock_clear as f32 / 100.0, ..self.ground.glass };
        bigclock::draw(&mut self.still, &mut app.fonts, &app.hour_and_minute(), BOX.0 / 2.0, DIGITS, scale, behind, glass);
        if !self.pulled {
            self.ground.hide(&mut self.still);
        }
        if self.open {
            let mut c = self.still.canvas(&mut app.fonts, 0.0);
            c.fill_round(1.0, 1.0, BOX.0 - 2.0, BOX.1 - 2.0, 28.0, argb(34, 255, 255, 255));
            c.stroke_round(1.5, 1.5, BOX.0 - 3.0, BOX.1 - 3.0, 27.5, 1.2, argb(150, 255, 255, 255));
            for ((x, y), sign) in [(HOME, icon::AIM), (LOCK, icon::UNLOCKED)] {
                c.fill_circle(x, y, 15.0, argb(170, 24, 24, 30));
                c.icon(sign, x, y, 14.0, rgb(255, 255, 255));
            }
        }
    }

    /// The new picture takes the place of the one before, and a light runs over it.
    fn show_turning(&mut self, part: f32) {
        let Some((was, _)) = &self.turns else { return };
        let (.., w, h) = self.ground.place;
        let (w, count) = (w as usize, (w * h) as usize);
        let from = unsafe { std::slice::from_raw_parts(was.bits as *const u32, count) };
        let to = unsafe { std::slice::from_raw_parts(self.still.bits as *const u32, count) };
        let out = unsafe { std::slice::from_raw_parts_mut(self.target.bits as *mut u32, count) };
        let new = smoothstep((part * 2.4).min(1.0));
        let wide = w as f32 * 0.2;
        let light = (w as f32 * 1.4 + wide * 2.0) * part - wide;
        for (i, out) in out.iter_mut().enumerate() {
            if from[i] | to[i] == 0 {
                *out = 0;
                continue;
            }
            let mixed = |shift: u32| {
                let (a, b) = ((from[i] >> shift & 255) as f32, (to[i] >> shift & 255) as f32);
                a + (b - a) * new
            };
            let far = ((i % w) as f32 + (i / w) as f32 * 0.6 - light).abs() / wide;
            let shine = if far < 1.0 { (1.0 - far) * (1.0 - far) * 0.5 } else { 0.0 };
            let solid = mixed(24);
            let lit = |shift: u32| {
                let value = mixed(shift);
                ((value + (solid - value) * shine + 0.5) as u32) << shift
            };
            *out = ((solid + 0.5) as u32) << 24 | lit(16) | lit(8) | lit(0);
        }
        self.show(&self.target);
    }

    fn show(&self, picture: &GdiTarget) {
        let (.., w, h) = self.ground.place;
        show_picture(self.hwnd, picture, w, h, 255);
    }

    /// It comes out of the mist and rises a little: the date, then the digits.
    fn show_coming(&mut self, since: f32) {
        let (.., w, h) = self.ground.place;
        let (w, h) = (w as usize, h as usize);
        let scale = self.ground.scale();
        let middle = (DATE_H * scale) as usize;
        self.target.clear(w as i32, h as i32);
        let from = unsafe { std::slice::from_raw_parts(self.still.bits as *const u32, w * h) };
        let to = unsafe { std::slice::from_raw_parts_mut(self.target.bits as *mut u32, w * h) };
        for (rows, late) in [(0..middle, 0.0), (middle..h, LATER)] {
            let part = ease_out(((since - late) / COMES).clamp(0.0, 1.0));
            let (mist, low) = (((1.0 - part) * 9.0 * scale) as usize, ((1.0 - part) * 16.0 * scale) as usize);
            for shift in [0, 8, 16, 24] {
                let mut values: Vec<f32> = from[rows.start * w..rows.end * w].iter().map(|p| (p >> shift & 255) as f32).collect();
                if mist > 0 {
                    soften(&mut values, w, rows.len(), mist);
                }
                for (i, value) in values.into_iter().enumerate() {
                    // The two parts may lie on each other for a moment.
                    if let Some(pixel) = to.get_mut((rows.start + low) * w + i) {
                        let sum = ((*pixel >> shift & 255) + (value * part) as u32).min(255);
                        *pixel = *pixel & !(255 << shift) | sum << shift;
                    }
                }
            }
        }
        self.show(&self.target);
    }

    /// Other windows come and go, and the desktop itself may be raised by a click.
    fn keep_place(&mut self) {
        let (x, y, ..) = self.ground.place;
        let desktop = system::desktop_window(self.ground.of.screen);
        if self.placed && desktop.is_some_and(|desktop| system::is_just_above(self.hwnd, desktop)) {
            return;
        }
        self.placed = desktop.is_some_and(|desktop| system::put_above(self.hwnd, desktop, x, y));
        if !self.placed {
            // Better no clock than one in front of a window.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }
}

impl Drop for DeskClock {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// The day and the date, white with a soft shadow, or dark on something bright.
pub fn draw_date(app: &App, c: &mut Canvas, y: f32, wide: f32, bright: bool) {
    let (l, now) = (app.settings.language, app.local);
    write_date(&format!("{} {} {}", l.weekday(now.wDayOfWeek as u32), now.wDay, l.month(now.wMonth as u32)), c, y, wide, bright);
}

fn write_date(date: &str, c: &mut Canvas, y: f32, wide: f32, bright: bool) {
    let (shade, color) = if bright { (argb(50, 255, 255, 255), argb(220, 24, 36, 58)) } else { (argb(48, 0, 0, 0), argb(240, 255, 255, 255)) };
    for (x, down) in [(-1.2, 1.0), (1.2, 1.0), (0.0, 0.4), (0.0, 2.4)] {
        c.text(date, x, y + down, wide, 40.0, 25.0, 1, shade, Align::Center);
    }
    c.text(date, 0.0, y, wide, 40.0, 25.0, 1, color, Align::Center);
}

fn faded(pixel: u32, part: f32) -> u32 {
    [0, 8, 16, 24].into_iter().map(|shift| (((pixel >> shift & 255) as f32 * part + 0.5) as u32) << shift).sum()
}

fn is_ours(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    WALLS.iter().any(|(file, _)| file.eq_ignore_ascii_case(name)) && path.parent().is_some_and(|folder| folder.ends_with("assets/wallpapers"))
}

/// Where the picture is written down that the user had before.
fn own_note() -> PathBuf {
    settings_path().with_file_name("wallpaper.txt")
}

/// The picture of the user: the one on the desktop, or the one that was there before.
fn own_picture(now: &Path) -> Option<PathBuf> {
    let own = if is_ours(now) { std::fs::read_to_string(own_note()).ok()?.trim().into() } else { now.to_path_buf() };
    own.is_file().then_some(own)
}

impl Desktop {
    pub fn hash(&self, h: &mut DefaultHasher) {
        (&self.chosen, &self.pending, self.failed, self.walls.iter().map(|wall| wall.picture.is_some()).collect::<Vec<_>>()).hash(h);
    }
}

impl App {
    fn tile_w(&self) -> f32 {
        let gaps = (COLUMNS - 1) as f32 * GAP;
        (self.widths().1 - gaps) / COLUMNS as f32
    }

    /// The page with the wallpapers was opened.
    pub fn load_walls(&mut self) {
        let (w, h, round) = (self.tile_w() * self.scale, TILE_H * self.scale, 10.0 * self.scale);
        let now = system::wallpaper();
        let own = own_picture(&now);
        self.desk.walls = own.iter().map(|path| Wall { path: path.clone(), picture: None }).collect();
        for (file, small) in WALLS {
            let path = system::find_asset(&format!("wallpapers\\{file}"));
            #[cfg(test)]
            let path = path.or_else(|| Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/wallpapers").join(file)));
            let Some(path) = path else { continue };
            let picture = Picture::from_bytes(small).and_then(|picture| picture.thumb(w, h, round));
            self.desk.walls.push(Wall { path, picture });
        }
        self.desk.chosen = now;
        if let Some(path) = own {
            self.workers.small_wall(path, (w, h, round));
        }
    }

    pub fn on_small_wall(&mut self, path: PathBuf, picture: Option<Picture>) {
        if let Some(wall) = self.desk.walls.iter_mut().find(|wall| wall.path == path) {
            wall.picture = picture;
        }
    }

    pub fn next_scene(&mut self) {
        let walls = &self.desk.walls;
        let start = walls.iter().position(|wall| wall.path == self.desk.chosen).map_or(0, |i| i + 1);
        let next = (0..walls.len()).map(|n| (start + n) % walls.len())
            .find(|&i| scene(&walls[i].path).is_some() && walls[i].path != self.desk.chosen);
        if let Some(i) = next {
            self.choose_wall(i);
        }
    }

    pub fn choose_wall(&mut self, index: usize) {
        if self.desk.pending.is_some() {
            return;
        }
        let Some(wall) = self.desk.walls.get(index) else { return };
        let path = wall.path.clone();
        let now = system::wallpaper();
        self.desk.failed = false;
        if now == path {
            self.change_settings(matched(self.settings, &path));
            self.desk.chosen = path;
            return;
        }
        if !path.is_file() || (!is_ours(&now) && now.is_file()
            && crate::util::save_file(&own_note(), now.display().to_string()).is_err()) {
            self.desk.failed = true;
            return;
        }
        self.desk.pending = Some((path.clone(), self.settings.theme, self.settings.scenes));
        self.workers.set_wallpaper(path);
    }

    pub fn finish_wall(&mut self, ok: bool, now: Instant) {
        let Some((path, previous, scenes)) = self.desk.pending.take() else { return };
        self.desk.failed = !ok;
        if ok {
            if (self.settings.theme, self.settings.scenes) == (previous, scenes) {
                self.change_settings(matched(self.settings, &path));
            }
            self.desk.chosen = path;
            self.desk.look = true;
        }
        self.next_frame = now;
    }

    /// Put it where the user wants it, or None: where it stands best.
    fn put_clock(&mut self, spot: Option<(i16, i16)>, now: Instant) {
        self.change_settings(Settings { clock_spot: spot, ..self.settings });
        (self.desk.asked, self.desk.look) = (None, true);
        self.watch_desk(now);
    }

    fn on_clock_press(&mut self, (x, y): (i32, i32), now: Instant) {
        let Some(clock) = self.desk.clock.as_mut().filter(|clock| clock.open && clock.comes.is_none()) else { return };
        let scale = clock.ground.scale();
        let on = |(cx, cy): (f32, f32)| (x as f32 / scale - cx).hypot(y as f32 / scale - cy) < 20.0;
        if on(LOCK) {
            self.change_settings(Settings { clock_lock: true, ..self.settings });
            self.watch_desk(now);
        } else if on(HOME) {
            self.put_clock(None, now);
        } else {
            clock.held = Some((x, y));
        }
    }

    fn on_clock_pull(&mut self, (x, y): (i32, i32)) {
        let Some(mut clock) = self.desk.clock.take() else { return };
        if let Some((from_x, from_y)) = clock.held {
            let (was_x, was_y, w, h) = clock.ground.place;
            let to = inside((was_x + x - from_x, was_y + y - from_y), (w, h), clock.ground.of.screen);
            if to != (was_x, was_y) {
                (clock.ground.place.0, clock.ground.place.1) = to;
                if !clock.pulled {
                    // All of the digits are seen while it moves.
                    (clock.pulled, clock.turns) = (true, None);
                    clock.paint(self);
                    clock.show(&clock.still);
                }
                let _ = unsafe { SetWindowPos(clock.hwnd, None, to.0, to.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            }
        }
        self.desk.clock = Some(clock);
    }

    fn on_clock_drop(&mut self, now: Instant) {
        let Some(clock) = &mut self.desk.clock else { return };
        if clock.held.take().is_some() && std::mem::take(&mut clock.pulled) {
            let spot = spot_of(clock.ground.place, clock.ground.of.screen);
            self.put_clock(Some(spot), now);
        }
    }

    /// Look for another wallpaper, another minute, and what lies above the clock.
    pub fn watch_desk(&mut self, now: Instant) {
        if !self.settings.desk_clock {
            (self.desk.clock, self.desk.asked) = (None, None);
            return;
        }
        if self.hud.is_some() || self.fullscreen {
            // Nobody sees it. It goes away at once, not only when the game is over.
            (self.desk.clock, self.desk.asked) = (None, None);
            return;
        }
        let minute = self.local.wMinute;
        let held = self.desk.clock.as_ref().is_some_and(|clock| clock.held.is_some());
        if !held && (self.desk.look || self.desk.asked.is_none() || self.desk.minute != minute) {
            (self.desk.look, self.desk.minute) = (false, minute);
            let shown = Shown::now(self.settings.clock_spot);
            if self.desk.asked.as_ref() != Some(&shown) {
                self.desk.asked = Some(shown.clone());
                self.workers.ground(shown);
            }
        }
        let Some(mut clock) = self.desk.clock.take() else { return };
        clock.keep_place();
        if !clock.placed && clock.comes.is_some() {
            // The desktop is not there yet.
            clock.comes = clock.comes.max(Some(now + Duration::from_millis(400)));
        }
        clock.set_open(!self.settings.clock_lock);
        let mut h = DefaultHasher::new();
        (self.hour_and_minute(), self.local.wDay, self.local.wMonth, self.settings.language, clock.open, self.settings.clock_clear).hash(&mut h);
        let key = h.finish();
        if key != clock.key {
            clock.key = key;
            // It only moves for someone who can see it.
            let (x, y, w, h) = clock.ground.place;
            let seen = clock.comes.is_none() && !held && system::is_wallpaper(POINT { x: x + w / 2, y: y + h / 2 });
            clock.turns = seen.then(|| GdiTarget::new(w, h)).flatten().map(|mut was| {
                was.copy_from(&clock.still, w, h);
                (was, now)
            });
            clock.paint(self);
            if clock.comes.is_none() && clock.turns.is_none() {
                clock.show(&clock.still);
            }
        }
        self.desk.clock = Some(clock);
    }

    /// The wallpaper was read. The clock appears on it.
    pub fn on_ground(&mut self, ground: Option<Box<Ground>>, now: Instant) {
        let Some(ground) = ground.filter(|ground| self.desk.asked.as_ref() == Some(&ground.of)) else { return };
        if let Some(clock) = &mut self.desk.clock {
            if clock.held.is_some() {
                // It is on its way to another place, and is asked for again after that.
                self.desk.asked = None;
                return;
            }
            let ((x, y, w, h), (new_x, new_y, ..)) = (ground.place, clock.ground.place);
            let here = (x - new_x).abs() <= 2 && (y - new_y).abs() <= 2 && (w, h) == (clock.ground.place.2, clock.ground.place.3);
            if here && clock.comes.is_none() && clock.ground.of.path == ground.of.path {
                // The user has put it there, so it does not have to appear again.
                (clock.ground, clock.key, clock.placed) = (*ground, 0, false);
                return self.watch_desk(now);
            }
        }
        self.desk.clock = DeskClock::new(*ground, self.desk.from.map_or(now, |from| from.max(now)));
        self.watch_desk(now);
    }

    /// Returns when to draw it the next time, while it appears.
    pub fn tick_desk(&mut self, now: Instant) -> Option<Instant> {
        let clock = self.desk.clock.as_mut()?;
        if let Some((_, since)) = &clock.turns {
            let part = now.saturating_duration_since(*since).as_secs_f32() / TURNS;
            if part < 1.0 {
                clock.show_turning(part);
                return Some(now + self.fast_frame);
            }
            clock.turns = None;
            clock.show(&clock.still);
        }
        let comes = clock.comes?;
        if now < comes || !clock.placed {
            return Some(comes.max(now + Duration::from_millis(50)));
        }
        let since = now.saturating_duration_since(comes).as_secs_f32();
        if since < COMES + LATER {
            clock.show_coming(since);
            return Some(now + self.fast_frame);
        }
        clock.comes = None;
        clock.show(&clock.still);
        None
    }
}

/// The wallpapers and the switch of the clock, on the page of looks.
pub fn draw(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (w, inner) = (app.tile_w(), app.widths().1);
    let next_w = 118.0;
    let sw = inner - next_w - GAP;
    let busy = app.desk.pending.is_some();
    let label = if app.desk.failed { l.t("Could not apply", "تعذّر التطبيق") }
        else { l.t("Match theme to wallpaper", "تنسيق الألوان مع الخلفية") };
    card(c, p, MARGIN, 87.0, sw, 33.0);
    c.text(label, MARGIN + 10.0, 93.0, sw - 66.0, 21.0, 12.0, 1, p.text, Align::Left);
    crate::widgets::switch(app, c, Switch::Scenes, app.settings.scenes, MARGIN + sw - 48.0, 103.5);
    add_hit(app, Hit::Switch(Switch::Scenes), MARGIN, 87.0, sw, 33.0);
    let next = if busy { l.t("Applying…", "جارٍ التطبيق…") }
        else if app.settings.scenes { l.t("Next scene", "المشهد التالي") }
        else { l.t("Next wallpaper", "الخلفية التالية") };
    crate::widgets::button(app, c, Hit::NextScene, next, crate::widgets::Kind::Main,
        MARGIN + inner - next_w, 87.0, next_w, 33.0);
    let walls = std::mem::take(&mut app.desk.walls);
    for (i, wall) in walls.iter().enumerate() {
        let (x, y) = (MARGIN + (i % COLUMNS) as f32 * (w + GAP), TOP + (i / COLUMNS) as f32 * (TILE_H + GAP));
        match &wall.picture {
            Some(picture) => c.draw_picture(picture, x, y, w, TILE_H),
            None => c.fill_round(x, y, w, TILE_H, 10.0, p.control),
        }
        let target = scene(&wall.path);
        if app.settings.scenes || target.is_none() {
            let label = target.map_or(l.t("Original", "الأصلية"), |index| theme::theme_name(index, l));
            let bottom = y + TILE_H - 23.0;
            c.fill_round(x + 4.0, bottom, w - 8.0, 20.0, 7.0, argb(196, 10, 14, 28));
            if let Some(index) = target {
                let palette = theme::Palette::new(index);
                c.fill_circle(x + 16.0, bottom + 10.0, 5.0, palette.bg);
                c.fill_circle(x + 22.0, bottom + 10.0, 4.0, palette.accent);
            }
            c.text(label, x + 28.0, bottom, w - 36.0, 20.0, 11.0, 1, rgb(255, 255, 255), Align::Center);
        }
        let chosen = wall.path == app.desk.chosen;
        if chosen || app.hover_hit == Some(Hit::Wall(i)) {
            c.stroke_round(x - 1.0, y - 1.0, w + 2.0, TILE_H + 2.0, 11.0, 2.2, if chosen { p.accent } else { p.text2 });
        }
        add_hit(app, Hit::Wall(i), x, y, w, TILE_H);
    }
    app.desk.walls = walls;

    let top = TOP + 4.0 * (TILE_H + GAP) + 2.0;
    let names = [(Switch::DeskClock, l.t("Desktop clock", "ساعة المكتب")), (Switch::ClockLock, l.t("Locked in place", "ثابتة في مكانها"))];
    two_switches(app, c, top, names);

    // How clear the glass of the clock is: like glass, or more of a colour.
    let row = top + LOOK_ROW + 8.0;
    let cy = row + LOOK_ROW / 2.0;
    card(c, p, MARGIN, row, inner, LOOK_ROW);
    c.text(l.t("Transparency", "الشفافية"), MARGIN + 12.0, cy - 10.0, 150.0, 20.0, 13.0, 1, p.text, Align::Left);
    let held = app.hover_hit == Some(Hit::ClockClear) || app.drag == Some(Drag::ClockClear);
    let (number, wide) = (44.0, 124.0);
    let x = MARGIN + inner - 12.0 - number - 6.0 - wide;
    let value = app.settings.clock_clear as f32 / 100.0;
    slider(c, p, x, cy, wide, value, held, p.accent);
    app.desk.track = Some(place(app, x, row, wide, LOOK_ROW));
    add_hit(app, Hit::ClockClear, x - 8.0, row, wide + 16.0, LOOK_ROW);
    c.text(&format!("{}%", app.settings.clock_clear), MARGIN + inner - 12.0 - number, cy - 10.0, number, 20.0, 12.0, 1, p.text, Align::Center);
}

/// Mouse messages come only while it is not locked.
unsafe extern "system" fn desk_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let at = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
    match msg {
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            (*app).on_clock_press(at, Instant::now());
        }
        WM_MOUSEMOVE => (*app).on_clock_pull(at),
        // This leads to the next one, also when something else takes the mouse away.
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
        }
        WM_CAPTURECHANGED => (*app).on_clock_drop(Instant::now()),
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(None, IDC_SIZEALL).ok());
            return LRESULT(1);
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground(path: PathBuf) -> Ground {
        crate::gfx::start_for_tests();
        ground_at(path, None)
    }

    fn ground_at(path: PathBuf, spot: Option<(i16, i16)>) -> Ground {
        Ground::of(Shown { path, written: 0, screen: (1920, 1080), spot }).unwrap()
    }

    #[test]
    fn a_place_is_the_same_after_it_was_saved() {
        let screen = (1920, 1080);
        for (x, y) in [(0, 0), (3, 7), (684, 301), (1367, 755)] {
            let spot = spot_of((x, y, 552, 324), screen);
            assert_eq!(place_of(spot, (552, 324), screen), (x, y));
        }
        assert_eq!(place_of((5000, 10_000), (552, 324), screen), (1368, 756), "all of it stays on the screen");
        assert_eq!(place_of((-5000, 0), (552, 324), screen), (0, 0));
        assert_eq!(place_of((0, 0), (552, 324), (300, 200)), (0, 0), "a screen that is too small");
    }

    #[test]
    fn the_glass_has_a_colour_of_ios() {
        let near = |color: u32| glass_on(&vec![color; 4000], true).tint;
        assert_eq!([near(rgb(60, 120, 200)), near(rgb(200, 120, 50)), near(rgb(40, 140, 60))], [BLUE, IOS[1], IOS[3]]);
        assert_eq!(near(rgb(220, 30, 40)), IOS[0], "red lies on both ends of the rainbow");
        assert_eq!(near(rgb(128, 128, 128)), BLUE);
        assert_eq!(near(rgb(118, 126, 116)), IOS[3], "a little green is enough");
        let light = |color: u32| glass_on(&vec![color; 4000], false).tint;
        assert_eq!(light(rgb(128, 128, 128)), rgb(255, 255, 255));
        let (deep, pale) = (light(rgb(20, 40, 90)), light(rgb(150, 180, 230)));
        assert!(deep >> 16 & 255 < pale >> 16 & 255 && pale & 255 == 255, "{deep:x} {pale:x}");
    }

    #[test]
    fn it_stands_where_it_was_put() {
        crate::gfx::start_for_tests();
        let lake = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("wallpapers").join("lake.jpg");
        let own = ground(lake.clone());
        let there = ground_at(lake.clone(), Some(spot_of(own.place, (1920, 1080))));
        assert_eq!(there.place, own.place);
        assert!(own.line.is_some() && there.line == own.line, "the same place, the same mountains");
        let low = ground_at(lake.clone(), Some((3000, 9000)));
        assert_eq!((low.place.0, low.place.1), (1260, 756));
        assert!(low.line.is_none(), "nothing hides it in front of the mountains");
        let high = ground_at(lake, Some((-5000, 0)));
        assert_eq!((high.place.0, high.place.1), (0, 0));
    }

    #[test]
    fn a_picture_fills_the_screen() {
        assert_eq!(filling((2560, 1440), (1920, 1080)), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(filling((1000, 1000), (1920, 1080)), (0.0, -420.0, 1920.0, 1920.0));
        assert_eq!(filling((4000, 1000), (1000, 1000)), (-1500.0, 0.0, 4000.0, 1000.0));
    }

    #[test]
    fn the_sky_ends_at_the_first_clear_edge() {
        // A soft sky, dark ground from row 60 on the left to 40 on the right, and a
        // stronger edge further below.
        let (w, h) = (80, 120);
        let mut pixels = vec![0u32; w * h];
        for (i, pixel) in pixels.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            let value = if y < 60 - x / 4 { 180 + y as u32 / 4 } else if y < 90 { 90 } else { 255 };
            *pixel = 0xFF00_0000 | value * 0x0001_0101;
        }
        let line = skyline(&pixels, w, h, 1.0, PLAIN).unwrap();
        for (x, row) in line.iter().enumerate() {
            assert!((row - (60 - x / 4) as f32).abs() <= 2.0, "{x}: {row}");
        }
        assert!(skyline(&vec![0xFF80_8080; w * h], w, h, 1.0, PLAIN).is_none());
        // With stripes in the sky it is trusted on our own pictures only.
        pixels.iter_mut().enumerate().filter(|(i, _)| i / w % 8 == 0 && i / w < 30).for_each(|(_, p)| *p = 0xFFC8_C8C8);
        assert!(skyline(&pixels, w, h, 1.0, PLAIN).is_none() && skyline(&pixels, w, h, 1.0, f32::MAX).is_some());
    }

    #[test]
    fn the_digits_stand_only_with_their_feet_behind_the_mountains() {
        let wide = BOX.0 as usize;
        // Mountains far below, in the middle of the way, and too high.
        assert_eq!(place_behind(&vec![700.0; wide], 1.0), Some(PLACES.1));
        let top = place_behind(&vec![400.0; wide], 1.0).unwrap();
        assert!((top + bigclock::TALL - 400.0 - HIDDEN.0 * bigclock::TALL).abs() <= 1.0, "{top}");
        assert_eq!(place_behind(&vec![200.0; wide], 1.0), None);
        // A single peak hides more of one digit, but not all of it.
        let mut peak = vec![700.0; wide];
        peak[230..240].fill(300.0);
        let top = place_behind(&peak, 1.0).unwrap();
        assert!((top + bigclock::TALL - 300.0) / bigclock::TALL <= HIDDEN.1 && top > PLACES.0);
    }

    #[test]
    fn scene_changes_are_optional_and_reversible() {
        let mut s = Settings::parse("color=violet");
        let old = s.theme;
        let dir = Path::new("assets/wallpapers");
        assert_eq!(matched(s, &dir.join("lake.jpg")), s);
        s.scenes = true;
        for (name, _) in WALLS {
            let path = dir.join(name);
            s = matched(s, &path);
            assert_eq!(Some(s.theme), scene(&path));
            assert_eq!(s.before_scene, Some(old));
        }
        let restored = Settings::restored(&s.backup()).unwrap();
        let own = matched(restored, Path::new("Pictures/lake.jpg"));
        assert_eq!((own.theme, own.before_scene), (old, None));
    }

    #[test]
    fn our_pictures_are_known() {
        assert!(is_ours(Path::new(r"C:\Program Files\Nimbus\assets\wallpapers\Lake.jpg")));
        assert!(!is_ours(Path::new(r"C:\Pictures\lake.jpg")));
        assert!(!is_ours(Path::new("")));
        assert_eq!(faded(0xFF80_4000, 0.5), 0x8040_2000);
    }

    #[test]
    fn every_wallpaper_has_a_place_for_the_clock() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("wallpapers");
        for (file, small) in WALLS {
            let ground = ground(folder.join(file));
            let (left, top, w, h) = ground.place;
            let scale = ground.scale();
            let digits = (DIGITS * scale, (DIGITS + bigclock::TALL) * scale);
            let hidden = ground.line.as_ref().map(|line| {
                let side = ((BOX.0 / 2.0 - 180.0) * scale) as usize;
                let part = |row: &f32| ((digits.1 - row) / (digits.1 - digits.0)).clamp(0.0, 1.0);
                line[side..line.len() - side].iter().map(part).sum::<f32>() / (line.len() - side * 2) as f32
            });
            // The digits are far enough from what is behind them, whatever colour the glass has.
            let mut clock = GdiTarget::new(w, h).unwrap();
            clock.clear(w, h);
            bigclock::draw(&mut clock, &mut crate::text::Fonts::new(), "08:35", BOX.0 / 2.0, DIGITS, scale, Some(&ground.pixels), ground.glass);
            let drawn = unsafe { std::slice::from_raw_parts(clock.bits as *const u32, (w * h) as usize) };
            let both = || drawn.iter().zip(&ground.pixels).filter(|(p, _)| **p >> 24 == 255);
            let (glass, behind) = (light(both().map(|p| *p.0)), light(both().map(|p| *p.1)));
            println!("{file}: glass {glass} on {behind}");
            assert!(glass.abs_diff(behind) >= 34, "{file}: {glass} on {behind}");
            println!("{file}: top {top}, behind the mountains {hidden:?}, ground {}, {:?}", light(ground.pixels.iter().copied()), ground.glass);
            assert!(left > 0 && top >= 60 && top + h < 700 && ground.pixels.len() == (w * h) as usize, "{file}");
            assert_eq!(Picture::from_bytes(small).unwrap().size(), (288, 162), "{file}");
        }
        // Without any picture it stands on the plain colour.
        let ground = ground(PathBuf::new());
        assert!(ground.line.is_none() && ground.pixels.iter().all(|p| *p == ground.pixels[0]));
    }
}
