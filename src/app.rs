// Application state and behaviour. Everything here runs on the UI thread and
// must stay quick; slow Windows calls live in workers.rs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VIRTUAL_KEY, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LBUTTON,
    VK_LEFT, VK_NUMLOCK, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, PostQuitMessage, SetWindowLongPtrW, GWL_EXSTYLE,
    WS_EX_TRANSPARENT,
};

use crate::clips::{self, ClipInfo, ClipKind};
use crate::connect::Connect;
use crate::day::Today;
use crate::gfx::{ArtImages, GdiTarget, Picture};
use crate::glass::{Backdrop, Want};
use crate::lyrics::{Lyrics, Song};
use crate::player::Player;
use crate::programs::{self, Program};
use crate::text::Fonts;
use crate::search;
use crate::settings::{self, Cover, Language, Measure, Open, Pick, Rules, Settings, Shortcut, Switch, VoiceKey, USUAL};
use crate::sound::{BARS, STILL};
use crate::system::{self, BatteryInfo, BatteryNews, Foreground, FpsStatus, MediaAction, MediaInfo, Notice};
use crate::talk::{Stage, Talk};
use crate::theme::{group_of, Look, Palette, THEMES};
use crate::updates::{self, Version};
use crate::util;
use crate::widgets::{icon, MARGIN};
use crate::workers::{
    ArtUpdate, AudioCmd, ClipCmd, Event, GameCmd, GameStats, MediaCmd, NoticeCmd, PlayerCmd, ProgramCmd, ScreenCmd,
    Workers,
};
use crate::PAD;

/// Every page has this width, so the tabs stay where they are. All of them grow
/// up to the other one when the user makes the island wider.
pub const W_PAGE: f32 = 400.0;
pub const W_PAGE_MAX: f32 = 520.0;
/// The first page has a slider for everything that there is on this computer.
pub const H_HOME: f32 = LEVELS_TOP + 2.0 * LEVEL_H + 16.0;
pub const LEVELS_TOP: f32 = 204.0;
pub const LEVEL_H: f32 = 30.0;
pub const H_LYRICS: f32 = 316.0;
pub const H_FOCUS: f32 = 198.0;
pub const H_CAL: f32 = 294.0;
pub const H_CLIPS: f32 = 332.0;
pub const H_LOOKS: f32 = 280.0 + 4.0 * LOOK_ROW + 12.0;
/// Height of a row below the looks.
pub const LOOK_ROW: f32 = 34.0;
/// The longest part of the settings.
pub const H_SETTINGS: f32 = 442.0;
/// A page that has nothing to show yet.
pub const H_EMPTY: f32 = 184.0;
/// The part of the lyrics page, and of the copies and notifications, that scrolls.
pub const LYRICS_VIEW: f32 = 200.0;
pub const LIST_TOP: f32 = 90.0;
pub const LIST_VIEW: f32 = 230.0;
/// Distance from one copy to the next, and the same for notifications.
pub const CLIP_PITCH: f32 = 46.5;
pub const NOTICE_PITCH: f32 = LIST_VIEW / 4.0;
/// The apps stand in rows of this many.
pub const TILES: usize = 5;
pub const TILE_H: f32 = 76.0;
const TILES_TOP: f32 = 54.0;
/// The same without names. Then there is room for one more row.
pub const TILE_H_BARE: f32 = 58.0;
/// Distance between two apps that can be added.
pub const PICK_PITCH: f32 = LIST_VIEW / 6.0;
pub const H_COMPACT: f32 = 32.0;
/// The folded island while it shows a notification.
pub const H_NOTICE: f32 = 56.0;
/// The thin line shown over browser tabs.
pub const W_LINE: f32 = 96.0;
pub const H_LINE: f32 = 5.0;
/// Space between the edge of the screen and the island or its thin line. It can
/// be switched off.
pub const GAP: f32 = 8.0;
pub const GAP_LINE: f32 = 2.0;

pub const GAME_ENTER_MS: u64 = 400;
pub const GAME_EXIT_MS: u64 = 2000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Panel {
    Home,
    /// Weather, prayer times and tasks.
    Today,
    /// Opens apps.
    Programs,
    Lyrics,
    Focus,
    Calendar,
    /// Copied texts, screenshots and files.
    Clips,
    Notices,
    Looks,
    Settings,
}

impl Panel {
    /// In the order of the tabs.
    pub const ALL: [Panel; 10] = [
        Panel::Home,
        Panel::Today,
        Panel::Programs,
        Panel::Lyrics,
        Panel::Focus,
        Panel::Calendar,
        Panel::Clips,
        Panel::Notices,
        Panel::Looks,
        Panel::Settings,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CompactMode {
    /// A thin line that leaves browser tabs free.
    Line,
    /// Nothing, until the shortcut is pressed or something is to be told.
    Hidden,
    Idle,
    Media,
    Timer,
    Game,
    Notice,
    /// The volume, for a moment after it has changed.
    Volume,
    /// Caps Lock, the microphone, headphones and the like, for a moment after they
    /// have changed.
    Keys,
    /// Someone speaks, and the words are written.
    Voice,
}

impl CompactMode {
    /// The island is out of the way of a window.
    pub fn is_covered(self) -> bool {
        matches!(self, CompactMode::Line | CompactMode::Hidden)
    }
}

/// Something that has changed, shown for a moment.
pub struct Flash {
    pub sign: char,
    pub name: String,
    pub state: String,
    /// It was switched on, or it was connected.
    pub on: bool,
    pub until: Instant,
}

/// A key that stays on after it was pressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum LockKey {
    Caps,
    Num,
}

impl LockKey {
    const ALL: [LockKey; 2] = [LockKey::Caps, LockKey::Num];

    pub fn name(self) -> &'static str {
        ["Caps Lock", "Num Lock"][self as usize]
    }

    /// Only this state is read. What is typed is never looked at.
    fn is_on(self) -> bool {
        let key = [VK_CAPITAL, VK_NUMLOCK][self as usize];
        unsafe { GetKeyState(key.0 as i32) & 1 != 0 }
    }
}

/// Which copies are shown.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Filter {
    All,
    Text,
    Pictures,
    Files,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Text, Filter::Pictures, Filter::Files];

    pub fn name(self, l: Language) -> &'static str {
        match self {
            Filter::All => l.t("All", "الكل"),
            Filter::Text => l.t("Text", "نصوص"),
            Filter::Pictures => l.t("Pictures", "صور"),
            Filter::Files => l.t("Files", "ملفات"),
        }
    }

    pub fn shows(self, kind: ClipKind) -> bool {
        match self {
            Filter::All => true,
            Filter::Text => kind == ClipKind::Text,
            Filter::Pictures => kind.is_image(),
            Filter::Files => kind == ClipKind::Files,
        }
    }
}

/// Everything that can be clicked.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Hit {
    Tab(Panel),
    Prev,
    Play,
    Next,
    Mute,
    VolumeTrack,
    /// The same for the app that plays the music.
    MusicMute,
    MusicTrack,
    /// And for the microphone and the brightness of the screen.
    MicMute,
    MicTrack,
    ScreenDim,
    ScreenTrack,
    SeekTrack,
    /// What the keyboard writes into on the page of today, and what ends it.
    Draft,
    DraftDone,
    /// Choose another city, take one of those that were found, look for it by the
    /// internet address, stop choosing, and have none any more.
    City,
    CityPick(usize),
    CityHere,
    CityBack,
    CityForget,
    /// A task was done, or was not after all.
    Task(u64),
    TaskDelete(u64),
    /// Delete the tasks that are done.
    TasksClear,
    /// Length of the focus timer in minutes.
    Chip(u32),
    FocusStart,
    FocusReset,
    CalPrev,
    CalNext,
    CalToday,
    CalDay(i32, u32, u32),
    /// Copy an entry again.
    Clip(u64),
    ClipDelete(u64),
    /// Keep an entry, or treat it like the others again.
    ClipPin(u64),
    ClipsClear,
    /// Search the copies, and stop searching.
    Search,
    SearchClose,
    /// Open an app, or take it off the page.
    Program(u64),
    ProgramRemove(u64),
    /// Show what is installed, and go back.
    ProgramsAdd,
    ProgramsBack,
    /// Add an installed app, or take it off again.
    ProgramPick(u64),
    /// Look for a program on the disk.
    ProgramsBrowse,
    /// Open the program that sent a notification.
    Notice(u64),
    NoticeDelete(u64),
    NoticesClear,
    /// Show only the notifications that were missed, or all.
    Missed(bool),
    ListBar,
    Filter(Filter),
    /// Index in `GROUPS`.
    Group(usize),
    /// Index in `THEMES`.
    Color(usize),
    /// Part of the settings page.
    Section(usize),
    Switch(Switch),
    Pick(Pick, usize),
    /// What the island does over the program that was used last. 0 is nothing
    /// special, then the kinds of `Cover`.
    Rule(usize),
    /// Get what writing by voice needs, and stop that.
    VoiceGet,
    VoiceStop,
    /// The steps that connect Spotify: show or leave them, open the page where the
    /// app is made, copy the address for it, paste its number, and connect.
    SpotifySteps(bool),
    SpotifyPage,
    SpotifyCopy,
    SpotifyPaste,
    SpotifyLink,
    SpotifyForget,
    /// The slider of a `Measure`, and its number, which goes back to 100%.
    Track(Measure),
    Usual(Measure),
    Admin,
    Folder,
    /// Open the page of the new version.
    Download,
    ResetSettings,
    Quit,
}

impl Hit {
    /// Everything reacts when the button goes down. Only what cannot be taken
    /// back, or opens another window, waits until it is released on the same place.
    fn waits(self) -> bool {
        matches!(
            self,
            Hit::ClipDelete(_)
                | Hit::ClipsClear
                | Hit::Program(_)
                | Hit::ProgramRemove(_)
                | Hit::ProgramsBrowse
                | Hit::NoticeDelete(_)
                | Hit::TaskDelete(_)
                | Hit::CityForget
                | Hit::NoticesClear
                | Hit::Notice(_)
                | Hit::Admin
                | Hit::Folder
                | Hit::Download
                | Hit::VoiceGet
                | Hit::SpotifyPage
                | Hit::SpotifyLink
                | Hit::SpotifyForget
                | Hit::ResetSettings
                | Hit::Quit
        )
    }
}

/// What the mouse is pulling.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drag {
    Volume,
    Music,
    Mic,
    Screen,
    Seek,
    ListBar,
    Track(Measure),
    /// An app goes to another place on its page.
    Program(u64),
}

