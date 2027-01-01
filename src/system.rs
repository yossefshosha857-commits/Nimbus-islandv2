// Native Windows integration. This replaces the old PowerShell helper
// processes and the Electron main process.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::future::IntoFuture;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::mem::size_of;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{implement, interface, w, IUnknown, Interface, GUID, HRESULT, HSTRING, PCWSTR, PWSTR};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Foundation::{IAsyncOperation, TypedEventHandler};
use windows::Media::MediaPlaybackAutoRepeatMode;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as SmtcSession,
    GlobalSystemMediaTransportControlsSessionManager as SmtcManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, PROPERTYKEY, WAIT_TIMEOUT, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, PlaySoundW, IMMDevice, IMMDeviceEnumerator,
    IMMEndpoint, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE,
    PKEY_AudioEndpoint_FormFactor, SND_ASYNC, SND_MEMORY, SND_NODEFAULT,
};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CLSCTX_ALL,
    STGM_READ,
};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_HCOUNTER, PDH_HQUERY,
};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, SetSuspendState, SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    SYSTEM_POWER_STATUS,
};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::{
    GetPhysicallyInstalledSystemMemory, GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentThreadId, GetSystemTimes, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW, SetPriorityClass, BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SNATIVELANGUAGENAME};
use windows::Win32::System::Diagnostics::Debug::Beep;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetLastInputInfo, RegisterHotKey, SendInput, UnregisterHotKey, HOT_KEY_MODIFIERS, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, LASTINPUTINFO, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    VIRTUAL_KEY, VK_LWIN, VK_Q, VK_RWIN, VK_SPACE,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Downloads, FOLDERID_Pictures, IShellItem, SHAppBarMessage, SHCreateItemFromParsingName, SHGetKnownFolderPath, SHQueryUserNotificationState, ShellExecuteW,
    APPBARDATA, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, KF_FLAG_DEFAULT, QUNS_PRESENTATION_MODE,
};
use windows::Win32::Graphics::Gdi::{
    GetDC, GetDeviceCaps, GetMonitorInfoW, GetSysColor, MonitorFromWindow, ReleaseDC, COLOR_DESKTOP, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, VREFRESH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, SendMessageTimeoutW, WindowFromPoint, GA_ROOT, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    EnumWindows, FindWindowExW, GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetWindow, GetWindowLongW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, IsZoomed, PostMessageW,
    SetForegroundWindow, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, ShowWindowAsync, SW_MAXIMIZE, SW_MINIMIZE, SW_SHOWNORMAL, WM_CLOSE, WS_CAPTION, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    GetTopWindow, SetWindowPos, SystemParametersInfoW, GW_HWNDNEXT, GW_HWNDPREV, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
    SPI_GETDESKWALLPAPER, SPI_SETDESKWALLPAPER, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    CallNextHookEx, SetWindowsHookExW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, WH_KEYBOARD_LL,
    WM_APP, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::settings::{Key, Shortcut};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const FPS_SESSION_NAME: &str = "NimbusIslandFPS";

// ---------------------------------------------------------------------------
// Tiny blocking executor for WinRT IAsyncOperation (pure std, no extra crate).
// ---------------------------------------------------------------------------

/// Longest time one Windows media call may take. A media app that stops
/// answering would otherwise block the caller for ever.
const OP_TIMEOUT: Duration = Duration::from_millis(2500);

fn block_on<F: std::future::Future>(fut: F, timeout: Duration) -> Option<F::Output> {
    use std::task::{Context, Poll, Wake, Waker};
    struct ThreadWaker(thread::Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    let deadline = Instant::now() + timeout;
    loop {
        if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
            return Some(v);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        thread::park_timeout(left);
    }
}

fn wait_op<T: windows::core::RuntimeType>(op: IAsyncOperation<T>) -> windows::core::Result<T> {
    match block_on(op.clone().into_future(), OP_TIMEOUT) {
        Some(result) => result,
        None => {
            let _ = op.Cancel();
            // HRESULT_FROM_WIN32(ERROR_TIMEOUT)
            Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                0x8007_05B4_u32 as i32,
            )))
        }
    }
}
/// The same for a thread that shows a window of Windows or opens programs.
pub fn shell_init() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

pub fn com_init() {
    unsafe {
        // MTA lets WinRT async operations complete on the thread pool while
        // this thread blocks in the tiny executor. STA would need a message pump.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn hstr(r: windows::core::Result<HSTRING>) -> String {
    match r {
        Ok(h) => h.to_string_lossy(),
        Err(_) => String::new(),
    }
}

// ---------------------------------------------------------------------------
// Asset / program paths
// ---------------------------------------------------------------------------

pub fn find_asset(rel: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent()?.to_path_buf();
        for _ in 0..5 {
            let p = dir.join("assets").join(rel);
            if p.exists() {
                return Some(p);
            }
            if let Some(parent) = dir.parent() {
                dir = parent.to_path_buf();
            } else {
                break;
            }
        }
    }
    None
}

/// The folder the program runs from.
pub fn app_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

// ---------------------------------------------------------------------------
// Media (Windows SMTC)
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct MediaInfo {
    pub ok: bool,
    pub has_session: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// What the app calls itself, and its name.
    pub source: String,
    pub source_label: String,
    pub playing: bool,
    pub position: f64,
    pub duration: f64,
    pub can_next: bool,
    pub can_prev: bool,
    pub can_seek: bool,
    /// The app plays the same song again and again, or not. None if it cannot do that.
    pub repeats: Option<bool>,
    /// When the app last told the place in the song, in the time of Windows.
    pub told: i64,
    /// Only the page of this film is known. It has not played yet.
    pub page: bool,
    /// Another app has something too, so the user can turn to it.
    pub other: bool,
}

impl MediaInfo {
    pub fn empty() -> Self {
        MediaInfo {
            ok: true,
            has_session: false,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            source: String::new(),
            source_label: "Media".to_string(),
            playing: false,
            position: 0.0,
            duration: 0.0,
            can_next: false,
            can_prev: false,
            can_seek: false,
            repeats: None,
            told: 0,
            page: false,
            other: false,
        }
    }
    pub fn unavailable() -> Self {
        let mut m = Self::empty();
        m.ok = false;
        m
    }
}

pub enum ArtBytes {
    /// The cover has not changed since the last poll.
    Same,
    /// This track has no cover.
    None,
    New(Vec<u8>),
}

/// The cover of a song that `MediaSystem::poll` has found, not fetched yet.
pub struct Cover {
    key: String,
    from: Option<IRandomAccessStreamReference>,
}

/// What an app has told Windows about its music.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MediaNews {
    /// Another app, another song, or it was started or paused.
    Song,
    /// Another place in the song. Some apps tell this all the time.
    Place,
}

pub struct MediaPoll {
    pub info: MediaInfo,
    /// None: nothing is known, so the old one stays.
    pub cover: Option<Cover>,
}

impl MediaPoll {
    /// No app has a song.
    pub fn nothing() -> Self {
        MediaPoll { info: MediaInfo::empty(), cover: Some(Cover { key: String::new(), from: None }) }
    }
}

pub enum MediaAction {
    PlayPause,
    Next,
    Prev,
    /// Seconds from the start.
    Seek(f64),
    /// Play the same song again and again.
    Repeat(bool),
}

/// Which app is shown when several have a song or a film, and which ones have begun.
#[derive(Default)]
struct Turns {
    /// The apps that play and are known to. None until somebody has looked.
    known: Option<Vec<String>>,
    /// The app that the user has turned to or that has begun last, when Windows named
    /// another one, and that one.
    chosen: Option<(String, String)>,
    /// Every app that plays or is paused, and whether it plays.
    all: Vec<(String, bool)>,
    /// The app that Windows names, and the one that is looked at.
    named: String,
    at: String,
}

impl Turns {
    fn playing(&self) -> Vec<String> {
        self.all.iter().filter(|(_, plays)| *plays).map(|(app, _)| app.clone()).collect()
    }

    /// The app to show. One that has begun comes first, until `begins` has been asked
    /// about it: Windows often goes on naming the old one while that still plays.
    fn shown(&mut self, named: String, all: Vec<(String, bool)>) -> String {
        (self.named, self.all) = (named, all);
        let playing = self.playing();
        let known = self.known.get_or_insert_with(|| playing.clone());
        known.retain(|app| playing.contains(app));
        self.chosen = self.chosen.take().filter(|(app, then)| {
            *then == self.named && self.all.iter().any(|(name, _)| name == app)
        });
        let begun = |app: &&String| playing.contains(app) && !known.contains(app);
        let new = Some(&self.named).filter(begun).or_else(|| playing.iter().find(begun));
        self.at = new.or(self.chosen.as_ref().map(|(app, _)| app)).unwrap_or(&self.named).clone();
        self.at.clone()
    }

    fn has_other(&self, shown: &str) -> bool {
        self.all.iter().any(|(app, _)| app != shown)
    }

    /// Turn to the next app after the one that is shown.
    fn turn(&mut self) {
        let at = self.all.iter().position(|(app, _)| *app == self.at).map_or(0, |i| i + 1);
        let next = self.all.iter().cycle().skip(at).take(self.all.len()).find(|(app, _)| *app != self.at);
        if let Some((app, _)) = next {
            self.chosen = Some((app.clone(), self.named.clone()));
            self.known = Some(self.playing());
        }
    }

    /// Has this app begun to play since it was asked last?
    fn begins(&mut self, app: &str) -> bool {
        let known = self.known.get_or_insert_default();
        let new = !known.iter().any(|name| name == app);
        if new {
            known.push(app.to_string());
            self.chosen = Some((app.to_string(), self.named.clone()));
        }
        new
    }
}

type OnNews = Arc<dyn Fn(MediaNews) + Send + Sync>;

pub struct MediaSystem {
    manager: Option<SmtcManager>,
    /// Is called at once when an app tells something.
    on_news: OnNews,
    /// The app that is listened to, and whether Windows has chosen another since.
    heard: Option<(String, SmtcSession)>,
    other: Arc<AtomicBool>,
    /// The other apps, which only tell when they start and stop.
    beside: Vec<(String, SmtcSession)>,
    /// The app that the island goes on showing while Windows names another one.
    kept: Option<SmtcSession>,
    turns: Turns,
    art_key: String,
    art_hash: u64,
    art_checks: u8,
}

impl MediaSystem {
    pub fn new(on_news: impl Fn(MediaNews) + Send + Sync + 'static) -> Self {
        MediaSystem {
            manager: None,
            on_news: Arc::new(on_news),
            heard: None,
            other: Arc::new(AtomicBool::new(true)),
            beside: Vec::new(),
            kept: None,
            turns: Turns::default(),
            art_key: String::new(),
            art_hash: 0,
            art_checks: 0,
        }
    }

    /// Make the next poll deliver the cover again.
    pub fn forget_art(&mut self) {
        self.art_key.clear();
        self.art_hash = 0;
    }

    /// An app has told something about its song, which may be the cover.
    pub fn look_at_art(&mut self) {
        self.art_checks = self.art_checks.max(1);
    }

    /// Fetch the cover, unless it is known.
    pub fn art(&mut self, cover: Cover) -> ArtBytes {
        let Cover { key, from: thumb } = cover;
        if key != self.art_key {
            self.art_key = key;
            // Many apps publish the new title before the new cover, so look
            // again on the next two polls.
            self.art_checks = 3;
        }
        if self.art_checks == 0 {
            return ArtBytes::Same;
        }
        self.art_checks -= 1;
        let bytes = thumb.and_then(|t| fetch_artwork(&t));
        let hash = match &bytes {
            Some(b) => {
                let mut h = DefaultHasher::new();
                b.hash(&mut h);
                h.finish().max(1)
            }
            None => 0,
        };
        if hash == self.art_hash {
            return ArtBytes::Same;
        }
        self.art_hash = hash;
        match bytes {
            Some(b) => ArtBytes::New(b),
            None => ArtBytes::None,
        }
    }
    fn manager(&mut self) -> Option<SmtcManager> {
        if self.manager.is_none() {
            let op = SmtcManager::RequestAsync().ok()?;
            self.manager = wait_op(op).ok();
            if let Some(manager) = &self.manager {
                let _ = manager.CurrentSessionChanged(&self.other_app());
                let _ = manager.SessionsChanged(&self.other_app());
            }
        }
        self.manager.clone()
    }

