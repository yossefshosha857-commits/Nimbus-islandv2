// The resting screen: the wallpaper with a large clock, the date and the song, and
// nothing else. A key or a click brings everything back. It is no lock: whoever wants
// one takes the button with the lock.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_MEDIA_PLAY_PAUSE, VK_UP, VK_VOLUME_MUTE};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetSystemMetrics, SetWindowPos, ShowWindow, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEWHEEL,
    WM_RBUTTONDOWN, WM_SYSKEYDOWN,
};

use crate::app::{App, Hit, LyricsState};
use crate::bigclock::{self, Glass};
use crate::control::{own_window, show_picture};
use crate::desk::{self, HIGH};
use crate::gfx::{Align, GdiTarget, Picture};
use crate::system;
use crate::util::{argb, ease_out, rgb};
use crate::widgets::{icon, turn_arrow};

const COMES: Duration = Duration::from_millis(420);
const GOES: Duration = Duration::from_millis(220);
/// The rows for the words of the song, and how long a new line needs to appear.
const WORDS: (f32, f32) = (810.0, 950.0);
const TURNS: Duration = Duration::from_millis(280);
/// How long the volume number stays after a change, and how it comes and goes.
const VOLUME_SHOW: Duration = Duration::from_millis(1300);
const FADE_IN: Duration = Duration::from_millis(120);
const FADE_OUT: Duration = Duration::from_millis(260);
const WHITE: u32 = rgb(255, 255, 255);

pub struct Rest {
    pub hwnd: HWND,
    pub target: GdiTarget,
    /// The wallpaper, a little darker.
    scene: GdiTarget,
    pub size: (i32, i32),
    opened: Instant,
    pub closing: Option<Instant>,
    key: u64,
    /// The island is above it, with a message.
    pub lifted: bool,
    /// The buttons of the song and of the volume.
    pub hits: Vec<(Hit, [f32; 4])>,
    glass: Glass,
    /// The line of the song that is shown, and since when.
    line: Option<usize>,
    turned: Instant,
    /// The volume that was seen last, and when its number is shown: from, to.
    sound: (i32, bool),
    volume_at: Option<(Instant, Instant)>,
}

impl Rest {
    pub(crate) fn screen_size() -> (i32, i32) {
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
    }

    pub(crate) fn new(app: &mut App) -> Option<Box<Rest>> {
        let (w, h) = Self::screen_size();
        let (target, mut scene) = (GdiTarget::new(w, h)?, GdiTarget::new(w, h)?);
        scene.clear(w, h);
        let mut c = scene.canvas(&mut app.fonts, 0.0);
        c.fill_rect(0.0, 0.0, w as f32, h as f32, rgb(16, 16, 22));
        if let Some(picture) = std::fs::read(system::wallpaper()).ok().and_then(|bytes| Picture::from_bytes(&bytes)) {
            let (x, y, pw, ph) = desk::filling(picture.size(), (w, h));
            c.draw_picture(&picture, x, y, pw, ph);
        }
        c.fill_rect(0.0, 0.0, w as f32, h as f32, argb(64, 0, 0, 0));
        drop(c);
        let behind = unsafe { std::slice::from_raw_parts((scene.bits as *const u32).add((w * (h / 10)) as usize), (w * (h / 4)) as usize) };
        let glass = desk::glass_on(behind, false);
        let hwnd = own_window(w!("NimbusRest"), rest_proc, WINDOW_EX_STYLE(0), (0, 0, w, h))?;
        // A large picture takes a moment to load, and only then it begins to appear.
        let opened = Instant::now();
        let (hits, line) = (Vec::new(), None);
        let sound = if app.audio.ok { ((app.audio.volume * 100.0).round() as i32, app.audio.muted) } else { (-1, false) };
        Some(Box::new(Rest { hwnd, target, scene, size: (w, h), opened, closing: None, key: 0, lifted: false, hits, glass, line, turned: opened, sound, volume_at: None }))
    }

    /// Show the number of the volume for a moment, and keep it while it changes.
    fn show_volume(&mut self, now: Instant) {
        let end = now + VOLUME_SHOW;
        self.volume_at = Some(match self.volume_at {
            Some((start, last)) if now < last => {
                let start = if now >= last - FADE_OUT { now } else { start };
                (start, end.max(last))
            }
            _ => (now, end),
        });
    }

