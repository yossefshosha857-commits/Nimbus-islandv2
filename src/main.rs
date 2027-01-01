// Without this Windows opens a console window next to the island, and clicking
// into that window pauses the whole app.
#![windows_subsystem = "windows"]

mod app;
mod adhkar;
mod backup;
mod bigclock;
mod busy;
mod cards;
mod tour;
mod buddy;
mod clips;
mod control;
mod crests;
mod day;
mod decor;
mod desk;
mod disk;
mod dock;
mod minimize;
mod pointer;
mod downloads;
mod ear;
mod football;
mod gfx;
mod glass;
mod hello;
mod history;
mod jobs;
mod language;
mod lyrics;
mod mind;
mod missed;
mod modes;
mod morning;
mod obey;
mod orders;
mod pages;
mod people;
mod player;
mod page;
mod preview;
mod programs;
mod reach;
mod rest;
mod scores;
mod screen;
mod screentime;
mod seal;
mod search;
mod secure;
mod sensors;
mod settings;
mod setup;
mod keys;
mod launcher;
mod shelf;
mod shell;
mod snip;
mod sound;
mod sounds;
mod startup;
mod speech;
mod system;
mod talk;
mod text;
mod theme;
mod today;
mod ui;
mod updates;
mod util;
mod voice;
mod web;
mod widgets;
mod workers;

use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::Graphics::GdiPlus::{
    GdiplusStartup, GdiplusStartupInput, GdiplusStartupOutput,
};

use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, RevokeDragDrop};
use windows::Win32::System::Threading::{
    CreateMutexW, CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
    TIMER_ALL_ACCESS,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_F4};

use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, FindWindowW, GetDesktopWindow, LoadCursorW,
    MsgWaitForMultipleObjectsEx, PeekMessageW, PostMessageW, PostQuitMessage,
    RegisterClassExW, ShowWindow,
    TranslateMessage, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, HICON, IDC_ARROW, OBJID_WINDOW,
    GetForegroundWindow, WM_NULL,
    MessageBoxW, MB_ICONWARNING, MSG, MSGFLT_ALLOW, MWMO_INPUTAVAILABLE, PM_REMOVE, WM_KEYUP,
    QS_ALLINPUT, SW_SHOWNOACTIVATE, WINEVENT_OUTOFCONTEXT, WM_APP, WM_CAPTURECHANGED, WM_CLIPBOARDUPDATE,
    WM_CHAR, WM_DESTROY, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_HOTKEY,
    WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_POWERBROADCAST, WM_QUIT,
    WM_SETTINGCHANGE, WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMECHANGE, WM_TIMER,
    WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use app::App;

/// Side and bottom room for the soft shadow. There is no top padding: the
/// island is flush with the top edge of the screen.
pub const PAD: f32 = 12.0;



const WM_SUMMON: u32 = WM_APP + 2;
/// Sent by the desktop icon while the island is running.
const WM_TURN_OFF: u32 = WM_APP + 4;
/// Posted by the background threads after they sent an event.
pub const WM_WORKER: u32 = WM_APP + 3;
const CLASS_NAME: PCWSTR = w!("NimbusIslandNative");
const WINDOW_TITLE: PCWSTR = w!("Nimbus Island");
pub const AUTHOR: &str = "by Youssef Shosha";
pub const AUTHOR_ARABIC: &str = "تطوير يوسف شوشة";

static APP_PTR: AtomicPtr<App> = AtomicPtr::new(null_mut());

/// For the window of the control centre. Null while there is no island.
pub fn the_app() -> *mut App {
    APP_PTR.load(Ordering::Relaxed)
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
        // The new window may have come with others that want to be on top.
        (*app).next_topmost = Instant::now();
        (*app).on_front();
        wake_main(app);
    }
}

/// A window in front changed its place or its size. A program that goes fullscreen
/// does that after it came to the front, so it is looked at now and not at the next
/// check: nothing of the island is seen over it, even for a moment.
unsafe extern "system" fn on_place(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || hwnd.0.is_null() {
        return;
    }
    let app = APP_PTR.load(Ordering::Relaxed);
    if app.is_null() || hwnd != GetForegroundWindow() {
        return;
    }
    (*app).next_gamewatch = Instant::now();
    wake_main(app);
}