    fn other_app<T: windows::core::RuntimeType + 'static>(&self) -> TypedEventHandler<SmtcManager, T> {
        let (tell, other) = (self.on_news.clone(), self.other.clone());
        TypedEventHandler::new(move |_, _| {
            other.store(true, Ordering::Release);
            tell(MediaNews::Song);
            Ok(())
        })
    }

    fn news<T: windows::core::RuntimeType + 'static>(&self, news: MediaNews) -> TypedEventHandler<SmtcSession, T> {
        let tell = self.on_news.clone();
        TypedEventHandler::new(move |_, _| {
            tell(news);
            Ok(())
        })
    }

    /// Let this app tell about its music, so nobody has to ask again and again, and the
    /// others when they begin.
    fn listen_to(&mut self, session: &SmtcSession, app: &str, all: &[(String, bool, SmtcSession)]) {
        let other = self.other.swap(false, Ordering::AcqRel);
        if other || !all.iter().map(|(name, ..)| name).eq(self.beside.iter().map(|(name, _)| name)) {
            self.beside = all.iter().map(|(name, _, session)| (name.clone(), session.clone())).collect();
            for (_, session) in &self.beside {
                let _ = session.PlaybackInfoChanged(&self.news(MediaNews::Song));
            }
        }
        if !other && self.heard.as_ref().is_some_and(|(name, _)| name == app) {
            return;
        }
        // The old one stops telling when nobody holds it any more.
        let _ = session.PlaybackInfoChanged(&self.news(MediaNews::Song));
        let _ = session.MediaPropertiesChanged(&self.news(MediaNews::Song));
        let _ = session.TimelinePropertiesChanged(&self.news(MediaNews::Place));
        self.heard = Some((app.to_string(), session.clone()));
    }

    pub fn poll(&mut self) -> MediaPoll {
        self.kept = None;
        let Some(manager) = self.manager() else {
            return MediaPoll {
                info: MediaInfo::unavailable(),
                cover: None,
            };
        };
        let session = match manager.GetCurrentSession() {
            Ok(s) => s,
            Err(_) => {
                self.heard = None;
                return MediaPoll::nothing();
            }
        };
        let named = hstr(session.SourceAppUserModelId());
        let all = self.sessions();
        let source = self.turns.shown(named, all.iter().map(|(app, plays, _)| (app.clone(), *plays)).collect());
        if source != self.turns.named {
            self.kept = all.iter().find(|(app, ..)| *app == source).map(|(.., session)| session.clone());
        }
        let session = self.kept.clone().unwrap_or(session);
        self.listen_to(&session, &source, &all);
        self.look_at(&session, source)
    }

    /// The song of this app, whichever one Windows names. Until the next poll the
    /// commands go there too.
    pub fn poll_app(&mut self, app: &str) -> Option<MediaPoll> {
        let session = self.sessions().into_iter().find(|(name, ..)| name == app)?.2;
        self.kept = Some(session.clone());
        Some(self.look_at(&session, app.to_string()))
    }

    /// Every app that plays something or has paused it, each one once.
    fn sessions(&mut self) -> Vec<(String, bool, SmtcSession)> {
        let Some(all) = self.manager().and_then(|m| m.GetSessions().ok()) else {
            return Vec::new();
        };
        let state = |s: &SmtcSession| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).ok();
        let mut found: Vec<_> = all
            .into_iter()
            .filter_map(|s| Some((state(&s)?, s)))
            .filter(|(state, _)| matches!(*state, PlaybackStatus::Playing | PlaybackStatus::Paused))
            .map(|(state, s)| (hstr(s.SourceAppUserModelId()), state == PlaybackStatus::Playing, s))
            .collect();
        // By name, so that turning always goes the same way round.
        found.sort_by(|a, b| (&a.0, !a.1).cmp(&(&b.0, !b.1)));
        found.dedup_by(|b, a| a.0 == b.0);
        found
    }

    fn look_at(&self, session: &SmtcSession, source: String) -> MediaPoll {
        let other = self.turns.has_other(&source);
        let mut poll = Self::read(session, source);
        poll.info.other = other;
        poll
    }

    /// Show what the next app has. The commands go there as well.
    pub fn turn(&mut self) {
        self.turns.turn();
    }

    /// Has this app begun to play since it was asked last?
    pub fn has_begun(&mut self, app: &str) -> bool {
        self.turns.begins(app)
    }

    /// When this app has told its place last, if it is paused.
    pub fn rests(&mut self, app: &str) -> Option<i64> {
        let (.., session) = self.sessions().into_iter().find(|(name, plays, _)| name == app && !plays)?;
        session.GetTimelineProperties().and_then(|t| t.LastUpdatedTime()).ok().map(|t| t.universal_time)
    }

    /// Pause every app but this one.
    pub fn pause_others(&mut self, app: &str) {
        for (_, _, session) in self.sessions().into_iter().filter(|(name, plays, _)| *plays && name != app) {
            let _ = session.TryPauseAsync().and_then(wait_op);
        }
    }

    fn read(session: &SmtcSession, source: String) -> MediaPoll {
        let props = match session
            .TryGetMediaPropertiesAsync()
            .map_err(|_| ())
            .and_then(|op| wait_op(op).map_err(|_| ()))
        {
            Ok(p) => p,
            Err(_) => {
                return MediaPoll {
                    info: MediaInfo::unavailable(),
                    cover: None,
                }
            }
        };
        let title = hstr(props.Title()).trim().to_string();
        let artist = hstr(props.Artist()).trim().to_string();
        let album = hstr(props.AlbumTitle()).trim().to_string();
        let source_label = source_label(&source);

        let mut playing = false;
        let mut can_next = true;
        let mut can_prev = true;
        let mut can_seek = false;
        let mut repeats = None;
        if let Ok(info) = session.GetPlaybackInfo() {
            playing = info
                .PlaybackStatus()
                .map(|s| s == PlaybackStatus::Playing)
                .unwrap_or(false);
            if let Ok(controls) = info.Controls() {
                can_next = controls.IsNextEnabled().unwrap_or(true);
                can_prev = controls.IsPreviousEnabled().unwrap_or(true);
                can_seek = controls.IsPlaybackPositionEnabled().unwrap_or(false);
                if controls.IsRepeatEnabled().unwrap_or(false) {
                    let mode = info.AutoRepeatMode().and_then(|mode| mode.Value());
                    repeats = Some(mode == Ok(MediaPlaybackAutoRepeatMode::Track));
                }
            }
        }

        let mut duration = 0.0f64;
        let mut position = 0.0f64;
        let mut told = 0;
        if let Ok(tl) = session.GetTimelineProperties() {
            told = tl.LastUpdatedTime().map_or(0, |t| t.universal_time);
            let start = tl.StartTime().map(|t| t.duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.duration).unwrap_or(0);
            let pos = tl.Position().map(|t| t.duration).unwrap_or(0);
            duration = ((end - start) as f64 / 1e7).max(0.0);
            position = ((pos - start) as f64 / 1e7).max(0.0);
            if playing {
                let since = (unix_now_ticks_1601() - told) as f64 / 1e7;
                if since > 0.0 && since < 3600.0 {
                    position += since;
                }
            }
            if duration > 0.0 {
                position = position.min(duration);
            }
            position = position.max(0.0);
        }

        let key = format!("{}|{}|{}|{}", title, artist, album, source);
        let cover = Some(Cover { key, from: props.Thumbnail().ok() });

        MediaPoll {
            info: MediaInfo {
                ok: true,
                has_session: true,
                title,
                artist,
                album,
                source,
                source_label,
                playing,
                position,
                duration,
                can_next,
                can_prev,
                can_seek,
                repeats,
                told,
                page: false,
                other: false,
            },
            cover,
        }
    }
    /// Does the app play now, or does it begin in the next moment? Some take a
    /// command and do nothing.
    pub fn begins(&mut self) -> bool {
        let session = self.kept.clone().or_else(|| self.manager()?.GetCurrentSession().ok());
        let until = Instant::now() + Duration::from_millis(700);
        while let Some(session) = &session {
            if session.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(PlaybackStatus::Playing) {
                return true;
            }
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        false
    }

    pub fn command(&mut self, action: MediaAction) -> bool {
        let Some(manager) = self.manager() else {
            return false;
        };
        let Some(session) = self.kept.clone().or_else(|| manager.GetCurrentSession().ok()) else {
            return false;
        };
        let result = match action {
            MediaAction::PlayPause => session.TryTogglePlayPauseAsync(),
            MediaAction::Next => session.TrySkipNextAsync(),
            MediaAction::Prev => session.TrySkipPreviousAsync(),
            MediaAction::Seek(seconds) => {
                let start = session.GetTimelineProperties().and_then(|t| t.StartTime()).map_or(0, |t| t.duration);
                session.TryChangePlaybackPositionAsync(start + (seconds * 1e7) as i64)
            }
            MediaAction::Repeat(on) => {
                let mode = if on { MediaPlaybackAutoRepeatMode::Track } else { MediaPlaybackAutoRepeatMode::None };
                session.TryChangeAutoRepeatModeAsync(mode)
            }
        };
        match result.map_err(|_| ()).and_then(|op| wait_op(op).map_err(|_| ())) {
            Ok(ok) => ok,
            Err(_) => false,
        }
    }
}

#[cfg(test)]
mod turns {
    use super::Turns;

    /// The app that is shown when `named` is the one of Windows. A `*` marks what plays.
    fn look(turns: &mut Turns, named: &str, apps: &str) -> String {
        let all = apps.split(' ').map(|app| (app.trim_end_matches('*').to_string(), app.ends_with('*'))).collect();
        turns.shown(named.to_string(), all)
    }

    #[test]
    fn what_begins_is_told_once() {
        let mut t = Turns::default();
        assert_eq!(look(&mut t, "Song", "Song*"), "Song");
        assert!(!t.begins("Song"), "it played before the island was started");
        assert_eq!(look(&mut t, "Web", "Song* Web*"), "Web");
        assert!(t.begins("Web") && !t.begins("Web") && !t.begins("Song"));
        // The song was paused by that, and the user goes on with it.
        look(&mut t, "Web", "Song Web*");
        look(&mut t, "Song", "Song* Web*");
        assert!(t.begins("Song") && !t.begins("Web"));
    }

    #[test]
    fn what_begins_is_seen_while_windows_names_another() {
        let mut t = Turns::default();
        look(&mut t, "Song", "Song* Web");
        assert_eq!(look(&mut t, "Song", "Song* Web*"), "Web");
        assert_eq!(look(&mut t, "Song", "Song* Web*"), "Web", "until somebody has judged it");
        assert_eq!(look(&mut t, "Song", "Song* Web"), "Song", "it was a preview and is over");
        look(&mut t, "Song", "Song* Web*");
        assert!(t.begins("Web"));
        assert_eq!(look(&mut t, "Song", "Song Web*"), "Web", "the song is paused");
        // And the song again, also while Windows names the film.
        look(&mut t, "Web", "Song Web*");
        assert_eq!(look(&mut t, "Web", "Song* Web*"), "Song");
        assert!(t.begins("Song"));
        assert_eq!(look(&mut t, "Web", "Song* Web"), "Song");
        assert_eq!(look(&mut t, "Web", "Song* Web*"), "Web", "and the film once more");
    }

    #[test]
    fn the_user_turns_to_the_other_app() {
        let mut t = Turns::default();
        look(&mut t, "Web", "Song Web*");
        assert!(t.has_other("Web"));
        t.turn();
        assert_eq!(look(&mut t, "Web", "Song Web*"), "Song", "and it stays");
        assert_eq!(look(&mut t, "Web", "Song Web*"), "Song");
        t.turn();
        assert_eq!(look(&mut t, "Web", "Song Web*"), "Web", "and back");
        t.turn();
        assert_eq!(look(&mut t, "Song", "Song* Web*"), "Song");
        assert!(t.begins("Song"), "the user has started it");
    }

    #[test]
    fn a_choice_ends_when_something_else_begins_or_the_app_is_closed() {
        let mut t = Turns::default();
        look(&mut t, "Web", "Song Web");
        t.turn();
        assert_eq!(look(&mut t, "Web", "Song Web*"), "Web", "a video was started");
        t.turn();
        assert_eq!(look(&mut t, "Web", "Web*"), "Web");
        assert!(!t.has_other("Web"));
        t.turn();
        assert_eq!(look(&mut t, "Web", "Web*"), "Web", "there is nothing to turn to");
        // Three go round.
        let mut t = Turns::default();
        let mut round = vec![look(&mut t, "A", "A B C")];
        for _ in 0..3 {
            t.turn();
            round.push(look(&mut t, "A", "A B C"));
        }
        assert_eq!(round.concat(), "ABCA");
    }

    /// `TURN_APPS` names two players that begin one after the other. Nothing else that
    /// plays is touched, only looked at.
    #[test]
    #[ignore]
    fn live_two_players() {
        use super::*;
        com_init();
        let apps = std::env::var("TURN_APPS").unwrap();
        let (first, second) = apps.split_once(' ').unwrap();
        let mut media = MediaSystem::new(|_| {});
        let end = Instant::now() + Duration::from_secs(20);
        let mut begun = Vec::new();
        while begun.len() < 2 && Instant::now() < end {
            let info = media.poll().info;
            for (app, ..) in media.sessions().into_iter().filter(|(app, plays, _)| *plays && apps.contains(app.as_str())) {
                if media.has_begun(&app) {
                    println!("{app} begins, shown {}, another one {}", info.source, info.other);
                    begun.push(app);
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(begun, [first, second]);
        let count = media.sessions().len();
        let mut seen = Vec::new();
        for _ in 0..=count {
            let info = media.poll().info;
            assert!(info.other);
            println!("shown: {} playing {}", info.source, info.playing);
            seen.push(info.source);
            media.turn();
        }
        assert!(seen.iter().any(|s| s == first) && seen.iter().any(|s| s == second) && seen.first() == seen.last());
        let old = media.sessions().into_iter().find(|(app, ..)| app == first).unwrap().2;
        wait_op(old.TryPauseAsync().unwrap()).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let plays = |media: &mut MediaSystem, name: &str| media.sessions().iter().any(|(app, plays, _)| app == name && *plays);
        assert!(!plays(&mut media, first) && plays(&mut media, second), "only the first one is paused");
    }
}

fn unix_now_ticks_1601() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64 * 10_000_000 + d.subsec_nanos() as i64 / 100 + 116_444_736_000_000_000,
        Err(_) => 0,
    }
}

fn source_label(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    let pairs: [(&str, &str); 11] = [
        ("spotify", "Spotify"),
        ("zunemusic", "Media Player"),
        ("zunevideo", "Media Player"),
        ("wmplayer", "Windows Media Player"),
        ("musicbee", "MusicBee"),
        ("foobar", "foobar2000"),
        ("vlc", "VLC"),
        ("msedge", "Edge"),
        ("chrome", "Chrome"),
        ("brave", "Brave"),
        ("firefox", "Firefox"),
    ];
    for (needle, label) in pairs {
        if lower.contains(needle) {
            return label.to_string();
        }
    }
    if lower.contains("applemusic") || lower.contains("itunes") {
        return "Apple Music".to_string();
    }
    if lower.contains("youtube") {
        return "YouTube".to_string();
    }
    let name = source.split('!').next().unwrap_or("");
    // A store app has the number of its maker behind its name.
    let name = name.rsplit_once('_').filter(|(_, maker)| maker.len() == 13).map_or(name, |(name, _)| name);
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim();
    if stem.is_empty() {
        "Media".to_string()
    } else {
        stem.to_string()
    }
}

fn fetch_artwork(thumb: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = wait_op(thumb.OpenReadAsync().ok()?).ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = wait_op(reader.LoadAsync(size as u32).ok()?).ok()?;
    let len = (loaded.min(size as u32)) as usize;
    let mut buf = vec![0u8; len];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

// ---------------------------------------------------------------------------
// Notifications of other programs
// ---------------------------------------------------------------------------

/// One notification, as the island shows it.
#[derive(Clone, Default)]
pub struct Notice {
    pub app: String,
    /// What Windows calls the program. Empty if it cannot be opened with that.
    pub app_id: String,
    pub title: String,
    pub body: String,
    /// The program's icon as a picture file.
    pub icon: Option<Vec<u8>>,
}

pub enum NoticePoll {
    Nothing,
    /// The oldest first.
    New(Vec<Notice>),
    /// Windows does not let programs read notifications (its privacy settings).
    Blocked,
}

/// When Windows has written down a notification for the last time. Looking at this costs
/// nearly nothing, asking for all of them costs one percent of a core.
pub fn notices_written() -> Option<std::time::SystemTime> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    let file = std::path::Path::new(&base).join("Microsoft\\Windows\\Notifications\\wpndatabase.db-wal");
    std::fs::metadata(file).ok()?.modified().ok()
}

pub struct NoticeFeed {
    /// Notifications that were already there at the last look.
    seen: Option<Vec<u32>>,
    /// Those that came after this count at the first look too. In the time of Windows,
    /// 100 nanoseconds since 1601.
    since: Option<i64>,
}

impl NoticeFeed {
    /// `long` tells how long ago they began to count, if any of those from before do.
    pub fn new(long: Option<Duration>) -> Self {
        let since = |long: Duration| (crate::clips::unix_ms() as i64 - long.as_millis() as i64) * 10_000 + 116_444_736_000_000_000;
        NoticeFeed { seen: None, since: long.map(since) }
    }

    /// Look for new notifications. Windows reports them by itself only to store
    /// apps.
    pub fn poll(&mut self) -> NoticePoll {
        match self.read() {
            Ok(new) if new.is_empty() => NoticePoll::Nothing,
            Ok(new) => NoticePoll::New(new),
            Err(_) => NoticePoll::Blocked,
        }
    }

    fn read(&mut self) -> windows::core::Result<Vec<Notice>> {
        let listener = UserNotificationListener::Current()?;
        if listener.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed
            && wait_op(listener.RequestAccessAsync()?)? != UserNotificationListenerAccessStatus::Allowed
        {
            return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_ACCESSDENIED));
        }
        let all: Vec<UserNotification> =
            wait_op(listener.GetNotificationsAsync(NotificationKinds::Toast)?)?.into_iter().collect();
        let ids: Vec<u32> = all.iter().filter_map(|n| n.Id().ok()).collect();
        let came = |n: &UserNotification| n.CreationTime().map_or(0, |t| t.universal_time);
        let seen = self.seen.replace(ids);
        let is_new = |n: &UserNotification| match &seen {
            Some(seen) => n.Id().is_ok_and(|id| !seen.contains(&id)),
            None => self.since.is_some_and(|since| came(n) >= since),
        };
        let mut new: Vec<_> = all.iter().filter(|n| is_new(n)).collect();
        new.sort_by_key(|n| came(n));
        Ok(new.into_iter().filter_map(read_notice).collect())
    }
}

fn read_notice(n: &UserNotification) -> Option<Notice> {
    let program = n.AppInfo();
    let app_id = program.as_ref().map_or(String::new(), |a| hstr(a.AppUserModelId()));
    let info = program.and_then(|a| a.DisplayInfo());
    let app = info.as_ref().map_or(String::new(), |i| hstr(i.DisplayName()));
    let visual = n.Notification().ok()?.Visual().ok()?;
    let binding = KnownNotificationBindings::ToastGeneric()
        .and_then(|name| visual.GetBinding(&name))
        .or_else(|_| visual.Bindings()?.GetAt(0));
    let mut lines: Vec<String> = binding
        .and_then(|b| b.GetTextElements())
        .map(|texts| texts.into_iter().map(|t| one_line(&hstr(t.Text()))).filter(|t| !t.is_empty()).collect())
        .unwrap_or_default();
    if lines.is_empty() {
        if app.is_empty() {
            return None;
        }
        lines.push(String::new()); // The island says that something came.
    }
    let icon = info
        .and_then(|i| i.GetLogo(windows::Foundation::Size { Width: 64.0, Height: 64.0 }))
        .ok()
        .and_then(|logo| fetch_artwork(&logo.cast().ok()?));
    let title = lines.remove(0);
    let app_id = if is_app(&app_id) { app_id } else { String::new() };
    Some(Notice { app, app_id, title, body: lines.join(" · "), icon })
}

