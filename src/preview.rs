// YouTube plays a film for a moment when the mouse rests on its picture. Browsers
// tell Windows about it as about any other film: its name, and that it is playing.
// Nobody has started it, so the island keeps what it shows.
//
// What tells them apart is the title of the page. It is the name of the film when
// the user has opened it, and it stays the same while the mouse passes over others.
//
// A preview without sound only lends its name and "playing" to the film that is
// open in the same page. The length of that film stays, and the moment at which
// the browser last told its place. YouTube does not even take the name back when
// the open film plays again, so then the island has to know better.
//
// The small player of YouTube keeps the title of the page when it gets another
// film. Then only the click tells that the user has chosen it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetCursorPos, GetForegroundWindow, GetWindowTextW, WindowFromPoint, GA_ROOT,
};

use crate::lyrics;
use crate::system::MediaInfo;

/// One with a sound goes on when the mouse leaves the whole window, for example to
/// the island. What plays for longer than this is what the user listens to.
const LASTING: Duration = Duration::from_secs(60);
/// So long a film may take to begin after a click on its picture, if there was no
/// preview of it.
const BEGINS: Duration = Duration::from_secs(3);
/// The next film of a list comes this short before or after the end of the last.
const AT_THE_END: f64 = 3.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Film {
    /// The user has started it.
    Opened,
    /// Only the mouse rests on it.
    Preview,
    /// It is the one that is shown, under the name of a preview.
    Renamed,
}

/// The titles of two windows: the one under the mouse and the one in front.
pub struct Desk {
    pub under_mouse: String,
    pub front: String,
    /// The window in front.
    pub window: isize,
    /// How long ago the left button was down in a page with films.
    pub clicked: Duration,
}

/// When it was last seen down there, in milliseconds since Windows started.
static BUTTON: AtomicU64 = AtomicU64::new(0);

/// Whoever looks at the mouse has seen its left button down.
pub fn button_is_down() {
    if is_youtube(&plain(&under_mouse())) {
        BUTTON.store(unsafe { GetTickCount64() }, Ordering::Relaxed);
    }
}

fn under_mouse() -> String {
    unsafe {
        let mut mouse = POINT::default();
        let under = GetCursorPos(&mut mouse).map(|_| GetAncestor(WindowFromPoint(mouse), GA_ROOT));
        under.map_or(String::new(), |w| title(w))
    }
}

pub fn look() -> Desk {
    unsafe {
        let front = GetForegroundWindow();
        Desk {
            under_mouse: under_mouse(),
            front: title(front),
            window: front.0 as isize,
            clicked: Duration::from_millis(GetTickCount64().saturating_sub(BUTTON.load(Ordering::Relaxed))),
        }
    }
}

pub unsafe fn title(window: HWND) -> String {
    let mut text = [0u16; 512];
    let length = GetWindowTextW(window, &mut text).max(0) as usize;
    String::from_utf16_lossy(&text[..length])
}

/// The same words always look the same: one space between them, small letters, and
/// none of the invisible signs that turn Arabic around.
fn plain(text: &str) -> String {
    visible(text).to_lowercase()
}

fn visible(text: &str) -> String {
    let seen = |c: &char| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}');
    text.chars().filter(seen).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Is this the title of a page with this film? The title of a search may also have
/// the name of a film in it, but it is longer.
pub fn names(page: &str, film: &str) -> bool {
    let film = plain(film);
    let (all, long_enough) = match subject(page) {
        Some(name) => {
            let name = plain(&name);
            let long_enough = film.chars().count() * 4 >= name.chars().count() * 3;
            (name, long_enough)
        }
        None => (plain(page), true),
    };
    !film.is_empty() && long_enough && all.contains(&film)
}

/// What a page of YouTube is about: "(8) A film - YouTube - Brave" is "A film".
/// That can also be a search or a channel.
pub fn subject(page: &str) -> Option<String> {
    let page = visible(page);
    let (name, rest) = page.rsplit_once(" - YouTube")?;
    if rest.starts_with(" Music") {
        return None;
    }
    // The number of news stands in front.
    let counted = name.strip_prefix('(').and_then(|n| n.split_once(") "));
    let name = match counted {
        Some((count, name)) if count.chars().all(|c| c.is_ascii_digit() || c == '+') => name,
        _ => name,
    };
    (!name.is_empty()).then(|| name.to_string())
}

