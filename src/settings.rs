// What the user can choose, and the file that keeps it.

use std::path::PathBuf;
use std::time::Duration;

use crate::app::{W_PAGE, W_PAGE_MAX};
use crate::control::{Pieces, COLOURS, OWN_COLOUR};
use crate::football::Leagues;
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

            fn known(text: &str) -> Option<Self> {
                Self::NAMES.iter().position(|n| n.eq_ignore_ascii_case(text)).map(|i| Self::ALL[i])
            }

            /// The first one stands for anything that is not known.
            #[allow(dead_code)]
            fn parse(text: Option<&str>) -> Self {
                text.and_then(Self::known).unwrap_or(Self::ALL[0])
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
choice!(
    /// How the folded island shows itself over a window.
    Cover { Full, Line, Hidden }
);
choice!(
    /// What the island does while a film fills the screen. Games are always left
    /// alone.
    Film { Line, Silent, Island }
);
choice!(
    /// Where the numbers of a game stand.
    Corner { Middle, Left, Right }
);
choice!(
    /// One number of the gaming HUD.
    Stat { Fps, Low, Cpu, Gpu, Heat, Ram, Memory, Clock, Played }
);
choice!(
    /// When the island tells about a prayer: before it and at its time, only at
    /// its time, or never.
    Prayer { Early, Time, Off }
);
choice!(
    /// When the little cloud comes: now and then, only to say hello, or never.
    Pal { Often, Hello, Off }
);
choice!(
    /// Whose voice says the answers.
    Speaker { Man, Woman, Off }
);
choice!(
    /// The key that starts and ends writing by voice.
    VoiceKey { AltW, F9, Off }
);

impl Film {
    /// The least that the island hides over a film.
    pub fn cover(self) -> Cover {
        match self {
            Film::Line => Cover::Line,
            Film::Silent => Cover::Hidden,
            Film::Island => Cover::Full,
        }
    }
}

/// The numbers of the gaming HUD that were chosen, from left to right.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Stats([Option<Stat>; Stats::MOST]);

impl Stats {
    /// More of them would cover too much of a game.
    pub const MOST: usize = 6;
    pub const USUAL: Stats = Stats::of(&[Stat::Fps, Stat::Cpu, Stat::Gpu, Stat::Heat, Stat::Ram]);

    const fn of(stats: &[Stat]) -> Stats {
        let (mut all, mut i) = ([None; Stats::MOST], 0);
        while i < stats.len() && i < Stats::MOST {
            all[i] = Some(stats[i]);
            i += 1;
        }
        Stats(all)
    }

    pub fn iter(self) -> impl Iterator<Item = Stat> {
        self.0.into_iter().flatten()
    }

    pub fn has(self, stat: Stat) -> bool {
        self.iter().any(|s| s == stat)
    }

    pub fn is_full(self) -> bool {
        self.iter().count() == Stats::MOST
    }

    fn without(self, stat: Stat) -> Vec<Stat> {
        self.iter().filter(|s| *s != stat).collect()
    }

    /// Choose a number, which then comes last, or leave it out. One of them always
    /// stays.
    pub fn turned(self, stat: Stat) -> Stats {
        let mut chosen = self.without(stat);
        if !self.has(stat) {
            chosen.push(stat);
        }
        if chosen.is_empty() || chosen.len() > Stats::MOST { self } else { Stats::of(&chosen) }
    }

    /// Give one of them another place. The first one is on the left.
    pub fn moved(self, stat: Stat, to: usize) -> Stats {
        if !self.has(stat) {
            return self;
        }
        let mut chosen = self.without(stat);
        chosen.insert(to.min(chosen.len()), stat);
        Stats::of(&chosen)
    }

    fn parse(text: Option<&str>) -> Stats {
        let mut chosen = Vec::new();
        for stat in text.unwrap_or_default().split(',').filter_map(|n| Stat::known(n.trim())) {
            if !chosen.contains(&stat) {
                chosen.push(stat);
            }
        }
        if chosen.is_empty() { Stats::USUAL } else { Stats::of(&chosen) }
    }

    fn text(self) -> String {
        self.iter().map(Stat::name).collect::<Vec<_>>().join(",")
    }
}

/// Any key that the user has chosen, together with those that are held. Without a
/// key it is `Key::default()`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub struct Key {
    pub held: u8,
    pub key: u8,
}

impl Key {
    pub const ALT: u8 = 1;
    pub const CTRL: u8 = 2;
    pub const SHIFT: u8 = 4;
    /// Alt+X, the key for spoken commands until another one is chosen.
    pub const ORDERS: Key = Key { held: Key::ALT, key: b'X' };
    /// Alt+T copies the text in a part of the screen.
    pub const COPY: Key = Key { held: Key::ALT, key: b'T' };

    pub fn is_none(self) -> bool {
        self.key == 0
    }