/// Wake the loop that sleeps until the next check, so it does what is due now.
unsafe fn wake_main(app: *mut App) {
    let _ = PostMessageW(Some((*app).hwnd), WM_NULL, WPARAM(0), LPARAM(0));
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

        WM_MOUSEMOVE => (*app).on_mouse_move(lparam),
        WM_LBUTTONDOWN => {
            // A game may have ended the last pull before its release.
            let _ = ReleaseCapture();
            (*app).on_mouse_down(lparam);
            if (*app).drag.is_some() || (*app).pressed.is_some() {
                // Keep receiving the mouse outside the window until release.
                SetCapture(hwnd);
            }
        }
        WM_LBUTTONUP => {
            (*app).on_mouse_up(lparam);
            let _ = ReleaseCapture();
        }
        WM_CAPTURECHANGED => {
            if (*app).drag.is_some() || (*app).pressed.is_some() {
                (*app).end_drag();
            }
        }
        WM_MOUSEWHEEL => (*app).on_wheel((wparam.0 >> 16) as u16 as i16 as i32),
        WM_CLIPBOARDUPDATE => (*app).on_clipboard_change(),
        WM_HOTKEY if (*app).is_catching() => (*app).on_used_key(),
        WM_HOTKEY => match wparam.0 as i32 {
            system::SHORTCUT_ID => (*app).on_shortcut(),
            system::VOICE_ID => (*app).on_voice_key(talk::Wanted::Text),
            system::ORDER_ID => (*app).on_voice_key(talk::Wanted::Order),
            system::CENTER_ID => (*app).open_center(),
            system::COPY_TEXT_ID => (*app).start_snip(),
            system::MIC_ID..=system::MIC_LAST => (*app).on_mic_key(),
            _ => {}
        },
        WM_KEYDOWN => (*app).on_key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_KEYUP => (*app).on_key_up(VIRTUAL_KEY(wparam.0 as u16)),
        WM_CHAR => {
            if let Some(c) = char::from_u32(wparam.0 as u32) {
                (*app).on_char(c);
            }
        }
        // Alt+F4 folds the island instead of closing the program. Alt alone would
        // look for a menu bar, which there is not.
        WM_SYSKEYDOWN if (*app).is_catching() => (*app).on_key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_SYSKEYDOWN if wparam.0 == VK_F4.0 as usize => (*app).collapse(),
        WM_SYSKEYUP => (*app).on_key_up(VIRTUAL_KEY(wparam.0 as u16)),
        WM_SYSKEYDOWN | WM_SYSCHAR => {}

        WM_SUMMON => (*app).summon(),
        system::WM_WIN_KEY => (*app).toggle_launcher(),
        // Only while files are pulled off the shelf.
        WM_TIMER => {
            (*app).tick();
        }
        WM_TURN_OFF => {
            let _ = DestroyWindow(hwnd);
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            (*app).display_changed = true;
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        // Windows is shut down in the middle of a game.
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                (*app).keep_game();
            }
        }
        WM_TIMECHANGE => (*app).next_clock = Instant::now(),
        WM_POWERBROADCAST => {
            (*app).on_power_change();
            return LRESULT(1);
        }
        WM_DEVICECHANGE => {
            if let Some((letters, here)) = changed_drives(wparam, lparam) {
                letters.into_iter().for_each(|letter| (*app).workers.drive(letter, here));
            }
            return LRESULT(1);
        }
        WM_DESTROY => PostQuitMessage(0),

        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

