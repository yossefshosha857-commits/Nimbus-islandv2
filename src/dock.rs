// Window counts and unread notifications use separate corners of each dock icon.

use std::mem::size_of;
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{SHAppBarMessage, APPBARDATA, ABE_BOTTOM, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DefWindowProcW, DestroyMenu, DestroyWindow, GetDesktopWindow,
    GetForegroundWindow, IsIconic, PostMessageW, SetForegroundWindow, ShowWindowAsync, TrackPopupMenu,
    UpdateLayeredWindow, MF_SEPARATOR, MF_STRING, SW_MINIMIZE, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, ULW_ALPHA, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST,
    WM_NULL, WM_RBUTTONUP, WS_EX_NOACTIVATE,
};

use crate::app::{App, Panel, Hit, DOCK};
use crate::glass::{self, Backdrop, Want};
use crate::theme::{mix, Palette};
use crate::widgets::{horizon, pulse};
use crate::util::fade;
use crate::control::own_window;
use crate::gfx::{Align, GdiTarget};
use crate::programs::Program;
use crate::util::{approach, argb, ease_out};
use crate::widgets::icon;
use crate::workers::ProgramCmd;

/// Where the bin of Windows is.
const BIN: &str = "shell:RecycleBinFolder";
/// The largest icon at rest, in logical pixels. It is the large icon of the apps.
const ICON: f32 = 40.0;
/// Growth of the icon under the mouse, and how far beside it the growth reaches.
const AMP: f32 = 0.36;
const SIG: f32 = 50.0;
const MAX_SCALE: f32 = 1.0 + AMP;
const GAP: f32 = 9.0;
const CLOCK: f32 = 96.0;
/// The extra room before the bin.
const SEP: f32 = 5.0;
const PAD_X: f32 = 10.0;
const BAR_H: f32 = 62.0;
/// The room below the bar, and between it and the edge above.
const BOTTOM: f32 = 6.0;
const SHADOW: f32 = 10.0;
/// Room above the bar for the largest icon and for the name of the one under the mouse.
const HEAD: f32 = 64.0;
const RADIUS: f32 = 21.0;
/// Includes the add button and optional bin.
const MAX_ITEMS: usize = 16;
const LEGACY_HOME: &str = "nimbus:home";
const ADD_APP: &str = "nimbus:add";

fn dock_scale(scale: f32, size: u8, width: i32) -> f32 {
    let factor = [0.80, 1.0, 1.22][size.min(2) as usize];
    // Allow room for a fully magnified group, not just the resting icons.
    let span = MAX_ITEMS as f32 * (ICON + GAP) + 2.0 * (PAD_X + SHADOW) + SEP + CLOCK + 110.0;
    (scale * factor).min(width.max(1) as f32 / span).max(0.1)
}

fn surface(c: &mut crate::gfx::Canvas, p: Palette, bounds: (f32, f32, f32, f32), glass: bool, pointer: Option<f32>) {
    let (x, y, w, h) = bounds;
    let r = (h * 0.41).min(RADIUS);
    if glass {
        for n in 1..=8 {
            let d = n as f32;
            c.fill_round(x - d, y + 4.0 - d, w + 2.0 * d, h + 2.0 * d, r + d, argb(7, 5, 5, 15));
        }
        c.fill_round(x, y, w, h, r, argb(150, 14, 18, 30));
        c.stroke_round(x + 1.0, y + 1.0, w - 2.0, h - 2.0, r - 1.0, 1.0, argb(28, 226, 236, 255));
        if let Some(mx) = pointer {
            let center = mx.clamp(x + h * 0.5, x + w - h * 0.5);
            for n in 1..=8 {
                c.fill_circle(center, y + h * 0.5, h * n as f32 * 0.055, argb(6, 212, 232, 255));
            }
        }
        c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r - 0.5, 1.0, argb(92, 240, 246, 255));
        return;
    }
    c.fill_round(x, y + 3.0, w, h, r, argb(42, 0, 0, 0));
    c.fill_round(x, y, w, h, r, fade(mix(p.bg, p.accent, 0.09), 0.97));
    c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r, 1.0, fade(p.text, 0.22));
}

/// Real Liquid Glass capsule painted directly from the blurred screen backdrop.
fn paint_real_glass(
    target: &GdiTarget,
    backdrop: &Backdrop,
    win_at: (i32, i32),
    scale: f32,
    bounds: (f32, f32, f32, f32),
    pointer: Option<f32>,
) {
    let (bx, by, bw, bh) = bounds;
    let r = (bh * 0.41).min(RADIUS);
    let sx = (bx * scale).floor() as i32;
    let sy = (by * scale).floor() as i32;
    let sw = (bw * scale).ceil() as i32;
    let sh = (bh * scale).ceil() as i32;
    let pad = (SHADOW * scale).ceil() as i32;
    let (x0, y0) = ((sx - pad).max(0), (sy - pad).max(0));
    let (x1, y1) = ((sx + sw + pad).min(target.max_w), (sy + sh + pad).min(target.max_h));
    if x1 <= x0 || y1 <= y0 || target.bits.is_null() {
        return;
    }
    let half_w = bw * 0.5;
    let half_h = bh * 0.5;
    let mid_x = bx + half_w;
    let mid_y = by + half_h;
    let inner_x = (half_w - r).max(0.0);
    let inner_y = (half_h - r).max(0.0);
    let mx = pointer.map(|m| m.clamp(bx + r, bx + bw - r));
    let stride = target.max_w as usize;
    let buf = unsafe { std::slice::from_raw_parts_mut(target.bits, (target.max_w * target.max_h * 4) as usize) };
    let bevel = 6.0f32;
    let throw = 3.0f32;
    for py in y0..y1 {
        let ly = py as f32 / scale;
        let dy = ly - mid_y;
        let qy = dy.abs() - inner_y;
        let top_t = ((ly - by) / bh.max(1.0)).clamp(0.0, 1.0);
        for px in x0..x1 {
            let lx = px as f32 / scale;
            let dx = lx - mid_x;
            let qx = dx.abs() - inner_x;
            let ox = qx.max(0.0);
            let oy = qy.max(0.0);
            let dist = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r;
            let idx = (py as usize * stride + px as usize) * 4;
            if dist > 1.0 {
                // Soft outer drop shadow beneath the capsule.
                let sdist = ((lx - mid_x).abs() - inner_x).max(0.0).hypot((ly - (mid_y + 3.0)).abs() - inner_y)
                    + (((lx - mid_x).abs() - inner_x).max((ly - (mid_y + 3.0)).abs() - inner_y)).min(0.0)
                    - r;
                if sdist < 10.0 {
                    let a = ((1.0 - (sdist.max(0.0) / 10.0)).powi(2) * 82.0).clamp(0.0, 255.0) as u8;
                    buf[idx] = a / 16;
                    buf[idx + 1] = a / 24;
                    buf[idx + 2] = a / 32;
                    buf[idx + 3] = a;
                }
                continue;
            }
            let cov = (0.5 - dist * scale * 0.85).clamp(0.0, 1.0);
            if cov <= 0.001 {
                continue;
            }
            let depth = (-dist).max(0.0);
            // Sample coordinates in backdrop space, with subtle edge refraction.
            let screen_x = win_at.0 as f32 + px as f32 - backdrop.left as f32;
            let screen_y = win_at.1 as f32 + py as f32 - backdrop.top as f32;
            let edge_k = (1.0 - (depth / bevel).min(1.0)).powi(2);
            let sample = if edge_k > 0.04 {
                let len = (dx * dx + dy * dy).sqrt().max(1.0);
                let (nx, ny) = (dx / len, dy / len);
                let bend_px = edge_k * throw * scale;
                let b_r = crate::glass::parts(backdrop.soft.at(screen_x - nx * bend_px * 1.15, screen_y - ny * bend_px * 1.15));
                let b_g = crate::glass::parts(backdrop.soft.at(screen_x - nx * bend_px, screen_y - ny * bend_px));
                let b_b = crate::glass::parts(backdrop.soft.at(screen_x - nx * bend_px * 0.85, screen_y - ny * bend_px * 0.85));
                let deep = crate::glass::parts(backdrop.deep.at(screen_x, screen_y));
                let mix_k = (edge_k * 0.72).clamp(0.0, 0.85);
                [
                    deep[0] * (1.0 - mix_k) + b_b[0] * mix_k,
                    deep[1] * (1.0 - mix_k) + b_g[1] * mix_k,
                    deep[2] * (1.0 - mix_k) + b_r[2] * mix_k,
                ]
            } else {
                let deep = crate::glass::parts(backdrop.deep.at(screen_x, screen_y));
                [deep[0], deep[1], deep[2]]
            };
            // Subtle cool smoke tint so icons pop over both bright and dark wallpapers.
            let tint_a = 0.64;
            let mut b = sample[0] * (1.0 - tint_a) + 34.0 * tint_a;
            let mut g = sample[1] * (1.0 - tint_a) + 22.0 * tint_a;
            let mut red = sample[2] * (1.0 - tint_a) + 18.0 * tint_a;
            // Top specular sheen and soft bottom bounce.
            let top_light = (1.0 - top_t).powi(3) * 0.095;
            let bot_bounce = top_t.powi(5) * 0.035;
            let sheen = top_light + bot_bounce;
            b += (255.0 - b) * sheen;
            g += (248.0 - g) * sheen;
            red += (242.0 - red) * sheen;
            // Mouse-following specular spot.
            if let Some(mx) = mx {
                let md = ((lx-mx).powi(2) + (ly-mid_y).powi(2)).sqrt();
                let spot = (1.0 - (md / (bh * 1.15)).min(1.0)).powi(2) * 0.07;
                b += (255.0 - b) * spot;
                g += (246.0 - g) * spot;
                red += (238.0 - red) * spot;
            }
            // Crisp liquid-glass inner rim.
            if depth < 1.35 {
                let rim = ((1.0 - depth / 1.35).powi(2)) * if top_t < 0.45 { 0.56 } else { 0.28 };
                b += (255.0 - b) * rim;
                g += (248.0 - g) * rim;
                red += (242.0 - red) * rim;
            }
            // Premultiplied BGRA.
            let alpha = (cov * 0.94).clamp(0.0, 1.0);
            buf[idx] = (b.clamp(0.0, 255.0) * alpha) as u8;
            buf[idx + 1] = (g.clamp(0.0, 255.0) * alpha) as u8;
            buf[idx + 2] = (red.clamp(0.0, 255.0) * alpha) as u8;
            buf[idx + 3] = (alpha * 255.0) as u8;
        }
    }
}