/// The marker of a switch, of the tabs or of a row of choices on its way to
/// another place.
#[derive(Clone, Copy)]
pub struct Slide {
    /// The first choice stands for the whole row.
    row: Hit,
    from: f32,
    pub t: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        RectF { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// Places where moving parts are drawn on top of the cached scene.
#[derive(Clone, Copy, Default)]
pub struct Overlay {
    /// x, y, opacity
    pub equalizer: Option<(f32, f32, f32)>,
}

/// Lengths of the focus timer that are one click away.
pub const FOCUS_LENGTHS: [u32; 4] = [15, 25, 45, 60];

pub struct AudioState {
    pub ok: bool,
    pub volume: f32,
    pub muted: bool,
}

pub struct TimerState {
    pub minutes: u32,
    pub total_ms: u64,
    pub remaining_ms: u64,
    pub running: bool,
    pub end_at: Option<Instant>,
    pub done: bool,
}

pub struct CalendarState {
    pub view_year: i32,
    pub view_month: u32,
    pub selected_y: i32,
    pub selected_m: u32,
    pub selected_d: u32,
}

pub struct HudState {
    pub name: String,
    pub pid: u32,
    pub hwnd: isize,
    /// The game's name is shown until then, the numbers afterwards.
    pub intro_until: Option<Instant>,
}

pub struct ShownNotice {
    pub notice: Notice,
    pub icon: Option<Rc<Picture>>,
    pub until: Instant,
    /// The page for whoever goes to it.
    pub opens: Panel,
    /// Stands in the place of a missing icon.
    pub sign: char,
}

/// One entry of the list of notifications. The list is never written to the
/// disk, because messages are private.
pub struct KeptNotice {
    pub id: u64,
    pub notice: Notice,
    pub icon: Option<Rc<Picture>>,
    pub sign: char,
    /// Milliseconds since 1970.
    pub at: u64,
    /// It came during a game or a film, or while nobody was at the computer.
    pub missed: bool,
    /// It was missed, and the page was not opened since.
    pub unread: bool,
}

/// What is known about the lyrics of the song that is playing.
pub enum LyricsState {
    /// Nothing that looks like a song is playing.
    NoSong,
    Searching,
    /// The service has no lyrics for this song.
    Missing,
    /// The service does not answer.
    Offline,
    Found(Arc<Lyrics>),
}

/// One row of the lyrics page. A long line takes several.
pub struct LyricRow {
    pub line: usize,
    pub text: String,
    /// Top edge, counted from the first row.
    pub y: f32,
}

/// How long the lyrics page stays where the mouse wheel moved it.
const LYRICS_BROWSE: Duration = Duration::from_millis(4000);
/// How often the volume of the music is looked up while it is shown, and how long
/// a report may still be older than the slider.
const LOOK_AT_MUSIC: Duration = Duration::from_millis(3000);
/// The same for the brightness, which nearly never changes by itself.
const LOOK_AT_SCREEN: Duration = Duration::from_secs(20);
/// What is left of the light after it was dimmed with a click.
const DIMMED: f32 = 0.2;
const MUSIC_HOLD: Duration = Duration::from_millis(500);
/// How long a notification is shown.
const NOTICE_TIME: Duration = Duration::from_millis(6000);
/// Parts of the settings: about the shape of the island, and about the program.
pub const ISLAND: usize = 1;
pub const ALERTS: usize = 2;
pub const FEATURES: usize = 3;
pub const ABOUT: usize = 4;
/// Older notifications leave the list.
const MAX_NOTICES: usize = 60;
/// So far the mouse moves before it takes an app along.
const DRAG_FROM: f32 = 6.0;
/// Longest text that can be searched for.
const SEARCH_LIMIT: usize = 32;
/// How long the island stays open after a copy was chosen with the keyboard.
const CHOSEN_TIME: u64 = 450;
/// How long an entry says "Copied" after a click.
pub const COPIED_TIME: Duration = Duration::from_millis(1600);
/// Time for the second click that deletes everything.
const CLEAR_TIME: Duration = Duration::from_millis(3000);
/// How long the folded island shows the volume or a lock key.
const LEVEL_TIME: Duration = Duration::from_millis(1400);
/// How long a player may take to report the place that was chosen.
const SEEK_TIME: Duration = Duration::from_millis(1500);
/// How often things are checked when nothing is moving.
const CHECK: Duration = Duration::from_millis(250);
/// Time between frames of the bars of a song, and of a look that moves.
const AMBIENT_MEDIA: Duration = Duration::from_millis(33);
/// Seconds until the island is gone from a program that it hides from.
const HIDE_TIME: f32 = 0.16;
/// Connected headphones often are several devices. Only one of them is told.
const SAME_DEVICE: Duration = Duration::from_millis(2500);
/// How soon the release of a key that is held is noticed.
const HELD: Duration = Duration::from_millis(12);
/// The same while nothing on the island can change by itself.
const REST: Duration = Duration::from_millis(1000);
/// How often the window in front is looked up. Windows also reports a change
/// at once, so this only has to find windows that become fullscreen.
const WATCH: Duration = Duration::from_millis(350);
/// How long the name of a game is shown.
const GAME_INTRO: Duration = Duration::from_millis(3000);
/// Keeps the thin line while the front window changes, so the pill does not
/// flash when switching between two browser windows.
const LINE_LEAVE_DELAY: Duration = Duration::from_millis(250);

pub struct App {
    pub hwnd: HWND,
    pub scale: f32,
    pub work: RECT,
    /// What the window shows: a copy of `scene` plus the moving parts.
    pub target: GdiTarget,
    /// The cached picture without moving parts.
    pub scene: GdiTarget,
    pub scene_key: u64,
    pub overlay: Overlay,
    /// Left edge of the island inside the window, in pixels.
    pub origin_px: f32,
    /// Top edge of the island inside the window, in whole pixels.
    pub gap_px: f32,
    pub display_changed: bool,
    pub workers: Workers,
    pub fonts: Fonts,
    pub island_w: f32,
    pub island_h: f32,
    pub island_r: f32,
    /// Distance from the edge of the screen. Only looks float.
    pub island_gap: f32,
    /// Speed of the width, height, corner radius and gap.
    pub shape_speed: [f32; 4],
    /// Width and height that the island is moving to.
    pub aim: (f32, f32),
    pub open_t: f32,
    pub panel_t: f32,
    /// Side from which a page comes in, 1 for the right.
    pub page_side: f32,
    pub slide: Option<Slide>,
    /// Fades the gaming HUD or a notification in, 0 to 1.
    pub hud_t: f32,
    /// How far the island has gone from a program that it hides from.
    pub hide_t: f32,
    /// Seconds that a look which moves has been seen.
    pub phase: f32,
    /// Heights of the bars of a song.
    pub bars: [f32; BARS],
    pub win_x: i32,
    pub win_y: i32,
    pub win_w: i32,
    pub win_h: i32,
    pub started: Instant,

    pub expanded: bool,
    pub hover: bool,
    pub panel: Panel,
    pub enter_at: Option<Instant>,
    pub leave_at: Option<Instant>,
    pub reset_panel_at: Option<Instant>,
    pub hold_until: Option<Instant>,
    last_mouse: (i32, i32),
    pub ignoring_mouse: bool,
    /// The shortcut that Windows was asked for, and whether it was free.
    shortcut: Shortcut,
    pub shortcut_free: bool,
    /// The island has the keyboard, and gives it back to this window.
    pub focused: bool,
    focus_before: Option<HWND>,
    /// The keyboard was used last, so the island stays open without the mouse.
    pub stay: bool,
    pub hits: Vec<(Hit, RectF)>,
    /// The page is being drawn from right to left. See `Canvas::mirror`.
    pub mirrored: bool,
    pub slider_rect: RectF,
    pub music_rect: RectF,
    /// Volume of the app that plays the music, None while it has none.
    pub music: Option<f32>,
    /// What it was before it was switched off with a click.
    music_before: f32,
    /// Until then the slider knows better than the reports.
    music_hold: Instant,
    /// The next look at it, while the first page is open.
    next_music: Instant,
    /// Volume of the microphone and whether it is off, None if there is none.
    pub mic: Option<(f32, bool)>,
    pub mic_rect: RectF,
    /// Brightness of the screen, None if it cannot be changed.
    pub light: Option<f32>,
    light_before: f32,
    pub light_rect: RectF,
    next_light: Instant,
    pub seek_rect: RectF,
    pub hover_hit: Option<Hit>,
    pub pressed: Option<Hit>,
    pub drag: Option<Drag>,
    /// Where the button went down, and where an app is pulled to.
    press_at: (f32, f32),
    pub drag_at: (f32, f32),

    pub media: MediaInfo,
    pub media_received_at: Instant,
    pub art: Option<ArtImages>,
    pub art_version: u32,
    /// Until then the place that was chosen counts, not the reported one.
    seek_hold: Option<Instant>,
    pub audio: AudioState,
    /// The folded island shows the volume until then.
    pub level_until: Option<Instant>,
    pub key_shown: Option<Flash>,
    /// The device that was told last.
    device_told: Option<(bool, Instant)>,
    /// Which lock keys were on when they were last looked at.
    keys_on: [bool; 2],
    pub battery: Option<BatteryInfo>,
    pub local: SYSTEMTIME,
    pub timer: TimerState,
    pub calendar: CalendarState,
    pub hud: Option<HudState>,
    pub hud_fps: Option<u32>,
    pub hud_fps_status: FpsStatus,
    pub fps_pm_path: Option<PathBuf>,
    pub gpu_percent: Option<f32>,
    pub hud_cpu: f32,
    pub hud_ram_percent: u32,
    pub pending_game: Option<(u32, isize, Instant)>,
    pub game_lost_at: Option<Instant>,
    /// The window in front.
    pub front: Option<Foreground>,
    /// An app covers the whole screen.
    pub fullscreen: bool,
    /// How the folded island shows itself over the program in front.
    pub cover: Cover,
    pub cover_left_at: Option<Instant>,
    /// What the island does over single programs.
    pub rules: Rules,
    /// The program that was used last, for a rule of its own.
    pub last_program: Option<String>,

    /// The page of today.
    pub today: Today,
    /// Writing by voice.
    pub talk: Talk,
    /// The account of Spotify.
    pub connect: Connect,

    pub notice: Option<ShownNotice>,
    /// Windows does not let programs read notifications.
    pub notices_blocked: bool,
    /// Newest first.
    pub notices: Vec<KeptNotice>,
    /// Goes up when `notices` changes.
    pub notices_version: u32,
    last_notice: u64,
    pub missed_only: bool,
    /// Something was missed and the island has not told about it yet.
    tell_missed: bool,
    /// A newer version that can be downloaded, and whether the user saw the button.
    pub update: Option<Version>,
    pub update_seen: bool,
    tell_update: bool,
    /// Pinned entries, then the newest.
    pub clips: Vec<ClipInfo>,
    /// Goes up when anything on the clips page changes.
    pub clips_version: u32,
    /// Small pictures. An empty one is on its way or could not be made.
    pub clip_thumbs: HashMap<u64, Option<Picture>>,
    pub clips_filter: Filter,
    /// The search field is open, and what is written in it.
    pub searching: bool,
    pub search: String,
    /// The copies that were found, with the part of a long text to show.
    pub found: HashMap<u64, Option<String>>,
    /// The row that was chosen with the arrow keys.
    pub selected: Option<usize>,
    /// The apps of the user, in their order.
    pub programs: Vec<Program>,
    /// Goes up when anything on the page with the apps changes.
    pub programs_version: u32,
    /// The page shows what can be added. None: not looked up yet.
    pub adding: bool,
    pub installed: Option<Vec<Program>>,
    /// Large and small icons. An empty one is on its way or could not be made.
    pub program_icons: HashMap<(u64, bool), Option<Picture>>,
    /// Apps that could not be opened, because they were uninstalled.
    pub gone: Vec<u64>,
    /// How far the list is scrolled, and where it is going.
    pub list_y: f32,
    pub list_to: f32,
    wheel: i32,
    pub clip_copied: Option<(u64, Instant)>,
    /// A first click on this was made; the second one must come in time.
    pub armed: Option<(Hit, Instant)>,

    /// The song whose lyrics are shown or looked up.
    pub song: Option<Song>,
    pub lyrics: LyricsState,
    /// Goes up when `lyrics` changes.
    pub lyrics_version: u32,
    /// The line that is being sung.
    pub lyric_line: Option<usize>,
    /// Fades a new line in, 0 to 1.
    pub lyric_t: f32,
    /// Room for the lines on the folded pill. One width for the whole song, so
    /// the pill keeps still.
    pub lyric_w: f32,
    pub lyric_rows: Vec<LyricRow>,
    /// Height of all rows.
    pub lyric_h: f32,
    /// The place of the page that is in the middle of the view, and where it is
    /// going.
    pub lyric_y: f32,
    lyric_to: f32,
    /// The mouse wheel moved the page. It follows the song again after this.
    lyric_browse: Option<Instant>,

    pub settings: Settings,
    /// Windows starts the island. Looked up when the page opens.
    pub auto_start: bool,
    /// The visible group of looks and part of the settings.
    pub group: usize,
    pub section: usize,
    pub palette: Palette,
    /// The look in the colour of the cover, and which one it is.
    dyed: Option<Look>,
    dyed_with: Option<(usize, u32)>,
    /// The screen behind the island, while the glass needs it.
    pub backdrop: Option<Backdrop>,
    /// Goes up when `backdrop` changes.
    pub backdrop_version: u32,
    want: Option<Want>,

    pub elevated: bool,
    pub chime: Vec<u8>,
    pub quitting: bool,

    pub next_frame: Instant,
    pub last_frame: Instant,
    pub moving: bool,
    pub fast_frame: Duration,
    pub next_cursor: Instant,
    pub next_clock: Instant,
    pub next_battery: Instant,
    pub next_topmost: Instant,
    pub next_gamewatch: Instant,
}

impl App {
    pub fn new(hwnd: HWND, work: RECT) -> Option<Self> {
        let settings = Settings::load();
        let scale = fitting(crate::window_scale(hwnd) * settings.scale(), work);
        let (target, scene) = create_surfaces(scale)?;
        let mut fonts = Fonts::new();
        let now = Instant::now();
        let local = unsafe { GetLocalTime() };
        let (ty, tm, td) = today_from_systemtime(&local);
        let elevated = system::is_elevated();
        fonts.set_mono(THEMES[settings.theme].look.is_some_and(|l| l.mono));
        let battery = system::sample_battery();
        let fps_pm_path = system::find_asset("bin/PresentMon.exe");
        let today = Today::load();
        let workers = Workers::start(hwnd, scale, settings.notices, settings.updates, today.place.clone());
        workers.screen(ScreenCmd::Look);

        Some(App {
            hwnd,
            scale,
            work,
            target,
            scene,
            scene_key: 0,
            overlay: Overlay::default(),
            origin_px: PAD * scale,
            gap_px: 0.0,
            display_changed: false,
            workers,
            fonts,
            island_w: W_LINE,
            island_h: H_LINE,
            island_r: 2.5,
            island_gap: 0.0,
            shape_speed: [0.0; 4],
            aim: (W_LINE, H_LINE),
            open_t: 0.0,
            panel_t: 1.0,
            page_side: 1.0,
            slide: None,
            hud_t: 1.0,
            hide_t: 0.0,
            phase: 0.0,
            bars: STILL,
            win_x: work.left,
            win_y: work.top,
            win_w: 1,
            win_h: 1,
            started: now,
            expanded: false,
            hover: false,
            panel: Panel::Home,
            enter_at: None,
            leave_at: None,
            reset_panel_at: None,
            hold_until: None,
            last_mouse: (0, 0),
            ignoring_mouse: true,
            shortcut: Shortcut::Off,
            shortcut_free: true,
            focused: false,
            focus_before: None,
            stay: false,
            hits: Vec::new(),
            mirrored: false,
            slider_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
            music_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
            music: None,
            music_before: 0.5,
            music_hold: now,
            next_music: now,
            mic: None,
            mic_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
            light: None,
            light_before: 1.0,
            light_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
            next_light: now + LOOK_AT_SCREEN,
            seek_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
            hover_hit: None,
            pressed: None,
            drag: None,
            press_at: (0.0, 0.0),
            drag_at: (0.0, 0.0),
            media: MediaInfo::empty(),
            media_received_at: now,
            art: None,
            art_version: 0,
            seek_hold: None,
            audio: AudioState {
                ok: false,
                volume: 0.5,
                muted: false,
            },
            level_until: None,
            key_shown: None,
            device_told: None,
            keys_on: LockKey::ALL.map(LockKey::is_on),
            battery,
            local,
            timer: TimerState {
                minutes: 25,
                total_ms: 25 * 60 * 1000,
                remaining_ms: 25 * 60 * 1000,
                running: false,
                end_at: None,
                done: false,
            },
            calendar: CalendarState {
                view_year: ty,
                view_month: tm,
                selected_y: ty,
                selected_m: tm,
                selected_d: td,
            },
            hud: None,
            hud_fps: None,
            hud_fps_status: FpsStatus::Idle,
            fps_pm_path,
            gpu_percent: None,
            hud_cpu: 0.0,
            hud_ram_percent: 0,
            pending_game: None,
            game_lost_at: None,
            front: None,
            fullscreen: false,
            cover: Cover::Full,
            cover_left_at: None,
            rules: settings::load_rules(),
            last_program: None,
            today,
            talk: Talk::new(),
            connect: Connect::new(),
            notice: None,
            notices_blocked: false,
            notices: Vec::new(),
            notices_version: 0,
            last_notice: 0,
            missed_only: false,
            tell_missed: false,
            update: None,
            update_seen: false,
            tell_update: false,
            clips: Vec::new(),
            clips_version: 0,
            clip_thumbs: HashMap::new(),
            clips_filter: Filter::All,
            searching: false,
            search: String::new(),
            found: HashMap::new(),
            selected: None,
            programs: programs::load(),
            programs_version: 0,
            adding: false,
            installed: None,
            program_icons: HashMap::new(),
            gone: Vec::new(),
            list_y: 0.0,
            list_to: 0.0,
            wheel: 0,
            clip_copied: None,
            armed: None,
            song: None,
            lyrics: LyricsState::NoSong,
            lyrics_version: 0,
            lyric_line: None,
            lyric_t: 1.0,
            lyric_w: 0.0,
            lyric_rows: Vec::new(),
            lyric_h: 0.0,
            lyric_y: 0.0,
            lyric_to: 0.0,
            lyric_browse: None,
            settings,
            auto_start: false,
            group: group_of(settings.theme),
            section: 0,
            palette: Palette::new(settings.theme),
            dyed: None,
            dyed_with: None,
            backdrop: None,
            backdrop_version: 0,
            want: None,
            elevated,
            chime: Vec::new(),
            quitting: false,
            next_frame: now,
            last_frame: now,
            moving: false,
            fast_frame: fast_frame_interval(),
            next_cursor: now,
            next_clock: now,
            next_battery: now,
            next_topmost: now,
            next_gamewatch: now,
        })
    }

    // ------------------------------------------------------------------
    // Derived state
    // ------------------------------------------------------------------

    pub fn compact_mode(&self) -> CompactMode {
        if self.hud.is_some() {
            return CompactMode::Game;
        }
        if self.talk.stage.is_some() {
            return CompactMode::Voice;
        }
        if self.notice.is_some() {
            return CompactMode::Notice;
        }
        // Typing a password in a browser is when Caps Lock matters most.
        if self.key_shown.is_some() {
            return CompactMode::Keys;
        }
        match self.cover {
            Cover::Line => return CompactMode::Line,
            Cover::Hidden => return CompactMode::Hidden,
            Cover::Full => {}
        }
        if self.level_until.is_some() {
            return CompactMode::Volume;
        }
        self.resting_mode()
    }

    /// What the folded island shows most of the time.
    pub fn resting_mode(&self) -> CompactMode {
        if self.timer.running || self.timer.remaining_ms < self.timer.total_ms {
            return CompactMode::Timer;
        }
        if self.media.has_session && self.media.playing {
            return CompactMode::Media;
        }
        CompactMode::Idle
    }

    /// This text in the chosen language.
    pub fn t(&self, english: &'static str, arabic: &'static str) -> &'static str {
        self.settings.language.t(english, arabic)
    }

    pub fn page_w(&self) -> f32 {
        self.settings.page_w()
    }

    /// Width of a page and of what is between its margins.
    pub fn widths(&self) -> (f32, f32) {
        (self.page_w(), self.page_w() - 2.0 * MARGIN)
    }

    pub fn look(&self) -> Option<&Look> {
        self.dyed.as_ref().or(THEMES[self.settings.theme].look)
    }

    /// Take the colour of the cover while a song plays, or the usual one again.
    fn dress(&mut self) {
        let tone = self.art.as_ref().and_then(|art| art.tone).filter(|_| self.settings.dye && self.media.playing);
        let with = tone.map(|tone| (self.settings.theme, tone));
        if with == self.dyed_with && with.is_some() {
            return;
        }
        self.dyed_with = with;
        match with {
            Some((theme, tone)) => {
                let (look, bg) = crate::theme::dyed(theme, tone);
                self.palette = Palette::of(bg, &look);
                self.dyed = Some(look);
            }
            None => {
                self.palette = Palette::new(self.settings.theme);
                self.dyed = None;
            }
        }
        self.next_frame = Instant::now();
    }

    /// The look has parts that move, and they are seen now.
    fn is_lively(&self) -> bool {
        let moves = self.settings.motion && self.look().is_some_and(|l| l.decor.moves());
        let seen = self.expanded || !self.compact_mode().is_covered();
        moves && seen && self.hud.is_none() && !self.fullscreen
    }

    pub fn media_position(&self) -> (f64, f64) {
        let m = &self.media;
        if !m.has_session {
            return (0.0, 0.0);
        }
        let dur = m.duration.max(0.0);
        let mut pos = m.position;
        if m.playing {
            pos += self.media_received_at.elapsed().as_secs_f64();
        }
        if dur > 0.0 {
            pos = pos.min(dur);
        }
        (pos.max(0.0), dur)
    }

    pub fn timer_remaining_ms(&self, now: Instant) -> u64 {
        if self.timer.running {
            match self.timer.end_at {
                Some(end) => end.saturating_duration_since(now).as_millis() as u64,
                None => 0,
            }
        } else {
            self.timer.remaining_ms
        }
    }

    pub fn timer_fraction(&self, now: Instant) -> f32 {
        if self.timer.done {
            return 1.0;
        }
        if self.timer.total_ms == 0 {
            return 0.0;
        }
        (self.timer_remaining_ms(now) as f32 / self.timer.total_ms as f32).clamp(0.0, 1.0)
    }

    pub fn timer_paused(&self, now: Instant) -> bool {
        !self.timer.running && !self.timer.done && self.timer_remaining_ms(now) < self.timer.total_ms
    }

    pub fn local_today(&self) -> (i32, u32, u32) {
        today_from_systemtime(&self.local)
    }

    /// The time, and AM or PM on a 12-hour clock.
    pub fn clock_strings(&self) -> (String, String) {
        self.clock_at(self.local.wHour as i32 * 60 + self.local.wMinute as i32)
    }

    /// The same for another minute of the day.
    pub fn clock_at(&self, minute: i32) -> (String, String) {
        let (h, m) = (minute.div_euclid(60).rem_euclid(24), minute.rem_euclid(60));
        if self.settings.clock24 {
            return (format!("{h}:{m:02}"), String::new());
        }
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        let period = if h < 12 { self.t("AM", "ص") } else { self.t("PM", "م") };
        (format!("{}:{:02}", h12, m), period.to_string())
    }

    /// The copies that pass the filter and the search.
    pub fn shown_clips(&self) -> impl Iterator<Item = &ClipInfo> {
        let all = !self.is_searched();
        self.clips.iter().filter(move |c| self.clips_filter.shows(c.kind) && (all || self.found.contains_key(&c.id)))
    }

    /// Something is written in the search field.
    pub fn is_searched(&self) -> bool {
        !self.search.trim().is_empty()
    }

    pub fn shown_notices(&self) -> impl Iterator<Item = &KeptNotice> {
        self.notices.iter().filter(|n| n.missed || !self.missed_only)
    }

    /// How many notifications were missed and not looked at.
    pub fn unread(&self) -> usize {
        self.notices.iter().filter(|n| n.unread).count()
    }

    /// The installed apps that pass the search.
    pub fn shown_programs(&self) -> impl Iterator<Item = &Program> {
        let all = !self.is_searched();
        self.installed.iter().flatten().filter(move |p| all || search::find(&p.name, &self.search).is_some())
    }

    pub fn is_added(&self, id: u64) -> bool {
        self.programs.iter().any(|p| p.id == id)
    }

    /// Get an icon, unless it is here or on its way.
    pub fn ask_for_icon(&mut self, program: &Program, large: bool) {
        let key = (program.id, large);
        if !self.program_icons.contains_key(&key) {
            self.program_icons.insert(key, None);
            self.workers.programs(ProgramCmd::Icon(program.clone(), large));
        }
    }

    /// The open page shows the apps of the user.
    pub fn tiles(&self) -> bool {
        self.panel == Panel::Programs && !self.adding
    }

    /// Entries of the list on the open page, or tiles with the one that adds.
    fn entries(&self) -> usize {
        match self.panel {
            Panel::Notices => self.shown_notices().count(),
            Panel::Programs if self.adding => self.shown_programs().count(),
            Panel::Programs => self.programs.len() + 1,
            Panel::Today => self.today.tasks.len(),
            _ => self.shown_clips().count(),
        }
    }

    /// Height of one app on the page.
    pub fn tile_h(&self) -> f32 {
        if self.settings.names { TILE_H } else { TILE_H_BARE }
    }

    /// Room for the apps. More of them scroll.
    fn tiles_view(&self) -> f32 {
        self.tile_h() * if self.settings.names { 3.0 } else { 4.0 }
    }

    /// Distance between two rows of the list on the open page.
    pub fn list_pitch(&self) -> f32 {
        match self.panel {
            Panel::Notices => NOTICE_PITCH,
            Panel::Programs if self.adding => PICK_PITCH,
            Panel::Programs => self.tile_h(),
            Panel::Today => crate::day::TASK_PITCH,
            _ => CLIP_PITCH,
        }
    }

    /// Top edge and height of the part of the page that scrolls.
    pub fn list_area(&self) -> (f32, f32) {
        match self.panel {
            Panel::Today => crate::day::list_area(self),
            _ if self.tiles() => (TILES_TOP, self.tiles_view()),
            _ => (LIST_TOP, LIST_VIEW),
        }
    }

    /// Height of the whole list.
    pub fn list_height(&self) -> f32 {
        self.entries().div_ceil(if self.tiles() { TILES } else { 1 }) as f32 * self.list_pitch()
    }

    pub fn page_height(&self) -> f32 {
        match self.panel {
            Panel::Home => H_HOME + (self.mic.is_some() as u32 + self.light.is_some() as u32) as f32 * LEVEL_H,
            Panel::Today => crate::day::height(self),
            Panel::Programs if self.adding => H_CLIPS,
            Panel::Programs if self.programs.is_empty() => H_EMPTY + 28.0,
            Panel::Programs => TILES_TOP + self.list_height().min(self.tiles_view()) + 10.0,
            Panel::Lyrics if self.lyric_rows.is_empty() => H_EMPTY,
            Panel::Lyrics => H_LYRICS,
            Panel::Focus => H_FOCUS,
            Panel::Calendar => H_CAL,
            Panel::Clips if self.clips.is_empty() => H_EMPTY,
            Panel::Clips => H_CLIPS,
            Panel::Notices if self.notices.is_empty() => H_EMPTY,
            Panel::Notices => H_CLIPS,
            Panel::Looks => H_LOOKS,
            Panel::Settings => crate::pages::settings_height(self),
        }
    }

    pub fn switched_on(&self, switch: Switch) -> bool {
        let mut settings = self.settings;
        settings.switch(switch).map_or(self.auto_start, |on| *on)
    }

    /// Let the marker of a row move from its old place to the new one.
    fn slide_from(&mut self, row: Hit, from: usize) {
        self.slide = Some(Slide { row, from: self.slid(row, from), t: 0.0 });
    }

    /// Where the marker of a row is now, on its way to `to`.
    pub fn slid(&self, row: Hit, to: usize) -> f32 {
        match self.slide {
            Some(s) if s.row == row => util::lerp(s.from, to as f32, util::ease_out(s.t)),
            _ => to as f32,
        }
    }

    // ------------------------------------------------------------------
    // Panel / hover / expand state machine
    // ------------------------------------------------------------------

    fn set_panel(&mut self, name: Panel) {
        if name != self.panel {
            self.panel_t = 0.0;
            self.page_side = if name as usize > self.panel as usize { 1.0 } else { -1.0 };
            self.slide_from(Hit::Tab(Panel::Home), self.panel as usize);
        }
        if self.panel == Panel::Notices {
            self.mark_read();
        }
        self.panel = name;
        self.armed = None;
        self.adding = false;
        self.close_search();
        self.today.open();
        self.connect.close();
        if name == Panel::Notices {
            self.missed_only = self.notices.first().is_some_and(|n| n.unread);
            self.tell_missed = false;
        }
        if name == Panel::Calendar {
            let (y, m, d) = self.local_today();
            self.calendar.view_year = y;
            self.calendar.view_month = m;
            self.calendar.selected_y = y;
            self.calendar.selected_m = m;
            self.calendar.selected_d = d;
        }
        if name == Panel::Clips {
            self.clips_filter = Filter::All;
        }
        if name == Panel::Looks {
            self.group = group_of(self.settings.theme);
        }
        if name == Panel::Settings {
            self.auto_start = system::auto_launch_enabled();
            if self.update.is_some() && !self.update_seen {
                self.section = ABOUT;
            }
            self.see_update();
        }
        if name == Panel::Lyrics {
            // Open at the line that is being sung.
            self.lyric_browse = None;
            self.lyric_line = self.lyric_at_position();
            self.lyric_to = self.lyric_place();
            self.lyric_y = self.lyric_to;
        }
        self.hits.clear();
        self.hover_hit = None;
        self.next_frame = Instant::now();
        self.next_music = self.next_frame;
    }

    fn expand_to(&mut self, name: Panel) {
        if self.hud.is_some() {
            return; // Nothing may cover a running game.
        }
        if !self.expanded {
            self.expanded = true;
            self.set_panel(name);
            // The first page appears together with the island.
            (self.panel_t, self.slide) = (1.0, None);
            self.workers.look_now();
            let now = Instant::now();
            if now >= self.next_light {
                self.next_light = now + LOOK_AT_SCREEN;
                self.workers.screen(ScreenCmd::Look);
            }
            // They are ready before someone gets to their page.
            for program in self.programs.clone() {
                self.ask_for_icon(&program, true);
            }
        } else if self.panel != name {
            self.set_panel(name);
        }
        self.next_frame = Instant::now();
    }

    pub fn collapse(&mut self) {
        if !self.expanded {
            return;
        }
        self.release_keyboard();
        if self.panel == Panel::Notices {
            self.mark_read();
        }
        self.expanded = false;
        self.leave_at = None;
        self.hold_until = None;
        self.reset_panel_at = Some(Instant::now() + Duration::from_millis(300));
        self.next_frame = Instant::now();
    }

    fn schedule_collapse(&mut self, now: Instant) {
        if !self.expanded || self.stay {
            return;
        }
        let leave = now + self.settings.speed.pace().leave;
        self.leave_at = Some(self.hold_until.map_or(leave, |hold| hold.max(leave)));
    }

    fn hold_open(&mut self, ms: u64) {
        let now = Instant::now();
        self.hold_until = Some(now + Duration::from_millis(ms));
        if !self.hover && self.expanded {
            self.schedule_collapse(now);
        }
    }

    fn set_hover(&mut self, inside: bool) {
        if inside == self.hover {
            return;
        }
        self.hover = inside;
        let now = Instant::now();
        if inside {
            self.leave_at = None;
            // The mouse decides from here on, not the time given by `summon`.
            self.hold_until = None;
            if !self.expanded && self.settings.open == Open::Hover {
                let pace = self.settings.speed.pace();
                self.enter_at = Some(now + if self.cover != Cover::Full { pace.open_line } else { pace.open });
            }
        } else {
            self.enter_at = None;
            self.hover_hit = None;
            if self.expanded {
                self.schedule_collapse(now);
            }
        }
        self.next_frame = now;
    }

    pub fn summon(&mut self) {
        self.expand_to(Panel::Home);
        self.hold_open(3500);
        self.next_frame = Instant::now();
    }

    /// The page that opens first. Whoever goes to a notification wants to read it.
    fn first_page(&mut self) -> Panel {
        self.notice.take().map_or(Panel::Home, |n| n.opens)
    }

    /// Open a page and wait for the mouse.
    pub fn open_page(&mut self, panel: Panel) {
        self.expand_to(panel);
        self.hold_open(6000);
    }

    fn set_ignore_mouse(&mut self, ignore: bool) {
        if ignore == self.ignoring_mouse {
            return;
        }
        self.ignoring_mouse = ignore;
        unsafe {
            let mut style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let bit = WS_EX_TRANSPARENT.0 as isize;
            if ignore {
                style |= bit;
            } else {
                style &= !bit;
            }
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, style);
        }
    }

