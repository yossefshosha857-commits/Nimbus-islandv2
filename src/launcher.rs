// Nimbus Launchpad: the Windows key opens this instead of the Start menu. A
// small glass panel that rises from the Dock at the bottom, with the user's
// apps, a search field and the power buttons. It closes with Esc, a click
// outside, or the Windows key again.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetForegroundWindow, GetSystemMetrics, ShowWindow, SM_CXSCREEN, SM_CYSCREEN,
    SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL,
};

use crate::app::App;
use crate::control::{own_window, show_picture};
use crate::gfx::{Align, GdiTarget};
use crate::glass::Backdrop;
use crate::programs::Program;
use crate::system;
use crate::theme::{Body, Decor, Look};
use crate::util::{argb, ease_out, rgb};
use crate::widgets::icon;

const COMES: Duration = Duration::from_millis(220);
const GOES: Duration = Duration::from_millis(160);
/// The panel is small and stands above the Dock.
const WIDE_W: f32 = 780.0;
const WIDE_H: f32 = 470.0;
/// How far the panel rises while it opens, and the gap above the Dock.
const SLIDE: f32 = 16.0;
const DOCK_GAP: f32 = 18.0;
const COLS: usize = 5;
const ROWS: usize = 4;
const ICON: f32 = 40.0;
const CELL_W: f32 = 102.0;
const CELL_H: f32 = 82.0;
const WHITE: u32 = rgb(255, 255, 255);

/// What a click on the Launchpad does.
#[derive(Clone, Copy)]
enum Act {
    Search,
    App(usize),
    Power(u8),
}

pub struct Launcher {
    pub hwnd: HWND,
    pub target: GdiTarget,
    pub size: (i32, i32),
    scale: f32,
    opened: Instant,
    pub closing: Option<Instant>,
    query: String,
    selected: usize,
    version: u32,
    pending_power: Option<(u8, Instant)>,
    pos: Option<(f32, f32)>,
    apps: Vec<Program>,
    shown: Vec<Program>,
    hits: Vec<(Act, [f32; 4])>,
    key: u64,
    /// Where the panel stands inside its window at this moment.
    panel_y: f32,
    /// It has been in front at least once, so losing the focus closes it.
    activated: bool,
    /// The screen behind it, taken just before it opens, like the Dock's glass.
    back: Option<Backdrop>,
    /// Left and top of the window on the screen, in pixels.
    at: (i32, i32),
}

impl Launcher {
    fn new(app: &mut App) -> Option<Box<Launcher>> {
        let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let scale = (sh as f32 / 1080.0).max(0.75)
            .min(sw as f32 / WIDE_W).min(sh as f32 / (WIDE_H + DOCK_GAP));
        let (w, h) = ((WIDE_W * scale).round() as i32, ((WIDE_H + SLIDE) * scale).round() as i32);
        // It comes out of the Dock: its bottom rests just above the Dock bar and
        // it is centred on it. Without a Dock it rises from the bottom of the screen.
        let bar = app.control.dock.as_ref().map(|d| d.bar_on_screen()).filter(|b| b.2 > 1);
        let (x, y) = match bar {
            Some((bx, by, bw, _)) => (
                (bx + bw / 2 - w / 2).clamp(0, (sw - w).max(0)),
                by - ((WIDE_H + DOCK_GAP) * scale).round() as i32,
            ),
            None => ((sw - w) / 2, sh - ((WIDE_H + DOCK_GAP) * scale).round() as i32),
        };
        let y = y.clamp(0, (sh-h).max(0));
        let mut target = GdiTarget::new(w, h)?;
        // The launcher is not on the screen yet, so this is what is behind it.
        let back = capture(&mut target, x, y, w, h, scale);
        let apps = catalog(&app.programs, app.installed.as_deref().unwrap_or_default());
        if app.installed.is_none() {
            app.workers.programs(crate::workers::ProgramCmd::List);
        }
        let hwnd = own_window(w!("NimbusLaunchpad"), launcher_proc, WINDOW_EX_STYLE(0), (x, y, w, h))?;
        Some(Box::new(Launcher {
            hwnd,
            target,
            size: (w, h),
            scale,
            opened: Instant::now(),
            closing: None,
            query: String::new(),
            selected: 0,
            version: app.programs_version,
            pending_power: None,
            pos: None,
            shown: apps.clone(),
            apps,
            hits: Vec::new(),
            key: 0,
            panel_y: 0.0,
            activated: false,
            back,
            at: (x, y),
        }))
    }