pub fn preview(app: &App, c: &mut crate::gfx::Canvas, left: f32, y: f32, width: f32, h: f32, now: Instant) {
    let (s, p) = (app.settings, app.palette);
    let step = [27.0, 32.0, 37.0][s.dock_size.min(2) as usize];
    let signs = [icon::FOLDER, icon::GLOBE, icon::EDIT, icon::CALENDAR, icon::ADD, icon::TRASH];
    let count = signs.len() - usize::from(!s.dock_bin);
    let w = step * count as f32 + 61.0;
    let x = left + (width - w) / 2.0;
    let cy = y + h / 2.0;
    surface(c, p, (x, cy - step * 0.63, w-50.0, step * 1.26), s.glass_dock, None);
    for (i, sign) in signs.iter().take(count).enumerate() {
        let cx = x + 6.0 + (i as f32 + 0.5) * step;
        {
            let k = if i == 1 && s.dock_zoom { 0.94 } else { 0.75 };
            let size = step * k;
            let mid = cy - (k - 0.75) * step * 0.5;
            let tone = [0xffdc9d53, 0xff4786ee, 0xff8970db, 0xffe45670, 0xff49516a, 0xff8896ac][i];
            c.fill_round(cx-size/2.0,mid-size/2.0,size,size,size*0.28,tone);
            c.icon(*sign,cx,mid,size*0.63,0xffffffff);
        }
    }
    c.fill_round(x+w-46.0,cy-step*0.63,46.0,step*1.26,step*0.4,0xe6192a38);
    c.text(&app.hour_and_minute(),x+w-46.0,cy-10.0,46.0,20.0,11.0,1,0xffffffff,Align::Center);
    if let Some(left)=pulse(app,now) {
        horizon(c,x+w-40.0,cy+step*0.43,34.0,left,p.accent);
    }
}

const RISE: f32 = 0.16;
const BOUNCE: f32 = 1.05;
const BOUNCE_H: f32 = 20.0;
const RUNNING_EVERY: Duration = Duration::from_millis(1200);
const SAME: Duration = Duration::from_millis(600);

fn win_w() -> f32 {
    MAX_ITEMS as f32 * (ICON * MAX_SCALE + GAP) + PAD_X * 2.0 + SHADOW * 2.0 + SEP + CLOCK
}

fn win_h() -> f32 {
    HEAD + BAR_H + BOTTOM + SHADOW
}

/// The room that the Dock keeps for itself at the bottom of the screen: the bar,
/// the room under it and its shadow. A maximised window ends above it.
fn room(scale: f32) -> i32 {
    ((win_h() - HEAD) * scale).ceil() as i32
}

/// The message that Windows sends to the Dock when the space of the taskbar changes.
const NOTICE: u32 = 0x8000 + 0x22;

/// Take the place of the taskbar in the work area of Windows, so that a maximised
/// window stops above the Dock instead of standing behind it.
fn reserve(hwnd: HWND, work: RECT, bottom: i32, scale: f32) {
    let room = room(scale);
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: NOTICE,
        uEdge: ABE_BOTTOM,
        rc: RECT { left: work.left, top: bottom - room, right: work.right, bottom },
        lParam: LPARAM(0),
    };
    unsafe {
        SHAppBarMessage(ABM_NEW, &mut data);
        SHAppBarMessage(ABM_QUERYPOS, &mut data);
        data.rc.top = bottom - room;
        data.rc.bottom = bottom;
        SHAppBarMessage(ABM_SETPOS, &mut data);
    }
}

/// Give the work area back to Windows.
fn release(hwnd: HWND) {
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    };
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut data);
    }
}

/// The bottom of the screen itself, where the taskbar of Windows stood before the
/// Dock took its place. If the bar there belongs to another program, the Dock stands
/// above it.
fn screen_bottom(work: windows::Win32::Foundation::RECT) -> i32 {
    if !crate::system::is_taskbar_hidden() {
        return work.bottom;
    }
    unsafe {
        let monitor = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !monitor.0.is_null() && GetMonitorInfoW(monitor, &mut info).as_bool() {
            info.rcMonitor.bottom
        } else {
            work.bottom
        }
    }
}

pub struct Dock {
    pub hwnd: HWND,
    pub target: GdiTarget,
    scale: f32,
    floating: bool,
    appearance: Option<(u32, u32, Option<u16>, bool, u16, bool, u32)>,
    /// Left and top on the screen.
    pub at: (i32, i32),
    /// Real blurred screen behind the Dock when `glass_dock` is enabled.
    backdrop: Option<Backdrop>,
    glass_want: Option<Want>,
    /// The apps that are shown, with the add button and bin at the end.
    catalog: Option<(u32, bool, bool)>,
    programs: Vec<Program>,
    /// Where each one stands: its left side and its size, in logical pixels of the window.
    places: Vec<(f32, f32)>,
    /// The bar itself: left, top, width and height.
    bar: (f32, f32, f32, f32),
    /// The places of the icons above the bar, for the mouse to pass through the rest.
    tops: Vec<(f32, f32, f32, f32)>,
    /// Where the mouse is, in logical pixels of the window.
    mouse: Option<f32>,
    /// How far the icons are grown, from 0 to 1.
    mag: f32,
    hover: Option<usize>,
    pressed: Option<(usize, f32)>,
    /// Apps that bounce: since when.
    bounce: Vec<(u64, Instant)>,
    /// The apps that have a window of their own, with how many.
    running: Vec<(u64, u32)>,
    unseen: Vec<usize>,
    clock_down: bool,
    next_running: Instant,
    ready: usize,
    created: Instant,
    last: Instant,
    dirty: bool,
}

