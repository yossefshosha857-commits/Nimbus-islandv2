// Writing by voice: the user speaks, and the words are typed where the cursor is.
// The speech is understood on this computer by whisper.cpp, a free program that is
// fetched only when the user asks for it. What is heard is never sent anywhere and
// never written to the disk.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR};
use windows::Data::Json::JsonObject;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_F9, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_W,
};

use crate::clips;
use crate::secure::{hex, Sum};
use crate::settings::VoiceKey;
use crate::sound::RATE;
use crate::web::{self, Ask, Offline};

// ---------------------------------------------------------------------------
// The files
// ---------------------------------------------------------------------------

/// What all files need together, counted as Windows does.
pub const MEGABYTES: u64 = ALL >> 20;
const ALL: u64 = ENGINE.size + GRAPHICS.size + MODEL.size;

const AGENT: &str = "file-download/1.0";

/// A file that is fetched once. Only exactly this one is used.
struct Part {
    host: &'static str,
    path: &'static str,
    name: &'static str,
    size: u64,
    sum: &'static str,
}

const ENGINE: Part = Part {
    host: "github.com",
    path: "/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    name: "engine.zip",
    size: 9_168_428,
    sum: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
};
/// Only one file of this is kept: it lets the engine use the graphics card, which is
/// ten times as fast. It was made from the same source as the engine (ggml 1.0.0).
const GRAPHICS: Part = Part {
    host: "github.com",
    path: "/ggml-org/llama.cpp/releases/download/b12359/llama-b12359-bin-win-vulkan-x64.zip",
    name: "graphics.zip",
    size: 38_090_643,
    sum: "e8d18c6e4210cca87e7307c2ea78363ac8d158e4e1397358ec96ab70b53a0d5e",
};
const MODEL: Part = Part {
    host: "huggingface.co",
    path: "/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin",
    name: "ggml-large-v3-turbo-q5_0.bin",
    size: 574_041_195,
    sum: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
};
const SERVER: &str = "whisper-server.exe";
const VULKAN: &str = "ggml-vulkan.dll";

fn dir() -> PathBuf {
    clips::default_dir().with_file_name("voice")
}

fn engine(file: &str) -> PathBuf {
    dir().join("engine").join(file)
}

fn size(file: &Path) -> u64 {
    file.metadata().map_or(0, |m| m.len())
}

/// Everything is there.
pub fn is_ready() -> bool {
    engine(SERVER).is_file() && engine(VULKAN).is_file() && size(&dir().join(MODEL.name)) == MODEL.size
}

/// Why the files are not there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trouble {
    /// The user has stopped it. It goes on from there the next time.
    Stopped,
    Offline,
    /// The disk is full, or a file is not the right one.
    Broken,
}

impl From<Offline> for Trouble {
    fn from(_: Offline) -> Self {
        Trouble::Offline
    }
}

impl From<std::io::Error> for Trouble {
    fn from(_: std::io::Error) -> Self {
        Trouble::Broken
    }
}

/// Fetch what is missing. `told` hears how much is there, in percent.
pub fn install(stop: &AtomicBool, mut told: impl FnMut(u32)) -> Result<(), Trouble> {
    // One that was stopped may need a moment to end.
    static ONLY_ONE: Mutex<()> = Mutex::new(());
    let _only = ONLY_ONE.lock();
    let dir = dir();
    std::fs::create_dir_all(&dir)?;
    let mut last = None;
    let mut told = |done: u64| {
        let percent = (done * 100 / ALL) as u32;
        if last.replace(percent) != Some(percent) {
            told(percent);
        }
    };
    let mut before = 0;
    for (part, needed, others) in [(&ENGINE, SERVER, true), (&GRAPHICS, VULKAN, false)] {
        if !engine(needed).is_file() {
            let packed = fetch(part, &dir, stop, &mut |done| told(before + done))?;
            unpack(&packed, &dir.join("engine"), needed, others)?;
            let _ = std::fs::remove_file(packed);
        }
        before += part.size;
    }
    fetch(&MODEL, &dir, stop, &mut |done| told(before + done))?;
    // The very first question takes a graphics card ten seconds, and then never
    // again. So it is asked now, and not when someone speaks.
    if let Some(mut engine) = Engine::start(true) {
        let _ = engine.words(&[0.0; RATE as usize]);
    }
    Ok(())
}

