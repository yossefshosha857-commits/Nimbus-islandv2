// The control centre: pieces of glass that float in the corner of the screen, with
// nothing behind them. It is a window of its own. The space between the pieces does
// not belong to it, so a click there reaches what lies below.
//
// The glass shows one picture of the screen, taken just before it opens. It closes as
// soon as something else is clicked, so the picture never has to follow anything.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, SRCCOPY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, SetWindowPos, SW_HIDE, WDA_EXCLUDEFROMCAPTURE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, WINDOW_EX_STYLE, WS_EX_NOACTIVATE,
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, LoadCursorW, RegisterClassExW, ShowWindow,
    UpdateLayeredWindow, IDC_ARROW, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::{App, Hit, Panel, FOCUS_LENGTHS};
use crate::day;
use crate::gfx::{strongest, Align, Canvas, GdiTarget};
use crate::glass::{brightness, Backdrop};
use crate::orders;
use crate::pages::program_name;
use crate::settings::{Key, Language, Switch};
use crate::system::SoundKind;
use crate::theme::{mix, on, Body, Decor, Look};
use crate::util::{approach, argb, ease_out, fade, lerp, rgb};
use crate::widgets::icon;
use crate::workers::{PlayerCmd, RadioCmd};
use crate::{system, voice};

/// How often the radios are looked at while it is open.
const REFRESH: Duration = Duration::from_secs(4);

// ---------------------------------------------------------------------------
// The pieces and their order
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Piece {
    Song,
    Wifi,
    Silent,
    Bluetooth,
    Mic,
    Lock,
    Shot,
    Power,
    Project,
    Flight,
    Dark,
    Light,
    Sound,
    Gaming,
    Calculator,
    Tasks,
    Island,
    Weather,
    Prayer,
    Heat,
    Net,
    Timer,
    Modes,
    /// The screen stays on.
    Awake,
    /// The screen with the large clock.
    Rest,
    /// A program from the page of the programs.
    App(u64),
}

impl Piece {
    /// Those that are there from the start.
    const USUAL: [Piece; 21] = {
        use Piece::*;
        [Song, Wifi, Silent, Bluetooth, Mic, Lock, Shot, Power, Project, Flight, Dark, Light, Sound, Weather, Prayer, Gaming, Modes, Timer, Awake, Rest, Island]
    };
    const MORE: [Piece; 4] = [Piece::Heat, Piece::Net, Piece::Calculator, Piece::Tasks];

    fn all() -> impl Iterator<Item = Piece> {
        Piece::USUAL.into_iter().chain(Piece::MORE)
    }

    /// Its name in the file with the settings.
    fn id(self) -> String {
        use Piece::*;
        let id = match self {
            App(id) => return format!("app:{id:x}"),
            Weather => "weather",
            Prayer => "prayer",
            Heat => "heat",
            Net => "net",
            Timer => "timer",
            Modes => "modes",
            Awake => "awake",
            Rest => "rest",
            Song => "song",
            Wifi => "wifi",
            Silent => "silent",
            Bluetooth => "bluetooth",
            Mic => "mic",
            Lock => "lock",
            Shot => "screenshot",
            Power => "power",
            Project => "project",
            Flight => "flight",
            Dark => "dark",
            Light => "light",
            Sound => "sound",
            Gaming => "gaming",
            Calculator => "calculator",
            Tasks => "tasks",
            Island => "settings",
        };
        id.into()
    }

    fn from_id(id: &str) -> Option<Piece> {
        match id.strip_prefix("app:") {
            Some(number) => u64::from_str_radix(number, 16).ok().map(Piece::App),
            None => Piece::all().find(|p| p.id() == id),
        }
    }

    fn name(self, l: Language) -> &'static str {
        use Piece::*;
        match self {
            Song => l.t("Song", "الأغنية"),
            Wifi => l.t("Wi-Fi", "الواي فاي"),
            Silent => l.t("Silent", "صامت"),
            Bluetooth => l.t("Bluetooth", "البلوتوث"),
            Mic => l.t("Microphone", "المايك"),
            Lock => l.t("Lock the PC", "قفل الشاشة"),
            Shot => l.t("Screenshot", "لقطة شاشة"),
            Power => l.t("Power", "الطاقة"),
            Project => l.t("Second screen", "شاشة ثانية"),
            Flight => l.t("Flight mode", "وضع الطيران"),
            Dark => l.t("Dark mode", "الوضع الداكن"),
            Light => l.t("Brightness", "الإضاءة"),
            Sound => l.t("Sound", "الصوت"),
            Gaming => l.t("Gaming mode", "وضع الألعاب"),
            Calculator => l.t("Calculator", "الآلة الحاسبة"),
            Tasks => l.t("Task Manager", "مدير المهام"),
            Weather => l.t("Weather", "الطقس"),
            Prayer => l.t("Prayer", "الصلاة"),
            Heat => l.t("Heat", "الحرارة"),
            Net => l.t("Internet", "الإنترنت"),
            Timer => l.t("Timer", "المؤقّت"),
            Modes => l.t("Modes", "الأوضاع"),
            Awake => l.t("Screen stays on", "الشاشة لا تنطفئ"),
            Rest => l.t("Rest", "راحة"),
            App(_) => l.t("Program", "برنامج"),
            Island => l.t("Island settings", "إعدادات الجزيرة"),
        }
    }

    /// Columns and rows.
    fn size(self) -> (usize, usize) {
        match self {
            Piece::Song => (2, 2),
            Piece::Wifi | Piece::Silent | Piece::Weather | Piece::Prayer | Piece::Heat | Piece::Net => (2, 1),
            Piece::Light | Piece::Sound => (4, 1),
            _ => (1, 1),
        }
    }

    /// There is more to see when it is held.
    fn has_more(self) -> bool {
        matches!(self, Piece::Wifi | Piece::Bluetooth | Piece::Sound | Piece::Mic | Piece::Power | Piece::Timer | Piece::Modes)
    }
}

/// The pieces that are shown, in the order of the user.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Pieces([Option<Piece>; MOST_PIECES]);

const MOST_PIECES: usize = 40;

impl Pieces {
    fn of(pieces: &[Piece]) -> Pieces {
        let mut all = [None; MOST_PIECES];
        all.iter_mut().zip(pieces).for_each(|(place, piece)| *place = Some(*piece));
        Pieces(all)
    }

    fn list(self) -> Vec<Piece> {
        self.0.into_iter().flatten().collect()
    }

    /// Take a piece away or bring it back at the end. The last one stays.
    fn turned(self, piece: Piece) -> Pieces {
        let mut list = self.list();
        match list.iter().position(|p| *p == piece) {
            Some(_) if list.len() == 1 => {}
            Some(at) => drop(list.remove(at)),
            None => list.push(piece),
        }
        Pieces::of(&list)
    }

    /// Give a piece the place of another one.
    fn moved(self, piece: Piece, to: Piece) -> Pieces {
        let mut list = self.list();
        let place = |p| list.iter().position(|x| *x == p);
        if let (Some(from), Some(to)) = (place(piece), place(to)) {
            list.remove(from);
            list.insert(to, piece);
        }
        Pieces::of(&list)
    }

    pub fn parse(text: Option<&str>) -> Pieces {
        let mut list = Vec::new();
        for id in text.unwrap_or_default().split(',') {
            if let Some(piece) = Piece::from_id(id.trim()).filter(|p| !list.contains(p)) {
                list.push(piece);
            }
        }
        Pieces::of(if list.is_empty() { &Piece::USUAL } else { &list })
    }

    pub fn text(self) -> String {
        self.list().into_iter().map(Piece::id).collect::<Vec<_>>().join(",")
    }
}

const COLUMNS: usize = 4;

/// Every piece goes to the first free place, as words do on a page.
fn lay_out(pieces: &[Piece]) -> (Vec<(usize, usize)>, usize) {
    let mut taken: Vec<[bool; COLUMNS]> = Vec::new();
    let mut places = Vec::new();
    for piece in pieces {
        let (w, h) = piece.size();
        let mut at = 0;
        let (col, row) = loop {
            let (row, col) = (at / COLUMNS, at % COLUMNS);
            taken.resize(taken.len().max(row + h), [false; COLUMNS]);
            if col + w <= COLUMNS && taken[row..row + h].iter().all(|line| !line[col..col + w].contains(&true)) {
                break (col, row);
            }
            at += 1;
        };
        taken[row..row + h].iter_mut().for_each(|line| line[col..col + w].fill(true));
        places.push((col, row));
    }
    (places, taken.iter().filter(|line| line.contains(&true)).count())
}

// ---------------------------------------------------------------------------
// The window
// ---------------------------------------------------------------------------

/// One small piece and the space between two.
const UNIT: f32 = 62.0;
const GAP: f32 = 12.0;
const STEP: f32 = UNIT + GAP;
const WIDE: f32 = COLUMNS as f32 * STEP - GAP;
/// Room for the shadow, which is also the distance to the edge of the screen.
const PAD: f32 = 16.0;
/// The parts below the pieces while they are arranged.
const COLOURS_H: f32 = 40.0;
const PILL_H: f32 = 32.0;
const EDIT_H: f32 = STEP + COLOURS_H + GAP + PILL_H;
/// More rows of pieces do not fit on a usual screen.
const ROWS: usize = 10;
/// Beside the pieces there is room for a sheet of the same width.
const SIDE: f32 = WIDE + 18.0;
/// A sheet: its heading and its rows.
const HEAD_H: f32 = 46.0;
const ROW_H: f32 = 44.0;
/// This long a piece is held until it shows more.
const HOLD: Duration = Duration::from_millis(380);

const APPEARS: f32 = 0.30;
/// Every piece comes a moment after the one before.
const AFTER: f32 = 0.018;
const FADES: Duration = Duration::from_millis(150);

/// The colour of the glass, and of what is switched on.
const TINTS: [(u32, u32); 9] = [
    (rgb(250, 250, 253), rgb(10, 122, 255)),
    (rgb(30, 30, 36), rgb(64, 156, 255)),
    (rgb(206, 228, 255), rgb(0, 104, 222)),
    (rgb(206, 243, 224), rgb(18, 148, 92)),
    (rgb(226, 214, 255), rgb(118, 74, 226)),
    (rgb(255, 214, 230), rgb(222, 50, 122)),
    (rgb(255, 226, 200), rgb(222, 104, 14)),
    (rgb(255, 212, 208), rgb(212, 48, 44)),
    (rgb(20, 44, 78), rgb(80, 178, 255)),
];
/// One more takes its colour from the song, or from what lies behind.
pub const COLOURS: u8 = TINTS.len() as u8 + 1;
pub const OWN_COLOUR: u8 = TINTS.len() as u8;
const WHITE: u32 = rgb(255, 255, 255);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Piece(Piece),
    /// The minus or the plus on a piece.
    Badge(Piece),
    Prev,
    Play,
    Next,
    Mute(Piece),
    Track(Piece),
    /// The arrow on a piece.
    More(Piece),
    /// A line on the sheet, and the volume of one program.
    Row(usize),
    Loud(usize),
    /// To the page where programs are added.
    Programs,
    /// Glass without a button.
    Nothing,
    Clear,
    Colour(u8),
    Edit,
    Usual,
    Done,
}