impl Dock {
    fn new(app: &App) -> Option<Box<Dock>> {
        const CLASS: PCWSTR = w!("NimbusDock");
        let scale = dock_scale(app.scale, app.settings.dock_size, app.work.right - app.work.left);
        let (w, h) = ((win_w() * scale).ceil() as i32, (win_h() * scale).ceil() as i32);
        let bottom = screen_bottom(app.work);
        let at = ((app.work.left + app.work.right - w) / 2, bottom - h);
        let target = GdiTarget::new(w, h)?;
        let hwnd = own_window(CLASS, dock_proc, WS_EX_NOACTIVATE, (at.0, at.1, w, h))?;
        glass::set_dock_hwnd(hwnd.0 as isize);
        if !app.settings.dock_float && !app.control.dock_edge {
            reserve(hwnd, app.work, bottom, scale);
        }
        let now = Instant::now();
        Some(Box::new(Dock {
            hwnd,
            target,
            scale,
            floating: app.settings.dock_float || app.control.dock_edge,
            appearance: None,
            catalog: None,
            at,
            backdrop: None,
            glass_want: None,
            programs: Vec::new(),
            places: Vec::new(),
            bar: (0.0, 0.0, 0.0, 0.0),
            tops: Vec::new(),
            mouse: None,
            mag: 0.0,
            hover: None,
            pressed: None,
            bounce: Vec::new(),
            running: Vec::new(),
            unseen: Vec::new(),
            clock_down: false,
            next_running: now,
            ready: 0,
            created: now,
            last: now,
            dirty: true,
        }))
    }

    /// The bar of the Dock on the screen, in pixels: left, top, width and height.
    pub fn bar_on_screen(&self) -> (i32, i32, i32, i32) {
        let (bx, by, bw, bh) = self.bar;
        (
            self.at.0 + (bx * self.scale).round() as i32,
            self.at.1 + (by * self.scale).round() as i32,
            (bw * self.scale).round() as i32,
            (bh * self.scale).round() as i32,
        )
    }

    #[cfg(test)]
    pub fn sample(app: &mut App, now: Instant) -> Vec<u8> {
        let mut dock = Self::new_for_tests().unwrap();
        dock.created = now - Duration::from_secs(1);
        dock.programs = Self::wanted(app);
        for (i, program) in dock.programs.iter().enumerate() {
            if i % 2 == 1 && !matches!(program.target.as_str(),BIN|ADD_APP) {
                dock.running.push((program.id, 1));
            }
            app.program_icons.insert((program.id, true), program.icon(64.0));
        }
        app.settings.glass_dock = true;
        let (w,h) = (dock.target.max_w as usize,dock.target.max_h as usize);
        let pixels = [110,68,34,255].repeat(w*h);
        dock.backdrop = Backdrop::new(&pixels,w,h,0,0,1.0);
        assert!(dock.programs.iter().all(|p| p.target != LEGACY_HOME));
        dock.running.insert(0,(dock.programs[1].id,2));
        dock.unseen = vec![0,3,1];
        dock.paint(app, now);
        let still = crate::gfx::Picture::snapshot(&dock.target).unwrap();
        let (x,size)=dock.places[2];
        app.control.dock = Some(dock);
        app.on_dock_mouse(WM_MOUSEMOVE,(x+size/2.0) as i32, (HEAD+25.0) as i32);
        let mut dock=app.control.dock.take().unwrap();
        dock.mag=1.0;
        dock.paint(app,now);
        assert_eq!(dock.hover,Some(2));
        assert!(dock.places[2].1>size);
        let hover=crate::gfx::Picture::snapshot(&dock.target).unwrap();
        std::fs::write(std::path::PathBuf::from(std::env::var_os("NIMBUS_SHOTS").unwrap()).join("hover.png"),hover).unwrap();
        app.control.dock = Some(dock);
        app.on_dock_mouse(LEAVES,0,0);
        let mut dock = app.control.dock.take().unwrap();
        assert!(dock.hover.is_none() && dock.mouse.is_none());
        dock.next_running = now + Duration::from_secs(5);
        let mut last = dock.places[2].1;
        for frame in 1..=32 {
            dock.step(app, now + Duration::from_millis(frame * 16));
            assert!(dock.places[2].1 <= last);
            last = dock.places[2].1;
        }
        assert_eq!(last, size);
        still
    }

    /// The apps that the Dock shows: those of the Apps page, or the first ones that
    /// are installed when the user has none, plus the `+` button and optional bin.
    fn wanted(app: &App) -> Vec<Program> {
        let own = if app.programs.is_empty() { app.installed.as_deref().unwrap_or_default() } else { &app.programs };
        let mut list = Vec::with_capacity(MAX_ITEMS);
        let reserved = 1 + usize::from(app.settings.dock_bin);
        let limit = MAX_ITEMS - reserved;
        list.extend(own.iter().filter(|p| p.target != BIN && p.target != LEGACY_HOME && p.target != ADD_APP && !p.name.eq_ignore_ascii_case("Nimbus Island")).take(limit).cloned());
        list.extend(Program::new(app.t("Add app", "إضافة برنامج"), ADD_APP));
        if app.settings.dock_bin {
            list.extend(Program::new(app.t("Recycle Bin", "سلة المحذوفات"), BIN));
        }
        list
    }

    /// Where every icon stands now, and how wide the bar is.
    fn layout(&self, mouse: Option<f32>) -> (Vec<(f32, f32)>, f32, f32) {
        let n = self.programs.len();
        if n == 0 {
            return (Vec::new(), 0.0, self.target.max_w as f32 / self.scale / 2.0);
        }
        let bin = self.programs.iter().position(|p| p.target == BIN);
        let gap = |i: usize| if i == 0 { 0.0 } else if Some(i) == bin { GAP + SEP } else { GAP };
        // The places at rest, around the middle of the window.
        let mut wide = CLOCK + PAD_X * 2.0 + n as f32 * ICON;
        for i in 0..n {
            wide += gap(i);
        }
        let mut base = Vec::with_capacity(n);
        let mut x = -wide / 2.0 + PAD_X;
        for i in 0..n {
            x += gap(i);
            base.push(x + ICON / 2.0);
            x += ICON;
        }
        let middle = self.target.max_w as f32 / self.scale / 2.0;
        let mut sizes = vec![ICON; n];
        if let (Some(mx), true) = (mouse.map(|m| m - middle), self.mag > 0.0) {
            for i in 0..n {
                let d = (mx - base[i]) / SIG;
                sizes[i] = ICON * (1.0 + AMP * self.mag * (-0.5 * d * d).exp());
            }
        }
        let mut total = CLOCK + PAD_X * 2.0 + sizes.iter().sum::<f32>();
        for i in 0..n {
            total += gap(i);
        }
        let mut places = Vec::with_capacity(n);
        let mut x = middle - total / 2.0 + PAD_X;
        for i in 0..n {
            x += gap(i);
            places.push((x, sizes[i]));
            x += sizes[i];
        }
        (places, total, middle - total / 2.0)
    }

    fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        let (bx, by, bw, bh) = self.bar;
        if x < bx - 2.0 || x > bx + bw + 2.0 || y < by - 34.0 || y > by + bh {
            return None;
        }
        self.places.iter().position(|(left, size)| x >= *left - GAP/2.0 && x <= *left + *size + GAP/2.0)
    }

    /// Does the mouse point at the bar or at one of the icons above it? A right click
    /// there opens the settings.
    fn hits(&self, x: f32, y: f32) -> bool {
        let (bx, by, bw, bh) = self.bar;
        let on_bar = x >= bx - 1.0 && x <= bx + bw + 1.0 && y >= by - 1.0 && y <= by + bh + 1.0;
        on_bar || self.item_at(x, y).is_some()
    }

    /// Does the mouse point at the bar or at one of the icons? Everywhere else the
    /// Dock lets a click through to what is below it.
    fn over(&self, x: f32, y: f32) -> bool {
        let (bx, by, bw, bh) = self.bar;
        let on_bar = x >= bx - 1.0 && x <= bx + bw + 1.0 && y >= by - 1.0 && y <= by + bh + 1.0;
        on_bar || self.tops.iter().any(|(tx, ty, tw, th)| x >= *tx && x <= tx + tw && y >= *ty && y <= ty + th)
    }

    /// Follow the visible icons, including zoom, and the route from the screen
    /// edge to the final bar position while the entrance animation is running.
    fn keeps_edge_open(&self, x: f32, y: f32) -> bool {
        let (left, _, width, _) = self.bar;
        self.over(x,y) || (width > 0.0 && x >= left && x <= left+width && y >= HEAD && y < win_h())
    }

    /// Move everything on by one step and draw it when something has changed.
    fn step(&mut self, app: &mut App, now: Instant) -> Option<Instant> {
        let dt = now.duration_since(self.last).as_secs_f32().clamp(0.001, 0.05);
        self.last = now;
        let appearance = (
            app.palette.bg,
            app.palette.accent,
            pulse(app, now),
            app.settings.glass_dock,
            app.local.wHour * 60 + app.local.wMinute,
            app.settings.clock24,
            app.notices_version,
        );
        let mut dirty = self.appearance != Some(appearance) || self.bar.1 > HEAD;
        let notifications_changed = self.appearance.is_none_or(|old| old.6 != app.notices_version);
        self.appearance = Some(appearance);
        // Icon animation must not clone the whole list of paths and names per frame.
        let catalog = (app.programs_version, app.settings.dock_bin, app.settings.language.rtl());
        if self.catalog != Some(catalog) {
            self.catalog = Some(catalog);
            let wanted = Dock::wanted(app);
            if wanted.len() != self.programs.len()
                || wanted.iter().zip(&self.programs).any(|(a,b)| a.id != b.id || a.name != b.name) {
                self.programs = wanted;
                self.unseen.clear();
                self.pressed = None;
                self.hover = None;
                self.next_running = now;
                dirty = true;
            }
        }
        if notifications_changed || self.unseen.len() != self.programs.len() {
            self.unseen = self.programs.iter().map(|p| notice_count(p,&app.notices)).collect();
        }
        for program in &self.programs {
            if program.target != ADD_APP {
                app.ask_for_icon(program, true);
            }
        }
        let ready = self.programs.iter().filter(|p| matches!(app.program_icons.get(&(p.id, true)), Some(Some(_)))).count();
        if ready != self.ready {
            self.ready = ready;
            dirty = true;
        }
        if app.settings.glass_dock && self.mouse.is_some() && self.backdrop.is_some() {
            // Hold the clean backdrop while the pointer and magnified icons move.
            if self.glass_want.take().is_some() {
                app.workers.dock_glass(None);
            }
        } else if app.settings.glass_dock && !self.hwnd.0.is_null() && self.bar.2 > 1.0 {
            // Sample one fixed strip, never a moving rectangle following the zoom.
            let (bx, by, bw, bh) = (0.0, HEAD, win_w(), BAR_H);
            let area = RECT {
                left: self.at.0 + (bx * self.scale).floor() as i32,
                top: self.at.1 + (by * self.scale).floor() as i32,
                right: self.at.0 + ((bx + bw) * self.scale).ceil() as i32,
                bottom: self.at.1 + ((by + bh) * self.scale).ceil() as i32,
            };
            let want = Some(Want {
                area,
                scale: self.scale,
                fast: Duration::from_millis(350),
                slow: Duration::from_millis(1200),
                turn: 0,
                still: false,
            });
            if want != self.glass_want {
                self.glass_want = want;
                app.workers.dock_glass(want);
            }
        } else if self.glass_want.take().is_some() {
            self.backdrop = None;
            app.workers.dock_glass(None);
        }
        if now >= self.next_running {
            self.next_running = now + RUNNING_EVERY;
            let windows = crate::system::open_windows();
            let running: Vec<(u64, u32)> = self
                .programs
                .iter()
                .filter_map(|p| {
                    if matches!(p.target.as_str(), BIN | ADD_APP) {
                        return None;
                    }
                    let count = windows
                        .iter()
                        .filter(|w| matches_window(p, w) && crate::system::is_shown(w.window))
                        .count() as u32;
                    (count > 0).then_some((p.id, count))
                })
                .collect();
            if running != self.running {
                self.running = running;
                dirty = true;
            }
        }
        let target = if self.pressed.is_some() {
            self.mag
        } else if app.settings.dock_zoom && self.mouse.is_some() {
            1.0
        } else {
            0.0
        };
        if (self.mag - target).abs() > 0.002 {
            self.mag = approach(self.mag, target, dt, 15.0);
            if (self.mag - target).abs() <= 0.004 {
                self.mag = target;
            }
            dirty = true;
        }
        let bouncing = self.bounce.len();
        self.bounce.retain(|(_, at)| now.duration_since(*at).as_secs_f32() < BOUNCE);
        dirty |= bouncing != self.bounce.len();
        let rising = now.duration_since(self.created).as_secs_f32() < RISE;
        let moving = dirty || self.dirty || rising || !self.bounce.is_empty() || self.mag != target;
        if moving {
            self.paint(app, now);
        }
        if moving {
            Some(now + app.fast_frame)
        } else {
            Some(self.next_running.min(now + SAME))
        }
    }

    fn paint(&mut self, app: &mut App, now: Instant) {
        self.dirty = false;
        let scale = self.scale;
        let (w, h) = ((win_w() * scale).ceil() as i32, (win_h() * scale).ceil() as i32);
        self.target.clear(w, h);
        self.target.set_transform(scale, 0.0, 0.0);
        let clock = app.hour_and_minute().to_string();
        let mut c = self.target.canvas(&mut app.fonts, 0.0);

        let age = now.duration_since(self.created).as_secs_f32();
        let come = ease_out(age / RISE);
        let below = (1.0 - come) * (BAR_H + BOTTOM + 12.0);
        let (places, wide, left) = self.layout(self.pressed.map(|(_, x)| x).or(self.mouse));
        let bar_y = HEAD + below;
        if let Some(mx) = self.mouse {
            self.hover = places.iter().position(|(x, size)| mx >= x - GAP/2.0 && mx <= x + size + GAP/2.0);
        }
        self.places = places.clone();
        self.bar = (left, bar_y, wide, BAR_H);
        self.tops.clear();

        if wide > 0.0 && app.settings.glass_dock {
            if let Some(backdrop) = &self.backdrop {
                paint_real_glass(&self.target, backdrop, self.at, scale, (left, bar_y, wide - CLOCK, BAR_H), self.mouse);
            }
        }
        if wide > 0.0 {
            if !(app.settings.glass_dock && self.backdrop.is_some()) {
                surface(&mut c, app.palette, (left, bar_y, wide - CLOCK, BAR_H), app.settings.glass_dock, self.mouse);
            }
            let clock_x = left + wide - CLOCK + 8.0;
            let clock_w = CLOCK - 8.0;
            let ink = if app.settings.glass_dock { 0xffffffff } else { app.palette.text };
            let base = if app.settings.glass_dock {0xff111725} else {app.palette.bg};
            c.fill_round(clock_x,bar_y,clock_w,BAR_H,RADIUS,fade(mix(base,app.palette.accent,0.09),0.9));
            c.stroke_round(clock_x+0.5,bar_y+0.5,clock_w-1.0,BAR_H-1.0,RADIUS-0.5,1.0,fade(ink,0.25));
            c.text(&clock, clock_x, bar_y + 16.0, clock_w, 30.0, 15.0, 1, ink, Align::Center);
            let unread = app.unread();
            if unread > 0 {
                badge(&mut c,clock_x + clock_w - 10.0,bar_y + 8.0,&unread.to_string(),0xffe62f50,0xffffffff);
            }
            if let Some(remaining) = pulse(app, now) {
                horizon(&mut c, clock_x + 8.0, bar_y + BAR_H - 13.0, clock_w - 16.0, remaining, app.palette.accent);
            }
        }
        let bottom = bar_y + BAR_H - 10.0;
        let bin = self.programs.iter().position(|p| p.target == BIN);
        for i in 0..self.programs.len() {
            let (x, size) = places[i];
            let program = &self.programs[i];
            let jump = self
                .bounce
                .iter()
                .find(|(id, _)| *id == program.id)
                .map_or(0.0, |(_, at)| bounce(now.duration_since(*at).as_secs_f32()) * BOUNCE_H);
            let top = bottom - size - jump;
            self.tops.push((x, top, size, size));
            if Some(i) == bin && i > 0 {
                let sx = x - (GAP + SEP) / 2.0 - 0.5;
                c.fill_rect(sx, bar_y + 13.0, 1.0, BAR_H - 26.0, argb(80, 255, 255, 255));
            }
            if self.pressed.is_some_and(|(from, _)| i == from) {
                c.stroke_round(x - 3.0, top - 3.0, size + 6.0, size + 6.0, size * 0.32, 1.6, app.palette.accent);
            }
            if self.hover == Some(i) {
                c.fill_round(x - 3.0, top - 3.0, size + 6.0, size + 6.0, size * 0.32, fade(app.palette.accent, 0.10));
            }
            match app.program_icons.get(&(program.id, true)) {
                _ if program.target == ADD_APP => {
                    let ink = if app.settings.glass_dock { 0xffffffff } else { app.palette.text };
                    c.fill_round(x, top, size, size, size * 0.28, fade(ink, if self.hover == Some(i) { 0.22 } else { 0.12 }));
                    c.stroke_round(x + 0.5, top + 0.5, size - 1.0, size - 1.0, size * 0.28, 1.0, fade(ink, 0.26));
                    c.icon(icon::ADD, x + size / 2.0, top + size / 2.0, size * 0.48, ink);
                }
                Some(Some(picture)) => c.draw_picture(picture, x, top, size, size),
                _ if Some(i) == bin => {
                    c.fill_round(x, top, size, size, size * 0.24, argb(235, 236, 238, 244));
                    c.icon(icon::TRASH, x + size / 2.0, top + size / 2.0, size * 0.55, argb(255, 44, 44, 52));
                }
                _ => {
                    c.fill_round(x, top, size, size, size * 0.24, argb(235, 72, 74, 84));
                    c.icon(icon::APP, x + size / 2.0, top + size / 2.0, size * 0.58, argb(255, 240, 240, 245));
                }
            }
            let count = running_count(&self.running, program.id);
            if count > 0 {
                c.fill_round(x + size * 0.5 - 5.0, bar_y + BAR_H - 6.0, 10.0, 3.0, 1.5, app.palette.accent);
            }
            // How many windows of the app are open, at the lower left of its icon.
            if count > 1 {
                badge(&mut c, x + 6.0, top + size - 6.0, &count.to_string(), 0xffdae5ff, 0xff10172d);
            }
            // How many notifications of the app were not seen, at the upper right.
            let notes = self.unseen.get(i).copied().unwrap_or(0);
            if notes > 0 {
                let label = notes.to_string();
                badge(&mut c, x + size - 6.0, top + 6.0, &label, 0xffe62f50, 0xffffffff);
            }
        }
        // The name of the one under the mouse, in a small bubble above it.
        if let (Some(i), Some(_)) = (self.hover, self.mouse) {
            if let (Some(program), Some(&(x, size))) = (self.programs.get(i), places.get(i)) {
                let count = running_count(&self.running, program.id);
                let name = if count > 0 { format!("{} · {}", program.name, count) } else { program.name.clone() };
                let bubble = (c.measure(&name, 11.5, 1) + 18.0).min(win_w() - 8.0);
                let center = x + size / 2.0;
                let bx = (center - bubble / 2.0).clamp(2.0, win_w() - bubble - 2.0);
                let icon_top = self.tops.get(i).map_or(bar_y - 30.0, |t| t.1);
                let by = (icon_top - 28.0).max(2.0);
                c.fill_round(bx, by, bubble, 23.0, 11.5, argb(236, 46, 46, 54));
                c.stroke_round(bx + 0.5, by + 0.5, bubble - 1.0, 22.0, 11.0, 1.0, argb(70, 255, 255, 255));
                c.text(&name, bx, by + 1.0, bubble, 21.0, 11.5, 1, argb(255, 255, 255, 255), Align::Center);
            }
        }
        drop(c);
        if !self.hwnd.0.is_null() {
            show(self.hwnd, &self.target, (w, h), self.at);
        }
    }
}

