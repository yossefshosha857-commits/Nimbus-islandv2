// The cards on the desktop: the pictures of the user, the weather, the next prayer,
// today and its tasks, the song that plays with its buttons, the computer at work
// and the quick note. They stand above the wallpaper and below every window, like
// the large clock. Only the buttons of the song take clicks.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetSystemMetrics, ShowWindow, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WS_EX_NOACTIVATE,
};

use crate::app::{App, Hit};
use crate::control::{own_window, show_picture};
use crate::football::{Fixture, Stage};
use crate::gfx::{Align, Canvas, GdiTarget, Picture};
use crate::settings::Language;
use crate::system;
use crate::today::Sky;
use crate::util::argb;
use crate::widgets::icon;

/// Width of every card, in logical pixels.
const W: f32 = 280.0;
/// Room from the left edge of the screen and from its top.
const MARGIN: f32 = 28.0;
const TOP: f32 = 86.0;
const GAP: f32 = 14.0;
const PHOTO_H: f32 = 176.0;
const CARD_H: f32 = 84.0;
const SONG_H: f32 = 112.0;
/// The cards below the pictures: weather, prayer, today, song, the computer, matches and
/// the note. What was copied is not among them: anyone could read it there.
const BELOW: usize = 7;
const RADIUS: f32 = 18.0;
/// How long one picture of the folder stays.
const PHOTO_EVERY: Duration = Duration::from_secs(20);
/// How many pictures of the folder are kept.
const MOST_PHOTOS: usize = 10;
/// How often the processor and the memory are measured.
const STATS_EVERY: Duration = Duration::from_secs(2);

const TEXT: u32 = argb(246, 255, 255, 255);
const DIM: u32 = argb(190, 214, 222, 236);
const HAIR: u32 = argb(70, 255, 255, 255);

fn win_h() -> f32 {
    // The song is one of the cards below the photo.
    PHOTO_H + (BELOW - 1) as f32 * CARD_H + SONG_H + BELOW as f32 * GAP
}

/// Smaller where a screen of this height has no room for all of them above its taskbar.
fn fitting(scale: f32, screen: i32) -> f32 {
    scale.min((screen as f32 - 50.0) / (TOP + win_h()))
}

/// Where the cards stand: at the left side of the screen, under its top edge. None
/// when there is no room for them there.
fn spot(screen: (i32, i32), size: (i32, i32), margin: i32, top: i32) -> Option<(i32, i32)> {
    let (w, h) = size;
    (w + margin < screen.0 && h + top <= screen.1).then_some((margin, top))
}

/// The pictures that the worker thread has read, until the page takes them.
static PHOTOS: OnceLock<Mutex<Option<Vec<Picture>>>> = OnceLock::new();

fn photos() -> &'static Mutex<Option<Vec<Picture>>> {
    PHOTOS.get_or_init(|| Mutex::new(None))
}

fn is_picture(path: &std::path::Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp" | "webp" | "gif")
}

/// A place on the window that takes a click: left, top, width and height in logical
/// pixels, with the button that it is.
type Button = (u8, f32, f32, f32, f32);
/// Previous song, play or pause, and next song.
const PREV: u8 = 0;
const PLAY: u8 = 1;
const NEXT: u8 = 2;

pub struct Cards {
    hwnd: Option<HWND>,
    target: Option<GdiTarget>,
    /// Left and top on the screen.
    at: (i32, i32),
    scale: f32,
    /// Someone can see the card with the matches.
    pub wants_matches: bool,
    /// It stands just above the desktop.
    placed: bool,
    /// What was drawn last.
    key: u64,
    /// The pictures of the folder, the one that is shown, and when the next comes.
    photos: Vec<Picture>,
    asked: bool,
    at_photo: usize,
    next_photo: Option<Instant>,
    /// The buttons of the song, the one under the mouse and the one that was pressed.
    buttons: Vec<Button>,
    hover: Option<u8>,
    pressed: Option<u8>,
    /// The processor and the memory.
    sampler: system::StatsSampler,
    cpu: f32,
    ram: String,
    next_stats: Option<Instant>,
}