    /// Shift, Ctrl and Alt are only held, and the Windows key belongs to Windows.
    pub fn is_held(key: u8) -> bool {
        matches!(key, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
    }

    /// Mouse buttons and signs that are no keys at all.
    pub fn is_real(key: u8) -> bool {
        !matches!(key, 0..=0x07 | 0xE5 | 0xE7 | 0xFF)
    }

    /// Every key will do, also a letter. Only what changes windows, copies and
    /// pastes stays with Windows, and Esc is there to take the key away.
    pub fn is_free(self) -> bool {
        let windows = self.held & Key::ALT != 0 && matches!(self.key, 0x09 | 0x73);
        let usual = self.held == Key::CTRL && matches!(self.key, b'A' | b'C' | b'S' | b'V' | b'X' | b'Y' | b'Z');
        Key::is_real(self.key) && self.key != 0x1B && !windows && !usual && !Key::is_held(self.key)
    }

    /// Would it write, delete or move something? Then the user will miss it.
    pub fn writes(self) -> bool {
        let writing = matches!(self.key, 0x08 | 0x09 | 0x0D | 0x20..=0x28 | 0x2E | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2);
        self.held & (Key::ALT | Key::CTRL) == 0 && writing
    }

    pub fn name(self) -> String {
        if self.is_none() {
            return String::new();
        }
        let key = match self.key {
            k @ (b'A'..=b'Z' | b'0'..=b'9') => (k as char).to_string(),
            k @ 0x70..=0x87 => format!("F{}", k - 0x6F),
            k @ 0x60..=0x69 => format!("Num {}", k - 0x60),
            0x08 => "Backspace".into(),
            0x09 => "Tab".into(),
            0x0D => "Enter".into(),
            0x13 => "Pause".into(),
            0x14 => "Caps Lock".into(),
            0x20 => "Space".into(),
            0x21 => "Page Up".into(),
            0x22 => "Page Down".into(),
            0x23 => "End".into(),
            0x24 => "Home".into(),
            0x25 => "Left".into(),
            0x26 => "Up".into(),
            0x27 => "Right".into(),
            0x28 => "Down".into(),
            0x2C => "Print Screen".into(),
            0x2D => "Insert".into(),
            0x2E => "Delete".into(),
            0x5D => "Menu".into(),
            0x6A => "Num *".into(),
            0x6B => "Num +".into(),
            0x6D => "Num -".into(),
            0x6E => "Num .".into(),
            0x6F => "Num /".into(),
            0x90 => "Num Lock".into(),
            0x91 => "Scroll Lock".into(),
            0xAD => "Mute".into(),
            0xAE => "Volume Down".into(),
            0xAF => "Volume Up".into(),
            0xB0 => "Next".into(),
            0xB1 => "Previous".into(),
            0xB2 => "Stop".into(),
            0xB3 => "Play".into(),
            0xBA => ";".into(),
            0xBB => "=".into(),
            0xBC => ",".into(),
            0xBD => "-".into(),
            0xBE => ".".into(),
            0xBF => "/".into(),
            0xC0 => "`".into(),
            0xDB => "[".into(),
            0xDC => "\\".into(),
            0xDD => "]".into(),
            0xDE => "'".into(),
            k => format!("Key {k}"),
        };
        let held = [(Key::CTRL, "Ctrl+"), (Key::ALT, "Alt+"), (Key::SHIFT, "Shift+")];
        held.iter().filter(|(bit, _)| self.held & bit != 0).map(|(_, name)| *name).chain([&*key]).collect()
    }

    fn parse(text: Option<&str>) -> Key {
        let parts = text.and_then(|t| t.split_once('+')).and_then(|(h, k)| Some((h.parse().ok()?, k.parse().ok()?)));
        parts.map(|(held, key)| Key { held, key }).filter(|k| k.held < 8 && k.is_free()).unwrap_or_default()
    }

    fn text(self) -> String {
        format!("{}+{}", self.held, self.key)
    }
}

impl VoiceKey {
    pub fn key(self) -> Key {
        match self {
            VoiceKey::AltW => Key { held: Key::ALT, key: b'W' },
            VoiceKey::F9 => Key { held: 0, key: 0x78 },
            VoiceKey::Off => Key::default(),
        }
    }
}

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
                open: ms(0),
                open_line: ms(60),
                leave: ms(60),
                opening: (30.0, 0.70, 36.0),
                folding: (62.0, 1.0, 70.0),
                page: 0.16,
            },
            Speed::Normal => Pace {
                open: ms(10),
                open_line: ms(100),
                leave: ms(110),
                opening: (22.0, 0.70, 27.0),
                folding: (42.0, 1.0, 46.0),
                page: 0.22,
            },
            Speed::Calm => Pace {
                open: ms(20),
                open_line: ms(140),
                leave: ms(160),
                opening: (16.0, 0.70, 20.0),
                folding: (28.0, 1.0, 30.0),
                page: 0.30,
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
    /// Custom glass cursor scale in percent.
    CursorSize,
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
            Measure::CursorSize => (35, 200),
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
    Notices,
    Clips,
    Lyrics,
    /// What begins to play pauses the rest.
    OneSound,
    Volume,
    Keys,
    /// Something was copied, or a screenshot was taken.
    Copied,
    /// The microphone, when it is switched on or off.
    Mic,
    Battery,
    /// Headphones and drives, when they are connected or removed.
    Devices,
    /// The island takes the colour of the cover while a song plays.
    Dye,
    /// Bars that move with the sound of the music.
    Waves,

    /// What is painted on a look moves.
    Motion,
    /// Below the icons of the apps.
    Names,
    /// How the day looks, once a day.
    Morning,
    Downloads,
    Adhkar,
    Marks,
    Slow,
    Updates,
    /// The clock takes turns with the network and the temperatures.
    TurnNet,
    TurnHeat,
    /// Wide enough for the date, also when nothing takes turns.
    Wide,
    /// A faint colour on the edge in games.
    Edge,
    /// How a game went, after it was closed.
    Report,
    /// The page with the matches.
    Football,
    /// What begins with the name of the island is not typed but done.
    Orders,
    /// The same without any key.
    Wake,
    /// A language model finds out what the rules do not understand.
    Mind,
    /// The page with the quick switches.
    Control,
    ControlButton,
    /// The Dock at the bottom of the screen.
    Dock,
    /// An icon of the Dock jumps while its app opens.
    Genie,
    Sweep,
    GlassCursor,
    GlassDock,
    DockZoom,
    DockBin,
    DockFloat,
    Pulse,
    /// The large clock on the desktop itself.
    DeskClock,
    Scenes,
    /// The mouse cannot pull it to another place.
    ClockLock,
    /// Nothing comes by itself until this is switched off again.
    Silent,
    /// The same for as long as the timer runs.
    QuietFocus,
    /// How long each program sits in front, for the list of screen time.
    ScreenTime,
    /// Pictures, weather, prayer and the song on the desktop.
    Widgets,
    /// Alt+T marks a part of the screen, and the text in it goes to the clipboard.
    CopyText,
    /// Windows key opens Nimbus Launchpad with apps and power controls.
    WinMenu,
    /// Winter snow falls inside the island on the Snow look.
    Snow,
}