    fn refresh(&mut self) {
        self.shown = matching(&self.apps, &self.query);
        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
    }

    fn seen(&self, now: Instant) -> f32 {
        let part = |since: Instant, long: Duration| (now.saturating_duration_since(since).as_secs_f32() / long.as_secs_f32()).min(1.0);
        ease_out(part(self.opened, COMES)) * self.closing.map_or(1.0, |at| 1.0 - part(at, GOES))
    }

    fn key_of(&self, app: &App) -> u64 {
        let mut h = DefaultHasher::new();
        (&self.query, self.selected, app.settings.language, app.programs_version, app.notices_version).hash(&mut h);
        self.pending_power.map(|p| p.0).hash(&mut h);
        (app.unread(), app.notices.first().map(|n| n.id)).hash(&mut h);
        app.program_icons.values().flatten().count().hash(&mut h);
        if let Some((x, y)) = self.pos {
            ((x / 4.0) as i32, (y / 4.0) as i32).hash(&mut h);
        }
        h.finish()
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Act> {
        self.hits
            .iter()
            .find(|(_, r)| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3])
            .map(|(act, _)| *act)
    }

    fn paint(&mut self, app: &mut App, now: Instant) {
        let (w, h) = self.size;
        let wide = w as f32 / self.scale;
        let high = WIDE_H;
        self.target.clear(w, h);
        let part = ease_out((now.saturating_duration_since(self.opened).as_secs_f32() / COMES.as_secs_f32()).min(1.0));
        // It starts down at the Dock and rises to its place above it.
        let off = (1.0 - part) * SLIDE;
        self.panel_y = off;
        self.target.set_transform(self.scale, 0.0, off * self.scale);
        self.hits.clear();
        let l = app.settings.language;
        let unread_total = app.unread();
        let recent: Vec<(String, String)> = app
            .notices
            .iter()
            .filter(|n| n.unread)
            .take(4)
            .map(|n| (n.notice.app.clone(), n.notice.title.clone()))
            .collect();
        let mut c = self.target.canvas(&mut app.fonts, 0.0);
        // The panel itself is real glass, like the Dock: it blurs what is behind
        // it and bends the light at its edge. It has no shadow of its own, so it
        // fits in the window.
        let look = glass_look();
        let back = self.back.as_ref().map(|b| (b, self.at.0, self.at.1));
        c.panel(&look, back, 0.0, 0.0, wide, high, 24.0, 0.0, 1.0, false);

        // The app grid and its controls stand on the left; the notifications
        // panel stands on the right.
        const MARGIN: f32 = 18.0;
        const SIDEBAR: f32 = 220.0;
        let left_w = (wide - SIDEBAR - MARGIN * 2.0 - 14.0).max(340.0);
        let left_x = MARGIN;

        // Search field.
        let (fx, fy) = (left_x, 16.0);
        let field_w = left_w;
        c.fill_round(fx, fy, field_w, 40.0, 20.0, argb(86, 10, 16, 30));
        c.stroke_round(fx + 0.5, fy + 0.5, field_w - 1.0, 39.0, 19.5, 1.0, argb(110, 255, 255, 255));
        self.hits.push((Act::Search, [fx, fy, field_w, 40.0]));
        c.icon(icon::SEARCH, fx + 22.0, fy + 20.0, 16.0, argb(205, 232, 238, 255));
        if self.query.is_empty() {
            let hint = l.t("Search apps", "ابحث عن تطبيق");
            c.text(hint, fx + 40.0, fy + 10.0, field_w - 58.0, 20.0, 13.5, 0, argb(190, 240, 244, 255), Align::Left);
        } else {
            let caret = if (now.elapsed().as_millis() / 500) % 2 == 0 { "│" } else { "" };
            let text = format!("{}{}", self.query, caret);
            c.text(&text, fx + 40.0, fy + 10.0, field_w - 58.0, 20.0, 13.5, 1, WHITE, Align::Left);
        }

        // Apps in a grid.
        let grid_w = COLS as f32 * CELL_W;
        let gx = left_x + (left_w - grid_w) / 2.0;
        let gy = 66.0;
        let mouse = self.pos;
        for row in 0..ROWS {
            for col in 0..COLS {
                let i = page_start(self.selected) + row * COLS + col;
                let Some(program) = self.shown.get(i).cloned() else { break };
                let (x, y) = (gx + col as f32 * CELL_W, gy + row as f32 * CELL_H);
                let hovered = mouse.is_some_and(|(px, py)| px >= x && px < x + CELL_W && py >= y && py < y + CELL_H);
                let chosen = i == self.selected;
                if hovered || chosen {
                    c.fill_round(x + 4.0, y + 2.0, CELL_W - 8.0, CELL_H - 8.0, 14.0, argb(if hovered { 70 } else { 46 }, 10, 16, 30));
                    c.stroke_round(x + 4.5, y + 2.5, CELL_W - 9.0, CELL_H - 9.0, 13.5, 1.0, argb(125, 220, 238, 255));
                }
                let ix = x + (CELL_W - ICON) / 2.0;
                let iy = y + 6.0;
                app.ask_for_icon(&program, true);
                if let Some(Some(picture)) = app.program_icons.get(&(program.id, true)) {
                    c.draw_picture(picture, ix, iy, ICON, ICON);
                } else {
                    c.fill_round(ix, iy, ICON, ICON, 13.0, argb(225, 66, 76, 108));
                    c.icon(icon::APP, ix + ICON / 2.0, iy + ICON / 2.0, ICON * 0.56, argb(230, 240, 244, 255));
                }
                let name = program.name.as_str();
                c.text(name, x + 4.0, iy + ICON + 4.0, CELL_W - 8.0, 16.0, 10.5, if hovered || chosen { 1 } else { 0 }, WHITE, Align::Center);
                self.hits.push((Act::App(i), [x, y, CELL_W, CELL_H - 6.0]));
            }
        }
        if self.shown.is_empty() {
            let empty = l.t("No app with this name", "لا يوجد تطبيق بهذا الاسم");
            c.text(empty, left_x, gy + 120.0, left_w, 24.0, 14.0, 0, argb(170, 235, 240, 255), Align::Center);
        }

        // Power buttons.
        let power: [(u8, char, &str, &str); 5] = [
            (0, icon::LOCKED, "Lock", "قفل"),
            (1, icon::CRESCENT, "Sleep", "نوم"),
            (2, icon::RESET, "Restart", "إعادة تشغيل"),
            (3, icon::POWER, "Shut down", "إيقاف التشغيل"),
            (4, icon::CLOCK, "Hibernate", "إسبات"),
        ];
        let (ph, gap) = (34.0, 6.0);
        let pw = ((left_w - (power.len() - 1) as f32 * gap) / power.len() as f32).max(40.0);
        let total = power.len() as f32 * pw + (power.len() - 1) as f32 * gap;
        let px0 = left_x + (left_w - total).max(0.0) / 2.0;
        let py = 404.0;
        for (n, (which, sign, en, ar)) in power.into_iter().enumerate() {
            let x = px0 + n as f32 * (pw + gap);
            let hovered = mouse.is_some_and(|(mx, my)| mx >= x && mx < x + pw && my >= py && my < py + ph);
            c.fill_round(x, py, pw, ph, 17.0, argb(if hovered { 130 } else { 70 }, 10, 16, 30));
            c.stroke_round(x + 0.5, py + 0.5, pw - 1.0, ph - 1.0, 16.5, 1.0, argb(if hovered { 185 } else { 95 }, 235, 244, 255));
            c.icon(sign, x + 14.0, py + ph / 2.0, 14.0, WHITE);
            let title = if self.pending_power.is_some_and(|p| p.0 == which) { l.t("Confirm?", "تأكيد؟") } else { l.t(en, ar) };
            c.text(title, x + 25.0, py + 9.0, pw - 29.0, 18.0, 10.0, 1, WHITE, Align::Left);
            self.hits.push((Act::Power(which), [x, py, pw, ph]));
        }
        let hint = l.t("Type to search  ·  Enter opens  ·  Esc closes", "اكتب للبحث  ·  Enter يفتح  ·  Esc يقفل");
        let count = self.shown.len().div_ceil(COLS*ROWS);
        let hint = if count > 1 {
            format!("{} / {}    ·    {}", self.selected/(COLS*ROWS)+1, count, l.t("Scroll for apps  ·  Enter opens", "مرّر للمزيد  ·  Enter للفتح"))
        } else { hint.to_owned() };
        c.text(&hint, left_x, 446.0, left_w, 16.0, 10.0, 0, argb(180, 238, 244, 255), Align::Center);

        // Notifications panel on the right, with the count at its bottom right.
        let (sx, sy) = (wide - MARGIN - SIDEBAR, 16.0);
        let sh = high - 32.0;
        c.fill_round(sx, sy, SIDEBAR, sh, 20.0, argb(64, 10, 16, 30));
        c.stroke_round(sx + 0.5, sy + 0.5, SIDEBAR - 1.0, sh - 1.0, 19.5, 1.0, argb(90, 255, 255, 255));
        c.icon(icon::BELL, sx + 22.0, sy + 24.0, 16.0, argb(220, 235, 240, 255));
        c.text(l.t("Notifications", "الإشعارات"), sx + 38.0, sy + 13.0, SIDEBAR - 82.0, 22.0, 13.0, 1, WHITE, Align::Left);
        if unread_total > 0 {
            let label = if unread_total > 9 { "9+".to_string() } else { unread_total.to_string() };
            let bw = (c.measure(&label, 10.0, 1) + 11.0).max(18.0);
            let bx = sx + SIDEBAR - 12.0 - bw;
            c.fill_round(bx, sy + 15.0, bw, 18.0, 9.0, argb(245, 255, 59, 48));
            c.text(&label, bx, sy + 18.0, bw, 14.0, 10.0, 1, WHITE, Align::Center);
        }
        c.fill_rect(sx + 12.0, sy + 46.0, SIDEBAR - 24.0, 1.0, argb(50, 255, 255, 255));
        if recent.is_empty() {
            c.icon(icon::BELL, sx + SIDEBAR / 2.0, sy + 180.0, 28.0, argb(90, 220, 230, 255));
            let none = l.t("No new notifications", "لا توجد إشعارات جديدة");
            c.text(none, sx + 12.0, sy + 206.0, SIDEBAR - 24.0, 20.0, 12.0, 0, argb(170, 230, 238, 255), Align::Center);
        } else {
            let mut y = sy + 56.0;
            for (app_name, title) in &recent {
                c.fill_round(sx + 10.0, y, SIDEBAR - 20.0, 50.0, 12.0, argb(58, 10, 16, 30));
                let who = if app_name.is_empty() { l.t("Notification", "إشعار") } else { app_name.as_str() };
                let what = if title.is_empty() { l.t("New notification", "إشعار جديد") } else { title.as_str() };
                c.text(who, sx + 20.0, y + 6.0, SIDEBAR - 40.0, 16.0, 10.5, 1, argb(210, 180, 220, 255), Align::Left);
                c.text(what, sx + 20.0, y + 23.0, SIDEBAR - 40.0, 20.0, 11.5, 0, WHITE, Align::Left);
                y += 56.0;
            }
        }
        if unread_total > 0 {
            let summary = l.notices(unread_total);
            c.text(&summary, sx + 12.0, sy + sh - 32.0, SIDEBAR - 24.0, 20.0, 11.5, 1, argb(235, 190, 225, 255), Align::Right);
        } else {
            let quiet = l.t("All caught up", "كله متابَع");
            c.text(quiet, sx + 12.0, sy + sh - 32.0, SIDEBAR - 24.0, 20.0, 11.5, 0, argb(160, 225, 234, 250), Align::Right);
        }
    }
}