struct Cell {
    piece: Piece,
    /// Where it is now, and where it glides to.
    x: f32,
    y: f32,
    to: (f32, f32),
    /// How far its colour has turned to "on".
    lit: f32,
}

/// What the sheet beside the pieces shows.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    /// The pieces that can be added.
    Add,
    More(Piece),
}

/// A line on the sheet.
struct Line {
    sign: char,
    name: String,
    on: bool,
    /// The volume of a program.
    loud: Option<f32>,
}

/// What the island knows about the radios, and the window while it is open.
#[derive(Default)]
pub struct Control {
    /// None: there is no such radio on this computer.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    /// What flight mode has switched off.
    before: (bool, bool),
    dark: bool,
    pub awake: bool,
    /// The programs with a sound, and how loud each one is.
    pub mixer: Vec<(String, f32)>,
    next_radio: Option<Instant>,
    pub center: Option<Box<Center>>,
    /// The bar at the upper right.
    pub bar: Option<Bar>,
    /// The Dock at the bottom of the screen.
    pub dock: Option<Box<crate::dock::Dock>>,
    /// The apps that are installed were asked for the Dock.
    pub dock_asked: bool,
    pub dock_edge: bool,
    pub dock_revealed: bool,
    pub minimize: crate::minimize::Motion,
    /// Alt+C belongs to it. A game keeps all of its keys.
    has_key: bool,
}

/// What stands at the upper right of the screen, as on a Mac.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Silent,
    Net,
    Sound,
    Search,
    Center,
    Rest,
    Clock,
}

/// How much room there is for the bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Room {
    /// The desktop is free there: every sign and the clock.
    All,
    /// A window comes close, but the corner is free: only a small pill, which opens the
    /// center.
    Corner,
    /// A window reaches into the corner: the pill stands beside its buttons.
    Window,
    /// The buttons of a window would be covered.
    Nothing,
}

impl Room {
    fn find(work: RECT, scale: f32) -> Room {
        // Just below the bar, because it covers what is behind it.
        let y = work.top + ((BAR_H + BAR_PAD * 2.0) * scale).ceil() as i32 + 1;
        let free = |x: i32| system::is_wallpaper(POINT { x, y });
        if !free(work.right - 2) {
            return Room::Window;
        }
        let is_free = |long: f32| {
            let wide = (long * scale) as i32;
            (0..=wide / 24).all(|i| free(work.right - 2 - i * 24)) && free(work.right - wide)
        };
        match () {
            _ if is_free(BAR_MOST + BAR_PAD * 2.0) => Room::All,
            _ if is_free(PILL_W + BAR_PAD * 2.0) => Room::Corner,
            _ => Room::Nothing,
        }
    }
}

/// The signs and the clock over the free desktop, or only a small pill.
pub struct Bar {
    pub hwnd: HWND,
    pub target: GdiTarget,
    /// Left and top on the screen, and the scale it was made for.
    pub at: (i32, i32),
    /// Its width in pixels.
    pub wide: i32,
    scale: f32,
    pub room: Room,
    /// What lies behind is bright, and the minute in which it was looked at.
    bright: bool,
    looked: Option<u16>,
    /// Every item with its left and right side.
    pub items: Vec<(Item, f32, f32)>,
    hover: Option<Item>,
    pressed: Option<Item>,
    /// The center was there when the button of the mouse went down, and with this sheet.
    was: Option<Option<Side>>,
    drawn: Option<u64>,
}

const BAR_H: f32 = 24.0;
const BAR_MOST: f32 = 369.0;
const ITEM_W: f32 = 29.0;
const PILL_W: f32 = 38.0;
/// Its distance to the edge of the screen.
const BAR_PAD: f32 = 7.0;
/// The three buttons of a window and the one that browsers have beside them stay free.
const WINDOW_BUTTONS: f32 = 176.0;
/// The button of the mouse is looked at more often than this.
const SAME_CLICK: Duration = Duration::from_millis(80);
/// The bar and the center are larger than what is on the island.
const LARGER: f32 = 1.15;

pub struct Center {
    pub hwnd: HWND,
    pub target: GdiTarget,
    pub back: Option<Backdrop>,
    /// Left, top, width and height on the screen, in pixels.
    pub place: (i32, i32, i32, i32),
    scale: f32,
    cells: Vec<Cell>,
    rows: usize,
    pub acts: Vec<(Act, [f32; 4])>,
    pub hover: Option<Act>,
    pub pressed: Option<Act>,
    pressed_at: Instant,
    /// The sheet, the one that was open last, and how far it is open.
    pub side: Option<Side>,
    last_side: Side,
    side_t: f32,
    /// The strongest colour behind it.
    tone: Option<u32>,
    /// The glass and the accent: from where, to where and how far.
    colours: [(u32, u32); 2],
    colour_t: f32,
    /// Where on the piece the mouse holds it, and where the mouse is.
    held: Option<(Piece, f32, f32)>,
    /// The piece below the held one. They change places once, not with every move.
    below: Option<Piece>,
    mouse: (f32, f32),
    pub editing: bool,
    edit_t: f32,
    opened: Instant,
    pub closing: Option<Instant>,
    last: Instant,
    resting: bool,
    dirty: bool,
    key: u64,
}

impl Center {
    fn new(app: &App) -> Option<Box<Center>> {
        const CLASS: PCWSTR = w!("NimbusControlCenter");
        let work = app.work;
        let most = ROWS as f32 * STEP + EDIT_H + PAD * 2.0;
        // The bar stays free above it.
        let scale = app.scale * LARGER;
        let below = if app.control.bar.is_some() { ((BAR_H + BAR_PAD) * scale) as i32 } else { 0 };
        let work = RECT { top: work.top + below, ..work };
        let scale = scale.min((work.bottom - work.top) as f32 / most);
        let (w, h) = (((SIDE + WIDE + PAD * 2.0) * scale).ceil() as i32, (most * scale).floor() as i32);
        let (x, y) = (work.right - w, work.top);
        let mut target = GdiTarget::new(w, h)?;
        let (back, tone) = picture(&mut target, x, y, w, h, scale);
        let hwnd = own_window(CLASS, wndproc, WINDOW_EX_STYLE(0), (x, y, w, h))?;
        let now = Instant::now();
        let mut center = Box::new(Center {
            hwnd,
            target,
            back,
            place: (x, y, w, h),
            scale,
            cells: Vec::new(),
            rows: 0,
            acts: Vec::new(),
            hover: None,
            pressed: None,
            pressed_at: now,
            side: None,
            last_side: Side::Add,
            side_t: 0.0,
            tone,
            colours: [TINTS[1]; 2],
            colour_t: 1.0,
            held: None,
            below: None,
            mouse: (0.0, 0.0),
            editing: false,
            edit_t: 0.0,

            opened: now,
            closing: None,
            last: now,
            resting: false,
            dirty: true,
            key: 0,
        });
        center.colours = [center.wanted_colours(app); 2];
        center.arrange(app);
        center.cells.iter_mut().for_each(|cell| cell.lit = lit(app, cell.piece) as u8 as f32);
        Some(center)
    }

    /// Give every piece its place. Those that are there already glide to it.
    fn arrange(&mut self, app: &App) {
        let list = shown(app);
        let (places, rows) = lay_out(&list);
        self.rows = rows;
        let mut old = std::mem::take(&mut self.cells);
        self.cells = list.iter().zip(places).map(|(piece, (col, row))| {
            let to = (col as f32 * STEP, row as f32 * STEP);
            let before = old.iter().position(|cell| cell.piece == *piece).map(|at| old.swap_remove(at));
            match before {
                Some(cell) => Cell { to, ..cell },
                None => Cell { piece: *piece, x: to.0, y: to.1, to, lit: 0.0 },
            }
        }).collect();
        self.dirty = true;
    }

    /// Move everything on by one step. False when all is at rest.
    fn step(&mut self, app: &App, now: Instant) -> bool {
        let dt = if self.resting { 0.008 } else { now.duration_since(self.last).as_secs_f32().clamp(0.001, 0.05) };
        self.last = now;
        if let Some(side) = self.side {
            self.last_side = side;
        }
        let wanted = self.wanted_colours(app);
        if wanted != self.colours[1] {
            (self.colours, self.colour_t) = ([self.colours_now(), wanted], 0.0);
        }
        let mut moves = self.closing.is_some() || self.age(now) < APPEARS + AFTER * self.cells.len() as f32;
        let mut glide = |value: &mut f32, to: f32, speed: f32, near: f32| {
            if (*value - to).abs() > near {
                *value = approach(*value, to, dt, speed);
                moves = true;
            } else {
                *value = to;
            }
        };
        for cell in &mut self.cells {
            glide(&mut cell.x, cell.to.0, 16.0, 0.3);
            glide(&mut cell.y, cell.to.1, 16.0, 0.3);
            glide(&mut cell.lit, lit(app, cell.piece) as u8 as f32, 18.0, 0.01);
        }
        glide(&mut self.edit_t, self.editing as u8 as f32, 14.0, 0.01);
        glide(&mut self.side_t, self.side.is_some() as u8 as f32, 16.0, 0.01);
        glide(&mut self.colour_t, 1.0, 6.0, 0.01);
        self.resting = !moves;
        moves
    }

    fn wanted_colours(&self, app: &App) -> (u32, u32) {
        if let Some(chosen) = TINTS.get(app.settings.piece_tint as usize) {
            return *chosen;
        }
        let song = app.art.as_ref().filter(|_| app.media.has_session && app.media.playing).and_then(|art| art.tone);
        song.or(self.tone).map_or(TINTS[1], |tone| (mix(rgb(22, 22, 28), tone, 0.24), lively(tone)))
    }

    fn colours_now(&self) -> (u32, u32) {
        let ([from, to], t) = (self.colours, self.colour_t);
        (mix(from.0, to.0, t), mix(from.1, to.1, t))
    }

    fn age(&self, now: Instant) -> f32 {
        now.duration_since(self.opened).as_secs_f32()
    }

    /// From a place in the window to one between the pieces.
    fn inside(&self, x: i32, y: i32, rtl: bool) -> (f32, f32) {
        let (x, y) = (x as f32 / self.scale - PAD - SIDE, y as f32 / self.scale - PAD);
        (if rtl { WIDE - x } else { x }, y)
    }

    /// Let it fade. A picture of the screen that is taken meanwhile shows what is behind
    /// it, and not its half faded glass.
    fn close(&mut self) {
        if self.closing.is_none() {
            self.closing = Some(Instant::now());
            let _ = unsafe { SetWindowDisplayAffinity(self.hwnd, WDA_EXCLUDEFROMCAPTURE) };
        }
    }

    fn act_at(&self, x: f32, y: f32) -> Option<Act> {
        let on = |[ax, ay, w, h]: [f32; 4]| x >= ax && x < ax + w && y >= ay && y < ay + h;
        self.acts.iter().rev().find(|(_, area)| on(*area)).map(|(act, _)| *act)
    }

    // ------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------