impl Default for Cards {
    fn default() -> Cards {
        Cards {
            hwnd: None,
            target: None,
            at: (0, 0),
            scale: 1.0,
            wants_matches: false,
            placed: false,
            key: 0,
            photos: Vec::new(),
            asked: false,
            at_photo: 0,
            next_photo: None,
            buttons: Vec::new(),
            hover: None,
            pressed: None,
            sampler: system::StatsSampler::new(),
            cpu: 0.0,
            ram: String::new(),
            next_stats: None,
        }
    }
}

impl Cards {
    fn close(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        self.target = None;
        self.placed = false;
        self.key = 0;
        self.buttons.clear();
        self.hover = None;
        self.pressed = None;
        self.wants_matches = false;
    }

    /// Read the pictures of the folder once, on a thread of their own.
    fn ask_photos(&mut self, scale: f32) {
        if self.asked {
            return;
        }
        self.asked = true;
        let (w, h, round) = (W * scale, PHOTO_H * scale, RADIUS * scale);
        std::thread::spawn(move || {
            let mut found = Vec::new();
            if let Some(dir) = system::pictures_folder() {
                if let Ok(entries) = std::fs::read_dir(&dir) {
                    let mut files: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|entry| entry.path())).filter(|path| is_picture(path)).collect();
                    files.sort();
                    for file in files {
                        if found.len() >= MOST_PHOTOS {
                            break;
                        }
                        let picture = std::fs::read(&file).ok().and_then(|bytes| Picture::from_bytes(&bytes)).and_then(|picture| picture.thumb(w, h, round));
                        if let Some(picture) = picture {
                            found.push(picture);
                        }
                    }
                }
            }
            if let Ok(mut guard) = photos().lock() {
                *guard = Some(found);
            }
        });
    }

    fn paint(&mut self, app: &mut App, scale: f32, (w, h): (i32, i32)) {
        let Some(mut target) = self.target.take() else { return };
        target.clear(w, h);
        target.set_transform(scale, 0.0, 0.0);
        let (p, l) = (app.palette, app.settings.language);
        let tint = if app.settings.scenes {
            crate::util::fade(crate::theme::mix(0xff101322, p.bg, 0.44), 0.88)
        } else {
            argb(150, 28, 28, 34)
        };
        self.buttons.clear();
        let mut c = target.canvas(&mut app.fonts, 0.0);
        let mut y = 0.0;

        // The pictures of the folder, one after the other.
        match self.photos.get(self.at_photo) {
            Some(picture) => c.draw_picture(picture, 0.0, y, W, PHOTO_H),
            None => {
                card(&mut c, tint, y, W, PHOTO_H);
                c.icon(icon::PICTURE, W / 2.0, y + PHOTO_H / 2.0 - 14.0, 30.0, DIM);
                c.text(l.t("No pictures yet", "لا توجد صور بعد"), 0.0, y + PHOTO_H / 2.0 + 20.0, W, 20.0, 12.5, 0, DIM, Align::Center);
            }
        }
        y += PHOTO_H + GAP;

        // The weather where the user is.
        card(&mut c, tint, y, W, CARD_H);
        match (app.today.sky_now(), app.today.place.as_ref()) {
            (Some(weather), Some(place)) => {
                let city = place.name.split(['،', ',']).next().unwrap_or(&place.name).trim().to_string();
                crate::day::draw_sky(&mut c, p, weather.sky, weather.day, 46.0, y + CARD_H / 2.0, 42.0);
                c.text(&city, 86.0, y + 15.0, 110.0, 18.0, 11.5, 0, DIM, Align::Left);
                c.text(sky_name(weather.sky, l), 86.0, y + 36.0, 120.0, 24.0, 14.5, 1, TEXT, Align::Left);
                c.text(&format!("{}°", weather.now), W - 16.0 - 86.0, y + 17.0, 86.0, 46.0, 30.0, 1, TEXT, Align::Right);
            }
            _ => {
                c.icon(icon::SUN, 46.0, y + CARD_H / 2.0, 24.0, DIM);
                c.text(l.t("Weather", "الطقس"), 86.0, y + 15.0, 180.0, 22.0, 14.0, 1, TEXT, Align::Left);
                c.text(l.t("Choose your city", "اختر مدينتك"), 86.0, y + 38.0, 180.0, 20.0, 11.5, 0, DIM, Align::Left);
            }
        }
        y += CARD_H + GAP;

        // The next prayer, its time and how far it is.
        card(&mut c, tint, y, W, CARD_H);
        c.icon(icon::CRESCENT, 46.0, y + CARD_H / 2.0, 24.0, TEXT);
        match app.prayer_ahead() {
            Some((_, name, state)) => {
                let when = prayer_time(app);
                c.text(l.t("Next prayer", "الصلاة القادمة"), 86.0, y + 15.0, 180.0, 18.0, 11.5, 0, DIM, Align::Left);
                let line = match when {
                    Some(when) => format!("{name} · {when}"),
                    None => name,
                };
                c.text(&line, 86.0, y + 35.0, 180.0, 24.0, 14.5, 1, TEXT, Align::Left);
                c.text(&state, 86.0, y + 59.0, 180.0, 16.0, 10.5, 0, DIM, Align::Left);
            }
            None => {
                c.text(l.t("Prayer times", "مواقيت الصلاة"), 86.0, y + 15.0, 180.0, 22.0, 14.0, 1, TEXT, Align::Left);
                c.text(l.t("Choose your city", "اختر مدينتك"), 86.0, y + 38.0, 180.0, 20.0, 11.5, 0, DIM, Align::Left);
            }
        }
        y += CARD_H + GAP;

        // The day of the month and the next task.
        card(&mut c, tint, y, W, CARD_H);
        let (day, month) = (app.local.wDay, app.local.wMonth);
        c.text(&day.to_string(), 0.0, y + 12.0, 76.0, 40.0, 28.0, 1, TEXT, Align::Center);
        c.text(l.month(month as u32), 0.0, y + 54.0, 76.0, 16.0, 10.0, 0, DIM, Align::Center);
        c.fill_rect(76.0, y + 16.0, 1.0, CARD_H - 32.0, HAIR);
        let head = format!("{} · {}", l.t("Today", "اليوم"), l.weekday(app.local.wDayOfWeek as u32));
        c.text(&head, 90.0, y + 15.0, W - 90.0 - 14.0, 18.0, 11.5, 0, DIM, Align::Left);
        match app.today.tasks.iter().find(|task| !task.done) {
            Some(task) => c.text(&task.text, 90.0, y + 38.0, W - 90.0 - 14.0, 24.0, 13.5, 1, TEXT, Align::Left),
            None => c.text(l.t("No tasks today", "لا مهام اليوم"), 90.0, y + 38.0, W - 90.0 - 14.0, 24.0, 13.0, 0, DIM, Align::Left),
        }
        y += CARD_H + GAP;

        // The song that plays, with its buttons and how far it is.
        card(&mut c, tint, y, W, SONG_H);
        if app.media.has_session {
            let art = 56.0;
            let art_y = y + 12.0;
            match app.art.as_ref() {
                Some(artwork) => c.draw_art(artwork, 14.0, art_y, art),
                None => {
                    c.fill_round(14.0, art_y, art, art, 12.0, argb(120, 255, 255, 255));
                    c.icon(icon::NOTE, 14.0 + art / 2.0, art_y + art / 2.0, 22.0, TEXT);
                }
            }
            let x = 82.0;
            let wide = W - x - 14.0;
            let title = if app.media.title.is_empty() { l.t("Unknown song", "أغنية غير معروفة") } else { app.media.title.as_str() };
            let about = if app.media.artist.is_empty() { l.t("Playing", "يعمل الآن") } else { app.media.artist.as_str() };
            c.text(title, x, y + 13.0, wide, 21.0, 13.5, 1, TEXT, Align::Left);
            c.text(about, x, y + 33.0, wide, 18.0, 11.5, 0, DIM, Align::Left);
            let share = crate::pages::progress(app).unwrap_or(0.0);
            c.fill_round(x, y + 56.0, wide, 3.0, 1.5, argb(80, 255, 255, 255));
            c.fill_round(x, y + 56.0, (wide * share).max(3.0), 3.0, 1.5, TEXT);
            let cy = y + 86.0;
            for (which, sign, cx) in [(PREV, icon::PREV, W / 2.0 - 46.0), (PLAY, if app.media.playing { icon::PAUSE } else { icon::PLAY }, W / 2.0), (NEXT, icon::NEXT, W / 2.0 + 46.0)] {
                if self.hover == Some(which) || self.pressed == Some(which) {
                    c.fill_circle(cx, cy, 15.0, argb(56, 255, 255, 255));
                }
                let big = if which == PLAY { 17.0 } else { 14.0 };
                c.icon(sign, cx, cy, big, if which == PLAY { TEXT } else { DIM });
                self.buttons.push((which, cx - 16.0, cy - 16.0, 32.0, 32.0));
            }
        } else {
            c.icon(icon::NOTE, 46.0, y + SONG_H / 2.0, 24.0, DIM);
            c.text(l.t("Nothing playing", "لا شيء يعمل"), 86.0, y + SONG_H / 2.0 - 10.0, 180.0, 24.0, 13.0, 0, DIM, Align::Left);
        }
        y += SONG_H + GAP;

        // The processor and the memory of the computer.
        card(&mut c, tint, y, W, CARD_H);
        let cpu = format!("{}%", self.cpu.round() as i32);
        for (i, (name, value)) in [(l.t("Processor", "المعالج"), &cpu), (l.t("Memory", "الذاكرة"), &self.ram)].into_iter().enumerate() {
            let x = if i == 0 { 16.0 } else { W / 2.0 - 14.0 };
            let wide = W / 2.0;
            c.text(name, x, y + 18.0, wide, 18.0, 11.5, 0, DIM, Align::Left);
            c.text(value, x, y + 38.0, wide, 28.0, 20.0, 1, TEXT, Align::Left);
        }
        y += CARD_H + GAP;

        // The match of today that matters most: one that is followed, a live one, or
        // the next one.
        card(&mut c, tint, y, W, CARD_H);
        c.icon(icon::BALL, 46.0, y + CARD_H / 2.0, 24.0, TEXT);
        let (head, under) = match picked_match(app) {
            Some(fixture) => match_lines(&fixture, l, app.settings.clock24),
            None if !app.settings.football => (l.t("Matches", "الماتشات").to_string(), l.t("Football is off", "كرة القدم متوقفة").to_string()),
            None if app.settings.leagues.is_empty() => (l.t("Matches", "الماتشات").to_string(), l.t("Choose leagues", "اختر الدوريات").to_string()),
            None => (l.t("Matches", "الماتشات").to_string(), l.t("No matches today", "لا مباريات اليوم").to_string()),
        };
        c.text(&head, 86.0, y + 15.0, W - 86.0 - 14.0, 24.0, 13.5, 1, TEXT, Align::Left);
        c.text(&under, 86.0, y + 39.0, W - 86.0 - 14.0, 22.0, 11.5, 0, DIM, Align::Left);
        y += CARD_H + GAP;


        // The quick note of the page of today.
        card(&mut c, tint, y, W, CARD_H);
        c.icon(icon::EDIT, 46.0, y + CARD_H / 2.0, 22.0, DIM);
        c.text(l.t("Note", "ملاحظة"), 86.0, y + 13.0, 180.0, 18.0, 11.5, 0, DIM, Align::Left);
        let note = app.today.note.trim();
        if note.is_empty() {
            c.text(l.t("No note yet", "لا ملاحظة بعد"), 86.0, y + 36.0, W - 86.0 - 14.0, 24.0, 13.0, 0, DIM, Align::Left);
        } else {
            c.text_wrap(note, 86.0, y + 34.0, W - 86.0 - 14.0, 36.0, 12.0, 0, TEXT);
        }

        drop(c);
        if let Some(hwnd) = self.hwnd {
            show_picture(hwnd, &target, w, h, 255);
        }
        self.target = Some(target);
    }
}