/// Where Windows keeps everything that is in the start menu.
fn app_path(id: &str) -> String {
    format!("shell:AppsFolder\\{id}")
}

/// Can Windows open a program by this name?
fn is_app(id: &str) -> bool {
    let plain = !id.is_empty() && !id.contains(['"', '/']) && !id.chars().any(char::is_control);
    let path = HSTRING::from(app_path(id));
    plain && unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&path, None) }.is_ok()
}

/// Open the program that sent a notification, or bring it to the front.
/// Explorer does it, so the program does not get the rights of the island.
pub fn open_app(id: &str) -> bool {
    explore(&app_path(id))
}

/// Let Explorer open a file, an address or a place of its own.
pub fn explore(target: &str) -> bool {
    let target = HSTRING::from(format!("\"{target}\""));
    let result = unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), &target, PCWSTR::null(), SW_SHOWNORMAL) };
    result.0 as isize > 32
}

/// The taskbars of Windows, on every screen.
fn taskbars() -> Vec<HWND> {
    let mut found = Vec::new();
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut after = None;
        for _ in 0..8 {
            let Ok(hwnd) = (unsafe { FindWindowExW(None, after, class, None) }) else { break };
            found.push(hwnd);
            after = Some(hwnd);
        }
    }
    found
}

/// The taskbar was taken away by the Dock of the island, not by anyone else.
static TASKBAR_HIDDEN: AtomicBool = AtomicBool::new(false);
/// The auto-hide state that the taskbar had before the Dock changed it.
const NO_STATE: u32 = u32::MAX;
static TASKBAR_WAS: AtomicU32 = AtomicU32::new(NO_STATE);
/// Explorer showed the taskbar while it was hidden, most likely for Start or search.
static SAW_VISIBLE: AtomicBool = AtomicBool::new(false);

/// This file is there for as long as the taskbar is away. If something ends the island
/// from outside, its next start finds it. It holds the state of the taskbar before.
fn taskbar_note() -> PathBuf {
    crate::settings::settings_path().with_file_name("taskbar.txt")
}

pub fn is_taskbar_hidden() -> bool {
    TASKBAR_HIDDEN.load(Ordering::Relaxed)
}

fn taskbar_appbar(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
}

/// The state that makes Windows let go of the strip of the taskbar. A taskbar that
/// already hides itself is left alone: every change makes Explorer show it again.
fn state_to_ask(state: u32) -> Option<u32> {
    (state & ABS_AUTOHIDE == 0).then_some(state | ABS_AUTOHIDE)
}

/// The programs of the shell that open from the taskbar: Start, search, the quick
/// settings and the like. Explorer shows its taskbar for a moment when one opens,
/// so the Dock steps aside instead of fighting it.
const SHELL_UI: &[&str] = &[
    "startmenuexperiencehost", "searchhost", "searchapp", "shellexperiencehost", "shellhost", "lockapp",
];

pub fn shell_ui_open() -> bool {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> windows::core::BOOL {
        let mut class = [0u16; 64];
        let n = GetClassNameW(window, &mut class).max(0) as usize;
        let name = String::from_utf16_lossy(&class[..n]).to_ascii_lowercase();
        let flyout = matches!(
            name.as_str(),
            "windows.ui.core.corewindow" | "applicationframewindow" | "xamlexplorerhostislandwindow" | "multitaskingviewframe"
        );
        if !flyout || !IsWindowVisible(window).as_bool() || !is_shown(window.0 as isize) {
            return true.into();
        }
        let mut rect = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(window, &mut rect).is_err() || rect.right - rect.left < 40 || rect.bottom - rect.top < 40 {
            return true.into();
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        let program = process_name(pid).to_ascii_lowercase();
        let ours = matches!(name.as_str(), "xamlexplorerhostislandwindow" | "multitaskingviewframe");
        if ours || SHELL_UI.contains(&program.as_str()) {
            *(found.0 as *mut bool) = true;
            return false.into();
        }
        true.into()
    }
    let mut open = false;
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut open as *mut bool as isize)) };
    open
}

/// Take the taskbar of Windows away while the Dock of the island stands in its place.
/// Windows brings it back now and then by itself, so this is asked again and again.
pub fn hide_taskbar() {
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    let bars = taskbars();
    let visible: Vec<HWND> = bars.iter().copied().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool()).collect();
    if visible.is_empty() {
        SAW_VISIBLE.store(false, Ordering::Relaxed);
        return;
    }
    // Explorer showed the taskbar a moment ago: it may be about to open Start.
    if TASKBAR_HIDDEN.load(Ordering::Relaxed) && !SAW_VISIBLE.swap(true, Ordering::Relaxed) {
        return;
    }
    let mut changed_state = false;
    if let Some(primary) = bars.first().copied() {
        let mut data = taskbar_appbar(primary);
        let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) as u32 };
        if TASKBAR_WAS.load(Ordering::Relaxed) == NO_STATE {
            TASKBAR_WAS.store(state, Ordering::Relaxed);
            let _ = std::fs::write(taskbar_note(), state.to_string());
        }
        if let Some(want) = state_to_ask(state) {
            let mut data = taskbar_appbar(primary);
            data.lParam = LPARAM(want as isize);
            unsafe {
                SHAppBarMessage(ABM_SETSTATE, &mut data);
            }
            changed_state = true;
        }
    }
    TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
    for hwnd in visible {
        let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
    }
    // A change of the state makes Explorer show the taskbar once more. Hide it
    // again at once; a taskbar that comes back later gets its moment for Start.
    SAW_VISIBLE.store(changed_state, Ordering::Relaxed);
}

/// The island was ended from outside while its Dock stood in the place of the taskbar.
pub fn return_taskbar() {
    if taskbar_note().exists() {
        let state = std::fs::read_to_string(taskbar_note()).ok().and_then(|text| text.trim().parse::<u32>().ok());
        if let Some(state) = state {
            TASKBAR_WAS.store(state, Ordering::Relaxed);
        }
        TASKBAR_HIDDEN.store(true, Ordering::Relaxed);
        show_taskbar();
    }
}

/// Bring the taskbar back, if it was taken away.
pub fn show_taskbar() {
    if !TASKBAR_HIDDEN.swap(false, Ordering::Relaxed) {
        return;
    }
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOW};
    let bars = taskbars();
    let was = TASKBAR_WAS.swap(NO_STATE, Ordering::Relaxed);
    if was != NO_STATE {
        if let Some(primary) = bars.first().copied() {
            let mut data = taskbar_appbar(primary);
            let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) as u32 };
            if state != was {
                let mut data = taskbar_appbar(primary);
                data.lParam = LPARAM(was as isize);
                unsafe {
                    SHAppBarMessage(ABM_SETSTATE, &mut data);
                }
            }
        }
    }
    for hwnd in bars {
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    }
    let _ = std::fs::remove_file(taskbar_note());
    SAW_VISIBLE.store(false, Ordering::Relaxed);
}

/// Is there a program that opens the links of Spotify?
pub fn has_spotify() -> bool {
    let key = w!("spotify\\shell\\open\\command");
    unsafe { RegGetValueW(HKEY_CLASSES_ROOT, key, PCWSTR::null(), RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

/// A window that someone can see and close.
#[derive(Clone)]
pub struct OpenWindow {
    pub window: isize,
    pub program: String,
    pub title: String,
}

/// The windows of all programs, without those of the desktop and of the island.
pub fn open_windows() -> Vec<OpenWindow> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> windows::core::BOOL {
        (*(list.0 as *mut Vec<HWND>)).push(window);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&mut all as *mut _ as isize)) };
    all.into_iter().filter_map(open_window).collect()
}

pub(crate) fn open_window(window: HWND) -> Option<OpenWindow> {
    let (mut pid, mut title, mut class) = (0, [0u16; 256], [0u16; 64]);
    unsafe {
        let tool = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        let owned = GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
        if tool || owned || !IsWindowVisible(window).as_bool() {
            return None;
        }
        GetWindowThreadProcessId(window, Some(&mut pid));
        let long = GetWindowTextW(window, &mut title).max(0) as usize;
        let title = String::from_utf16_lossy(&title[..long]);
        let long = GetClassNameW(window, &mut class).max(0) as usize;
        let desktop = ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&&*String::from_utf16_lossy(&class[..long]));
        let program = process_name(pid);
        let fine = !title.is_empty() && !program.is_empty() && !desktop && pid != std::process::id();
        fine.then(|| OpenWindow { window: window.0 as isize, program, title })
    }
}

/// Can it be seen on this desktop? Apps of the Store leave windows behind that Windows
/// counts as visible.
pub fn is_shown(window: isize) -> bool {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    let mut cloaked = 0u32;
    let to = (&mut cloaked as *mut u32).cast();
    let known = unsafe { DwmGetWindowAttribute(HWND(window as *mut _), DWMWA_CLOAKED, to, size_of::<u32>() as u32) };
    known.is_err() || cloaked == 0
}

/// Bring the window of another program to the front, also out of the taskbar.
pub fn bring_up(window: isize) {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE};
    let hwnd = HWND(window as *mut _);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Ask a window to close, as the button in its corner does.
pub fn close_window(window: isize) {
    let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// What can be done with the window in front.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Front {
    Smaller,
    Bigger,
    Close,
}

/// Returns false if there is only the desktop.
pub fn change_front(how: Front) -> bool {
    let front = unsafe { GetForegroundWindow() };
    if !open_windows().iter().any(|w| w.window == front.0 as isize) {
        return false;
    }
    match how {
        Front::Close => close_window(front.0 as isize),
        Front::Smaller => _ = unsafe { ShowWindowAsync(front, SW_MINIMIZE) },
        Front::Bigger => _ = unsafe { ShowWindowAsync(front, SW_MAXIMIZE) },
    }
    true
}

/// Put two windows side by side: the one in front on the left half of the screen, and
/// the next one on the right. Returns false if there are not two windows.
pub fn side_by_side() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, ShowWindow, SPI_GETWORKAREA, SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER};
    let front = unsafe { GetForegroundWindow() };
    let mut windows = open_windows();
    windows.retain(|w| is_shown(w.window));
    let Some(first) = windows.iter().find(|w| w.window == front.0 as isize).or_else(|| windows.first()) else { return false };
    let Some(second) = windows.iter().find(|w| w.window != first.window) else { return false };
    let mut area = windows::Win32::Foundation::RECT::default();
    let _ = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    if area.right <= area.left || area.bottom <= area.top {
        return false;
    }
    let half = (area.right - area.left) / 2;
    for (window, x, width) in [(first.window, area.left, half), (second.window, area.left + half, area.right - area.left - half)] {
        let hwnd = HWND(window as *mut _);
        unsafe {
            // Out of the taskbar first, and there it may still fill the screen.
            for _ in 0..2 {
                if IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
            }
            let _ = SetWindowPos(hwnd, None, x, area.top, width, area.bottom - area.top, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    true
}

/// How long the user can still change their mind.
pub const LEAVES_IN: Duration = Duration::from_secs(60);

/// Shut the computer down after that time, or start it again. None takes that back.
/// Windows is asked without force, so an app with something unsaved can stop it.
pub fn leave(restart: Option<bool>) {
    static ASKED: AtomicU32 = AtomicU32::new(0);
    let turn = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    let Some(restart) = restart else { return };
    std::thread::spawn(move || {
        std::thread::sleep(LEAVES_IN);
        if ASKED.load(Ordering::Relaxed) == turn {
            let program = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()) + "\\System32\\shutdown.exe";
            let _ = Command::new(program).args([if restart { "/r" } else { "/s" }, "/t", "0"]).creation_flags(CREATE_NO_WINDOW).spawn();
        }
    });
}

/// Lock the computer, as Windows and L do.
pub fn lock() {
    let _ = unsafe { windows::Win32::System::Shutdown::LockWorkStation() };
}

/// The screen stays on, and the computer too, until it is told otherwise or the
/// island is closed. It counts for the thread that asks.
pub fn keep_awake(on: bool) {
    let wanted = if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
    unsafe { SetThreadExecutionState(wanted) };
}

/// Send the computer to sleep. The call only returns when it wakes up again.
pub fn sleep() {
    std::thread::spawn(|| unsafe { SetSuspendState(0, 0, 0) });
}

/// Shut down or restart at once, without the minute to change the mind.
pub fn leave_now(restart: bool) {
    let program = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()) + "\\System32\\shutdown.exe";
    let _ = Command::new(program).args([if restart { "/r" } else { "/s" }, "/t", "0"]).creation_flags(CREATE_NO_WINDOW).spawn();
}

/// Hibernate the computer. Falls back to `shutdown /h` when the direct call is refused.
pub fn hibernate() {
    std::thread::spawn(|| {
        if unsafe { SetSuspendState(1, 0, 0) } != 0 {
            return;
        }
        let program = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()) + "\\System32\\shutdown.exe";
        let _ = Command::new(program).args(["/h"]).creation_flags(CREATE_NO_WINDOW).spawn();
    });
}

/// The Windows key was pressed alone: the main window should toggle the Launchpad.
pub const WM_WIN_KEY: u32 = WM_APP + 50;

static WIN_MENU_ON: AtomicBool = AtomicBool::new(false);
static WIN_HELD: AtomicBool = AtomicBool::new(false);
static WIN_SENT: AtomicBool = AtomicBool::new(false);
static WIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static WIN_HOOK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Watch the Windows key for the Launchpad. The hook is installed once, on the
/// thread with the message loop, and only swallows the key while the setting is on.
pub fn watch_win_key(hwnd: HWND, on: bool) {
    WIN_MENU_ON.store(on, Ordering::Relaxed);
    WIN_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
    if !on {
        WIN_HELD.store(false, Ordering::Relaxed);
        let hook = WIN_HOOK.swap(0, Ordering::Relaxed);
        if hook != 0 {
            use windows::Win32::UI::WindowsAndMessaging::{HHOOK, UnhookWindowsHookEx};
            let _ = unsafe { UnhookWindowsHookEx(HHOOK(hook as *mut c_void)) };
        }
        if WIN_SENT.swap(false, Ordering::Relaxed) {
            unsafe { win_key_input(VIRTUAL_KEY(WIN_KEY_DOWN.load(Ordering::Relaxed) as u16), true) };
        }
        return;
    }
    if WIN_HOOK.load(Ordering::Relaxed) != 0 {
        return;
    }
    unsafe {
        let Ok(module) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) else { return };
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(win_key_hook), Some(HINSTANCE(module.0)), 0);
        if let Ok(hook) = hook {
            WIN_HOOK.store(hook.0 as isize, Ordering::Relaxed);
        }
    }
}

unsafe fn win_key_input(key: VIRTUAL_KEY, up: bool) {
    let flags = KEYBD_EVENT_FLAGS(if up { 2 } else { 0 });
    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    SendInput(&[input], size_of::<INPUT>() as i32);
}

unsafe extern "system" fn win_key_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code < 0 || !WIN_MENU_ON.load(Ordering::Relaxed) {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
    if kb.flags.0 & LLKHF_INJECTED.0 != 0 {
        return CallNextHookEx(None, code, wparam, lparam);
    }
    let msg = wparam.0 as u32;
    let is_win = kb.vkCode == VK_LWIN.0 as u32 || kb.vkCode == VK_RWIN.0 as u32;
    let key = VIRTUAL_KEY(kb.vkCode as u16);
    if is_win && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) {
        if WIN_HELD.swap(true, Ordering::Relaxed) {
            return LRESULT(1);
        }
        WIN_SENT.store(false, Ordering::Relaxed);
        WIN_KEY_DOWN.store(key.0 as u32, Ordering::Relaxed);
        return LRESULT(1);
    }
    if is_win && (msg == WM_KEYUP || msg == WM_SYSKEYUP) {
        if !WIN_HELD.load(Ordering::Relaxed) {
            return CallNextHookEx(None, code, wparam, lparam);
        }
        if WIN_KEY_DOWN.load(Ordering::Relaxed) != key.0 as u32 { return LRESULT(1); }
        if WIN_SENT.swap(false, Ordering::Relaxed) {
            WIN_HELD.store(false, Ordering::Relaxed);
            return CallNextHookEx(None, code, wparam, lparam);
        }
        if WIN_HELD.swap(false, Ordering::Relaxed) {
            let raw = WIN_HWND.load(Ordering::Relaxed);
            if raw != 0 {
                let _ = PostMessageW(Some(HWND(raw as *mut c_void)), WM_WIN_KEY, WPARAM(0), LPARAM(0));
            }
        }
        return LRESULT(1);
    }
    if WIN_HELD.load(Ordering::Relaxed) && !WIN_SENT.load(Ordering::Relaxed) && (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) {
        // Another key was pressed while Windows was held: let Windows see the
        // Windows key down too, so Win+D and the like keep working.
        WIN_SENT.store(true, Ordering::Relaxed);
        win_key_input(VIRTUAL_KEY(WIN_KEY_DOWN.load(Ordering::Relaxed) as u16), false);
    }
    CallNextHookEx(None, code, wparam, lparam)
}