    /// The line that is being sung, and below it the next one. Only their rows are drawn
    /// again.
    fn paint_words(&mut self, app: &mut App, now: Instant) {
        let scale = self.size.1 as f32 / HIGH;
        let wide = self.size.0 as f32 / scale;
        self.target.copy_rows(&self.scene, (WORDS.0 * scale) as i32..(WORDS.1 * scale) as i32);
        let mut c = self.target.canvas(&mut app.fonts, 0.0);
        let LyricsState::Found(lyrics) = &app.lyrics else { return };
        if !lyrics.timed {
            return;
        }
        let sung = self.line.and_then(|line| lyrics.lines.get(line)).map_or("", |line| line.text.as_str());
        let later = &lyrics.lines[self.line.map_or(0, |line| line + 1).min(lyrics.lines.len())..];
        let next = later.iter().map(|line| line.text.as_str()).find(|text| !text.is_empty()).unwrap_or_default();
        let part = ease_out((now.saturating_duration_since(self.turned).as_secs_f32() / TURNS.as_secs_f32()).min(1.0));
        let room = wide - 200.0;
        for (text, y, most, weight, strong) in [(sung, 822.0, 36.0, 1, 1.0), (next, 888.0, 22.0, 0, 0.62)] {
            // A long line becomes smaller, and never loses its end.
            let long = c.measure(text, most, weight) + 4.0;
            let size = if long > room { most * room / long } else { most };
            let y = y + (1.0 - part) * 12.0;
            c.alpha = part * strong;
            c.text(text, 0.0, y + 1.6, wide, 48.0, size, weight, argb(130, 0, 0, 0), Align::Center);
            c.text(text, 0.0, y, wide, 48.0, size, weight, WHITE, Align::Center);
        }
    }

    /// The first moment after it opens. A change of the window in front then is
    /// not the user leaving it.
    pub fn settling(&self) -> bool {
        self.opened.elapsed() < COMES + Duration::from_millis(150)
    }

    pub fn paint(&mut self, app: &mut App, now: Instant) {
        let (w, h) = self.size;
        let scale = h as f32 / HIGH;
        let wide = w as f32 / scale;
        self.target.copy_from(&self.scene, w, h);
        self.target.set_transform(scale, 0.0, 0.0);
        self.hits.clear();
        let mut c = self.target.canvas(&mut app.fonts, 0.0);
        let l = app.settings.language;
        desk::draw_date(app, &mut c, 78.0, wide, false);
        drop(c);
        bigclock::draw(&mut self.target, &mut app.fonts, &app.hour_and_minute(), wide / 2.0, 130.0, scale, None, self.glass);
        let mut c = self.target.canvas(&mut app.fonts, 0.0);
        let m = &app.media;
        if m.has_session {
            const CARD: (f32, f32) = (400.0, 92.0);
            let (x, y) = ((wide - CARD.0) / 2.0, 352.0);
            c.fill_round(x, y, CARD.0, CARD.1, 24.0, argb(120, 24, 24, 30));
            c.stroke_round(x + 0.5, y + 0.5, CARD.0 - 1.0, CARD.1 - 1.0, 23.5, 1.0, argb(60, 255, 255, 255));
            match &app.art {
                Some(art) => c.draw_art(art, x + 14.0, y + 14.0, 64.0),
                None => c.icon(icon::NOTE, x + 46.0, y + 46.0, 26.0, WHITE),
            }
            if m.other {
                // Something else plays too, or is paused: the arrow turns to it.
                turn_arrow(&mut c, x + 14.0 + 64.0 - 12.0, y + 14.0 + 64.0 - 13.0, 20.0);
                self.hits.push((Hit::Turn, [x + 8.0, y + 8.0, 80.0, 80.0]));
            }
            c.text(&m.title, x + 92.0, y + 23.0, 172.0, 24.0, 16.0, 1, WHITE, Align::Left);
            c.text(&m.artist, x + 92.0, y + 46.0, 172.0, 22.0, 13.5, 0, argb(190, 255, 255, 255), Align::Left);
            let play = if m.playing { icon::PAUSE } else { icon::PLAY };
            for (i, (hit, sign, size)) in [(Hit::Prev, icon::PREV, 17.0), (Hit::Play, play, 23.0), (Hit::Next, icon::NEXT, 17.0)].into_iter().enumerate() {
                let (cx, cy) = (x + 288.0 + i as f32 * 42.0, y + CARD.1 / 2.0);
                c.icon(sign, cx, cy, size, WHITE);
                self.hits.push((hit, [cx - 20.0, cy - 22.0, 40.0, 44.0]));
            }
        }
        let alpha = volume_alpha(self.volume_at, now);
        if app.audio.ok && alpha > 0.004 {
            // Only the number, in a small glass pill of the same kind as the song card.
            const PILL: (f32, f32) = (92.0, 44.0);
            let (x, y) = ((wide - PILL.0) / 2.0, if m.has_session { 456.0 } else { 352.0 });
            let (volume, muted) = (app.audio.volume, app.audio.muted);
            let number = format!("{}", if muted { 0 } else { (volume * 100.0).round() as i32 });
            c.alpha = alpha;
            c.fill_round(x, y, PILL.0, PILL.1, 22.0, argb(120, 24, 24, 30));
            c.stroke_round(x + 0.5, y + 0.5, PILL.0 - 1.0, PILL.1 - 1.0, 21.5, 1.0, argb(60, 255, 255, 255));
            c.text(&number, x, y + 8.0, PILL.0, 26.0, 17.0, 1, WHITE, Align::Center);
            c.alpha = 1.0;
        }
        let how = l.t("Press a key or click to come back", "اضغط أي زر للرجوع");
        c.text(how, 0.0, HIGH - 84.0, wide, 26.0, 14.0, 0, argb(150, 255, 255, 255), Align::Center);
        drop(c);
        self.paint_words(app, Instant::now());
    }