/// Clear dark glass, the same family as the Dock's glass.
fn glass_look() -> Look {
    Look {
        body: Body::Glass { tint: rgb(16, 20, 34), dark: 0.42, bright: 0.28, alone: 0.70 },
        line: argb(150, 240, 246, 255),
        line_w: 1.0,
        corner: 24.0,
        text: WHITE,
        light: false,
        mono: false,
        decor: Decor::None,
        accent: rgb(84, 168, 255),
    }
}

/// Take the screen behind the place of the window, before the window is shown.
fn capture(target: &mut GdiTarget, x: i32, y: i32, w: i32, h: i32, scale: f32) -> Option<Backdrop> {
    unsafe {
        let screen = GetDC(None);
        let done = BitBlt(target.hdc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
        ReleaseDC(None, screen);
        done.ok()?;
        let pixels = std::slice::from_raw_parts(target.bits, w as usize * h as usize * 4);
        Backdrop::new(pixels, w as usize, h as usize, x, y, scale)
    }
}

fn page_start(selected: usize) -> usize { selected / (COLS*ROWS) * (COLS*ROWS) }

fn catalog(pinned: &[Program], installed: &[Program]) -> Vec<Program> {
    let mut seen = std::collections::HashSet::new();
    pinned.iter().chain(installed).filter(|p| !p.target.starts_with("nimbus:") && seen.insert(p.id)).cloned().collect()
}

/// The apps whose names contain every word of the query.
fn matching(apps: &[Program], query: &str) -> Vec<Program> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    apps.iter()
        .filter(|p| {
            let name = p.name.to_lowercase();
            words.iter().all(|w| name.contains(w))
        })
        .cloned()
        .collect()
}