/// Fetch a file, or the rest of it when an earlier try was interrupted.
fn fetch(part: &Part, dir: &Path, stop: &AtomicBool, told: &mut impl FnMut(u64)) -> Result<PathBuf, Trouble> {
    let (whole, unfinished) = (dir.join(part.name), dir.join(format!("{}.part", part.name)));
    if size(&whole) == part.size {
        return Ok(whole);
    }
    let mut file = std::fs::OpenOptions::new().create(true).read(true).write(true).truncate(false).open(&unfinished)?;
    let mut sum = Sum::new().ok_or(Trouble::Broken)?;
    let mut have = 0;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        sum.add(&buf[..read]);
        have += read as u64;
    }
    let (mut begun, mut trouble) = (false, None);
    if have < part.size {
        let end = web::download(AGENT, part.host, part.path, have, |goes_on, bytes| {
            if !std::mem::replace(&mut begun, true) && !goes_on && have > 0 {
                // The service sends all of it again.
                have = 0;
                if let (Ok(()), Ok(_), Some(new)) = (file.set_len(0), file.seek(SeekFrom::Start(0)), Sum::new()) {
                    sum = new;
                } else {
                    trouble = Some(Trouble::Broken);
                }
            }
            if stop.load(Ordering::Relaxed) {
                trouble = Some(Trouble::Stopped);
            } else if file.write_all(bytes).is_err() || !sum.add(bytes) {
                trouble = Some(Trouble::Broken);
            }
            have += bytes.len() as u64;
            told(have.min(part.size));
            trouble.is_none() && have <= part.size
        });
        if let Some(trouble) = trouble {
            return Err(trouble);
        }
        end?;
        if have < part.size {
            return Err(Trouble::Offline);
        }
    }
    drop(file);
    if have != part.size || sum.finish().is_none_or(|sum| hex(&sum) != part.sum) {
        let _ = std::fs::remove_file(&unfinished);
        return Err(Trouble::Broken);
    }
    std::fs::rename(&unfinished, &whole)?;
    Ok(whole)
}

/// Windows has a program for that. One file is kept, and with it `others` that it
/// needs.
fn unpack(packed: &Path, to: &Path, needed: &str, others: bool) -> Result<(), Trouble> {
    let all = to.with_file_name("unpacked");
    let _ = std::fs::remove_dir_all(&all);
    std::fs::create_dir_all(&all)?;
    let system = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from("C:\\Windows"), PathBuf::from);
    let done = Command::new(system.join("System32").join("tar.exe"))
        .arg("-xf")
        .arg(packed)
        .arg("-C")
        .arg(&all)
        .creation_flags(CREATE_NO_WINDOW.0)
        .status()?;
    let from = find(&all, needed, 3).filter(|_| done.success()).ok_or(Trouble::Broken)?;
    std::fs::create_dir_all(to)?;
    for file in std::fs::read_dir(from.parent().ok_or(Trouble::Broken)?)?.flatten() {
        let name = file.file_name().to_string_lossy().to_lowercase();
        if others && (name.ends_with(".dll") || name.contains("license")) {
            std::fs::rename(file.path(), to.join(file.file_name()))?;
        }
    }
    // It comes last, because everything counts as there once it is.
    std::fs::rename(&from, to.join(needed))?;
    let _ = std::fs::remove_dir_all(&all);
    Ok(())
}

fn find(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    if let Some(file) = entries.iter().find(|p| p.is_file() && p.file_name().is_some_and(|n| n == name)) {
        return Some(file.clone());
    }
    entries.iter().filter(|p| depth > 0 && p.is_dir()).find_map(|p| find(p, name, depth - 1))
}

// ---------------------------------------------------------------------------
// Understanding
// ---------------------------------------------------------------------------

/// The program that understands speech. It is kept for a while, because it takes a
/// moment to start, and ends together with the island.
pub struct Engine {
    child: Child,
    port: u16,
    job: Option<HANDLE>,
    /// The graphics card does the work, as far as the program has told.
    graphics: Arc<AtomicBool>,
}

/// How long it may take to start, and to understand something.
const START: Duration = Duration::from_secs(40);
const PATIENCE: i32 = 90;