    /// How much of it is seen.
    fn seen(&self, now: Instant) -> f32 {
        let part = |since: Instant, long: Duration| (now.saturating_duration_since(since).as_secs_f32() / long.as_secs_f32()).min(1.0);
        ease_out(part(self.opened, COMES)) * self.closing.map_or(1.0, |at| 1.0 - part(at, GOES))
    }
}

impl Drop for Rest {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}


/// How visible the number of the volume is: it fades in and out.
fn volume_alpha(at: Option<(Instant, Instant)>, now: Instant) -> f32 {
    let Some((start, end)) = at else { return 0.0 };
    if now < start || now >= end {
        return 0.0;
    }
    let inside = ease_out((now.duration_since(start).as_secs_f32() / FADE_IN.as_secs_f32()).min(1.0));
    let outside = ease_out((end.duration_since(now).as_secs_f32() / FADE_OUT.as_secs_f32()).min(1.0));
    inside.min(outside)
}

fn key_of(app: &App) -> u64 {
    let mut h = DefaultHasher::new();
    let (m, sound) = (&app.media, &app.audio);
    (app.hour_and_minute(), app.local.wDay, m.has_session, m.playing, m.other, &m.title, &m.artist, app.art_version).hash(&mut h);
    (sound.ok, sound.muted, (sound.volume * 100.0).round() as i32, app.lyrics_version).hash(&mut h);
    h.finish()
}

impl App {
    pub fn start_rest(&mut self) {
        if self.rest.is_some() || self.hud.is_some() {
            return;
        }
        self.close_center();
        self.collapse();
        self.rest = Rest::new(self);
        // The words of the song are followed from now on.
        self.next_frame = Instant::now();
        self.watch_bar();
        self.tick_rest(Instant::now());
        if let Some(rest) = &self.rest {
            let _ = unsafe { ShowWindow(rest.hwnd, SW_SHOWNOACTIVATE) };
            system::take_focus(rest.hwnd);
        }
    }

    pub fn end_rest(&mut self) {
        if let Some(rest) = &mut self.rest {
            rest.closing.get_or_insert(Instant::now());
        }
    }

