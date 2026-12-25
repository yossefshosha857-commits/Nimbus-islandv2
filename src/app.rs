// Application state and behaviour. Everything here runs on the UI thread and
// must stay quick; slow Windows calls live in workers.rs.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetWindowLongPtrW, PostQuitMessage, SetWindowLongPtrW, GWL_EXSTYLE,
    WS_EX_TRANSPARENT,
};

use crate::clips::ClipInfo;
use crate::gfx::{ArtImages, GdiTarget, Picture};
use crate::lyrics::{Lyrics, Song};
use crate::text::Fonts;
use crate::theme::{theme_index, Palette, THEMES};
use crate::system::{self, BatteryInfo, Foreground, FpsStatus, MediaAction, MediaInfo, Notice};
use crate::util;
use crate::workers::{
    ArtUpdate, AudioCmd, ClipCmd, Event, GameCmd, GameStats, MediaCmd, NoticeCmd, Workers,
};
use crate::PAD;

pub const W_HOME: f32 = 384.0;
pub const H_HOME: f32 = 226.0;
pub const W_FOCUS: f32 = 384.0;
pub const H_FOCUS: f32 = 202.0;
pub const W_CAL: f32 = 336.0;
pub const H_CAL: f32 = 308.0;
pub const W_COLORS: f32 = 344.0;
pub const H_COLORS: f32 = 194.0;
pub const W_CLIPS: f32 = 384.0;
pub const H_CLIPS: f32 = 308.0;
pub const H_CLIPS_EMPTY: f32 = 184.0;
/// Entries of the clips page that are visible at once.
pub const CLIP_ROWS: usize = 5;
pub const W_LYRICS: f32 = 384.0;
pub const H_LYRICS: f32 = 300.0;
pub const H_LYRICS_EMPTY: f32 = 184.0;
/// Height of the lines on the lyrics page.
pub const LYRICS_VIEW: f32 = 234.0;
pub const H_COMPACT: f32 = 32.0;
/// The folded island while it shows a notification.
pub const H_NOTICE: f32 = 56.0;
/// The thin line shown over browser tabs.
pub const W_LINE: f32 = 96.0;
pub const H_LINE: f32 = 5.0;

