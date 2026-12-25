// What the user can choose, and the file that keeps it.

use std::path::PathBuf;
use std::time::Duration;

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
    Size { Normal, Small, Large }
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

impl Size {
    pub fn factor(self) -> f32 {
        match self {
            Size::Small => 0.88,
            Size::Normal => 1.0,
            Size::Large => 1.2,
        }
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
    Size,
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
            // From small to large, unlike in the file.
            (Pick::Size, Language::English) => &["Small", "Normal", "Large"],
            (Pick::Size, Language::Arabic) => &["صغير", "عادي", "كبير"],
            (Pick::Corners, Language::English) => Corners::NAMES,
            (Pick::Corners, Language::Arabic) => &["دائرية", "ناعمة", "مربعة", "مقصوصة"],
        }
    }
}

const SIZES: [Size; 3] = [Size::Small, Size::Normal, Size::Large];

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
    /// Ask for new versions.
    pub updates: bool,
    /// The island floats below the edge of the screen instead of touching it.
    pub gap: bool,
    pub clock24: bool,
    pub speed: Speed,
    pub open: Open,
    pub shortcut: Shortcut,
    pub size: Size,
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
            Pick::Size => SIZES.iter().position(|s| *s == self.size).unwrap_or(1),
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
            Pick::Size => self.size = SIZES[index],
            Pick::Corners => self.corners = Corners::ALL[index],
        }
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
            updates: on("updates"),
            // Earlier versions had no such setting, and plain colours had no gap.
            gap: value("gap").map_or(THEMES[theme].look.is_some(), |_| on("gap")),
            clock24: value("clock24") == Some("1"),
            speed: Speed::parse(value("speed")),
            open: Open::parse(value("open")),
            shortcut: Shortcut::parse(value("shortcut")),
            size: Size::parse(value("size")),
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
            ("updates", s.updates),
            ("gap", s.gap),
            ("clock24", s.clock24),
        ];
        let choices = [
            ("language", s.language.name()),
            ("speed", s.speed.name()),
            ("open", s.open.name()),
            ("shortcut", s.shortcut.name()),
            ("size", s.size.name()),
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
        assert_eq!((defaults.speed, defaults.open, defaults.size), (Speed::Fast, Open::Hover, Size::Normal));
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
            Switch::Updates,
        ];
        for bits in 0..1 << switches.len() {
            let mut s = Settings { theme: bits % THEMES.len(), ..defaults };
            for (i, switch) in switches.iter().enumerate() {
                *s.switch(*switch).unwrap() = bits & (1 << i) != 0;
            }
            assert_eq!(Settings::parse(&s.text()), s);
        }
        for pick in [Pick::Language, Pick::Speed, Pick::Open, Pick::Shortcut, Pick::Place, Pick::Size, Pick::Corners] {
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

    impl Settings {
        fn switch_is_windows(mut self) -> bool {
            self.switch(Switch::AutoStart).is_none()
        }
    }
}
