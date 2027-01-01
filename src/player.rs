// The volume of the app that plays the music, apart from the volume of the
// computer. Windows keeps one for every app, the same as in its volume mixer, so
// this works with every player. Spotifast also has a slider of its own and moves
// it when it is asked to, so there the two sliders always agree.

use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    eRender, AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2,
    IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{OpenProcess, CREATE_NO_WINDOW, PROCESS_QUERY_LIMITED_INFORMATION};

use crate::{orders, system};

/// The app that Windows names as the one with the song.
#[derive(Clone, PartialEq, Debug)]
pub struct Player {
    /// What it calls itself: "Spotify.exe", "Brave" or a longer name.
    pub app: String,
    pub playing: bool,
}

/// Its volume from 0 to 1, or None if it has no sound at the moment.
pub fn volume(player: &Player) -> Option<f32> {
    if let Some(told) = spotifast(player).and_then(|path| ask(&path, &["now-playing", "--raw"])) {
        if let Some(volume) = told_volume(&told) {
            return Some(volume);
        }
    }
    let sounds = sounds_of(player);
    let sound = sounds.iter().find(|s| s.active).or(sounds.first())?;
    unsafe {
        let muted = sound.volume.GetMute().is_ok_and(|m| m.as_bool());
        let volume = sound.volume.GetMasterVolume().ok()?;
        Some(if muted { 0.0 } else { volume.clamp(0.0, 1.0) })
    }
}

/// Can it be heard, on whichever device? A player that was paused still counts for
/// a few seconds.
pub fn is_heard(player: &Player) -> bool {
    sounds_of(player).iter().any(|s| s.active)
}

pub fn set_volume(player: &Player, volume: f32) {
    let volume = volume.clamp(0.0, 1.0);
    if let Some(path) = spotifast(player) {
        let percent = (volume * 100.0).round().to_string();
        if ask(&path, &["volume", &percent]).is_some() {
            return;
        }
    }
    for sound in sounds_of(player) {
        unsafe {
            let _ = sound.volume.SetMasterVolume(volume, std::ptr::null());
            if volume > 0.0 {
                let _ = sound.volume.SetMute(false, std::ptr::null());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Spotifast
// ---------------------------------------------------------------------------

/// Where Spotifast is, if it is the player. It is never started from here.
fn spotifast(player: &Player) -> Option<PathBuf> {
    const NAME: &str = "spotifast";
    if !is_named(&player.app, NAME) {
        return None;
    }
    let running = processes().into_iter().find(|p| p.name == NAME)?;
    Some(PathBuf::from(system::process_path(running.id))).filter(|p| p.is_file())
}

/// Give the running Spotifast a command. The answer, unless it refuses.
fn ask(program: &Path, words: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(words)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .ok()?;
    let until = Instant::now() + Duration::from_secs(2);
    let done = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(3)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let mut answer = String::new();
    child.stdout.take()?.read_to_string(&mut answer).ok()?;
    done.then_some(answer)
}

fn program(name: &str) -> Option<PathBuf> {
    let all = processes().into_iter().filter(|p| p.name == name);
    all.map(|p| PathBuf::from(system::process_path(p.id))).find(|path| path.is_file())
}

/// Play this song or singer in Spotifast, or show it in Spotify, which takes no other
/// orders from outside. Returns false if neither of them is there.
pub fn find_song(name: &str) -> bool {
    /// Until Spotifast takes orders after it was started.
    const STARTS: Duration = Duration::from_secs(20);
    let link = format!("spotify:search:{}", crate::web::escaped(name));
    let runs = program("spotifast").is_some();
    if !runs {
        if let Some(path) = program("spotify") {
            return Command::new(path).arg(format!("--protocol-uri={link}")).spawn().is_ok();
        }
        if !system::has_spotify() || !system::explore(&link) {
            return false;
        }
    }
    let until = Instant::now() + STARTS;
    while Instant::now() < until {
        if let Some(path) = program("spotifast") {
            let before = ask(&path, &["now-playing", "--raw"]);
            if ask(&path, &["play-search", "--", name]).is_some() {
                play_singer(&path, name, before);
                return true;
            }
            if runs {
                return system::explore(&link);
            }
        } else if program("spotify").is_some() {
            return true; // It shows what it finds.
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    true
}

/// For a singer the best match is one of the songs. All of them are meant.
fn play_singer(path: &Path, name: &str, before: Option<String>) {
    const ANSWERS: Duration = Duration::from_secs(5);
    let song = |told: &Option<String>| told.as_ref().and_then(|told| told_song(told));
    let until = Instant::now() + ANSWERS;
    let mut told = before.clone();
    while song(&told) == song(&before) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(250));
        told = ask(path, &["now-playing", "--raw"]);
    }
    if song(&told).is_some_and(|(_, singers)| is_singer(name, &singers)) {
        ask(path, &["play-search", "--kind", "artist", "--", name]);
    }
}

fn is_singer(said: &str, singers: &str) -> bool {
    singers.split(", ").any(|singer| orders::fits(said, singer) >= orders::SURE)
}

/// The song and its singers in the answer to `now-playing --raw`.
fn told_song(answer: &str) -> Option<(String, String)> {
    let mut parts = answer.lines().next()?.split('\t').skip(1).map(str::to_string);
    Some((parts.next()?, parts.next()?))
}

/// The volume in the answer to `now-playing --raw`: the seventh part, in percent.
fn told_volume(answer: &str) -> Option<f32> {
    let percent: f32 = answer.lines().next()?.split('\t').nth(6)?.trim().parse().ok()?;
    (0.0..=100.0).contains(&percent).then_some(percent / 100.0)
}

// ---------------------------------------------------------------------------
// Volume mixer
// ---------------------------------------------------------------------------

struct Process {
    id: u32,
    parent: u32,
    /// In small letters, without ".exe".
    name: String,
}

fn processes() -> Vec<Process> {
    let mut list = Vec::new();
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return list };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
            let name = name.strip_suffix(".exe").unwrap_or(&name).to_string();
            list.push(Process { id: entry.th32ProcessID, parent: entry.th32ParentProcessID, name });
            more = Process32NextW(all, &mut entry).is_ok();
        }
        let _ = CloseHandle(all);
    }
    list
}

/// One line of the volume mixer.
struct Sound {
    process: u32,
    active: bool,
    volume: ISimpleAudioVolume,
}

/// Everything that has a sound, on every device. An app may play on another one
/// than the rest.
unsafe fn sounds() -> windows::core::Result<Vec<Sound>> {
    let mut list = Vec::new();
    let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None::<&windows::core::IUnknown>, CLSCTX_ALL)?;
    let devices = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
    for i in 0..devices.GetCount()? {
        let device: IMMDevice = devices.Item(i)?;
        let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
        let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
        for i in 0..sessions.GetCount().unwrap_or(0) {
            let Ok(session) = sessions.GetSession(i) else { continue };
            let state = session.GetState().unwrap_or(AudioSessionStateExpired);
            if state == AudioSessionStateExpired {
                continue;
            }
            let (Ok(about), Ok(volume)) = (session.cast::<IAudioSessionControl2>(), session.cast()) else { continue };
            list.push(Sound { process: about.GetProcessId().unwrap_or(0), active: state == AudioSessionStateActive, volume });
        }
    }
    Ok(list)
}