/// A page with pictures that play. The music page of YouTube has none.
fn is_youtube(page: &str) -> bool {
    page.contains("youtube") && !page.contains("youtube music")
}

#[derive(Default)]
pub struct Previews {
    /// The film that is not shown, and since when it plays with the mouse elsewhere.
    passed: Option<(String, Instant)>,
    /// The last film that was one, and since when.
    rested: Option<(String, Instant)>,
    /// The film of a browser that was shown last. A song may have taken its place, and
    /// the user goes on with it from any page.
    open: Option<(MediaInfo, Instant)>,
}

impl Previews {
    /// What is this film that a browser tells about? `shown` is what the island shows
    /// since a moment. The desk is only looked at when there is a doubt.
    pub fn judge(&mut self, film: &MediaInfo, shown: &MediaInfo, since: Instant, at: Instant, look: &dyn Fn() -> Desk) -> Film {
        let verdict = self.verdict(film, shown, since, at, look);
        if verdict == Film::Preview && self.rested.as_ref().is_none_or(|(title, _)| *title != film.title) {
            self.rested = Some((film.title.clone(), at));
        }
        if verdict == Film::Opened {
            self.is_open(film, at);
        }
        verdict
    }

    /// The island shows this one.
    pub fn is_open(&mut self, film: &MediaInfo, at: Instant) {
        if film.has_session && !film.title.is_empty() && lyrics::is_browser(&film.source_label) {
            self.open = Some((film.clone(), at));
        }
    }

    /// Another app is shown. `rests` tells of the browser with the open film when it is
    /// paused, and when it told its place last.
    pub fn follow(&mut self, shown: &str, rests: impl FnOnce(&str) -> Option<i64>) {
        if let Some((open, _)) = self.open.as_mut().filter(|(open, _)| open.source != shown) {
            if let Some(told) = rests(&open.source) {
                (open.playing, open.told) = (false, told);
            }
        }
    }

    /// The film that was open in this browser, while the island shows another app.
    pub fn behind(&self, film: &MediaInfo, shown: &MediaInfo) -> Option<(MediaInfo, Instant)> {
        self.open.clone().filter(|(open, _)| open.source == film.source && shown.source != film.source)
    }

    fn verdict(&mut self, film: &MediaInfo, shown: &MediaInfo, since: Instant, at: Instant, look: &dyn Fn() -> Desk) -> Film {
        let behind = self.behind(film, shown);
        let (shown, since) = behind.as_ref().map_or((shown, since), |(open, since)| (open, *since));
        let passed = self.passed.take().filter(|(title, _)| *title == film.title);
        let known = film.title == shown.title && film.source == shown.source;
        if known || !film.has_session || film.title.is_empty() || !lyrics::is_browser(&film.source_label) {
            return Film::Opened;
        }
        let desk = look();
        if names(&desk.under_mouse, &film.title) || names(&desk.front, &film.title) {
            return Film::Opened;
        }
        let (under_mouse, front) = (plain(&desk.under_mouse), plain(&desk.front));
        let same = film.source == shown.source && film.duration > 0.0 && (film.duration - shown.duration).abs() < 0.05;
        if same {
            return if film.told == shown.told && !shown.playing { Film::Preview } else { Film::Renamed };
        }
        // Clicked while it was a preview, or shortly before it began.
        let rests = self.rested.as_ref().filter(|(title, _)| *title == film.title).map(|(_, since)| at.duration_since(*since));
        if film.playing && desk.clicked < rests.unwrap_or(BEGINS) {
            return Film::Opened;
        }
        let could_be = is_youtube(&under_mouse);
        let begun = match passed {
            Some((_, begun)) => begun,
            // It is new. The mouse may have gone on in the meantime.
            None if (could_be || is_youtube(&front)) && !(film.playing && has_ended(shown, since, at)) => at,
            None => return Film::Opened,
        };
        let begun = if could_be || !film.playing { at } else { begun };
        if at.duration_since(begun) >= LASTING {
            return Film::Opened;
        }
        self.passed = Some((film.title.clone(), begun));
        Film::Preview
    }
}