    /// Its pieces and the sheet for them, on one picture.
    pub fn paint(&mut self, app: &mut App, now: Instant) {
        let lines = match self.last_side {
            Side::More(piece) => lines_of(app, piece),
            Side::Add => Vec::new(),
        };
        self.dirty = false;
        self.acts.clear();
        let (x, y, w, h) = self.place;
        self.target.clear(w, h);
        self.target.set_transform(self.scale, 0.0, 0.0);
        let mut c = self.target.canvas(&mut app.fonts, PAD + SIDE);
        c.mirror = app.settings.language.rtl().then_some(WIDE);

        let (tint, accent) = self.colours_now();
        let clear = app.settings.piece_clear as f32 / 100.0;
        let (dark, bright) = (lerp(0.92, 0.18, clear), lerp(0.86, 0.12, clear));
        let light = on(tint) != on(0);
        let look = Look {
            body: Body::Glass { tint, dark, bright, alone: 0.86 },
            line: argb(if light { 220 } else { 110 }, 255, 255, 255),
            line_w: 1.0,
            corner: 100.0,
            text: WHITE,
            light,
            mono: false,
            decor: Decor::None,
            accent,
        };
        // Very clear glass takes the colour of what is behind it, and the text follows.
        let ink = on(match &self.back {
            Some(back) => mix(back.average(), tint, (dark + bright) / 2.0),
            None => tint,
        });
        let mut pen = Pen { c, look, ink, accent, back: self.back.as_ref().map(|b| (b, x, y)), flat: false };

        let (l, age) = (app.settings.language, self.age(now));
        let gone = self.closing.map_or(1.0, |at| 1.0 - (now.duration_since(at).as_secs_f32() / FADES.as_secs_f32()).min(1.0));
        let held = self.held.map(|(piece, ..)| piece);
        let mut order: Vec<usize> = (0..self.cells.len()).collect();
        order.sort_by_key(|i| Some(self.cells[*i].piece) == held);
        for i in order {
            let cell = &self.cells[i];
            let come = ease_out((age - i as f32 * AFTER) / APPEARS);
            pen.c.alpha = come * gone;
            pen.c.oy = PAD - (1.0 - come) * 16.0;
            let (cols, rows) = cell.piece.size();
            let (mut w, mut h) = (cols as f32 * STEP - GAP, rows as f32 * STEP - GAP);
            let (mut x, mut y) = match self.held {
                Some((piece, dx, dy)) if piece == cell.piece => (self.mouse.0 - dx, self.mouse.1 - dy),
                _ => (cell.x, cell.y),
            };
            let area = [x, y, w, h];
            let whole = Act::Piece(cell.piece);
            if !self.editing && self.pressed == Some(whole) {
                (x, y, w, h) = (x + 2.0, y + 2.0, w - 4.0, h - 4.0);
            }
            let over = self.hover == Some(whole) && !self.editing;
            pen.glass(x, y, w, h, if matches!(cell.piece, Piece::Song | Piece::Light | Piece::Sound) { 22.0 } else { h / 2.0 }, over);
            self.acts.push((whole, area));
            let parts = match cell.piece {
                Piece::Song => pen.song(app, x, y, w, self.hover),
                piece if piece.size() == (2, 1) => pen.pill(app, piece, cell.lit, x, y, w, h),
                Piece::Light => pen.slider(app, cell.piece, app.light, icon::SUN, x, y, w),
                Piece::Sound => {
                    let volume = app.audio.ok.then_some(app.audio.volume);
                    pen.slider(app, cell.piece, volume, icon::volume(app.audio.volume, app.audio.muted), x, y, w)
                }
                piece => pen.round(app, piece, cell.lit, x + w / 2.0, y + h / 2.0, w / 2.0),
            };
            if !self.editing {
                self.acts.extend(parts);
            }
            if self.edit_t > 0.0 && held != Some(cell.piece) {
                let (cx, cy) = if h > UNIT || w > UNIT { (x + 8.0, y + 8.0) } else { (x + 9.0, y + 9.0) };
                pen.c.alpha = self.edit_t * gone;
                pen.c.fill_circle(cx, cy, 10.0, rgb(72, 72, 80));
                pen.c.icon(icon::REMOVE, cx, cy, 9.0, WHITE);
                if self.editing {
                    self.acts.push((Act::Badge(cell.piece), [cx - 13.0, cy - 13.0, 26.0, 26.0]));
                }
            }
        }
        pen.c.oy = PAD;
        let come = ease_out((age - self.cells.len() as f32 * AFTER) / APPEARS) * gone;
        let y = self.rows as f32 * STEP;
        if self.edit_t < 1.0 {
            pen.c.alpha = come * (1.0 - self.edit_t);
            let told = self.hover.and_then(|act| name_of(app, act));
            let text = told.unwrap_or_else(|| l.t("Edit", "تعديل").into());
            let area = pen.button(&text, WIDE / 2.0, y, false, self.hover == Some(Act::Edit));
            if !self.editing {
                self.acts.push((Act::Edit, area));
            }
        }
        if self.edit_t > 0.0 {
            pen.c.alpha = self.edit_t * gone;
            pen.glass(0.0, y, WIDE, UNIT, 22.0, false);
            let track = pen.bar(l.t("Clearness", "الشفافية"), Some(clear), icon::WINDOW, 0.0, y, WIDE);
            let mut acts = vec![(Act::Nothing, [0.0, y, WIDE, STEP + COLOURS_H + GAP + PILL_H]), (Act::Clear, track)];
            let y = y + STEP;
            pen.glass(0.0, y, WIDE, COLOURS_H, COLOURS_H / 2.0, false);
            let step = (WIDE - 20.0) / COLOURS as f32;
            let own = self.tone.map_or(TINTS[1], |tone| (lively(tone), WHITE));
            for (i, (colour, strong)) in TINTS.iter().chain([&own]).enumerate() {
                let (cx, cy) = (10.0 + (i as f32 + 0.5) * step, y + COLOURS_H / 2.0);
                if i as u8 == app.settings.piece_tint {
                    pen.c.stroke_circle(cx, cy, 12.5, 2.0, accent);
                }
                pen.c.fill_circle(cx, cy, 9.5, *colour);
                pen.c.stroke_circle(cx, cy, 9.5, 1.0, fade(*strong, 0.6));
                if i as u8 == OWN_COLOUR {
                    pen.c.icon(icon::PALETTE, cx, cy, 10.0, on(*colour));
                }
                acts.push((Act::Colour(i as u8), [cx - step / 2.0, y, step, COLOURS_H]));
            }
            let y = y + COLOURS_H + GAP;
            acts.push((Act::Usual, pen.button(l.t("Reset", "الشكل الأصلي"), WIDE * 0.28, y, false, self.hover == Some(Act::Usual))));
            acts.push((Act::Done, pen.button(l.t("Done", "تم"), WIDE * 0.74, y, true, self.hover == Some(Act::Done))));
            if self.editing {
                self.acts.extend(acts);
            }
        }
        if self.side_t > 0.0 {
            pen.c.alpha = self.side_t * gone;
            pen.c.ox = PAD + (1.0 - self.side_t) * 18.0;
            let mut acts = match self.last_side {
                Side::Add => pen.shop(app, self.hover),
                Side::More(piece) => {
                    let y = self.cells.iter().find(|cell| cell.piece == piece).map_or(0.0, |cell| cell.to.1);
                    pen.sheet(app, piece, &lines, y, self.hover)
                }
            };
            // The same place, as seen from the pieces.
            let aside = if pen.c.mirror.is_some() { SIDE } else { -SIDE };
            acts.iter_mut().for_each(|(_, area)| area[0] += aside);
            if self.side.is_some() {
                self.acts.extend(acts);
            }
        }
        drop(pen);
        show_picture(self.hwnd, &self.target, w, h, 255);
    }

}

impl Bar {
    fn new(scale: f32) -> Option<Bar> {
        const CLASS: PCWSTR = w!("NimbusControlBar");
        let size = |long: f32| ((long + BAR_PAD * 2.0) * scale).ceil() as i32;
        let (w, h) = (size(BAR_MOST), size(BAR_H));
        let target = GdiTarget::new(w, h)?;
        let hwnd = own_window(CLASS, bar_proc, WS_EX_NOACTIVATE, (0, 0, w, h))?;
        Some(Bar {
            hwnd,
            target,
            at: (0, 0),
            wide: w,
            scale,
            room: Room::Nothing,
            bright: false,
            looked: None,
            items: Vec::new(),
            hover: None,
            pressed: None,
            was: None,
            drawn: None,
        })
    }

    /// Look at the line below it: is it bright there?
    fn look(&mut self, work: RECT) {
        let (w, y) = (self.target.max_w, work.top + ((BAR_H + BAR_PAD * 2.0) * self.scale) as i32 + 2);
        if let Some(line) = copied(&mut self.target, work.right - w, y, w, 1) {
            let light = line.chunks_exact(4).map(|p| (p[0] as u32 + p[1] as u32 * 6 + p[2] as u32 * 3) / 10).sum::<u32>();
            self.bright = light / w.max(1) as u32 > 165;
        }
    }

    fn paint(&mut self, app: &mut App) {
        // The colour of the center, without looking at the screen.
        let (tint, accent) = TINTS.get(app.settings.piece_tint as usize).copied().unwrap_or(TINTS[1]);
        let open = app.control.center.as_ref().is_some_and(|center| center.closing.is_none());
        let all = self.room == Room::All;
        let clock = if all { app.bar_clock() } else { String::new() };
        // Not while the center is there, because then it would be looked at.
        if all && app.control.center.is_none() && self.looked != Some(app.local.wMinute) {
            self.looked = Some(app.local.wMinute);
            self.look(app.work);
            self.drawn = None;
        }
        let net = match app.control.wifi {
            Some(on) => (icon::WIFI, on),
            None => (icon::GLOBE, true),
        };
        let sound = icon::volume(app.audio.volume, app.audio.muted || !app.audio.ok);
        let silent = app.shows_nothing();
        let mut h = DefaultHasher::new();
        (self.room, self.hover.map(|i| i as u8), open, tint, &clock, net, sound, silent).hash(&mut h);
        if self.drawn == Some(h.finish()) {
            return;
        }
        self.drawn = Some(h.finish());
        let size = |long: f32| ((long + BAR_PAD * 2.0) * self.scale).ceil() as i32;
        self.target.clear(self.target.max_w, size(BAR_H));
        self.target.set_transform(self.scale, 0.0, 0.0);
        let mut c = self.target.canvas(&mut app.fonts, BAR_PAD);
        c.oy = BAR_PAD;
        self.items.clear();
        // The bell is only there while nothing rings, as on a Mac.
        let many = 5.0 + silent as u8 as f32;
        let long = ITEM_W * many + c.measure(&clock, 12.5, 1).ceil() + 14.0;
        let (w, middle) = (if all { long.min(BAR_MOST) } else { PILL_W }, BAR_H / 2.0);
        if all {
            let (ink, shadow) = if self.bright { (rgb(18, 18, 24), 0) } else { (WHITE, argb(120, 0, 0, 0)) };
            // Nearly nothing, so that a click between the signs does not fall through.
            c.fill_rect(0.0, 0.0, w, BAR_H, argb(1, 0, 0, 0));
            let bell = silent.then_some((Item::Silent, icon::BELL_OFF, true));
            let signs = [
                (Item::Net, net.0, net.1),
                (Item::Sound, sound, true),
                (Item::Search, icon::SEARCH, true),
                (Item::Center, icon::SLIDERS, true),
                (Item::Rest, icon::CRESCENT, true),
            ];
            for (i, (item, sign, on)) in bell.into_iter().chain(signs).enumerate() {
                let x = i as f32 * ITEM_W;
                if self.hover == Some(item) || (item == Item::Center && open) {
                    c.fill_round(x + 1.0, 0.0, ITEM_W - 2.0, BAR_H, 7.0, fade(ink, 0.18));
                }
                c.icon(sign, x + ITEM_W / 2.0, middle + 0.8, 14.5, shadow);
                c.icon(sign, x + ITEM_W / 2.0, middle, 14.5, fade(ink, if on { 1.0 } else { 0.45 }));
                self.items.push((item, x, x + ITEM_W));
            }
            let x = ITEM_W * many;
            if self.hover == Some(Item::Clock) {
                c.fill_round(x + 1.0, 0.0, w - x - 1.0, BAR_H, 7.0, fade(ink, 0.18));
            }
            c.text(&clock, x, 0.8, w - x, BAR_H - 1.0, 12.5, 1, shadow, Align::Center);
            c.text(&clock, x, 0.0, w - x, BAR_H - 1.0, 12.5, 1, ink, Align::Center);
            self.items.push((Item::Clock, x, w));
        } else {
            let strong = if self.hover.is_some() { 0.94 } else { 0.74 };
            c.fill_round(0.0, 0.0, w, BAR_H, middle, if open { accent } else { fade(tint, strong) });
            c.stroke_round(0.5, 0.5, w - 1.0, BAR_H - 1.0, middle - 0.5, 1.0, argb(70, 255, 255, 255));
            c.icon(icon::SLIDERS, w / 2.0, middle, 14.0, on(if open { accent } else { tint }));
            self.items.push((Item::Center, 0.0, w));
        }
        drop(c);
        self.wide = size(w);
        show_picture(self.hwnd, &self.target, size(w), size(BAR_H), 255);
    }

