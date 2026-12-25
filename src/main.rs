// Without this Windows opens a console window next to the island, and clicking
// into that window pauses the whole app.
#![windows_subsystem = "windows"]
#![allow(dead_code)]

mod app;
mod clips;
mod gfx;
mod lyrics;
mod system;
mod text;
mod theme;
mod ui;
mod util;
mod workers;

use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::Graphics::GdiPlus::{
    GdiplusStartup, GdiplusStartupInput, GdiplusStartupOutput,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetDesktopWindow, KillTimer, LoadCursorW,
    LoadImageW, MsgWaitForMultipleObjectsEx, PeekMessageW, PostMessageW, PostQuitMessage,
    RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetTimer, ShowWindow,
    TrackPopupMenu, TranslateMessage, EVENT_SYSTEM_FOREGROUND, HICON, IDC_ARROW, IMAGE_ICON, LR_LOADFROMFILE, MF_CHECKED,
    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MSGFLT_ALLOW, MWMO_INPUTAVAILABLE, PM_REMOVE,
    QS_ALLINPUT, SW_SHOWNOACTIVATE, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CAPTURECHANGED, WM_CLIPBOARDUPDATE,
    WM_CONTEXTMENU, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NULL, WM_QUIT, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMECHANGE, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use app::App;

/// Side and bottom room for the soft shadow. There is no top padding: the
/// island is flush with the top edge of the screen.
pub const PAD: f32 = 12.0;

/// Runs only while a context menu is open, because the menu has its own loop.
const MENU_TIMER_ID: usize = 1;
const WM_TRAY: u32 = WM_APP + 1;
const WM_SUMMON: u32 = WM_APP + 2;
/// Sent by the desktop icon while the island is running.
const WM_TURN_OFF: u32 = WM_APP + 4;
/// Posted by the background threads after they sent an event.
pub const WM_WORKER: u32 = WM_APP + 3;
const CLASS_NAME: PCWSTR = w!("NimbusIslandNative");
const WINDOW_TITLE: PCWSTR = w!("Nimbus Island");
pub const AUTHOR: &str = "by Youssef Shosha";

static APP_PTR: AtomicPtr<App> = AtomicPtr::new(null_mut());
static TRAY_PTR: AtomicPtr<Tray> = AtomicPtr::new(null_mut());
/// Message sent by Explorer when it (re)creates the taskbar.
static WM_TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

struct Tray {
    nid: NOTIFYICONDATAW,
    added: bool,
}

impl Tray {
    fn new(hwnd: HWND) -> Self {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = load_tray_icon();
        let tip: Vec<u16> = format!("Nimbus Island {AUTHOR}").encode_utf16().collect();
        for (i, ch) in tip.iter().take(127).enumerate() {
            nid.szTip[i] = *ch;
        }
        let mut tray = Tray { nid, added: false };
        tray.add();
        tray
    }

    fn add(&mut self) {
        self.added = unsafe { Shell_NotifyIconW(NIM_ADD, &self.nid).as_bool() };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        if self.added {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.nid);
            }
        }
    }
}

fn load_tray_icon() -> HICON {
    if let Some(path) = system::find_asset("app.ico") {
        let wide_path = util::wide(&path.display().to_string());
        unsafe {
            if let Ok(handle) = LoadImageW(
                None,
                PCWSTR(wide_path.as_ptr()),
                IMAGE_ICON,
                32,
                32,
                LR_LOADFROMFILE,
            ) {
                if !handle.0.is_null() {
                    return HICON(handle.0);
                }
            }
        }
    }
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::LoadIconW(
            None,
            windows::Win32::UI::WindowsAndMessaging::IDI_APPLICATION,
        )
        .unwrap_or_default()
    }
}

