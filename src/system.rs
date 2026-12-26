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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::core::{implement, w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Foundation::{IAsyncOperation, TypedEventHandler};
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
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, PROPERTYKEY};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eConsole, eRender, EDataFlow, ERole, PlaySoundW, IMMDevice, IMMDeviceEnumerator, IMMEndpoint, IMMNotificationClient,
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
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::SystemInformation::{GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetSystemTimes, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetLastInputInfo, RegisterHotKey, UnregisterHotKey, LASTINPUTINFO, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    VIRTUAL_KEY, VK_F9, VK_Q, VK_SPACE, VK_W,
};
use windows::Win32::UI::Shell::{
    IShellItem, SHCreateItemFromParsingName, SHQueryUserNotificationState, ShellExecuteW, QUNS_PRESENTATION_MODE,
};
use windows::Win32::Graphics::Gdi::{
    GetDC, GetDeviceCaps, GetMonitorInfoW, MonitorFromWindow, ReleaseDC, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, VREFRESH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, IsZoomed, SetForegroundWindow, GWL_EXSTYLE, GWL_STYLE,
    SW_SHOWNORMAL, WS_CAPTION, WS_EX_TOOLWINDOW,
};

use crate::settings::{Shortcut, VoiceKey};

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
pub enum MediaAction {
    PlayPause,
    Next,
    Prev,
    /// Seconds from the start.
    Seek(f64),
}

type OnNews = Arc<dyn Fn(MediaNews) + Send + Sync>;

pub struct MediaSystem {
    manager: Option<SmtcManager>,
    /// Is called at once when an app tells something.
    on_news: OnNews,
    /// The app that is listened to, and whether Windows has chosen another since.
    heard: Option<(String, SmtcSession)>,
    other: Arc<AtomicBool>,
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

    /// Let this app tell about its music, so nobody has to ask again and again.
    fn listen_to(&mut self, session: &SmtcSession, app: &str) {
        let other = self.other.swap(false, Ordering::AcqRel);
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
                return MediaPoll {
                    info: MediaInfo::empty(),
                    cover: Some(Cover { key: String::new(), from: None }),
                };
            }
        };
        let source = hstr(session.SourceAppUserModelId());
        self.listen_to(&session, &source);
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
        if let Ok(info) = session.GetPlaybackInfo() {
            playing = info
                .PlaybackStatus()
                .map(|s| s == PlaybackStatus::Playing)
                .unwrap_or(false);
            if let Ok(controls) = info.Controls() {
                can_next = controls.IsNextEnabled().unwrap_or(true);
                can_prev = controls.IsPreviousEnabled().unwrap_or(true);
                can_seek = controls.IsPlaybackPositionEnabled().unwrap_or(false);
            }
        }

        let mut duration = 0.0f64;
        let mut position = 0.0f64;
        if let Ok(tl) = session.GetTimelineProperties() {
            let start = tl.StartTime().map(|t| t.duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.duration).unwrap_or(0);
            let pos = tl.Position().map(|t| t.duration).unwrap_or(0);
            duration = ((end - start) as f64 / 1e7).max(0.0);
            position = ((pos - start) as f64 / 1e7).max(0.0);
            if playing {
                if let Ok(updated) = tl.LastUpdatedTime() {
                    let now_ticks = unix_now_ticks_1601();
                    let since = (now_ticks - updated.universal_time) as f64 / 1e7;
                    if since > 0.0 && since < 3600.0 {
                        position += since;
                    }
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
            },
            cover,
        }
    }
    pub fn command(&mut self, action: MediaAction) -> bool {
        let Some(manager) = self.manager() else {
            return false;
        };
        let Ok(session) = manager.GetCurrentSession() else {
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
        };
        match result.map_err(|_| ()).and_then(|op| wait_op(op).map_err(|_| ())) {
            Ok(ok) => ok,
            Err(_) => false,
        }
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

pub struct NoticeFeed {
    /// Notifications that were already there at the last look.
    seen: Option<Vec<u32>>,
}

impl NoticeFeed {
    pub fn new() -> Self {
        NoticeFeed { seen: None }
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
        let Some(seen) = self.seen.replace(ids) else {
            return Ok(Vec::new()); // They came before the island was started.
        };
        let mut new: Vec<_> = all.iter().filter(|n| n.Id().is_ok_and(|id| !seen.contains(&id))).collect();
        new.sort_by_key(|n| n.CreationTime().map_or(0, |t| t.universal_time));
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

/// What Windows tells about the devices for sound.
pub enum SoundNews {
    /// Another one is used from now on.
    Other(EDataFlow),
    /// This one was connected or removed.
    Connected(String, bool),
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
        const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
        /// Speakers, headphones and headsets, as Windows counts them.
        const SHOWN: [u32; 3] = [1, 3, 5];
        unsafe {
            let device = self.devices.GetDevice(&HSTRING::from(id)).ok()?;
            if device.cast::<IMMEndpoint>().ok()?.GetDataFlow().ok()? != eRender {
                return None;
            }
            let about = device.OpenPropertyStore(STGM_READ).ok()?;
            let kind = u32::try_from(&about.GetValue(&PKEY_AudioEndpoint_FormFactor).ok()?).ok()?;
            let name = about.GetValue(&NAME).ok()?.to_string();
            (SHOWN.contains(&kind) && !name.trim().is_empty()).then(|| device_name(&name))
        }
    }
}

/// Windows writes "Headphones (Name of the maker)". The part that tells more.
fn device_name(name: &str) -> String {
    let inner = name.split_once(" (").and_then(|(_, rest)| rest.strip_suffix(')'));
    // The name of the chip on the board tells nothing.
    let chip = |n: &str| ["realtek", "high definition", "conexant", "via "].iter().any(|c| n.to_lowercase().contains(c));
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

/// Used memory in percent.
pub fn sample_ram() -> u32 {
    let mut ms = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    match unsafe { GlobalMemoryStatusEx(&mut ms) } {
        Ok(()) => ms.dwMemoryLoad.min(100),
        Err(_) => 0,
    }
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

unsafe fn covers_monitor(hwnd: HWND) -> bool {
    let mut rect = windows::Win32::Foundation::RECT::default();
    if !IsWindowVisible(hwnd).as_bool() || GetWindowRect(hwnd, &mut rect).is_err() {
        return false;
    }
    // An ordinary maximised window also covers a screen whose taskbar hides.
    let caption = WS_CAPTION.0;
    if IsZoomed(hwnd).as_bool() && GetWindowLongW(hwnd, GWL_STYLE) as u32 & caption == caption {
        return false;
    }
    let mut mi = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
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

/// The same for the key that writes by voice.
pub fn listen_for_voice(hwnd: HWND, key: VoiceKey) -> bool {
    let (modifier, key) = match key {
        VoiceKey::AltW => (MOD_ALT, VK_W),
        VoiceKey::F9 => (MOD_NOREPEAT, VK_F9),
        VoiceKey::Off => (MOD_ALT, VIRTUAL_KEY(0)),
    };
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), VOICE_ID);
        key.0 == 0 || RegisterHotKey(Some(hwnd), VOICE_ID, modifier | MOD_NOREPEAT, key.0 as u32).is_ok()
    }
}

/// Keep the letter W from every program, or give it back. Returns whether it is kept.
pub fn keep_letter(hwnd: HWND, on: bool) -> bool {
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), LETTER_ID);
        on && RegisterHotKey(Some(hwnd), LETTER_ID, MOD_NOREPEAT, VK_W.0 as u32).is_ok()
    }
}