/// Settings with several choices.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Pick {
    DockSize,
    CursorMaterial,
    CursorFeel,
    Language,
    Speed,
    Open,
    Shortcut,
    Place,
    Corners,
    /// Over a browser, and over any other program.
    Browsers,
    Others,
    /// Over a film that fills the screen.
    Film,
    /// Where the numbers of a game stand.
    Corner,
    Prayer,
    Voice,
    Pal,
    Speaker,
}

impl Pick {
    pub fn names(self, language: Language) -> &'static [&'static str] {
        match (self, language) {
            // Each in its own words, so everyone finds the way back.
            (Pick::CursorMaterial, Language::English) => &["Glass","Metal","Ink","Clay","Contrast"],
            (Pick::CursorMaterial, Language::Arabic) => &["زجاج","معدن","حبر","صلصال","تباين"],
            (Pick::CursorFeel, Language::English) => &["Crisp","Smooth","Liquid"],
            (Pick::CursorFeel, Language::Arabic) => &["مباشر","ناعم","سائل"],
            (Pick::DockSize, Language::English) => &["Small", "Regular", "Large"],
            (Pick::DockSize, Language::Arabic) => &["صغير", "متوسط", "كبير"],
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
            (Pick::Browsers | Pick::Others, Language::English) => Cover::NAMES,
            (Pick::Browsers | Pick::Others, Language::Arabic) => &["كاملة", "خط", "مخفية"],
            (Pick::Film, Language::English) => Film::NAMES,
            (Pick::Film, Language::Arabic) => &["خط", "صامت", "الجزيرة"],
            (Pick::Corner, Language::English) => Corner::NAMES,
            (Pick::Corner, Language::Arabic) => &["الوسط", "اليسار", "اليمين"],
            (Pick::Prayer, Language::English) => &["10 min early", "On time", "Off"],
            (Pick::Prayer, Language::Arabic) => &["قبلها 10 د", "في وقتها", "بدون"],
            (Pick::Pal, Language::English) => Pal::NAMES,
            (Pick::Pal, Language::Arabic) => &["كل فترة", "ترحيب", "بدون"],
            (Pick::Speaker, Language::English) => Speaker::NAMES,
            (Pick::Speaker, Language::Arabic) => &["رجل", "امرأة", "بدون"],
            (Pick::Voice, Language::English) => &["Alt W", "F9", "Off"],
            (Pick::Voice, Language::Arabic) => &["Alt W", "F9", "بدون"],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Hash)]
pub struct Settings {
    pub language: Language,
    pub gaming: bool,
    /// Over a browser, and over every other program. Single programs can have a
    /// rule of their own.
    pub browsers: Cover,
    pub others: Cover,
    pub film: Film,
    /// The numbers of a game and their place.
    pub stats: Stats,
    pub corner: Corner,
    /// Tell how a game went.
    pub report: bool,
    /// The page with the matches, and the leagues that are shown there.
    pub football: bool,
    pub leagues: Leagues,
    /// What the folded island shows in turn with the clock: the network, and the
    /// temperatures.
    pub turn_net: bool,
    pub turn_heat: bool,
    /// The folded island always has the width that it needs for its turns.
    pub wide: bool,
    pub edge: bool,
    pub notices: bool,
    pub clips: bool,
    pub lyrics: bool,
    pub one_sound: bool,
    /// The folded island shows the volume when it changes.
    pub volume: bool,
    /// The same for Caps Lock, Num Lock and the language of the keyboard, for what
    /// is copied, and for the microphone.
    pub keys: bool,
    pub copied: bool,
    pub mic: bool,
    /// Tell about a low battery and about the charger.
    pub battery: bool,
    pub devices: bool,
    pub dye: bool,
    pub prayer: Prayer,
    pub pal: Pal,
    pub voice: VoiceKey,
    pub orders: bool,
    /// Whoever holds it gives a command, without the name of the island.
    pub order_key: Key,
    /// Listen for the name all the time, without any key.
    pub wake: bool,
    /// Use the language model, if it was downloaded.
    pub mind: bool,
    /// Say the answers aloud, if that was downloaded.
    pub speaker: Speaker,
    /// Switches the microphone off and on, whatever program is in front.
    pub mic_key: Key,
    pub waves: bool,

    pub motion: bool,
    /// The names below the icons on the page with the apps.
    pub names: bool,
    /// The first greeting of a day tells how the day looks. This is the last day of
    /// which that is true.
    pub morning: bool,
    pub day: i64,
    /// Show the control centre, with its quick switches.
    pub control: bool,
    /// The small button that opens it.
    pub control_button: bool,
    /// The Nimbus Dock at the bottom of the screen.
    pub dock: bool,
    /// An icon of the Dock jumps while its app opens.
    pub genie: bool,
    pub sweep: bool,
    pub cursor_material: u8,
    pub cursor_feel: u8,
    pub cursor_size: u8,
    pub dock_size: u8,
    pub glass_cursor: bool,
    pub glass_dock: bool,
    pub dock_zoom: bool,
    pub dock_bin: bool,
    pub dock_float: bool,
    pub pulse: bool,
    /// The large clock on the desktop itself.
    pub desk_clock: bool,
    pub scenes: bool,
    pub before_scene: Option<usize>,
    /// It keeps its place, and where the user has put it: its middle from the middle of
    /// the screen, and its top, in parts of ten thousand. None where it stands best.
    pub clock_lock: bool,
    pub clock_spot: Option<(i16, i16)>,
    /// How clear the glass of the desktop clock is, in percent.
    pub clock_clear: u8,
    /// Keep how long each program sits in front, for the list of screen time.
    pub screen_time: bool,
    /// The cards on the desktop: pictures, weather, prayer and the song.
    pub widgets: bool,
    /// Alt+T copies the text in the part of the screen that is marked.
    pub copy_text: bool,
    /// Windows key opens Nimbus Launchpad with apps and power controls.
    pub win_menu: bool,
    /// Snow falls inside the island on the Snow look.
    pub snow: bool,
    /// Do not disturb: now, and whenever the timer runs.
    pub silent: bool,
    pub quiet_focus: bool,
    /// Its pieces, how clear their glass is in percent, and their colour.
    pub pieces: Pieces,
    pub piece_clear: u8,
    pub piece_tint: u8,
    /// Show what is downloaded, and put it on the shelf.
    pub downloads: bool,
    /// Tell about the adhkar and show them on the page of today.
    pub adhkar: bool,
    /// Offer to translate, shorten or correct a text that was just marked.
    pub marks: bool,
    /// Tell which program slows the computer.
    pub slow: bool,
    /// Ask for new versions.
    pub updates: bool,
    /// The island floats below the edge of the screen instead of touching it.
    pub gap: bool,
    /// How far the user has pulled it from the middle of the top edge, in parts of
    /// ten thousand of the screen.
    pub spot: (i16, i16),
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
    /// The newest version that has said hello.
    pub hello: Version,
    /// The version whose first tour was shown. It comes only once.
    pub tour: Version,
}