    // ------------------------------------------------------------------
    // Keyboard
    // ------------------------------------------------------------------

    /// Ask Windows for the shortcut. A game in front keeps all of its keys.
    fn update_shortcut(&mut self, game: bool) {
        let wanted = if game { Shortcut::Off } else { self.settings.shortcut };
        if wanted != self.shortcut {
            self.shortcut = wanted;
            self.shortcut_free = system::listen_for(self.hwnd, wanted);
            self.next_frame = Instant::now();
        }
        self.update_voice_key(game);
    }

    /// The program that had the shortcut may be gone.
    fn retry_shortcut(&mut self) {
        if !self.shortcut_free && system::listen_for(self.hwnd, self.shortcut) {
            self.shortcut_free = true;
            self.next_frame = Instant::now();
        }
    }

    /// The shortcut opens the island and closes it again.
    pub fn on_shortcut(&mut self) {
        if self.game_lost_at.is_some() {
            self.exit_game(); // Another window is already in front.
        }
        if self.hud.is_some() {
            return;
        }
        if self.expanded && self.focused {
            return self.collapse();
        }
        if !self.expanded {
            let page = self.first_page();
            self.expand_to(page);
        }
        self.take_keyboard();
        if self.focused {
            self.keep_open();
        } else {
            self.hold_open(6000); // Windows did not allow it. The mouse works.
        }
    }