/// Every program with a sound, once, and how loud it is.
pub fn mixer() -> Vec<(String, f32)> {
    let (mut list, processes) = (Vec::<(String, f32)>::new(), processes());
    let mut sounds = unsafe { sounds() }.unwrap_or_default();
    sounds.sort_by_key(|s| !s.active);
    for sound in sounds {
        let Some(name) = processes.iter().find(|p| p.id == sound.process && p.id != 0).map(|p| p.name.clone()) else { continue };
        let own = sound.process == std::process::id();
        if own || PASS_ON.iter().any(|tool| name.starts_with(tool)) || list.iter().any(|(known, _)| *known == name) {
            continue;
        }
        let muted = unsafe { sound.volume.GetMute() }.is_ok_and(|m| m.as_bool());
        let loud = unsafe { sound.volume.GetMasterVolume() }.unwrap_or(1.0).clamp(0.0, 1.0);
        list.push((name, if muted { 0.0 } else { loud }));
    }
    list
}

/// Make every sound of one program louder or quieter.
pub fn set_program(name: &str, volume: f32) {
    let processes = processes();
    for sound in unsafe { sounds() }.unwrap_or_default() {
        if processes.iter().any(|p| p.id == sound.process && p.name == name) {
            unsafe {
                let _ = sound.volume.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null());
                if volume > 0.0 {
                    let _ = sound.volume.SetMute(false, std::ptr::null());
                }
            }
        }
    }
}

/// The lines of the mixer that belong to this player.
fn sounds_of(player: &Player) -> Vec<Sound> {
    let mut sounds = unsafe { sounds() }.unwrap_or_default();
    let processes = processes();
    let about: Vec<(u32, bool)> = sounds.iter().map(|s| (s.process, s.active)).collect();
    let mine = owners(player, &about, &processes, |id| unsafe { app_id(id) });
    sounds.retain(|s| mine.contains(&s.process));
    sounds
}