static WIN_KEY_DOWN: AtomicU32 = AtomicU32::new(0);

const COLOURS_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

/// Windows and its programs are dark.
pub fn is_dark() -> bool {
    let (mut light, mut size) = (1u32, 4u32);
    let to = Some((&mut light as *mut u32).cast());
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, COLOURS_KEY, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, to, Some(&mut size)) };
    found.is_ok() && light == 0
}

/// Make them dark or light, as the page with the colours in Windows does.
pub fn set_dark(dark: bool) {
    let light = !dark as u32;
    for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
        let _ = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, COLOURS_KEY, name, REG_DWORD.0, Some((&light as *const u32).cast()), 4) };
    }
    // Every window is told, and one that hangs may not stop the island.
    std::thread::spawn(|| unsafe {
        let what = LPARAM(w!("ImmersiveColorSet").0 as isize);
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), what, SMTO_ABORTIFHUNG, 200, None);
    });
}

/// While a game runs, the processor belongs to it: this program waits for its turn.
pub fn step_back(back: bool) {
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), if back { BELOW_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS }) };
}

/// Nothing lies on the desktop at this place.
pub fn is_wallpaper(place: windows::Win32::Foundation::POINT) -> bool {
    unsafe {
        let window = GetAncestor(WindowFromPoint(place), GA_ROOT);
        // The page of the island may come close too, and the clock may be pulled there.
        matches!(class_of(window).as_str(), "NimbusIslandNative" | "NimbusDeskClock" | "NimbusCards") || shows_desktop(window)
    }
}

unsafe fn class_of(window: HWND) -> String {
    let mut class = [0u16; 32];
    let long = GetClassNameW(window, &mut class).max(0) as usize;
    String::from_utf16_lossy(&class[..long])
}

unsafe fn shows_desktop(window: HWND) -> bool {
    matches!(class_of(window).as_str(), "Progman" | "WorkerW") || draws_desktop(window)
}

/// The window that shows the desktop on this screen. If there are several, the highest.
pub fn desktop_window(screen: (i32, i32)) -> Option<HWND> {
    unsafe {
        let mut next = GetTopWindow(None).ok();
        // The limit is only for windows that are closed while this looks.
        for _ in 0..4000 {
            let window = next?;
            let mut r = windows::Win32::Foundation::RECT::default();
            let mut fills = || GetWindowRect(window, &mut r).is_ok() && r.left <= 0 && r.top <= 0 && r.right >= screen.0 - 8 && r.bottom >= screen.1 - 8;
            if IsWindowVisible(window).as_bool() && fills() && shows_desktop(window) {
                return Some(window);
            }
            next = GetWindow(window, GW_HWNDNEXT).ok();
        }
        None
    }
}

/// Nothing that can be seen lies between the two, except what else the island has there.
pub fn is_just_above(ours: HWND, desktop: HWND) -> bool {
    let is_ours = |window: HWND| {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        pid == std::process::id()
    };
    unsafe {
        let mut next = GetWindow(ours, GW_HWNDNEXT).ok();
        for _ in 0..1000 {
            match next {
                Some(window) if window == desktop => return true,
                Some(window) if !IsWindowVisible(window).as_bool() || is_ours(window) => next = GetWindow(window, GW_HWNDNEXT).ok(),
                _ => return false,
            }
        }
        false
    }
}

/// Put our window right above the desktop, below all others that can be seen. Next to a
/// window of Windows itself or of an administrator no place is given, so each of the
/// hidden ones above the desktop is tried.
pub fn put_above(ours: HWND, desktop: HWND, x: i32, y: i32) -> bool {
    unsafe {
        let mut next = GetWindow(desktop, GW_HWNDPREV).ok();
        for _ in 0..1000 {
            let Some(above) = next else { return false };
            if above != ours {
                if SetWindowPos(ours, Some(above), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW).is_ok() {
                    return true;
                }
                if IsWindowVisible(above).as_bool() {
                    return false;
                }
            }
            next = GetWindow(above, GW_HWNDPREV).ok();
        }
        false
    }
}

/// The picture on the desktop. Empty if there is none.
pub fn wallpaper() -> PathBuf {
    let mut path = [0u16; 260];
    let to = Some(path.as_mut_ptr().cast());
    let _ = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, to, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    let long = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    String::from_utf16_lossy(&path[..long]).into()
}

/// Put another picture on the desktop. Every program hears about it, which takes a moment.
pub fn set_wallpaper(path: &Path) -> bool {
    let mut path: Vec<u16> = path.display().to_string().encode_utf16().chain([0]).collect();
    unsafe {
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(path.as_mut_ptr().cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE).is_ok()
    }
}

/// The colour of a desktop without a picture.
pub fn desktop_colour() -> u32 {
    let color = unsafe { GetSysColor(COLOR_DESKTOP) };
    crate::util::rgb(color as u8, (color >> 8) as u8, (color >> 16) as u8)
}

/// A replacement of Explorer draws the desktop on a window of its own: one without a
/// button on the taskbar, which is not above the others as a dock is.
unsafe fn draws_desktop(window: HWND) -> bool {
    let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
    if style & WS_EX_TOOLWINDOW.0 == 0 || style & WS_EX_TOPMOST.0 != 0 {
        return false;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(window, Some(&mut pid));
    pid != 0 && is_shell_program(pid, "")
}

/// The keys that open the search: of Windows, or of the program that is used instead of
/// Explorer. Those programs like Alt+Space, and otherwise their menu can search.
pub fn search_keys(hwnd: HWND) -> &'static [u16] {
    unsafe {
        if is_shell_program(0, "explorer") {
            return &[0x5B, b'S' as u16];
        }
        // Only a key that nobody has can be taken.
        let nobody = RegisterHotKey(Some(hwnd), SEARCH_ID, MOD_ALT | MOD_NOREPEAT, 0x20).is_ok();
        if nobody {
            let _ = UnregisterHotKey(Some(hwnd), SEARCH_ID);
            return &[0x5B];
        }
    }
    &[0x12, 0x20]
}

/// Wi-Fi and Bluetooth: on, off, or None if this computer has no such radio.
pub fn radios() -> (Option<bool>, Option<bool>) {
    let (mut wifi, mut bluetooth) = (None, None);
    let Ok(op) = Radio::GetRadiosAsync() else { return (wifi, bluetooth) };
    let Ok(list) = wait_op(op) else { return (wifi, bluetooth) };
    for radio in list {
        let (Ok(kind), Ok(state)) = (radio.Kind(), radio.State()) else { continue };
        let on = Some(state == RadioState::On);
        match kind {
            RadioKind::WiFi => wifi = on,
            RadioKind::Bluetooth => bluetooth = on,
            _ => {}
        }
    }
    (wifi, bluetooth)
}

/// Switch a radio on or off, and tell what the computer has now.
pub fn set_radio(wifi: bool, on: bool) -> (Option<bool>, Option<bool>) {
    let want = if wifi { RadioKind::WiFi } else { RadioKind::Bluetooth };
    if let Ok(op) = Radio::GetRadiosAsync() {
        if let Ok(list) = wait_op(op) {
            let state = if on { RadioState::On } else { RadioState::Off };
            for radio in list.into_iter().filter(|radio| radio.Kind().ok() == Some(want)) {
                if let Ok(op) = radio.SetStateAsync(state) {
                    let _ = wait_op(op);
                }
            }
        }
    }
    radios()
}

/// Open an address in the browser of the user, in the same way.
pub fn open_web_page(address: &str) -> bool {
    explore(address)
}

fn one_line(text: &str) -> String {
    crate::util::truncate_chars(&text.split_whitespace().collect::<Vec<_>>().join(" "), 160)
}

/// The Windows page where reading notifications is allowed.
pub fn open_notification_settings() {
    open_folder(Path::new("ms-settings:privacy-notifications"));
}

/// Nobody has touched the mouse or the keyboard for this long.
const AWAY: Duration = Duration::from_secs(180);

/// Nobody is at the computer, or it is locked.
pub fn is_away(front: Option<&Foreground>) -> bool {
    if front.is_none_or(|f| f.process_name.eq_ignore_ascii_case("lockapp")) {
        return true;
    }
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let known = unsafe { GetLastInputInfo(&mut last) }.as_bool();
    known && unsafe { GetTickCount() }.wrapping_sub(last.dwTime) >= AWAY.as_millis() as u32
}

/// How long ago this user has signed in, which is when the computer was switched on.
/// Windows itself often only sleeps in between, so its own time says nothing.
pub fn just_on() -> Option<Duration> {
    signed_in().filter(|long| *long < JUST_ON)
}

/// After that nobody has just switched it on.
const JUST_ON: Duration = Duration::from_secs(5 * 60);

pub fn signed_in() -> Option<Duration> {
    use windows::core::PWSTR;
    use windows::Win32::System::RemoteDesktop::{
        WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfo, WTSINFOW, WTS_CURRENT_SESSION,
    };
    let (mut data, mut size) = (PWSTR::null(), 0);
    unsafe {
        WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfo, &mut data, &mut size).ok()?;
        let info = (size as usize >= size_of::<WTSINFOW>()).then(|| data.0.cast::<WTSINFOW>().read_unaligned());
        WTSFreeMemory(data.0.cast());
        let info = info.filter(|i| i.LogonTime > 0)?;
        // In units of 100 nanoseconds.
        Some(Duration::from_micros(u64::try_from(info.CurrentTime - info.LogonTime).ok()? / 10))
    }
}

/// Windows shows the desktop, and not its welcome, the lock screen or a question for
/// the password. Those are on a desktop of their own.
pub fn desktop_is_shown() -> bool {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, UOI_NAME,
    };
    unsafe {
        let Ok(desktop) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) else { return false };
        let mut name = [0u16; 64];
        let known = GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size_of_val(&name) as u32, None);
        let _ = CloseDesktop(desktop);
        known.is_ok() && String::from_utf16_lossy(&name).trim_end_matches('\0').eq_ignore_ascii_case("default")
    }
}

/// Not for ever: an island that is there too early is better than none.
pub fn wait_for_desktop() {
    let end = Instant::now() + Duration::from_secs(30);
    while !desktop_is_shown() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
}

/// Is the program with this number still there?
pub fn is_running(pid: u32) -> bool {
    use windows::Win32::System::Threading::{WaitForSingleObject, PROCESS_SYNCHRONIZE};
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            // Some games do not even allow this question.
            return OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).is_ok_and(|p| CloseHandle(p).is_ok());
        };
        let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(process);
        running
    }
}

/// Someone is giving a presentation, so private messages must not pop up.
pub fn is_presenting() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_PRESENTATION_MODE)
}

// ---------------------------------------------------------------------------
// Master volume (Core Audio)
// ---------------------------------------------------------------------------

/// Windows calls this when anything changes the volume.
#[implement(IAudioEndpointVolumeCallback)]
struct VolumeWatch<F: Fn() + Send + Sync + 'static>(F);

impl<F: Fn() + Send + Sync + 'static> IAudioEndpointVolumeCallback_Impl for VolumeWatch_Impl<F> {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        (self.0)();
        Ok(())
    }
}

/// The device that plays, or the microphone. `changed` is called when its volume
/// changes.
pub struct AudioEndpoint {
    flow: EDataFlow,
    volume: IAudioEndpointVolume,
    watch: IAudioEndpointVolumeCallback,
    devices: IMMDeviceEnumerator,
    id: String,
}

impl Drop for AudioEndpoint {
    fn drop(&mut self) {
        unsafe {
            let _ = self.volume.UnregisterControlChangeNotify(&self.watch);
        }
    }
}

unsafe fn device_id(device: &IMMDevice) -> Option<String> {
    let name = device.GetId().ok()?;
    let id = name.to_string().ok();
    CoTaskMemFree(Some(name.0 as *const c_void));
    id
}

impl AudioEndpoint {
    pub fn open(flow: EDataFlow, changed: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None::<&windows::core::IUnknown>, CLSCTX_ALL)
                    .ok()?;
            let device = devices.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
            let volume = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()?;
            let watch: IAudioEndpointVolumeCallback = VolumeWatch(changed).into();
            // Without it the volume is still looked up once a second.
            let _ = volume.RegisterControlChangeNotify(&watch);
            Some(AudioEndpoint { flow, volume, watch, id: device_id(&device)?, devices })
        }
    }

    /// Is this still the device that Windows uses?
    pub fn is_current(&self) -> bool {
        unsafe {
            let device = self.devices.GetDefaultAudioEndpoint(self.flow, eConsole).ok();
            device.and_then(|d| device_id(&d)).is_some_and(|id| id == self.id)
        }
    }

    pub fn get(&self) -> Option<(f32, bool)> {
        unsafe {
            let vol = self.volume.GetMasterVolumeLevelScalar().ok()?;
            let muted = self.volume.GetMute().map(|b| b.as_bool()).unwrap_or(false);
            Some((vol.clamp(0.0, 1.0), muted))
        }
    }

    pub fn set_volume(&self, vol: f32) {
        unsafe {
            let vol = vol.clamp(0.0, 1.0);
            if self.volume.SetMasterVolumeLevelScalar(vol, std::ptr::null()).is_ok()
                && vol > 0.0
                && self.volume.GetMute().map(|b| b.as_bool()).unwrap_or(false)
            {
                let _ = self.volume.SetMute(false, std::ptr::null());
            }
        }
    }

    pub fn set_mute(&self, muted: bool) {
        unsafe {
            let _ = self.volume.SetMute(muted, std::ptr::null());
        }
    }
}

// ---------------------------------------------------------------------------
// Headphones and drives
// ---------------------------------------------------------------------------

/// What Windows tells about the devices for sound, and what it is asked for.
pub enum SoundNews {
    /// Another one is used from now on.
    Other(EDataFlow),
    /// This one was connected or removed.
    Connected(String, bool),
    /// The user wants this one.
    Use(String),
}

/// What a device for sound is, as far as it has a sign of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum SoundKind {
    Speakers,
    Headphones,
    Screen,
    Microphone,
}

/// A device that can be chosen now.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct SoundDevice {
    pub id: String,
    pub name: String,
    pub kind: SoundKind,
    /// Windows uses it.
    pub used: bool,
}

/// The settings of Windows choose the device with this. It has no documentation,
/// and has been the same since Windows 7.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn unused_1(&self) -> HRESULT;
    unsafe fn unused_2(&self) -> HRESULT;
    unsafe fn unused_3(&self) -> HRESULT;
    unsafe fn unused_4(&self) -> HRESULT;
    unsafe fn unused_5(&self) -> HRESULT;
    unsafe fn unused_6(&self) -> HRESULT;
    unsafe fn unused_7(&self) -> HRESULT;
    unsafe fn unused_8(&self) -> HRESULT;
    unsafe fn unused_9(&self) -> HRESULT;
    unsafe fn unused_10(&self) -> HRESULT;
    unsafe fn use_device(&self, id: PCWSTR, role: ERole) -> HRESULT;
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Let everything sound there from now on, calls too.
pub fn use_sound_device(id: &str) -> bool {
    let id = HSTRING::from(id);
    let choose = || -> windows::core::Result<()> {
        unsafe {
            let config: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None::<&IUnknown>, CLSCTX_ALL)?;
            for role in [eConsole, eMultimedia, eCommunications] {
                config.use_device(PCWSTR(id.as_ptr()), role).ok()?;
            }
            Ok(())
        }
    };
    choose().is_ok()
}

