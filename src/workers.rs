// Background threads. Everything that can block (WinRT media calls, Core Audio,
// the internet, GPU counters, PresentMon) runs here, so a slow app or driver can never freeze
// the island. Results reach the UI thread through one channel.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{eCapture, eRender, EDataFlow};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::clips::{self, Clip, ClipInfo, ClipKind, ClipStore};
use crate::gfx::{self, ArtImages, Picture};
use crate::glass::{self, Backdrop, Want, Wish};
use crate::lyrics::{self, Lyrics, Song};
use crate::player::{self, Player};
use crate::programs::{self, Program};
use crate::screen::Screen;
use crate::settings::Language;
use crate::sound::{self, Recorder, Source, Waves};
use crate::spotify::{self, Account, Link, Trouble};
use crate::system::{
    self, ArtBytes, AudioEndpoint, FpsCapture, FpsStatus, GpuSampler, MediaAction, MediaInfo, MediaNews,
    MediaSystem, Notice, NoticeFeed, NoticePoll, SoundDevices, SoundNews, StatsSampler,
};
use crate::talk::{Files, Heard};
use crate::today::{self, Place, Weather};
use crate::updates::{self, Version};
use crate::voice::{self, Engine};
use crate::web::Offline;
use crate::WM_WORKER;

const POLL: Duration = Duration::from_millis(1000);
/// Used while a game is running, when neither media nor volume is visible.
const POLL_IN_GAME: Duration = Duration::from_millis(4000);
/// Windows tells only store apps about notifications, so they are looked up. This
/// often feels as if they came by themselves.
const POLL_NOTICES: Duration = Duration::from_millis(250);

pub enum ArtUpdate {
    Keep,
    Clear,
    Set(ArtImages),
}

pub struct GameStats {
    pub fps: Option<u32>,
    pub fps_status: FpsStatus,
    pub gpu: Option<f32>,
    pub cpu: f32,
    /// Percent.
    pub ram: u32,
}

pub enum Event {
    Media {
        info: MediaInfo,
        at: Instant,
        art: ArtUpdate,
    },
    Audio(Option<(f32, bool)>),
    /// The same for the microphone, None if there is none.
    Mic(Option<(f32, bool)>),
    /// Brightness of the screen, None if it cannot be changed.
    Screen(Option<f32>),
    /// Headphones or a drive with this name were connected or removed.
    Device { name: String, drive: Option<char>, here: bool },
    Weather(Place, Weather),
    /// The service did not answer.
    WeatherOffline,
    /// Cities to choose from, None if the service did not answer.
    Places(Option<Vec<Place>>),
    /// The volume of the app with this name, which plays the music.
    Music(String, Option<f32>),
    /// The account of Spotify, and what was kept of it when the island starts.
    Spotify(Link, Option<String>),
    /// Someone speaks, or the words were written.
    Voice(Heard),
    /// How far the download with this number is.
    VoiceFiles(u32, Files),
    Game(GameStats),
    Notice(Notice, Option<Picture>),
    /// Windows does or does not let programs read notifications.
    NoticesBlocked(bool),
    /// Everything that is kept: pinned entries, then the newest.
    Clips(Vec<ClipInfo>),
    ClipThumb(u64, Option<Picture>),
    /// None: the service does not have this song.
    Lyrics(Song, Option<Arc<Lyrics>>),
    /// The service did not answer. Another try follows.
    LyricsOffline(Song),
    /// The screen behind the island has changed.
    Glass(Backdrop),
    /// A version newer than this one can be downloaded.
    Update(Version),
    /// Everything that can be added to the apps.
    Installed(Vec<Program>),
    /// The icon of an app, and whether it is the large one.
    ProgramIcon(u64, bool, Option<Picture>),
    /// The user looked for these on the disk.
    Chosen(Vec<Program>),
    /// This was to be opened, but it is not there any more.
    ProgramGone(u64),
}

pub enum NoticeCmd {
    Enable(bool),
    InGame(bool),
    Rescale(f32),
}

pub enum ClipCmd {
    /// Something was copied.
    Changed,
    /// Put an entry back on the clipboard.
    Copy(u64),
    Delete(u64),
    Pin(u64, bool),
    /// Delete everything that is not pinned.
    Clear,
    /// Make the small picture of an entry.
    Thumb(u64),
    /// Put this text on the clipboard.
    Put(String),
    Rescale(f32),
}

pub enum VoiceCmd {
    /// Listen to the microphone until one of the others comes.
    Listen,
    /// Type what was said.
    Write,
    /// Forget it, and give the memory back.
    Rest,
}

pub enum ProgramCmd {
    /// Look up everything that is installed.
    List,
    /// Get the large or the small icon.
    Icon(Program, bool),
    Rescale(f32),
}

pub enum ScreenCmd {
    Set(f32),
    /// Tell its brightness.
    Look,
    /// Another screen may be there now.
    Changed,
}

pub enum TodayCmd {
    /// Tell the weather there from now on, or nothing.
    Place(Option<Place>),
    /// Look for cities with this name.
    Find(String, Language),
    /// Look for the city of the internet address.
    Here,
}