pub const GAME_ENTER_MS: u64 = 400;
pub const GAME_EXIT_MS: u64 = 2000;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Panel {
    Home,
    Focus,
    Calendar,
    Colors,
    /// Copied texts, screenshots and files.
    Clips,
    Lyrics,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum CompactMode {
    /// A thin line that leaves browser tabs free.
    Line,
    Idle,
    Media,
    Timer,
    Game,
    Notice,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Hit {
    Prev,
    Play,
    Next,
    Mute,
    VolumeTrack,
    FocusLaunch,
    CalendarLaunch,
    ColorsLaunch,
    Back,
    Chip(u32),
    FocusStart,
    FocusReset,
    CalPrev,
    CalNext,
    CalToday,
    CalDay(i32, u32, u32),
    /// Index in `THEMES`.
    Color(usize),
    ClipsLaunch,
    /// Copy an entry again.
    Clip(u64),
    ClipDelete(u64),
    ClipsClear,
    ClipsNewer,
    ClipsOlder,
    LyricsLaunch,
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
    pub icon: Option<Picture>,
    pub until: Instant,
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
/// How long a notification is shown.
const NOTICE_TIME: Duration = Duration::from_millis(6000);
/// How long an entry says "Copied" after a click.
const COPIED_TIME: Duration = Duration::from_millis(1600);
/// Time for the second click that deletes everything.
const CLEAR_TIME: Duration = Duration::from_millis(3000);
/// How often things are checked when nothing is moving.
const CHECK: Duration = Duration::from_millis(250);
/// Time between frames of the equalizer.
const AMBIENT_MEDIA: Duration = Duration::from_millis(33);
/// The same while nothing on the island can change by itself.
const REST: Duration = Duration::from_millis(1000);
/// How often the window in front is looked up. Windows also reports a change
/// at once, so this only has to find windows that become fullscreen.
const WATCH: Duration = Duration::from_millis(350);
/// How long the name of a game is shown.
const GAME_INTRO: Duration = Duration::from_millis(3000);
/// How long the mouse rests on the pill before the island opens.
const OPEN_DELAY: Duration = Duration::from_millis(45);
/// The same for the thin line. Reaching for a tab must not open the island.
const LINE_OPEN_DELAY: Duration = Duration::from_millis(350);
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
    pub display_changed: bool,
    pub workers: Workers,
    pub fonts: Fonts,
    pub island_w: f32,
    pub island_h: f32,
    pub island_r: f32,
    /// Speed of the width, height and corner radius.
    pub shape_speed: [f32; 3],
    pub open_t: f32,
    pub panel_t: f32,
    /// Fades the gaming HUD or a notification in, 0 to 1.
    pub hud_t: f32,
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
    pub ignoring_mouse: bool,
    pub menu_open: bool,
    pub hits: Vec<(Hit, RectF)>,
    pub slider_rect: RectF,
    pub hover_hit: Option<Hit>,
    pub pressed: Option<Hit>,
    pub dragging_volume: bool,

    pub media: MediaInfo,
    pub media_received_at: Instant,
    pub art: Option<ArtImages>,
    pub art_version: u32,
    pub audio: AudioState,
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
    /// A browser is in front, so the folded island is a thin line.
    pub browser: bool,
    pub browser_left_at: Option<Instant>,

    pub notice: Option<ShownNotice>,
    /// Windows does not let programs read notifications.
    pub notices_blocked: bool,
    /// Newest first.
    pub clips: Vec<ClipInfo>,
    /// Goes up when anything on the clips page changes.
    pub clips_version: u32,
    /// Small pictures. An empty one is on its way or could not be made.
    pub clip_thumbs: HashMap<u64, Option<Picture>>,
    /// The first visible entry.
    pub clips_scroll: usize,
    wheel: i32,
    pub clip_copied: Option<(u64, Instant)>,
    /// A first click on "Clear" was made; the second one must come before this.
    pub clear_armed: Option<Instant>,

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

    pub gaming_enabled: bool,
    pub line_enabled: bool,
    pub notices_enabled: bool,
    pub clips_enabled: bool,
    pub lyrics_enabled: bool,
    /// Index in `THEMES`.
    pub theme: usize,
    pub palette: Palette,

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

/// Menu entries from here on choose a colour.
pub const MENU_COLOR: i32 = 100;

impl App {
    pub fn new(hwnd: HWND, scale: f32, work: RECT) -> Option<Self> {
        let (target, scene) = create_surfaces(scale)?;
        let fonts = Fonts::new();
        let now = Instant::now();
        let local = unsafe { GetLocalTime() };
        let (ty, tm, td) = today_from_systemtime(&local);
        let elevated = system::is_elevated();
        let settings = parse_settings(&std::fs::read_to_string(settings_path()).unwrap_or_default());
        let battery = system::sample_battery();
        let fps_pm_path = system::find_asset("bin/PresentMon.exe");

        Some(App {
            hwnd,
            scale,
            work,
            target,
            scene,
            scene_key: 0,
            overlay: Overlay::default(),
            origin_px: PAD * scale,
            display_changed: false,
            workers: Workers::start(hwnd, scale, settings.notices),
            fonts,
            island_w: W_LINE,
            island_h: H_LINE,
            island_r: 2.5,
            shape_speed: [0.0; 3],
            open_t: 0.0,
            panel_t: 1.0,
            hud_t: 1.0,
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
            ignoring_mouse: true,
            menu_open: false,
            hits: Vec::new(),
            slider_rect: RectF::new(0.0, 0.0, 1.0, 1.0),
            hover_hit: None,
            pressed: None,
            dragging_volume: false,
            media: MediaInfo::empty(),
            media_received_at: now,
            art: None,
            art_version: 0,
            audio: AudioState {
                ok: false,
                volume: 0.5,
                muted: false,
            },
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
            browser: false,
            browser_left_at: None,
            notice: None,
            notices_blocked: false,
            clips: Vec::new(),
            clips_version: 0,
            clip_thumbs: HashMap::new(),
            clips_scroll: 0,
            wheel: 0,
            clip_copied: None,
            clear_armed: None,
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
            gaming_enabled: settings.gaming,
            line_enabled: settings.line,
            notices_enabled: settings.notices,
            clips_enabled: settings.clips,
            lyrics_enabled: settings.lyrics,
            theme: settings.theme,
            palette: Palette::new(settings.theme),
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
        if self.notice.is_some() {
            return CompactMode::Notice;
        }
        if self.browser {
            return CompactMode::Line;
        }
        if self.timer.running || self.timer.remaining_ms < self.timer.total_ms {
            return CompactMode::Timer;
        }
        if self.media.has_session && self.media.playing {
            return CompactMode::Media;
        }
        CompactMode::Idle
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

    pub fn clock_strings(&self) -> (String, String) {
        let h = self.local.wHour as u32;
        let m = self.local.wMinute as u32;
        let h12 = match h % 12 {
            0 => 12,
            v => v,
        };
        let period = if h < 12 { "AM" } else { "PM" };
        (format!("{}:{:02}", h12, m), period.to_string())
    }

    pub fn date_line(&self) -> String {
        let wd = util::weekday(self.local_today().0, self.local_today().1, self.local_today().2);
        format!(
            "{}, {} {}",
            util::weekday_name(wd),
            util::month_name(self.local.wMonth as u32),
            self.local.wDay
        )
    }

    // ------------------------------------------------------------------
    // Panel / hover / expand state machine
    // ------------------------------------------------------------------

    fn set_panel(&mut self, name: Panel) {
        if name != self.panel {
            self.panel_t = 0.0;
        }
        self.panel = name;
        if name == Panel::Calendar {
            let (y, m, d) = self.local_today();
            self.calendar.view_year = y;
            self.calendar.view_month = m;
            self.calendar.selected_y = y;
            self.calendar.selected_m = m;
            self.calendar.selected_d = d;
        }
        if name == Panel::Clips {
            self.clips_scroll = 0;
            self.clear_armed = None;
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
    }

    fn expand_to(&mut self, name: Panel) {
        if self.hud.is_some() {
            return; // Nothing may cover a running game.
        }
        if !self.expanded {
            self.expanded = true;
            self.set_panel(name);
        } else if self.panel != name {
            self.set_panel(name);
        }
        self.next_frame = Instant::now();
    }

    fn collapse(&mut self) {
        if !self.expanded {
            return;
        }
        self.expanded = false;
        self.leave_at = None;
        self.hold_until = None;
        self.reset_panel_at = Some(Instant::now() + Duration::from_millis(300));
        self.next_frame = Instant::now();
    }

    fn schedule_collapse(&mut self, now: Instant) {
        if !self.expanded {
            return;
        }
        let base = match self.panel {
            Panel::Home => 90,
            _ => 140,
        };
        let hold = self
            .hold_until
            .map(|t| t.saturating_duration_since(now).as_millis() as u64)
            .unwrap_or(0);
        self.leave_at = Some(now + Duration::from_millis(base.max(hold)));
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
            if !self.expanded {
                self.enter_at = Some(now + if self.browser { LINE_OPEN_DELAY } else { OPEN_DELAY });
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

    /// Follow the mouse. Returns how soon to look again: often near the island,
    /// rarely when the mouse is somewhere else.
    fn poll_cursor(&mut self) -> Duration {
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
        let bottom = top + height * s + 4.0;
        let px = pt.x as f32;
        let py = pt.y as f32;
        // The thin line only reacts at the very edge of the screen.
        let line = !self.expanded && self.browser;
        let reach = if line { self.win_y as f32 + 3.0 * s } else { bottom };
        // A slider drag keeps the island open wherever the mouse goes.
        let inside = self.dragging_volume
            || (px >= left && px <= right && py >= top && py <= reach);
        self.set_hover(inside);
        if line && self.enter_at.is_some() && unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0 {
            // A click there is meant for the tab under the line.
            self.enter_at = None;
        }
        // Only catch the mouse while open and hovered; folded pill is click-through.
        self.set_ignore_mouse(!(inside && self.expanded));

        let near = 160.0 * s;
        if px >= left - near && px <= right + near && py <= bottom + near {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(50)
        }
    }

    // ------------------------------------------------------------------
    // Mouse input
    // ------------------------------------------------------------------

    pub fn to_logical(&self, lparam: LPARAM) -> (f32, f32) {
        let x = ((lparam.0 & 0xFFFF) as u16 as i16) as f32;
        let y = (((lparam.0 >> 16) & 0xFFFF) as u16 as i16) as f32;
        ((x - self.origin_px) / self.scale, y / self.scale)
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
        if self.dragging_volume {
            self.set_volume_from_x(x);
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
            return;
        }
        let (x, y) = self.to_logical(lparam);
        let Some(hit) = self.hit_at(x, y) else {
            return;
        };
        if hit == Hit::VolumeTrack {
            if self.audio.ok {
                self.dragging_volume = true;
                self.set_volume_from_x(x);
            }
            return;
        }
        self.pressed = Some(hit);
        self.next_frame = Instant::now();
    }

    pub fn on_mouse_up(&mut self, lparam: LPARAM) {
        if self.dragging_volume {
            self.end_volume_drag();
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

    /// The mouse wheel, 120 per notch.
    pub fn on_wheel(&mut self, delta: i32) {
        if self.expanded && self.panel == Panel::Lyrics {
            self.lyric_to = self.lyric_limit(self.lyric_to - delta as f32 * 0.6);
            self.lyric_browse = Some(Instant::now() + LYRICS_BROWSE);
            self.next_frame = Instant::now();
            return;
        }
        if !self.expanded || self.panel != Panel::Clips {
            return;
        }
        self.wheel += delta;
        let rows = self.wheel / 120;
        self.wheel -= rows * 120;
        self.scroll_clips(-rows as isize);
    }

    fn scroll_clips(&mut self, rows: isize) {
        let last = self.clips.len().saturating_sub(CLIP_ROWS);
        self.clips_scroll = self.clips_scroll.saturating_add_signed(rows).min(last);
        self.hover_hit = None;
        self.next_frame = Instant::now();
    }

    /// The button was released, or Windows took the mouse away.
    pub fn end_volume_drag(&mut self) {
        self.dragging_volume = false;
        self.pressed = None;
        self.next_frame = Instant::now();
        self.next_cursor = self.next_frame;
    }

    fn set_volume_from_x(&mut self, x: f32) {
        if !self.audio.ok {
            return;
        }
        let track = self.slider_rect;
        let vol = ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0);
        if vol == self.audio.volume {
            return;
        }
        self.audio.volume = vol;
        if vol > 0.0 {
            self.audio.muted = false;
        }
        self.workers.audio(AudioCmd::Volume(vol));
        self.next_frame = Instant::now();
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
            Hit::VolumeTrack => {}
            Hit::FocusLaunch => self.set_panel(Panel::Focus),
            Hit::CalendarLaunch => self.set_panel(Panel::Calendar),
            Hit::ColorsLaunch => self.set_panel(Panel::Colors),
            Hit::Color(index) => self.set_theme(index),
            Hit::ClipsLaunch => self.set_panel(Panel::Clips),
            Hit::LyricsLaunch => self.set_panel(Panel::Lyrics),
            Hit::Clip(id) => {
                self.workers.clips(ClipCmd::Copy(id));
                self.clip_copied = Some((id, now + COPIED_TIME));
            }
            Hit::ClipDelete(id) => {
                self.workers.clips(ClipCmd::Delete(id));
                self.clips.retain(|c| c.id != id);
                self.set_clips(None);
            }
            Hit::ClipsClear => {
                if self.clear_armed.take().is_some() {
                    self.workers.clips(ClipCmd::Clear);
                    self.set_clips(Some(Vec::new()));
                } else {
                    self.clear_armed = Some(now + CLEAR_TIME);
                }
            }
            Hit::ClipsNewer => self.scroll_clips(-(CLIP_ROWS as isize)),
            Hit::ClipsOlder => self.scroll_clips(CLIP_ROWS as isize),
            Hit::Back => self.set_panel(Panel::Home),
            Hit::Chip(minutes) => {
                if !self.timer.running && minutes != self.timer.minutes {
                    self.timer.minutes = minutes;
                    self.timer.total_ms = minutes as u64 * 60 * 1000;
                    self.timer.remaining_ms = self.timer.total_ms;
                    self.timer.done = false;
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
            Hit::CalPrev => {
                let (y, m) = util::shift_month(self.calendar.view_year, self.calendar.view_month, -1);
                self.calendar.view_year = y;
                self.calendar.view_month = m;
            }
            Hit::CalNext => {
                let (y, m) = util::shift_month(self.calendar.view_year, self.calendar.view_month, 1);
                self.calendar.view_year = y;
                self.calendar.view_month = m;
            }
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
                    self.media = info;
                    self.media_received_at = at;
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
                    self.update_song();
                }
                Event::Audio(Some((volume, muted))) => {
                    self.audio.ok = true;
                    // While dragging, the slider is ahead of these reports.
                    if !self.dragging_volume {
                        self.audio.volume = volume;
                        self.audio.muted = muted;
                    }
                }
                Event::Audio(None) => {
                    self.audio.ok = false;
                    self.audio.muted = true;
                }
                Event::Game(stats) => self.apply_game_stats(stats),
                Event::Notice(notice, icon) => self.show_notice(notice, icon, now),
                Event::NoticesBlocked(blocked) => self.notices_blocked = blocked,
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
            }
            self.next_frame = now;
        }
    }

    fn show_notice(&mut self, notice: Notice, icon: Option<Picture>, now: Instant) {
        // Like Windows, stay quiet over games, films and slides.
        let quiet = self.hud.is_some() || self.fullscreen || system::is_presenting();
        if self.notices_enabled && !quiet {
            self.notice = Some(ShownNotice { notice, icon, until: now + NOTICE_TIME });
            self.hud_t = 0.0;
        }
    }

    /// Show another list, or tidy up after the list was changed.
    fn set_clips(&mut self, list: Option<Vec<ClipInfo>>) {
        if let Some(list) = list {
            self.clips = list;
        }
        let clips = &self.clips;
        self.clip_thumbs.retain(|id, _| clips.iter().any(|c| c.id == *id));
        self.clips_version += 1;
        self.scroll_clips(0);
    }

    /// Windows reports that something was copied.
    pub fn on_clipboard_change(&mut self) {
        if self.clips_enabled {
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
        let song = Song::of(&self.media).filter(|_| self.lyrics_enabled);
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
            (self.lyric_rows, self.lyric_h) = crate::ui::lyric_rows(&mut self.fonts, self.scale, lyrics);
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
        self.local = unsafe { GetLocalTime() };
        let into_minute = self.local.wSecond as u64 * 1000 + self.local.wMilliseconds as u64;
        // The limit covers clock changes and waking from sleep.
        now + Duration::from_millis((60_010 - into_minute.min(60_000)).min(5000))
    }

    /// The resolution, the scaling or the taskbar changed.
    fn update_display(&mut self) {
        self.display_changed = false;
        self.work = crate::primary_work_area();
        self.fast_frame = fast_frame_interval();
        let scale = crate::window_scale(self.hwnd);
        if (scale - self.scale).abs() > 0.001 {
            if let Some((target, scene)) = create_surfaces(scale) {
                self.target = target;
                self.scene = scene;
                self.scale = scale;
                self.workers.rescale(scale);
                self.clip_thumbs.clear();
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
        self.watch_browser(now);
        let fullscreen = self
            .front
            .clone()
            .filter(|f| f.fullscreen && !system::is_desktop(f));
        self.fullscreen = fullscreen.is_some();
        if !self.gaming_enabled {
            self.pending_game = None;
            if self.hud.is_some() {
                self.exit_game();
            }
            return;
        }
        let candidate = fullscreen.filter(|f| !system::is_excluded_foreground(f));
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

    /// Turn into the thin line at once when a browser comes to the front, and
    /// back into the pill a moment after it is gone.
    fn watch_browser(&mut self, now: Instant) {
        let front = self.front.as_ref();
        if front.is_some_and(|f| f.pid == std::process::id()) {
            return; // Our own menu is open.
        }
        if self.line_enabled && front.is_some_and(|f| f.primary && system::is_browser(f)) {
            self.browser_left_at = None;
            if !self.browser {
                self.browser = true;
                self.next_frame = now;
            }
        } else if self.browser && self.browser_left_at.is_none() {
            self.browser_left_at = Some(now + LINE_LEAVE_DELAY);
        }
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
        self.dragging_volume = false;
        self.pressed = None;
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
                    self.notice = None;
                    self.expand_to(Panel::Home);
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
        if self.clear_armed.is_some_and(|t| now >= t) {
            self.clear_armed = None;
            self.next_frame = now;
        }
        if self.browser_left_at.is_some_and(|t| now >= t) {
            self.browser_left_at = None;
            self.browser = false;
            self.next_frame = now;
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
        let (tw, th, tr) = if self.expanded {
            match self.panel {
                Panel::Home => (W_HOME, H_HOME, 28.0),
                Panel::Focus => (W_FOCUS, H_FOCUS, 28.0),
                Panel::Calendar => (W_CAL, H_CAL, 28.0),
                Panel::Colors => (W_COLORS, H_COLORS, 28.0),
                Panel::Clips if self.clips.is_empty() => (W_CLIPS, H_CLIPS_EMPTY, 28.0),
                Panel::Clips => (W_CLIPS, H_CLIPS, 28.0),
                Panel::Lyrics if self.lyric_rows.is_empty() => (W_LYRICS, H_LYRICS_EMPTY, 28.0),
                Panel::Lyrics => (W_LYRICS, H_LYRICS, 28.0),
            }
        } else {
            let w = crate::ui::compact_target_width(self, mode);
            match mode {
                CompactMode::Line => (w, H_LINE, 2.5),
                CompactMode::Notice => (w, H_NOTICE, 21.0),
                _ => (w, H_COMPACT, 15.0),
            }
        };
        // Opening is springy. Folding is faster and does not bounce.
        let (freq, damping, fade) = if self.expanded { (20.0, 0.86, 17.0) } else { (32.0, 1.0, 34.0) };
        let mut shape_moving = false;
        let shape = [
            (&mut self.island_w, tw),
            (&mut self.island_h, th),
            (&mut self.island_r, tr),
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
        self.panel_t = (self.panel_t + dt / 0.24).min(1.0);
        self.hud_t = (self.hud_t + dt / 0.24).min(1.0);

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
            || self.panel_t < 1.0
            || self.hud_t < 1.0
            || self.lyric_y != self.lyric_to;
        if moving {
            return Some(self.fast_frame);
        }
        // A new line on the pill fades in along with the equalizer.
        (self.lyric_t < 1.0 && self.lyrics_visible()).then_some(AMBIENT_MEDIA)
    }

    /// Time between frames of the equalizer, the only part that moves all the
    /// time, or None when it is not shown. It rests while an app is fullscreen,
    /// so games and films are not slowed.
    fn ambient_interval(&self) -> Option<Duration> {
        let shown = !self.expanded && !self.fullscreen && self.compact_mode() == CompactMode::Media;
        shown.then_some(AMBIENT_MEDIA)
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
            // The context menu needs the mouse and must stay above the island.
            self.next_cursor = now
                + if self.menu_open {
                    CHECK
                } else {
                    self.poll_cursor()
                };
        }
        if now >= self.next_clock {
            self.next_clock = self.update_clock(now);
            self.next_frame = now;
        }
        if now >= self.next_battery {
            self.next_battery = now + Duration::from_secs(5);
            self.battery = system::sample_battery();
        }
        if now >= self.next_topmost {
            self.next_topmost = now + Duration::from_millis(1000);
            if !self.menu_open {
                self.reinforce_overlay();
            }
        }
        if now >= self.next_gamewatch {
            self.poll_foreground_and_games(now);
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
        let page = [self.enter_at, self.leave_at, self.reset_panel_at, self.browser_left_at];
        let shown = [intro_end, timer_end, notice_end, copied_end, self.clear_armed];
        for at in page.into_iter().chain(shown).flatten() {
            wake = wake.min(at);
        }
        wake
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
        let step = self.update_animation(dt.clamp(0.001, 0.05));
        self.moving = step.is_some();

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
    // Menu commands / quit
    // ------------------------------------------------------------------

    pub fn on_menu_command(&mut self, id: i32) {
        match id {
            1 => {
                self.gaming_enabled = !self.gaming_enabled;
                self.save_settings();
                if !self.gaming_enabled {
                    self.pending_game = None;
                    if self.hud.is_some() {
                        self.exit_game();
                    }
                }
            }
            2 => {
                if system::relaunch_as_admin() {
                    self.quit();
                }
            }
            3 => {
                let enable = !system::auto_launch_enabled();
                let _ = system::set_auto_launch(enable);
            }
            4 => {
                if let Some(dir) = system::app_dir() {
                    let _ = system::open_folder(&dir);
                }
            }
            5 => self.quit(),
            6 => {
                self.line_enabled = !self.line_enabled;
                self.save_settings();
                self.next_gamewatch = Instant::now();
            }
            7 if self.notices_blocked && self.notices_enabled => system::open_notification_settings(),
            7 => {
                self.notices_enabled = !self.notices_enabled;
                self.notice = None;
                self.workers.notices(NoticeCmd::Enable(self.notices_enabled));
                self.save_settings();
            }
            8 => {
                self.clips_enabled = !self.clips_enabled;
                self.clips_version += 1;
                self.save_settings();
            }
            9 => {
                self.lyrics_enabled = !self.lyrics_enabled;
                self.lyrics_version += 1;
                self.save_settings();
                self.update_song();
            }
            _ if id >= MENU_COLOR => self.set_theme((id - MENU_COLOR) as usize),
            _ => {}
        }
        self.next_frame = Instant::now();
    }

    pub fn set_theme(&mut self, index: usize) {
        if index < THEMES.len() && index != self.theme {
            self.theme = index;
            self.palette = Palette::new(index);
            self.save_settings();
            self.next_frame = Instant::now();
        }
    }

    fn save_settings(&self) {
        if let Some(dir) = settings_path().parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let settings = Settings {
            gaming: self.gaming_enabled,
            line: self.line_enabled,
            notices: self.notices_enabled,
            clips: self.clips_enabled,
            lyrics: self.lyrics_enabled,
            theme: self.theme,
        };
        let _ = std::fs::write(settings_path(), settings_text(&settings));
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

/// Two equal surfaces with room for the largest island and its shadow.
fn create_surfaces(scale: f32) -> Option<(GdiTarget, GdiTarget)> {
    // The gaming HUD with a long name is the widest folded pill.
    let max_w = ((W_HOME + 40.0 + 2.0 * PAD) * scale).ceil() as i32 + 2;
    let max_h = ((H_CAL + 16.0 + PAD) * scale).ceil() as i32 + 2;
    Some((GdiTarget::new(max_w, max_h)?, GdiTarget::new(max_w, max_h)?))
}

/// Frame time while the island opens, folds or changes page: the refresh rate
/// of the screen, but between 60 and 120 frames per second.
fn fast_frame_interval() -> Duration {
    Duration::from_secs_f64(1.0 / (system::screen_refresh_rate() as f64).clamp(60.0, 120.0))
}

fn today_from_systemtime(st: &SYSTEMTIME) -> (i32, u32, u32) {
    (st.wYear as i32, st.wMonth as u32, st.wDay as u32)
}

const SETTINGS_DIR: &str = "NimbusIsland";

fn settings_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join(SETTINGS_DIR).join("settings.txt")
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Settings {
    gaming: bool,
    line: bool,
    notices: bool,
    clips: bool,
    lyrics: bool,
    theme: usize,
}

/// Everything is on unless switched off.
fn parse_settings(text: &str) -> Settings {
    let value = |name: &str| {
        text.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == name).then(|| value.trim())
        })
    };
    let on = |name| !value(name).is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false"));
    Settings {
        gaming: on("gaming"),
        line: on("browser_line"),
        notices: on("notifications"),
        clips: on("clips"),
        lyrics: on("lyrics"),
        theme: value("color").and_then(theme_index).unwrap_or(0),
    }
}

fn settings_text(s: &Settings) -> String {
    format!(
        "gaming={}\nbrowser_line={}\nnotifications={}\nclips={}\nlyrics={}\ncolor={}\n",
        s.gaming as u8,
        s.line as u8,
        s.notices as u8,
        s.clips as u8,
        s.lyrics as u8,
        THEMES[s.theme].name.to_lowercase()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let defaults = Settings { gaming: true, line: true, notices: true, clips: true, lyrics: true, theme: 0 };
        assert_eq!(parse_settings(""), defaults);
        assert_eq!(parse_settings("color=unknown"), defaults);
        let old = parse_settings("gaming=0\nbrowser_line=1\n");
        assert_eq!(old, Settings { gaming: false, ..defaults }, "file of the previous version");
        for bits in 0..32 {
            let [gaming, line, notices, clips, lyrics] = [1, 2, 4, 8, 16].map(|b| bits & b != 0);
            for theme in 0..THEMES.len() {
                let s = Settings { gaming, line, notices, clips, lyrics, theme };
                assert_eq!(parse_settings(&settings_text(&s)), s);
            }
        }
    }
}