impl Drop for Launcher {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

impl App {
    /// Open the Launchpad, or close it if it is open.
    pub fn toggle_launcher(&mut self) {
        if self.launcher.as_ref().is_some_and(|l| l.closing.is_none()) {
            self.close_launcher();
            return;
        }
        if self.launcher.is_some() || self.hud.is_some() {
            return;
        }
        self.close_center();
        self.end_rest();
        self.collapse();
        self.launcher = Launcher::new(self);
        let now = Instant::now();
        self.next_frame = now;
        self.tick_launcher(now);
        if let Some(l) = &self.launcher {
            let _ = unsafe { ShowWindow(l.hwnd, SW_SHOWNOACTIVATE) };
            system::take_focus(l.hwnd);
        }
    }

    pub fn close_launcher(&mut self) {
        if let Some(l) = &mut self.launcher {
            l.closing.get_or_insert(Instant::now());
        }
        self.next_frame = Instant::now();
    }

    fn launcher_hit(&mut self, act: Act) {
        match act {
            Act::Search => {}
            Act::App(i) => {
                let Some(program) = self.launcher.as_ref().and_then(|l| l.shown.get(i).cloned()) else { return };
                self.close_launcher();
                self.workers.open_program(program);
            }
            Act::Power(which) => {
                if let Some(l) = &mut self.launcher {
                    let now = Instant::now();
                    if !l.pending_power.is_some_and(|(id,until)| id == which && now < until) {
                        l.pending_power = Some((which,now + Duration::from_secs(4)));
                        self.next_frame = now;
                        return;
                    }
                }
                self.close_launcher();
                match which {
                    0 => system::lock(),
                    1 => system::sleep(),
                    2 => system::leave_now(true),
                    3 => system::leave_now(false),
                    _ => system::hibernate(),
                }
            }
        }
    }