pub enum MediaCmd {
    Action(MediaAction),
    /// An app has told that something changed.
    News(MediaNews),
    /// The island opens, so what it shows must be up to date.
    Look,
    InGame(bool),
    Rescale(f32),
}

pub enum AudioCmd {
    Volume(f32),
    Mute(bool),
    /// Something else may have changed the volume.
    Look,
    /// Windows uses another device now.
    Other,
    InGame(bool),
}

pub enum PlayerCmd {
    Volume(Player, f32),
    /// Tell its volume.
    Look(Player),
    /// The user has connected an account, or does not want it any more.
    Account(Option<Account>),
}

pub enum GameCmd {
    Start {
        process: String,
        elevated: bool,
        presentmon: Option<PathBuf>,
    },
    Stop,
}

/// Sends an event and wakes the UI thread's message wait.
#[derive(Clone)]
struct Outbox {
    tx: Sender<Event>,
    hwnd: isize,
}

impl Outbox {
    fn send(&self, event: Event) {
        if self.tx.send(event).is_ok() {
            unsafe {
                let hwnd = HWND(self.hwnd as *mut c_void);
                let _ = PostMessageW(Some(hwnd), WM_WORKER, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub struct Workers {
    pub events: Receiver<Event>,
    media: Sender<MediaCmd>,
    audio: Sender<AudioCmd>,
    mic: Sender<AudioCmd>,
    screen: Sender<ScreenCmd>,
    today: Sender<TodayCmd>,
    pub waves: Waves,
    player: Sender<PlayerCmd>,
    notices: Sender<NoticeCmd>,
    clips: Sender<ClipCmd>,
    lyrics: Sender<Option<Song>>,
    updates: Sender<bool>,
    programs: Sender<ProgramCmd>,
    voice: Sender<VoiceCmd>,
    /// Counts the tries to connect an account. Only the last one is waited for.
    links: Arc<AtomicU32>,
    out: Outbox,
    glass: Wish,
    game: Option<Sender<GameCmd>>,
    game_thread: Option<JoinHandle<()>>,
}

impl Workers {
    pub fn start(hwnd: HWND, scale: f32, notices_on: bool, updates_on: bool, place: Option<Place>) -> Self {
        let (tx, events) = channel();
        let out = Outbox {
            tx,
            hwnd: hwnd.0 as isize,
        };
        let (media, media_rx) = channel();
        let (audio, audio_rx) = channel();
        let (mic, mic_rx) = channel();
        let (screen, screen_rx) = channel();
        let (today, today_rx) = channel();
        let (player, player_rx) = channel();
        let (notices, notices_rx) = channel();
        let (clips, clips_rx) = channel();
        let (lyrics, lyrics_rx) = channel();
        let (updates, updates_rx) = channel();
        let (programs, programs_rx) = channel();
        let (voice, voice_rx) = channel();
        let (game, game_rx) = channel();
        let media_out = out.clone();
        let audio_out = out.clone();
        let mic_out = out.clone();
        let screen_out = out.clone();
        let today_out = out.clone();
        let player_out = out.clone();
        let notices_out = out.clone();
        let clips_out = out.clone();
        let lyrics_out = out.clone();
        let updates_out = out.clone();
        let programs_out = out.clone();
        let voice_out = out.clone();
        let own_out = out.clone();
        let glass_out = out.clone();
        let glass = Wish::new();
        let wish = glass.clone();
        let news = media.clone();
        thread::spawn(move || media_loop(media_rx, news, media_out, scale));
        let volume_changed = audio.clone();
        thread::spawn(move || audio_loop(audio_rx, volume_changed, audio_out, eRender, Event::Audio));
        let mic_changed = mic.clone();
        thread::spawn(move || audio_loop(mic_rx, mic_changed, mic_out, eCapture, Event::Mic));
        let (audio_other, mic_other, device_out) = (audio.clone(), mic.clone(), out.clone());
        thread::spawn(move || device_loop(audio_other, mic_other, device_out));
        thread::spawn(move || screen_loop(screen_rx, screen_out));
        thread::spawn(move || today_loop(today_rx, today_out, place));
        let waves = Waves::new();
        let heard = waves.clone();
        thread::spawn(move || {
            prepare_thread();
            sound::listen(heard);
        });
        thread::spawn(move || player_loop(player_rx, player_out));
        thread::spawn(move || notice_loop(notices_rx, notices_out, scale, notices_on));
        thread::spawn(move || clip_loop(clips_rx, clips_out, scale));
        thread::spawn(move || lyrics_loop(lyrics_rx, lyrics_out));
        thread::spawn(move || program_loop(programs_rx, programs_out, scale));
        thread::spawn(move || voice_loop(voice_rx, voice_out));
        if updates::available() {
            thread::spawn(move || update_loop(updates_rx, updates_out, updates_on));
        }
        thread::spawn(move || {
            prepare_thread();
            glass::watch(wish, glass_out.hwnd, |picture| glass_out.send(Event::Glass(picture)));
        });
        let game_thread = thread::spawn(move || game_loop(game_rx, out));
        Workers {
            events,
            media,
            audio,
            mic,
            screen,
            today,
            waves,
            player,
            notices,
            clips,
            lyrics,
            updates,
            programs,
            voice,
            links: Arc::default(),
            out: own_out,
            glass,
            game: Some(game),
            game_thread: Some(game_thread),
        }
    }

    pub fn media(&self, cmd: MediaCmd) {
        let _ = self.media.send(cmd);
    }

    pub fn audio(&self, cmd: AudioCmd) {
        let _ = self.audio.send(cmd);
    }

    pub fn mic(&self, cmd: AudioCmd) {
        let _ = self.mic.send(cmd);
    }

    pub fn screen(&self, cmd: ScreenCmd) {
        let _ = self.screen.send(cmd);
    }

    pub fn today(&self, cmd: TodayCmd) {
        let _ = self.today.send(cmd);
    }

    pub fn player(&self, cmd: PlayerCmd) {
        let _ = self.player.send(cmd);
    }

    /// Let the user agree in the browser that the island uses the account.
    pub fn connect_spotify(&self, client: String) {
        let turn = self.links.fetch_add(1, Ordering::AcqRel) + 1;
        let (links, out, player) = (self.links.clone(), self.out.clone(), self.player.clone());
        thread::spawn(move || {
            system::shell_init();
            let wanted = || links.load(Ordering::Acquire) == turn;
            let link = match spotify::connect(&client, system::open_web_page, &wanted) {
                Ok(account) if !wanted() => return account.end(),
                Ok(account) => {
                    let _ = player.send(PlayerCmd::Account(Some(account)));
                    Link::On
                }
                Err(link) => link,
            };
            if wanted() {
                out.send(Event::Spotify(link, None));
            }
        });
    }

    pub fn stop_connecting(&self) {
        self.links.fetch_add(1, Ordering::AcqRel);
    }

    pub fn forget_spotify(&self) {
        self.stop_connecting();
        self.player(PlayerCmd::Account(None));
    }

    pub fn voice(&self, cmd: VoiceCmd) {
        let _ = self.voice.send(cmd);
    }

    /// Download what writing by voice needs, until `stop` is set.
    pub fn fetch_voice(&self, turn: u32, stop: Arc<AtomicBool>) {
        let out = self.out.clone();
        thread::spawn(move || {
            prepare_thread();
            let done = voice::install(&stop, |percent| out.send(Event::VoiceFiles(turn, Files::Fetching(percent))));
            out.send(Event::VoiceFiles(turn, done.map_or_else(Files::Failed, |_| Files::Ready)));
        });
    }

    /// Report the song and the volume at once instead of at the next look.
    pub fn look_now(&self) {
        self.media(MediaCmd::Look);
        self.audio(AudioCmd::Look);
        self.mic(AudioCmd::Look);
    }

    pub fn notices(&self, cmd: NoticeCmd) {
        let _ = self.notices.send(cmd);
    }

    pub fn clips(&self, cmd: ClipCmd) {
        let _ = self.clips.send(cmd);
    }

    /// Look up the lyrics of this song, or stop looking.
    pub fn lyrics(&self, song: Option<Song>) {
        let _ = self.lyrics.send(song);
    }

    /// Ask for new versions, or stop asking.
    pub fn updates(&self, on: bool) {
        let _ = self.updates.send(on);
    }

    pub fn programs(&self, cmd: ProgramCmd) {
        let _ = self.programs.send(cmd);
    }

    /// Open an app. It does not have to wait for the icons.
    pub fn open_program(&self, program: Program) {
        let out = self.out.clone();
        thread::spawn(move || {
            system::shell_init();
            if !program.open() {
                out.send(Event::ProgramGone(program.id));
            }
        });
    }

    /// Tell about a drive that was connected or removed. A slow one takes a while
    /// until it has a name.
    pub fn drive(&self, letter: char, here: bool) {
        let out = self.out.clone();
        thread::spawn(move || {
            let name = if here { system::drive_name(letter) } else { Some(String::new()) };
            if let Some(name) = name {
                out.send(Event::Device { name, drive: Some(letter), here });
            }
        });
    }

    /// Let the user look for apps on the disk. `words` are the title of the
    /// window and the names of the two kinds of files.
    pub fn choose_programs(&self, words: [&'static str; 3]) {
        static OPEN: AtomicBool = AtomicBool::new(false);
        if OPEN.swap(true, Ordering::AcqRel) {
            return; // The window is still there.
        }
        let out = self.out.clone();
        thread::spawn(move || {
            system::shell_init();
            let chosen = programs::choose(words);
            OPEN.store(false, Ordering::Release);
            out.send(Event::Chosen(chosen));
        });
    }

    /// The part of the screen that the glass needs, or nothing.
    pub fn glass(&self, want: Option<Want>) {
        self.glass.set(want);
    }

    pub fn game(&self, cmd: GameCmd) {
        if let Some(tx) = &self.game {
            let _ = tx.send(cmd);
        }
    }

    pub fn set_in_game(&self, in_game: bool) {
        self.media(MediaCmd::InGame(in_game));
        self.audio(AudioCmd::InGame(in_game));
        self.mic(AudioCmd::InGame(in_game));
        self.notices(NoticeCmd::InGame(in_game));
    }

    pub fn rescale(&self, scale: f32) {
        self.media(MediaCmd::Rescale(scale));
        self.notices(NoticeCmd::Rescale(scale));
        self.clips(ClipCmd::Rescale(scale));
        self.programs(ProgramCmd::Rescale(scale));
    }

    /// Let the game worker stop PresentMon before the process exits. The wait
    /// is bounded, so quitting never hangs.
    pub fn shutdown(&mut self) {
        self.game = None;
        let Some(handle) = self.game_thread.take() else {
            return;
        };
        let deadline = Instant::now() + Duration::from_millis(2500);
        while !handle.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn prepare_thread() {
    system::com_init();
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

fn interval(in_game: bool) -> Duration {
    if in_game {
        POLL_IN_GAME
    } else {
        POLL
    }
}

// ---------------------------------------------------------------------------
// Media
// ---------------------------------------------------------------------------

/// Players react at once or take their time. These are the moments after a
/// command at which the song is looked up, in milliseconds, and whether the
/// answer is reported even if it is the same as before. It must be in the end,
/// because the UI flips play and pause without waiting.
const AFTER_COMMAND: [(u64, bool); 4] = [(110, false), (280, false), (600, true), (1100, true)];

/// Apps tell about one change with several messages. The first one is answered at
/// once, the others together after this time.
const NEWS: Duration = Duration::from_millis(40);
/// Some tell the place in the song many times a second.
const PLACES: Duration = Duration::from_millis(400);

fn media_loop(rx: Receiver<MediaCmd>, news: Sender<MediaCmd>, out: Outbox, mut scale: f32) {
    prepare_thread();
    let mut media = MediaSystem::new(move |what| {
        let _ = news.send(MediaCmd::News(what));
    });
    let mut every = POLL;
    let mut next = Instant::now();
    let mut looked = next;
    let mut extra: Vec<(Instant, bool)> = Vec::new();
    let mut last: Option<(MediaInfo, Instant)> = None;
    loop {
        match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(MediaCmd::Action(action)) => {
                media.command(action);
                let now = Instant::now();
                extra = AFTER_COMMAND.map(|(ms, force)| (now + Duration::from_millis(ms), force)).into();
                next = extra[0].0;
                continue;
            }
            Ok(MediaCmd::InGame(in_game)) => {
                every = interval(in_game);
                next = Instant::now();
                continue;
            }
            Ok(MediaCmd::Look) => {
                next = Instant::now();
                continue;
            }
            Ok(MediaCmd::News(what)) => {
                // Nothing of it is visible during a game.
                if every == POLL {
                    let pause = if what == MediaNews::Song { NEWS } else { PLACES };
                    next = next.min(looked + pause);
                    if what == MediaNews::Song {
                        media.look_at_art();
                    }
                }
                continue;
            }
            Ok(MediaCmd::Rescale(new_scale)) => {
                scale = new_scale;
                media.forget_art();
                next = Instant::now();
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let poll = media.poll();
        let at = Instant::now();
        looked = at;
        let force = extra.iter().any(|(t, force)| *t <= at && *force);
        extra.retain(|(t, _)| *t > at);
        next = extra.first().map_or(at + every, |(t, _)| *t);
        let changed = match &last {
            Some((prev, prev_at)) => media_changed(prev, *prev_at, &poll.info, at),
            None => true,
        };
        // The song is shown at once. Its cover follows when it is here.
        if force || changed {
            last = Some((poll.info.clone(), at));
            out.send(Event::Media { info: poll.info.clone(), at, art: ArtUpdate::Keep });
        }
        let art = match poll.cover.map_or(ArtBytes::Same, |cover| media.art(cover)) {
            ArtBytes::Same => continue,
            ArtBytes::None => ArtUpdate::Clear,
            ArtBytes::New(bytes) => gfx::bake_art(&bytes, scale).map_or(ArtUpdate::Clear, ArtUpdate::Set),
        };
        last = Some((poll.info.clone(), at));
        out.send(Event::Media { info: poll.info, at, art });
    }
}

/// The UI advances the position by itself, so normal playback is not a change;
/// a seek or a different track is.
fn media_changed(prev: &MediaInfo, prev_at: Instant, cur: &MediaInfo, at: Instant) -> bool {
    if prev.ok != cur.ok
        || prev.has_session != cur.has_session
        || prev.playing != cur.playing
        || prev.can_next != cur.can_next
        || prev.can_prev != cur.can_prev
        || prev.title != cur.title
        || prev.artist != cur.artist
        || prev.album != cur.album
        || prev.source != cur.source
        || (prev.duration - cur.duration).abs() > 0.5
    {
        return true;
    }
    let mut expected = prev.position;
    if prev.playing {
        expected += at.duration_since(prev_at).as_secs_f64();
    }
    if prev.duration > 0.0 {
        expected = expected.min(prev.duration);
    }
    // Lyrics follow this position, so a pause of the sound must be noticed.
    (cur.position - expected).abs() > 0.5
}

// ---------------------------------------------------------------------------
// Volume of the music
// ---------------------------------------------------------------------------

/// Time after the last change until the volume is looked up again.
const SETTLED: Duration = Duration::from_millis(600);

/// Spotify itself is asked for its own volume when the user has connected it. None
/// if that is not possible, and then the volume mixer of Windows does it.
fn by_account<T>(
    account: &mut Option<Account>,
    player: &Player,
    out: &Outbox,
    ask: impl FnOnce(&mut Account) -> Result<T, Trouble>,
) -> Option<T> {
    match ask(account.as_mut().filter(|_| spotify::plays(player))?) {
        Ok(answer) => Some(answer),
        Err(Trouble::Refused) => {
            account.take()?.end();
            out.send(Event::Spotify(Link::Refused, None));
            None
        }
        Err(_) => None,
    }
}

/// Some players take a moment to answer, so this has a thread of its own.
fn player_loop(rx: Receiver<PlayerCmd>, out: Outbox) {
    prepare_thread();
    let (client, mut account) = spotify::load();
    out.send(Event::Spotify(if account.is_some() { Link::On } else { Link::Off }, Some(client)));
    let mut look: Option<(Instant, Player)> = None;
    loop {
        let wait = look.as_ref().map_or(Duration::from_secs(3600), |(at, _)| at.saturating_duration_since(Instant::now()));
        match rx.recv_timeout(wait) {
            Ok(first) => {
                // While the slider moves, only the newest value matters.
                let mut volume = None;
                for cmd in std::iter::once(first).chain(rx.try_iter()) {
                    match cmd {
                        PlayerCmd::Volume(player, to) => volume = Some((player, to)),
                        PlayerCmd::Look(player) => look = Some((Instant::now(), player)),
                        PlayerCmd::Account(new) => {
                            let before = std::mem::replace(&mut account, new);
                            if let Some(before) = before.filter(|_| account.is_none()) {
                                before.end();
                            }
                        }
                    }
                }
                if let Some((player, to)) = volume {
                    if by_account(&mut account, &player, &out, |a| a.set_volume(to)).is_none() {
                        player::set_volume(&player, to);
                    }
                    look = Some((Instant::now() + SETTLED, player));
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some((_, player)) = look.take() {
                    let volume = by_account(&mut account, &player, &out, Account::volume);
                    let volume = volume.or_else(|| player::volume(&player));
                    out.send(Event::Music(player.app, volume));
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------------------------------------------------------
// Writing by voice
// ---------------------------------------------------------------------------

/// The program that understands speech needs a lot of memory. After this time
/// without a word it is given back.
const VOICE_REST: Duration = Duration::from_secs(8 * 60);
/// How often the sound is taken from the microphone.
const VOICE_STEP: Duration = Duration::from_millis(33);

fn voice_loop(rx: Receiver<VoiceCmd>, out: Outbox) {
    prepare_thread();
    let mut engine: Option<Engine> = None;
    // Until the graphics card turns out not to work.
    let mut graphics = true;
    loop {
        let cmd = match engine {
            Some(_) => rx.recv_timeout(VOICE_REST),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match cmd {
            Ok(VoiceCmd::Listen) => {
                // It gets ready while someone speaks.
                if !engine.as_mut().is_some_and(Engine::is_running) {
                    engine = Engine::start(graphics);
                }
                let Some(sound) = listen_to_voice(&rx, &out) else {
                    engine = None;
                    continue;
                };
                let words = match sound.as_deref().map(voice::spoken) {
                    None => Err(Heard::NoMicrophone),
                    Some(None) => Err(Heard::Nothing),
                    Some(Some(part)) => {
                        let mut words = engine.as_mut().and_then(|e| e.words(part));
                        if words.is_none() && engine.as_ref().is_some_and(Engine::uses_graphics) {
                            graphics = false;
                            engine = Engine::start(false);
                            words = engine.as_mut().and_then(|e| e.words(part));
                        }
                        words.ok_or(Heard::Failed)
                    }
                };
                // A game may have started since, and it must not get any letters.
                if rx.try_iter().any(|cmd| matches!(cmd, VoiceCmd::Rest)) {
                    engine = None;
                    continue;
                }
                out.send(Event::Voice(match words {
                    Ok(words) if words.is_empty() => Heard::Nothing,
                    Ok(words) => {
                        // The next sentence does not stick to this one.
                        voice::write(&(words + " "));
                        Heard::Done
                    }
                    Err(trouble) => {
                        if trouble == Heard::Failed {
                            engine = None;
                        }
                        trouble
                    }
                }));
            }
            Ok(VoiceCmd::Rest) | Err(RecvTimeoutError::Timeout) => engine = None,
            Ok(VoiceCmd::Write) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Everything that is said until it is to be written. None if it is not wanted any
/// more, and nothing in it if there is no microphone.
fn listen_to_voice(rx: &Receiver<VoiceCmd>, out: &Outbox) -> Option<Option<Vec<f32>>> {
    let mut sound = Vec::new();
    let recorder = Recorder::open(Source::Microphone);
    let Ok(recorder) = recorder else { return Some(None) };
    loop {
        let cmd = rx.recv_timeout(VOICE_STEP);
        let before = sound.len();
        // What was said before the microphone was gone still counts.
        let lost = recorder.read(&mut sound).is_err();
        match cmd {
            Ok(VoiceCmd::Listen) | Err(RecvTimeoutError::Timeout) if !lost => {}
            Ok(VoiceCmd::Rest) | Err(RecvTimeoutError::Disconnected) => return None,
            _ => return Some(Some(sound)),
        }
        out.send(Event::Voice(Heard::Level(voice::loudness(&sound[before..]))));
    }
}

// ---------------------------------------------------------------------------
// Volume of the computer and of the microphone
// ---------------------------------------------------------------------------

type Told = fn(Option<(f32, bool)>) -> Event;

fn audio_loop(rx: Receiver<AudioCmd>, changed: Sender<AudioCmd>, out: Outbox, flow: EDataFlow, told: Told) {
    prepare_thread();
    let open = || {
        let changed = changed.clone();
        AudioEndpoint::open(flow, move || {
            let _ = changed.send(AudioCmd::Look);
        })
    };
    let mut endpoint = open();
    let mut every = POLL;
    let mut last = endpoint.as_ref().and_then(|e| e.get());
    out.send(told(last));
    loop {
        let (mut commanded, mut other) = (false, false);
        match rx.recv_timeout(every) {
            Ok(first) => {
                // While the slider moves, only the newest value matters.
                let (mut volume, mut mute) = (None, None);
                let mut cmd = Some(first);
                while let Some(c) = cmd {
                    match c {
                        AudioCmd::Volume(v) => volume = Some(v),
                        AudioCmd::Mute(m) => mute = Some(m),
                        AudioCmd::Look => {}
                        AudioCmd::Other => other = true,
                        AudioCmd::InGame(g) => every = interval(g),
                    }
                    cmd = rx.try_recv().ok();
                }
                if let Some(ep) = &endpoint {
                    if let Some(v) = volume {
                        ep.set_volume(v);
                        commanded = true;
                    }
                    if let Some(m) = mute {
                        ep.set_mute(m);
                        commanded = true;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => other = true,
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if other && !endpoint.as_ref().is_some_and(|e| e.is_current()) {
            endpoint = open();
        }
        let state = endpoint.as_ref().and_then(|e| e.get());
        let changed = match (&last, &state) {
            (Some(a), Some(b)) => (a.0 - b.0).abs() > 0.002 || a.1 != b.1,
            (None, None) => false,
            _ => true,
        };
        if changed || commanded {
            last = state;
            out.send(told(state));
        }
    }
}

/// Windows tells at once when headphones are connected.
fn device_loop(audio: Sender<AudioCmd>, mic: Sender<AudioCmd>, out: Outbox) {
    prepare_thread();
    let (news, rx) = channel();
    let Some(devices) = SoundDevices::watch(move |what| {
        let _ = news.send(what);
    }) else {
        return;
    };
    while let Ok(what) = rx.recv() {
        match what {
            SoundNews::Other(flow) => {
                let _ = if flow == eCapture { &mic } else { &audio }.send(AudioCmd::Other);
            }
            SoundNews::Connected(id, here) => {
                if let Some(name) = devices.name(&id) {
                    out.send(Event::Device { name, drive: None, here });
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Brightness of the screen
// ---------------------------------------------------------------------------

/// A screen that does not answer is asked this often, then never again.
const SCREEN_TRIES: u32 = 3;

fn screen_loop(rx: Receiver<ScreenCmd>, out: Outbox) {
    prepare_thread();
    let mut screen: Option<Screen> = None;
    let mut failed = 0;
    while let Ok(mut cmd) = rx.recv() {
        // While the slider moves, only the newest value matters.
        while let Ok(next) = rx.try_recv() {
            if !matches!((&cmd, &next), (ScreenCmd::Set(_), ScreenCmd::Look)) {
                cmd = next;
            }
        }
        if let ScreenCmd::Changed = cmd {
            (screen, failed) = (None, 0);
        }
        if screen.is_none() && failed < SCREEN_TRIES {
            screen = Screen::open();
            failed = if screen.is_some() { 0 } else { failed + 1 };
        }
        if let ScreenCmd::Set(value) = cmd {
            if screen.as_ref().is_some_and(|s| s.set(value)) {
                continue;
            }
        }
        let now = screen.as_ref().and_then(Screen::get);
        if now.is_none() {
            screen = None;
        }
        out.send(Event::Screen(now));
    }
}

// ---------------------------------------------------------------------------
// Weather
// ---------------------------------------------------------------------------

const WEATHER_EVERY: Duration = Duration::from_secs(30 * 60);
const WEATHER_RETRY: Duration = Duration::from_secs(60);
/// Windows may still be looking for the network when the island starts.
const WEATHER_FIRST: Duration = Duration::from_secs(2);

fn today_loop(rx: Receiver<TodayCmd>, out: Outbox, mut place: Option<Place>) {
    prepare_thread();
    let mut next = Instant::now() + WEATHER_FIRST;
    let mut tries = 0;
    loop {
        let cmd = match place {
            Some(_) => rx.recv_timeout(next.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match cmd {
            Ok(TodayCmd::Place(there)) => (place, next, tries) = (there, Instant::now(), 0),
            Ok(TodayCmd::Find(name, language)) => out.send(Event::Places(today::find_places(&name, language).ok())),
            Ok(TodayCmd::Here) => {
                let here = today::place_of_address().ok().map(|found| found.into_iter().collect());
                out.send(Event::Places(here));
            }
            Err(RecvTimeoutError::Timeout) => {
                let Some(there) = &place else { continue };
                if let Ok(Some(weather)) = today::weather(there) {
                    out.send(Event::Weather(there.clone(), weather));
                    (next, tries) = (Instant::now() + WEATHER_EVERY, 0);
                } else {
                    out.send(Event::WeatherOffline);
                    tries = (tries + 1).min(10);
                    next = Instant::now() + WEATHER_RETRY * tries;
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

pub const NOTICE_ICON: f32 = 34.0;

fn notice_loop(rx: Receiver<NoticeCmd>, out: Outbox, mut scale: f32, mut enabled: bool) {
    prepare_thread();
    let mut feed = NoticeFeed::new();
    let mut every = POLL_NOTICES;
    let mut blocked = false;
    loop {
        let cmd = if enabled {
            // Look less often while Windows says no.
            rx.recv_timeout(if blocked { POLL * 10 } else { every })
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match cmd {
            Ok(NoticeCmd::Enable(on)) => {
                enabled = on;
                // What comes while this is off is not shown later.
                feed = NoticeFeed::new();
            }
            Ok(NoticeCmd::InGame(in_game)) => every = if in_game { POLL_IN_GAME } else { POLL_NOTICES },
            Ok(NoticeCmd::Rescale(new_scale)) => scale = new_scale,
            Err(RecvTimeoutError::Timeout) => {
                let poll = feed.poll();
                let now_blocked = matches!(poll, NoticePoll::Blocked);
                if now_blocked != blocked {
                    blocked = now_blocked;
                    out.send(Event::NoticesBlocked(blocked));
                }
                if let NoticePoll::New(notices) = poll {
                    for mut notice in notices {
                        let size = NOTICE_ICON * scale;
                        let icon = notice.icon.take();
                        let icon = icon.and_then(|bytes| Picture::from_bytes(&bytes)?.thumb(size, size, 9.0 * scale));
                        out.send(Event::Notice(notice, icon));
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------------------------------------------------------
// Copied texts, screenshots and files
// ---------------------------------------------------------------------------

/// Size of the small picture of an entry.
pub const CLIP_THUMB: (f32, f32) = (44.0, 32.0);

fn clip_loop(rx: Receiver<ClipCmd>, out: Outbox, mut scale: f32) {
    prepare_thread();
    let owner = HWND(out.hwnd as *mut c_void);
    let mut store = ClipStore::open(clips::default_dir());
    out.send(Event::Clips(store.list()));
    // Version of the clipboard that was handled last.
    let mut seen = unsafe { GetClipboardSequenceNumber() };
    while let Ok(cmd) = rx.recv() {
        match cmd {
            ClipCmd::Changed => {
                if unsafe { GetClipboardSequenceNumber() } == seen {
                    continue;
                }
                // Programs write several forms one after another. Let them finish.
                thread::sleep(Duration::from_millis(40));
                seen = unsafe { GetClipboardSequenceNumber() };
                let mut tries = 0;
                let clip = loop {
                    match clips::read_clipboard(owner) {
                        Err(clips::Busy) if tries < 4 => {
                            tries += 1;
                            thread::sleep(Duration::from_millis(200));
                        }
                        read => break read.ok().flatten(),
                    }
                };
                let Some(clip) = clip else { continue };
                let Some(id) = store.add(&clip, clips::unix_ms()) else { continue };
                if clip.kind.is_image() {
                    out.send(Event::ClipThumb(id, clip_thumb(&clip.data, scale)));
                }
            }
            ClipCmd::Copy(id) => {
                if let Some(clip) = store.load(id) {
                    clips::write_clipboard(owner, &clip);
                    seen = unsafe { GetClipboardSequenceNumber() };
                }
                continue;
            }
            ClipCmd::Put(text) => {
                clips::write_clipboard(owner, &Clip { kind: ClipKind::Text, data: text.into_bytes() });
                seen = unsafe { GetClipboardSequenceNumber() };
                continue;
            }
            ClipCmd::Delete(id) => store.remove(id),
            ClipCmd::Pin(id, pinned) => store.pin(id, pinned),
            ClipCmd::Clear => store.clear(),
            ClipCmd::Thumb(id) => {
                let thumb = store.load(id).and_then(|clip| clip_thumb(&clip.data, scale));
                out.send(Event::ClipThumb(id, thumb));
                continue;
            }
            ClipCmd::Rescale(new_scale) => {
                scale = new_scale;
                continue;
            }
        }
        out.send(Event::Clips(store.list()));
    }
}

fn clip_thumb(png: &[u8], scale: f32) -> Option<Picture> {
    Picture::from_bytes(png)?.thumb(CLIP_THUMB.0 * scale, CLIP_THUMB.1 * scale, 7.0 * scale)
}

// ---------------------------------------------------------------------------
// Apps
// ---------------------------------------------------------------------------

/// Size of an icon in the list of what can be added, and on the page.
pub const PROGRAM_ICON: (f32, f32) = (26.0, 40.0);

fn program_loop(rx: Receiver<ProgramCmd>, out: Outbox, mut scale: f32) {
    prepare_thread();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            ProgramCmd::List => out.send(Event::Installed(programs::installed())),
            ProgramCmd::Icon(program, large) => {
                let size = if large { PROGRAM_ICON.1 } else { PROGRAM_ICON.0 };
                out.send(Event::ProgramIcon(program.id, large, program.icon(size * scale)));
            }
            ProgramCmd::Rescale(new_scale) => scale = new_scale,
        }
    }
}

// ---------------------------------------------------------------------------
// Lyrics
// ---------------------------------------------------------------------------

/// Title, artist and length of a new song can arrive one after another, and
/// songs may be skipped. Wait until that is over.
const LYRICS_SETTLE: Duration = Duration::from_millis(700);
const LYRICS_RETRY: Duration = Duration::from_secs(20);
/// Songs whose lyrics are kept in memory.
const LYRICS_KEPT: usize = 20;

fn lyrics_loop(rx: Receiver<Option<Song>>, out: Outbox) {
    prepare_thread();
    let mut kept: Vec<(Song, Option<Arc<Lyrics>>)> = Vec::new();
    let mut wanted: Option<Song> = None;
    let mut wait = LYRICS_SETTLE;
    let mut tries = 0;
    loop {
        let cmd = match wanted {
            Some(_) => rx.recv_timeout(wait),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match cmd {
            Ok(song) => {
                (wanted, wait, tries) = (song, LYRICS_SETTLE, 0);
                if let Some((song, found)) = kept.iter().find(|(s, _)| Some(s) == wanted.as_ref()) {
                    out.send(Event::Lyrics(song.clone(), found.clone()));
                    wanted = None;
                }
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let Some(song) = wanted.take() else { continue };
        match lyrics::find(&song) {
            Ok(found) => {
                let found = found.map(Arc::new);
                if kept.len() >= LYRICS_KEPT {
                    kept.remove(0);
                }
                kept.push((song.clone(), found.clone()));
                out.send(Event::Lyrics(song, found));
            }
            Err(Offline) => {
                out.send(Event::LyricsOffline(song.clone()));
                tries += 1;
                if tries < 5 {
                    wait = LYRICS_RETRY * tries;
                    wanted = Some(song);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// New versions
// ---------------------------------------------------------------------------

/// The first question waits until Windows and the island have started.
const UPDATE_FIRST: Duration = Duration::from_secs(60);
const UPDATE_EVERY: Duration = Duration::from_secs(24 * 3600);
const UPDATE_RETRY: Duration = Duration::from_secs(3600);

fn update_loop(rx: Receiver<bool>, out: Outbox, mut enabled: bool) {
    prepare_thread();
    let mut wait = UPDATE_FIRST;
    loop {
        let cmd = if enabled {
            rx.recv_timeout(wait)
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match cmd {
            // The switch may be tried a few times in a row.
            Ok(on) => (enabled, wait) = (on, Duration::from_secs(2)),
            Err(RecvTimeoutError::Timeout) => match updates::newest() {
                Ok(found) => {
                    if let Some(version) = found.filter(|v| *v > Version::ours()) {
                        out.send(Event::Update(version));
                    }
                    wait = UPDATE_EVERY;
                }
                Err(Offline) => wait = UPDATE_RETRY,
            },
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

// ---------------------------------------------------------------------------
// Game statistics (GPU counters and PresentMon)
// ---------------------------------------------------------------------------

fn game_loop(rx: Receiver<GameCmd>, out: Outbox) {
    prepare_thread();
    let mut fps = FpsCapture::new();
    let mut gpu: Option<GpuSampler> = None;
    let mut cpu = StatsSampler::new();
    let mut active = false;
    let mut next = Instant::now();
    loop {
        let cmd = if active {
            rx.recv_timeout(next.saturating_duration_since(Instant::now()))
        } else {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match cmd {
            Ok(GameCmd::Start {
                process,
                elevated,
                presentmon,
            }) => {
                let _ = cpu.sample_cpu();
                fps.start(&process, elevated, presentmon.as_deref());
                gpu = GpuSampler::open();
                active = true;
                next = Instant::now() + Duration::from_millis(500);
            }
            Ok(GameCmd::Stop) => {
                active = false;
                gpu = None;
                fps.stop(true);
            }
            Err(RecvTimeoutError::Timeout) => {
                next = Instant::now() + Duration::from_millis(1000);
                fps.tick();
                out.send(Event::Game(GameStats {
                    fps: fps.fps,
                    fps_status: fps.status,
                    gpu: gpu.as_ref().and_then(|g| g.sample()),
                    cpu: cpu.sample_cpu(),
                    ram: system::sample_ram(),
                }));
            }
            Err(RecvTimeoutError::Disconnected) => {
                fps.stop(true);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(position: f64) -> MediaInfo {
        let mut m = MediaInfo::empty();
        m.has_session = true;
        m.playing = true;
        m.duration = 200.0;
        m.position = position;
        m
    }

    #[test]
    fn normal_playback_is_not_a_change_but_a_seek_is() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(5);
        assert!(!media_changed(&playing(10.0), t0, &playing(15.2), t1));
        assert!(media_changed(&playing(10.0), t0, &playing(40.0), t1));
        let mut paused = playing(15.0);
        paused.playing = false;
        assert!(media_changed(&playing(10.0), t0, &paused, t1));
    }
}