/// The window goes with the Dock. Without this it stays on the screen, frozen,
/// after the Dock was put away.
impl Drop for Dock {
    fn drop(&mut self) {
        glass::set_dock_hwnd(0);
        if self.hwnd.0.is_null() {
            return;
        }
        if !self.floating {
            release(self.hwnd);
        }
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Move a pinned app one place earlier or later in the Dock.
fn shift(list: &mut [Program], id: u64, earlier: bool) -> bool {
    let Some(i) = list.iter().position(|p| p.id == id) else { return false };
    let j = if earlier { i.wrapping_sub(1) } else { i + 1 };
    if j < list.len() && i != j {
        list.swap(i, j);
        true
    } else {
        false
    }
}

/// Only pinned programs can move. The cloud, add button, bin and suggestions are not pins.
fn reorder(pins: &mut Vec<Program>, from: u64, to: u64) -> bool {
    let index = |id| pins.iter().position(|p| p.id == id && p.target != BIN && p.target != LEGACY_HOME && p.target != ADD_APP);
    let (Some(from), Some(to)) = (index(from), index(to)) else { return false };
    if from == to {
        return false;
    }
    let moved = pins.remove(from);
    pins.insert(to, moved);
    true
}

/// How high an icon jumps at this moment after it was clicked.
fn bounce(t: f32) -> f32 {
    if t < 0.0 || t >= BOUNCE {
        return 0.0;
    }
    let left = 1.0 - t / BOUNCE;
    (t / BOUNCE * std::f32::consts::PI * 4.0).sin().abs() * left.powf(1.2)
}

/// The window of this app that was used last.
fn window_of(program: &Program, windows: &[crate::system::OpenWindow]) -> Option<isize> {
    windows.iter().find(|w| matches_window(program, w) && crate::system::is_shown(w.window)).map(|w| w.window)
}

/// Which window of the app a click uses, and whether to minimize it instead of
/// bringing it up. A window already in front goes down; any other comes up.
fn open_action(front: isize, program: &Program, windows: &[crate::system::OpenWindow]) -> Option<(isize, bool)> {
    let opened = windows.iter().filter(|w| matches_window(program, w) && crate::system::is_shown(w.window));
    let mut chosen = None;
    for window in opened {
        chosen.get_or_insert(window.window);
        if window.window == front {
            return Some((window.window, true));
        }
    }
    chosen.map(|window| (window, false))
}

/// Click on an open app of the Dock: bring its window up, or minimize it when it
/// is in front already. Returns false when the app has no open window.
fn toggle_app(program: &Program, windows: &[crate::system::OpenWindow]) -> bool {
    let front = unsafe { GetForegroundWindow().0 as isize };
    let Some((window, minimize)) = open_action(front, program, windows) else { return false };
    let hwnd = HWND(window as *mut _);
    if minimize {
        if !unsafe { IsIconic(hwnd).as_bool() } {
            let _ = unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) };
        }
    } else {
        crate::system::bring_up(window);
    }
    true
}

fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// One name is the app or one of its words, as "chrome" is for Google Chrome.
fn same_app(name: &str, other: &str) -> bool {
    let (all, running) = (plain(name), plain(other));
    !all.is_empty() && !running.is_empty() && (all == running || name.split_whitespace().any(|word| plain(word) == running))
}

/// The program of a window is called like the app or like one of its words, as "chrome"
/// is, or its title ends with the name: "Letter - Word".
fn belongs(name: &str, window: &crate::system::OpenWindow) -> bool {
    let all = plain(name);
    let last = window.title.rsplit(" - ").next().unwrap_or(&window.title);
    same_app(name, &window.program) || (!all.is_empty() && all == plain(last))
}

fn matches_window(program: &Program, window: &crate::system::OpenWindow) -> bool {
    let target = program.target.strip_prefix("shell:AppsFolder\\").unwrap_or(&program.target);
    let stem = std::path::Path::new(target).file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let process = plain(&window.program);
    let alias = matches!((plain(&program.name).as_str(), process.as_str()),
        ("microsoftteams","msteams") | ("microsoftedge","msedge") |
        ("fileexplorer","explorer") | ("visualstudiocode","code") | ("bravebrowser","brave"));
    (!process.is_empty() && (alias || plain(stem) == process)) || belongs(&program.name, window)
}

/// How many windows of this app are open.
fn running_count(running: &[(u64, u32)], id: u64) -> u32 {
    running.iter().find(|(which, _)| *which == id).map_or(0, |(_, count)| *count)
}