/// The letters of the drives that were connected or removed.
unsafe fn changed_drives(wparam: WPARAM, lparam: LPARAM) -> Option<(Vec<char>, bool)> {
    /// The start of what Windows sends about a drive.
    #[repr(C)]
    struct Volume {
        size: u32,
        kind: u32,
        reserved: u32,
        letters: u32,
        flags: u16,
    }
    const VOLUME: u32 = 2;
    let here = match wparam.0 {
        0x8000 => true,
        0x8004 => false,
        _ => return None,
    };
    let volume = lparam.0 as *const Volume;
    if volume.is_null() || (*volume).kind != VOLUME || (*volume).flags != 0 {
        return None; // Also a disc in its drive, or a folder in the network.
    }
    let letters = (*volume).letters;
    Some(((0..26u8).filter(|i| letters >> i & 1 != 0).map(|i| (b'A' + i) as char).collect(), here))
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

/// Someone has changed this file, so it is not the program that the author made.
fn tell_changed() {
    let page = updates::home();
    let text = format!(
        "This copy was changed by someone, so it does not start.\nGet the original from:\n{page}\n\n\
         هذه النسخة عدّلها شخص آخر، ولذلك لن تعمل.\nحمّل النسخة الأصلية من الرابط أعلاه."
    );
    let title = format!("Nimbus Island {AUTHOR}");
    let (text, title) = (util::wide(&text), util::wide(&title));
    unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_ICONWARNING) };
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    // make-installer.ps1 asks whether the sum at the end of the file is right.
    if has("--check") {
        std::process::exit(if seal::is_whole() { 0 } else { 1 });
    }
    // From the installer: the island has another folder now, or it goes.
    let old = args.iter().position(|a| a == "--moved-from").and_then(|i| args.get(i + 1));
    if old.is_some() || has("--forget-startup") {
        system::com_init();
        return old.map_or_else(startup::forget, |old| startup::moved_from(old));
    }
    if !seal::is_whole() {
        return tell_changed();
    }
    let setup = args.iter().position(|a| a == "--setup").and_then(|i| args.get(i + 1));
    let launch = if has("--from-elevation") {
        Launch::TakeOver
    } else if has("--toggle") {
        Launch::Toggle
    } else {
        Launch::Show
    };

    // The setup window comes beside an island that is running.
    let mutex = match setup {
        Some(_) => None,
        None => match acquire_single_instance(launch) {
            Some(mutex) => Some(mutex),
            None => return,
        },
    };

    unsafe {
        // Shell calls (folders, the administrator prompt) expect this mode, and so
        // does the mouse when it carries files.
        let _ = OleInitialize(None);
        // Draw at the real resolution instead of being stretched by Windows.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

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
    if let Some(file) = setup {
        // The setup file has pages of its own if this window cannot be shown.
        let shown = setup::run(file.into()).is_some();
        std::process::exit(if shown { 0 } else { 1 });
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

    // The task starts the island while Windows still says welcome. What takes long is
    // read from the disk now, and the rest begins together with the desktop: behind the
    // welcome the glass gets no picture, and nobody would see "hello".
    if system::just_on().is_some() && !system::desktop_is_shown() {
        drop(text::Fonts::new());
        system::wait_for_desktop();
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

    // The taskbar never stays away without the Dock, whatever happens to the island.
    system::return_taskbar();
    let told = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |why| {
        pointer::restore();
        system::show_taskbar();
        told(why);
    }));

    let mut app = match App::new(hwnd, work) {
        Some(a) => Box::new(a),
        None => {
            eprintln!("[app] could not create drawing surface");
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
    };

    app.greet(Instant::now());
    std::thread::spawn(|| {
        system::com_init();
        startup::improve();
    });
    debug_log!(
        "[app] started (elevated: {}, gaming mode: {}, native Rust)",
        app.elevated, app.settings.gaming
    );

    let app_ptr: *mut App = &mut *app;
    APP_PTR.store(app_ptr, Ordering::SeqCst);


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
        let minimize_hook = SetWinEventHook(
            windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MINIMIZESTART,
            windows::Win32::UI::WindowsAndMessaging::EVENT_SYSTEM_MINIMIZESTART,
            None, Some(minimize::on_minimize), 0, 0,
            WINEVENT_OUTOFCONTEXT | windows::Win32::UI::WindowsAndMessaging::WINEVENT_SKIPOWNPROCESS,
        );
        let place_hook = SetWinEventHook(
            EVENT_OBJECT_LOCATIONCHANGE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(on_place),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        );
        shelf::open_door(hwnd, app_ptr);
        run_loop(hwnd, app_ptr);
        let _ = RevokeDragDrop(hwnd);
        let _ = UnhookWinEvent(minimize_hook);
        let _ = UnhookWinEvent(place_hook);
        let _ = UnhookWinEvent(hook);
    }

    system::watch_win_key(hwnd, false);
    APP_PTR.store(null_mut(), Ordering::SeqCst);
    pointer::restore();
    // The Dock is gone with the island, so its taskbar comes back.
    system::show_taskbar();

    unsafe {
        // Gone from the screen at once, even if a worker needs a moment to stop.
        let _ = DestroyWindow(hwnd);
    }
    app.keep_game();
    app.workers.shutdown();
    unsafe {
        if let Some(mutex) = mutex {
            let _ = CloseHandle(mutex);
        }
    }
    // The process ends here. GDI+ is not shut down first, because a media
    // thread may still be decoding a cover.
}

/// Handle messages, let the app do what is due, then sleep until the next
/// deadline or message. There is no fixed timer, so an idle island is asleep.
unsafe fn run_loop(hwnd: HWND, app: *mut App) {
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
        shelf::carry(hwnd, app);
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