fn card(c: &mut Canvas, tint: u32, y: f32, w: f32, h: f32) {
    let x = 0.0;
    c.fill_round(x, y, w, h, RADIUS, tint);
    c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, RADIUS - 0.5, 1.0, argb(58, 255, 255, 255));
    c.fill_round(x + RADIUS, y + 1.0, w - RADIUS * 2.0, 1.0, 0.5, argb(46, 255, 255, 255));
}

fn sky_name(sky: Sky, l: Language) -> &'static str {
    match sky {
        Sky::Clear => l.t("Clear", "صافي"),
        Sky::Partly => l.t("Partly cloudy", "غائم جزئيًا"),
        Sky::Cloudy => l.t("Cloudy", "غائم"),
        Sky::Fog => l.t("Fog", "شبورة"),
        Sky::Rain => l.t("Rain", "مطر"),
        Sky::Snow => l.t("Snow", "ثلج"),
        Sky::Storm => l.t("Storm", "عاصفة"),
    }
}

/// The match of today that matters most: the one that is followed, a live one, or the
/// next one. None if there are none, or no answer has come yet.
fn picked_match(app: &App) -> Option<Fixture> {
    let all = app.scores.of_today(app)?;
    let rank = |f: &Fixture| match f.stage {
        Stage::Live => 0,
        Stage::Ahead => 1,
        Stage::Over => 2,
        Stage::Off => 3,
    };
    all.iter().filter(|f| app.scores.follows(f.id)).min_by_key(|f| (rank(f), f.start)).cloned()
        .or_else(|| all.iter().min_by_key(|f| (rank(f), f.start)).cloned())
}