    /// The keyboard is in use, so the island does not wait for the mouse.
    fn keep_open(&mut self) {
        self.stay = true;
        (self.enter_at, self.leave_at, self.hold_until) = (None, None, None);
        self.next_frame = Instant::now();
    }

    /// Only while the island has the keyboard does Windows send it any keys.
    pub fn take_keyboard(&mut self) {
        if self.focused {
            return;
        }
        let front = unsafe { GetForegroundWindow() };
        self.focused = system::take_focus(self.hwnd);
        self.focus_before = Some(front).filter(|f| self.focused && !f.0.is_null() && *f != self.hwnd);
    }

    fn release_keyboard(&mut self) {
        self.stay = false;
        if std::mem::take(&mut self.focused) {
            if let Some(before) = self.focus_before.take() {
                system::give_focus(self.hwnd, before);
            }
        }
    }

    /// Fold when another window was clicked or came to the front.
    fn watch_focus(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        if !self.focused || front.0.is_null() || front == self.hwnd {
            return;
        }
        (self.focused, self.stay, self.focus_before) = (false, false, None);
        if !self.hover {
            self.collapse();
        }
        self.next_frame = Instant::now();
    }

    /// The next or the previous page. After the last one comes the first.
    fn turn_page(&mut self, by: i32) {
        let count = Panel::ALL.len() as i32;
        self.set_panel(Panel::ALL[(self.panel as i32 + by).rem_euclid(count) as usize]);
    }

    pub fn on_key(&mut self, key: VIRTUAL_KEY) {
        if !self.expanded || !self.focused {
            return;
        }
        let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
        let list = matches!(self.panel, Panel::Clips | Panel::Programs);
        let row = if self.tiles() { TILES as i32 } else { 1 };
        self.keep_open();
        if self.drafts() && self.on_draft_key(key, held(VK_CONTROL)) {
            return;
        }
        match key {
            VK_V if held(VK_CONTROL) && self.searching => {
                if let Some(text) = clips::copied_line(self.hwnd) {
                    let text = format!("{}{text}", self.search).chars().take(SEARCH_LIMIT).collect();
                    self.set_search(text);
                }
            }
            VK_ESCAPE if self.adding && self.search.is_empty() => self.stop_adding(),
            VK_ESCAPE if self.adding => self.set_search(String::new()),
            VK_ESCAPE if self.searching => self.close_search(),
            VK_ESCAPE => self.collapse(),
            VK_BACK if self.searching => {
                let text = util::shortened(&self.search, held(VK_CONTROL));
                self.set_search(text);
            }
            VK_TAB => self.turn_page(if held(VK_SHIFT) { -1 } else { 1 }),
            VK_LEFT | VK_RIGHT if self.search.is_empty() => {
                let forward = (key == VK_RIGHT) != self.settings.language.rtl();
                let by = if forward { 1 } else { -1 };
                if self.tiles() && self.selected.is_some() {
                    self.select(by);
                } else {
                    self.turn_page(by);
                }
            }
            VK_UP if list => self.select(-row),
            VK_DOWN if list => self.select(row),
            VK_UP => self.on_wheel(120),
            VK_DOWN => self.on_wheel(-120),
            VK_RETURN if list => self.choose_selected(),
            VK_RETURN | VK_SPACE if self.panel == Panel::Focus => self.activate(Hit::FocusStart),
            VK_SPACE if matches!(self.panel, Panel::Home | Panel::Lyrics) => self.activate(Hit::Play),
            _ => {}
        }
    }

    /// A letter was typed. This searches the installed apps on the page of the
    /// apps, and the copies everywhere else.
    pub fn on_char(&mut self, c: char) {
        if self.drafts() {
            if self.expanded && self.focused && !c.is_control() {
                self.keep_open();
                self.write_draft(&c.to_string());
            }
            return;
        }
        let apps = self.panel == Panel::Programs;
        if !self.expanded || !self.focused || c.is_control() || (!apps && self.clips.is_empty()) {
            return;
        }
        if c == ' ' && self.search.is_empty() {
            return; // The space bar has its own meaning.
        }
        self.keep_open();
        if apps && !self.adding {
            self.start_adding();
        } else if !apps && self.panel != Panel::Clips {
            self.set_panel(Panel::Clips);
        }
        self.open_search();
        if self.search.chars().count() < SEARCH_LIMIT {
            let text = format!("{}{c}", self.search);
            self.set_search(text);
        }
    }

    fn open_search(&mut self) {
        if !self.searching {
            self.searching = true;
            self.clips_filter = Filter::All;
            (self.list_y, self.list_to) = (0.0, 0.0);
            (self.armed, self.selected) = (None, None);
        }
        self.take_keyboard();
        self.next_frame = Instant::now();
    }

    fn close_search(&mut self) {
        self.searching = false;
        self.set_search(String::new());
        self.selected = None;
    }

    /// Show what fits this text, from the top.
    fn set_search(&mut self, text: String) {
        self.search = text;
        self.look_for_copies();
        self.programs_version += 1;
        let any = if self.adding { self.shown_programs().next().is_some() } else { !self.found.is_empty() };
        self.selected = (self.is_searched() && any).then_some(0);
        (self.list_y, self.list_to) = (0.0, 0.0);
        self.hover_hit = None;
        self.next_frame = Instant::now();
    }

    fn look_for_copies(&mut self) {
        self.found.clear();
        self.clips_version += 1;
        if !self.is_searched() || self.adding {
            return;
        }
        for clip in &self.clips {
            if let Some(at) = search::find(&clip.text, &self.search) {
                let part = search::around(&clip.text, at, clips::LABEL_CHARS).filter(|_| !clip.kind.is_image());
                self.found.insert(clip.id, part);
            }
        }
    }

    /// Go to another entry of the list.
    fn select(&mut self, by: i32) {
        let last = self.entries() as i32 - 1;
        let next = self.selected.map_or(0, |n| n as i32 + by);
        if last < 0 || (self.selected.is_none() && by < 0) {
            return;
        }
        if next < 0 && self.tiles() {
            self.selected = None; // The arrows change pages again.
            return;
        }
        let next = next.clamp(0, last) as usize;
        self.selected = Some(next);
        let (pitch, view) = (self.list_pitch(), self.list_area().1);
        let top = (next / if self.tiles() { TILES } else { 1 }) as f32 * pitch;
        let to = self.list_to.min(top).max(top + pitch - view);
        self.scroll_list(to - self.list_to);
    }

    /// The Enter key.
    fn choose_selected(&mut self) {
        if self.panel == Panel::Clips {
            self.copy_selected();
        } else if self.adding {
            if let Some(id) = self.selected.and_then(|n| self.shown_programs().nth(n)).map(|p| p.id) {
                self.activate(Hit::ProgramPick(id));
            }
        } else if self.programs.is_empty() || self.selected == Some(self.programs.len()) {
            self.start_adding();
        } else if let Some(id) = self.selected.and_then(|n| self.programs.get(n)).map(|p| p.id) {
            self.activate(Hit::Program(id));
        }
    }

    /// Show everything that is installed. What is typed searches it.
    fn start_adding(&mut self) {
        self.workers.programs(ProgramCmd::List);
        self.adding = true;
        self.open_search();
        self.turn_list(1.0);
    }

    /// Back to the apps of the user.
    fn stop_adding(&mut self) {
        self.adding = false;
        self.close_search();
        self.turn_list(-1.0);
    }

    /// Another list comes in on the same page.
    fn turn_list(&mut self, side: f32) {
        (self.panel_t, self.page_side) = (0.0, side);
        (self.list_y, self.list_to) = (0.0, 0.0);
        self.hover_hit = None;
        self.change_programs(false);
    }

    fn change_programs(&mut self, save: bool) {
        self.programs_version += 1;
        if save {
            programs::save(&self.programs);
        }
        if self.panel == Panel::Programs {
            self.scroll_list(0.0);
        }
        self.next_frame = Instant::now();
    }

    /// Put an app at the end of the page, or do nothing if it is there already.
    fn add_program(&mut self, program: Program) {
        self.gone.retain(|id| *id != program.id);
        if !self.is_added(program.id) {
            self.programs.push(program);
        }
    }

    fn copy_selected(&mut self) {
        let Some(id) = self.selected.and_then(|n| self.shown_clips().nth(n)).map(|c| c.id) else { return };
        self.activate(Hit::Clip(id));
        // The other program gets the keyboard back at once, ready to paste.
        self.release_keyboard();
        self.hold_open(CHOSEN_TIME);
    }

    /// Follow the mouse. Returns how soon to look again: often near the island,
    /// rarely when the mouse is somewhere else.
    fn poll_cursor(&mut self) -> Duration {
        self.watch_keys();
        self.watch_voice_key(Instant::now());
        self.watch_focus();
        if self.hud.is_some() {
            // The gaming HUD does not react to the mouse. Every click goes
            // through it to the game.
            self.set_hover(false);
            self.enter_at = None;
            self.set_ignore_mouse(true);
            return REST;
        }
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            return CHECK;
        }
        let s = self.scale;
        let left = self.win_x as f32 + self.origin_px - 2.0;
        let top = self.win_y as f32 - 2.0;
        let right = left + self.island_w * s + 4.0;
        // Only the usual height reacts while a notification is shown, so it
        // does not open the island under a mouse that was already there.
        let height = if self.expanded { self.island_h } else { self.island_h.min(H_COMPACT) };
        // The space above a floating island belongs to it.
        let bottom = top + self.gap_px + height * s + 4.0;
        let px = pt.x as f32;
        let py = pt.y as f32;
        // The thin line only reacts at the very edge of the screen.
        let mode = self.compact_mode();
        let line = !self.expanded && self.cover != Cover::Full;
        let reach = if line { self.win_y as f32 + 3.0 * s } else { bottom };
        // Pulling a slider keeps the island open wherever the mouse goes.
        let inside = self.drag.is_some()
            || (px >= left && px <= right && py >= top && py <= reach && (self.expanded || mode != CompactMode::Hidden));
        self.set_hover(inside);
        if line && self.enter_at.is_some() && unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0 {
            // A click there is meant for the tab under the line.
            self.enter_at = None;
        }
        // Clicks go through the folded island, unless a click is to open it.
        let catches = self.expanded || self.settings.open == Open::Click;
        self.set_ignore_mouse(!(inside && catches));