    /// It covers the island too, but a message comes above it for as long as it is there.
    pub fn keep_rest_on_top(&mut self) {
        let Some(rest) = &mut self.rest else { return };
        let lifted = self.notice.is_some();
        if lifted != rest.lifted {
            rest.lifted = lifted;
            let above = if lifted { self.hwnd } else { rest.hwnd };
            let how = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = unsafe { SetWindowPos(above, Some(crate::pointer::topmost_after()), 0, 0, 0, 0, how) };
        }
    }

    /// Draw it again when a minute is over or the song changes. Returns when to look
    /// the next time.
    pub fn tick_rest(&mut self, now: Instant) -> Option<Instant> {
        let mut rest = self.rest.take()?;
        if rest.closing.is_some_and(|at| now >= at + GOES) {
            drop(rest);
            self.next_gamewatch = now;
            return None;
        }
        let (key, line) = (key_of(self), self.lyric_line);
        const LAST: Duration = Duration::from_millis(40);
        if line != rest.line {
            (rest.line, rest.turned) = (line, now);
        }
        let sound = if self.audio.ok { ((self.audio.volume * 100.0).round() as i32, self.audio.muted) } else { (-1, false) };
        if sound != rest.sound {
            rest.sound = sound;
            rest.show_volume(now);
        }
        let expired = rest.volume_at.is_some_and(|(_, end)| now >= end);
        if expired {
            rest.volume_at = None;
        }
        let volume_moving = rest
            .volume_at
            .is_some_and(|(start, end)| now < start + FADE_IN + LAST || now + FADE_OUT + LAST > end);
        let turns = now < rest.turned + TURNS + LAST;
        let moves = turns || rest.closing.is_some() || now < rest.opened + COMES + LAST || volume_moving;
        if key != rest.key || expired || volume_moving {
            rest.key = key;
            rest.paint(self, now);
        } else if turns {
            rest.paint_words(self, now);
        } else if !moves {
            self.rest = Some(rest);
            return Some(now + Duration::from_secs(1));
        }
        show_picture(rest.hwnd, &rest.target, rest.size.0, rest.size.1, (rest.seen(now) * 255.0) as u8);
        self.rest = Some(rest);
        Some(now + if moves { self.fast_frame } else { Duration::from_secs(1) })
    }

    fn on_rest_click(&mut self, x: i32, y: i32) {
        let Some(rest) = &self.rest else { return };
        let scale = rest.size.1 as f32 / HIGH;
        let (x, y) = (x as f32 / scale, y as f32 / scale);
        let hit = rest.hits.iter().find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
        match hit.map(|(hit, _)| *hit) {
            Some(hit) => self.activate(hit),
            None => self.end_rest(),
        }
    }
}

unsafe extern "system" fn rest_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_LBUTTONDOWN => (*app).on_rest_click(lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32),
        WM_MOUSEWHEEL => (*app).activate(Hit::VolumeStep((wparam.0 >> 16) as i16 > 0)),
        WM_KEYDOWN if [VK_UP.0, VK_DOWN.0].contains(&(wparam.0 as u16)) => (*app).activate(Hit::VolumeStep(wparam.0 as u16 == VK_UP.0)),
        // The keys for the volume and the song do their work, and it stays.
        WM_KEYDOWN if (VK_VOLUME_MUTE.0..=VK_MEDIA_PLAY_PAUSE.0).contains(&(wparam.0 as u16)) => {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_RBUTTONDOWN => (*app).end_rest(),
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_number_comes_and_goes() {
        let now = Instant::now();
        let at = Some((now, now + VOLUME_SHOW));
        assert_eq!(volume_alpha(None, now), 0.0);
        assert_eq!(volume_alpha(at, now + VOLUME_SHOW), 0.0, "gone at the end");
        assert_eq!(volume_alpha(at, now + VOLUME_SHOW + FADE_IN), 0.0, "and stays gone");
        let opening = volume_alpha(at, now + FADE_IN / 2);
        assert!(opening > 0.0 && opening < 1.0, "it fades in: {opening}");
        assert!((volume_alpha(at, now + FADE_IN) - 1.0).abs() < 0.01, "then it is clear");
        let leaving = volume_alpha(at, now + VOLUME_SHOW - FADE_OUT / 2);
        assert!(leaving > 0.0 && leaving < 1.0, "it fades out: {leaving}");
    }
}