impl Engine {
    pub fn start(graphics: bool) -> Option<Engine> {
        // A port that nobody uses at the moment.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?.local_addr().ok()?.port();
        let server = engine(SERVER);
        // Half of what Windows counts are real cores.
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get() / 2).clamp(2, 8);
        let mut child = Command::new(&server)
            .arg("-m")
            .arg(dir().join(MODEL.name))
            .args(["-t", &threads.to_string(), "--host", "127.0.0.1", "--port", &port.to_string(), "-l", "auto"])
            .args((!graphics).then_some("--no-gpu"))
            .current_dir(server.parent()?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .ok()?;
        let job = unsafe { ends_with_us(&child) };
        let graphics = Arc::new(AtomicBool::new(graphics));
        if let Some(told) = child.stderr.take() {
            let graphics = graphics.clone();
            std::thread::spawn(move || listen_to_engine(told, &graphics));
        }
        // A graphics card needs a moment for the first question, so it gets one while
        // the user still speaks.
        let wanted = Arc::downgrade(&graphics);
        std::thread::spawn(move || {
            let uses_graphics = || wanted.upgrade().is_some_and(|g| g.load(Ordering::Relaxed));
            if answers(port, uses_graphics) && uses_graphics() {
                crate::system::com_init();
                let _ = ask(port, &[0.0; RATE as usize], "en", true);
            }
        });
        Some(Engine { child, port, job, graphics })
    }

    pub fn uses_graphics(&self) -> bool {
        self.graphics.load(Ordering::Relaxed)
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }


    /// The words in this sound, or None if it does not answer.
    pub fn words(&mut self, sound: &[f32]) -> Option<String> {
        let port = self.port;
        if !answers(port, || self.is_running()) {
            return None;
        }
        understand(port, sound, self.uses_graphics())
    }
}

/// The program answers as soon as it has read its files.
fn answers(port: u16, mut goes_on: impl FnMut() -> bool) -> bool {
    let (until, address) = (Instant::now() + START, SocketAddr::from((Ipv4Addr::LOCALHOST, port)));
    while Instant::now() < until && goes_on() {
        if TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

/// The program writes down what it does. It would stop if nobody read that.
fn listen_to_engine(told: impl Read, graphics: &AtomicBool) {
    for line in BufReader::new(told).split(b'\n').map_while(Result::ok) {
        if String::from_utf8_lossy(&line).contains("no GPU found") {
            graphics.store(false, Ordering::Relaxed);
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(job) = self.job {
            let _ = unsafe { CloseHandle(job) };
        }
    }
}

/// Windows ends the program when the island is gone, however that happened.
unsafe fn ends_with_us(child: &Child) -> Option<HANDLE> {
    let job = CreateJobObjectW(None, PCWSTR::null()).ok()?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let size = std::mem::size_of_val(&limits) as u32;
    let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &limits as *const _ as *const _, size);
    let _ = AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()));
    Some(job)
}

fn understand(port: u16, sound: &[f32], graphics: bool) -> Option<String> {
    let text = tidy(&ask(port, sound, "auto", graphics)?);
    // The island is for Arabic and English. Short sentences sound like a third
    // language now and then, and then they are looked at once more.
    match mistaken(&text) {
        Some(language) => Some(tidy(&ask(port, sound, language, graphics)?)),
        None => Some(text),
    }
}

const BOUNDARY: &str = "----nimbus-island-7d31c09a52";