    pub fn tick_launcher(&mut self, now: Instant) -> Option<Instant> {
        let mut l = self.launcher.take()?;
        if l.closing.is_some_and(|at| now >= at + GOES) {
            drop(l);
            self.next_gamewatch = now;
            return None;
        }
        // A click on another window takes the focus away: the panel closes.
        if unsafe { GetForegroundWindow() } == l.hwnd {
            l.activated = true;
        } else if l.activated && l.closing.is_none() && now >= l.opened + COMES + Duration::from_millis(120) {
            l.closing = Some(now);
        }
        let opening = now < l.opened + COMES + Duration::from_millis(20);
        if l.pending_power.is_some_and(|(_,until)| now >= until) { l.pending_power = None; }
        if l.version != self.programs_version {
            l.apps = catalog(&self.programs, self.installed.as_deref().unwrap_or_default());
            l.version = self.programs_version;
            l.refresh();
        }
        let key = l.key_of(self);
        if key != l.key || opening || l.closing.is_some() || l.panel_y != 0.0 {
            l.key = key;
            l.paint(self, now);
            show_picture(l.hwnd, &l.target, l.size.0, l.size.1, (l.seen(now) * 255.0) as u8);
        }
        let moving = opening || l.closing.is_some();
        self.launcher = Some(l);
        Some(now + if moving { self.fast_frame } else { Duration::from_millis(50) })
    }