#[implement(IMMNotificationClient)]
struct SoundWatch<F: Fn(SoundNews) + Send + Sync + 'static>(F);

impl<F: Fn(SoundNews) + Send + Sync + 'static> IMMNotificationClient_Impl for SoundWatch_Impl<F> {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        if let Ok(id) = unsafe { id.to_string() } {
            (self.0)(SoundNews::Connected(id, state == DEVICE_STATE_ACTIVE));
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> windows::core::Result<()> {
        if role == eConsole {
            (self.0)(SoundNews::Other(flow));
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Tells about devices for sound as long as it lives.
pub struct SoundDevices {
    devices: IMMDeviceEnumerator,
    watch: IMMNotificationClient,
}

impl Drop for SoundDevices {
    fn drop(&mut self) {
        let _ = unsafe { self.devices.UnregisterEndpointNotificationCallback(&self.watch) };
    }
}

impl SoundDevices {
    pub fn watch(tell: impl Fn(SoundNews) + Send + Sync + 'static) -> Option<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None::<&windows::core::IUnknown>, CLSCTX_ALL).ok()?;
            let watch: IMMNotificationClient = SoundWatch(tell).into();
            devices.RegisterEndpointNotificationCallback(&watch).ok()?;
            Some(SoundDevices { devices, watch })
        }
    }

    /// What headphones or speakers are called. Nothing for a microphone and for
    /// a screen, whose sound comes and goes whenever it sleeps.
    pub fn name(&self, id: &str) -> Option<String> {
        unsafe {
            let device = self.devices.GetDevice(&HSTRING::from(id)).ok()?;
            if device.cast::<IMMEndpoint>().ok()?.GetDataFlow().ok()? != eRender {
                return None;
            }
            let (name, kind) = about_device(&device)?;
            (EARS.contains(&kind) || kind == SPEAKERS).then(|| device_name(&name))
        }
    }

    /// Everything that can be chosen now, in the order that Windows has.
    pub fn list(&self, flow: EDataFlow) -> Vec<SoundDevice> {
        let look = || -> windows::core::Result<Vec<SoundDevice>> {
            unsafe {
                let used = self.devices.GetDefaultAudioEndpoint(flow, eConsole).ok().and_then(|d| device_id(&d));
                let all = self.devices.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
                let one = |i: u32| {
                    let device = all.Item(i).ok()?;
                    let ((name, form), id) = (about_device(&device)?, device_id(&device)?);
                    let kind = match form {
                        _ if flow != eRender => SoundKind::Microphone,
                        SCREEN => SoundKind::Screen,
                        form if EARS.contains(&form) => SoundKind::Headphones,
                        _ => SoundKind::Speakers,
                    };
                    let used = used.as_ref() == Some(&id);
                    Some((name, SoundDevice { id, name: String::new(), kind, used }))
                };
                let mut all = (0..all.GetCount()?).filter_map(one).collect();
                behind_fxsound(&mut all, fxsound_plays_into());
                Ok(named(all))
            }
        };
        look().unwrap_or_default()
    }
}

/// How Windows counts what a device looks like.
const SPEAKERS: u32 = 1;
const EARS: [u32; 2] = [3, 5];
const SCREEN: u32 = 9;

/// The whole name of a device, and what it looks like.
unsafe fn about_device(device: &IMMDevice) -> Option<(String, u32)> {
    const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    let about = device.OpenPropertyStore(STGM_READ).ok()?;
    let form = u32::try_from(&about.GetValue(&PKEY_AudioEndpoint_FormFactor).ok()?).ok()?;
    let name = about.GetValue(&NAME).ok()?.to_string();
    (!name.trim().is_empty()).then_some((name, form))
}

/// FxSound makes the sound better on its way. Windows plays into it, and it plays
/// into a device that it notes here.
fn fxsound_plays_into() -> Option<String> {
    const NOTE: PCWSTR = w!("Software\\DFX\\13\\23\\devices\\most_recent_playback");
    let mut id = [0u16; 256];
    let mut size = size_of_val(&id) as u32;
    let to = Some(id.as_mut_ptr() as *mut c_void);
    let st = unsafe { RegGetValueW(HKEY_CURRENT_USER, NOTE, PCWSTR::null(), RRF_RT_REG_SZ, None, to, Some(&mut size)) };
    let id = String::from_utf16_lossy(id.split(|c| *c == 0).next()?);
    (st.0 == 0 && !id.is_empty()).then_some(id)
}

/// Show the device that is heard instead of FxSound. Whatever is chosen, FxSound
/// puts itself in front of it again, so the choice would seem to be lost.
fn behind_fxsound(all: &mut Vec<(String, SoundDevice)>, heard: Option<String>) {
    let Some(front) = all.iter().position(|(name, _)| name.contains("FxSound")) else { return };
    let Some(heard) = heard.and_then(|id| all.iter().position(|(_, d)| d.id == id)).filter(|i| *i != front) else { return };
    all[heard].1.used |= all[front].1.used;
    all.remove(front);
}

/// Give each device the short name, or the whole one if two would be called the
/// same.
fn named(all: Vec<(String, SoundDevice)>) -> Vec<SoundDevice> {
    let short: Vec<String> = all.iter().map(|(name, _)| device_name(name)).collect();
    let one = |(i, (whole, device)): (usize, (String, SoundDevice))| {
        let alone = short.iter().filter(|s| **s == short[i]).count() == 1;
        let name = if alone { short[i].clone() } else { crate::util::truncate_chars(whole.trim(), 60) };
        SoundDevice { name, ..device }
    };
    all.into_iter().enumerate().map(one).collect()
}

/// Windows writes "Headphones (Name of the maker)". The part that tells more.
fn device_name(name: &str) -> String {
    let inner = name.split_once(" (").and_then(|(_, rest)| rest.strip_suffix(')'));
    // The name of the chip on the board tells nothing.
    let chips = ["realtek", "high definition", "display audio", "conexant", "via "];
    let chip = |n: &str| chips.iter().any(|c| n.to_lowercase().contains(c));
    let name = match inner {
        Some(inner) if !chip(inner) => inner,
        Some(_) => name.split(" (").next().unwrap_or(name),
        None => name,
    };
    crate::util::truncate_chars(name.trim(), 40)
}

/// What a drive is called, or None if it cannot be read.
pub fn drive_name(letter: char) -> Option<String> {
    const FIXED: u32 = 3;
    const REMOVABLE: u32 = 2;
    let root = HSTRING::from(format!("{letter}:\\"));
    let mut name = [0u16; 64];
    unsafe {
        if ![FIXED, REMOVABLE].contains(&GetDriveTypeW(&root)) {
            return None;
        }
        GetVolumeInformationW(&root, Some(&mut name), None, None, None, None).ok()?;
    }
    let length = name.iter().position(|c| *c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&name[..length]))
}

/// How far the clock of this computer is ahead of UTC, in minutes.
pub fn utc_offset() -> i32 {
    use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    let (utc, here) = unsafe { (GetSystemTime(), GetLocalTime()) };
    let minutes = |t: &windows::Win32::Foundation::SYSTEMTIME| t.wHour as i32 * 60 + t.wMinute as i32;
    let day = |t: &windows::Win32::Foundation::SYSTEMTIME| (t.wYear, t.wMonth, t.wDay);
    let days = match day(&here).cmp(&day(&utc)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    };
    // All clocks differ by quarters of an hour. The minute may have changed between
    // the two looks.
    let ahead = days * 24 * 60 + minutes(&here) - minutes(&utc);
    (ahead as f32 / 15.0).round() as i32 * 15
}

// ---------------------------------------------------------------------------
// CPU / RAM / battery
// ---------------------------------------------------------------------------

fn filetime_u64(ft: &FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

pub struct StatsSampler {
    prev_idle: u64,
    prev_total: u64,
    has_prev: bool,
}

impl StatsSampler {
    pub fn new() -> Self {
        StatsSampler {
            prev_idle: 0,
            prev_total: 0,
            has_prev: false,
        }
    }

    pub fn sample_cpu(&mut self) -> f32 {
        unsafe {
            let mut idle = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_err() {
                return 0.0;
            }
            let idle_t = filetime_u64(&idle);
            let total_t = filetime_u64(&kernel) + filetime_u64(&user);
            let result = if self.has_prev && total_t > self.prev_total {
                let total_d = (total_t - self.prev_total) as f64;
                let idle_d = idle_t.saturating_sub(self.prev_idle) as f64;
                (100.0 * (1.0 - idle_d / total_d)).clamp(0.0, 100.0) as f32
            } else {
                0.0
            };
            self.prev_idle = idle_t;
            self.prev_total = total_t;
            self.has_prev = true;
            result
        }
    }
}

/// The memory in use and all that is built in, in bytes.
pub fn sample_ram() -> (f64, f64) {
    static BUILT_IN: OnceLock<u64> = OnceLock::new();
    let mut ms = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut ms) }.is_err() {
        return (0.0, 0.0);
    }
    // Windows keeps a little of it for the hardware, so it counts less than 16 GB.
    let all = BUILT_IN.get_or_init(|| {
        let mut kilobytes = 0;
        let told = unsafe { GetPhysicallyInstalledSystemMemory(&mut kilobytes) }.is_ok();
        if told { (kilobytes * 1024).max(ms.ullTotalPhys) } else { ms.ullTotalPhys }
    });
    (ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys) as f64, *all as f64)
}

/// Refresh rate of the primary screen in hertz.
pub fn screen_refresh_rate() -> i32 {
    unsafe {
        let dc = GetDC(None);
        let hz = GetDeviceCaps(Some(dc), VREFRESH);
        ReleaseDC(None, dc);
        // 0 and 1 mean "hardware default".
        if hz > 1 {
            hz
        } else {
            60
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BatteryInfo {
    pub percent: u32,
    pub charging: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BatteryNews {
    /// The charger was connected.
    Charging,
    Low,
}

/// What there is to tell after the battery was looked at again.
pub fn battery_news(before: Option<BatteryInfo>, now: Option<BatteryInfo>) -> Option<BatteryNews> {
    let (before, now) = (before?, now?);
    if now.charging {
        return (!before.charging).then_some(BatteryNews::Charging);
    }
    // Twice: the second time it is urgent.
    [20, 10].into_iter().any(|low| now.percent <= low && before.percent > low).then_some(BatteryNews::Low)
}

pub fn sample_battery() -> Option<BatteryInfo> {
    unsafe {
        let mut s = SYSTEM_POWER_STATUS::default();
        if GetSystemPowerStatus(&mut s).is_err() {
            return None;
        }
        if s.BatteryLifePercent == 255 {
            return None;
        }
        let percent = s.BatteryLifePercent as u32;
        let charging = (s.BatteryFlag & 8) != 0 || s.ACLineStatus == 1;
        Some(BatteryInfo { percent, charging })
    }
}

// ---------------------------------------------------------------------------
// Foreground window and game detection
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct Foreground {
    pub hwnd: isize,
    pub pid: u32,
    pub process_name: String,
    pub title: String,
    pub class_name: String,
    /// It covers its whole monitor.
    pub fullscreen: bool,
    /// It is on the monitor that shows the island.
    pub primary: bool,
    /// Its program draws the desktop or the taskbar: Explorer or a replacement.
    pub shell: bool,
    /// A helper window without a taskbar button. No game looks like that.
    pub tool: bool,
}

/// Does the window fill the monitor that it stands on?
fn covers_rect(hwnd: HWND) -> bool {
    let mut rect = windows::Win32::Foundation::RECT::default();
    if !unsafe { IsWindowVisible(hwnd).as_bool() } || unsafe { GetWindowRect(hwnd, &mut rect) }.is_err() {
        return false;
    }
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool() {
        return false;
    }
    let m = mi.rcMonitor;
    let tol = 2;
    m.right > m.left
        && m.bottom > m.top
        && rect.left <= m.left + tol
        && rect.top <= m.top + tol
        && rect.right >= m.right - tol
        && rect.bottom >= m.bottom - tol
}

unsafe fn covers_monitor(hwnd: HWND) -> bool {
    // An ordinary maximised window also covers a screen whose taskbar hides.
    let caption = WS_CAPTION.0;
    if IsZoomed(hwnd).as_bool() && GetWindowLongW(hwnd, GWL_STYLE) as u32 & caption == caption {
        return false;
    }
    covers_rect(hwnd)
}

/// The file that a process was started from, or an empty text.
pub fn process_path(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let read = QueryFullProcessImageNameW(handle, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut size);
        let _ = CloseHandle(handle);
        if read.is_ok() { String::from_utf16_lossy(&buf[..size as usize]) } else { String::new() }
    }
}

/// File name of a program without ".exe", or an empty text.
/// The name of the program that a window belongs to.
pub fn program_of(window: HWND) -> String {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    process_name(pid)
}

/// The thread of the window in front, and the language that its keys write.
pub fn typing_language() -> Option<(u32, u16)> {
    unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), None);
        let language = GetKeyboardLayout(thread).0 as usize as u16;
        (thread != 0 && language != 0).then_some((thread, language))
    }
}

/// What a language calls itself, such as "العربية".
pub fn language_name(language: u16) -> String {
    let (mut locale, mut name) = ([0u16; 85], [0u16; 85]);
    unsafe {
        if LCIDToLocaleName(language as u32, Some(&mut locale), 0) == 0 {
            return String::new();
        }
        let length = GetLocaleInfoEx(PCWSTR(locale.as_ptr()), LOCALE_SNATIVELANGUAGENAME, Some(&mut name));
        String::from_utf16_lossy(&name[..(length.max(1) - 1) as usize])
    }
}

fn process_name(pid: u32) -> String {
    Path::new(&process_path(pid)).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string()
}

/// Does this program own a desktop or a taskbar? That is Explorer, or whatever
/// is used instead of it. Several processes of one program count as one.
unsafe fn is_shell_program(pid: u32, name: &str) -> bool {
    for class in [w!("Progman"), w!("Shell_TrayWnd")] {
        let mut after = None;
        // The limit is only for windows that are closed while this looks.
        for _ in 0..16 {
            let Ok(hwnd) = FindWindowExW(None, after, class, None) else { break };
            let mut owner = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            if owner == pid || (!name.is_empty() && process_name(owner).eq_ignore_ascii_case(name)) {
                return true;
            }
            after = Some(hwnd);
        }
    }
    false
}

/// The numbers of the keys in the messages of Windows.
pub const SHORTCUT_ID: i32 = 1;
pub const VOICE_ID: i32 = 2;
const LETTER_ID: i32 = 3;
pub const MIC_ID: i32 = 4;
pub const MIC_LAST: i32 = 7;
pub const ORDER_ID: i32 = 8;
pub const CENTER_ID: i32 = 9;
/// Copy the text in a part of the screen that the user marks.
pub const COPY_TEXT_ID: i32 = 11;
/// Only to see whether someone has a key.
const SEARCH_ID: i32 = 10;

/// Let Windows report this shortcut to the window instead of the one before.
/// False if another program already has it.
pub fn listen_for(hwnd: HWND, shortcut: Shortcut) -> bool {
    let (modifier, key) = match shortcut {
        Shortcut::AltQ => (MOD_ALT, VK_Q),
        Shortcut::CtrlSpace => (MOD_CONTROL, VK_SPACE),
        Shortcut::Off => (MOD_ALT, VIRTUAL_KEY(0)),
    };
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), SHORTCUT_ID);
        key.0 == 0 || RegisterHotKey(Some(hwnd), SHORTCUT_ID, modifier | MOD_NOREPEAT, key.0 as u32).is_ok()
    }
}