fn ask(port: u16, sound: &[f32], language: &str, graphics: bool) -> Option<String> {
    let fields = [
        ("language", language.to_string()),
        ("response_format", "json".to_string()),
        ("temperature", "0".to_string()),
        ("suppress_nst", "true".to_string()),
        ("audio_ctx", if graphics { 0 } else { room(sound.len()) }.to_string()),
        // Longer sounds are looked at in parts, and those need them.
        ("no_timestamps", (sound.len() < 28 * RATE as usize).to_string()),
    ];
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend(format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    body.extend(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .bytes(),
    );
    body.extend(wave(sound));
    body.extend(format!("\r\n--{BOUNDARY}--\r\n").bytes());
    let headers = format!("Content-Type: multipart/form-data; boundary={BOUNDARY}\r\n");
    let question = Ask {
        method: "POST",
        port: Some(port),
        headers: &headers,
        body: &body,
        patience: PATIENCE,
        ..Ask::get(AGENT, "127.0.0.1", "/inference")
    };
    let (status, answer) = web::ask(&question).ok()?;
    let all = JsonObject::Parse(&HSTRING::from(answer)).ok().filter(|_| status == 200)?;
    all.GetNamedString(&HSTRING::from("text")).ok().map(|text| text.to_string_lossy())
}

/// How much of its 30 seconds the program looks at. 0 is all of it; 50 are a second.
/// Less is a lot faster without a graphics card, but with too little it says things
/// twice.
fn room(samples: usize) -> usize {
    let seconds = samples as f32 / RATE as f32;
    let needed = ((seconds + 2.0) * 50.0) as usize;
    if needed > 1400 { 0 } else { needed.next_multiple_of(64).max(512) }
}

/// One channel with 16 bits, as in a WAV file.
fn wave(sound: &[f32]) -> Vec<u8> {
    let size = sound.len() as u32 * 2;
    let mut all = Vec::with_capacity(44 + size as usize);
    all.extend(b"RIFF");
    all.extend((36 + size).to_le_bytes());
    all.extend(b"WAVEfmt ");
    all.extend(16u32.to_le_bytes());
    all.extend([1u16, 1].map(u16::to_le_bytes).concat());
    all.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
    all.extend([2u16, 16].map(u16::to_le_bytes).concat());
    all.extend(b"data");
    all.extend(size.to_le_bytes());
    all.extend(sound.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    all
}

fn loud(sound: &[f32]) -> f32 {
    (sound.iter().map(|x| x * x).sum::<f32>() / sound.len().max(1) as f32).sqrt()
}

/// How loud a voice is, 0 to 1, as people feel it.
pub fn loudness(sound: &[f32]) -> f32 {
    ((20.0 * (loud(sound) + 1e-6).log10() + 54.0) / 36.0).clamp(0.0, 1.0)
}

/// The part in which someone speaks, with a little around it. None if nobody does,
/// because the program hears words in silence too.
pub fn spoken(sound: &[f32]) -> Option<&[f32]> {
    const STEP: usize = RATE as usize / 50;
    let loud: Vec<f32> = sound.chunks(STEP).map(loud).collect();
    let mut sorted = loud.clone();
    sorted.sort_by(f32::total_cmp);
    let quiet = *sorted.get(sorted.len() / 10)?;
    let least = (quiet * 3.0).clamp(0.0015, 0.008);
    // A click is shorter than this.
    let speaks = |part: &[f32]| part.iter().all(|l| *l > least);
    let first = loud.windows(5).position(speaks)?;
    let last = loud.windows(5).rposition(speaks)?;
    Some(&sound[first.saturating_sub(12) * STEP..((last + 5 + 15) * STEP).min(sound.len())])
}

/// Sentences that the program has learned from the end of films, and writes when it
/// hears nothing.
const JUNK: [&str; 3] = ["نانسي قنقر", "اشتركوا في القناة", "Subtitles by"];

/// The text on one line, without remarks such as "[music]".
fn tidy(text: &str) -> String {
    let (mut out, mut depth) = (String::new(), 0);
    for c in text.chars() {
        match c {
            '[' | '(' | '♪' if c != '♪' => depth += 1,
            ']' | ')' => depth = (depth - 1).max(0),
            '♪' => {}
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if JUNK.iter().any(|junk| out.contains(junk)) || !out.chars().any(char::is_alphanumeric) {
        return String::new();
    }
    out
}

/// The language to listen again in, if this was taken for one that is not spoken
/// here.
fn mistaken(text: &str) -> Option<&'static str> {
    // Persian, Urdu and others use these, Arabic does not.
    let others = |c: char| "پچژگکیٹڈڑںےہھۀەۆێڕڵ".contains(c);
    let arabic = |c: char| matches!(c, '\u{0600}'..='\u{06FF}');
    let (mut from_arabic, mut from_other, mut latin, mut all) = (0, 0, 0, 0);
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        all += 1;
        from_arabic += arabic(c) as u32;
        from_other += others(c) as u32;
        latin += c.is_ascii() as u32;
    }
    if from_other > 0 && from_arabic >= latin {
        return Some("ar");
    }
    // Letters of neither language, more than in a name.
    let strange = all - from_arabic - latin;
    (strange * 12 > all).then_some(if latin > 0 { "en" } else { "ar" })
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

/// Is the key for speaking still down?
pub fn is_held(key: VoiceKey) -> bool {
    let key = match key {
        VoiceKey::AltW => VK_W,
        VoiceKey::F9 => VK_F9,
        VoiceKey::Off => return false,
    };
    is_down(key)
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

fn press(key: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wVk: key, wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn send(keys: &[INPUT]) {
    unsafe {
        SendInput(keys, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Alt on its own opens the menu of a window. It is not on its own any more after a
/// key that means nothing.
pub fn calm_alt() {
    const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    send(&[press(NOTHING, 0, KEYBD_EVENT_FLAGS(0)), press(NOTHING, 0, KEYEVENTF_KEYUP)]);
}

/// Type this text where the cursor is.
pub fn write(text: &str) {
    // With one of these keys down, letters would be commands.
    let until = Instant::now() + Duration::from_millis(1500);
    while [VK_MENU, VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN].into_iter().any(is_down) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    for some in units.chunks(20) {
        let keys: Vec<INPUT> = some
            .iter()
            .flat_map(|unit| [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP].map(|flags| press(VIRTUAL_KEY(0), *unit, flags)))
            .collect();
        send(&keys);
        // Some programs lose letters that come all at once.
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(seconds: f32, loud: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| (i as f32 * 300.0 * TAU / RATE as f32).sin() * loud).collect()
    }

    #[test]
    fn only_the_speech_is_looked_at() {
        let quiet = tone(1.0, 0.0004);
        assert!(spoken(&quiet).is_none());
        assert!(spoken(&[]).is_none());
        let click = [quiet.clone(), tone(0.03, 0.5), quiet.clone()].concat();
        assert!(spoken(&click).is_none(), "a click");
        let speech = [quiet.clone(), tone(1.0, 0.05), tone(0.4, 0.0004), tone(0.6, 0.03), quiet.clone(), quiet].concat();
        let seconds = spoken(&speech).unwrap().len() as f32 / RATE as f32;
        assert!((2.3..2.8).contains(&seconds), "{seconds}");
        // Someone who speaks all the time, and a microphone that is not loud.
        assert_eq!(spoken(&tone(2.0, 0.2)).unwrap().len(), 2 * RATE as usize);
        assert!(spoken(&[tone(0.5, 0.0002), tone(1.0, 0.006)].concat()).is_some());
    }

    #[test]
    fn remarks_are_not_written() {
        assert_eq!(tidy(" [BLANK_AUDIO]\n"), "");
        assert_eq!(tidy("(موسيقى) أهلًا\n وسهلًا "), "أهلًا وسهلًا");
        assert_eq!(tidy("♪ ♪ ..."), "");
        assert_eq!(tidy(" Open the door.\n Close it (quietly)."), "Open the door. Close it .");
        assert_eq!(tidy("ترجمة نانسي قنقر"), "");
        assert_eq!(tidy("a) one"), "a one");
    }

    #[test]
    fn only_two_languages_are_spoken() {
        for text in ["Open the window please", "افتح الشباك لو سمحت", "ابعت لي ال email بتاعك", "A café in Cairo, please", "123", ""] {
            assert_eq!(mistaken(text), None, "{text}");
        }
        for text in ["پنجره را باز کن", "کھڑکی کھولو", "Откройте окно", "창문을 열어"] {
            assert_eq!(mistaken(text), Some("ar"), "{text}");
        }
        assert_eq!(mistaken("Öffne bitte die Tür für Käthe"), Some("en"));
    }

    #[test]
    fn a_wave_file_is_complete() {
        let all = wave(&[0.0, 1.0, -1.0, 2.0]);
        assert_eq!((all.len(), &all[..4], &all[8..16]), (52, &b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(u32::from_le_bytes(all[4..8].try_into().unwrap()) as usize, all.len() - 8);
        assert_eq!(u32::from_le_bytes(all[24..28].try_into().unwrap()), RATE);
        assert_eq!(all[44..], [0, 0, 0xFF, 0x7F, 0x01, 0x80, 0xFF, 0x7F]);
        assert_eq!((room(RATE as usize), room(20 * RATE as usize), room(29 * RATE as usize)), (512, 1152, 0));
    }

    /// Plays the part of the program that understands speech.
    fn answer(answers: Vec<&'static str>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = std::thread::spawn(move || {
            answers.into_iter().map(|text| {
                let (mut stream, _) = listener.accept().unwrap();
                let (mut all, mut buf) = (Vec::new(), [0u8; 8192]);
                let end = format!("--{BOUNDARY}--\r\n").into_bytes();
                while !all.ends_with(&end) {
                    let n = stream.read(&mut buf).unwrap();
                    assert!(n > 0);
                    all.extend_from_slice(&buf[..n]);
                }
                let body = format!("{{\"text\":\" {text}\\n\"}}");
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                String::from_utf8_lossy(&all).into_owned()
            }).collect()
        });
        (port, asked)
    }

    #[test]
    #[ignore = "opens a small window for a moment and types into it"]
    fn live_typing() {
        use windows::core::w;
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, SetFocus, LASTINPUTINFO};
        use windows::Win32::UI::WindowsAndMessaging::*;
        let text = "Hello, it's 3 o'clock. افتح الشباك، من فضلك! 😀 ";
        unsafe {
            // Not while someone types.
            let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
            for _ in 0..200 {
                let _ = GetLastInputInfo(&mut last);
                if windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(last.dwTime) > 2500 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let style = WS_POPUP | WS_VISIBLE | WS_BORDER;
            let field = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, w!("EDIT"), None, style, 20, 20, 420, 26, None, None, None, None).unwrap();
            let _ = SetForegroundWindow(field);
            let _ = SetFocus(Some(field));
            let pump = |ms: u64| {
                let until = Instant::now() + Duration::from_millis(ms);
                let mut msg = MSG::default();
                while Instant::now() < until {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            pump(120);
            let ours = GetForegroundWindow() == field;
            if ours {
                write(text);
                pump(200);
            }
            let mut buf = [0u16; 200];
            let n = GetWindowTextW(field, &mut buf) as usize;
            let _ = DestroyWindow(field);
            assert!(ours, "the window did not get the keyboard");
            assert_eq!(String::from_utf16_lossy(&buf[..n]), text);
        }
    }

    #[test]
    #[ignore = "needs the internet, 592 MB and sound files"]
    fn live_voice() {
        crate::system::com_init();
        let start = Instant::now();
        assert!(install(&AtomicBool::new(false), |percent| {
            if percent % 10 == 0 {
                println!("{percent}% after {:.0} s", start.elapsed().as_secs_f32());
            }
        }) == Ok(()));
        assert!(is_ready());
        let start = Instant::now();
        let mut engine = Engine::start(std::env::var_os("VOICE_PLAIN").is_none()).unwrap();
        assert!(answers(engine.port, || true));
        println!("ready after {:.1} s, graphics {}", start.elapsed().as_secs_f32(), engine.uses_graphics());
        let Some(folder) = std::env::var_os("VOICE_SOUNDS") else { return };
        let mut files: Vec<PathBuf> = std::fs::read_dir(folder).unwrap().flatten().map(|f| f.path()).collect();
        files.sort();
        for file in files {
            let bytes = std::fs::read(&file).unwrap();
            let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
            let sound: Vec<f32> = bytes[data..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
            let start = Instant::now();
            let words = spoken(&sound).map(|part| engine.words(part));
            println!("{}: {:.1} s of sound, {:?} after {:.1} s", file.file_name().unwrap().to_string_lossy(), sound.len() as f32 / RATE as f32, words, start.elapsed().as_secs_f32());
        }
    }

    #[test]
    fn a_third_language_is_heard_again_as_arabic() {
        let (port, asked) = answer(vec!["پنجره را باز کن", "افتح الشباك"]);
        assert_eq!(understand(port, &tone(0.2, 0.1), false).unwrap(), "افتح الشباك");
        let asked = asked.join().unwrap();
        assert!(asked[0].starts_with("POST /inference HTTP/1.1\r\n"));
        assert!(asked[0].contains("name=\"language\"\r\n\r\nauto\r\n") && asked[1].contains("name=\"language\"\r\n\r\nar\r\n"));
        assert!(asked[0].contains("filename=\"voice.wav\"") && asked[0].contains("RIFF") && !asked[0].contains("translate"));
        let (port, asked) = answer(vec!["Close the door."]);
        assert_eq!(understand(port, &tone(0.2, 0.1), true).unwrap(), "Close the door.");
        assert_eq!(asked.join().unwrap().len(), 1);
    }
}