impl Settings {
    pub fn picked(&self, pick: Pick) -> usize {
        match pick {
            Pick::CursorMaterial => self.cursor_material as usize,
            Pick::CursorFeel => self.cursor_feel as usize,
            Pick::DockSize => self.dock_size as usize,
            Pick::Language => self.language as usize,
            Pick::Speed => self.speed as usize,
            Pick::Open => self.open as usize,
            Pick::Shortcut => self.shortcut as usize,
            Pick::Place => !self.gap as usize,
            Pick::Corners => self.corners as usize,
            Pick::Browsers => self.browsers as usize,
            Pick::Others => self.others as usize,
            Pick::Film => self.film as usize,
            Pick::Corner => self.corner as usize,
            Pick::Prayer => self.prayer as usize,
            Pick::Voice => self.voice as usize,
            Pick::Pal => self.pal as usize,
            Pick::Speaker => self.speaker as usize,
        }
    }

    pub fn pick(&mut self, pick: Pick, index: usize) {
        let index = index.min(pick.names(self.language).len() - 1);
        match pick {
            Pick::CursorMaterial => self.cursor_material = index.min(4) as u8,
            Pick::CursorFeel => self.cursor_feel = index.min(2) as u8,
            Pick::DockSize => self.dock_size = index.min(2) as u8,
            Pick::Language => self.language = Language::ALL[index],
            Pick::Speed => self.speed = Speed::ALL[index],
            Pick::Open => self.open = Open::ALL[index],
            Pick::Shortcut => self.shortcut = Shortcut::ALL[index],
            // This is also the way back to the top.
            Pick::Place => (self.gap, self.spot) = (index == 0, (0, 0)),
            Pick::Corners => self.corners = Corners::ALL[index],
            Pick::Browsers => self.browsers = Cover::ALL[index],
            Pick::Others => self.others = Cover::ALL[index],
            Pick::Film => self.film = Film::ALL[index],
            Pick::Corner => self.corner = Corner::ALL[index],
            Pick::Prayer => self.prayer = Prayer::ALL[index],
            Pick::Voice => self.voice = VoiceKey::ALL[index],
            Pick::Pal => self.pal = Pal::ALL[index],
            Pick::Speaker => self.speaker = Speaker::ALL[index],
        }
    }

    pub fn measured(&self, which: Measure) -> u16 {
        match which {
            Measure::Width => self.width,
            Measure::Size => self.size,
            Measure::CursorSize => self.cursor_size as u16,
        }
    }

