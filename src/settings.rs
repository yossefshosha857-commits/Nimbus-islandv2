// What the user can choose, and the file that keeps it.

use std::path::PathBuf;
use std::time::Duration;

use crate::app::{W_PAGE, W_PAGE_MAX};
use crate::theme::{theme_index, THEMES};
use crate::updates::Version;

/// A list of names, one of which is chosen.
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($item:ident),+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
        pub enum $name { $($item),+ }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$item),+];
            pub const NAMES: &'static [&'static str] = &[$(stringify!($item)),+];

            /// The first one stands for anything that is not known.
            fn parse(text: Option<&str>) -> Self {
                let known = |t: &str| Self::NAMES.iter().position(|n| n.eq_ignore_ascii_case(t));
                Self::ALL[text.and_then(known).unwrap_or(0)]
            }

            fn name(self) -> String {
                Self::NAMES[self as usize].to_lowercase()
            }
        }
    };
}

choice!(
    /// How quickly everything reacts and moves.
    Speed { Fast, Normal, Calm }
);
choice!(
    /// What opens the folded island.
    Open { Hover, Click }
);
choice!(
    /// Shape of the island and of everything on it.
    Corners { Round, Soft, Square, Cut }
);

choice!(
    /// The keys that open and close the island from everywhere.
    Shortcut { AltQ, CtrlSpace, Off }
);
choice!(
    /// Language of everything the island says itself.
    Language { English, Arabic }
);

/// Times and speeds that belong to a `Speed`.
pub struct Pace {
    /// How long the mouse rests on the pill before the island opens, and on the
    /// thin line. Reaching for a tab must not open the island.
    pub open: Duration,
    pub open_line: Duration,
    /// How long the island waits after the mouse has left.
    pub leave: Duration,
    /// Frequency and damping of the spring, and how quickly the content fades.
    pub opening: (f32, f32, f32),
    pub folding: (f32, f32, f32),
    /// Seconds that a change of the page takes.
    pub page: f32,
}

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

impl Speed {
    pub fn pace(self) -> Pace {
        match self {
            Speed::Fast => Pace {
                open: ms(12),
                open_line: ms(110),
                leave: ms(60),
                opening: (44.0, 0.86, 44.0),
                folding: (62.0, 1.0, 70.0),
                page: 0.10,
            },
            Speed::Normal => Pace {
                open: ms(30),
                open_line: ms(200),
                leave: ms(110),
                opening: (29.0, 0.86, 27.0),
                folding: (42.0, 1.0, 46.0),
                page: 0.16,
            },
            Speed::Calm => Pace {
                open: ms(60),
                open_line: ms(350),
                leave: ms(160),
                opening: (18.0, 0.84, 15.0),
                folding: (28.0, 1.0, 30.0),
                page: 0.26,
            },
        }
    }
}

/// Settings that are pulled to where the user likes them, in percent.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Measure {
    /// Of the folded island. The pages grow with it, but never become narrower.
    Width,
    /// Of everything.
    Size,
}

/// The value of a `Measure` that nobody has changed.
pub const USUAL: u16 = 100;
/// Distance between two values.
const STEP: u16 = 5;

impl Measure {
    const fn limits(self) -> (u16, u16) {
        match self {
            Measure::Width => (70, 250),
            Measure::Size => (80, 140),
        }
    }

    pub fn values(self) -> impl Iterator<Item = u16> {
        let (least, most) = self.limits();
        (least..=most).step_by(STEP as usize)
    }

    /// Where a value is on the slider, from 0 to 1.
    pub fn place(self, value: u16) -> f32 {
        let (least, most) = self.limits();
        (value as f32 - least as f32) / (most - least) as f32
    }

    /// The closest value that can be chosen. Earlier versions had three names.
    fn parse(self, text: Option<&str>) -> u16 {
        let wanted = match text.map(|t| t.trim_end_matches('%')) {
            Some(name) if name.eq_ignore_ascii_case("small") => 90,
            Some(name) if name.eq_ignore_ascii_case("large") => 120,
            number => number.and_then(|n| n.parse().ok()).unwrap_or(USUAL),
        };
        self.values().min_by_key(|v| v.abs_diff(wanted)).unwrap_or(USUAL)
    }
}