/// Read the text in a picture of `w` by `h` pixels, in BGRA order, with the OCR of
/// Windows. It knows one language at a time, so each one that is there has a try. The
/// error says why it could not, in the words of Windows, or is empty without a language.
pub fn read_text(pixels: &[u8], w: i32, h: i32) -> Result<String, String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Security::Cryptography::CryptographicBuffer;
    let read = || -> windows::core::Result<String> {
        let buffer = CryptographicBuffer::CreateFromByteArray(pixels)?;
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h, BitmapAlphaMode::Ignore)?;
        let mut found: Vec<(String, String)> = Vec::new();
        for language in OcrEngine::AvailableRecognizerLanguages()? {
            let name = language.LanguageTag()?.to_string_lossy();
            let name = name.split('-').next().unwrap_or_default().to_string();
            if found.iter().any(|(known, _)| *known == name) {
                continue;
            }
            let result = wait_op(OcrEngine::TryCreateFromLanguage(&language)?.RecognizeAsync(&bitmap)?)?;
            let lines: Vec<String> = result.Lines()?.into_iter().filter_map(|line| line.Text().ok()).map(|line| in_order(&line.to_string_lossy())).collect();
            found.push((name, lines.join("\n")));
        }
        Ok(best_reading(found))
    };
    read().map_err(|error| error.message())
}

fn is_arabic(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

/// Which language was right? The one that found the most letters of its own, but a
/// reader of English makes a few Latin letters out of Arabic ones too.
fn best_reading(found: Vec<(String, String)>) -> String {
    let own = |(name, text): &(String, String)| {
        let arabic = text.chars().filter(|c| is_arabic(*c)).count();
        if name == "ar" { arabic * 2 } else { text.chars().filter(|c| c.is_alphanumeric()).count() - arabic }
    };
    found.into_iter().max_by_key(own).map(|(_, text)| text).unwrap_or_default()
}

/// Windows tells the words of a line from left to right. An Arabic line begins on the
/// right, and only the Latin words in it keep their order.
fn in_order(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let has = |word: &&str, of: fn(char) -> bool| word.chars().any(of);
    let arabic = words.iter().filter(|word| has(word, is_arabic)).count();
    // A few foreign words do not turn a line round.
    if arabic * 3 < words.len() || arabic == 0 {
        return line.to_string();
    }
    let mut ordered: Vec<&str> = Vec::with_capacity(words.len());
    for run in words.chunk_by(|a, b| !has(a, is_arabic) && !has(b, is_arabic)).rev() {
        ordered.extend(run);
    }
    ordered.join(" ")
}

/// The same for the keys that write by voice, that give commands and that copy text.
pub fn listen_for_voice(hwnd: HWND, id: i32, key: Key) -> bool {
    // Windows counts the held keys in the same way.
    let held = HOT_KEY_MODIFIERS(key.held as u32) | MOD_NOREPEAT;
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id);
        key.is_none() || RegisterHotKey(Some(hwnd), id, held, key.key as u32).is_ok()
    }
}

/// Ask Windows for the key of the microphone. Returns whether it is free. In a
/// game it also works while Ctrl or Shift is held to run or to crouch.
pub fn listen_for_mic(hwnd: HWND, key: Key, game: bool) -> bool {
    let ask = |id: i32, held: u8| {
        let held = HOT_KEY_MODIFIERS(held as u32) | MOD_NOREPEAT;
        unsafe { RegisterHotKey(Some(hwnd), id, held, key.key as u32) }.is_ok()
    };
    for id in MIC_ID..=MIC_LAST {
        let _ = unsafe { UnregisterHotKey(Some(hwnd), id) };
    }
    if key.is_none() {
        return true;
    }
    if game && key.held == 0 {
        for (id, held) in (MIC_ID + 1..).zip([Key::CTRL, Key::SHIFT, Key::CTRL | Key::SHIFT]) {
            ask(id, held);
        }
    }
    ask(MIC_ID, key.held)
}

/// A short tone, high or low. It is heard where nothing can be shown.
pub fn beep(high: bool) {
    std::thread::spawn(move || {
        let _ = unsafe { Beep(if high { 880 } else { 440 }, 90) };
    });
}

/// Keep this letter from every program, or give it back. Returns whether it is kept.
pub fn keep_letter(hwnd: HWND, letter: u8, on: bool) -> bool {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), LETTER_ID);
        on && RegisterHotKey(Some(hwnd), LETTER_ID, MOD_NOREPEAT, letter as u32).is_ok()
    }
}

/// Bring our window to the front, so that Windows sends it the keys.
pub fn take_focus(hwnd: HWND) -> bool {
    unsafe {
        if GetForegroundWindow() == hwnd {
            return true;
        }
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() == hwnd {
            return true;
        }
        // Windows lets a program in the background take the front only together
        // with the program that has it now.
        let front = GetForegroundWindow();
        let (ours, theirs) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
        if theirs != 0 && theirs != ours {
            let _ = AttachThreadInput(ours, theirs, true);
            let _ = SetForegroundWindow(hwnd);
            let _ = AttachThreadInput(ours, theirs, false);
        }
        GetForegroundWindow() == hwnd
    }
}

/// Bring the window from before back, unless another one is in front already.
pub fn give_focus(from: HWND, to: HWND) {
    unsafe {
        if GetForegroundWindow() == from {
            let _ = SetForegroundWindow(to);
        }
    }
}

/// The window in front. `known` is the result of the previous call: its process
/// details are reused while the same window stays in front.
pub fn foreground(known: Option<Foreground>) -> Option<Foreground> {
    window_details(unsafe { GetForegroundWindow() }, known)
}

fn window_details(hwnd: HWND, known: Option<Foreground>) -> Option<Foreground> {
    unsafe {
        if hwnd.0.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let fullscreen = covers_monitor(hwnd);
        let primary = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
            == MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        if let Some(mut k) = known {
            // A game often gets its real title when it goes fullscreen.
            if k.hwnd == hwnd.0 as isize && k.pid == pid && (k.fullscreen || !fullscreen) {
                k.fullscreen = fullscreen;
                k.primary = primary;
                return Some(k);
            }
        }
        let mut title_buf = [0u16; 512];
        let n = GetWindowTextW(hwnd, &mut title_buf).max(0) as usize;
        let title = String::from_utf16_lossy(&title_buf[..n]);
        let mut class_buf = [0u16; 256];
        let n = GetClassNameW(hwnd, &mut class_buf).max(0) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..n]);

        let process_name = process_name(pid);
        let shell = is_shell_program(pid, &process_name);
        let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        Some(Foreground {
            hwnd: hwnd.0 as isize,
            pid,
            process_name,
            title,
            class_name,
            fullscreen,
            primary,
            shell,
            tool,
        })
    }
}

/// The desktop also covers a monitor, but it is not an app. A replacement for
/// Explorer can draw it in a window of its own kind.
pub fn is_desktop(fg: &Foreground) -> bool {
    (fg.shell && fg.tool) || DESKTOP_CLASSES.contains(&fg.class_name.to_ascii_lowercase().as_str())
}

const BROWSERS: &[&str] = &[
    "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "iexplore", "arc", "zen",
    "librewolf", "waterfox", "floorp", "thorium", "chromium", "browser", "whale", "comet",
    "duckduckgo", "maxthon", "palemoon", "seamonkey",
];

/// They fill the screen with films, not with games.
const PLAYERS: &[&str] = &[
    "vlc", "mpv", "mpvnet", "wmplayer", "mediaplayer", "microsoft.media.player", "video.ui", "potplayer", "potplayer64",
    "potplayermini", "potplayermini64", "mpc-hc", "mpc-hc64", "mpc-be", "mpc-be64", "kmplayer", "kmplayer64", "smplayer",
    "gom", "gom64", "kodi", "stremio", "stremio-shell-ng", "plex", "plexhtpc", "jellyfinmediaplayer", "netflix", "disneyplus", "primevideo",
];

/// The start menu, the search, the lock screen and the like. They lie over a
/// program for a moment and are not programs themselves.
const PASSING: &[&str] = &[
    "shellexperiencehost", "startmenuexperiencehost", "searchhost", "searchapp", "searchui", "shellhost", "lockapp",
    "textinputhost", "logonui", "consent", "screenclippinghost",
];

pub fn is_passing(fg: &Foreground) -> bool {
    fg.tool || fg.process_name.is_empty() || PASSING.contains(&fg.process_name.to_ascii_lowercase().as_str())
}

/// The settings do not offer these as the last app: a name in that place was taken
/// for the one of who made the island.
const UNNAMED: &[&str] = &["claude"];

pub fn is_unnamed(fg: &Foreground) -> bool {
    UNNAMED.contains(&fg.process_name.to_ascii_lowercase().trim_end_matches(".exe"))
}

pub fn is_browser(fg: &Foreground) -> bool {
    BROWSERS.contains(&fg.process_name.to_ascii_lowercase().as_str())
}

const EXCLUDED_PROCESSES: &[&str] = &[
    "explorer", "dwm", "shellexperiencehost", "startmenuexperiencehost", "searchhost",
    "searchapp", "searchui", "shellhost", "lockapp", "applicationframehost", "systemsettings",
    "textinputhost", "ctfmon", "taskmgr", "electron", "freebuff", "brave", "chrome", "msedge",
    "firefox", "opera", "vivaldi", "iexplore", "powershell", "pwsh", "cmd", "conhost",
    "windowsterminal", "openconsole", "wt", "bash", "sh", "wsl", "mintty", "code",
    "code-insiders", "cursor", "devenv", "notepad", "notepad++", "wordpad", "winword", "excel",
    "powerpnt", "outlook", "olk", "onenote", "mspaint", "photos", "microsoft.photos",
    "mediaplayer", "wmplayer", "vlc", "mpv", "spotify", "musicbee", "itunes", "discord", "slack",
    "teams", "ms-teams", "zoom", "skype", "telegram", "whatsapp", "signal", "obs64", "obs32",
    "obs", "streamlabs", "nvidia share", "nvidia overlay", "radeonsoftware", "armourycrate",
    "msiafterburner", "rtss", "hwinfo64", "hwinfo32", "procexp", "procexp64", "snippingtool",
    "screensketch", "screenclippinghost", "gamebar", "gamebarftserver", "xboxgamebar",
    "xboxgamebarwidgets", "gamebarpresencewriter", "widgets", "msedgewebview2", "webviewhost",
    "registry", "mmc", "control", "taskhostw", "dllhost", "rundll32", "openwith", "consent",
    "credentialuibroker", "logonui", "winlogon", "claude",
    // File managers and replacements for Explorer.
    "rustyfiles", "rustyfiles-shellguard", "hypertask", "files", "filepilot", "totalcmd",
    "totalcmd64", "doublecmd", "xyplorer", "onecommander", "dopus", "freecommander", "q-dir",
    "q-dir_x64", "explorer++", "sigmafilemanager", "spacedrive", "7zfm", "winrar",
];

const DESKTOP_CLASSES: &[&str] = &["progman", "workerw", "shell_traywnd"];
/// Windows of ordinary programs: store apps and the GPUI toolkit.
const APP_CLASSES: &[&str] = &["applicationframewindow", "gpui::window"];

// Frameless workspace windows can cover the full monitor while Explorer is
// yielding the work area to the Dock. Removing the Dock then keeps them fullscreen.
pub fn workspace_window(fg: &Foreground) -> bool {
    matches!(fg.process_name.to_ascii_lowercase().trim_end_matches(".exe"),
        "chatgpt" | "codex" | "claude" | "freebuff" | "antigravity" | "cursor" | "code" | "code-insiders")
}

pub fn is_excluded_foreground(fg: &Foreground) -> bool {
    if workspace_window(fg) { return true; }
    if fg.pid == 0 || fg.pid == std::process::id() || is_browser(fg) || fg.shell || fg.tool {
        return true;
    }
    let name = fg
        .process_name
        .to_ascii_lowercase()
        .trim_end_matches(".exe")
        .to_string();
    if EXCLUDED_PROCESSES.contains(&name.as_str()) || PLAYERS.contains(&name.as_str()) {
        return true;
    }
    let cls = fg.class_name.to_ascii_lowercase();
    DESKTOP_CLASSES.contains(&cls.as_str()) || APP_CLASSES.contains(&cls.as_str())
}

fn strip_name(value: &str) -> String {
    value
        .replace(['®', '™', '©'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

pub fn clean_game_name(fg: &Foreground) -> String {
    let generic = |s: &str| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "electron" | "application" | "app" | "game" | "program"
        )
    };
    let mut name = strip_name(&fg.title);
    if generic(&name) {
        name.clear();
    }
    if name.is_empty() {
        let pretty = strip_name(&fg.process_name.replace(['_', '-'], " "));
        name = pretty
            .split(' ')
            .map(|word| {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    if name.is_empty() {
        name = "Game".to_string();
    }
    if name.chars().count() > 70 {
        let cut: String = name.chars().take(68).collect();
        name = format!("{}…", cut.trim_end());
    }
    name
}

// ---------------------------------------------------------------------------
// GPU utilization (PDH)
// ---------------------------------------------------------------------------

pub struct GpuSampler {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    memory: PDH_HCOUNTER,
}

/// Load of the busiest part of the graphics card, the number Task Manager
/// shows. `items` holds the load of one program on one engine, named like
/// `pid_4_luid_0x0_0x1_phys_0_eng_0_engtype_3D`.
fn busiest_engine<'a>(items: impl Iterator<Item = (&'a [u16], f64)>) -> f64 {
    const LUID: [u16; 4] = [b'l' as u16, b'u' as u16, b'i' as u16, b'd' as u16];
    let mut engines: HashMap<&[u16], f64> = HashMap::new();
    for (name, load) in items {
        let start = name.windows(4).position(|w| w == LUID).unwrap_or(0);
        *engines.entry(&name[start..]).or_insert(0.0) += load;
    }
    engines.into_values().fold(0.0, f64::max)
}

#[repr(C)]
struct PdhItem {
    name: PCWSTR,
    cstatus: u32,
    _pad: u32,
    value: f64,
}

impl GpuSampler {
    pub fn open() -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            let null = PCWSTR(std::ptr::null());
            if PdhOpenQueryW(null, 0, &mut query) != 0 {
                return None;
            }
            let mut counter = PDH_HCOUNTER::default();
            if PdhAddEnglishCounterW(query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut counter) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            // Without it only this one number is missing.
            let mut memory = PDH_HCOUNTER::default();
            PdhAddEnglishCounterW(query, w!("\\GPU Adapter Memory(*)\\Dedicated Usage"), 0, &mut memory);
            PdhCollectQueryData(query);
            Some(GpuSampler { query, counter, memory })
        }
    }

    /// Load of the graphics card, and the bytes in use in its own memory.
    pub fn sample(&self) -> (Option<f32>, Option<f64>) {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (None, None);
        }
        let load = self.read(self.counter, |items| busiest_engine(items).clamp(0.0, 100.0) as f32);
        // One entry for each card. The one that works has the most in use.
        (load, self.read(self.memory, |items| items.map(|(_, bytes)| bytes).fold(0.0, f64::max)).filter(|b| *b > 0.0))
    }

    fn read<T>(&self, counter: PDH_HCOUNTER, sum: impl FnOnce(&mut dyn Iterator<Item = (&[u16], f64)>) -> T) -> Option<T> {
        unsafe {
            let fmt = PDH_FMT(0x8200); // PDH_FMT_DOUBLE | PDH_FMT_NOCAP100
            let mut size: u32 = 0;
            let mut count: u32 = 0;
            let st = PdhGetFormattedCounterArrayW(counter, fmt, &mut size, &mut count, None);
            if st != 0 && st != 0x8000_07D2 {
                return None;
            }
            if size == 0 || count == 0 {
                return Some(sum(&mut std::iter::empty()));
            }
            let mut buf: Vec<u64> = vec![0u64; (size as usize).div_ceil(8)];
            let st = PdhGetFormattedCounterArrayW(
                counter,
                fmt,
                &mut size,
                &mut count,
                Some(buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W),
            );
            if st != 0 {
                return None;
            }
            let base = buf.as_ptr() as *const PdhItem;
            let mut items = (0..count as usize).filter_map(|i| {
                let item = &*base.add(i);
                let valid = item.cstatus <= 1 && item.value.is_finite() && item.value > 0.0;
                (valid && !item.name.is_null()).then(|| (item.name.as_wide(), item.value))
            });
            Some(sum(&mut items))
        }
    }
}

impl Drop for GpuSampler {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

// ---------------------------------------------------------------------------
// FPS capture (bundled PresentMon)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum FpsStatus {
    Idle,
    Starting,
    Live,
    Unavailable,
    NeedsAdmin,
}