        let near = 160.0 * s;
        let near = px >= left - near && px <= right + near && py <= bottom + near;
        let moved = std::mem::replace(&mut self.last_mouse, (pt.x, pt.y)) != (pt.x, pt.y);
        Duration::from_millis(match (moved, near) {
            (true, true) => 8,
            (true, false) | (false, true) => 16,
            (false, false) => 50,
        })
    }

    // ------------------------------------------------------------------
    // Mouse input
    // ------------------------------------------------------------------

    pub fn to_logical(&self, lparam: LPARAM) -> (f32, f32) {
        let x = ((lparam.0 & 0xFFFF) as u16 as i16) as f32;
        let y = (((lparam.0 >> 16) & 0xFFFF) as u16 as i16) as f32;
        ((x - self.origin_px) / self.scale, (y - self.gap_px) / self.scale)
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits
            .iter()
            .rev()
            .find(|(_, r)| r.contains(x, y))
            .map(|(h, _)| *h)
    }

    pub fn on_mouse_move(&mut self, lparam: LPARAM) {
        if !self.expanded || self.ignoring_mouse {
            return;
        }
        let (x, y) = self.to_logical(lparam);
        if let Some(drag) = self.drag {
            self.pull(drag, x, y);
            return;
        }
        if let Some(Hit::Program(id)) = self.pressed {
            let far = (x - self.press_at.0).hypot(y - self.press_at.1) > DRAG_FROM;
            if far && self.programs.len() > 1 {
                (self.pressed, self.hover_hit) = (None, None);
                self.drag = Some(Drag::Program(id));
                self.pull(Drag::Program(id), x, y);
            }
            return;
        }
        let hit = self.hit_at(x, y);
        if hit != self.hover_hit {
            self.hover_hit = hit;
            self.next_frame = Instant::now();
        }
    }

    pub fn on_mouse_down(&mut self, lparam: LPARAM) {
        if !self.expanded {
            if self.settings.open == Open::Click && self.hover {
                let page = self.first_page();
                self.expand_to(page);
            }
            return;
        }
        // From here on the island follows the mouse again.
        (self.stay, self.selected) = (false, None);
        let (x, y) = self.to_logical(lparam);
        let Some(hit) = self.hit_at(x, y) else {
            return;
        };
        let drag = match hit {
            Hit::VolumeTrack => self.audio.ok.then_some(Drag::Volume),
            Hit::MusicTrack => self.music.is_some().then_some(Drag::Music),
            Hit::MicTrack => self.mic.is_some().then_some(Drag::Mic),
            Hit::ScreenTrack => self.light.is_some().then_some(Drag::Screen),
            Hit::SeekTrack => (self.media.can_seek && self.media_position().1 > 0.0).then_some(Drag::Seek),
            Hit::ListBar => Some(Drag::ListBar),
            Hit::Track(which) => Some(Drag::Track(which)),
            _ if hit.waits() => {
                self.pressed = Some(hit);
                self.press_at = (x, y);
                None
            }
            _ => return self.activate(hit),
        };
        self.drag = drag;
        if let Some(drag) = drag {
            self.pull(drag, x, y);
        }
        self.next_frame = Instant::now();
    }

    pub fn on_mouse_up(&mut self, lparam: LPARAM) {
        if self.drag.is_some() {
            self.end_drag();
            return;
        }
        let (x, y) = self.to_logical(lparam);
        if let Some(pressed) = self.pressed.take() {
            if self.hit_at(x, y) == Some(pressed) {
                self.activate(pressed);
            }
        }
        self.next_frame = Instant::now();
    }

    /// The mouse pulls a slider to this place.
    fn pull(&mut self, drag: Drag, x: f32, y: f32) {
        let along = |r: RectF| ((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
        let rtl = self.settings.language.rtl();
        let level = |r: RectF| if rtl { 1.0 - along(r) } else { along(r) };
        match drag {
            Drag::Volume => self.set_volume(level(self.slider_rect)),
            Drag::Music => self.set_music(level(self.music_rect)),
            Drag::Mic => self.set_mic(level(self.mic_rect)),
            Drag::Screen => self.set_light(level(self.light_rect)),
            Drag::Seek => {
                self.media.position = along(self.seek_rect) as f64 * self.media_position().1;
                self.media_received_at = Instant::now();
            }
            Drag::ListBar => {
                let (from, view) = self.list_area();
                let part = view / self.list_height().max(1.0);
                let top = (y - from) / view - part / 2.0;
                self.scroll_list(top * self.list_height() - self.list_to);
                self.list_y = self.list_to;
            }
            Drag::Track(which) => {
                // The page changes its size under the mouse. The best value is
                // the one that brings the knob to where the mouse is.
                let mouse = x * self.scale + self.origin_px - self.win_w as f32 / 2.0;
                let mouse = if self.settings.language.rtl() { -mouse } else { mouse };
                let screen = crate::window_scale(self.hwnd);
                let missed = |value: u16| {
                    (crate::pages::knob(which, &self.settings.with(which, value)) * screen - mouse).abs()
                };
                if let Some(value) = which.values().min_by(|a, b| missed(*a).total_cmp(&missed(*b))) {
                    self.change_settings(self.settings.with(which, value));
                    // No spring between the hand and the island.
                    (self.island_w, self.shape_speed[0]) = (self.page_w(), 0.0);
                }
            }
            Drag::Program(id) => {
                self.drag_at = (x, y);
                let (page_w, inner) = self.widths();
                let x = if self.settings.language.rtl() { page_w - x } else { x };
                let (top, view) = self.list_area();
                let column = ((x - MARGIN) / inner * TILES as f32).clamp(0.0, TILES as f32 - 1.0) as usize;
                let row = ((y - top).clamp(0.0, view - 1.0) + self.list_y) / self.tile_h();
                let to = (row as usize * TILES + column).min(self.programs.len() - 1);
                if let Some(from) = self.programs.iter().position(|p| p.id == id).filter(|from| *from != to) {
                    let program = self.programs.remove(from);
                    self.programs.insert(to, program);
                }
            }
        }
        self.next_frame = Instant::now();
    }

    /// The button was released, or Windows took the mouse away.
    pub fn end_drag(&mut self) {
        let now = Instant::now();
        match self.drag.take() {
            Some(Drag::Seek) => {
                self.seek_hold = Some(now + SEEK_TIME);
                self.workers.media(MediaCmd::Action(MediaAction::Seek(self.media_position().0)));
            }
            Some(Drag::Program(_)) => self.change_programs(true),
            Some(Drag::Track(_)) => self.settings.save(),
            _ => {}
        }
        self.pressed = None;
        self.next_frame = now;
        self.next_cursor = now;
    }

    /// The mouse wheel, 120 per notch.
    pub fn on_wheel(&mut self, delta: i32) {
        if !self.expanded {
            return;
        }
        let notches = delta as f32 / 120.0;
        match self.panel {
            Panel::Home if matches!(self.hover_hit, Some(Hit::MusicTrack | Hit::MusicMute)) => {
                self.set_music(self.music.unwrap_or(0.0) + notches * 0.02);
            }
            Panel::Home if matches!(self.hover_hit, Some(Hit::MicTrack | Hit::MicMute)) => {
                self.set_mic(self.mic.map_or(0.0, |(volume, _)| volume) + notches * 0.02);
            }
            Panel::Home if matches!(self.hover_hit, Some(Hit::ScreenTrack | Hit::ScreenDim)) => {
                self.set_light(self.light.unwrap_or(0.0) + notches * 0.05);
            }
            Panel::Home => self.set_volume(self.audio.volume + notches * 0.02),
            Panel::Lyrics => {
                self.lyric_to = self.lyric_limit(self.lyric_to - delta as f32 * 0.6);
                self.lyric_browse = Some(Instant::now() + LYRICS_BROWSE);
            }
            Panel::Clips | Panel::Notices | Panel::Programs | Panel::Today => {
                self.scroll_list(-notches * self.list_pitch());
            }
            Panel::Focus | Panel::Calendar => {
                self.wheel += delta;
                let steps = self.wheel / 120;
                self.wheel -= steps * 120;
                if self.panel == Panel::Calendar {
                    self.turn_month(-steps);
                } else if !self.timer.running && steps != 0 {
                    // To the next multiple of five.
                    let five = self.timer.minutes as i32 / 5 + steps;
                    self.set_minutes((five * 5).clamp(5, 180) as u32);
                }
            }
            Panel::Looks | Panel::Settings => return,
        }
        self.next_frame = Instant::now();
    }

    pub fn scroll_list(&mut self, by: f32) {
        let last = (self.list_height() - self.list_area().1).max(0.0);
        self.list_to = (self.list_to + by).clamp(0.0, last);
        self.hover_hit = None;
        self.next_frame = Instant::now();
    }

    fn turn_month(&mut self, by: i32) {
        let c = &mut self.calendar;
        (c.view_year, c.view_month) = util::shift_month(c.view_year, c.view_month, by);
    }

    fn set_minutes(&mut self, minutes: u32) {
        if !self.timer.running && minutes != self.timer.minutes {
            self.timer.minutes = minutes;
            self.timer.total_ms = minutes as u64 * 60 * 1000;
            self.timer.remaining_ms = self.timer.total_ms;
            self.timer.done = false;
        }
    }

    fn set_volume(&mut self, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        if !self.audio.ok || volume == self.audio.volume {
            return;
        }
        self.audio.volume = volume;
        if volume > 0.0 {
            self.audio.muted = false;
        }
        self.workers.audio(AudioCmd::Volume(volume));
        self.next_frame = Instant::now();
    }

    fn player(&self) -> Player {
        Player { app: self.media.source.clone(), playing: self.media.playing }
    }

    /// Ask for the volume of the app that plays the music.
    pub fn look_at_music(&self) {
        if !self.media.source.is_empty() && self.hud.is_none() {
            self.workers.player(PlayerCmd::Look(self.player()));
        }
    }

    /// Someone may move its own slider while the first page is open.
    fn music_shown(&self) -> bool {
        self.expanded && self.panel == Panel::Home && self.drag.is_none()
    }

    fn set_music(&mut self, volume: f32) {
        let volume = (volume.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        if self.music.is_none_or(|now| now == volume) {
            return;
        }
        self.music = Some(volume);
        self.music_hold = Instant::now() + MUSIC_HOLD;
        self.workers.player(PlayerCmd::Volume(self.player(), volume));
        self.next_frame = Instant::now();
    }

    fn set_mic(&mut self, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        let Some((now, muted)) = self.mic.filter(|(now, _)| *now != volume) else { return };
        self.mic = Some((volume, muted && volume <= now));
        self.workers.mic(AudioCmd::Volume(volume));
        self.next_frame = Instant::now();
    }

    /// A screen is never made completely dark.
    fn set_light(&mut self, light: f32) {
        let light = (light.clamp(0.0, 1.0) * 100.0).round() / 100.0;
        if self.light.is_none_or(|now| now == light) {
            return;
        }
        self.light = Some(light);
        self.workers.screen(ScreenCmd::Set(light));
        self.next_frame = Instant::now();
    }

    /// The second click on something that cannot be taken back.
    fn confirmed(&mut self, hit: Hit, now: Instant) -> bool {
        let sure = self.armed.take().is_some_and(|(armed, _)| armed == hit);
        if !sure {
            self.armed = Some((hit, now + CLEAR_TIME));
        }
        sure
    }

    fn activate(&mut self, hit: Hit) {
        let now = Instant::now();
        match hit {
            Hit::Prev => {
                if self.media.has_session {
                    self.workers.media(MediaCmd::Action(MediaAction::Prev));
                }
            }
            Hit::Next => {
                if self.media.has_session {
                    self.workers.media(MediaCmd::Action(MediaAction::Next));
                }
            }
            Hit::Play => {
                if self.media.has_session {
                    let (pos, _) = self.media_position();
                    self.media.position = pos;
                    self.media_received_at = now;
                    self.media.playing = !self.media.playing;
                    self.workers.media(MediaCmd::Action(MediaAction::PlayPause));
                }
            }
            Hit::Mute => {
                if self.audio.ok {
                    let next = !self.audio.muted;
                    self.audio.muted = next;
                    self.workers.audio(AudioCmd::Mute(next));
                }
            }
            Hit::MusicMute => match self.music {
                Some(volume) if volume > 0.0 => {
                    self.music_before = volume;
                    self.set_music(0.0);
                }
                _ => self.set_music(self.music_before),
            },
            Hit::MicMute => {
                if let Some((volume, muted)) = self.mic {
                    self.mic = Some((volume, !muted));
                    self.workers.mic(AudioCmd::Mute(!muted));
                }
            }
            Hit::ScreenDim => match self.light {
                Some(light) if light > DIMMED => {
                    self.light_before = light;
                    self.set_light(DIMMED);
                }
                _ => self.set_light(self.light_before.max(DIMMED + 0.1)),
            },
            Hit::VolumeTrack
            | Hit::MusicTrack
            | Hit::MicTrack
            | Hit::ScreenTrack
            | Hit::SeekTrack
            | Hit::ListBar
            | Hit::Track(_) => {}
            Hit::Draft => self.take_keyboard(),
            Hit::DraftDone => self.finish_draft(),
            Hit::City => self.choose_city(true),
            Hit::CityBack => self.choose_city(false),
            Hit::CityPick(index) => self.pick_city(index),
            Hit::CityHere => self.find_city_here(),
            Hit::CityForget => self.set_city(None),
            Hit::Task(id) => self.do_task(id),
            Hit::TaskDelete(id) => self.delete_task(id),
            Hit::TasksClear => self.delete_done(),
            Hit::Rule(index) => self.set_rule(index),
            Hit::VoiceGet => self.fetch_voice(),
            Hit::VoiceStop => self.stop_fetching(),
            Hit::SpotifySteps(on) => self.show_steps(on),
            Hit::SpotifyPage => self.open_dashboard(),
            Hit::SpotifyCopy => self.copy_address(now),
            Hit::SpotifyPaste => self.paste_client(),
            Hit::SpotifyLink => self.link_spotify(),
            Hit::SpotifyForget => self.unlink_spotify(),
            Hit::Tab(panel) => {
                if panel != self.panel {
                    self.set_panel(panel);
                    self.hover_hit = Some(hit);
                }
            }
            Hit::Color(index) => self.set_theme(index),
            Hit::Group(index) => {
                self.slide_from(Hit::Group(0), self.group);
                self.group = index;
            }
            Hit::Section(index) => {
                self.slide_from(Hit::Section(0), self.section);
                self.section = index;
                self.connect.close();
                self.see_update();
                self.armed = None;
            }
            Hit::Filter(filter) => {
                self.slide_from(Hit::Filter(Filter::All), self.clips_filter as usize);
                self.clips_filter = filter;
                (self.list_y, self.list_to) = (0.0, 0.0);
            }
            Hit::Switch(switch) => self.flip(switch),
            Hit::Pick(pick, index) => {
                self.slide_from(Hit::Pick(pick, 0), self.settings.picked(pick));
                let mut settings = self.settings;
                settings.pick(pick, index);
                self.change_settings(settings);
            }
            Hit::Usual(which) => self.change_settings(self.settings.with(which, USUAL)),
            Hit::Admin => {
                if system::relaunch_as_admin() {
                    self.quit();
                }
            }
            Hit::Folder => {
                if let Some(dir) = system::app_dir() {
                    let _ = system::open_folder(&dir);
                }
            }
            Hit::Download => {
                self.collapse();
                system::open_web_page(&updates::page());
            }
            Hit::ResetSettings => {
                if self.confirmed(hit, now) {
                    // The look stays, it is easy to change and hard to miss.
                    let Settings { theme, language, told, .. } = self.settings;
                    self.change_settings(Settings { theme, language, told, gap: true, ..Settings::parse("") });
                }
            }
            Hit::Quit => self.quit(),
            Hit::Clip(id) => {
                self.workers.clips(ClipCmd::Copy(id));
                self.clip_copied = Some((id, now + COPIED_TIME));
            }
            Hit::ClipDelete(id) => {
                self.workers.clips(ClipCmd::Delete(id));
                self.clips.retain(|c| c.id != id);
                self.set_clips(None);
            }
            Hit::ClipPin(id) => {
                if let Some(clip) = self.clips.iter_mut().find(|c| c.id == id) {
                    clip.pinned = !clip.pinned;
                    self.workers.clips(ClipCmd::Pin(id, clip.pinned));
                    self.clips.sort_by_key(clips::sort_key);
                    self.set_clips(None);
                }
            }
            Hit::ClipsClear => {
                if self.confirmed(hit, now) {
                    self.workers.clips(ClipCmd::Clear);
                    self.clips.retain(|c| c.pinned);
                    self.set_clips(None);
                }
            }
            Hit::Search => self.open_search(),
            Hit::SearchClose if self.adding => self.set_search(String::new()),
            Hit::SearchClose => self.close_search(),
            Hit::Program(id) => {
                if let Some(program) = self.programs.iter().find(|p| p.id == id).cloned() {
                    self.collapse();
                    self.workers.open_program(program);
                }
            }
            Hit::ProgramRemove(id) => {
                self.programs.retain(|p| p.id != id);
                self.hover_hit = None;
                self.change_programs(true);
            }
            Hit::ProgramPick(id) => {
                if self.is_added(id) {
                    self.programs.retain(|p| p.id != id);
                } else if let Some(program) = self.installed.iter().flatten().find(|p| p.id == id).cloned() {
                    self.add_program(program);
                }
                self.change_programs(true);
            }
            Hit::ProgramsAdd => self.start_adding(),
            Hit::ProgramsBack => self.stop_adding(),
            Hit::ProgramsBrowse => {
                let title = self.t("Choose the apps to add", "اختر البرامج التي تريد إضافتها");
                self.workers.choose_programs([title, self.t("Apps", "البرامج"), self.t("All files", "كل الملفات")]);
                // The new window needs the keyboard, so nobody else gets it.
                self.focus_before = None;
                self.collapse();
            }
            Hit::Notice(id) => {
                let kept = self.notices.iter().find(|n| n.id == id);
                if let Some(app_id) = kept.map(|n| n.notice.app_id.clone()).filter(|a| !a.is_empty()) {
                    self.collapse();
                    system::open_app(&app_id);
                }
            }
            Hit::NoticeDelete(id) => {
                self.notices.retain(|n| n.id != id);
                self.notices_version += 1;
                self.scroll_list(0.0);
            }
            Hit::NoticesClear => {
                if self.confirmed(hit, now) {
                    self.notices.clear();
                    self.notices_version += 1;
                    self.scroll_list(0.0);
                }
            }
            Hit::Missed(only) => {
                self.slide_from(Hit::Missed(false), self.missed_only as usize);
                self.missed_only = only;
                (self.list_y, self.list_to) = (0.0, 0.0);
            }
            Hit::Chip(minutes) => {
                if !self.timer.running {
                    let old = FOCUS_LENGTHS.iter().position(|m| *m == self.timer.minutes);
                    if let Some(old) = old {
                        self.slide_from(Hit::Chip(FOCUS_LENGTHS[0]), old);
                    }
                    self.set_minutes(minutes);
                }
            }
            Hit::FocusStart => {
                if self.timer.running {
                    self.pause_timer(now);
                } else {
                    self.start_timer(now);
                }
            }
            Hit::FocusReset => self.reset_timer(),
            Hit::CalPrev => self.turn_month(-1),
            Hit::CalNext => self.turn_month(1),
            Hit::CalToday => {
                let (y, m, d) = self.local_today();
                self.calendar.view_year = y;
                self.calendar.view_month = m;
                self.calendar.selected_y = y;
                self.calendar.selected_m = m;
                self.calendar.selected_d = d;
            }
            Hit::CalDay(y, m, d) => {
                self.calendar.selected_y = y;
                self.calendar.selected_m = m;
                self.calendar.selected_d = d;
                if y != self.calendar.view_year || m != self.calendar.view_month {
                    self.calendar.view_year = y;
                    self.calendar.view_month = m;
                }
            }
        }
        self.next_frame = now;
    }

    // ------------------------------------------------------------------
    // Focus timer
    // ------------------------------------------------------------------

    fn start_timer(&mut self, now: Instant) {
        if self.timer.done {
            self.timer.done = false;
            self.timer.remaining_ms = self.timer.total_ms;
        }
        if self.timer.remaining_ms == 0 {
            self.timer.remaining_ms = self.timer.total_ms;
        }
        self.timer.end_at = Some(now + Duration::from_millis(self.timer.remaining_ms));
        self.timer.running = true;
        self.next_frame = now;
    }

    fn pause_timer(&mut self, now: Instant) {
        if let Some(end) = self.timer.end_at {
            self.timer.remaining_ms = end.saturating_duration_since(now).as_millis() as u64;
        }
        self.timer.running = false;
        self.timer.end_at = None;
        self.next_frame = now;
    }

    fn reset_timer(&mut self) {
        self.timer.running = false;
        self.timer.done = false;
        self.timer.end_at = None;
        self.timer.remaining_ms = self.timer.total_ms;
        self.next_frame = Instant::now();
    }

    fn finish_timer(&mut self, now: Instant) {
        self.timer.running = false;
        self.timer.end_at = None;
        self.timer.remaining_ms = 0;
        self.timer.done = true;
        if self.chime.is_empty() {
            self.chime = system::build_chime();
        }
        system::play_chime(&self.chime);
        self.expand_to(Panel::Focus);
        self.hold_open(6500);
        self.next_frame = now;
    }

    fn tick_timer(&mut self, now: Instant) {
        if !self.timer.running {
            return;
        }
        let remaining = self
            .timer
            .end_at
            .map(|e| e.saturating_duration_since(now).as_millis() as u64)
            .unwrap_or(0);
        self.timer.remaining_ms = remaining;
        if remaining == 0 {
            self.finish_timer(now);
        }
    }

    // ------------------------------------------------------------------
    // Data polling
    // ------------------------------------------------------------------

    /// Take over what the background threads have found out.
    fn receive_events(&mut self, now: Instant) {
        while let Ok(event) = self.workers.events.try_recv() {
            match event {
                Event::Media { info, at, art } => {
                    let chosen = (self.media_position().0, info.title == self.media.title);
                    let other = info.source != self.media.source;
                    let started = info.playing && !self.media.playing;
                    self.media = info;
                    if other {
                        self.music = None;
                    }
                    if other || started {
                        self.look_at_music();
                    }
                    self.media_received_at = at;
                    if started && !self.expanded {
                        // It appears at once, not at the end of a rest.
                        self.hud_t = 1.0;
                    }
                    // The player needs a moment to go to the chosen place.
                    let seeking = self.drag == Some(Drag::Seek) || self.seek_hold.is_some_and(|t| now < t);
                    if seeking && chosen.1 && (self.media_position().0 - chosen.0).abs() > 2.0 {
                        self.media.position = chosen.0;
                        self.media_received_at = now;
                    }
                    match art {
                        ArtUpdate::Keep => {}
                        ArtUpdate::Clear => {
                            self.art = None;
                            self.art_version += 1;
                        }
                        ArtUpdate::Set(images) => {
                            self.art = Some(images);
                            self.art_version += 1;
                        }
                    }
                    self.dress();
                    self.update_song();
                }
                Event::Mic(mic) => self.apply_mic(mic, now),
                Event::Screen(light) if self.drag != Some(Drag::Screen) => self.light = light,
                Event::Screen(_) => {}
                Event::Device { name, drive, here } => self.show_device(name, drive, here, now),
                Event::Weather(place, weather) => self.today.set_weather(&place, Some(weather)),
                Event::WeatherOffline => self.today.offline = true,
                Event::Places(found) => self.today.set_found(found),
                Event::Audio(Some((volume, muted))) => {
                    let known = std::mem::replace(&mut self.audio.ok, true);
                    // While dragging, the slider is ahead of these reports.
                    if self.drag != Some(Drag::Volume) {
                        let other = (self.audio.volume - volume).abs() > 0.004 || self.audio.muted != muted;
                        self.audio.volume = volume;
                        self.audio.muted = muted;
                        if known && other {
                            self.show_level(now);
                        }
                    }
                }
                Event::Audio(None) => {
                    self.audio.ok = false;
                    self.audio.muted = true;
                }
                Event::Music(app, volume) => {
                    let late = app != self.media.source || self.drag == Some(Drag::Music) || now < self.music_hold;
                    if !late {
                        self.music = volume;
                    }
                }
                Event::Voice(heard) => self.on_heard(heard, now),
                Event::VoiceFiles(turn, files) => self.on_voice_files(turn, files, now),
                Event::Spotify(link, client) => self.on_link(link, client, now),
                Event::Game(stats) => self.apply_game_stats(stats),
                Event::Notice(notice, icon) => self.show_notice(notice, icon, now),
                Event::NoticesBlocked(blocked) => self.notices_blocked = blocked,
                Event::Update(version) => self.set_update(version),
                Event::Installed(list) => {
                    self.installed = Some(list);
                    self.change_programs(false);
                }
                Event::ProgramIcon(id, large, icon) => {
                    self.program_icons.insert((id, large), icon);
                    self.programs_version += 1;
                }
                Event::Chosen(list) if list.is_empty() => {}
                Event::Chosen(list) => {
                    if self.adding {
                        self.stop_adding();
                    }
                    list.into_iter().for_each(|program| self.add_program(program));
                    self.open_page(Panel::Programs);
                    self.change_programs(true);
                    self.scroll_list(self.list_height()); // The new ones are at the end.
                }
                Event::ProgramGone(id) => {
                    self.gone.push(id);
                    self.open_page(Panel::Programs);
                    self.change_programs(false);
                }
                Event::Clips(list) => self.set_clips(Some(list)),
                Event::ClipThumb(id, thumb) => {
                    self.clip_thumbs.insert(id, thumb);
                    self.clips_version += 1;
                }
                // An answer for the song before is of no use.
                Event::Lyrics(song, found) if self.song.as_ref() == Some(&song) => {
                    self.set_lyrics(found.map_or(LyricsState::Missing, LyricsState::Found));
                }
                Event::LyricsOffline(song) if self.song.as_ref() == Some(&song) => {
                    self.set_lyrics(LyricsState::Offline);
                }
                Event::Lyrics(..) | Event::LyricsOffline(_) => {}
                // One that was taken before a game started is not needed.
                Event::Glass(_) if self.want.is_none() => continue,
                Event::Glass(picture) => {
                    self.backdrop = Some(picture);
                    self.backdrop_version += 1;
                }
            }
            self.next_frame = now;
        }
    }

    /// Another program or a key changed the volume.
    fn show_level(&mut self, now: Instant) {
        let busy = self.expanded || self.hud.is_some() || self.fullscreen || self.talk.stage.is_some();
        if busy || !self.settings.volume {
            return;
        }
        if self.level_until.is_none() && self.notice.is_none() && self.cover == Cover::Full {
            self.hud_t = 0.0;
        }
        self.level_until = Some(now + LEVEL_TIME);
        self.key_shown = None;
    }

    /// Show Caps Lock and Num Lock when one of them was switched.
    fn watch_keys(&mut self) {
        for (key, was) in LockKey::ALL.into_iter().zip(self.keys_on) {
            let on = key.is_on();
            if on != was {
                self.keys_on[key as usize] = on;
                self.show_key(key, on, Instant::now());
            }
        }
    }

    fn show_key(&mut self, key: LockKey, on: bool, now: Instant) {
        if self.settings.keys {
            let state = if on { self.t("On", "مفعّل") } else { self.t("Off", "غير مفعّل") };
            let sign = if on { icon::LOCKED } else { icon::UNLOCKED };
            self.flash(sign, key.name().to_string(), state, on, now);
        }
    }

    /// Show something that has changed on the folded island for a moment.
    pub fn flash(&mut self, sign: char, name: String, state: &str, on: bool, now: Instant) {
        if self.expanded || self.hud.is_some() || self.fullscreen {
            return;
        }
        if self.key_shown.is_none() && self.notice.is_none() {
            self.hud_t = 0.0;
        }
        let time = if name.chars().count() > 12 { LEVEL_TIME * 2 } else { LEVEL_TIME };
        self.key_shown = Some(Flash { sign, name, state: state.to_string(), on, until: now + time });
        self.level_until = None;
        self.next_frame = now;
    }

    fn apply_mic(&mut self, mic: Option<(f32, bool)>, now: Instant) {
        let before = self.mic;
        // While dragging, the slider is ahead of these reports.
        if self.drag != Some(Drag::Mic) {
            self.mic = mic;
        }
        let (Some((_, was)), Some((_, muted))) = (before, mic) else { return };
        if was != muted && self.settings.mic {
            let state = if muted { self.t("Off", "مغلق") } else { self.t("On", "مفتوح") };
            let sign = if muted { icon::MIC_OFF } else { icon::MIC };
            self.flash(sign, self.t("Microphone", "المايك").to_string(), state, !muted, now);
        }
    }

    /// Headphones or a drive came or went.
    fn show_device(&mut self, name: String, drive: Option<char>, here: bool, now: Instant) {
        // The same headphones tell about themselves several times.
        let again = drive.is_none() && self.device_told.is_some_and(|(h, at)| h == here && now < at + SAME_DEVICE);
        if again || !self.settings.devices {
            return;
        }
        let (sign, name) = match drive {
            Some(letter) if name.is_empty() => (icon::DRIVE, format!("{} {letter}:", self.t("Drive", "قرص"))),
            Some(letter) => (icon::DRIVE, format!("{name} ({letter}:)")),
            None => (icon::HEADPHONES, name),
        };
        if drive.is_none() {
            self.device_told = Some((here, now));
        }
        let state = if here { self.t("Connected", "متصل") } else { self.t("Removed", "تم الفصل") };
        self.flash(sign, name, state, here, now);
    }

    /// Windows tells that the charger or the battery has changed.
    pub fn on_power_change(&mut self) {
        self.next_battery = Instant::now();
    }

    fn watch_battery(&mut self, now: Instant) {
        let before = std::mem::replace(&mut self.battery, system::sample_battery());
        let news = system::battery_news(before, self.battery).filter(|_| self.settings.battery);
        let percent = self.battery.map_or(0, |b| b.percent);
        match news {
            None => {}
            Some(BatteryNews::Charging) => {
                self.flash(icon::CHARGING, self.t("Charging", "جارٍ الشحن").to_string(), &format!("{percent}%"), true, now);
            }
            Some(BatteryNews::Low) => {
                let title = match self.settings.language {
                    Language::English => format!("Battery at {percent}%"),
                    Language::Arabic => format!("البطارية {percent}%"),
                };
                let body = self.t("Connect the charger", "وصّل الشاحن").to_string();
                self.tell(Notice { title, body, ..Notice::default() }, icon::BATTERY_LOW, Panel::Home, now);
            }
        }
        if before != self.battery {
            self.next_frame = now;
        }
    }

    /// News of the island itself. Over a game they wait with the others.
    pub fn tell(&mut self, notice: Notice, sign: char, opens: Panel, now: Instant) {
        if self.is_quiet() {
            self.keep_notice(notice, None, sign, true);
        } else {
            self.pop_up(notice, None, sign, opens, now);
        }
    }

    /// The same about something that is found in the settings.
    pub fn tell_own(&mut self, title: &str, body: String, sign: char, now: Instant) {
        if !(self.expanded && self.panel == Panel::Settings) {
            self.tell(Notice { title: title.to_string(), body, ..Notice::default() }, sign, Panel::Settings, now);
        }
    }

    /// Like Windows, stay quiet over games, films and slides.
    fn is_quiet(&self) -> bool {
        self.hud.is_some() || self.fullscreen || system::is_presenting()
    }

    fn show_notice(&mut self, mut notice: Notice, icon: Option<Picture>, now: Instant) {
        if !self.settings.notices {
            return; // Sent just before this was switched off.
        }
        if notice.title.is_empty() {
            notice.title = self.t("New notification", "إشعار جديد").to_string();
        }
        let icon = icon.map(Rc::new);
        let quiet = self.is_quiet();
        let missed = quiet || system::is_away(self.front.as_ref());
        self.keep_notice(notice.clone(), icon.clone(), icon::BELL, missed);
        if !quiet {
            self.pop_up(notice, icon, icon::BELL, Panel::Notices, now);
        }
    }

    fn keep_notice(&mut self, notice: Notice, icon: Option<Rc<Picture>>, sign: char, missed: bool) {
        self.tell_missed |= missed;
        self.last_notice += 1;
        let (id, at) = (self.last_notice, clips::unix_ms());
        self.notices.insert(0, KeptNotice { id, notice, icon, sign, at, missed, unread: missed });
        self.notices.truncate(MAX_NOTICES);
        self.notices_version += 1;
    }

    fn pop_up(&mut self, notice: Notice, icon: Option<Rc<Picture>>, sign: char, opens: Panel, now: Instant) {
        self.notice = Some(ShownNotice { notice, icon, until: now + NOTICE_TIME, opens, sign });
        self.hud_t = 0.0;
        self.next_frame = now;
    }

    /// Some news wait until the game is over, or until someone is back at the
    /// computer.
    fn tell_news(&mut self, now: Instant) {
        if !(self.tell_missed || self.tell_update) || self.expanded || self.notice.is_some() || self.is_quiet() {
            return;
        }
        if system::is_away(self.front.as_ref()) {
            return;
        }
        if self.tell_missed {
            self.tell_about_missed(now);
        } else {
            self.tell_about_update(now);
        }
    }

    /// A newer version was found. It is told once, and stays on the settings page.
    fn set_update(&mut self, version: Version) {
        if !self.settings.updates || self.update == Some(version) {
            return; // Found just before this was switched off, or known already.
        }
        self.update = Some(version);
        self.update_seen = false;
        self.tell_update = version > self.settings.told;
        if self.expanded && self.panel == Panel::Settings {
            self.see_update();
        }
    }

    /// The button for the new version is on the page, so nothing else has to tell.
    fn see_update(&mut self) {
        if let Some(told) = self.update.filter(|_| self.section == ABOUT) {
            (self.update_seen, self.tell_update) = (true, false);
            self.change_settings(Settings { told, ..self.settings });
        }
    }

    fn tell_about_update(&mut self, now: Instant) {
        self.tell_update = false;
        let Some(told) = self.update else { return };
        let title = match self.settings.language {
            Language::English => format!("Version {told} is out"),
            Language::Arabic => format!("صدر الإصدار {told}"),
        };
        let body = self.t("Open the island to download it", "افتح الجزيرة لتحميله").to_string();
        self.pop_up(Notice { title, body, ..Notice::default() }, None, icon::DOWNLOAD, Panel::Settings, now);
        self.change_settings(Settings { told, ..self.settings });
    }

    fn tell_about_missed(&mut self, now: Instant) {
        self.tell_missed = false;
        let unread: Vec<&KeptNotice> = self.notices.iter().filter(|n| n.unread).collect();
        match unread[..] {
            [] => {}
            [one] => self.pop_up(one.notice.clone(), one.icon.clone(), one.sign, Panel::Notices, now),
            _ => {
                let mut apps: Vec<&str> = Vec::new();
                for n in &unread {
                    let name = if n.notice.app.is_empty() { &n.notice.title } else { &n.notice.app };
                    if !apps.contains(&name.as_str()) {
                        apps.push(name);
                    }
                }
                let count = self.settings.language.notices(unread.len());
                let title = match self.settings.language {
                    Language::English => format!("You missed {count}"),
                    Language::Arabic => format!("لديك {count}"),
                };
                let notice = Notice { title, body: apps.join(" · "), ..Notice::default() };
                self.pop_up(notice, None, icon::BELL, Panel::Notices, now);
            }
        }
    }

    /// The list of notifications was looked at.
    fn mark_read(&mut self) {
        self.tell_missed = false;
        self.notices.iter_mut().for_each(|n| n.unread = false);
        self.notices_version += 1;
    }

    /// Show another list, or tidy up after the list was changed.
    fn set_clips(&mut self, list: Option<Vec<ClipInfo>>) {
        if let Some(list) = list {
            self.clips = list;
        }
        let clips = &self.clips;
        self.clip_thumbs.retain(|id, _| clips.iter().any(|c| c.id == *id));
        self.look_for_copies();
        let count = self.shown_clips().count();
        self.selected = self.selected.filter(|_| count > 0).map(|n| n.min(count - 1));
        if self.panel == Panel::Clips {
            self.scroll_list(0.0);
        }
    }

    /// Windows reports that something was copied.
    pub fn on_clipboard_change(&mut self) {
        if self.settings.clips {
            self.workers.clips(ClipCmd::Changed);
        }
    }

    // ------------------------------------------------------------------
    // Lyrics
    // ------------------------------------------------------------------

    /// Look up the lyrics when another song has started.
    fn update_song(&mut self) {
        if self.hud.is_some() {
            return; // Nothing is looked up during a game.
        }
        let song = Song::of(&self.media).filter(|_| self.settings.lyrics);
        if song == self.song {
            return;
        }
        self.set_lyrics(if song.is_some() { LyricsState::Searching } else { LyricsState::NoSong });
        self.workers.lyrics(song.clone());
        self.song = song;
    }

    fn set_lyrics(&mut self, lyrics: LyricsState) {
        self.lyrics = lyrics;
        self.lyrics_version += 1;
        self.lay_out_lyrics();
        self.lyric_line = self.lyric_at_position();
        self.lyric_t = 0.0;
        self.lyric_browse = None;
        self.lyric_to = self.lyric_place();
        self.lyric_y = self.lyric_to;
        self.next_frame = Instant::now();
    }

    /// Break the lines for the page and measure them for the folded pill.
    fn lay_out_lyrics(&mut self) {
        self.lyric_rows.clear();
        (self.lyric_h, self.lyric_w) = (0.0, 0.0);
        if let LyricsState::Found(lyrics) = &self.lyrics {
            let page_w = self.settings.page_w();
            (self.lyric_rows, self.lyric_h) = crate::ui::lyric_rows(&mut self.fonts, self.scale, lyrics, page_w);
            if lyrics.timed {
                self.lyric_w = crate::ui::lyric_width(&mut self.fonts, self.scale, lyrics, &self.media.title);
            }
        }
    }

    fn lyric_at_position(&self) -> Option<usize> {
        match &self.lyrics {
            LyricsState::Found(lyrics) => lyrics.line_at(self.media_position().0),
            _ => None,
        }
    }

    /// The words that are being sung, for the folded pill. None before the
    /// first line and while nobody sings.
    pub fn lyric_text(&self) -> Option<&str> {
        let LyricsState::Found(lyrics) = &self.lyrics else { return None };
        let line = lyrics.lines.get(self.lyric_line?)?;
        (!line.text.is_empty()).then_some(line.text.as_str())
    }

    /// Keep the page inside its first and last row.
    fn lyric_limit(&self, y: f32) -> f32 {
        let half = LYRICS_VIEW / 2.0;
        y.min(self.lyric_h - half).max(half.min(self.lyric_h / 2.0))
    }

    /// Where the page has to be for the current line.
    fn lyric_place(&self) -> f32 {
        let rows = self.lyric_rows.iter().filter(|r| Some(r.line) == self.lyric_line);
        let (mut top, mut bottom) = (f32::MAX, 0.0f32);
        for row in rows {
            top = top.min(row.y);
            bottom = bottom.max(row.y + crate::ui::LYRIC_ROW);
        }
        self.lyric_limit(if top <= bottom { (top + bottom) / 2.0 } else { 0.0 })
    }

    fn lyrics_page(&self) -> bool {
        self.expanded && self.panel == Panel::Lyrics
    }

    /// Are lines shown that change with the song?
    fn lyrics_visible(&self) -> bool {
        let timed = matches!(&self.lyrics, LyricsState::Found(l) if l.timed);
        timed && (self.lyrics_page() || (!self.expanded && self.compact_mode() == CompactMode::Media))
    }

    /// Go to the line that is being sung now.
    fn follow_lyrics(&mut self, now: Instant) {
        if !self.lyrics_visible() {
            return;
        }
        let line = self.lyric_at_position();
        let changed = line != self.lyric_line;
        if changed {
            self.lyric_line = line;
            self.lyric_t = 0.0;
        }
        let browsed = self.lyric_browse.is_some_and(|t| now >= t);
        if browsed {
            self.lyric_browse = None;
        }
        if (changed || browsed) && self.lyric_browse.is_none() {
            self.lyric_to = self.lyric_place();
        }
    }

    /// Time until the next line has to appear.
    fn next_lyric(&self) -> Option<Duration> {
        if !self.media.playing || !self.lyrics_visible() {
            return None;
        }
        let LyricsState::Found(lyrics) = &self.lyrics else { return None };
        let wait = lyrics.next_in(self.media_position().0)?;
        Some(Duration::from_secs_f64(wait.clamp(0.005, 60.0)))
    }

    fn apply_game_stats(&mut self, stats: GameStats) {
        if self.hud.is_none() {
            return; // Sent just before the game ended.
        }
        self.hud_fps = stats.fps;
        self.hud_fps_status = stats.fps_status;
        self.gpu_percent = stats.gpu;
        self.hud_cpu = stats.cpu;
        self.hud_ram_percent = stats.ram;
    }

    /// Read the time and return when the next minute starts.
    fn update_clock(&mut self, now: Instant) -> Instant {
        let before = std::mem::replace(&mut self.local, unsafe { GetLocalTime() });
        if (before.wMinute, before.wHour, before.wDay) != (self.local.wMinute, self.local.wHour, self.local.wDay) {
            self.on_minute(now);
        }
        let into_minute = self.local.wSecond as u64 * 1000 + self.local.wMilliseconds as u64;
        // The limit covers clock changes and waking from sleep.
        now + Duration::from_millis((60_010 - into_minute.min(60_000)).min(5000))
    }

    /// The resolution, the scaling or the taskbar changed.
    fn update_display(&mut self) {
        self.display_changed = false;
        self.workers.screen(ScreenCmd::Changed);
        self.work = crate::primary_work_area();
        self.fast_frame = fast_frame_interval();
        let scale = fitting(crate::window_scale(self.hwnd) * self.settings.scale(), self.work);
        if (scale - self.scale).abs() > 0.001 {
            if let Some((target, scene)) = create_surfaces(scale) {
                self.target = target;
                self.scene = scene;
                self.scale = scale;
                self.workers.rescale(scale);
                self.clip_thumbs.clear();
                self.program_icons.clear();
                self.lay_out_lyrics();
                self.lyric_to = self.lyric_place();
            }
        }
        self.scene_key = 0;
        self.next_frame = Instant::now();
    }

    fn reinforce_overlay(&self) {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            };
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn poll_foreground_and_games(&mut self, now: Instant) {
        self.front = system::foreground(self.front.take());
        self.watch_front(now);
        let fullscreen = self
            .front
            .clone()
            .filter(|f| f.fullscreen && !system::is_desktop(f));
        self.fullscreen = fullscreen.is_some();
        let candidate = fullscreen.filter(|f| !system::is_excluded_foreground(f));
        self.update_shortcut(candidate.is_some());
        if !self.settings.gaming {
            self.pending_game = None;
            if self.hud.is_some() {
                self.exit_game();
            }
            return;
        }
        if self.hud.is_none() {
            let Some(c) = candidate else {
                self.pending_game = None;
                return;
            };
            let key = (c.pid, c.hwnd);
            match self.pending_game {
                Some((kp, kh, since)) if kp == key.0 && kh == key.1 => {
                    if now.duration_since(since) >= Duration::from_millis(GAME_ENTER_MS) {
                        self.enter_game(c, now);
                    }
                }
                _ => {
                    self.pending_game = Some((key.0, key.1, now));
                }
            }
            return;
        }
        let (cur_pid, cur_hwnd) = match &self.hud {
            Some(h) => (h.pid, h.hwnd),
            None => return,
        };
        if let Some(c) = candidate {
            if c.pid != cur_pid || c.hwnd != cur_hwnd {
                self.pending_game = None;
                self.game_lost_at = None;
                self.enter_game(c, now);
            } else {
                self.game_lost_at = None;
                self.pending_game = None;
            }
            return;
        }
        match self.game_lost_at {
            None => self.game_lost_at = Some(now),
            Some(t) => {
                if now.duration_since(t) >= Duration::from_millis(GAME_EXIT_MS) {
                    self.exit_game();
                }
            }
        }
    }

    /// Get out of the way at once when a browser comes to the front, or a program
    /// with a rule, and come back a moment after it is gone.
    fn watch_front(&mut self, now: Instant) {
        let cover = match &self.front {
            // The island itself has the keyboard.
            Some(f) if f.pid == std::process::id() => return,
            Some(f) if system::is_desktop(f) => Cover::Full,
            // The start menu and the like leave everything as it is.
            Some(f) if system::is_passing(f) => return,
            Some(f) => {
                if self.last_program.as_ref() != Some(&f.process_name) {
                    self.last_program = Some(f.process_name.clone());
                }
                let usual = if system::is_browser(f) { self.settings.browsers } else { self.settings.others };
                let cover = settings::rule_of(&self.rules, &f.process_name).unwrap_or(usual);
                if f.primary { cover } else { Cover::Full }
            }
            None => Cover::Full,
        };
        if cover != Cover::Full {
            self.cover_left_at = None;
            if self.cover != cover {
                self.cover = cover;
                self.next_frame = now;
            }
        } else if self.cover != Cover::Full && self.cover_left_at.is_none() {
            self.cover_left_at = Some(now + LINE_LEAVE_DELAY);
        }
    }

    /// What was chosen for the program that was used last, as in `Hit::Rule`.
    pub fn rule(&self) -> usize {
        let rule = self.last_program.as_ref().and_then(|name| settings::rule_of(&self.rules, name));
        rule.map_or(0, |cover| cover as usize + 1)
    }

    fn set_rule(&mut self, index: usize) {
        let Some(name) = self.last_program.clone() else { return };
        self.slide_from(Hit::Rule(0), self.rule());
        settings::set_rule(&mut self.rules, &name, index.checked_sub(1).map(|i| Cover::ALL[i.min(2)]));
        settings::save_rules(&self.rules);
        self.next_gamewatch = Instant::now();
    }

    fn enter_game(&mut self, fg: system::Foreground, now: Instant) {
        let name = system::clean_game_name(&fg);
        crate::debug_log!(
            "[game] gaming mode on: \"{}\" ({}, pid {})",
            name, fg.process_name, fg.pid
        );
        self.hud = Some(HudState {
            name,
            pid: fg.pid,
            hwnd: fg.hwnd,
            intro_until: Some(now + GAME_INTRO),
        });
        self.notice = None;
        self.hud_t = 0.0;
        self.hud_cpu = 0.0;
        self.hud_ram_percent = system::sample_ram();
        self.gpu_percent = None;
        self.hud_fps = None;
        self.hud_fps_status = if self.elevated {
            FpsStatus::Starting
        } else {
            FpsStatus::NeedsAdmin
        };
        self.workers.set_in_game(true);
        self.workers.game(GameCmd::Start {
            process: fg.process_name.clone(),
            elevated: self.elevated,
            presentmon: self.fps_pm_path.clone(),
        });
        self.pending_game = None;
        self.game_lost_at = None;
        self.reinforce_overlay();
        // Close whatever is open and let go of the mouse at once.
        if let Some(Drag::Track(_)) = self.drag.take() {
            self.settings.save();
        }
        self.level_until = None;
        self.key_shown = None;
        self.pressed = None;
        self.stop_talking();
        self.collapse();
        self.next_cursor = now;
        self.next_frame = now;
    }

    fn exit_game(&mut self) {
        let Some(hud) = self.hud.take() else {
            return;
        };
        crate::debug_log!("[game] gaming mode off: \"{}\"", hud.name);
        self.workers.game(GameCmd::Stop);
        self.workers.set_in_game(false);
        self.gpu_percent = None;
        self.hud_fps = None;
        self.hud_fps_status = FpsStatus::Idle;
        self.pending_game = None;
        self.game_lost_at = None;
        self.next_cursor = Instant::now();
        self.next_frame = Instant::now();
        self.update_song();
    }

    // ------------------------------------------------------------------
    // Timers / frame loop
    // ------------------------------------------------------------------

    fn process_deadlines(&mut self, now: Instant) {
        if let Some(t) = self.enter_at {
            if now >= t {
                self.enter_at = None;
                if self.hover {
                    let page = self.first_page();
                    self.expand_to(page);
                }
            }
        }
        if let Some(hud) = &mut self.hud {
            if hud.intro_until.is_some_and(|t| now >= t) {
                hud.intro_until = None;
                self.hud_t = 0.0;
                self.next_frame = now;
            }
        }
        if self.notice.as_ref().is_some_and(|n| now >= n.until) {
            self.notice = None;
            self.next_frame = now;
        }
        if self.clip_copied.is_some_and(|(_, t)| now >= t) {
            self.clip_copied = None;
            self.next_frame = now;
        }
        if self.armed.is_some_and(|(_, t)| now >= t) {
            self.armed = None;
            self.next_frame = now;
        }
        if self.level_until.is_some_and(|t| now >= t) {
            self.level_until = None;
            self.next_frame = now;
        }
        if self.key_shown.as_ref().is_some_and(|k| now >= k.until) {
            self.key_shown = None;
            self.next_frame = now;
        }
        if self.talk.end().is_some_and(|t| now >= t) {
            self.finish_talking(now);
        }
        if self.cover_left_at.is_some_and(|t| now >= t) {
            self.cover_left_at = None;
            self.cover = Cover::Full;
            self.next_frame = now;
        }
        if self.today.find_at.is_some_and(|t| now >= t) {
            self.find_city();
        }
        if let Some(t) = self.leave_at {
            if now >= t {
                self.leave_at = None;
                if !self.hover {
                    self.hold_until = None;
                    self.collapse();
                }
            }
        }
        if let Some(t) = self.reset_panel_at {
            if now >= t {
                self.reset_panel_at = None;
                if !self.expanded {
                    self.set_panel(Panel::Home);
                }
            }
        }
    }

    /// Advance every animation. Returns the time to the next step while
    /// something is still moving, or None when everything has settled.
    fn update_animation(&mut self, dt: f32) -> Option<Duration> {
        let mode = self.compact_mode();
        let line = !self.expanded && mode.is_covered();
        let gap = match line {
            _ if !self.settings.gap => 0.0,
            true => GAP_LINE,
            false => GAP,
        };
        let (page_r, notice_r, pill_r) = self.settings.corners.radii();
        let (tw, th, tr) = if self.expanded {
            (self.page_w(), self.page_height(), page_r)
        } else {
            let w = crate::ui::compact_target_width(self, mode);
            match mode {
                CompactMode::Line | CompactMode::Hidden => (w, H_LINE, 2.5),
                CompactMode::Notice => (w, H_NOTICE, notice_r),
                // Ends that touch the edge of the screen are not half circles.
                _ => (w, H_COMPACT, if gap > 0.0 { pill_r } else { pill_r.min(15.0) }),
            }
        };
        self.aim = (tw, th);
        // Opening is springy. Folding is faster and does not bounce.
        let pace = self.settings.speed.pace();
        let (freq, damping, fade) = if self.expanded { pace.opening } else { pace.folding };
        let mut shape_moving = false;
        let shape = [
            (&mut self.island_w, tw),
            (&mut self.island_h, th),
            (&mut self.island_r, tr),
            (&mut self.island_gap, gap),
        ];
        for ((value, target), speed) in shape.into_iter().zip(&mut self.shape_speed) {
            if *value == target && *speed == 0.0 {
                continue;
            }
            (*value, *speed) = util::spring(*value, *speed, target, dt, freq, damping);
            if (*value - target).abs() < 0.2 && speed.abs() < 8.0 {
                (*value, *speed) = (target, 0.0);
            } else {
                shape_moving = true;
            }
        }
        let open_target = if self.expanded { 1.0 } else { 0.0 };
        self.open_t = util::approach(self.open_t, open_target, dt, fade);
        if (self.open_t - open_target).abs() < 0.01 {
            self.open_t = open_target;
        }
        self.panel_t = (self.panel_t + dt / pace.page).min(1.0);
        self.hud_t = (self.hud_t + dt / pace.page / 1.4).min(1.0);
        let hidden = !self.expanded && mode == CompactMode::Hidden;
        // It hides after it has become small, and it is back before it grows.
        let hide = if hidden && self.island_h < H_COMPACT * 0.7 { dt } else { -3.0 * dt } / HIDE_TIME;
        self.hide_t = (self.hide_t + hide).clamp(0.0, 1.0);
        if let Some(slide) = &mut self.slide {
            slide.t += dt / pace.page / 1.4;
            if slide.t >= 1.0 {
                self.slide = None;
            }
        }
        if self.list_y != self.list_to {
            self.list_y = util::approach(self.list_y, self.list_to, dt, 26.0);
            if (self.list_y - self.list_to).abs() < 0.3 {
                self.list_y = self.list_to;
            }
        }

        self.lyric_t = (self.lyric_t + dt / 0.2).min(1.0);
        if self.lyrics_page() {
            self.lyric_y = util::approach(self.lyric_y, self.lyric_to, dt, 9.0);
            if (self.lyric_y - self.lyric_to).abs() < 0.3 {
                self.lyric_y = self.lyric_to;
            }
        } else {
            self.lyric_y = self.lyric_to;
        }

        let moving = shape_moving
            || self.open_t != open_target
            || self.hide_t != if hidden { 1.0 } else { 0.0 }
            || self.panel_t < 1.0
            || self.hud_t < 1.0
            || self.slide.is_some()
            || self.list_y != self.list_to
            || self.lyric_y != self.lyric_to;
        if moving {
            return Some(self.fast_frame);
        }
        // A new line on the pill fades in along with the equalizer.
        (self.lyric_t < 1.0 && self.lyrics_visible()).then_some(AMBIENT_MEDIA)
    }

    /// Time between frames of what moves all the time, or None when nothing does:
    /// the bars of a song, and a look that moves. Both can be switched off, and
    /// both rest while an app is fullscreen, so games and films are not slowed. A
    /// wave also runs for the moment in which the words of a voice are looked for.
    fn ambient_interval(&self) -> Option<Duration> {
        let writing = !self.expanded && self.talk.stage == Some(Stage::Writing);
        (writing || self.waves_shown() || self.is_lively()).then_some(AMBIENT_MEDIA)
    }

    fn waves_shown(&self) -> bool {
        self.settings.waves && !self.expanded && !self.fullscreen && self.compact_mode() == CompactMode::Media
    }

    /// The next heights of the bars: up at once, down more slowly.
    fn move_bars(&mut self, dt: f32) {
        let on = self.waves_shown();
        self.workers.waves.set(on);
        if !on {
            self.bars = STILL;
            return;
        }
        for (bar, heard) in self.bars.iter_mut().zip(self.workers.waves.bars()) {
            let speed = if heard > *bar { 40.0 } else { 14.0 };
            *bar = util::approach(*bar, heard, dt, speed);
        }
    }

    /// Do everything that is due and return when to be called again.
    pub fn tick(&mut self) -> Instant {
        let now = Instant::now();
        if self.display_changed {
            self.update_display();
        }
        self.receive_events(now);
        self.process_deadlines(now);
        self.tick_timer(now);

        if now >= self.next_cursor {
            let pause = self.poll_cursor();
            self.next_cursor = now + if self.talk.is_held() { pause.min(HELD) } else { pause };
        }
        if self.music_shown() && now >= self.next_music {
            self.next_music = now + LOOK_AT_MUSIC;
            self.look_at_music();
        }
        if now >= self.next_clock {
            self.next_clock = self.update_clock(now);
            self.next_frame = now;
        }
        if now >= self.next_battery {
            self.next_battery = now + Duration::from_secs(5);
            self.watch_battery(now);
            self.retry_shortcut();
            self.retry_voice_key();
        }
        if now >= self.next_topmost {
            self.next_topmost = now + Duration::from_millis(1000);
            self.reinforce_overlay();
        }
        if now >= self.next_gamewatch {
            self.poll_foreground_and_games(now);
            self.tell_news(now);
            let playing = self.hud.is_some() && self.game_lost_at.is_none();
            self.next_gamewatch = now + if playing { REST } else { WATCH };
        }
        if now >= self.next_frame {
            self.frame(now);
        }

        let mut wake = self
            .next_frame
            .min(self.next_cursor)
            .min(self.next_clock)
            .min(self.next_battery)
            .min(self.next_topmost)
            .min(self.next_gamewatch);
        let timer_end = self.timer.end_at.filter(|_| self.timer.running);
        let intro_end = self.hud.as_ref().and_then(|h| h.intro_until);
        let notice_end = self.notice.as_ref().map(|n| n.until);
        let copied_end = self.clip_copied.map(|(_, t)| t);
        let page = [self.enter_at, self.leave_at, self.reset_panel_at, self.cover_left_at, self.today.find_at];
        let armed_end = self.armed.map(|(_, t)| t);
        let key_end = self.key_shown.as_ref().map(|k| k.until);
        let music = self.music_shown().then_some(self.next_music);
        let shown =
            [intro_end, timer_end, notice_end, copied_end, armed_end, self.level_until, key_end, music];
        for at in page.into_iter().chain(shown).flatten() {
            wake = wake.min(at);
        }
        wake
    }

    /// Ask for the part of the screen that is seen through the glass. Nothing
    /// is asked for during games and films, so they are not slowed.
    fn update_glass(&mut self) {
        let glass = self.look().is_some_and(|l| l.is_glass());
        let line = !self.expanded && self.compact_mode().is_covered() && self.island_h < 12.0;
        if !glass || line || self.hud.is_some() || self.fullscreen {
            if self.want.take().is_some() {
                self.workers.glass(None);
                self.backdrop = None;
                self.backdrop_version += 1;
            }
            return;
        }
        // While it folds, the larger picture is still good.
        if self.want.is_some() && self.moving && !self.expanded {
            return;
        }
        let s = self.scale;
        let margin = 24.0;
        let middle = (self.work.left + self.work.right) as f32 / 2.0;
        let half = ((self.aim.0 / 2.0 + margin) * s).ceil();
        let mut area = self.work;
        area.left = area.left.max((middle - half) as i32);
        area.right = area.right.min((middle + half) as i32);
        area.bottom = area.bottom.min(area.top + ((GAP + self.aim.1 + margin) * s).ceil() as i32);
        let (fast, slow) = if self.expanded { (30, 90) } else { (45, 200) };
        let (fast, slow) = (Duration::from_millis(fast), Duration::from_millis(slow));
        // Another window in front shows at once.
        let turn = self.front.as_ref().map_or(0, |f| f.hwnd as u32);
        let want = Some(Want { area, scale: s, fast, slow, turn, still: !self.settings.motion });
        if want != self.want {
            self.want = want;
            self.workers.glass(want);
        }
    }

    fn frame(&mut self, now: Instant) {
        let mut dt = now.duration_since(self.last_frame).as_secs_f32();
        if !self.moving {
            // The time spent resting is not part of the new animation. Without
            // this the first step would jump most of the way.
            dt = dt.min(self.fast_frame.as_secs_f32());
        }
        self.last_frame = now;
        self.follow_lyrics(now);
        let dt = dt.clamp(0.001, 0.05);
        let step = self.update_animation(dt);
        self.moving = step.is_some();
        self.update_glass();
        self.move_bars(dt);
        if self.is_lively() {
            self.phase = (self.phase + dt) % 3600.0;
        }

        let ambient = self.ambient_interval();
        let key = crate::ui::scene_key(self, now);
        let changed = key != self.scene_key;
        if changed || ambient.is_some() {
            self.scene_key = key;
            crate::ui::paint(self, now, changed);
        }

        // Only an open page and the countdown change without an event.
        let counting = self.timer.running && self.hud.is_none();
        let rest = if self.expanded || counting { CHECK } else { REST };
        let mut interval = step.or(ambient).unwrap_or(rest);
        if let Some(next) = self.next_lyric() {
            interval = interval.min(next);
        }
        // Count from the planned time, so the rhythm stays even.
        self.next_frame = (self.next_frame + interval).max(Instant::now());
    }

    // ------------------------------------------------------------------
    // Settings / quit
    // ------------------------------------------------------------------

    fn flip(&mut self, switch: Switch) {
        if switch == Switch::Notices && self.settings.notices && self.notices_blocked {
            system::open_notification_settings();
            return;
        }
        let mut settings = self.settings;
        self.slide_from(Hit::Switch(switch), self.switched_on(switch) as usize);
        match settings.switch(switch) {
            Some(on) => *on = !*on,
            None => {
                let _ = system::set_auto_launch(!system::auto_launch_enabled());
                self.auto_start = system::auto_launch_enabled();
            }
        }
        self.change_settings(settings);
    }

    pub fn set_theme(&mut self, theme: usize) {
        if theme < THEMES.len() {
            self.change_settings(Settings { theme, ..self.settings });
        }
    }

    /// Put other settings into effect and save them.
    fn change_settings(&mut self, new: Settings) {
        let old = std::mem::replace(&mut self.settings, new);
        if old == new {
            return;
        }
        let now = Instant::now();
        if (old.theme, old.dye) != (new.theme, new.dye) {
            self.dress();
            if self.fonts.set_mono(self.look().is_some_and(|l| l.mono)) {
                self.lay_out_lyrics();
                self.lyric_to = self.lyric_place();
            }
        }
        if old.size != new.size {
            self.display_changed = true;
        }
        if old.width != new.width {
            self.lay_out_lyrics();
            self.lyric_to = self.lyric_place();
        }
        if !new.gaming {
            self.pending_game = None;
            if self.hud.is_some() {
                self.exit_game();
            }
        }
        if (old.browsers, old.others) != (new.browsers, new.others) {
            self.next_gamewatch = now;
        }
        if (old.shortcut, old.voice) != (new.shortcut, new.voice) {
            self.update_shortcut(false);
        }
        if old.voice != new.voice && new.voice == VoiceKey::Off {
            self.stop_talking();
        }
        if old.notices != new.notices {
            self.notice = None;
            self.mark_read();
            self.workers.notices(NoticeCmd::Enable(new.notices));
        }
        if old.updates != new.updates {
            (self.update, self.tell_update) = (None, false);
            self.workers.updates(new.updates);
        }
        if old.clips != new.clips {
            self.clips_version += 1;
        }
        if old.lyrics != new.lyrics {
            self.lyrics_version += 1;
            self.update_song();
        }
        // A slider is saved when it is released.
        if !matches!(self.drag, Some(Drag::Track(_))) {
            self.settings.save();
        }
        self.next_frame = now;
    }

    pub fn quit(&mut self) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        unsafe {
            PostQuitMessage(0);
        }
    }
}

/// This scale, or the largest one that still has room for every page.
fn fitting(scale: f32, work: RECT) -> f32 {
    let across = (work.right - work.left) as f32 / W_PAGE_MAX;
    let down = (work.bottom - work.top) as f32 / (GAP + H_SETTINGS + GAP);
    scale.min(across).min(down).max(0.5)
}

/// Two equal surfaces with room for the largest island and its shadow.
fn create_surfaces(scale: f32) -> Option<(GdiTarget, GdiTarget)> {
    let max_w = ((W_PAGE_MAX + 40.0 + 2.0 * PAD) * scale).ceil() as i32 + 2;
    let max_h = ((GAP + H_SETTINGS + 16.0 + PAD) * scale).ceil() as i32 + 2;
    Some((GdiTarget::new(max_w, max_h)?, GdiTarget::new(max_w, max_h)?))
}

/// Frame time while the island opens, folds or changes page: the refresh rate
/// of the screen, but between 60 and 240 frames per second.
fn fast_frame_interval() -> Duration {
    Duration::from_secs_f64(1.0 / (system::screen_refresh_rate() as f64).clamp(60.0, 240.0))
}

fn today_from_systemtime(st: &SYSTEMTIME) -> (i32, u32, u32) {
    (st.wYear as i32, st.wMonth as u32, st.wDay as u32)
}