impl Corners {
    /// Radius of an open page, a notification and the pill. The thin line and
    /// the parts of a page follow from these.
    pub fn radii(self) -> (f32, f32, f32) {
        match self {
            Corners::Round => (28.0, 21.0, 16.0),
            Corners::Soft => (18.0, 14.0, 10.0),
            Corners::Square => (8.0, 7.0, 5.0),
            Corners::Cut => (18.0, 14.0, 10.0),
        }
    }

    /// How round the parts of a page are, compared to `Round`.
    pub fn inner(self) -> f32 {
        match self {
            Corners::Round => 1.0,
            Corners::Soft => 0.62,
            Corners::Square => 0.28,
            Corners::Cut => 0.52,
        }
    }
}

/// Settings that are on or off.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Switch {
    /// Kept by Windows, not in the file.
    AutoStart,
    Clock24,
    Gaming,
    Line,
    Notices,
    Clips,
    Lyrics,
    Volume,
    Keys,
    /// Below the icons of the apps.
    Names,
    Updates,
}

/// Settings with several choices.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Pick {
    Language,
    Speed,
    Open,
    Shortcut,
    Place,
    Corners,
}

impl Pick {
    pub fn names(self, language: Language) -> &'static [&'static str] {
        match (self, language) {
            // Each in its own words, so everyone finds the way back.
            (Pick::Language, _) => &["English", "العربية"],
            (Pick::Speed, Language::English) => Speed::NAMES,
            (Pick::Speed, Language::Arabic) => &["سريعة", "عادية", "هادئة"],
            (Pick::Open, Language::English) => Open::NAMES,
            (Pick::Open, Language::Arabic) => &["بالمؤشر", "بالنقر"],
            (Pick::Shortcut, Language::English) => &["Alt Q", "Ctrl Space", "Off"],
            (Pick::Shortcut, Language::Arabic) => &["Alt Q", "Ctrl Space", "بدون"],
            (Pick::Place, Language::English) => &["Floating", "Attached"],
            (Pick::Place, Language::Arabic) => &["عائمة", "ملتصقة"],

            (Pick::Corners, Language::English) => Corners::NAMES,
            (Pick::Corners, Language::Arabic) => &["دائرية", "ناعمة", "مربعة", "مقصوصة"],
        }
    }
}


#[derive(Clone, Copy, PartialEq, Debug, Hash)]
pub struct Settings {
    pub language: Language,
    pub gaming: bool,
    /// A thin line instead of the pill while a browser is in front.
    pub line: bool,
    pub notices: bool,
    pub clips: bool,
    pub lyrics: bool,
    /// The folded island shows the volume when it changes.
    pub volume: bool,
    /// The same for Caps Lock and Num Lock.
    pub keys: bool,
    /// The names below the icons on the page with the apps.
    pub names: bool,
    /// Ask for new versions.
    pub updates: bool,
    /// The island floats below the edge of the screen instead of touching it.
    pub gap: bool,
    pub clock24: bool,
    pub speed: Speed,
    pub open: Open,
    pub shortcut: Shortcut,
    /// In percent, see `Measure`.
    pub width: u16,
    pub size: u16,
    pub corners: Corners,
    /// Index in `THEMES`.
    pub theme: usize,
    /// The newest version that the island has already told about.
    pub told: Version,
}

impl Settings {
    pub fn picked(&self, pick: Pick) -> usize {
        match pick {
            Pick::Language => self.language as usize,
            Pick::Speed => self.speed as usize,
            Pick::Open => self.open as usize,
            Pick::Shortcut => self.shortcut as usize,
            Pick::Place => !self.gap as usize,

            Pick::Corners => self.corners as usize,
        }
    }

    pub fn pick(&mut self, pick: Pick, index: usize) {
        let index = index.min(pick.names(self.language).len() - 1);
        match pick {
            Pick::Language => self.language = Language::ALL[index],
            Pick::Speed => self.speed = Speed::ALL[index],
            Pick::Open => self.open = Open::ALL[index],
            Pick::Shortcut => self.shortcut = Shortcut::ALL[index],
            Pick::Place => self.gap = index == 0,

            Pick::Corners => self.corners = Corners::ALL[index],
        }
    }