/// Was it playing until its end? Then the next one of a list comes by itself, also
/// in a page that nobody looks at.
fn has_ended(shown: &MediaInfo, since: Instant, at: Instant) -> bool {
    let left = shown.duration - shown.position - at.duration_since(since).as_secs_f64();
    shown.playing && shown.duration > 0.0 && left.abs() < AT_THE_END
}

/// The film on the page in front, when Windows only knows an older one that is
/// paused. It is shown until something plays or the page of the old one is back.
#[derive(Default)]
pub struct InFront {
    film: Option<String>,
    /// The page that was looked at last, and whether it is the page of a film.
    seen: Option<(String, bool)>,
}

impl InFront {
    /// `is_film` looks at the address in a window. It is asked once for each page.
    pub fn film(&mut self, told: &MediaInfo, look: &dyn Fn() -> Desk, is_film: &mut dyn FnMut(isize) -> bool) -> Option<&str> {
        if !told.has_session || told.playing || !lyrics::is_browser(&told.source_label) {
            *self = InFront::default();
            return None;
        }
        let desk = look();
        if names(&desk.front, &told.title) {
            self.film = None;
        } else if let Some(name) = subject(&desk.front) {
            if self.seen.as_ref().is_none_or(|(page, _)| *page != name) {
                self.seen = Some((name.clone(), is_film(desk.window)));
            }
            if self.seen.as_ref().is_some_and(|(_, film)| *film) {
                self.film = Some(name);
            }
        }
        self.film.as_deref()
    }
}

/// What the island shows about a film of which only the page is known.
pub fn on_page(name: &str, told: &MediaInfo) -> MediaInfo {
    MediaInfo {
        title: name.to_string(),
        artist: "YouTube".to_string(),
        album: String::new(),
        position: 0.0,
        duration: 0.0,
        can_next: false,
        can_prev: false,
        can_seek: false,
        repeats: None,
        page: true,
        ..told.clone()
    }
}

/// What was shown goes on as if nothing had been told about another film.
pub fn goes_on(shown: &MediaInfo, since: Instant, at: Instant) -> MediaInfo {
    let mut film = shown.clone();
    if film.playing {
        film.position += at.duration_since(since).as_secs_f64();
        if film.duration > 0.0 && film.position >= film.duration {
            film.position = film.duration;
            film.playing = false;
        }
    }
    film
}