    /// The same settings with another value here.
    pub fn with(self, which: Measure, value: u16) -> Settings {
        match which {
            Measure::Width => Settings { width: value, ..self },
            Measure::Size => Settings { size: value, ..self },
            Measure::CursorSize => Settings { cursor_size: value.clamp(35, 200) as u8, ..self },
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
            Switch::Notices => &mut self.notices,
            Switch::Clips => &mut self.clips,
            Switch::Lyrics => &mut self.lyrics,
            Switch::OneSound => &mut self.one_sound,
            Switch::Volume => &mut self.volume,
            Switch::Keys => &mut self.keys,
            Switch::Copied => &mut self.copied,
            Switch::Mic => &mut self.mic,
            Switch::Battery => &mut self.battery,
            Switch::Devices => &mut self.devices,
            Switch::Dye => &mut self.dye,
            Switch::Waves => &mut self.waves,

            Switch::Motion => &mut self.motion,
            Switch::Names => &mut self.names,
            Switch::Morning => &mut self.morning,
            Switch::Downloads => &mut self.downloads,
            Switch::Adhkar => &mut self.adhkar,
            Switch::Marks => &mut self.marks,
            Switch::Slow => &mut self.slow,
            Switch::Updates => &mut self.updates,
            Switch::TurnNet => &mut self.turn_net,
            Switch::TurnHeat => &mut self.turn_heat,
            Switch::Wide => &mut self.wide,
            Switch::Edge => &mut self.edge,
            Switch::Report => &mut self.report,
            Switch::Football => &mut self.football,
            Switch::Orders => &mut self.orders,
            Switch::Wake => &mut self.wake,
            Switch::Mind => &mut self.mind,
            Switch::Control => &mut self.control,
            Switch::ControlButton => &mut self.control_button,
            Switch::Dock => &mut self.dock,
            Switch::Genie => &mut self.genie,
            Switch::Sweep => &mut self.sweep,
            Switch::GlassCursor => &mut self.glass_cursor,
            Switch::GlassDock => &mut self.glass_dock,
            Switch::DockZoom => &mut self.dock_zoom,
            Switch::DockBin => &mut self.dock_bin,
            Switch::DockFloat => &mut self.dock_float,
            Switch::Pulse => &mut self.pulse,
            Switch::Scenes => &mut self.scenes,
            Switch::DeskClock => &mut self.desk_clock,
            Switch::ClockLock => &mut self.clock_lock,
            Switch::Silent => &mut self.silent,
            Switch::QuietFocus => &mut self.quiet_focus,
            Switch::ScreenTime => &mut self.screen_time,
            Switch::Widgets => &mut self.widgets,
            Switch::CopyText => &mut self.copy_text,
            Switch::WinMenu => &mut self.win_menu,
            Switch::Snow => &mut self.snow,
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
        let spot = |name| {
            let (x, y) = value(name)?.split_once(',')?;
            Some((x.parse::<i16>().ok()?.clamp(-5000, 5000), y.parse::<i16>().ok()?.clamp(0, 10_000)))
        };
        let theme = value("color").and_then(theme_index).unwrap_or(0);
        let language = value("language").map_or_else(Language::of_windows, |v| Language::parse(Some(v)));
        Settings {
            language,
            gaming: on("gaming"),
            // Earlier versions only had a switch for the thin line.
            browsers: match value("browsers") {
                None if on("browser_line") => Cover::Line,
                named => Cover::parse(named),
            },
            others: Cover::parse(value("other_apps")),
            film: Film::parse(value("full_screen")),
            stats: Stats::parse(value("game_numbers")),
            corner: Corner::parse(value("game_place")),
            report: on("game_report"),
            football: on("football"),
            leagues: Leagues::parse(value("leagues")),
            // Until 4.6 there was one switch for both.
            turn_net: on("turn") && on("turn_net"),
            turn_heat: on("turn") && on("turn_heat"),
            wide: on("wide"),
            edge: on("edge"),
            notices: on("notifications"),
            clips: on("clips"),
            lyrics: on("lyrics"),
            one_sound: on("one_sound"),
            volume: on("volume"),
            keys: on("keys"),
            copied: on("copied"),
            mic: on("microphone"),
            battery: on("battery"),
            devices: on("devices"),
            // The colour that someone chose stays, unless they want this.
            dye: value("cover_colour") == Some("1"),
            prayer: Prayer::parse(value("prayer")),
            pal: Pal::parse(value("cloud")),
            speaker: Speaker::parse(value("speaker")),
            voice: VoiceKey::parse(value("voice")),
            orders: on("orders"),
            order_key: value("order_key").map_or(Key::ORDERS, |key| Key::parse(Some(key))),
            // It keeps the microphone open, so nobody gets it without asking.
            wake: value("wake") == Some("1"),
            mind: on("mind"),
            mic_key: Key::parse(value("mic_key")),
            waves: on("waves"),

            // Everything keeps still unless someone wants it to move.
            motion: value("motion") == Some("1"),
            names: on("app_names"),
            control: on("control_center"),
            control_button: on("control_button"),
            // These two change the desktop itself, so nobody gets them without asking.
            dock: value("dock") == Some("1"),
            genie: on("genie"),
            sweep: on("dock_sweep"),
            cursor_material: value("cursor_material").and_then(|v| v.parse().ok()).filter(|&n| n <= 4).unwrap_or(0),
            cursor_size: match value("cursor_size").and_then(|v| v.parse::<u16>().ok()) {
                Some(n @ 0..=4) => [50, 65, 80, 100, 125][n as usize],
                Some(pct) => Measure::CursorSize.parse(Some(&pct.to_string())) as u8,
                None => 65,
            },
            cursor_feel: value("cursor_feel").and_then(|v| v.parse().ok()).filter(|&n| n <= 2).unwrap_or(1),
            dock_size: value("dock_size").and_then(|v| v.parse().ok()).filter(|&n| n <= 2).unwrap_or(1),
            glass_cursor: value("glass_cursor") == Some("1"),
            glass_dock: on("glass_dock"),
            dock_zoom: on("dock_zoom"),
            dock_bin: on("dock_bin"),
            dock_float: value("dock_float").map_or(value("dock") != Some("1"), |v| v == "1"),
            pulse: on("pulse"),
            scenes: value("scenes") == Some("1"),
            before_scene: value("before_scene").and_then(theme_index),
            desk_clock: on("desk_clock"),
            clock_lock: on("clock_lock"),
            clock_spot: spot("clock_place"),
            clock_clear: value("clock_clear").and_then(|v| v.parse().ok()).unwrap_or(50).min(100),
            screen_time: on("screen_time"),
            widgets: value("widgets") == Some("1"),
            copy_text: on("copy_text"),
            win_menu: value("win_menu") == Some("1"),
            snow: on("snow"),
            silent: value("silent") == Some("1"),
            quiet_focus: on("quiet_focus"),
            pieces: Pieces::parse(value("control_pieces")),
            piece_clear: value("control_clear").and_then(|v| v.parse().ok()).unwrap_or(35).min(100),
            piece_tint: value("control_colour").and_then(|v| v.parse().ok()).filter(|v| *v < COLOURS).unwrap_or(OWN_COLOUR),
            morning: on("good_morning"),
            day: value("day").and_then(|day| day.parse().ok()).unwrap_or(0),
            downloads: on("downloads"),
            adhkar: on("adhkar"),
            marks: on("marked_text"),
            slow: on("slow_programs"),
            updates: on("updates"),
            // Earlier versions had no such setting, and plain colours had no gap.
            gap: value("gap").map_or(THEMES[theme].look.is_some(), |_| on("gap")),
            spot: spot("spot").unwrap_or_default(),
            clock24: value("clock24") == Some("1"),
            speed: Speed::parse(value("speed")),
            open: Open::parse(value("open")),
            shortcut: Shortcut::parse(value("shortcut")),
            width: Measure::Width.parse(value("width")),
            size: Measure::Size.parse(value("size")),
            corners: Corners::parse(value("corners")),
            theme,
            told: value("told").and_then(Version::parse).unwrap_or_default(),
            hello: value("hello").and_then(Version::parse).unwrap_or_default(),
            tour: value("tour").and_then(Version::parse).unwrap_or_default(),
        }
    }

    fn text(&self) -> String {
        let s = self;
        let switches = [
            ("gaming", s.gaming),
            ("notifications", s.notices),
            ("clips", s.clips),
            ("lyrics", s.lyrics),
            ("one_sound", s.one_sound),
            ("volume", s.volume),
            ("keys", s.keys),
            ("copied", s.copied),
            ("microphone", s.mic),
            ("battery", s.battery),
            ("devices", s.devices),
            ("cover_colour", s.dye),
            ("waves", s.waves),

            ("motion", s.motion),
            ("app_names", s.names),
            ("control_center", s.control),
            ("control_button", s.control_button),
            ("dock", s.dock),
            ("genie", s.genie),
            ("dock_sweep", s.sweep),
            ("glass_cursor", s.glass_cursor),
            ("glass_dock", s.glass_dock),
            ("dock_zoom", s.dock_zoom),
            ("dock_bin", s.dock_bin),
            ("dock_float", s.dock_float),
            ("pulse", s.pulse),
            ("scenes", s.scenes),
            ("desk_clock", s.desk_clock),
            ("clock_lock", s.clock_lock),
            ("silent", s.silent),
            ("quiet_focus", s.quiet_focus),
            ("screen_time", s.screen_time),
            ("widgets", s.widgets),
            ("copy_text", s.copy_text),
            ("win_menu", s.win_menu),
            ("snow", s.snow),
            ("good_morning", s.morning),
            ("downloads", s.downloads),
            ("adhkar", s.adhkar),
            ("marked_text", s.marks),
            ("slow_programs", s.slow),
            ("updates", s.updates),
            ("turn_net", s.turn_net),
            ("turn_heat", s.turn_heat),
            ("wide", s.wide),
            ("edge", s.edge),
            ("game_report", s.report),
            ("football", s.football),
            ("orders", s.orders),
            ("wake", s.wake),
            ("mind", s.mind),
            ("gap", s.gap),
            ("clock24", s.clock24),
        ];
        let choices = [
            ("language", s.language.name()),
            ("speed", s.speed.name()),
            ("open", s.open.name()),
            ("shortcut", s.shortcut.name()),
            ("before_scene", s.before_scene.map_or_else(String::new, |i| THEMES[i].name.to_string())),
            ("cursor_material", s.cursor_material.to_string()),
            ("cursor_size", s.cursor_size.to_string()),
            ("cursor_feel", s.cursor_feel.to_string()),
            ("dock_size", s.dock_size.to_string()),
            ("width", s.width.to_string()),
            ("size", s.size.to_string()),
            ("corners", s.corners.name()),
            ("browsers", s.browsers.name()),
            ("other_apps", s.others.name()),
            ("full_screen", s.film.name()),
            ("game_numbers", s.stats.text()),
            ("game_place", s.corner.name()),
            ("leagues", s.leagues.text()),
            ("prayer", s.prayer.name()),
            ("cloud", s.pal.name()),
        ("speaker", s.speaker.name()),
            ("voice", s.voice.name()),
            ("color", THEMES[s.theme].name.to_lowercase()),
            ("mic_key", s.mic_key.text()),
            ("order_key", s.order_key.text()),
            ("control_pieces", s.pieces.text()),
            ("control_clear", s.piece_clear.to_string()),
            ("control_colour", s.piece_tint.to_string()),
            ("spot", format!("{},{}", s.spot.0, s.spot.1)),
            ("clock_place", s.clock_spot.map_or("own".into(), |(x, y)| format!("{x},{y}"))),
            ("clock_clear", s.clock_clear.to_string()),
            ("told", s.told.to_string()),
            ("hello", s.hello.to_string()),
            ("tour", s.tour.to_string()),
            ("day", s.day.to_string()),
        ];
        let switches = switches.map(|(key, on)| format!("{key}={}\n", on as u8)).concat();
        switches + &choices.map(|(key, value)| format!("{key}={value}\n")).concat()
    }

    pub fn load() -> Settings {
        Settings::parse(&std::fs::read_to_string(settings_path()).unwrap_or_default())
    }

    pub fn save(&self) {
        let path = settings_path();
        let _ = crate::util::save_file(&path, self.text());
    }

    /// The settings as a file of their own, to keep or to bring back later.
    pub fn backup(&self) -> String {
        format!("{BACKUP_MARK}\n{}", self.text())
    }

    /// The settings in a file that `backup` wrote, or None for any other file.
    pub fn restored(text: &str) -> Option<Settings> {
        let text = text.trim_start_matches('\u{FEFF}');
        if text.lines().next()?.trim() != BACKUP_MARK {
            return None;
        }
        // A header alone must not restore every setting to its default.
        let settings = Settings::parse(text);
        let known = settings.text();
        let recognized = text.lines().filter_map(|line| line.split_once('=')).any(|(key, value)| {
            !value.trim().is_empty() && known.lines().any(|line| line.split_once('=').is_some_and(|(k, _)| k == key.trim()))
        });
        recognized.then_some(settings)
    }
}

/// The settings with another language. Everything else stays as it is written there.
fn with_language(text: &str, language: Language) -> String {
    let others = text.lines().filter(|line| line.split_once('=').is_none_or(|(key, _)| key.trim() != "language"));
    others.map(|line| format!("{line}\n")).collect::<String>() + &format!("language={}\n", language.name())
}

/// The language that was chosen in the installer, also for an island that never ran.
pub fn keep_language(language: Language) {
    let path = settings_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return, // Settings that cannot be read are not written over.
    };
    let _ = crate::util::save_file(&path, with_language(&text, language));
}