/// Programs that pass on the sound of all the others.
const PASS_ON: [&str; 3] = ["fxsound", "voicemeeter", "steelseriessonar"];

/// Which of the processes with a sound are the player? `app_id` tells what a
/// store app calls itself.
fn owners(player: &Player, sounds: &[(u32, bool)], processes: &[Process], app_id: impl Fn(u32) -> String) -> Vec<u32> {
    let find = |id: u32| processes.iter().find(|p| p.id == id);
    let named = |id: u32| find(id).is_some_and(|p| is_named(&player.app, &p.name));
    let pick = |fits: &dyn Fn(u32) -> bool| -> Vec<u32> {
        sounds.iter().map(|s| s.0).filter(|id| *id != 0 && fits(*id)).collect()
    };
    let mine = pick(&|id| named(id) || app_id(id).eq_ignore_ascii_case(&player.app));
    if !mine.is_empty() {
        return mine;
    }
    // Some leave the playing to a helper that they have started.
    let mine = pick(&|id| {
        let parents = std::iter::successors(find(id), |p| find(p.parent).filter(|parent| parent.id != p.id));
        parents.take(6).skip(1).any(|p| is_named(&player.app, &p.name))
    });
    if !mine.is_empty() || !player.playing {
        return mine;
    }
    // A name that tells nothing. If there is only one sound, it must be the song.
    let heard = |id: u32| {
        let name = find(id).map_or("", |p| p.name.as_str());
        id != std::process::id() && !PASS_ON.iter().any(|tool| name.starts_with(tool))
    };
    let mut only: Vec<u32> = sounds.iter().filter(|(id, active)| *active && *id != 0 && heard(*id)).map(|s| s.0).collect();
    only.dedup();
    let name = |id: &u32| find(*id).map(|p| &p.name);
    if only.windows(2).all(|pair| name(&pair[0]) == name(&pair[1])) { only } else { Vec::new() }
}

/// What a store app calls itself, or nothing for any other program.
unsafe fn app_id(process: u32) -> String {
    let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process) else { return String::new() };
    let mut text = [0u16; 256];
    let mut length = text.len() as u32;
    let known = GetApplicationUserModelId(handle, &mut length, Some(PWSTR(text.as_mut_ptr())));
    let _ = CloseHandle(handle);
    if known.is_err() {
        return String::new();
    }
    String::from_utf16_lossy(&text[..(length as usize).saturating_sub(1)])
}