/// How many unseen notifications came from this app.
fn notice_count(program: &Program, notices: &[crate::app::KeptNotice]) -> usize {
    if matches!(program.target.as_str(), BIN | ADD_APP) { return 0; }
    let name = &program.name;
    let target = program.target.strip_prefix("shell:AppsFolder\\").unwrap_or_default();
    notices
        .iter()
        .filter(|n| n.unread && {
            let head = n.notice.app_id.split('.').next().unwrap_or("");
            (!target.is_empty() && target.eq_ignore_ascii_case(&n.notice.app_id))
                || plain(name) == plain(&n.notice.app)
                || (!head.is_empty() && plain(name) == plain(head))
                || (plain(name) == "brave" && plain(&n.notice.app) == "bravebrowser")
        })
        .count()
}

/// Pale window count at lower left, unread badge at upper right.
fn badge(c: &mut crate::gfx::Canvas, cx: f32, cy: f32, label: &str, fill: u32, ink: u32) {
    let w = (c.measure(label, 12.0, 1) + 8.0).max(19.0);
    let h = 19.0;
    c.fill_round(cx - w / 2.0, cy - h / 2.0 + 1.0, w, h, 8.5, argb(70, 0, 0, 0));
    c.fill_round(cx - w / 2.0, cy - h / 2.0, w, h, 8.5, fill);
    c.stroke_round(cx - w / 2.0 + 0.5, cy - h / 2.0 + 0.5, w - 1.0, h - 1.0, 8.0, 1.0, argb(90, 255, 255, 255));
    c.text(label, cx - w / 2.0, cy - 9.0, w, 18.0, 12.0, 1, ink, Align::Center);
}

/// Show the whole picture at the place of the window.
fn show(hwnd: HWND, target: &GdiTarget, (w, h): (i32, i32), at: (i32, i32)) {
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let (dst, size, from) = (POINT { x: at.0, y: at.1 }, SIZE { cx: w, cy: h }, POINT::default());
    unsafe {
        let _ = UpdateLayeredWindow(hwnd, None, Some(&dst), Some(&size), Some(target.hdc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
    }
}

// Fullscreen stays clear even at the edge. Maximized windows may temporarily
// reveal a floating dock without changing the desktop work area.
fn visibility(allowed:bool, fullscreen:bool, maximized:bool, revealed:bool) -> (bool,bool) {
    let available = allowed && !fullscreen;
    (available && maximized, available && (!maximized || revealed))
}

impl App {
    pub(crate) fn minimize_target(&self, win: &crate::system::OpenWindow) -> (i32, i32, Option<u64>) {
        let scale = dock_scale(self.scale, self.settings.dock_size, self.work.right - self.work.left);
        let center = (self.work.left + self.work.right) / 2;
        let bottom = screen_bottom(self.work);
        let y = bottom - ((BOTTOM + SHADOW + BAR_H * 0.5) * scale) as i32;
        let programs = Dock::wanted(self);
        let Some(i) = programs.iter().position(|p| matches_window(p, win)) else {
            return (center, y, None);
        };
        let id = programs[i].id;
        if let Some(d) = &self.control.dock {
            if let Some(&(x, size)) = d.places.get(i).filter(|_| d.programs.get(i).is_some_and(|p| p.id == id)) {
                return (d.at.0 + ((x + size * 0.5) * scale) as i32, y, Some(id));
            }
        }
        let width = programs.len() as f32 * (ICON + GAP) - GAP + CLOCK
            + if self.settings.dock_bin { SEP } else { 0.0 };
        let x = (ICON + GAP) * i as f32 + ICON * 0.5 - width * 0.5;
        (center + (x * scale) as i32, y, Some(id))
    }

    pub fn watch_dock_edge(&mut self, mouse: POINT, now: Instant) {
        if !self.control.dock_edge { return; }
        let bottom = screen_bottom(self.work);
        let inside = mouse.x >= self.work.left && mouse.x < self.work.right;
        let touched = inside && mouse.y >= bottom - 2 && mouse.y < bottom;
        let over = self.control.dock.as_ref().is_some_and(|dock| {
            let x = (mouse.x - dock.at.0) as f32 / dock.scale;
            let y = (mouse.y - dock.at.1) as f32 / dock.scale;
            dock.keeps_edge_open(x, y)
        });
        let reveal = touched || (inside && mouse.y < bottom && over);
        if reveal != self.control.dock_revealed {
            self.control.dock_revealed = reveal;
            // Use the tick's timestamp to update visibility before painting this frame.
            self.next_gamewatch = now;
        }
    }

    /// Show the Dock where there is room for it. Nothing of it while something fills
    /// the screen or while the island rests. Floating mode keeps the taskbar visible.
    pub fn watch_dock(&mut self, now: Instant) {
        // Start, search and the quick settings of Windows open where the taskbar
        // stands. The taskbar stays for them and the Dock steps aside, or they
        // would not open at all.
        let shell = self.settings.dock && crate::system::shell_ui_open();
        if self.settings.dock && !self.settings.dock_float {
            if !shell {
                crate::system::hide_taskbar();
            }
        } else {
            crate::system::show_taskbar();
        }
        // Never reserve work area for the edge overlay. Resizing the foreground
        // window on reveal would trigger another maximize/restore cycle.
        let front = self.front.as_ref().filter(|f| f.primary && !f.tool
            && f.pid != std::process::id() && !crate::system::is_desktop(f));
        let zoomed = front.is_some_and(|f| unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsZoomed(HWND(f.hwnd as *mut _)).as_bool()
        });
        let full = front.is_some_and(|f| f.fullscreen && !(zoomed && crate::system::workspace_window(f)));
        let allowed = self.settings.dock && self.hud.is_none() && self.rest.is_none() && !shell;
        let (edge, wanted) = visibility(allowed,full,zoomed,self.control.dock_revealed);
        self.control.dock_edge = edge;
        if !edge { self.control.dock_revealed = false; }
        if !wanted {
            self.workers.dock_glass(None);
            self.control.dock = None;
            return;
        }
        let scale = dock_scale(self.scale, self.settings.dock_size, self.work.right - self.work.left);
        if self.control.dock.as_ref().is_some_and(|dock| {
            dock.scale != scale || dock.floating != (self.settings.dock_float || self.control.dock_edge)
                || dock.at.0 != (self.work.left + self.work.right - dock.target.max_w) / 2
                || dock.at.1 != screen_bottom(self.work) - dock.target.max_h
        }) {
            self.workers.dock_glass(None);
            self.control.dock = None;
        }
        if self.control.dock.is_some() {
            return;
        }
        // The apps that are installed are read once, when the user has none of his own.
        if self.programs.is_empty() && self.installed.is_none() && !self.control.dock_asked {
            self.control.dock_asked = true;
            self.workers.programs(ProgramCmd::List);
        }
        self.control.dock = Dock::new(self);
        if self.control.dock.is_none() {
            crate::system::show_taskbar();
        }
        if let Some(dock) = &self.control.dock {
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::ShowWindow(dock.hwnd, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE) };
            self.next_frame = now;
        }
    }

    /// Let the Dock move and draw it again. Returns when to look the next time.
    pub fn tick_dock(&mut self, now: Instant) -> Option<Instant> {
        let mut dock = self.control.dock.take()?;
        let wake = dock.step(self, now);
        self.control.dock = Some(dock);
        wake
    }

    pub fn on_dock_backdrop(&mut self, picture: Backdrop) {
        if let Some(dock) = &mut self.control.dock {
            if dock.glass_want.is_none() || (dock.mouse.is_some() && dock.backdrop.is_some()) {
                return;
            }
            dock.backdrop = Some(picture);
            dock.dirty = true;
            self.next_frame = Instant::now();
        }
    }

    pub fn on_dock_mouse(&mut self, msg: u32, px: i32, py: i32) {
        let Some(dock) = self.control.dock.as_mut() else { return };
        let (x, y) = (px as f32 / dock.scale, py as f32 / dock.scale);
        if msg == WM_MOUSEMOVE && dock.mouse == Some(x) { return; }
        self.next_frame = Instant::now();
        dock.dirty = true;
        let (left,top,width,height) = dock.bar;
        let on_clock = x >= left+width-CLOCK+8.0 && x <= left+width && y >= top && y <= top+height;
        let mut menu_at: Option<(Option<usize>, i32, i32, HWND)> = None;
        match msg {
            WM_MOUSEMOVE => {
                dock.mouse = Some(x);
                dock.hover = dock.item_at(x, y);
            }
            WM_LBUTTONDOWN => {
                dock.mouse = Some(x);
                dock.hover = dock.item_at(x, y);
                dock.clock_down = on_clock;
                dock.pressed = dock.hover.map(|i| (i, x));
            }
            WM_LBUTTONUP => {
                if std::mem::take(&mut dock.clock_down) && on_clock {
                    self.open_page(Panel::Notices);
                    self.missed_only = false;
                    return;
                }
                let hit = dock.item_at(x, y);
                let pressed = dock.pressed.take();
                dock.hover = hit;
                if let (Some((from, start)), Some(to)) = (pressed, hit) {
                    if from != to && (x - start).abs() >= 8.0 {
                        let ids = (dock.programs[from].id, dock.programs[to].id);
                        if reorder(&mut self.programs, ids.0, ids.1) {
                            self.change_programs(true);
                        }
                        return;
                    }
                }
                let clicked = pressed.map(|(i, _)| i).filter(|i| Some(*i) == hit);
                if let Some(program) = clicked.and_then(|i| dock.programs.get(i)).cloned() {
                    if program.target == ADD_APP {
                        self.open_page(Panel::Programs);
                        self.start_adding();
                    } else if program.target == BIN {
                        crate::system::explore(BIN);
                    } else {
                        let windows = crate::system::open_windows();
                        if !toggle_app(&program, &windows) {
                            if self.settings.genie {
                                dock.bounce.push((program.id, Instant::now()));
                            }
                            docking(self, &program);
                        }
                    }
                }
            }
            WM_RBUTTONUP => {
                let item = dock.item_at(x, y);
                if item.is_some() || dock.hits(x, y) {
                    menu_at = Some((item, dock.at.0 + px, dock.at.1 + py, dock.hwnd));
                }
                dock.mouse = None;
                dock.hover = None;
                dock.pressed = None;
            }
            LEAVES => {
                dock.clock_down = false;
                dock.mouse = None;
                dock.hover = None;
                dock.pressed = None;
            }
            _ => (),
        }
        if let Some((item, x, y, hwnd)) = menu_at {
            self.open_dock_menu(item, x, y, hwnd);
        }
    }

    /// Right click on an app of the Dock: open it, move it, pin it or remove it.
    /// Right click on the bar itself opens the Dock settings.
    fn open_dock_menu(&mut self, item: Option<usize>, x: i32, y: i32, hwnd: HWND) {
        let Some(program) = item.and_then(|i| self.control.dock.as_ref().and_then(|d| d.programs.get(i).cloned())) else {
            self.open_page(Panel::Settings);
            self.activate(Hit::Section(DOCK));
            return;
        };
        let is_bin = program.target == BIN;
        let normal = !matches!(program.target.as_str(), ADD_APP | BIN);
        let open_label = if program.target == ADD_APP {
            self.t("Choose apps", "اختيار البرامج").to_string()
        } else if is_bin {
            self.t("Open Recycle Bin", "فتح سلة المحذوفات").to_string()
        } else {
            self.t("Open", "فتح").to_string()
        };
        let remove_label = if is_bin {
            self.t("Remove Recycle Bin", "إزالة سلة المحذوفات").to_string()
        } else {
            self.t("Remove from Dock", "إزالة من الدوك").to_string()
        };
        let own = if self.programs.is_empty() {
            Dock::wanted(self).into_iter().filter(|p| !matches!(p.target.as_str(), ADD_APP | BIN)).collect()
        } else { self.programs.clone() };
        let pos = own.iter().position(|p| p.id == program.id);
        let can_before = normal && pos.is_some_and(|i| i > 0);
        let can_after = normal && pos.is_some_and(|i| i + 1 < own.len());
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
        let add = |id: usize, text: &str| {
            let wide = HSTRING::from(text);
            let _ = unsafe { AppendMenuW(menu, MF_STRING, id, PCWSTR(wide.as_ptr())) };
        };
        let line = || {
            let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
        };
        let choices: Vec<_> = if normal {
            crate::system::open_windows().into_iter()
                .filter(|w| matches_window(&program,w) && crate::system::is_shown(w.window)).collect()
        } else { Vec::new() };
        if choices.len() > 1 {
            for (i,win) in choices.iter().enumerate() {
                let label = win.title.chars().take(75).collect::<String>().replace('&',"&&");
                add(100+i,&format!("{}   {}",i+1,label));
            }
            line();
        }
        add(1, &open_label);
        if normal && (can_before || can_after || self.programs.is_empty()) {
            line();
            if can_before {
                add(2, self.t("Move earlier", "قدّمه مكانه"));
            }
            if can_after {
                add(3, self.t("Move later", "أخّره مكانه"));
            }
            if self.programs.is_empty() {
                add(6, self.t("Pin to Dock", "تثبيت على الدوك"));
            }
        } else if is_bin {
            line();
        }
        if normal || is_bin {
            add(4, &remove_label);
        }
        line();
        add(5, self.t("Dock settings", "إعدادات الدوك"));
        let chosen = unsafe {
            let _ = SetForegroundWindow(hwnd);
            let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, x, y, Some(0), hwnd, None).0 as usize;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            chosen
        };
        match chosen {
            1 => {
                if program.target == ADD_APP {
                    self.open_page(Panel::Programs);
                    self.start_adding();
                } else if is_bin {
                    crate::system::explore(BIN);
                } else if let Some(window) = window_of(&program, &crate::system::open_windows()) {
                    crate::system::bring_up(window);
                } else {
                    docking(self, &program);
                }
            }
            2 | 3 => {
                let mut list = own.clone();
                if shift(&mut list, program.id, chosen == 2) {
                    self.programs = list;
                    self.change_programs(true);
                }
            }
            4 => {
                if is_bin {
                    self.change_settings(crate::settings::Settings { dock_bin: false, ..self.settings });
                } else {
                    self.programs = own.into_iter().filter(|p| p.id != program.id).collect();
                    self.change_programs(true);
                }
            }
            5 => {
                self.open_page(Panel::Settings);
                self.activate(Hit::Section(DOCK));
            }
            index if index >= 100 => {
                if let Some(win) = choices.get(index-100) {
                    if crate::system::open_window(HWND(win.window as *mut _)).is_some_and(|w| matches_window(&program,&w)) {
                        crate::system::bring_up(win.window);
                    }
                }
            }
            6 if self.programs.is_empty() => {
                self.add_program(program);
                self.change_programs(true);
            }
            _ => (),
        }
    }

    /// Does the mouse point at the Dock? Then a click there is not for the island.
    pub fn over_dock(&self, x: i32, y: i32) -> bool {
        self.control.dock.as_ref().is_some_and(|dock| {
            dock.over((x - dock.at.0) as f32 / dock.scale, (y - dock.at.1) as f32 / dock.scale)
        })
    }
}