// ---------------------------------------------------------------------------
// Rules for single programs
// ---------------------------------------------------------------------------

/// What the island does over one program, by its name in small letters. These
/// come before the settings for browsers and for other programs.
pub type Rules = Vec<(String, Cover)>;

fn rules_path() -> PathBuf {
    settings_path().with_file_name("rules.txt")
}

pub fn load_rules() -> Rules {
    parse_rules(&std::fs::read_to_string(rules_path()).unwrap_or_default())
}

fn parse_rules(text: &str) -> Rules {
    let mut rules = Rules::new();
    for (name, cover) in text.trim_start_matches('\u{FEFF}').lines().filter_map(|line| line.rsplit_once('=')) {
        let (name, cover) = (name.trim().to_lowercase(), cover.trim());
        if !name.is_empty() && Cover::NAMES.iter().any(|n| n.eq_ignore_ascii_case(cover)) {
            set_rule(&mut rules, &name, Some(Cover::parse(Some(cover))));
        }
    }
    rules
}

fn rules_text(rules: &Rules) -> String {
    rules.iter().map(|(name, cover)| format!("{name}={}\n", cover.name())).collect()
}

pub fn save_rules(rules: &Rules) {
    let path = rules_path();
    let _ = crate::util::save_file(&path, rules_text(rules));
}