/// # Safety
/// `app` must point to the live `App`. No reference to it may be held across the
/// call: the menu runs its own message loop, which also uses the app.
unsafe fn show_menu(app: *mut App, tray_menu: bool) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let sep = PCWSTR(std::ptr::null());
        let title = util::wide(&format!("Nimbus Island {AUTHOR}"));
        let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(title.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, sep);
        let _ = AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            0,
            w!("Hover over the island to expand it"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, sep);
        let gaming_flags = MF_STRING
            | if (*app).gaming_enabled {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        let _ = AppendMenuW(menu, gaming_flags, 1, w!("Gaming mode (auto HUD)"));
        let line_flags = MF_STRING | if (*app).line_enabled { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, line_flags, 6, w!("Thin line in browsers"));
        let on = |enabled| MF_STRING | if enabled { MF_CHECKED } else { MF_UNCHECKED };
        let blocked = (*app).notices_enabled && (*app).notices_blocked;
        let notices = if blocked {
            w!("Notifications are blocked by Windows, click to allow")
        } else {
            w!("Show notifications")
        };
        let _ = AppendMenuW(menu, on((*app).notices_enabled && !blocked), 7, notices);
        let _ = AppendMenuW(menu, on((*app).clips_enabled), 8, w!("Keep copies and screenshots"));
        let _ = AppendMenuW(menu, on((*app).lyrics_enabled), 9, w!("Show lyrics (from lrclib.net)"));
        // The colours. The submenu is destroyed together with the menu.
        if let Ok(colors) = CreatePopupMenu() {
            for (i, theme) in theme::THEMES.iter().enumerate() {
                let checked = if i == (*app).theme { MF_CHECKED } else { MF_UNCHECKED };
                let name = util::wide(theme.name);
                let id = app::MENU_COLOR as usize + i;
                let _ = AppendMenuW(colors, MF_STRING | checked, id, PCWSTR(name.as_ptr()));
            }
            let _ = AppendMenuW(menu, MF_POPUP, colors.0 as usize, w!("Colour"));
        }
        if !(*app).elevated {
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                2,
                w!("Restart as administrator (for FPS)"),
            );
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, sep);
        let auto = system::auto_launch_enabled();
        let auto_flags = MF_STRING | if auto { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, auto_flags, 3, w!("Start with Windows"));
        if tray_menu {
            let _ = AppendMenuW(menu, MF_STRING, 4, w!("Open program folder"));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, sep);
        let _ = AppendMenuW(menu, MF_STRING, 5, w!("Quit Nimbus Island"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hwnd = (*app).hwnd;
        (*app).menu_open = true;
        SetTimer(Some(hwnd), MENU_TIMER_ID, 33, None);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, hwnd, None);
        let _ = KillTimer(Some(hwnd), MENU_TIMER_ID);
        (*app).menu_open = false;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if cmd.0 > 0 {
            (*app).on_menu_command(cmd.0);
        }
    }
}