    pub fn measured(&self, which: Measure) -> u16 {
        match which {
            Measure::Width => self.width,
            Measure::Size => self.size,
        }
    }

    /// The same settings with another value here.
    pub fn with(self, which: Measure, value: u16) -> Settings {
        match which {
            Measure::Width => Settings { width: value, ..self },
            Measure::Size => Settings { size: value, ..self },
        }
    }

    /// How much larger than usual everything is.
    pub fn scale(&self) -> f32 {
        self.size as f32 / USUAL as f32
    }

    /// How much wider than usual the folded island is.
    pub fn stretch(&self) -> f32 {
        self.width as f32 / USUAL as f32
    }

    /// Width of the pages.
    pub fn page_w(&self) -> f32 {
        let grown = (Measure::Width.place(self.width) - Measure::Width.place(USUAL)) / (1.0 - Measure::Width.place(USUAL));
        (W_PAGE + (W_PAGE_MAX - W_PAGE) * grown.max(0.0)).round()
    }

    /// The value behind a switch, or None for the one that Windows keeps.
    pub fn switch(&mut self, switch: Switch) -> Option<&mut bool> {
        Some(match switch {
            Switch::AutoStart => return None,
            Switch::Clock24 => &mut self.clock24,
            Switch::Gaming => &mut self.gaming,
            Switch::Line => &mut self.line,
            Switch::Notices => &mut self.notices,
            Switch::Clips => &mut self.clips,
            Switch::Lyrics => &mut self.lyrics,
            Switch::Volume => &mut self.volume,
            Switch::Keys => &mut self.keys,
            Switch::Names => &mut self.names,
            Switch::Updates => &mut self.updates,
        })
    }

    /// Everything is on unless switched off, and each choice starts with its
    /// first name.
    pub fn parse(text: &str) -> Settings {
        let value = |name: &str| {
            text.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == name).then(|| value.trim())
            })
        };
        let on = |name| !value(name).is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false"));
        let theme = value("color").and_then(theme_index).unwrap_or(0);
        let language = value("language").map_or_else(Language::of_windows, |v| Language::parse(Some(v)));
        Settings {
            language,
            gaming: on("gaming"),
            line: on("browser_line"),
            notices: on("notifications"),
            clips: on("clips"),
            lyrics: on("lyrics"),
            volume: on("volume"),
            keys: on("keys"),
            names: on("app_names"),
            updates: on("updates"),
            // Earlier versions had no such setting, and plain colours had no gap.
            gap: value("gap").map_or(THEMES[theme].look.is_some(), |_| on("gap")),
            clock24: value("clock24") == Some("1"),
            speed: Speed::parse(value("speed")),
            open: Open::parse(value("open")),
            shortcut: Shortcut::parse(value("shortcut")),
            width: Measure::Width.parse(value("width")),
            size: Measure::Size.parse(value("size")),
            corners: Corners::parse(value("corners")),
            theme,
            told: value("told").and_then(Version::parse).unwrap_or_default(),
        }
    }

    fn text(&self) -> String {
        let s = self;
        let switches = [
            ("gaming", s.gaming),
            ("browser_line", s.line),
            ("notifications", s.notices),
            ("clips", s.clips),
            ("lyrics", s.lyrics),
            ("volume", s.volume),
            ("keys", s.keys),
            ("app_names", s.names),
            ("updates", s.updates),
            ("gap", s.gap),
            ("clock24", s.clock24),
        ];
        let choices = [
            ("language", s.language.name()),
            ("speed", s.speed.name()),
            ("open", s.open.name()),
            ("shortcut", s.shortcut.name()),
            ("width", s.width.to_string()),
            ("size", s.size.to_string()),
            ("corners", s.corners.name()),
            ("color", THEMES[s.theme].name.to_lowercase()),
            ("told", s.told.to_string()),
        ];
        let switches = switches.map(|(key, on)| format!("{key}={}\n", on as u8)).concat();
        switches + &choices.map(|(key, value)| format!("{key}={value}\n")).concat()
    }

    pub fn load() -> Settings {
        Settings::parse(&std::fs::read_to_string(settings_path()).unwrap_or_default())
    }

    pub fn save(&self) {
        let path = settings_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.text());
    }
}