    pub fn covers(&self, mouse: POINT) -> bool {
        let (x, y) = (mouse.x - self.at.0, mouse.y - self.at.1);
        let high = ((BAR_H + BAR_PAD * 2.0) * self.scale) as i32;
        self.room != Room::Nothing && self.item_at(x).is_some() && (0..high).contains(&y)
    }

    fn item_at(&self, x: i32) -> Option<Item> {
        let x = x as f32 / self.scale - BAR_PAD;
        self.items.iter().find(|(_, from, to)| x >= *from && x < *to).map(|(item, ..)| *item)
    }
}

impl Drop for Bar {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// A window that is only what is drawn on it, above all others.
pub fn own_window(class: PCWSTR, proc: Proc, more: WINDOW_EX_STYLE, (x, y, w, h): (i32, i32, i32, i32)) -> Option<HWND> {
    unsafe {
        let module = HINSTANCE(GetModuleHandleW(None).ok()?.0);
        // Only the first time; later it is known already.
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: module,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        });
        let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | more;
        CreateWindowExW(style, class, w!("Control center"), WS_POPUP, x, y, w, h, None, None, Some(module), None).ok()
    }
}

pub type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// `alpha` is how much of it is seen, up to 255.
pub fn show_picture(hwnd: HWND, target: &GdiTarget, w: i32, h: i32, alpha: u8) {
    let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
    let (size, from) = (SIZE { cx: w, cy: h }, POINT::default());
    unsafe {
        let _ = UpdateLayeredWindow(hwnd, None, None, Some(&size), Some(target.hdc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
    }
}

impl Drop for Center {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// What is on the screen where the window will be, softened, and its strongest colour.
fn picture(target: &mut GdiTarget, x: i32, y: i32, w: i32, h: i32, scale: f32) -> (Option<Backdrop>, Option<u32>) {
    let Some(pixels) = copied(target, x, y, w, h) else { return (None, None) };
    let some: Vec<u32> = pixels.chunks_exact(4).step_by(97).map(|p| rgb(p[2], p[1], p[0])).collect();
    (Backdrop::new(pixels, w as usize, h as usize, x, y, scale), strongest(&some))
}

fn copied(target: &mut GdiTarget, x: i32, y: i32, w: i32, h: i32) -> Option<&[u8]> {
    unsafe {
        let screen = GetDC(None);
        let done = BitBlt(target.hdc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
        ReleaseDC(None, screen);
        done.ok()?;
        Some(std::slice::from_raw_parts(target.bits, w as usize * h as usize * 4))
    }
}

/// The same colour, strong enough for a button.
fn lively(tone: u32) -> u32 {
    let parts = [16, 8, 0].map(|k| (tone >> k & 0xFF) as f32);
    let most = parts.into_iter().fold(1.0, f32::max);
    let least = parts.into_iter().fold(255.0, f32::min).min(most - 1.0);
    // The weakest part goes down to a quarter of the strongest one at the most.
    let low = least.min(most * 0.25);
    let [r, g, b] = parts.map(|part| ((low + (part - least) / (most - least) * (most - low)) / most * 236.0) as u8);
    rgb(r, g, b)
}

impl Backdrop {
    /// The colour of the whole picture.
    fn average(&self) -> u32 {
        let cells = &self.deep.cells;
        let grey = cells.iter().map(|c| brightness(*c)).sum::<f32>() / cells.len().max(1) as f32;
        let grey = grey.clamp(0.0, 255.0) as u8;
        rgb(grey, grey, grey)
    }
}

/// Everything that is needed to draw a piece. Each part returns what can be clicked
/// on it.
struct Pen<'a> {
    c: Canvas,
    look: Look,
    ink: u32,
    accent: u32,
    back: Option<(&'a Backdrop, i32, i32)>,
    /// On a sheet the pieces are no glass of their own.
    flat: bool,
}

type Parts = Vec<(Act, [f32; 4])>;

impl Pen<'_> {
    fn glass(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, over: bool) {
        if self.flat {
            self.c.fill_round(x, y, w, h, r, fade(self.ink, 0.09));
        } else {
            self.c.panel(&self.look, self.back, x, y, w, h, r, 0.75, 1.0, false);
        }
        if over {
            self.c.fill_round(x, y, w, h, r, fade(self.ink, 0.07));
        }
    }

    fn round(&mut self, app: &App, piece: Piece, lit: f32, cx: f32, cy: f32, r: f32) -> Parts {
        const ICON: f32 = 32.0;
        let (sign, there) = sign(app, piece);
        if lit > 0.0 {
            self.c.fill_circle(cx, cy, r - 1.0, fade(self.accent, lit));
        }
        let ink = if there { mix(self.ink, on(self.accent), lit) } else { fade(self.ink, 0.35) };
        let own = match piece {
            Piece::App(id) => app.program_icons.get(&(id, true)).and_then(Option::as_ref),
            _ => None,
        };
        let now = Instant::now();
        match own {
            Some(own) => self.c.draw_picture(own, cx - ICON / 2.0, cy - ICON / 2.0, ICON, ICON),
            // The minutes that are left.
            None if piece == Piece::Timer && (app.timer.running || app.timer_paused(now)) => {
                let left = app.timer_remaining_ms(now).div_ceil(60_000).to_string();
                self.c.text(&left, cx - r, cy - 12.0, r * 2.0, 24.0, 18.0, 1, ink, Align::Center);
            }
            None => self.c.icon(sign, cx, cy, 21.0, ink),
        }
        Vec::new()
    }

    fn pill(&mut self, app: &App, piece: Piece, lit: f32, x: f32, y: f32, w: f32, h: f32) -> Parts {
        let ((sign, there), (cx, cy)) = (sign(app, piece), (x + h / 2.0, y + h / 2.0));
        match app.today.sky_now().filter(|_| piece == Piece::Weather) {
            Some(weather) => {
                let mut p = app.palette;
                (p.bg, p.text) = (on(self.ink), self.ink);
                day::draw_sky(&mut self.c, p, weather.sky, weather.day, cx, cy, 34.0);
            }
            None => {
                self.c.fill_circle(cx, cy, 20.0, fade(self.ink, 0.10));
                self.c.fill_circle(cx, cy, 20.0, fade(self.accent, lit));
                let ink = if there { mix(self.ink, on(self.accent), lit) } else { fade(self.ink, 0.35) };
                self.c.icon(sign, cx, cy, 18.0, ink);
            }
        }
        let more = piece.has_more() && !self.flat;
        let (tx, tw) = (x + h - 4.0, w - h - if more { 18.0 } else { 6.0 });
        let (name, state) = words_of(app, piece);
        self.c.text(&name, tx, cy - 17.0, tw, 17.0, 13.0, 1, self.ink, Align::Left);
        self.c.text(&state, tx, cy, tw, 16.0, 11.5, 0, fade(self.ink, 0.65), Align::Left);
        if more { vec![self.arrow(piece, x + w - 15.0, cy)] } else { Vec::new() }
    }

    /// It leads to the sheet with more.
    fn arrow(&mut self, piece: Piece, cx: f32, cy: f32) -> (Act, [f32; 4]) {
        let sign = if self.c.mirror.is_some() { icon::LEFT } else { icon::RIGHT };
        self.c.icon(sign, cx, cy, 9.0, fade(self.ink, 0.6));
        (Act::More(piece), [cx - 13.0, cy - 14.0, 26.0, 28.0])
    }

    /// The pieces that can be added.
    fn shop(&mut self, app: &App, hover: Option<Act>) -> Parts {
        let l = app.settings.language;
        let list = hidden(app);
        let (places, rows) = lay_out(&list);
        // The plus stands behind the last piece.
        let mut with_plus = list.clone();
        with_plus.push(Piece::Tasks);
        let (all, rows) = (lay_out(&with_plus), rows);
        let plus = all.0[list.len()];
        let high = HEAD_H + all.1.max(rows) as f32 * STEP + 4.0;
        self.glass(0.0, 0.0, WIDE, high, 24.0, false);
        self.c.text(l.t("Add", "إضافة"), 20.0, 12.0, WIDE - 40.0, 22.0, 14.0, 1, self.ink, Align::Left);
        let mut acts = vec![(Act::Nothing, [0.0, 0.0, WIDE, high])];
        // A little smaller than those that are shown.
        const SMALL: f32 = 0.92;
        let place = |(col, row): (usize, usize)| (14.0 + col as f32 * STEP * SMALL, HEAD_H + row as f32 * STEP);
        self.flat = true;
        for (piece, at) in list.into_iter().zip(places) {
            let ((x, y), h) = (place(at), UNIT * SMALL);
            let w = (piece.size().0 as f32 * STEP - GAP) * SMALL;
            let act = Act::Badge(piece);
            let high = (piece.size().1 as f32 * STEP - GAP) * if piece == Piece::Song { 1.0 } else { SMALL };
            self.glass(x, y, w, high, if piece.size().0 == 4 || piece == Piece::Song { 22.0 } else { h / 2.0 }, hover == Some(act));
            match piece {
                Piece::Light | Piece::Sound | Piece::Song => {
                    self.c.text(piece.name(l), x + 16.0, y + high / 2.0 - 10.0, w - 32.0, 20.0, 13.0, 1, self.ink, Align::Left);
                }
                _ if piece.size() == (2, 1) => drop(self.pill(app, piece, 0.0, x, y, w, h)),
                _ => drop(self.round(app, piece, 0.0, x + h / 2.0, y + h / 2.0, h / 2.0)),
            }
            acts.push((act, [x, y, w, high]));
        }
        let ((x, y), h) = (place(plus), UNIT * SMALL);
        self.c.stroke_circle(x + h / 2.0, y + h / 2.0, h / 2.0 - 1.0, 1.4, fade(self.ink, 0.35));
        self.c.icon(icon::ADD, x + h / 2.0, y + h / 2.0, 16.0, self.ink);
        acts.push((Act::Programs, [x, y, h, h]));
        self.flat = false;
        acts
    }

    /// What a piece has more to offer, beside it.
    fn sheet(&mut self, app: &App, piece: Piece, lines: &[Line], y: f32, hover: Option<Act>) -> Parts {
        let l = app.settings.language;
        let high = HEAD_H + lines.len().max(1) as f32 * ROW_H + 8.0;
        let y = y.min(ROWS as f32 * STEP + EDIT_H - high).max(0.0);
        self.glass(0.0, y, WIDE, high, 24.0, false);
        self.c.text(piece.name(l), 20.0, y + 12.0, WIDE - 40.0, 22.0, 14.0, 1, self.ink, Align::Left);
        let mut acts = vec![(Act::Nothing, [0.0, y, WIDE, high])];
        if lines.is_empty() {
            self.c.text(l.t("Nothing here yet", "لا شيء هنا بعد"), 20.0, y + HEAD_H, WIDE - 40.0, 22.0, 12.5, 0, fade(self.ink, 0.65), Align::Left);
        }
        for (i, line) in lines.iter().enumerate() {
            let y = y + HEAD_H + i as f32 * ROW_H;
            let cy = y + ROW_H / 2.0;
            if hover == Some(Act::Row(i)) && line.loud.is_none() {
                self.c.fill_round(8.0, y + 2.0, WIDE - 16.0, ROW_H - 4.0, 14.0, fade(self.ink, 0.09));
            }
            self.c.fill_circle(31.0, cy, 15.0, if line.on { self.accent } else { fade(self.ink, 0.10) });
            self.c.icon(line.sign, 31.0, cy, 14.0, if line.on { on(self.accent) } else { self.ink });
            match line.loud {
                None => {
                    self.c.text(&line.name, 56.0, cy - 10.0, WIDE - 90.0, 20.0, 13.0, line.on as u8, self.ink, Align::Left);
                    if line.on {
                        self.c.icon(icon::ADDED, WIDE - 24.0, cy, 12.0, self.ink);
                    }
                    acts.push((Act::Row(i), [8.0, y, WIDE - 16.0, ROW_H]));
                }
                Some(loud) => {
                    self.c.text(&line.name, 56.0, cy - 16.0, WIDE - 120.0, 16.0, 12.0, 0, self.ink, Align::Left);
                    self.c.text(&format!("{:.0}%", loud * 100.0), WIDE - 66.0, cy - 16.0, 48.0, 16.0, 11.0, 0, fade(self.ink, 0.65), Align::Right);
                    let (at, long) = (LOUD_X, LOUD_W);
                    self.c.fill_round(at, cy + 6.0, long, 4.0, 2.0, fade(self.ink, 0.16));
                    if long * loud > 4.0 {
                        self.c.fill_round(at, cy + 6.0, long * loud, 4.0, 2.0, self.accent);
                    }
                    self.c.fill_circle(at + long * loud, cy + 8.0, 6.5, WHITE);
                    acts.push((Act::Loud(i), [at - 8.0, y + 16.0, long + 16.0, ROW_H - 16.0]));
                }
            }
        }
        acts
    }

    fn song(&mut self, app: &App, x: f32, y: f32, w: f32, hover: Option<Act>) -> Parts {
        const COVER: f32 = 44.0;
        let (l, m) = (app.settings.language, &app.media);
        self.c.fill_round(x + 14.0, y + 14.0, COVER, COVER, 9.0, fade(self.ink, 0.10));
        match app.art.as_ref().filter(|_| m.has_session) {
            Some(art) => self.c.draw_art(art, x + 14.0, y + 14.0, COVER),
            None => self.c.icon(icon::NOTE, x + 14.0 + COVER / 2.0, y + 14.0 + COVER / 2.0, 20.0, fade(self.ink, 0.5)),
        }
        let (title, artist) = match m.has_session {
            true => (m.title.as_str(), m.artist.as_str()),
            false => (l.t("Nothing plays", "لا شيء يعمل"), l.t("Start a song", "شغّل أغنية")),
        };
        self.c.text(title, x + 14.0, y + 62.0, w - 26.0, 17.0, 12.5, 1, self.ink, Align::Left);
        self.c.text(artist, x + 14.0, y + 78.0, w - 26.0, 16.0, 11.5, 0, fade(self.ink, 0.65), Align::Left);
        // The buttons of a player are the same in every language.
        let mirror = self.c.mirror.take();
        let middle = mirror.map_or(x, |all| all - x - w) + w / 2.0;
        let mut parts = Vec::new();
        let play = if m.playing { icon::PAUSE } else { icon::PLAY };
        for (i, (act, sign, size, can)) in
            [(Act::Prev, icon::PREV, 15.0, m.can_prev), (Act::Play, play, 19.0, true), (Act::Next, icon::NEXT, 15.0, m.can_next)].into_iter().enumerate()
        {
            let (cx, cy) = (middle + (i as f32 - 1.0) * 38.0, y + 114.0);
            if hover == Some(act) {
                self.c.fill_circle(cx, cy, 15.0, fade(self.ink, 0.10));
            }
            self.c.icon(sign, cx, cy, size, fade(self.ink, if m.has_session && can { 1.0 } else { 0.35 }));
            let left = mirror.map_or(cx - 17.0, |all| all - cx - 17.0);
            if m.has_session && can {
                parts.push((act, [left, cy - 17.0, 34.0, 34.0]));
            }
        }
        self.c.mirror = mirror;
        parts
    }

    fn slider(&mut self, app: &App, piece: Piece, value: Option<f32>, sign: char, x: f32, y: f32, w: f32) -> Parts {
        let more = piece.has_more();
        let track = self.bar(piece.name(app.settings.language), value, sign, x, y, w);
        let mut parts = if more { let name = self.c.measure(piece.name(app.settings.language), 12.5, 1);
            vec![self.arrow(piece, x + 28.0 + name, y + 18.0)] } else { Vec::new() };
        if value.is_some() {
            parts.extend([(Act::Track(piece), track), (Act::Mute(piece), [x + 6.0, y + 26.0, 30.0, 32.0])]);
        }
        parts
    }

    /// A name, a number and a bar to pull. Returns the place of the bar.
    fn bar(&mut self, name: &str, value: Option<f32>, sign: char, x: f32, y: f32, w: f32) -> [f32; 4] {
        let (left, long, cy) = (x + 44.0, w - 66.0, y + 42.0);
        self.c.text(name, x + 18.0, y + 9.0, w - 80.0, 17.0, 12.5, 1, self.ink, Align::Left);
        let number = value.map_or("--".into(), |v| format!("{:.0}%", v * 100.0));
        self.c.text(&number, x + w - 68.0, y + 9.0, 50.0, 17.0, 12.0, 0, fade(self.ink, 0.65), Align::Right);
        self.c.icon(sign, x + 25.0, cy, 14.0, fade(self.ink, if value.is_some() { 0.85 } else { 0.35 }));
        self.c.fill_round(left, cy - 3.0, long, 6.0, 3.0, fade(self.ink, 0.16));
        if let Some(value) = value {
            let at = long * value.clamp(0.0, 1.0);
            if at > 6.0 {
                self.c.fill_round(left, cy - 3.0, at, 6.0, 3.0, self.accent);
            }
            self.c.fill_circle(left + at, cy + 0.8, 9.6, argb(46, 0, 0, 0));
            self.c.fill_circle(left + at, cy, 9.0, WHITE);
        }
        [left - 9.0, y + 26.0, long + 18.0, 34.0]
    }

    fn button(&mut self, text: &str, cx: f32, y: f32, main: bool, over: bool) -> [f32; 4] {
        let w = self.c.measure(text, 12.5, 1).ceil() + 32.0;
        let x = cx - w / 2.0;
        self.glass(x, y, w, PILL_H, PILL_H / 2.0, over);
        if main {
            self.c.fill_round(x + 1.0, y + 1.0, w - 2.0, PILL_H - 2.0, PILL_H / 2.0 - 1.0, self.accent);
        }
        self.c.text(text, x, y, w, PILL_H - 1.0, 12.5, 1, if main { WHITE } else { self.ink }, Align::Center);
        [x, y, w, PILL_H]
    }
}

// ---------------------------------------------------------------------------
// What the pieces show and do
// ---------------------------------------------------------------------------

/// Its sign, and whether this computer has such a thing at all.
fn sign(app: &App, piece: Piece) -> (char, bool) {
    use Piece::*;
    let radios = &app.control;
    match piece {
        // With a cable it tells about that.
        Wifi if radios.wifi.is_none() => (icon::GLOBE, true),
        Wifi => (icon::WIFI, true),
        Net => (icon::GLOBE, true),
        Weather => (icon::SUN, true),
        Prayer => (icon::CRESCENT, true),
        Heat => (icon::HEAT, true),
        Timer => (icon::STOPWATCH, true),
        Modes => (icon::STAR, true),
        Awake => (icon::SCREEN_ON, true),
        Rest => (icon::CRESCENT, true),
        App(_) => (icon::APP, true),
        Silent => (if app.shows_nothing() { icon::BELL_OFF } else { icon::BELL }, true),
        Bluetooth => (icon::BLUETOOTH, radios.bluetooth.is_some()),
        Mic => (if app.mic.is_some_and(|(_, muted)| muted) { icon::MIC_OFF } else { icon::MIC }, app.mic.is_some()),
        Lock => (icon::LOCKED, true),
        Shot => (icon::CAMERA, true),
        Power => (icon::POWER, true),
        Project => (icon::SCREENS, true),
        Flight => (icon::PLANE, radios.wifi.is_some() || radios.bluetooth.is_some()),
        Dark => (icon::CONTRAST, true),
        Gaming => (icon::GAMEPAD, true),
        Calculator => (icon::CALCULATOR, true),
        Tasks => (icon::CHART, true),
        Island => (icon::SETTINGS, true),
        Song | Light | Sound => (icon::NOTE, true),
    }
}

/// It is switched on.
fn lit(app: &App, piece: Piece) -> bool {
    let radios = &app.control;
    match piece {
        Piece::Wifi if radios.wifi.is_none() => app.senses.is_some_and(|s| s.network),
        Piece::Wifi => radios.wifi == Some(true),
        Piece::Awake => radios.awake,
        Piece::Timer => app.timer.running,
        Piece::Silent => app.shows_nothing(),
        Piece::Bluetooth => radios.bluetooth == Some(true),
        // The one that is seen is the silent microphone.
        Piece::Mic => app.mic.is_some_and(|(_, muted)| muted),
        Piece::Flight => radios.flies(),
        Piece::Dark => radios.dark,
        Piece::Gaming => app.settings.gaming,
        _ => false,
    }
}

fn state_of(app: &App, piece: Piece) -> Option<&'static str> {
    let l = app.settings.language;
    match piece {
        _ if !sign(app, piece).1 => Some(l.t("Not on this PC", "ليس في جهازك")),
        Piece::Mic => Some(if lit(app, piece) { l.t("Muted", "مكتوم") } else { l.t("On", "شغّال") }),
        Piece::Wifi | Piece::Silent | Piece::Bluetooth | Piece::Flight | Piece::Dark | Piece::Gaming | Piece::Awake | Piece::Timer => {
            Some(if lit(app, piece) { l.t("On", "شغّال") } else { l.t("Off", "مقفول") })
        }
        _ => None,
    }
}

/// The two lines on a wide piece.
fn words_of(app: &App, piece: Piece) -> (String, String) {
    let l = app.settings.language;
    let own = (piece.name(l).to_string(), state_of(app, piece).unwrap_or("").to_string());
    let ask = || l.t("Set city", "اختر مدينة").to_string();
    match piece {
        Piece::Wifi if app.control.wifi.is_none() => net_words(app),
        Piece::Net => net_words(app),
        Piece::Weather => app.weather_here().map_or((own.0, ask()), |(_, city, degrees)| (degrees, city)),
        Piece::Prayer => app.prayer_ahead().map_or((own.0, ask()), |(_, name, left)| (name, left)),
        Piece::Heat => match &app.senses {
            Some(s) => {
                let cpu = s.heat.cpu.map_or(format!("{:.0}%", s.load), |d| format!("{d}°"));
                (format!("CPU {cpu}"), s.heat.gpu.map_or(String::new(), |d| format!("GPU {d}°")))
            }
            None => (own.0, "...".into()),
        },
        _ => own,
    }
}

fn net_words(app: &App) -> (String, String) {
    let l = app.settings.language;
    let state = match &app.senses {
        Some(s) if s.network => format!("{}/s", crate::sensors::bytes(s.down)),
        Some(_) => l.t("Not connected", "غير متصل").into(),
        None => "...".into(),
    };
    (Piece::Net.name(l).into(), state)
}

/// Can it do something on this computer?
fn is_there(app: &App, piece: Piece) -> bool {
    match piece {
        Piece::Bluetooth => app.control.bluetooth.is_some(),
        Piece::Flight => app.control.wifi.is_some() || app.control.bluetooth.is_some(),
        Piece::Net => app.control.wifi.is_some(),
        Piece::App(id) => app.programs.iter().any(|p| p.id == id),
        _ => true,
    }
}

fn shown(app: &App) -> Vec<Piece> {
    app.settings.pieces.list().into_iter().filter(|p| is_there(app, *p)).collect()
}

/// What can still be added.
fn hidden(app: &App) -> Vec<Piece> {
    let mine = app.settings.pieces.list();
    let programs = app.programs.iter().map(|p| Piece::App(p.id)).take(16);
    Piece::all().chain(programs).filter(|p| !mine.contains(p) && is_there(app, *p)).collect()
}

/// There is a place for one more.
fn has_room(app: &App, piece: Piece) -> bool {
    let mut list = shown(app);
    list.push(piece);
    app.settings.pieces.list().len() < MOST_PIECES && lay_out(&list).1 <= ROWS
}

/// The lines on the sheet of a piece. `App::press_line` does what they say.
fn lines_of(app: &App, piece: Piece) -> Vec<Line> {
    let l = app.settings.language;
    let line = |sign, name: &str, on| Line { sign, name: name.into(), on, loud: None };
    match piece {
        Piece::Sound | Piece::Mic => {
            let mic = piece == Piece::Mic;
            let kind = |kind| match kind {
                _ if mic => icon::MIC,
                SoundKind::Headphones => icon::HEADPHONES,
                SoundKind::Screen => icon::WINDOW,
                _ => icon::SPEAKERS,
            };
            let devices = app.sounds.lists[mic as usize].iter().take(DEVICES).map(|d| line(kind(d.kind), &d.name, d.used));
            let programs = app.control.mixer.iter().filter(|_| !mic).take(PROGRAMS);
            let programs = programs.map(|(name, loud)| Line { loud: Some(*loud), ..line(icon::volume(*loud, false), &program_name(name), false) });
            devices.chain(programs).collect()
        }
        Piece::Power => vec![
            line(icon::CRESCENT, l.t("Sleep", "سكون"), false),
            line(icon::RESET, l.t("Restart", "إعادة التشغيل"), false),
            line(icon::POWER, l.t("Shut down", "إيقاف التشغيل"), false),
        ],
        Piece::Timer => FOCUS_LENGTHS.iter().map(|m| {
            line(icon::STOPWATCH, &format!("{m} {}", l.t("minutes", "دقيقة")), app.timer.running && app.timer.minutes == *m)
        }).collect(),
        Piece::Modes => app.modes.list.iter().take(LINES).map(|mode| line(icon::STAR, &mode.name, false)).collect(),
        _ => Vec::new(),
    }
}

/// How many lines there are at the most.
const DEVICES: usize = 6;
const PROGRAMS: usize = 8;
const LINES: usize = 12;
/// The bar with the volume of a program.
const LOUD_X: f32 = 58.0;
const LOUD_W: f32 = WIDE - LOUD_X - 26.0;

/// What is written below while the mouse is on something without a name of its own.
fn name_of(app: &App, act: Act) -> Option<String> {
    let l = app.settings.language;
    match act {
        Act::Piece(Piece::App(id)) => app.programs.iter().find(|p| p.id == id).map(|p| p.name.clone()),
        Act::Piece(piece) if piece.size() == (1, 1) => Some(match state_of(app, piece) {
            Some(state) => format!("{}: {state}", piece.name(l)),
            None => piece.name(l).into(),
        }),
        _ => None,
    }
}

/// Changes when something that is shown has changed.
fn key_of(app: &App) -> u64 {
    let mut h = DefaultHasher::new();
    let (m, s, r) = (&app.media, &app.settings, &app.control);
    (m.has_session, m.playing, m.can_prev, m.can_next, &m.title, &m.artist, app.art_version).hash(&mut h);
    (app.audio.ok, app.audio.muted, app.audio.volume.to_bits(), app.light.map(f32::to_bits), app.mic.map(|m| m.1)).hash(&mut h);
    (s.pieces, s.piece_clear, s.piece_tint, s.notices, s.gaming, s.language as u8, r.wifi, r.bluetooth, r.dark).hash(&mut h);
    let minutes = app.timer_remaining_ms(Instant::now()).div_ceil(60_000);
    (r.awake, app.timer.running, app.timer.minutes, minutes, app.programs_version, app.modes.list.len()).hash(&mut h);
    (app.today.sky_now(), app.prayer_ahead(), app.program_icons.values().flatten().count()).hash(&mut h);
    if let Some(senses) = &app.senses {
        (senses.network, senses.down as u64, senses.load as u32, senses.heat.cpu, senses.heat.gpu).hash(&mut h);
    }
    r.mixer.iter().for_each(|(name, loud)| (name, loud.to_bits()).hash(&mut h));
    app.sounds.lists.iter().flatten().for_each(|d| (&d.name, d.used).hash(&mut h));
    h.finish()
}

impl Control {
    /// Every radio that there is, is off.
    fn flies(&self) -> bool {
        let mut there = [self.wifi, self.bluetooth].into_iter().flatten().peekable();
        there.peek().is_some() && there.all(|on| !on)
    }
}

impl App {
    /// Open the control centre, or close it again.
    pub fn open_center(&mut self) {
        if self.is_center_open() {
            return self.close_center();
        }
        self.control.center = None; // It may still be fading.
        if !self.settings.control || self.hud.is_some() {
            return;
        }
        self.collapse();
        self.control.next_radio = None;
        self.next_frame = Instant::now(); // The temperatures are asked for.
        for program in self.programs.clone() {
            self.ask_for_icon(&program, true);
        }
        self.control.dark = system::is_dark();
        self.control.center = Center::new(self);
        let now = Instant::now();
        self.tick_center(now);
        if let Some(center) = &self.control.center {
            let _ = unsafe { ShowWindow(center.hwnd, SW_SHOWNOACTIVATE) };
            system::take_focus(center.hwnd);
        }
        self.paint_bar();
    }

    fn is_center_open(&self) -> bool {
        self.control.center.as_ref().is_some_and(|center| center.closing.is_none())
    }

    pub fn close_center(&mut self) {
        if let Some(center) = &mut self.control.center {
            center.close();
        }
        self.paint_bar();
    }

    /// Do not disturb is on, or the notifications are off altogether.
    pub fn shows_nothing(&self) -> bool {
        self.is_silent() || !self.settings.notices
    }

    /// The date and the time of the bar.
    pub fn bar_clock(&self) -> String {
        let (l, now) = (self.settings.language, &self.local);
        format!("{}   {}", l.date_short(now.wDayOfWeek as u32, now.wDay as u32, now.wMonth as u32), self.hour_and_minute())
    }

    pub fn hour_and_minute(&self) -> String {
        let (hour, minute) = (self.local.wHour, self.local.wMinute);
        if self.settings.clock24 { format!("{hour:02}:{minute:02}") } else { format!("{}:{minute:02}", (hour + 11) % 12 + 1) }
    }

    /// Show the bar where there is room for it. Nothing of it while something fills the
    /// screen.
    pub fn watch_bar(&mut self) {
        let wanted = self.settings.control && self.settings.control_button;
        if !wanted || self.hud.is_some() || self.fullscreen || self.rest.is_some() {
            self.control.bar = None;
            return;
        }
        let scale = self.scale * LARGER;
        let bar = self.control.bar.take().filter(|bar| bar.scale == scale);
        let Some(mut bar) = bar.or_else(|| Bar::new(scale)) else { return };
        let work = self.work;
        // The center would hide what is behind it, so nothing changes until it is gone.
        if self.control.center.is_none() || bar.room == Room::Nothing {
            let room = Room::find(work, scale);
            if room != bar.room {
                (bar.room, bar.hover, bar.pressed) = (room, None, None);
            }
        }
        if bar.room == Room::Nothing {
            let _ = unsafe { ShowWindow(bar.hwnd, SW_HIDE) };
        } else {
            bar.paint(self);
            // Those buttons do not follow the size of the island.
            let aside = if bar.room == Room::Window { WINDOW_BUTTONS * crate::window_scale(self.hwnd) } else { 0.0 };
            bar.at = (work.right - bar.wide - aside as i32, work.top);
            // Others want to be on top too.
            let how = SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW;
            let _ = unsafe { SetWindowPos(bar.hwnd, Some(crate::pointer::topmost_after()), bar.at.0, bar.at.1, 0, 0, how) };
        }
        self.control.bar = Some(bar);
    }

    fn on_bar_mouse(&mut self, msg: u32, x: i32) {
        let Some(bar) = &mut self.control.bar else { return };
        let item = bar.item_at(x);
        let mut clicked = None;
        match msg {
            WM_MOUSEMOVE => bar.hover = item,
            WM_LBUTTONDOWN => {
                bar.pressed = item;
                // It may have begun to fade a moment ago, because of this same click.
                let there = self.control.center.as_ref().filter(|c| c.closing.is_none_or(|at| at.elapsed() < SAME_CLICK));
                bar.was = there.map(|c| if c.editing { None } else { c.side });
            }
            WM_LBUTTONUP => clicked = bar.pressed.take().filter(|pressed| Some(*pressed) == item),
            _ => (bar.hover, bar.pressed) = (None, None),
        }
        let was = bar.was;
        match clicked {
            Some(Item::Silent) => self.set_silent(false),
            Some(Item::Net) => {
                let page = if self.control.wifi.is_some() { "ms-availablenetworks:" } else { "ms-settings:network" };
                system::open_folder(std::path::Path::new(page));
            }
            Some(Item::Sound) => {
                if was == Some(Some(Side::More(Piece::Sound))) {
                    self.close_center();
                } else {
                    if self.control.center.as_ref().is_none_or(|c| c.closing.is_some() || c.editing) {
                        self.control.center = None;
                        self.open_center();
                    }
                    self.do_piece(Act::More(Piece::Sound), Instant::now());
                }
            }
            Some(Item::Search) => voice::press_soon(system::search_keys(self.hwnd)),
            Some(Item::Center) if was.is_some() => self.close_center(),
            Some(Item::Center) => self.open_center(),
            Some(Item::Rest) => self.start_rest(),
            Some(Item::Clock) => {
                self.close_center();
                if self.expanded && self.panel == Panel::Calendar {
                    self.collapse();
                } else {
                    self.open_page(Panel::Calendar);
                }
            }
            None => {}
        }
        self.paint_bar();
    }

    fn paint_bar(&mut self) {
        if let Some(mut bar) = self.control.bar.take() {
            bar.paint(self);
            self.control.bar = Some(bar);
        }
    }

    /// Something else was clicked.
    pub fn on_front(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        if front.is_invalid() {
            return; // Between two windows there is none for a moment.
        }
        if self.rest.as_ref().is_some_and(|rest| rest.hwnd != front && !rest.settling()) {
            self.end_rest();
        }
        if self.control.center.as_ref().is_some_and(|c| c.hwnd != front && self.hwnd != front) {
            self.close_center();
        }
    }

    pub fn update_center_key(&mut self, game: bool) {
        let wanted = self.settings.control && !game;
        if wanted != self.control.has_key {
            self.control.has_key = wanted;
            if wanted {
                // What this computer has is known before it opens.
                self.workers.radio(RadioCmd::Look);
            }
            let key = if wanted { Key { held: Key::ALT, key: b'C' } } else { Key::default() };
            system::listen_for_voice(self.hwnd, system::CENTER_ID, key);
        }
    }

    /// A click beside the center closes it.
    pub fn watch_clicks(&mut self, mouse: POINT, now: Instant) {
        // Windows may refuse the keyboard, and then a click on what is in front already
        // tells nothing. So the button is looked at as well.
        if let Some(center) = &self.control.center {
            let clicked = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } != 0;
            let (x, y) = center.inside(mouse.x - center.place.0, mouse.y - center.place.1, self.settings.language.rtl());
            // The bar decides itself what a click on it does.
            let on_bar = self.control.bar.as_ref().is_some_and(|bar| bar.covers(mouse));
            let away = center.act_at(x, y).is_none() && !on_bar;
            if clicked && away && center.pressed.is_none() && center.age(now) > 0.4 {
                self.close_center();
            }
        }
    }

    /// Let it move and draw it again. Returns when to look the next time.
    pub fn tick_center(&mut self, now: Instant) -> Option<Instant> {
        let mut center = self.control.center.take()?;
        if center.closing.is_some_and(|at| now >= at + FADES) {
            return None;
        }
        if self.control.next_radio.is_none_or(|at| now >= at) {
            self.control.next_radio = Some(now + REFRESH);
            self.workers.radio(RadioCmd::Look);
            if center.side == Some(Side::More(Piece::Sound)) {
                self.workers.player(PlayerCmd::Mixer);
            }
        }
        // Held long enough, a piece shows more.
        let holds = match center.pressed {
            Some(Act::Piece(piece)) if piece.has_more() && !center.editing => Some((piece, center.pressed_at + HOLD)),
            _ => None,
        };
        if let Some((piece, _)) = holds.filter(|(_, at)| now >= *at) {
            center.pressed = None;
            self.show_more(&mut center, piece);
        }
        let key = key_of(self);
        if key != center.key {
            center.arrange(self);
        }
        let moves = center.step(self, now);
        if moves || center.dirty {
            center.key = key;
            center.paint(self, now);
        }
        let wake = if moves { Some(now + self.fast_frame) } else { self.control.next_radio.into_iter().chain(holds.map(|h| h.1).filter(|at| *at > now)).min() };
        self.control.center = Some(center);
        wake
    }

    pub fn on_center_mouse(&mut self, msg: u32, x: i32, y: i32) {
        let (rtl, pieces) = (self.settings.language.rtl(), self.settings.pieces);
        let Some(center) = self.control.center.as_mut().filter(|center| center.closing.is_none()) else { return };
        let (x, y) = center.inside(x, y, rtl);
        let act = center.act_at(x, y);
        center.mouse = (x, y);
        center.dirty = true;
        match msg {
            WM_MOUSEMOVE => match (center.held, center.pressed) {
                (Some((piece, ..)), _) => {
                    let to = center.cells.iter().find(|cell| {
                        let (w, h) = cell.piece.size();
                        let (x, y) = (x - cell.to.0, y - cell.to.1);
                        x >= 0.0 && y >= 0.0 && x < w as f32 * STEP - GAP && y < h as f32 * STEP - GAP
                    });
                    let below = to.map(|cell| cell.piece);
                    let before = std::mem::replace(&mut center.below, below);
                    if let Some(to) = below.filter(|to| *to != piece && before != below) {
                        self.settings.pieces = pieces.moved(piece, to);
                        self.arrange_center();
                    }
                }
                (_, Some(pulled @ (Act::Track(_) | Act::Loud(_) | Act::Clear))) => self.pull_piece(pulled, x),
                _ => center.hover = act,
            },
            WM_LBUTTONDOWN => {
                (center.pressed, center.pressed_at) = (act, Instant::now());
                match act {
                    Some(Act::Piece(piece)) if center.editing => {
                        if let Some(cell) = center.cells.iter().find(|cell| cell.piece == piece) {
                            (center.held, center.below) = (Some((piece, x - cell.x, y - cell.y)), None);
                        }
                    }
                    Some(pulled @ (Act::Track(_) | Act::Loud(_) | Act::Clear)) => self.pull_piece(pulled, x),
                    _ => {}
                }
            }
            WM_RBUTTONUP => {
                if let Some(Act::Piece(piece)) = act.filter(|_| !center.editing) {
                    self.do_piece(Act::More(piece), Instant::now());
                }
            }
            _ => {
                let pressed = center.pressed.take();
                if let Some((piece, dx, dy)) = center.held.take() {
                    // It glides from the mouse to its place.
                    if let Some(cell) = center.cells.iter_mut().find(|cell| cell.piece == piece) {
                        (cell.x, cell.y) = (x - dx, y - dy);
                    }
                    self.settings.save();
                } else if pressed == Some(Act::Clear) {
                    self.settings.save();
                } else if let Some(act) = act.filter(|act| Some(*act) == pressed) {
                    self.do_piece(act, Instant::now());
                }
            }
        }
    }

    /// The mouse has left, or another window has taken it away.
    fn leave_center(&mut self, all: bool) {
        if let Some(center) = &mut self.control.center {
            (center.hover, center.dirty) = (None, true);
            if all {
                (center.pressed, center.held) = (None, None);
            }
        }
    }

    fn on_center_wheel(&mut self, delta: i16) {
        let by = delta as f32 / 120.0 * 0.02;
        match self.control.center.as_ref().and_then(|center| center.hover) {
            Some(Act::Track(Piece::Sound) | Act::Piece(Piece::Sound)) => self.set_volume(self.audio.volume + by),
            Some(Act::Track(Piece::Light) | Act::Piece(Piece::Light)) => self.set_light(self.light.unwrap_or(0.0) + by),
            _ => {}
        }
    }

    fn arrange_center(&mut self) {
        if let Some(mut center) = self.control.center.take() {
            center.arrange(self);
            self.control.center = Some(center);
        }
    }

    fn pull_piece(&mut self, act: Act, x: f32) {
        if let Act::Loud(index) = act {
            let aside = if self.settings.language.rtl() { SIDE } else { -SIDE };
            let part = ((x - aside - LOUD_X) / LOUD_W).clamp(0.0, 1.0);
            let first = self.sounds.lists[0].len().min(DEVICES);
            if let Some((name, loud)) = index.checked_sub(first).and_then(|i| self.control.mixer.get_mut(i)) {
                *loud = (part * 100.0).round() / 100.0;
                self.workers.player(PlayerCmd::App(name.clone(), *loud));
            }
            return;
        }
        // The same place as in `Pen::bar`.
        let part = ((x - 44.0) / (WIDE - 66.0)).clamp(0.0, 1.0);
        match act {
            Act::Track(Piece::Sound) => self.set_volume((part * 100.0).round() / 100.0),
            Act::Track(_) => self.set_light(part),
            _ => self.settings.piece_clear = (part * 100.0).round() as u8,
        }
    }

    pub fn do_piece(&mut self, act: Act, now: Instant) {
        let Some(center) = &mut self.control.center else { return };
        center.dirty = true;
        match act {
            Act::Piece(_) if center.editing => {}
            Act::Piece(piece) => self.press_piece(piece, now),
            Act::Prev => self.activate(Hit::Prev),
            Act::Play => self.activate(Hit::Play),
            Act::Next => self.activate(Hit::Next),
            Act::Mute(Piece::Sound) => self.activate(Hit::Mute),
            Act::Mute(_) => self.activate(Hit::ScreenDim),
            Act::Track(_) | Act::Loud(_) | Act::Clear | Act::Nothing => {}
            Act::Edit | Act::Done => {
                center.editing = act == Act::Edit;
                center.side = center.editing.then_some(Side::Add);
                self.arrange_center();
            }
            Act::More(piece) => {
                if let Some(mut center) = self.control.center.take() {
                    self.show_more(&mut center, piece);
                    self.control.center = Some(center);
                }
            }
            Act::Row(index) => {
                if let Some(Side::More(piece)) = center.side {
                    self.press_line(piece, index, now);
                }
            }
            Act::Programs => {
                self.close_center();
                self.open_page(Panel::Programs);
            }
            Act::Badge(piece) => {
                if self.settings.pieces.list().contains(&piece) || has_room(self, piece) {
                    self.change_pieces(self.settings.pieces.turned(piece));
                }
            }
            Act::Colour(colour) => {
                self.settings.piece_tint = colour;
                self.settings.save();
            }
            Act::Usual => {
                let first = crate::settings::Settings::parse("");
                (self.settings.piece_tint, self.settings.piece_clear) = (first.piece_tint, first.piece_clear);
                self.change_pieces(first.pieces);
            }
        }
    }

    /// Open the sheet of a piece, or close it. Windows has its own for the radios,
    /// and it asks for the passwords.
    fn show_more(&mut self, center: &mut Center, piece: Piece) {
        let page = match piece {
            Piece::Wifi if self.control.wifi.is_some() => Some("ms-availablenetworks:"),
            Piece::Wifi => Some("ms-settings:network"),
            Piece::Bluetooth => Some("ms-settings:bluetooth"),
            _ => None,
        };
        if let Some(page) = page {
            center.close();
            system::open_folder(std::path::Path::new(page));
        } else if piece.has_more() {
            let side = Some(Side::More(piece));
            center.side = if center.side == side { None } else { side };
            center.dirty = true;
            if piece == Piece::Sound {
                self.workers.player(PlayerCmd::Mixer);
            }
        }
    }

    /// What the lines of `lines_of` do.
    fn press_line(&mut self, piece: Piece, index: usize, now: Instant) {
        match piece {
            Piece::Sound | Piece::Mic => self.use_sound(piece == Piece::Mic, index),
            Piece::Timer => {
                if let Some(minutes) = FOCUS_LENGTHS.get(index) {
                    self.activate(Hit::FocusReset);
                    self.set_minutes(*minutes);
                    self.start_timer(now);
                }
            }
            Piece::Modes => {
                self.close_center();
                self.start_mode(index, now);
            }
            Piece::Power => {
                self.close_center();
                // With a minute to cancel it, as when it is said.
                let order = ["restart", "shut down"].get(index.wrapping_sub(1)).and_then(|said| orders::understand(said, self.clock_now()));
                match order {
                    Some(order) => self.obey(order, now),
                    None => system::sleep(),
                }
            }
            _ => {}
        }
    }

    pub fn set_mixer(&mut self, mixer: Vec<(String, f32)>) {
        // Not while one of them is pulled.
        let pulled = self.control.center.as_ref().is_some_and(|c| matches!(c.pressed, Some(Act::Loud(_))));
        if !pulled {
            self.control.mixer = mixer;
        }
    }

    /// The center shows how warm it is, or how fast the network is.
    pub fn center_senses(&self) -> bool {
        self.control.center.is_some() && shown(self).iter().any(|p| matches!(p, Piece::Heat | Piece::Net | Piece::Wifi))
    }

    fn change_pieces(&mut self, pieces: Pieces) {
        self.settings.pieces = pieces;
        self.settings.save();
        self.arrange_center();
    }

    fn press_piece(&mut self, piece: Piece, now: Instant) {
        if !sign(self, piece).1 {
            return;
        }
        // What opens something, or needs a free screen, closes this first.
        use Piece::*;
        if matches!(piece, Lock | Shot | Project | Calculator | Tasks | Island | Weather | Prayer | Song | Rest | App(_)) {
            self.close_center();
        }
        match piece {
            Piece::Light | Piece::Sound | Piece::Heat | Piece::Net => {}
            Piece::Rest => self.start_rest(),
            Piece::Song => self.open_page(Panel::Home),
            Piece::Weather | Piece::Prayer => self.open_page(Panel::Today),
            Piece::Timer => self.activate(Hit::FocusStart),
            Piece::Modes | Piece::Power => self.do_piece(Act::More(piece), now),
            Piece::Awake => {
                self.control.awake = !self.control.awake;
                system::keep_awake(self.control.awake);
            }
            Piece::App(id) => {
                if let Some(program) = self.programs.iter().find(|p| p.id == id).cloned() {
                    self.workers.open_program(program);
                }
            }
            Piece::Wifi if self.control.wifi.is_none() => self.do_piece(Act::More(piece), now),
            Piece::Wifi => self.set_radio(true, self.control.wifi != Some(true)),
            Piece::Bluetooth => self.set_radio(false, self.control.bluetooth != Some(true)),
            Piece::Flight if self.control.flies() => {
                let (wifi, bluetooth) = self.control.before;
                // It was not this program that switched them off.
                let all = !wifi && !bluetooth;
                for (radio, back) in [(true, wifi || all), (false, bluetooth || all)] {
                    if back {
                        self.set_radio(radio, true);
                    }
                }
            }
            Piece::Flight => {
                self.control.before = (self.control.wifi == Some(true), self.control.bluetooth == Some(true));
                let (wifi, bluetooth) = self.control.before;
                for (radio, was) in [(true, wifi), (false, bluetooth)] {
                    if was {
                        self.set_radio(radio, false);
                    }
                }
            }
            Piece::Silent => self.set_silent(!self.shows_nothing()),
            Piece::Gaming => self.activate(Hit::Switch(Switch::Gaming)),
            Piece::Mic => self.activate(Hit::MicMute),
            Piece::Lock => system::lock(),
            Piece::Shot => voice::take_screenshot(),
            Piece::Project => voice::press_soon(&[WINDOWS, b'P' as u16]),
            Piece::Tasks => voice::press_soon(&[0x11, 0x10, 0x1B]), // Ctrl, Shift and Esc.
            Piece::Dark => {
                self.control.dark = !self.control.dark;
                system::set_dark(self.control.dark);
            }
            Piece::Calculator => drop(system::explore(&format!("{}\\System32\\calc.exe", std::env::var("SystemRoot").unwrap_or_default()))),
            Piece::Island => self.open_page(Panel::Settings),
        }
    }

    /// The button turns at once. What Windows says later is what counts.
    fn set_radio(&mut self, wifi: bool, on: bool) {
        let radio = if wifi { &mut self.control.wifi } else { &mut self.control.bluetooth };
        if radio.is_some() {
            *radio = Some(on);
            self.workers.radio(RadioCmd::Set(wifi, on));
            self.control.next_radio = Some(Instant::now() + REFRESH);
        }
    }
}

const WM_MOUSELEAVE: u32 = 0x02A3;
/// The key with the sign of Windows.
const WINDOWS: u16 = 0x5B;

unsafe extern "system" fn bar_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() || !matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSELEAVE) {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_MOUSEMOVE {
        tell_leaving(hwnd);
    }
    (*app).on_bar_mouse(msg, lparam.0 as i16 as i32);
    LRESULT(0)
}