/// The rule for this program, if it has one.
pub fn rule_of(rules: &Rules, program: &str) -> Option<Cover> {
    let program = program.to_lowercase();
    rules.iter().find(|(name, _)| *name == program).map(|(_, cover)| *cover)
}

pub fn set_rule(rules: &mut Rules, program: &str, cover: Option<Cover>) {
    let program = program.to_lowercase();
    rules.retain(|(name, _)| *name != program);
    rules.extend(cover.map(|cover| (program, cover)));
}

const SETTINGS_DIR: &str = "NimbusIsland";
/// The first line of a file that `Settings::backup` wrote.
const BACKUP_MARK: &str = "# Nimbus Island settings";

pub fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(SETTINGS_DIR).join("settings.txt")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_comes_back_as_it_was_made() {
        let mine = Settings {
            language: Language::Arabic,
            clips: false,
            width: 70,
            size: 120,
            corner: Corner::Left,
            speaker: Speaker::Woman,
            theme: 7,
            spot: (-1250, 9_000),
            clock_spot: Some((300, 0)),
            silent: true,
            told: Version::ours(),
            hello: Version::ours(),
            ..Settings::parse("")
        };
        let text = mine.backup();
        assert!(text.starts_with(BACKUP_MARK));
        assert_eq!(Settings::restored(&text), Some(mine));
        assert_eq!(Settings::restored(&format!("\u{FEFF}{text}")), Some(mine));
        // Anything else is not a settings file of the island.
        assert_eq!(Settings::restored(""), None);
        assert_eq!(Settings::restored(BACKUP_MARK), None);
        assert_eq!(Settings::restored(&format!("{BACKUP_MARK}\nunknown=1\nclips=")), None);
        assert_eq!(Settings::restored(&mine.text()), None);
        assert_eq!(Settings::restored("clips=0\n"), None);
        assert_eq!(Settings::restored(&format!("# something else\n{}", mine.text())), None);
    }

    #[test]
    fn the_installer_changes_only_the_language() {
        for language in [Language::English, Language::Arabic] {
            // Nothing was written yet: everything else as in a new island.
            assert_eq!(Settings::parse(&with_language("", language)), Settings { language, ..Settings::parse("") });
            let mine = Settings { language: Language::English, clips: false, width: 70, told: Version::ours(), ..Settings::parse("") };
            let text = with_language(&(mine.text() + "from_a_newer_version=1\n"), language);
            assert_eq!(Settings::parse(&text), Settings { language, ..mine });
            assert!(text.contains("from_a_newer_version=1\n") && text.matches("language=").count() == 1);
        }
    }
    #[test]
    fn any_key_that_nobody_needs_can_be_chosen() {
        let key = |held, key| Key { held, key };
        for (chosen, name) in [
            (key(0, 0x77), "F8"),
            (key(Key::ALT, b'M'), "Alt+M"),
            (key(Key::CTRL | Key::SHIFT, b'0'), "Ctrl+Shift+0"),
            (key(0, 0x91), "Scroll Lock"),
            (key(0, 0x2D), "Insert"),
            (key(0, 0x2E), "Delete"),
            (key(0, 0x21), "Page Up"),
            (key(0, 0x22), "Page Down"),
            (key(0, b'M'), "M"),
            (key(Key::SHIFT, b'M'), "Shift+M"),
            (key(0, 0x08), "Backspace"),
            (key(0, 0x61), "Num 1"),
        ] {
            assert!(chosen.is_free(), "{name}");
            assert_eq!(chosen.name(), name);
            assert_eq!(Key::parse(Some(&chosen.text())), chosen);
        }
        for (chosen, writes) in [(key(0, b'M'), true), (key(0, 0x2E), true), (key(0, 0x21), true), (key(Key::ALT, b'M'), false), (key(0, 0x77), false), (key(0, 0x2D), false)] {
            assert_eq!(chosen.writes(), writes, "{chosen:?}");
        }
        // Copying, Alt+F4, Alt+Tab, Esc, the mouse and keys that are only held.
        for bad in [key(Key::CTRL, b'C'), key(Key::ALT, 0x73), key(Key::ALT, 0x09), key(0, 0x1B), key(0, 0x01), key(Key::ALT, 0x12), key(0, 0)] {
            assert!(!bad.is_free(), "{bad:?}");
            assert!(Key::parse(Some(&bad.text())).is_none());
        }
        for text in [None, Some(""), Some("alt+m"), Some("9+77"), Some("1+999")] {
            assert!(Key::parse(text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn settings_survive_a_round_trip() {
        let defaults = Settings::parse("");
        assert!(defaults.gaming && defaults.gap && defaults.volume && defaults.keys && defaults.devices && defaults.waves);
        assert!(!defaults.clock24 && !defaults.motion && !defaults.dye && !defaults.dock && !defaults.widgets);
        assert_eq!((defaults.browsers, defaults.others), (Cover::Line, Cover::Full));
        assert_eq!((defaults.speed, defaults.open, defaults.width, defaults.size), (Speed::Fast, Open::Hover, 100, 100));
        assert_eq!(Settings::parse("color=unknown\nspeed=warp"), defaults);
        let old = Settings::parse("gaming=0\nbrowser_line=1\n");
        assert_eq!(old, Settings { gaming: false, ..defaults }, "file of an earlier version");
        assert_eq!(Settings::parse("browser_line=0").browsers, Cover::Full);
        assert_eq!(Settings::parse("browser_line=0\nbrowsers=hidden").browsers, Cover::Hidden);
        assert!(!Settings::parse("color=pink").gap && Settings::parse("color=glass").gap);
        let still = Settings::parse("turn=0");
        assert!(!still.turn_net && !still.turn_heat && still.wide);

        let switches = [
            Switch::Clock24,
            Switch::Gaming,
            Switch::Notices,
            Switch::Clips,
            Switch::Lyrics,
            Switch::OneSound,
            Switch::Volume,
            Switch::Keys,
            Switch::Copied,
            Switch::Mic,
            Switch::Battery,
            Switch::Devices,
            Switch::Dye,
            Switch::Waves,

            Switch::Motion,
            Switch::Names,
            Switch::Control,
            Switch::ControlButton,
            Switch::Dock,
            Switch::Genie,
            Switch::Sweep,
            Switch::GlassCursor,
            Switch::GlassDock,
            Switch::DockZoom,
            Switch::DockBin,
            Switch::DockFloat,
            Switch::Pulse,
            Switch::ScreenTime,
            Switch::Widgets,
            Switch::CopyText,
            Switch::WinMenu,
            Switch::Snow,
            Switch::Scenes,
            Switch::DeskClock,
            Switch::ClockLock,
            Switch::Silent,
            Switch::QuietFocus,
            Switch::Morning,
            Switch::Downloads,
            Switch::Adhkar,
            Switch::Marks,
            Switch::Slow,
            Switch::Updates,
            Switch::TurnNet,
            Switch::TurnHeat,
            Switch::Wide,
            Switch::Edge,
            Switch::Report,
            Switch::Football,
            Switch::Orders,
            Switch::Wake,
            Switch::Mind,
        ];
        let each = (0..switches.len()).flat_map(|i| [1usize << i, !(1usize << i)]);
        for bits in each.chain([0, usize::MAX]).chain((0..4000).map(|n| n * 131)) {
            let mut s = Settings { theme: bits % THEMES.len(), ..defaults };
            for (i, switch) in switches.iter().enumerate() {
                *s.switch(*switch).unwrap() = bits & (1 << i) != 0;
            }
            assert_eq!(Settings::parse(&s.text()), s);
        }
        for pick in [
            Pick::Language, Pick::Speed, Pick::Open, Pick::Shortcut, Pick::Place, Pick::Corners, Pick::Browsers, Pick::Others,
            Pick::CursorMaterial, Pick::CursorFeel, Pick::DockSize, Pick::Prayer, Pick::Voice, Pick::Film, Pick::Corner, Pick::Pal, Pick::Speaker,
        ] {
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
        let mut s = Settings { spot: (-1250, 9_000), ..defaults };
        assert_eq!(Settings::parse(&s.text()), s);
        assert_eq!(Settings::parse("spot=-9000,-3").spot, (-5000, 0));
        assert_eq!(Settings::parse("spot=here").spot, (0, 0));
        assert_eq!(Settings::parse("clock_place=own").clock_spot, None);
        assert_eq!(Settings::parse("clock_place=0,0").clock_spot, Some((0, 0)));
        assert_eq!(Settings::parse("clock_place=9000,-3").clock_spot, Some((5000, 0)));
        let told = Settings { day: 20_814, hello: Version::ours(), ..defaults };
        assert_eq!(Settings::parse(&told.text()), told);
        s.pick(Pick::Place, 0);
        assert_eq!(s.spot, (0, 0), "back to the top");
        for leagues in ["", "552", "7,572"].map(|text| Leagues::parse(Some(text))) {
            let s = Settings { leagues, ..defaults };
            assert_eq!(Settings::parse(&s.text()), s);
        }
        assert!(defaults.switch_is_windows());
    }

    #[test]
    fn the_numbers_of_a_game_can_be_chosen() {
        let usual = Settings::parse("").stats;
        assert!(usual == Stats::USUAL && usual.has(Stat::Fps) && usual.has(Stat::Heat) && !usual.has(Stat::Low));
        for text in ["", "nothing", " , "] {
            assert_eq!(Stats::parse(Some(text)), usual, "{text:?}");
        }
        assert_eq!(Stats::parse(Some("clock, fps,warp,clock")), Stats::of(&[Stat::Clock, Stat::Fps]), "in this order");
        let kept = |stats| Settings::parse(&Settings { stats, ..Settings::parse("") }.text()).stats;
        for stat in Stat::ALL {
            let other = usual.turned(*stat);
            assert!(other.has(*stat) != usual.has(*stat), "{stat:?}");
            let back = other.turned(*stat);
            assert_eq!(back.has(*stat), usual.has(*stat));
            assert_eq!((kept(other), kept(back)), (other, back));
            // Whatever is chosen comes last.
            assert_eq!([other, back].into_iter().find(|s| s.has(*stat)).and_then(|s| s.iter().last()), Some(*stat));
        }
        let names = |stats: Stats| stats.iter().map(Stat::name).collect::<Vec<_>>().join(" ");
        assert_eq!(names(usual.moved(Stat::Ram, 0)), "ram fps cpu gpu heat");
        assert_eq!(names(usual.moved(Stat::Fps, 2)), "cpu gpu fps heat ram");
        assert_eq!(names(usual.moved(Stat::Fps, 99)), "cpu gpu heat ram fps");
        assert_eq!((usual.moved(Stat::Clock, 1), usual.moved(Stat::Cpu, 1)), (usual, usual));
        let one = Stats::of(&[Stat::Fps]);
        assert_eq!(one.turned(Stat::Fps), one, "the last one stays");
        let full = usual.turned(Stat::Clock);
        assert!(full.is_full() && !usual.is_full());
        assert_eq!(full.turned(Stat::Played), full, "there is no room for more");
        assert!(!Stats::parse(Some("fps,low,cpu,gpu,heat,ram,memory,clock,played")).has(Stat::Memory));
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

    #[test]
    fn programs_have_rules() {
        let mut rules = parse_rules("Code=line\n\n=full\nbad\nx=nothing\nA=B Player=hidden\ncode=Hidden\n");
        assert_eq!(rules, [("a=b player".to_string(), Cover::Hidden), ("code".to_string(), Cover::Hidden)]);
        assert_eq!(parse_rules(&rules_text(&rules)), rules);
        assert_eq!((rule_of(&rules, "CODE"), rule_of(&rules, "brave")), (Some(Cover::Hidden), None));
        set_rule(&mut rules, "Code", Some(Cover::Full));
        set_rule(&mut rules, "a=B player", None);
        assert_eq!(rules, [("code".to_string(), Cover::Full)]);
    }

    impl Settings {
        fn switch_is_windows(mut self) -> bool {
            self.switch(Switch::AutoStart).is_none()
        }
    }
}