/// Open the app from the Dock. Explorer does it, as from the Apps page.
fn docking(app: &mut App, program: &Program) {
    app.workers.open_program(program.clone());
}

const WM_NCHIT: u32 = WM_NCHITTEST;
/// Windows sends this when the mouse has left the window.
const LEAVES: u32 = 0x02A3;

unsafe extern "system" fn dock_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_NCHIT {
        // Screen pixels. Only the bar and its icons take the click; the rest passes through.
        let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
        return if (*app).over_dock(x, y) { LRESULT(1) } else { LRESULT(-1) };
    }
    if !matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | LEAVES) {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    if msg == WM_MOUSEMOVE {
        let mut leave = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
        let _ = TrackMouseEvent(&mut leave);
    }
    (*app).on_dock_mouse(msg, lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_fit_the_display_and_keep_the_old_taskbar_preference() {
        assert!(dock_scale(1.0, 0, 1920) < dock_scale(1.0, 1, 1920));
        assert!(dock_scale(1.0, 1, 1920) < dock_scale(1.0, 2, 1920));
        assert!(dock_scale(2.0, 2, 800) < 1.0);
        let old = crate::settings::Settings::parse("dock=1");
        assert!(!old.dock_float && old.dock_bin && old.dock_zoom);
        assert!(crate::settings::Settings::parse("").dock_float);
        assert_eq!(crate::settings::Settings::parse("dock_size=99").dock_size, 1);
    }

    #[test]
    fn full_screen_and_maximize_have_different_edge_behavior() {
        assert_eq!(visibility(true,true,false,true),(false,false));
        assert_eq!(visibility(true,true,true,true),(false,false));
        assert_eq!(visibility(true,false,true,false),(true,false));
        assert_eq!(visibility(true,false,true,true),(true,true));
        assert_eq!(visibility(true,false,false,false),(false,true));
        assert_eq!(visibility(false,false,true,true),(false,false));
    }

    #[test]
    fn two_brave_windows_count_once_each() {
        let brave = Program::new("Brave","shell:AppsFolder\\Brave").unwrap();
        let apps=["brave","Brave","msedge"].map(|exe| crate::system::OpenWindow {
            window: 0, program:exe.into(), title:"New tab".into()
        });
        assert_eq!(apps.iter().filter(|window| matches_window(&brave,window)).count(),2);
        let renamed=Program::new("Test","C:\\Apps\\brave.exe").unwrap();
        assert!(matches_window(&renamed,&apps[0]));
    }

    #[test]
    fn window_and_notice_counts_are_kept_for_each_app() {
        assert_eq!(running_count(&[(7, 3)], 7), 3);
        assert_eq!(running_count(&[], 7), 0);
        let note = |app: &str, id: &str, unread: bool| crate::app::KeptNotice {
            id: 0,
            notice: crate::system::Notice { app: app.into(), app_id: id.into(), ..Default::default() },
            icon: None,
            sign: ' ',
            at: 0,
            missed: true,
            unread,
        };
        let teams=Program::new("Teams","shell:AppsFolder\\MSTeams_123!Teams").unwrap();
        assert_eq!(notice_count(&teams,&[note("فرق","MSTeams_123!Teams",true)]),1);
        let list = [note("Brave", "Brave.Brave", true), note("Brave", "", true), note("Discord", "Discord.Discord", false)];
        assert_eq!(notice_count(&Program::new("Brave","brave.exe").unwrap(), &list), 2);
        assert_eq!(notice_count(&Program::new("Microsoft Word","winword.exe").unwrap(), &[note("Microsoft Edge","Microsoft.Edge",true)]),0);
        assert!(!same_app("Editor - Pro", ""));
        assert_eq!(notice_count(&Program::new("Discord","discord.exe").unwrap(), &list), 0, "only unseen notifications count");
    }

    #[test]
    fn the_icons_grow_under_the_mouse() {
        let Some(mut dock) = Dock::new_for_tests() else { return };
        dock.programs = vec![Program::new("A", "C:\\a.lnk").unwrap(), Program::new("B", "C:\\b.lnk").unwrap()];
        let (plain, wide, _) = dock.layout(None);
        assert_eq!(plain.len(), 2);
        assert!((plain[0].1 - ICON).abs() < 0.01 && wide > 2.0 * ICON);
        dock.mag = 1.0;
        // Under the mouse the icon is largest, and its neighbour grows a little too.
        let (over, grown, _) = dock.layout(Some(plain[0].0 + plain[0].1 / 2.0 + 20.0));
        assert_eq!(over.len(), 2);
        assert!(over.iter().any(|(_, size)| *size > ICON * 1.2));
        assert!(grown > wide, "the bar widens with its icons");
    }

    #[test]
    fn the_dock_keeps_the_room_of_its_bar() {
        assert_eq!(room(1.0), 78, "the bar, the room under it and its shadow");
        assert_eq!(room(1.25), 98, "it grows with the screen");
        assert!(room(1.0) <= win_h() as i32, "the room is inside the window");
    }

    #[test]
    fn edge_has_no_linger_or_invisible_band_above_icons() {
        crate::gfx::start_for_tests();
        let mut dock=Dock::new_for_tests().unwrap();
        dock.bar=(100.0,HEAD+42.0,300.0,BAR_H);
        assert!(dock.keeps_edge_open(180.0, HEAD+1.0));
        assert!(dock.keeps_edge_open(180.0, win_h()-3.0));
        dock.bar.1=HEAD;
        dock.tops.push((160.0,HEAD-10.0,52.0,52.0));
        assert!(dock.keeps_edge_open(180.0,HEAD-8.0));
        assert!(!dock.keeps_edge_open(180.0,HEAD-12.0));
        assert!(!dock.keeps_edge_open(300.0,HEAD-3.0));
        assert!(!dock.keeps_edge_open(404.0,HEAD+8.0));
    }

    #[test]
    fn a_right_click_on_the_dock_is_on_the_bar() {
        let Some(mut dock) = Dock::new_for_tests() else { return };
        dock.bar = (100.0, 64.0, 300.0, 62.0);
        assert!(dock.hits(150.0, 100.0), "on the bar");
        assert!(dock.hits(399.0, 125.0), "at the end of the bar");
        assert!(!dock.hits(150.0, 20.0), "far above the bar");
        assert!(!dock.hits(500.0, 100.0), "beside the bar");
    }

    #[test]
    fn an_app_knows_its_window() {
        let window = |program: &str, title: &str| crate::system::OpenWindow { window: 1, program: program.into(), title: title.into() };
        assert!(belongs("Google Chrome", &window("chrome", "News - Google Chrome")));
        assert!(belongs("Word", &window("WINWORD", "Letter - Word")));
        assert!(belongs("Steam", &window("steamwebhelper", "Steam")));
        assert!(belongs("Microsoft Edge", &window("msedge", "News - Microsoft\u{200B} Edge")));
        assert!(!belongs("Word", &window("wordpad", "Document - WordPad")));
        assert!(!belongs("Visual Studio", &window("Code", "main.rs - Visual Studio Code")));
        assert!(!belongs("...", &window("x", "...")));
    }

    #[test]
    fn a_click_on_an_open_app_minimizes_it_when_it_is_in_front() {
        let program = Program::new("Notepad", "C:\\notepad.exe").unwrap();
        let window = |window, program: &str| crate::system::OpenWindow { window, program: program.into(), title: "Note - Notepad".into() };
        let windows = [window(10, "notepad"), window(20, "notepad")];
        assert_eq!(open_action(10, &program, &windows), Some((10, true)), "in front goes down");
        assert_eq!(open_action(99, &program, &windows), Some((10, false)), "another comes up");
        assert_eq!(open_action(99, &program, &[]), None, "none is open");
    }

    #[test]
    fn only_pins_can_be_reordered() {
        let mut pins = ["A", "B", "C"].map(|s| Program::new(s, s).unwrap()).to_vec();
        let (a, c) = (pins[0].id, pins[2].id);
        assert!(reorder(&mut pins, a, c));
        assert_eq!(pins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["B", "C", "A"]);
        assert!(!reorder(&mut pins, a, Program::new("Cloud", LEGACY_HOME).unwrap().id));
        assert!(!reorder(&mut pins, a, a));
    }

    #[test]
    fn an_app_moves_one_place_from_the_dock_menu() {
        let mut pins = ["A", "B", "C"].map(|s| Program::new(s, s).unwrap()).to_vec();
        let b = pins[1].id;
        assert!(shift(&mut pins, b, true));
        assert_eq!(pins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["B", "A", "C"]);
        assert!(!shift(&mut pins, b, true), "already first");
        assert!(shift(&mut pins, b, false));
        assert_eq!(pins.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["A", "B", "C"]);
    }

    #[test]
    fn an_icon_bounces_and_lands() {
        assert_eq!(bounce(-0.1), 0.0);
        assert_eq!(bounce(BOUNCE), 0.0);
        let top = (0..=105).map(|i| bounce(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(top > 0.5 && top <= 1.0, "{top}");
    }

    impl Dock {
        pub(crate) fn new_for_tests() -> Option<Box<Dock>> {
            let now = Instant::now();
            Some(Box::new(Dock {
                hwnd: HWND::default(),
                target: GdiTarget::new(win_w().ceil() as i32, win_h().ceil() as i32)?,
                scale: 1.0,
                floating: false,
                appearance: None,
                catalog: None,
                at: (0, 0),
                backdrop: None,
                glass_want: None,
                programs: Vec::new(),
                places: Vec::new(),
                bar: (0.0, 0.0, 0.0, 0.0),
                tops: Vec::new(),
                mouse: None,
                mag: 0.0,
                hover: None,
                pressed: None,
                bounce: Vec::new(),
                running: Vec::new(),
                unseen: Vec::new(),
                clock_down: false,
                next_running: now,
                ready: 0,
                created: now,
                last: now,
                dirty: true,
            }))
        }
    }
}