const SETTINGS_DIR: &str = "NimbusIsland";

pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(SETTINGS_DIR).join("settings.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let defaults = Settings::parse("");
        assert!(defaults.gaming && defaults.line && defaults.gap && defaults.volume && defaults.keys && !defaults.clock24);
        assert_eq!((defaults.speed, defaults.open, defaults.width, defaults.size), (Speed::Fast, Open::Hover, 100, 100));
        assert_eq!(Settings::parse("color=unknown\nspeed=warp"), defaults);
        let old = Settings::parse("gaming=0\nbrowser_line=1\n");
        assert_eq!(old, Settings { gaming: false, ..defaults }, "file of an earlier version");
        assert!(!Settings::parse("color=pink").gap && Settings::parse("color=glass").gap);

        let switches = [
            Switch::Clock24,
            Switch::Gaming,
            Switch::Line,
            Switch::Notices,
            Switch::Clips,
            Switch::Lyrics,
            Switch::Volume,
            Switch::Keys,
            Switch::Names,
            Switch::Updates,
        ];
        for bits in 0..1 << switches.len() {
            let mut s = Settings { theme: bits % THEMES.len(), ..defaults };
            for (i, switch) in switches.iter().enumerate() {
                *s.switch(*switch).unwrap() = bits & (1 << i) != 0;
            }
            assert_eq!(Settings::parse(&s.text()), s);
        }
        for pick in [Pick::Language, Pick::Speed, Pick::Open, Pick::Shortcut, Pick::Place, Pick::Corners] {
            assert_eq!(pick.names(Language::English).len(), pick.names(Language::Arabic).len());
            for index in 0..pick.names(Language::English).len() {
                let mut s = defaults;
                s.pick(pick, index);
                assert_eq!((s.picked(pick), Settings::parse(&s.text())), (index, s), "{pick:?} {index}");
            }
        }
        for theme in 0..THEMES.len() {
            let s = Settings { theme, ..defaults };
            assert_eq!(Settings::parse(&s.text()), s);
        }
        let s = Settings { told: Version::parse("3.4.1").unwrap(), ..defaults };
        assert_eq!(Settings::parse(&s.text()), s);
        assert!(defaults.switch_is_windows());
    }

    #[test]
    fn measures_keep_to_their_limits() {
        let defaults = Settings::parse("");
        for which in [Measure::Width, Measure::Size] {
            let values: Vec<u16> = which.values().collect();
            assert!(values.contains(&USUAL) && values.is_sorted());
            assert_eq!((which.place(values[0]), which.place(*values.last().unwrap())), (0.0, 1.0));
            for value in values {
                let s = defaults.with(which, value);
                assert_eq!((s.measured(which), Settings::parse(&s.text())), (value, s));
                assert_eq!(s.page_w() % 2.0, 0.0, "the page stays in the middle of a pixel");
            }
        }
        // The three sizes of earlier versions, and whatever someone writes.
        for (text, size) in [("small", 90), ("Normal", 100), ("large", 120), ("93", 95), ("7%", 80), ("9000", 140), ("-5", 100), ("huge", 100)] {
            assert_eq!(Settings::parse(&format!("size={text}")).size, size, "{text}");
        }
        assert_eq!(Settings::parse("width=300").width, 250);

        let page = |width| defaults.with(Measure::Width, width).page_w();
        assert_eq!((page(70), page(100), page(105), page(250)), (W_PAGE, W_PAGE, W_PAGE + 4.0, W_PAGE_MAX));
        assert_eq!(defaults.with(Measure::Size, 140).page_w(), W_PAGE);
    }

    impl Settings {
        fn switch_is_windows(mut self) -> bool {
            self.switch(Switch::AutoStart).is_none()
        }
    }
}