    fn on_launcher_click(&mut self, x: i32, y: i32) {
        let Some(l) = &self.launcher else { return };
        if l.closing.is_some() {
            return;
        }
        let (lx, ly) = (x as f32 / l.scale, y as f32 / l.scale - l.panel_y);
        if let Some(act) = l.hit_at(lx, ly) {
            self.launcher_hit(act);
        }
    }

    fn on_launcher_move(&mut self, x: i32, y: i32) {
        if let Some(l) = &mut self.launcher {
            l.pos = Some((x as f32 / l.scale, y as f32 / l.scale - l.panel_y));
        }
    }

    fn on_launcher_key(&mut self, vk: u16) {
        let Some(l) = &mut self.launcher else { return };
        if l.closing.is_some() {
            return;
        }
        l.pending_power = None;
        match vk {
            k if k == VK_ESCAPE.0 => self.close_launcher(),
            k if k == VK_RETURN.0 => {
                if let Some(program) = l.shown.get(l.selected).cloned() {
                    self.close_launcher();
                    self.workers.open_program(program);
                }
            }
            k if k == VK_BACK.0 => {
                l.query.pop();
                l.selected = 0;
                l.refresh();
            }
            k if [VK_DOWN.0, VK_RIGHT.0].contains(&k) => {
                if !l.shown.is_empty() {
                    l.selected = if k == VK_DOWN.0 { (l.selected+COLS).min(l.shown.len()-1) } else { (l.selected+1)%l.shown.len() };
                }
            }
            k if [VK_UP.0, VK_LEFT.0].contains(&k) => {
                if !l.shown.is_empty() {
                    l.selected = if k == VK_UP.0 { l.selected.saturating_sub(COLS) } else { (l.selected+l.shown.len()-1)%l.shown.len() };
                }
            }
            _ => {}
        }
    }