/// Does an app that calls itself `app` belong to the program with this name? The
/// name is in small letters and without ".exe".
fn is_named(app: &str, program: &str) -> bool {
    let app = app.to_lowercase();
    // Firefox and its version for developers only give a number.
    if matches!(app.as_str(), "308046b0af4a39cb" | "f0dc299d809b9700") {
        return program == "firefox";
    }
    let file = app.rsplit(['\\', '/']).next().unwrap_or("");
    if program.is_empty() || file.strip_suffix(".exe").unwrap_or(file) == program {
        return !program.is_empty();
    }
    // Every store app may be called "App" behind this mark.
    let name = app.split('!').next().unwrap_or("");
    let mut words = name.split(|c: char| !c.is_alphanumeric());
    words.any(|word| word == program || (program.len() >= 5 && word.starts_with(program)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shows what this computer has. It changes nothing.
    #[test]
    #[ignore]
    fn mixer_of_this_computer() {
        crate::system::com_init();
        println!("{:?}", mixer());
    }

    #[test]
    fn a_singer_is_known_by_the_song() {
        let told = "playing\tBoats\tGeorge Wassouf, Someone\tAlbum\t1\t2\t74\toff\toff\tx\tyes\tHere";
        let (song, singers) = told_song(told).unwrap();
        assert_eq!((song.as_str(), singers.as_str()), ("Boats", "George Wassouf, Someone"));
        assert!(is_singer("جورج وسوف", &singers) && is_singer("george wassouf", &singers) && is_singer("someone", &singers));
        assert!(!is_singer("Boats", &singers) && !is_singer("عمرو دياب", &singers));
        assert_eq!(told_song("stopped"), None);
    }

    #[test]
    fn players_are_known_by_their_names() {
        for (app, program) in [
            ("spotifast.exe", "spotifast"),
            ("Spotify.exe", "spotify"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "spotify"),
            ("Brave", "brave"),
            ("Brave._crx_cinhimbnkkaeohfgghhklpknlkffjgod", "brave"),
            ("Chrome.UserData.Default", "chrome"),
            ("MSEdge", "msedge"),
            ("308046B0AF4A39CB", "firefox"),
            ("{6D809377-6AF0-444B-8957-A3773F02200E}\\VideoLAN\\VLC\\vlc.exe", "vlc"),
            ("C:\\Music Player\\My Player.exe", "my player"),
            ("OperaSoftware.OperaWebBrowser.1613", "opera"),
        ] {
            assert!(is_named(app, program), "{app} is {program}");
        }
        for (app, program) in [
            ("spotifast.exe", "spotify"),
            ("Spotify.exe", "spotifast"),
            ("Contoso.Player_8wekyb3d8bbwe!App", "app"),
            ("Brave", "bra"),
            ("Brave", ""),
            ("", "brave"),
            ("308046B0AF4A39CB", "brave"),
        ] {
            assert!(!is_named(app, program), "{app} is not {program}");
        }
    }

    #[test]
    fn the_right_sound_is_chosen() {
        let process = |id, parent, name: &str| Process { id, parent, name: name.into() };
        let processes = [
            process(10, 1, "spotifast"),
            process(11, 10, "soloist"),
            process(12, 11, "soloist"),
            process(20, 1, "brave"),
            process(21, 20, "brave"),
            process(22, 20, "setup"),
            process(30, 1, "fxsound"),
            process(40, 1, "game"),
            process(50, 50, "loop"),
        ];
        let owners = |app: &str, playing, sounds: &[(u32, bool)]| {
            let store = |id| if id == 40 { "Contoso.Radio_1!App".to_string() } else { String::new() };
            owners(&Player { app: app.into(), playing }, sounds, &processes, store)
        };
        let all = [(0, true), (12, true), (21, false), (22, true), (30, true), (40, true)];
        assert_eq!(owners("spotifast.exe", true, &all), [12], "the helper of a player");
        assert_eq!(owners("Brave", true, &all), [21], "but not something it has started, if it has a sound itself");
        assert_eq!(owners("Contoso.Radio_1!App", false, &all), [40], "a store app");
        assert!(owners("Unknown", true, &all).is_empty(), "nobody knows which");
        assert_eq!(owners("Unknown", true, &[(0, true), (30, true), (40, true), (21, false)]), [40], "the only sound");
        assert!(owners("Unknown", false, &[(40, true)]).is_empty(), "the song is paused, so it is another one");
        assert!(owners("Unknown", true, &[(50, false)]).is_empty());
        assert_eq!(owners("Unknown", true, &[(50, true)]), [50], "a process that is its own parent ends the search");
    }

    #[test]
    fn spotifast_tells_its_volume() {
        assert_eq!(told_volume("paused\tSong\tSomeone\tAlbum\t0\t1000\t53\tno\toff\t\tno\tHere\n"), Some(0.53));
        assert_eq!(told_volume("playing\t\t\t\t0\t0\t0\n"), Some(0.0));
        for bad in ["", "stopped", "a\tb\tc\td\te\tf\tnone", "a\tb\tc\td\te\tf\t400"] {
            assert_eq!(told_volume(bad), None, "{bad}");
        }
    }

    /// Changes the volume of a sound that this test makes itself, nothing else.
    #[test]
    #[ignore]
    fn live_own_sound() {
        system::com_init();
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_str().unwrap().to_string();
        let player = Player { app: me, playing: true };
        // Four seconds of silence, so nobody hears the test.
        let mut wave = Vec::from(*b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\x80\x3e\0\0\x01\0\x08\0data");
        wave.extend(64_000u32.to_le_bytes());
        wave.extend([128u8; 64_000]);
        let size = (wave.len() as u32 - 8).to_le_bytes();
        wave[4..8].copy_from_slice(&size);
        system::play_chime(&wave);
        std::thread::sleep(Duration::from_millis(150));
        let before = volume(&player).expect("this program has a sound");
        for wanted in [0.3, 0.0, 0.65, before] {
            let start = Instant::now();
            set_volume(&player, wanted);
            let set = start.elapsed();
            let now = volume(&player).unwrap();
            println!("wanted {wanted}, is {now}, set in {set:?}, read in {:?}", start.elapsed() - set);
            assert!((now - wanted).abs() < 0.01);
        }
    }

    /// Asks a running Spotifast for its volume and sets the same one again.
    #[test]
    #[ignore]
    fn live_spotifast() {
        system::com_init();
        let player = Player { app: "spotifast.exe".into(), playing: false };
        let start = Instant::now();
        let before = volume(&player).expect("it is running");
        let read = start.elapsed();
        set_volume(&player, before);
        println!("read in {read:?}, set in {:?}", start.elapsed() - read);
        assert_eq!(volume(&player), Some(before));
    }
}