struct FpsParser {
    between_col: Option<usize>,
    samples: VecDeque<(Instant, f64)>,
    frames: Frames,
}

/// How long the frames of a game take. A whole evening needs no more room than
/// a minute, because only their number is kept for every tenth of a millisecond.
struct Frames {
    counts: Vec<u32>,
    count: u64,
    time: f64,
    /// The last of them one by one.
    last: VecDeque<f32>,
}

impl Frames {
    /// Slower frames than this are loading and pauses.
    const SLOWEST: usize = 2000;
    const LAST: usize = 1500;

    fn new() -> Frames {
        Frames { counts: vec![0; Frames::SLOWEST], count: 0, time: 0.0, last: VecDeque::new() }
    }

    fn add(&mut self, ms: f64) {
        if let Some(count) = self.counts.get_mut((ms * 10.0) as usize) {
            *count += 1;
            self.count += 1;
            self.time += ms;
        }
        self.last.push_back(ms as f32);
        if self.last.len() > Frames::LAST {
            self.last.pop_front();
        }
    }

    /// The speed that 99 of 100 of the last frames reach.
    fn low(&self) -> Option<u32> {
        let slow = self.last.len() / 100;
        if slow == 0 {
            return None;
        }
        let mut all: Vec<f32> = self.last.iter().copied().collect();
        let (_, limit, _) = all.select_nth_unstable_by(slow, |a, b| b.total_cmp(a));
        Some((1000.0 / *limit).round() as u32)
    }

    /// Average speed of all frames, and the speed that 99 of 100 reach. Less than
    /// some seconds say nothing about a game.
    fn whole(&self) -> Option<(u32, u32)> {
        if self.time < 10_000.0 {
            return None;
        }
        let mut slower = self.count / 100;
        let limit = self.counts.iter().enumerate().rev().find_map(|(i, n)| {
            let here = *n as u64 > slower;
            slower = slower.saturating_sub(*n as u64);
            here.then_some((i as f64 + 0.5) / 10.0)
        })?;
        Some(((self.count as f64 * 1000.0 / self.time).round() as u32, (1000.0 / limit).round() as u32))
    }
}

struct FpsShared {
    parser: Mutex<FpsParser>,
    exited: AtomicBool,
    stderr: Mutex<String>,
}

pub struct FpsCapture {
    child: Option<Child>,
    shared: Option<Arc<FpsShared>>,
    pub status: FpsStatus,
    pub fps: Option<u32>,
    pub low: Option<u32>,
    last_fps_at: Option<Instant>,
    started_at: Option<Instant>,
    session_started: bool,
    /// The game so far, while another window is in front of it.
    frames: Option<Frames>,
}

impl FpsCapture {
    pub fn new() -> Self {
        FpsCapture {
            child: None,
            shared: None,
            status: FpsStatus::Idle,
            fps: None,
            low: None,
            last_fps_at: None,
            started_at: None,
            session_started: false,
            frames: None,
        }
    }

    /// Another game begins.
    pub fn forget(&mut self) {
        self.frames = None;
    }

    /// Average and slowest frames of the whole game.
    pub fn whole(&self) -> Option<(u32, u32)> {
        self.shared.as_ref()?.parser.lock().ok()?.frames.whole()
    }

    pub fn start(&mut self, process_name: &str, elevated: bool, pm_path: Option<&Path>) {
        self.stop(false);
        self.fps = None;
        self.last_fps_at = None;
        self.started_at = Some(Instant::now());
        self.status = FpsStatus::Starting;

        let Some(pm_path) = pm_path else {
            self.status = FpsStatus::Unavailable;
            return;
        };
        if !elevated {
            self.status = FpsStatus::NeedsAdmin;
            return;
        }
        let clean = process_name.trim();
        if clean.is_empty() {
            self.status = FpsStatus::Unavailable;
            return;
        }
        let exe_name = if clean.to_ascii_lowercase().ends_with(".exe") {
            clean.to_string()
        } else {
            format!("{}.exe", clean)
        };

        let mut cmd = Command::new(crate::voice::together(&pm_path));
        cmd.args([
            "--process_name",
            &exe_name,
            "--output_stdout",
            "--no_console_stats",
            "--no_track_gpu",
            "--no_track_input",
            "--session_name",
            FPS_SESSION_NAME,
            "--stop_existing_session",
            "--terminate_on_proc_exit",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // The island has stepped back for the game, but no frame may be missed.
        .creation_flags(CREATE_NO_WINDOW | NORMAL_PRIORITY_CLASS.0);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                self.status = FpsStatus::Unavailable;
                return;
            }
        };
        self.session_started = true;
        let shared = Arc::new(FpsShared {
            parser: Mutex::new(FpsParser {
                between_col: None,
                samples: VecDeque::new(),
                frames: self.frames.take().unwrap_or_else(Frames::new),
            }),
            exited: AtomicBool::new(false),
            stderr: Mutex::new(String::new()),
        });
        if let Some(stdout) = child.stdout.take() {
            let shared2 = shared.clone();
            thread::spawn(move || fps_stdout_reader(stdout, shared2));
        }
        if let Some(stderr) = child.stderr.take() {
            let shared2 = shared.clone();
            thread::spawn(move || {
                let mut reader = std::io::BufReader::new(stderr);
                let mut buf = [0u8; 1024];
                while let Ok(n) = reader.read(&mut buf) {
                    if n == 0 {
                        break;
                    }
                    let text = String::from_utf8_lossy(&buf[..n]).to_string();
                    if let Ok(mut err) = shared2.stderr.lock() {
                        err.push_str(&text);
                        let len = err.len();
                        if len > 600 {
                            let cut = len - 600;
                            let mut boundary = cut;
                            while boundary < len && !err.is_char_boundary(boundary) {
                                boundary += 1;
                            }
                            *err = err[boundary..].to_string();
                        }
                    }
                }
            });
        }
        self.child = Some(child);
        self.shared = Some(shared);
    }

    pub fn stop(&mut self, terminate_session: bool) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(mut parser) = self.shared.take().as_ref().and_then(|s| s.parser.lock().ok()) {
            self.frames = Some(std::mem::replace(&mut parser.frames, Frames::new()));
        }
        (self.fps, self.low) = (None, None);
        self.last_fps_at = None;
        self.started_at = None;
        self.status = FpsStatus::Idle;
        if terminate_session && self.session_started {
            self.session_started = false;
            self.end_session();
        }
    }

    /// Close the ETW session. Waiting for it (with a limit) keeps a late
    /// cleanup from stopping the next game's capture.
    fn end_session(&self) {
        let Some(pm) = find_asset("bin/PresentMon.exe") else {
            return;
        };
        let child = Command::new(crate::voice::together(&pm))
            .args([
                "--session_name",
                FPS_SESSION_NAME,
                "--terminate_existing_session",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        let Ok(mut child) = child else {
            return;
        };
        let deadline = Instant::now() + Duration::from_millis(1500);
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(15));
        }
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        if let Some(shared) = &self.shared {
            if let Ok(mut p) = shared.parser.lock() {
                while let Some(&(at, _)) = p.samples.front() {
                    if now.duration_since(at) > Duration::from_millis(2500) {
                        p.samples.pop_front();
                    } else {
                        break;
                    }
                }
                let mut count = 0usize;
                let mut sum = 0.0f64;
                for &(at, between) in p.samples.iter().rev() {
                    if now.duration_since(at) > Duration::from_millis(1400) {
                        break;
                    }
                    count += 1;
                    sum += between;
                }
                if count >= 3 {
                    let mean = sum / count as f64;
                    if mean > 0.0 {
                        let value = (1000.0 / mean).round().clamp(1.0, 999.0) as u32;
                        self.fps = Some(value);
                        self.low = p.frames.low();
                        self.status = FpsStatus::Live;
                        self.last_fps_at = Some(now);
                    }
                }
            }
            if self.status == FpsStatus::Starting && shared.exited.load(Ordering::Relaxed) {
                if let Some(started) = self.started_at {
                    if now.duration_since(started) > Duration::from_millis(1200) {
                        self.status = FpsStatus::Unavailable;
                    }
                }
            }
        }
        if let Some(last) = self.last_fps_at {
            if now.duration_since(last) > Duration::from_millis(3000) {
                (self.fps, self.low) = (None, None);
                self.last_fps_at = None;
                if self.status == FpsStatus::Live {
                    self.status = FpsStatus::Starting;
                }
            }
        }
    }
}

fn parse_presentmon_line(line: &str, parser: &mut FpsParser, now: Instant) {
    let line = line.trim().trim_start_matches('\u{feff}');
    if line.is_empty() {
        return;
    }
    if parser.between_col.is_none() {
        if line.starts_with("Application,") {
            if let Some(idx) = line.split(',').position(|c| c == "MsBetweenPresents") {
                parser.between_col = Some(idx);
            }
        }
        return;
    }
    let col = parser.between_col.unwrap();
    let Some(field) = line.split(',').nth(col) else {
        return;
    };
    let between: f64 = match field.parse() {
        Ok(v) => v,
        Err(_) => return,
    };
    if !between.is_finite() || between <= 0.02 || between > 1000.0 {
        return;
    }
    parser.frames.add(between);
    parser.samples.push_back((now, between));
    while parser.samples.len() > 2000 {
        parser.samples.pop_front();
    }
}

fn fps_stdout_reader(mut stdout: std::process::ChildStdout, shared: Arc<FpsShared>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut encoding: u8 = 0; // 0 unknown, 1 utf8, 2 utf16le
    let mut text = String::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        pending.extend_from_slice(&buf[..n]);
        if encoding == 0 && pending.len() >= 2 {
            if pending[0] == 0xFF && pending[1] == 0xFE {
                encoding = 2;
                pending.drain(..2);
            } else {
                encoding = 1;
            }
        }
        if encoding == 1 {
            let end = match pending.iter().rposition(|&b| b == b'\n') {
                Some(i) => i + 1,
                None => continue,
            };
            let chunk: Vec<u8> = pending.drain(..end).collect();
            let decoded = String::from_utf8_lossy(&chunk);
            text.push_str(&decoded);
        } else if encoding == 2 {
            let end = match pending.iter().rposition(|&b| b == b'\n') {
                Some(i) => i + 1,
                None => continue,
            };
            let even_end = end - (end % 2);
            if even_end == 0 {
                continue;
            }
            let chunk: Vec<u8> = pending.drain(..even_end).collect();
            let units: Vec<u16> = chunk
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            text.push_str(&String::from_utf16_lossy(&units));
        } else {
            continue;
        }
        let now = Instant::now();
        if let Ok(mut parser) = shared.parser.lock() {
            while let Some(idx) = text.find('\n') {
                let line: String = text.drain(..=idx).collect();
                parse_presentmon_line(&line, &mut parser, now);
            }
        } else {
            text.clear();
        }
    }
    // Flush whatever remains.
    if let Ok(mut parser) = shared.parser.lock() {
        let now = Instant::now();
        for line in text.split('\n') {
            parse_presentmon_line(line, &mut parser, now);
        }
    }
    shared.exited.store(true, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// Elevation, autostart, admin relaunch, folders
// ---------------------------------------------------------------------------

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("NimbusIsland");

fn run_value_exists(key: PCWSTR) -> bool {
    unsafe {
        let mut size: u32 = 0;
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        );
        st.0 == 0 && size > 0
    }
}

fn write_run_value(key: PCWSTR, command: Option<&str>) -> bool {
    unsafe {
        match command {
            Some(command) => {
                let wide = crate::util::wide(command);
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key,
                    RUN_VALUE,
                    REG_SZ.0,
                    Some(wide.as_ptr() as *const c_void),
                    (wide.len() * 2) as u32,
                )
                .0 == 0
            }
            None => {
                let st = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, RUN_VALUE);
                st.0 == 0 || st.0 == 2 // success or value not found
            }
        }
    }
}

pub fn auto_launch_enabled() -> bool {
    run_value_exists(RUN_KEY)
}

pub fn set_auto_launch(enable: bool) -> bool {
    if !enable {
        return write_run_value(RUN_KEY, None);
    }
    match std::env::current_exe() {
        Ok(exe) => write_run_value(RUN_KEY, Some(&format!("\"{}\"", exe.display()))),
        Err(_) => false,
    }
}

/// Does the startup list start this very file? Whoever has switched it off in the Task
/// Manager keeps the line, and Windows writes an odd number beside it.
pub fn is_in_startup_list() -> bool {
    use windows::Win32::System::Registry::RRF_RT_REG_BINARY;
    let approved = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
    let (mut text, mut mark) = ([0u16; 1024], [0u8; 64]);
    let (mut long, mut size) = (size_of_val(&text) as u32, size_of_val(&mark) as u32);
    unsafe {
        let found = RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut long));
        let marked = RegGetValueW(HKEY_CURRENT_USER, approved, RUN_VALUE, RRF_RT_REG_BINARY, None, Some(mark.as_mut_ptr().cast()), Some(&mut size));
        let line = String::from_utf16_lossy(&text);
        let ours = std::env::current_exe().is_ok_and(|exe| line.trim_end_matches('\0').trim_matches('"').eq_ignore_ascii_case(&exe.display().to_string()));
        found.is_ok() && ours && !(marked.is_ok() && mark[0] & 1 == 1)
    }
}

pub fn relaunch_as_admin() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe_w = crate::util::wide(&exe.display().to_string());
    unsafe {
        let result = ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_w.as_ptr()),
            w!("--from-elevation"),
            PCWSTR(std::ptr::null()),
            SW_SHOWNORMAL,
        );
        result.0 as isize > 32
    }
}

/// Let Explorer show this file or folder among the others.
pub fn show_in_folder(path: &Path) -> bool {
    let args = HSTRING::from(format!("/select,\"{}\"", path.display()));
    let result = unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), &args, PCWSTR::null(), SW_SHOWNORMAL) };
    result.0 as isize > 32
}

/// The folder in which browsers save.
pub fn downloads_folder() -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

/// The folder with the pictures of the user.
pub fn pictures_folder() -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from)
    }
}

pub fn open_folder(path: &Path) -> bool {
    let wide = crate::util::wide(&path.display().to_string());
    unsafe {
        let result = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR(std::ptr::null()),
            PCWSTR(std::ptr::null()),
            SW_SHOWNORMAL,
        );
        result.0 as isize > 32
    }
}

// ---------------------------------------------------------------------------
// Focus timer chime (generated WAV played from memory)
// ---------------------------------------------------------------------------

pub fn build_chime() -> Vec<u8> {
    let sr: u32 = 44_100;
    let total_secs = 1.65f32;
    let total_samples = (sr as f32 * total_secs) as usize;
    let notes = [523.25f32, 659.25, 783.99, 1046.5];
    let mut samples = vec![0f32; total_samples];
    for (index, freq) in notes.iter().enumerate() {
        let start = 0.03 + index as f32 * 0.15;
        let start_i = (start * sr as f32) as usize;
        let len = (1.0 * sr as f32) as usize;
        for i in 0..len {
            let t = i as f32 / sr as f32;
            if start_i + i >= total_samples {
                break;
            }
            let attack = (t / 0.025).min(1.0);
            let env = 0.16 * attack * (-t / 0.13).exp();
            let s = (2.0 * std::f32::consts::PI * freq * t).sin() * env;
            samples[start_i + i] += s;
        }
    }
    let data_size = (total_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_size as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_size).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sr.to_le_bytes());
    wav.extend_from_slice(&(sr * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        wav.extend_from_slice(&v.to_le_bytes());
    }
    wav
}

/// End the sound that `play_chime` has begun.
pub fn stop_sound() {
    let _ = unsafe { PlaySoundW(None, None, SND_NODEFAULT) };
}