/// Bring our window to the front, so that Windows sends it the keys.
pub fn take_focus(hwnd: HWND) -> bool {
    unsafe {
        let _ = SetForegroundWindow(hwnd);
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

/// The start menu, the search, the lock screen and the like. They lie over a
/// program for a moment and are not programs themselves.
const PASSING: &[&str] = &[
    "shellexperiencehost", "startmenuexperiencehost", "searchhost", "searchapp", "searchui", "shellhost", "lockapp",
    "textinputhost", "logonui", "consent", "screenclippinghost",
];

pub fn is_passing(fg: &Foreground) -> bool {
    fg.tool || fg.process_name.is_empty() || PASSING.contains(&fg.process_name.to_ascii_lowercase().as_str())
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

pub fn is_excluded_foreground(fg: &Foreground) -> bool {
    if fg.pid == 0 || fg.pid == std::process::id() || is_browser(fg) || fg.shell || fg.tool {
        return true;
    }
    let name = fg
        .process_name
        .to_ascii_lowercase()
        .trim_end_matches(".exe")
        .to_string();
    if EXCLUDED_PROCESSES.contains(&name.as_str()) {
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
            let path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            if PdhAddEnglishCounterW(query, PCWSTR(path.as_ptr()), 0, &mut counter) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            PdhCollectQueryData(query);
            Some(GpuSampler { query, counter })
        }
    }

    pub fn sample(&self) -> Option<f32> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            let fmt = PDH_FMT(0x8200); // PDH_FMT_DOUBLE | PDH_FMT_NOCAP100
            let mut size: u32 = 0;
            let mut count: u32 = 0;
            let st = PdhGetFormattedCounterArrayW(
                self.counter,
                fmt,
                &mut size,
                &mut count,
                None,
            );
            if st != 0 && st != 0x8000_07D2 {
                return None;
            }
            if size == 0 || count == 0 {
                return Some(0.0);
            }
            let mut buf: Vec<u64> = vec![0u64; (size as usize).div_ceil(8)];
            let st = PdhGetFormattedCounterArrayW(
                self.counter,
                fmt,
                &mut size,
                &mut count,
                Some(buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W),
            );
            if st != 0 {
                return None;
            }
            let base = buf.as_ptr() as *const PdhItem;
            let items = (0..count as usize).filter_map(|i| {
                let item = &*base.add(i);
                let valid = item.cstatus <= 1 && item.value.is_finite() && item.value > 0.0;
                (valid && !item.name.is_null()).then(|| (item.name.as_wide(), item.value))
            });
            Some(busiest_engine(items).clamp(0.0, 100.0) as f32)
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
    last_fps_at: Option<Instant>,
    started_at: Option<Instant>,
    session_started: bool,
}

impl FpsCapture {
    pub fn new() -> Self {
        FpsCapture {
            child: None,
            shared: None,
            status: FpsStatus::Idle,
            fps: None,
            last_fps_at: None,
            started_at: None,
            session_started: false,
        }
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

        let mut cmd = Command::new(pm_path);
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
        .creation_flags(CREATE_NO_WINDOW);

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
        self.shared = None;
        self.fps = None;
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
        let child = Command::new(pm)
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
                self.fps = None;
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
    fn a_media_call_that_never_answers_times_out() {
        let start = Instant::now();
        let result = block_on(std::future::pending::<()>(), Duration::from_millis(60));
        assert!(result.is_none());
        assert!(start.elapsed() < Duration::from_millis(1000));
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
        };
        let now = Instant::now();
        parse_presentmon_line("Application,ProcessID,MsBetweenPresents,X", &mut p, now);
        parse_presentmon_line("game.exe,12,8.33,1", &mut p, now);
        parse_presentmon_line("game.exe,12", &mut p, now);
        parse_presentmon_line("game.exe,12,NA,1", &mut p, now);
        assert_eq!(p.samples.len(), 1);
        assert_eq!(p.samples[0].1, 8.33);
    }
}