/// Windows calls this from the message loop when another window comes to the
/// front, so the island reacts at once instead of at the next check.
unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    let app = APP_PTR.load(Ordering::Relaxed);
    if !app.is_null() {
        (*app).next_gamewatch = Instant::now();
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let app = APP_PTR.load(Ordering::Relaxed);
    if app.is_null() {
        if msg == WM_DESTROY {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    match msg {
        WM_TIMER => {
            (*app).tick();
        }
        WM_MOUSEMOVE => (*app).on_mouse_move(lparam),
        WM_LBUTTONDOWN => {
            (*app).on_mouse_down(lparam);
            if (*app).dragging_volume {
                // Keep receiving the mouse outside the window until release.
                SetCapture(hwnd);
            }
        }
        WM_LBUTTONUP => {
            (*app).on_mouse_up(lparam);
            let _ = ReleaseCapture();
        }
        WM_CAPTURECHANGED => {
            if (*app).dragging_volume {
                (*app).end_volume_drag();
            }
        }
        WM_RBUTTONUP => show_menu(app, false),
        WM_MOUSEWHEEL => (*app).on_wheel((wparam.0 >> 16) as u16 as i16 as i32),
        WM_CLIPBOARDUPDATE => (*app).on_clipboard_change(),
        WM_TRAY => {
            let mouse = (lparam.0 as u32) & 0xFFFF;
            if mouse == WM_LBUTTONUP {
                (*app).summon();
            } else if mouse == WM_RBUTTONUP || mouse == WM_CONTEXTMENU {
                show_menu(app, true);
            }
        }
        WM_SUMMON => (*app).summon(),
        WM_TURN_OFF => {
            let _ = DestroyWindow(hwnd);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            (*app).display_changed = true;
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_TIMECHANGE => (*app).next_clock = Instant::now(),
        WM_DESTROY => PostQuitMessage(0),
        m if m != 0 && m == WM_TASKBAR_CREATED.load(Ordering::Relaxed) => {
            let tray = TRAY_PTR.load(Ordering::Relaxed);
            if !tray.is_null() {
                (*tray).add();
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

pub fn window_scale(hwnd: HWND) -> f32 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 1.0,
        dpi => dpi as f32 / 96.0,
    }
}

pub fn primary_work_area() -> windows::Win32::Foundation::RECT {
    unsafe {
        let hmon = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if hmon.0.is_null() || !GetMonitorInfoW(hmon, &mut mi).as_bool() {
            return windows::Win32::Foundation::RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            };
        }
        mi.rcWork
    }
}

/// How this copy was started. It matters when the island is already running.
#[derive(Clone, Copy, PartialEq)]
enum Launch {
    /// Bring the running island up.
    Show,
    /// Restarted as administrator: wait for the first copy to end.
    TakeOver,
    /// The desktop icon: close the running island.
    Toggle,
}

fn acquire_single_instance(launch: Launch) -> Option<HANDLE> {
    let name = w!("Local\\NimbusIslandNativeMutex");
    let deadline = Instant::now() + Duration::from_millis(match launch {
            Launch::TakeOver => 6500,
            Launch::Show | Launch::Toggle => 3000,
        });
    loop {
        match unsafe { CreateMutexW(None, false, name) } {
            Ok(handle) => {
                let last = unsafe { GetLastError() };
                if last == ERROR_ALREADY_EXISTS {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    let running = unsafe { FindWindowW(CLASS_NAME, PCWSTR(std::ptr::null())) }
                        .ok()
                        .filter(|h| !h.0.is_null());
                    // Without a window the other copy is just closing.
                    let wait = launch == Launch::TakeOver || running.is_none();
                    if wait && Instant::now() < deadline {
                        std::thread::sleep(Duration::from_millis(60));
                        continue;
                    }
                    if let Some(hwnd) = running {
                        let toggle = launch == Launch::Toggle;
                        let msg = if toggle { WM_TURN_OFF } else { WM_SUMMON };
                        unsafe {
                            let _ = PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(0));
                        }
                    }
                    return None;
                }
                return Some(handle);
            }
            Err(_) => {
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let launch = if has("--from-elevation") {
        Launch::TakeOver
    } else if has("--toggle") {
        Launch::Toggle
    } else {
        Launch::Show
    };

    let Some(mutex) = acquire_single_instance(launch) else {
        return;
    };

    unsafe {
        // Shell calls (folders, the administrator prompt) expect this mode.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // Draw at the real resolution instead of being stretched by Windows.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        WM_TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
    }

    // Start GDI+.
    let mut gdi_token: usize = 0;
    unsafe {
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: windows::core::BOOL(0),
            SuppressExternalCodecs: windows::core::BOOL(0),
        };
        let mut output: GdiplusStartupOutput = std::mem::zeroed();
        let st = GdiplusStartup(&mut gdi_token, &input, &mut output);
        if st.0 != 0 {
            eprintln!("[app] GDI+ failed to start");
            return;
        }
    }

    let hinstance = unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        HINSTANCE(module.0)
    };

    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: Default::default(),
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: HICON::default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH::default(),
            lpszMenuName: PCWSTR(std::ptr::null()),
            lpszClassName: CLASS_NAME,
            hIconSm: HICON::default(),
        };
        if RegisterClassExW(&wc) == 0 {
            eprintln!("[app] RegisterClassExW failed");
            return;
        }
    }

    let work = primary_work_area();
    let ex_style =
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
    let hwnd = unsafe {
        match CreateWindowExW(
            ex_style,
            CLASS_NAME,
            WINDOW_TITLE,
            WS_POPUP,
            work.left,
            work.top, // flush with the top edge of the monitor (y = 0)
            200,
            80,
            None,
            None,
            Some(hinstance),
            None,
        ) {
            Ok(h) => h,
            Err(_) => {
                eprintln!("[app] CreateWindowExW failed");
                return;
            }
        }
    };

    let scale = window_scale(hwnd);

    let mut app = match App::new(hwnd, scale, work) {
        Some(a) => Box::new(a),
        None => {
            eprintln!("[app] could not create drawing surface");
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
    };

    debug_log!(
        "[app] started (elevated: {}, gaming mode: {}, native Rust)",
        app.elevated, app.gaming_enabled
    );

    let app_ptr: *mut App = &mut *app;
    APP_PTR.store(app_ptr, Ordering::SeqCst);

    let mut tray = Box::new(Tray::new(hwnd));
    TRAY_PTR.store(&mut *tray, Ordering::SeqCst);

    unsafe {
        // The desktop icon may run without administrator rights and must still
        // reach an island that has them.
        for msg in [WM_SUMMON, WM_TURN_OFF] {
            let _ = ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, None);
        }
        // Keep the overlay topmost and non-activating.
        let _ = set_window_pos_topmost(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        // Ends by itself when the window is destroyed.
        let _ = AddClipboardFormatListener(hwnd);
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        run_loop(app_ptr);
        let _ = UnhookWinEvent(hook);
    }

    APP_PTR.store(null_mut(), Ordering::SeqCst);
    TRAY_PTR.store(null_mut(), Ordering::SeqCst);
    drop(tray);
    unsafe {
        // Gone from the screen at once, even if a worker needs a moment to stop.
        let _ = DestroyWindow(hwnd);
    }
    app.workers.shutdown();
    unsafe {
        let _ = CloseHandle(mutex);
    }
    // The process ends here. GDI+ is not shut down first, because a media
    // thread may still be decoding a cover.
}

/// Handle messages, let the app do what is due, then sleep until the next
/// deadline or message. There is no fixed timer, so an idle island is asleep.
unsafe fn run_loop(app: *mut App) {
    // The normal window timer only ticks every 15.6 ms, which made animations
    // uneven. This timer is exact.
    let timer = CreateWaitableTimerExW(
        None,
        PCWSTR(std::ptr::null()),
        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
        TIMER_ALL_ACCESS.0,
    )
    .ok();
    let mut msg = MSG::default();
    loop {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let wake = (*app).tick();
        let left = wake.saturating_duration_since(Instant::now());
        if left.is_zero() {
            continue;
        }
        let due = -((left.as_nanos() / 100).max(1) as i64);
        match timer {
            Some(t) if SetWaitableTimer(t, &due, 0, None, None, false).is_ok() => {
                MsgWaitForMultipleObjectsEx(Some(&[t]), u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            _ => {
                let ms = left.as_millis().max(1) as u32;
                MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
}

unsafe fn set_window_pos_topmost(hwnd: HWND) -> windows::core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    };
    SetWindowPos(
        hwnd,
        Some(HWND_TOPMOST),
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    )
}