    fn on_launcher_char(&mut self, ch: char) {
        let Some(l) = &mut self.launcher else { return };
        if l.closing.is_some() || ch.is_control() || l.query.chars().count() >= 48 {
            return;
        }
        l.query.push(ch);
        l.selected = 0;
        l.refresh();
    }
}

unsafe extern "system" fn launcher_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_LBUTTONDOWN => (*app).on_launcher_click(lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32),
        WM_MOUSEMOVE => (*app).on_launcher_move(lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32),
        WM_MOUSEWHEEL => {
            if let Some(l) = &mut (*app).launcher {
                let first = page_start(l.selected);
                if (wparam.0 >> 16) as i16 > 0 {
                    l.selected = first.saturating_sub(COLS * ROWS);
                } else if first + COLS * ROWS < l.shown.len() {
                    l.selected = first + COLS * ROWS;
                }
                l.pending_power = None;
            }
        }
        WM_KEYDOWN => (*app).on_launcher_key(wparam.0 as u16),
        WM_CHAR => {
            if let Some(ch) = char::from_u32(wparam.0 as u32) {
                (*app).on_launcher_char(ch);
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
    #[ignore = "renders isolated sample app pages alongside settings previews"]
    fn settings_previews_launcher() {
        use crate::gfx::Picture;
        use crate::settings::Language;
        use windows::Win32::Foundation::RECT;
        crate::gfx::start_for_tests();
        let dir = std::path::PathBuf::from(std::env::var_os("NIMBUS_SHOTS").unwrap());
        let mut app = App::new(HWND::default(), RECT {left:0,top:0,right:1920,bottom:1080}).unwrap();
        let programs: Vec<_> = (0..23).map(|i| Program {
            name: format!("Sample {}", i+1), id: i, target: format!("nimbus:test{i}")
        }).collect();
        let now=Instant::now();
        let mut l = Launcher {
            hwnd: HWND::default(), target:GdiTarget::new(780,486).unwrap(), size:(780,486), scale:1.,
            opened:now-Duration::from_secs(1), closing:None, query:String::new(), selected:0,
            version:0,pending_power:None,pos:None,shown:programs.clone(),apps:programs,hits:vec![],
            key:0,panel_y:0.,activated:true,back:None,at:(0,0)
        };
        for (lang,tag) in [(Language::English,"en"),(Language::Arabic,"ar")] {
            app.settings.language=lang;
            l.selected=20;
            l.paint(&mut app,now);
            assert!(matches!(l.hit_at(65.,85.),Some(Act::App(20))));
            assert_eq!(l.hits.iter().filter(|(a,_)|matches!(a,Act::App(_))).count(),3);
            std::fs::write(dir.join(format!("{tag}-launcher.png")),Picture::snapshot(&l.target).unwrap()).unwrap();
        }
    }

    #[test]
    fn the_launchpad_finds_apps_by_name() {
        let apps = vec![
            Program { id: 1, name: "Brave Browser".into(), target: "x".into() },
            Program { id: 2, name: "Discord".into(), target: "y".into() },
        ];
        assert_eq!(catalog(&apps[..1], &apps).len(), 2);
        assert_eq!(page_start(19), 0);
        assert_eq!(page_start(20), 20);
        assert_eq!(page_start(47), 40);
        let found = matching(&apps, "brave");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Brave Browser");
        assert_eq!(matching(&apps, "  dis  ")[0].name, "Discord");
        assert!(matching(&apps, "none").is_empty());
        assert_eq!(matching(&apps, "").len(), 2);
    }

    #[test]
    fn the_panel_is_small_and_rises_from_the_dock() {
        assert!(WIDE_W < 900.0 && WIDE_H < 520.0, "smaller than the old centred panel");
        assert!(SLIDE > 0.0 && DOCK_GAP > SLIDE, "it rises from just above the Dock");
        assert!(COLS * ROWS >= 20, "the grid still shows plenty of apps");
    }

    #[test]
    fn the_panel_is_see_through_glass() {
        let look = glass_look();
        assert!(look.is_glass());
        let Body::Glass { dark, bright, alone, .. } = look.body else { unreachable!() };
        assert!(dark < 0.75 && bright < 0.75, "the screen behind shows through");
        assert!(alone > 0.0 && alone < 1.0, "it stays see-through without a picture");
    }
}