/// Windows sends a message when the mouse leaves.
unsafe fn tell_leaving(hwnd: HWND) {
    let mut leave = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
    let _ = TrackMouseEvent(&mut leave);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
    match msg {
        WM_MOUSEMOVE => {
            tell_leaving(hwnd);
            (*app).on_center_mouse(msg, x, y);
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            (*app).on_center_mouse(msg, x, y);
        }
        WM_LBUTTONUP => {
            (*app).on_center_mouse(msg, x, y);
            let _ = ReleaseCapture();
        }
        WM_RBUTTONUP => (*app).on_center_mouse(msg, x, y),
        WM_MOUSELEAVE => (*app).leave_center(false),
        WM_CAPTURECHANGED => (*app).leave_center(true),
        WM_MOUSEWHEEL => (*app).on_center_wheel((wparam.0 >> 16) as u16 as i16),
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
            let (editing, side) = (*app).control.center.as_ref().map_or((false, None), |center| (center.editing, center.side));
            if let (false, Some(Side::More(piece))) = (editing, side) {
                (*app).do_piece(Act::More(piece), Instant::now());
            } else if editing {
                (*app).do_piece(Act::Done, Instant::now());
            } else {
                (*app).close_center();
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_fill_the_rows() {
        let (places, rows) = lay_out(&Piece::USUAL);
        assert_eq!((places[0], places[1], places[2]), ((0, 0), (2, 0), (2, 1)), "the song, and two beside it");
        assert_eq!((places[3], places[6], places[7]), ((0, 2), (3, 2), (0, 3)));
        assert_eq!((places[11], places[12], places[13], rows), ((0, 4), (0, 5), (0, 6), 9));
        assert!(rows < ROWS, "there is room to add some");
        // A small one goes to the free place beside a large one.
        assert_eq!(lay_out(&[Piece::Mic, Piece::Sound, Piece::Lock]), (vec![(0, 0), (0, 1), (1, 0)], 2));
        assert_eq!(lay_out(&[Piece::Mic, Piece::Song, Piece::Wifi]).1, 3);
    }

    #[test]
    fn pieces_are_kept_in_their_order() {
        let usual = Pieces::parse(None);
        assert_eq!(usual.list(), Piece::USUAL);
        for piece in Piece::all().chain([Piece::App(u64::MAX), Piece::App(7)]) {
            assert_eq!(Piece::from_id(&piece.id()), Some(piece));
        }
        assert_eq!(Pieces::parse(Some("app:1f,app:x,lock")).text(), "app:1f,lock");
        assert_eq!(Pieces::parse(Some(&usual.text())), usual);
        let mine = Pieces::parse(Some("sound, lock,nothing,lock,song"));
        assert_eq!(mine.text(), "sound,lock,song");
        assert_eq!(mine.moved(Piece::Song, Piece::Sound).text(), "song,sound,lock");
        assert_eq!(mine.moved(Piece::Sound, Piece::Song).text(), "lock,song,sound");
        assert_eq!(mine.moved(Piece::Mic, Piece::Song), mine, "it is not there");
        assert_eq!(mine.turned(Piece::Lock).turned(Piece::Lock).text(), "sound,song,lock");
        assert_eq!(Pieces::parse(Some("mic")).turned(Piece::Mic).text(), "mic", "one stays");
    }

    #[test]
    fn a_colour_is_strong_enough_for_a_button() {
        assert_eq!(lively(rgb(120, 40, 30)), rgb(236, 78, 59));
        let grey = lively(rgb(90, 90, 90));
        assert!((grey >> 16 & 0xFF) <= 236, "it does not divide by nothing");
    }

    #[test]
    #[ignore = "shows a small red square in the corner of the screen for a moment"]
    fn live_left_out_of_pictures() {
        unsafe extern "system" fn plain(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        use windows::Win32::Graphics::GdiPlus::{GdiplusStartup, GdiplusStartupInput};
        let (mut token, input) = (0, GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() });
        unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        let mut target = GdiTarget::new(12, 12).unwrap();
        let hwnd = own_window(w!("NimbusTestSquare"), plain, WS_EX_NOACTIVATE, (0, 0, 12, 12)).unwrap();
        target.clear(12, 12);
        unsafe { std::slice::from_raw_parts_mut(target.bits as *mut u32, 144) }.fill(0xFFFF_0000);
        show_picture(hwnd, &target, 12, 12, 255);
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        let mut seen = || {
            std::thread::sleep(Duration::from_millis(60));
            copied(&mut target, 0, 0, 12, 12).unwrap()[..3] == [0, 0, 255]
        };
        let before = seen();
        let done = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
        let after = seen();
        let _ = unsafe { DestroyWindow(hwnd) };
        println!("in a picture before {before}, after {after}, {done:?}");
        assert!(before && !after);
    }

    #[test]
    fn flight_mode_needs_a_radio() {
        let radios = |wifi, bluetooth| Control { wifi, bluetooth, ..Default::default() }.flies();
        assert!(!radios(None, None) && !radios(Some(false), Some(true)));
        assert!(radios(Some(false), Some(false)) && radios(None, Some(false)));
    }
}