/// The film that is shown has moved on, but it is told under another name.
pub fn by_its_name(shown: &MediaInfo, told: &MediaInfo) -> MediaInfo {
    let (title, artist, album) = (shown.title.clone(), shown.artist.clone(), shown.album.clone());
    MediaInfo { title, artist, album, ..told.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(source: &str, title: &str, playing: bool) -> MediaInfo {
        let mut m = MediaInfo::empty();
        m.has_session = true;
        m.source = source.into();
        m.source_label = source.into();
        m.title = title.into();
        m.playing = playing;
        // Every name has its own length.
        m.duration = if title == "My film" { 200.0 } else { 300.0 + title.len() as f64 };
        m.position = 50.0;
        m
    }

    /// Asks at one moment, with the mouse over one window and another in front.
    struct Test(Previews, Instant);

    impl Test {
        fn new() -> Test {
            Test(Previews::default(), Instant::now())
        }
        fn ask(&mut self, ms: u64, film: &MediaInfo, shown: &MediaInfo, under_mouse: &str, front: &str) -> bool {
            self.clicked(ms, film, shown, under_mouse, front, u64::MAX)
        }
        /// The same, `ago` milliseconds after a click.
        fn clicked(&mut self, ms: u64, film: &MediaInfo, shown: &MediaInfo, under_mouse: &str, front: &str, ago: u64) -> bool {
            let look = || Desk { under_mouse: under_mouse.into(), front: front.into(), window: 0, clicked: Duration::from_millis(ago) };
            self.0.judge(film, shown, self.1, self.1 + Duration::from_millis(ms), &look) != Film::Opened
        }
    }

    const HOME: &str = "(3) YouTube - Brave";

    #[test]
    fn a_film_under_the_mouse_is_not_shown() {
        let (mut t, open, other) = (Test::new(), film("Brave", "My film", false), film("Brave", "Another film", true));
        let page = "My film - YouTube - Brave";
        assert!(t.ask(0, &other, &open, page, page));
        assert!(t.ask(5000, &other, &open, page, page), "however long the mouse stays");
        // The mouse leaves: the preview stops, but the browser goes on naming it.
        let stopped = film("Brave", "Another film", false);
        assert!(t.ask(5050, &other, &open, "Nimbus Island", page));
        assert!(t.ask(5100, &stopped, &open, "Nimbus Island", page));
        assert!(t.ask(60_000, &stopped, &open, "Notes", "Notes"));
        // The next picture, and at last the film that was open all the time.
        assert!(t.ask(61_000, &film("Brave", "A third film", true), &open, HOME, HOME));
        assert!(!t.ask(62_000, &film("Brave", "My film", true), &open, HOME, HOME));
    }

    #[test]
    fn a_film_goes_on_after_a_song() {
        let (mut t, song) = (Test::new(), film("Spotify", "A song", true));
        let (open, page) = (film("Brave", "My film", true), "A list - YouTube - Brave");
        assert!(!t.ask(0, &open, &film("Brave", "My film", false), page, page));
        // The song has stopped it. Now it plays again, with another page in front.
        assert!(!t.ask(9000, &open, &song, page, page), "it is no preview");
        assert!(t.ask(10_000, &film("Brave", "Another film", true), &song, page, page));
        // A preview lends its name to the film that is open, which itself has not moved.
        t.0.follow("Spotify", |app| (app == "Brave").then_some(7));
        let mut lent = MediaInfo { title: "Another film".into(), told: 7, ..open.clone() };
        let look = || Desk { under_mouse: page.into(), front: page.into(), window: 0, clicked: Duration::MAX };
        assert_eq!(t.0.judge(&lent, &song, t.1, t.1 + Duration::from_secs(11), &look), Film::Preview);
        // The user goes on with it. YouTube does not take the name back.
        lent.told = 8;
        assert_eq!(t.0.judge(&lent, &song, t.1, t.1 + Duration::from_secs(12), &look), Film::Renamed);
        assert_eq!(t.0.behind(&lent, &song).unwrap().0.title, "My film");
    }

    #[test]
    fn a_preview_only_lends_its_name() {
        let (mut p, t) = (Previews::default(), Instant::now());
        let page = || Desk { under_mouse: "My film - YouTube - Brave".into(), front: String::new(), window: 0, clicked: Duration::MAX };
        let away = || Desk { under_mouse: "Notes".into(), front: "Notes".into(), window: 0, clicked: Duration::MAX };
        let at = |ms| t + Duration::from_millis(ms);
        let mut open = film("Brave", "My film", false);
        open.told = 7;
        let mut told = MediaInfo { title: "Another film".into(), playing: true, ..open.clone() };
        assert_eq!(p.judge(&told, &open, t, at(0), &page), Film::Preview);
        assert_eq!(p.judge(&told, &open, t, at(9000), &away), Film::Preview, "the open film has not moved");
        // It plays again, and YouTube still calls it by the other name.
        (told.told, told.position) = (8, 51.0);
        assert_eq!(p.judge(&told, &open, t, at(9100), &page), Film::Renamed);
        let now = by_its_name(&open, &told);
        assert_eq!((now.title.as_str(), now.playing, now.position), ("My film", true, 51.0));
        assert_eq!(p.judge(&told, &now, t, at(9200), &away), Film::Renamed);
        // Paused under the wrong name, and the mouse goes on.
        (told.told, told.playing) = (9, false);
        assert_eq!(p.judge(&told, &now, t, at(9300), &away), Film::Renamed);
        assert!(!by_its_name(&now, &told).playing);
    }

    #[test]
    fn the_page_in_front_tells_which_film_is_open() {
        assert_eq!(subject("(848) \u{202b}فيلم\u{202c} جديد - YouTube - Brave").as_deref(), Some("فيلم جديد"));
        assert_eq!(subject("(2 of 3) A - YouTube and more - YouTube").as_deref(), Some("(2 of 3) A - YouTube and more"));
        for other in ["YouTube - Brave", "(3) YouTube", "A song - YouTube Music - Brave", "Notes"] {
            assert_eq!(subject(other), None, "{other}");
        }
        assert!(names("(2) My film - YouTube - Brave", "my  FILM") && names("My film #shorts - YouTube", "My film #shorts"));
        assert!(names("My film - YouTube - Memory usage - 315 MB", "My film") && names("My film | Player", "My film"));
        assert!(!names("my film with cats and dogs - YouTube - Brave", "My film") && !names("Notes", "") && !names("Notes", "My film"));
        let (mut old, asked) = (film("Brave", "My film", false), std::cell::Cell::new(0));
        let mut front = InFront::default();
        let mut show = |old: &MediaInfo, page: &str, film: bool| {
            let look = || Desk { under_mouse: String::new(), front: page.into(), window: 5, clicked: Duration::MAX };
            front.film(old, &look, &mut |w| { assert_eq!(w, 5); asked.set(asked.get() + 1); film }).map(str::to_string)
        };
        assert_eq!(show(&old, "My film - YouTube - Brave", true), None);
        assert_eq!(show(&old, "WhatsApp - Brave", true), None);
        assert_eq!(asked.get(), 0);
        assert_eq!(show(&old, "cats - YouTube - Brave", false), None, "a search is not a film");
        for _ in 0..3 {
            assert_eq!(show(&old, "(8) New film - YouTube - Brave", true).as_deref(), Some("New film"));
        }
        assert_eq!(asked.get(), 2, "once for each page");
        assert_eq!(show(&old, "WhatsApp - Brave", true).as_deref(), Some("New film"));
        assert_eq!(show(&old, "My film - YouTube - Brave", true), None, "back at the old one");
        assert_eq!(show(&old, "New film - YouTube - Brave", true).as_deref(), Some("New film"));
        let shown = on_page("New film", &old);
        assert!(shown.page && shown.has_session && !shown.playing && shown.duration == 0.0);
        old.playing = true;
        assert_eq!(show(&old, "New film - YouTube - Brave", true), None, "the old one plays again");
        old.playing = false;
        assert_eq!(show(&old, "Notes", true), None);
        old.source_label = "Spotify".into();
        assert_eq!(show(&old, "New film - YouTube - Brave", true), None);
    }

    #[test]
    fn a_preview_goes_on_when_the_mouse_leaves_the_window() {
        let (mut t, open, other) = (Test::new(), film("Brave", "My film", false), film("Brave", "Another film", true));
        assert!(t.ask(0, &other, &open, HOME, HOME));
        for ms in [500, 5000, 50_000] {
            assert!(t.ask(ms, &other, &open, "Nimbus Island", HOME), "{ms}");
        }
        assert!(!t.ask(60_100, &other, &open, "Notes", HOME), "someone listens to it");
    }

    #[test]
    fn a_click_opens_a_film_in_the_small_player() {
        let (open, next) = (film("Brave", "My film", false), film("Brave", "Another film", true));
        let page = "My film - YouTube - Brave";
        // Without a sound it is told with the length of the open film.
        let mut silent = next.clone();
        silent.duration = open.duration;
        let mut t = Test::new();
        assert!(t.clicked(0, &silent, &open, page, page, 1000), "a click before is not meant for it");
        assert!(t.clicked(5000, &silent, &open, page, page, 6000));
        assert!(t.clicked(5100, &silent, &open, page, page, 50), "clicked, but it has not begun yet");
        assert!(!t.ask(5600, &MediaInfo::empty(), &open, page, page));
        assert!(!t.clicked(9000, &next, &MediaInfo::empty(), page, page, 3950), "now it plays");
        // A quick click, before there is a preview.
        assert!(!Test::new().clicked(0, &next, &open, page, page, 900));
        // One with a sound, and nobody has clicked for a while.
        let mut t = Test::new();
        assert!(t.clicked(0, &next, &open, page, page, 8000));
        assert!(t.clicked(4000, &next, &open, page, page, 12_000));
        assert!(!t.clicked(4500, &next, &open, page, page, 100));
    }

    #[test]
    fn a_film_that_the_user_opens_is_shown_at_once() {
        let (mut t, open) = (Test::new(), film("Brave", "My film", true));
        let next = film("Brave", "Second  Film: الجزء 2", true);
        assert!(!t.ask(0, &next, &open, "Second Film: \u{200f}الجزء 2\u{200e} - YouTube - Brave", ""));
        // The mouse rests on it first, and then it is opened.
        assert!(t.ask(1000, &next, &open, HOME, HOME));
        assert!(!t.ask(1100, &next, &open, "(3) second film: الجزء 2 - YouTube - Brave", HOME));
        // With the keyboard, while the mouse is somewhere else.
        assert!(!t.ask(2000, &next, &open, "Notes", "Second Film: الجزء 2 - YouTube - Brave"));
    }

    #[test]
    fn only_the_pictures_of_youtube_are_doubted() {
        let (mut t, open) = (Test::new(), film("Brave", "My film", true));
        let next = film("Brave", "Another film", true);
        assert!(!t.ask(0, &next, &open, "Notes", "Mail - Brave"), "it plays in a page behind");
        assert!(!t.ask(0, &next, &open, "Something | YouTube Music - Brave", "YouTube Music - Brave"));
        assert!(!t.ask(0, &film("Spotify.exe", "A song", true), &open, HOME, HOME), "not from a browser");
        assert!(!t.ask(0, &MediaInfo::empty(), &open, HOME, HOME));
    }


    #[test]
    fn the_next_film_of_a_list_is_shown() {
        let (mut t, open, next) = (Test::new(), film("Brave", "My film", true), film("Brave", "Another film", true));
        assert!(t.ask(20_000, &next, &open, HOME, HOME), "in the middle of the film");
        let mut t = Test::new();
        assert!(!t.ask(149_500, &next, &open, HOME, HOME), "at its end");
    }

    #[test]
    fn the_film_behind_goes_on_to_its_end() {
        let t = Instant::now();
        let at = |s| t + Duration::from_secs(s);
        let plays = goes_on(&film("Brave", "My film", true), t, at(10));
        assert!(plays.playing && (plays.position - 60.0).abs() < 0.01);
        let over = goes_on(&film("Brave", "My film", true), t, at(500));
        assert!(!over.playing && over.position == 200.0);
        assert_eq!(goes_on(&film("Brave", "My film", false), t, at(10)).position, 50.0);
    }

    #[test]
    #[ignore = "opens a tiny window under the mouse for a moment"]
    fn live_look() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let mut mouse = POINT::default();
            GetCursorPos(&mut mouse).unwrap();
            let style = (WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP | WS_VISIBLE);
            let name = w!("A film - YouTube - Brave");
            let window = CreateWindowExW(style.0, w!("STATIC"), name, style.1, mouse.x - 30, mouse.y - 30, 60, 60, None, None, None, None);
            let inside = CreateWindowExW(Default::default(), w!("BUTTON"), w!("inside"), WS_CHILD | WS_VISIBLE, 0, 0, 60, 60, window.as_ref().ok().copied(), None, None, None);
            let desk = look();
            let _ = DestroyWindow(window.unwrap());
            assert!(inside.is_ok());
            assert_eq!(desk.under_mouse, "A film - YouTube - Brave");
            assert!(desk.clicked > Duration::from_secs(1));
            button_is_down();
            assert!(look().clicked < Duration::from_millis(500));
            assert_ne!(desk.front, desk.under_mouse);
        }
    }
}