/// The names of the two teams with their goals, when there are any, and the state of
/// the match beside the name of its league.
fn match_lines(fixture: &Fixture, l: Language, clock24: bool) -> (String, String) {
    let [home, away] = &fixture.teams;
    let waiting = format!("{} vs {}", home.name, away.name);
    let played = format!("{} {} - {} {}", home.name, home.goals, away.goals, away.name);
    let league = fixture.league_name.clone();
    let state = if fixture.stage == Stage::Ahead {
        let minutes = ((fixture.start + system::utc_offset() as i64 * 60).rem_euclid(86_400) / 60) as i32;
        return (waiting, format!("{} · {}", clock_time(minutes, l, clock24), league));
    } else if fixture.stage == Stage::Live {
        if fixture.note.trim().is_empty() { l.t("Now", "الآن").to_string() } else { fixture.note.clone() }
    } else if fixture.stage == Stage::Over {
        l.t("Ended", "انتهت").to_string()
    } else {
        return (waiting, format!("{} · {}", l.t("Called off", "مؤجلة"), league));
    };
    (played, format!("{state} · {league}"))
}

/// The time of the next prayer of today, written as the settings ask.
fn prayer_time(app: &App) -> Option<String> {
    let date = (app.local.wYear as i32, app.local.wMonth as u32, app.local.wDay as u32);
    let times = app.today.prayers(date)?;
    let minute = app.local.wHour as i32 * 60 + app.local.wMinute as i32;
    let at = times[crate::today::next_prayer(&times, minute)];
    Some(clock_time(at, app.settings.language, app.settings.clock24))
}