pub fn play_chime(wav: &[u8]) {
    if wav.is_empty() {
        return;
    }
    unsafe {
        let _ = PlaySoundW(
            PCWSTR(wav.as_ptr() as *const u16),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arabic_line_begins_on_the_right() {
        assert_eq!(in_order("بالعربي مكتوب ده الكلام"), "الكلام ده مكتوب بالعربي");
        assert_eq!(in_order("Visual Studio Code برنامج افتح"), "افتح برنامج Visual Studio Code");
        assert_eq!(in_order("open the برنامج now please"), "open the برنامج now please");
        assert_eq!(in_order("over the lazy dog"), "over the lazy dog");
        let found = |ar: &str, en: &str| best_reading(vec![("ar".into(), ar.into()), ("en".into(), en.into())]);
        assert_eq!(found("افتح برنامج", "c_ul Spo 0.161"), "افتح برنامج");
        assert_eq!(found("open it", "open it."), "open it.");
        assert_eq!(best_reading(Vec::new()), "");
    }

    #[test]
    #[ignore = "takes a few keys from the other programs for a moment, and presses F24"]
    fn live_mic_key() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, PeekMessageW, HWND_MESSAGE, MSG, PM_REMOVE, WM_HOTKEY,
        };
        let press = |key: u8, flags: KEYBD_EVENT_FLAGS| {
            let ki = KEYBDINPUT { wVk: VIRTUAL_KEY(key as u16), dwFlags: flags, ..Default::default() };
            let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
            unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
        };
        let window = unsafe {
            CreateWindowExW(Default::default(), w!("STATIC"), None, Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
        }
        .unwrap();
        let key = |key| Key { held: 0, key };
        // Insert, Delete, Page Up, Page Down, Home, End, M, 5, Num 5, Space, Tab, Enter, Backspace.
        for code in [0x2D, 0x2E, 0x21, 0x22, 0x24, 0x23, b'M', b'5', 0x65, 0x20, 0x09, 0x0D, 0x08] {
            let free = listen_for_mic(window, key(code), false);
            assert!(listen_for_mic(window, Key::default(), false));
            assert!(free, "{}", key(code).name());
        }
        assert!(listen_for_mic(window, key(0x87), true));
        // Held for a while, it still counts once.
        for _ in 0..4 {
            press(0x87, Default::default());
            thread::sleep(Duration::from_millis(30));
        }
        press(0x87, KEYEVENTF_KEYUP);
        thread::sleep(Duration::from_millis(150));
        let mut told = Vec::new();
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_HOTKEY {
                told.push(msg.wParam.0 as i32);
            }
        }
        listen_for_mic(window, Key::default(), false);
        let _ = unsafe { DestroyWindow(window) };
        assert_eq!(told, [MIC_ID]);
    }

    #[test]
    fn a_media_call_that_never_answers_times_out() {
        let start = Instant::now();
        let result = block_on(std::future::pending::<()>(), Duration::from_millis(60));
        assert!(result.is_none());
        assert!(start.elapsed() < Duration::from_millis(1000));
    }

    /// Whoever can start this sees the desktop.
    #[test]
    #[ignore = "looks at the windows of this computer"]
    fn live_draws_desktop() {
        let mut found = Vec::new();
        let mut after = None;
        while let Ok(window) = unsafe { FindWindowExW(None, after, None, None) } {
            after = Some(window);
            let mut class = [0u16; 64];
            let long = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
            if unsafe { IsWindowVisible(window).as_bool() && draws_desktop(window) } {
                let mut rect = windows::Win32::Foundation::RECT::default();
                unsafe { GetWindowRect(window, &mut rect) }.unwrap();
                found.push((String::from_utf16_lossy(&class[..long]), rect.right - rect.left, rect.bottom - rect.top));
            }
        }
        println!("search {:x?}, desktops {found:?}", search_keys(HWND::default()));
        let since = Instant::now();
        let written = notices_written();
        println!("notices written {written:?}, looked in {:?}", since.elapsed());
        assert!(found.iter().any(|(_, w, h)| *w > 600 && *h > 400), "{found:?}");
    }

    #[test]
    #[ignore]
    fn live_desktop() {
        assert!(desktop_is_shown());
    }

    #[test]
    fn autostart_value_is_written_to_and_removed_from_its_key() {
        // A private key, so the real startup list is not touched.
        let key = w!("Software\\NimbusIslandSelfTest");
        assert!(write_run_value(key, Some("\"C:\\x y\\island.exe\"")));
        assert!(run_value_exists(key));
        assert!(write_run_value(key, None));
        assert!(!run_value_exists(key));
        assert!(write_run_value(key, None));
        unsafe {
            let _ = windows::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, key);
        }
    }

    /// Two tests open windows, and the windows of one change the other.
    static WINDOWS: Mutex<()> = Mutex::new(());

    #[test]
    fn only_windows_that_cover_the_monitor_count_as_fullscreen() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _alone = WINDOWS.lock();
        unsafe {
            let mut mi = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTONEAREST);
            assert!(GetMonitorInfoW(monitor, &mut mi).as_bool());
            let m = mi.rcMonitor;
            // A layered window without content is invisible and lets clicks through.
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("Static"),
                w!("Island test"),
                WS_POPUP,
                m.left,
                m.top,
                m.right - m.left,
                m.bottom - m.top,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            assert!(!window_details(hwnd, None).unwrap().fullscreen, "hidden window");
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let fg = window_details(hwnd, None).unwrap();
            assert!(fg.fullscreen && fg.primary, "covers the monitor");
            assert_eq!(fg.pid, std::process::id());
            assert!(!fg.process_name.is_empty() && fg.title == "Island test");
            assert!(!is_desktop(&fg) && is_excluded_foreground(&fg));
            assert!(fg.tool && !fg.shell);
            let mut fg = window_details(hwnd, Some(fg)).unwrap();
            let h = m.bottom - m.top - 48;
            let _ = SetWindowPos(hwnd, None, m.left, m.top, m.right - m.left, h, SWP_NOACTIVATE);
            fg.title = "kept".into();
            let fg = window_details(hwnd, Some(fg)).unwrap();
            assert!(!fg.fullscreen && fg.title == "kept", "taskbar visible, cached details");
            let _ = DestroyWindow(hwnd);

            // An ordinary window, maximised over a taskbar that hides itself.
            let style = WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZEBOX | WS_SYSMENU;
            let look = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
            let hwnd = CreateWindowExW(look, w!("Static"), None, style, m.left, m.top, 300, 200, None, None, None, None).unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWMAXIMIZED);
            let cover = SetWindowPos(hwnd, None, m.left - 8, m.top - 8, m.right - m.left + 16, m.bottom - m.top + 16, SWP_NOACTIVATE);
            assert!(cover.is_ok() && IsZoomed(hwnd).as_bool());
            assert!(!window_details(hwnd, None).unwrap().fullscreen, "maximised");
            let _ = DestroyWindow(hwnd);
        }
    }

    /// A window that covers the screen.
    fn covering(process: &str, class: &str) -> Foreground {
        Foreground {
            hwnd: 1,
            pid: 1,
            process_name: process.into(),
            title: String::new(),
            class_name: class.into(),
            fullscreen: true,
            primary: true,
            shell: false,
            tool: false,
        }
    }

    #[test]
    fn frameless_workspaces_keep_the_dock_and_cursor() {
        for name in ["ChatGPT", "ChatGPT.exe", "Codex", "Freebuff", "Claude", "Antigravity"] {
            let window = covering(name,"Chrome_WidgetWin_1");
            assert!(workspace_window(&window) && is_excluded_foreground(&window));
        }
        assert!(!workspace_window(&covering("cs2", "SDL_app")));
        assert!(!workspace_window(&covering("vlc", "Qt")));
    }

    #[test]
    fn a_replacement_for_explorer_is_not_a_game() {
        // The desktop of rustyfiles, as Windows describes it.
        let desktop = Foreground { shell: true, tool: true, ..covering("rustyfiles", "GPUI::Window") };
        assert!(is_desktop(&desktop) && is_excluded_foreground(&desktop));
        // Its file window in full screen is an app, but still not a game.
        let files = Foreground { tool: false, ..desktop.clone() };
        assert!(!is_desktop(&files) && is_excluded_foreground(&files));
        // A replacement nobody has heard of, known only by its desktop.
        let other = Foreground { shell: true, tool: true, ..covering("somethingnew", "NewShell") };
        assert!(is_desktop(&other) && is_excluded_foreground(&other));
        for name in ["rustyfiles", "RustyFiles", "hypertask", "explorer", "TOTALCMD64"] {
            assert!(is_excluded_foreground(&covering(name, "Any")), "{name}");
        }
        for (name, class) in [("cs2", "SDL_app"), ("GTA5", "grcWindow"), ("Game", "UnityWndClass")] {
            let game = covering(name, class);
            assert!(!is_desktop(&game) && !is_excluded_foreground(&game), "{name}");
        }
    }

    #[test]
    fn the_program_that_draws_the_desktop_is_found() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _alone = WINDOWS.lock();
        unsafe {
            unsafe extern "system" fn proc(h: HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
                unsafe { DefWindowProcW(h, m, w, l) }
            }
            // A window of our own that is called like a desktop.
            let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap();
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: module.into(),
                lpszClassName: w!("Progman"),
                ..Default::default()
            };
            let me = std::process::id();
            let name = process_name(me);
            assert!(!name.is_empty() && !is_shell_program(me, &name));
            assert!(RegisterClassW(&class) != 0);
            let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, w!("Progman"), None, WS_POPUP, 0, 0, 1, 1, None, None, Some(module.into()), None).unwrap();
            assert!(is_shell_program(me, &name) && is_shell_program(0, &name), "by process and by name");
            assert!(!is_shell_program(0, "somethingelse") && !is_shell_program(0, ""));
            let _ = DestroyWindow(hwnd);
        }
    }

    #[test]
    fn browsers_are_recognised_and_are_never_games() {
        let mut fg = covering("", "Chrome_WidgetWin_1");
        for (name, browser) in [("chrome", true), ("Brave", true), ("MSEDGE", true), ("Code", false), ("msedgewebview2", false)] {
            fg.process_name = name.into();
            assert_eq!(is_browser(&fg), browser, "{name}");
            assert!(is_excluded_foreground(&fg), "{name}");
        }
    }

    #[test]
    fn graphics_load_is_the_busiest_engine() {
        let name = |pid: u32, engine: &str| -> Vec<u16> {
            format!("pid_{pid}_luid_0x0_0x1_phys_0_{engine}").encode_utf16().collect()
        };
        let items = [
            (name(1, "eng_0_engtype_3D"), 60.0),
            (name(2, "eng_0_engtype_3D"), 15.0),
            (name(1, "eng_5_engtype_VideoDecode"), 40.0),
        ];
        let load = busiest_engine(items.iter().map(|(n, v)| (n.as_slice(), *v)));
        assert_eq!(load, 75.0);
        assert_eq!(busiest_engine(std::iter::empty()), 0.0);
    }

    #[test]
    fn presentmon_lines_are_parsed() {
        let mut p = FpsParser {
            between_col: None,
            samples: VecDeque::new(),
            frames: Frames::new(),
        };
        let now = Instant::now();
        parse_presentmon_line("Application,ProcessID,MsBetweenPresents,X", &mut p, now);
        parse_presentmon_line("game.exe,12,8.33,1", &mut p, now);
        parse_presentmon_line("game.exe,12", &mut p, now);
        parse_presentmon_line("game.exe,12,NA,1", &mut p, now);
        assert_eq!(p.samples.len(), 1);
        assert_eq!(p.samples[0].1, 8.33);
    }

    #[test]
    fn the_slowest_frames_of_a_game_are_told() {
        let mut f = Frames::new();
        assert_eq!((f.low(), f.whole()), (None, None));
        // A game with 100 frames a second, and two of every hundred take 25 ms.
        for i in 0..3000 {
            f.add(if i % 50 == 0 { 25.0 } else { 10.0 });
        }
        assert_eq!(f.low(), Some(40));
        let (average, low) = f.whole().unwrap();
        assert!((96..=98).contains(&average) && (39..=40).contains(&low), "{average} {low}");
        // Loading is no frame, but a stutter in a thousand is not 1% either.
        f.add(900.0);
        assert_eq!(f.whole(), Some((average, low)));
        for _ in 0..3000 {
            f.add(5.0);
        }
        assert_eq!(f.low(), Some(200), "only the last seconds count");
    }

    #[test]
    fn devices_have_short_names() {
        let device = |whole: &str| {
            let device = SoundDevice { id: whole.into(), name: String::new(), kind: SoundKind::Speakers, used: false };
            (whole.to_string(), device)
        };
        let names = |all: &[&str]| named(all.iter().map(|n| device(n)).collect()).into_iter().map(|d| d.name).collect::<Vec<_>>();
        assert_eq!(names(&["Speakers (Realtek(R) Audio)", "VG27 (Intel(R) Display Audio)"]), ["Speakers", "VG27"]);
        let twins = names(&["Speakers (Realtek(R) Audio)", "Speakers (High Definition Audio Device)"]);
        assert_eq!(twins, ["Speakers (Realtek(R) Audio)", "Speakers (High Definition Audio Device)"], "told apart");
        assert!(names(&[]).is_empty());
    }

    #[test]
    fn the_device_behind_fxsound_is_shown() {
        let device = |id: &str, name: &str, used| {
            (name.to_string(), SoundDevice { id: id.into(), name: String::new(), kind: SoundKind::Speakers, used })
        };
        let list = |fx, sp| vec![device("fx", "FxSound Speakers (FxSound Audio Enhancer)", fx), device("sp", "Speakers", sp), device("mo", "VG27", false)];
        let shown = |mut all: Vec<(String, SoundDevice)>, heard: Option<&str>| {
            behind_fxsound(&mut all, heard.map(Into::into));
            all.into_iter().map(|(_, d)| (d.id, d.used)).collect::<Vec<_>>()
        };
        let is = |all: &[(&str, bool)]| all.iter().map(|d| (d.0.to_string(), d.1)).collect::<Vec<_>>();
        assert_eq!(shown(list(true, false), Some("mo")), is(&[("sp", false), ("mo", true)]));
        assert_eq!(shown(list(false, true), Some("mo")), is(&[("sp", true), ("mo", false)]), "FxSound is switched off");
        for unknown in [None, Some("gone"), Some("fx")] {
            assert_eq!(shown(list(true, false), unknown), is(&[("fx", true), ("sp", false), ("mo", false)]));
        }
        assert_eq!(shown(vec![device("sp", "Speakers", true)], Some("mo")), is(&[("sp", true)]), "without FxSound");
    }

    /// Chooses what is chosen already, so nobody hears a difference.
    #[test]
    #[ignore = "talks to the sound settings of this computer"]
    fn live_output() {
        use windows::Win32::Media::Audio::eCapture;
        com_init();
        let devices = SoundDevices::watch(|_| {}).unwrap();
        for flow in [eRender, eCapture] {
            let list = devices.list(flow);
            println!("{} devices: {:?}", list.len(), list.iter().map(|d| (&d.name, d.kind, d.used)).collect::<Vec<_>>());
            let Some(used) = list.iter().find(|d| d.used) else { continue };
            let roles = [eConsole, eMultimedia, eCommunications]
                .map(|role| unsafe { devices.devices.GetDefaultAudioEndpoint(flow, role) }.ok().and_then(|d| unsafe { device_id(&d) }));
            if roles.iter().any(|id| id.as_ref() != Some(&used.id)) {
                println!("calls sound somewhere else, so nothing is tried");
                continue;
            }
            assert!(use_sound_device(&used.id));
            assert_eq!(devices.list(flow), list);
        }
        assert!(!use_sound_device("nothing"));
        let windows = open_windows();
        println!("{} windows can be closed", windows.len());
        assert!(windows.iter().all(|w| !w.program.is_empty() && !w.title.is_empty()));
    }

    #[test]
    fn a_program_that_ended_is_gone() {
        assert!(is_running(std::process::id()));
        let mut child = Command::new("cmd.exe").args(["/c", "exit"]).creation_flags(CREATE_NO_WINDOW).spawn().unwrap();
        let _ = child.wait();
        assert!(!is_running(child.id()));
    }

    #[test]
    fn the_taskbar_goes_to_auto_hide_only_once() {
        assert_eq!(state_to_ask(2), Some(3), "always on top becomes auto-hide and on top");
        assert_eq!(state_to_ask(0), Some(1), "a plain taskbar becomes auto-hide");
        assert_eq!(state_to_ask(1), None, "one that already hides itself is left alone");
        assert_eq!(state_to_ask(3), None);
    }
}