/// A prayer time from minutes after midnight, with `Settings::clock24` or with AM and PM.
pub fn clock_time(minutes: i32, l: Language, clock24: bool) -> String {
    let (hour, minute) = (minutes.div_euclid(60).rem_euclid(24), minutes.rem_euclid(60));
    if clock24 {
        format!("{hour:02}:{minute:02}")
    } else {
        let hour12 = (hour + 11) % 12 + 1;
        let half = l.t(if hour < 12 { "AM" } else { "PM" }, if hour < 12 { "ص" } else { "م" });
        format!("{hour12}:{minute:02} {half}")
    }
}

/// Look at the cards: they stand just above the desktop, and they are drawn again when
/// something on them has changed.
pub fn watch(app: &mut App, now: Instant) {
    let mut cards = std::mem::take(&mut app.cards);
    if !app.settings.widgets || app.hud.is_some() || app.fullscreen || app.rest.is_some() {
        cards.close();
        app.cards = cards;
        return;
    }
    if cards.asked {
        if let Ok(mut guard) = photos().lock() {
            if let Some(list) = guard.take() {
                cards.photos = list;
                cards.at_photo = 0;
                cards.next_photo = None;
            }
        }
    } else {
        cards.ask_photos(app.scale);
    }
    // The processor and the memory, every other second.
    if cards.next_stats.is_none_or(|due| now >= due) {
        cards.next_stats = Some(now + STATS_EVERY);
        cards.cpu = cards.sampler.sample_cpu();
        let (used, all) = system::sample_ram();
        let (used, all) = crate::sensors::part_of(used, all);
        cards.ram = used + &all;
    }
    let screen = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let scale = fitting(app.scale, screen.1);
    cards.scale = scale;
    let (w, h) = ((W * scale).ceil() as i32, (win_h() * scale).ceil() as i32);
    let margin = (MARGIN * scale) as i32;
    let top = (TOP * scale) as i32;
    let Some(at) = spot(screen, (w, h), margin, top) else {
        cards.close();
        app.cards = cards;
        return;
    };
    if cards.target.as_ref().is_none_or(|target| target.max_w != w || target.max_h != h) {
        cards.close();
        let (Some(target), Some(hwnd)) = (GdiTarget::new(w, h), own_window(w!("NimbusCards"), cards_proc, WS_EX_NOACTIVATE, (at.0, at.1, w, h))) else {
            app.cards = cards;
            return;
        };
        cards.target = Some(target);
        cards.hwnd = Some(hwnd);
    }
    cards.at = at;
    // Another picture every little while.
    if cards.photos.len() > 1 {
        match cards.next_photo {
            None => cards.next_photo = Some(now + PHOTO_EVERY),
            Some(due) if now >= due => {
                cards.at_photo = (cards.at_photo + 1) % cards.photos.len();
                cards.next_photo = Some(now + PHOTO_EVERY);
            }
            _ => {}
        }
    }
    // The desktop itself may be raised again by a click on it.
    if let Some(hwnd) = cards.hwnd {
        let desktop = system::desktop_window(screen);
        if !(cards.placed && desktop.is_some_and(|desktop| system::is_just_above(hwnd, desktop))) {
            cards.placed = desktop.is_some_and(|desktop| system::put_above(hwnd, desktop, at.0, at.1));
            if !cards.placed {
                // Better no cards than cards in front of a window.
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
        }
    }
    // The matches of today are asked for only while their card can be seen.
    let middle = PHOTO_H + 4.0 * CARD_H + SONG_H + 6.0 * GAP + CARD_H / 2.0;
    let there = POINT { x: at.0 + w / 2, y: at.1 + (middle * scale) as i32 };
    cards.wants_matches = app.settings.football && !app.settings.leagues.is_empty() && cards.placed && system::is_wallpaper(there);
    let mut hasher = DefaultHasher::new();
    weather_key(app, &mut hasher);
    (app.settings.scenes, app.palette.bg, app.palette.accent).hash(&mut hasher);
    app.prayer_ahead().hash(&mut hasher);

    match picked_match(app) {
        Some(f) => (1u8, f.id, f.start, f.teams[0].goals, f.teams[1].goals, f.note.clone(), format!("{:?}", f.stage), f.league_name.clone()).hash(&mut hasher),
        None => (0u8, app.settings.football, app.settings.leagues.is_empty()).hash(&mut hasher),
    }
    let (day, month, weekday) = (app.local.wDay, app.local.wMonth, app.local.wDayOfWeek);
    (day, month, weekday, app.today.tasks.iter().find(|task| !task.done).map(|task| task.text.clone())).hash(&mut hasher);
    (app.today.note.clone()).hash(&mut hasher);
    let position = app.media_position().0;
    (app.media.has_session, &app.media.title, &app.media.artist, app.media.playing, app.art_version, position as i64).hash(&mut hasher);
    (cards.cpu.round() as i32, &cards.ram).hash(&mut hasher);
    (app.settings.language, app.settings.clock24, cards.at_photo, cards.photos.len(), cards.hover, cards.pressed).hash(&mut hasher);
    let key = hasher.finish();
    if key != cards.key || cards.key == 0 {
        cards.key = key;
        cards.paint(app, scale, (w, h));
    }
    app.cards = cards;
}

fn weather_key(app: &App, h: &mut impl Hasher) {
    let weather = app.today.sky_now();
    let place = app.today.place.as_ref().map(|place| place.name.clone());
    (weather.map(|w| w.now), weather.map(|w| w.sky), weather.map(|w| w.day), place).hash(h);
}

impl App {
    /// The mouse moves on the cards, or presses one of the buttons of the song.
    pub fn on_cards_mouse(&mut self, msg: u32, px: i32, py: i32) {
        let (x, y) = (px as f32 / self.cards.scale, py as f32 / self.cards.scale);
        let found = self.cards.buttons.iter().find(|(_, bx, by, bw, bh)| x >= *bx && x <= bx + bw && y >= *by && y <= by + bh).map(|hit| hit.0);
        match msg {
            WM_MOUSEMOVE => {
                if self.cards.hover != found {
                    self.cards.hover = found;
                    self.cards.key = 0;
                }
            }
            WM_LBUTTONDOWN => {
                self.cards.pressed = found;
                self.cards.key = 0;
            }
            WM_LBUTTONUP => {
                let pressed = self.cards.pressed.take();
                self.cards.key = 0;
                if let (Some(pressed), Some(found)) = (pressed, found) {
                    if pressed == found {
                        match pressed {
                            PREV => self.activate(Hit::Prev),
                            PLAY => self.activate(Hit::Play),
                            _ => self.activate(Hit::Next),
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn cards_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_NCHITTEST {
        // Screen pixels. Only the buttons take the click; the rest passes through.
        let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
        let (cards, scale) = (&(*app).cards, (*app).cards.scale);
        let (lx, ly) = ((x - cards.at.0) as f32 / scale, (y - cards.at.1) as f32 / scale);
        let over = cards.buttons.iter().any(|(_, bx, by, bw, bh)| lx >= *bx - 2.0 && lx <= bx + bw + 2.0 && ly >= *by - 2.0 && ly <= by + bh + 2.0);
        return if over { LRESULT(1) } else { LRESULT(-1) };
    }
    if matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP) {
        let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
        (*app).on_cards_mouse(msg, x, y);
        return LRESULT(0);
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_of_a_prayer_is_written_both_ways() {
        assert_eq!(clock_time(0, Language::English, true), "00:00");
        assert_eq!(clock_time(13 * 60 + 5, Language::English, true), "13:05");
        assert_eq!(clock_time(13 * 60 + 5, Language::English, false), "1:05 PM");
        assert_eq!(clock_time(4 * 60 + 30, Language::English, false), "4:30 AM");
        assert_eq!(clock_time(18 * 60 + 42, Language::Arabic, false), "6:42 م");
        assert_eq!(clock_time(12 * 60, Language::Arabic, false), "12:00 م");
    }

    #[test]
    fn there_is_room_for_every_card() {
        // The photo and seven cards, and the song is taller than the rest.
        assert_eq!(win_h(), PHOTO_H + 6.0 * CARD_H + SONG_H + 7.0 * GAP);
        for (screen, scale) in [(1080, 1.0), (768, 1.0), (1080, 1.25), (1440, 1.5)] {
            let fits = fitting(scale, screen);
            assert!(fits <= scale && ((TOP + win_h()) * fits) as i32 + 48 <= screen, "{screen} {fits}");
        }
        assert_eq!(fitting(0.9, 1440), 0.9, "no smaller than needed");
        assert!(is_picture(std::path::Path::new("C:\\Pictures\\a.JPG")) && !is_picture(std::path::Path::new("C:\\Pictures\\a.txt")));
    }

    #[test]
    fn the_cards_stand_on_the_left_of_the_screen() {
        let at = spot((1920, 1080), (280, 900), 28, 86).unwrap();
        assert_eq!(at, (28, 86));
        assert!(at.0 + 280 < 1920 / 2, "on the left side, not the right");
        assert_eq!(spot((300, 1080), (280, 900), 28, 86), None, "no room on a narrow screen");
        assert_eq!(spot((1920, 700), (280, 900), 28, 86), None, "no room on a short screen");
    }
}
