// Says the answers of the island aloud, in Egyptian Arabic and in English. The voice
// is made on this computer by the free program audio.cpp, so nothing leaves it.

use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::clips;
use crate::mind::quoted;
use crate::settings::Speaker;
use crate::voice::{self, Part, Server, Trouble};
use crate::web;

// ---------------------------------------------------------------------------
// The files
// ---------------------------------------------------------------------------

const RUNNER: Part = Part {
    host: "github.com",
    path: "/0xShug0/audio.cpp/releases/download/v0.9.9/audio-v0.9.9-bin-windows-x64-vulkan-portable.zip",
    name: "engine.zip",
    size: 59_411_087,
    sum: "99e8a05111441e504b9c3df7a4f8c4a3d79abc3fd2c4ea14e50d09e11718295f",
};
const PROGRAM: &str = "audiocpp_server.exe";

/// VoiceTut by Mohammed Aly (Apache 2.0). It was made from OmniVoice, which may not be
/// sold (CC BY-NC).
const MODEL: Part = Part {
    host: "huggingface.co",
    path: "/mohammedaly22/VoiceTut-TTS-GGUF/resolve/615457bb2e9043f468e012c159146b28fa8f5959/voicetut-tts-q8_0.gguf",
    name: "voicetut-tts-q8_0.gguf",
    size: 1_350_264_224,
    sum: "995a1fc8973cf376b490231aa107bd22ab1f5da003e89d11ada48f6d5058f67a",
};

/// A few seconds of someone whose voice the model takes on, and what is said there.
const MAN: (Part, &str) = (
    Part {
        host: "huggingface.co",
        path: "/mohammedaly22/VoiceTut-TTS/resolve/b36bdf4416864d84f47ca77ce3decf34f6ab16cc/reference_speakers/mohammed.wav",
        name: "man.wav",
        size: 374_830,
        sum: "eb34272def6285cd7ed6cb112af39a7146f0cacf366a5e8bf9ae5c406d986f9b",
    },
    "أنا كنت رايح البيت بعد ما خلصت شغل، بس اكتشفت ان كان عندي meeting مهم بخصوص ال budget بس نسيته خالص",
);
const WOMAN: (Part, &str) = (
    Part {
        host: "huggingface.co",
        path: "/mohammedaly22/VoiceTut-TTS/resolve/b36bdf4416864d84f47ca77ce3decf34f6ab16cc/reference_speakers/mariam.wav",
        name: "woman.wav",
        size: 276_524,
        sum: "5a9ec6dd9374dccad1504552b625416b751f1f9b642415ce0d661e323e0e501f",
    },
    "ال meeting بكرة الصبح بدري، ف ياريت تلبس الحتة اللي ع الحبل الله يباركلك عشان ناخد ال deal ده.",
);

const PARTS: [&Part; 3] = [&MODEL, &MAN.0, &WOMAN.0];
/// What all files need together.
const ALL: u64 = RUNNER.size + MODEL.size + MAN.0.size + WOMAN.0.size;
pub const GIGABYTES: f64 = ALL as f64 / (1u64 << 30) as f64;

fn dir() -> PathBuf {
    clips::default_dir().with_file_name("speech")
}

/// Everything is there.
pub fn is_ready() -> bool {
    dir().join("engine").join(PROGRAM).is_file() && PARTS.iter().all(|p| voice::size(&dir().join(p.name)) == p.size)
}

/// Fetch what is missing. `told` hears how much is there, in percent.
pub fn install(stop: &AtomicBool, told: impl FnMut(u32)) -> Result<(), Trouble> {
    // One that was stopped may need a moment to end.
    static ONLY_ONE: Mutex<()> = Mutex::new(());
    let _only = ONLY_ONE.lock();
    voice::install_program(&dir(), &RUNNER, PROGRAM, &PARTS, stop, told)
}

// ---------------------------------------------------------------------------
// The program
// ---------------------------------------------------------------------------

/// How long it may take until the model is loaded, and then for an answer in seconds.
const START: Duration = Duration::from_secs(40);
const PATIENCE: i32 = 60;

/// The program that makes the voice. It is kept for a while, because it takes a moment
/// to start.
pub struct Engine(Server);

impl Engine {
    pub fn start() -> Option<Engine> {
        let mut program = Command::new(voice::together(&dir().join("engine").join(PROGRAM)));
        program.arg("--model").arg(dir().join(MODEL.name)).args(OPTIONS);
        let (server, mut told) = Server::start(&mut program)?;
        std::thread::spawn(move || {
            let mut line = [0; 4096];
            while told.read(&mut line).is_ok_and(|n| n > 0) {}
        });
        Some(Engine(server))
    }

    pub fn is_running(&mut self) -> bool {
        self.0.is_running()
    }

    /// The sound of this text as the content of a WAV file.
    pub fn say(&mut self, text: &str, arabic: bool, speaker: Speaker) -> Option<Vec<u8>> {
        let port = self.0.port;
        let until = Instant::now() + START;
        let ready = web::Ask { port: Some(port), patience: 2, ..web::Ask::get("nimbus", "127.0.0.1", "/health") };
        while !web::ask(&ready).is_ok_and(|(state, _)| state == 200) {
            if Instant::now() > until || !self.is_running() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let body = question(text, arabic, speaker);
        let headers = "Content-Type: application/json\r\n";
        let ask = web::Ask { method: "POST", port: Some(port), headers, body: body.as_bytes(), patience: PATIENCE, ..web::Ask::get("nimbus", "127.0.0.1", "/v1/audio/speech") };
        match web::bytes(&ask) {
            Ok((200, sound)) if sound.starts_with(b"RIFF") => Some(sound),
            _ => None,
        }
    }
}

const OPTIONS: [&str; 9] = ["--family", "omnivoice", "--model-id", "nimbus", "--task", "tts", "--backend", "vulkan", "--no-ui"];

fn question(text: &str, arabic: bool, speaker: Speaker) -> String {
    let (part, said) = if speaker == Speaker::Woman { &WOMAN } else { &MAN };
    let sample = dir().join(part.name).display().to_string();
    // The marks that keep a minus on the left side are not read.
    let text = text.replace('\u{200E}', "");
    // Digits are read well in English, and as nonsense in Arabic.
    let (language, text) = if arabic { ("arz", aloud(&text)) } else { ("en", text.replace('°', " degrees")) };
    format!(
        r#"{{"model":"nimbus","input":{},"language":"{language}","voice_ref":{},"reference_text":{},"response_format":"wav"}}"#,
        quoted(&text),
        quoted(&sample),
        quoted(said),
    )
}

// ---------------------------------------------------------------------------
// Numbers as they are spoken
// ---------------------------------------------------------------------------

pub fn is_arabic(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{0621}'..='\u{064A}'))
}

/// The text with its numbers and signs in Egyptian words.
fn aloud(text: &str) -> String {
    // Arabic digits are other letters for the same thing.
    let text: Vec<char> = text.chars().map(|c| match c {
        '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
        '٫' => '.',
        '٬' => ',',
        '٪' => '%',
        c => c,
    }).collect();
    let mut out = String::new();
    let mut i = 0;
    let digits = |from: usize| text[from.min(text.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
    let number = |from: usize, n: usize| text[from..from + n].iter().collect::<String>().parse::<u64>().ok();
    while i < text.len() {
        let c = text[i];
        let long = digits(i);
        // "MP3" and "iPhone15" are names.
        let named = i > 0 && text[i - 1].is_ascii_alphabetic();
        if long == 0 || named {
            match c {
                '%' => out.push_str(" في المية"),
                '°' => out.push_str(" درجة"),
                '=' => out.push_str(" يساوي "),
                '×' => out.push_str(" في "),
                '+' => out.push_str(" زائد "),
                '-' | '−' if digits(i + 1) > 0 && (i == 0 || text[i - 1] == ' ') => out.push_str("سالب "),
                c => out.push(c),
            }
            i += 1;
            continue;
        }
        let mut end = i + long;
        let mut whole: String = text[i..end].iter().collect();
        // "12,500" is one number.
        while text.get(end) == Some(&',') && digits(end + 1) == 3 {
            whole.extend(&text[end + 1..end + 4]);
            end += 4;
        }
        let after = digits(end + 1);
        match (text.get(end), whole.parse::<u64>()) {
            (Some(':'), Ok(hour)) if after == 2 && hour < 25 => {
                out.push_str(&time(hour, number(end + 1, 2).unwrap_or(0)));
                end += 3;
            }
            (Some('.'), Ok(n)) if after > 0 => {
                out.push_str(&words(n));
                match number(end + 1, after) {
                    Some(5) if after == 1 => out.push_str(" ونص"),
                    Some(part) => out.push_str(&format!(" فاصلة {}", words(part))),
                    None => {}
                }
                end += 1 + after;
            }
            (_, Ok(n)) if whole.len() <= 12 && !(whole.starts_with('0') && whole.len() > 1) => out.push_str(&words(n)),
            // The number of a telephone.
            _ => {
                let each: Vec<String> = whole.bytes().map(|b| words((b - b'0') as u64)).collect();
                out.push_str(&each.join(" "));
            }
        }
        i = end;
    }
    out
}

const SMALL: [&str; 20] = [
    "صفر", "واحد", "اتنين", "تلاتة", "أربعة", "خمسة", "ستة", "سبعة", "تمانية", "تسعة", "عشرة", "حداشر", "اتناشر", "تلتاشر",
    "أربعتاشر", "خمستاشر", "ستاشر", "سبعتاشر", "تمنتاشر", "تسعتاشر",
];
const TENS: [&str; 8] = ["عشرين", "تلاتين", "أربعين", "خمسين", "ستين", "سبعين", "تمانين", "تسعين"];
const HUNDREDS: [&str; 9] = ["مية", "ميتين", "تلتمية", "ربعمية", "خمسمية", "ستمية", "سبعمية", "تمنمية", "تسعمية"];
const FEW: [&str; 8] = ["تلات", "أربع", "خمس", "ست", "سبع", "تمن", "تسع", "عشر"];

fn words(n: u64) -> String {
    let large = |one: u64, name: &str, two: &str, few: &str| {
        let count = n / one;
        let head = match count {
            1 => name.to_string(),
            2 => two.to_string(),
            3..=10 => format!("{} {few}", if one == 1000 { FEW[count as usize - 3].to_string() } else { words(count) }),
            _ => format!("{} {name}", words(count)),
        };
        joined(head, n % one)
    };
    match n {
        0..=19 => SMALL[n as usize].to_string(),
        20..=99 if n.is_multiple_of(10) => TENS[n as usize / 10 - 2].to_string(),
        20..=99 => format!("{} و{}", SMALL[n as usize % 10], TENS[n as usize / 10 - 2]),
        100..=999 => joined(HUNDREDS[n as usize / 100 - 1].to_string(), n % 100),
        1000..=999_999 => large(1000, "ألف", "ألفين", "تلاف"),
        1_000_000..=999_999_999 => large(1_000_000, "مليون", "اتنين مليون", "مليون"),
        _ => large(1_000_000_000, "مليار", "اتنين مليار", "مليار"),
    }
}

/// "مية وخمسة", but "مية خمسة وعشرين": the "and" stands before the last word.
fn joined(head: String, rest: u64) -> String {
    match rest {
        0 => head,
        rest => {
            let rest = words(rest);
            let and = if rest.contains(' ') { "" } else { "و" };
            format!("{head} {and}{rest}")
        }
    }
}

/// "7:45" is "تمانية إلا ربع".
fn time(hour: u64, minute: u64) -> String {
    let hour = match hour {
        0 => 12,
        1..=12 => hour,
        _ => hour - 12,
    };
    let name = |hour: u64| if hour == 1 { "واحدة".to_string() } else { words(hour) };
    let (this, next) = (name(hour), name(hour % 12 + 1));
    match minute {
        0 => this,
        15 => format!("{this} وربع"),
        20 => format!("{this} وتلت"),
        25 => format!("{this} ونص إلا خمسة"),
        30 => format!("{this} ونص"),
        35 => format!("{this} ونص وخمسة"),
        40 => format!("{next} إلا تلت"),
        45 => format!("{next} إلا ربع"),
        50 => format!("{next} إلا عشرة"),
        55 => format!("{next} إلا خمسة"),
        5 | 10 => format!("{this} و{}", words(minute)),
        _ => format!("{this} و{} دقيقة", words(minute)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_egyptian_words() {
        for (text, expected) in [
            ("5×7=35", "خمسة في سبعة يساوي خمسة وتلاتين"),
            ("الناتج 35", "الناتج خمسة وتلاتين"),
            ("سنة 1969", "سنة ألف تسعمية تسعة وستين"),
            ("في 2026", "في ألفين ستة وعشرين"),
            ("105 كيلو", "مية وخمسة كيلو"),
            ("120 و 3000", "مية وعشرين و تلات تلاف"),
            ("12,500 جنيه", "اتناشر ألف وخمسمية جنيه"),
            ("حوالي 110 مليون", "حوالي مية وعشرة مليون"),
            ("٣٫٥ كيلو", "تلاتة ونص كيلو"),
            ("9.81 متر", "تسعة فاصلة واحد وتمانين متر"),
            ("20% خصم", "عشرين في المية خصم"),
            ("الجو -4°", "الجو سالب أربعة درجة"),
            ("الساعة 7:45", "الساعة تمانية إلا ربع"),
            ("الساعة 12:40", "الساعة واحدة إلا تلت"),
            ("الساعة 22:16", "الساعة عشرة وستاشر دقيقة"),
            ("رقم 0100", "رقم صفر واحد صفر صفر"),
            ("شغل MP3 بسرعة", "شغل MP3 بسرعة"),
        ] {
            assert_eq!(aloud(text), expected, "{text}");
        }
    }

    #[test]
    fn a_question_is_valid_json() {
        use windows::Data::Json::JsonObject;
        let body = question("قال \"أهلا\"\n5", true, Speaker::Woman);
        let body = JsonObject::Parse(&windows::core::HSTRING::from(body)).unwrap();
        assert_eq!(web::string(&body, "input"), "قال \"أهلا\"\nخمسة");
        assert_eq!((web::string(&body, "language"), web::string(&body, "reference_text")), ("arz".into(), WOMAN.1.into()));
        assert!(web::string(&body, "voice_ref").ends_with("woman.wav"));
        assert!(question("Paris", false, Speaker::Man).contains(r#""language":"en""#));
        assert!(question("أسوان، \u{200E}-4°\u{200E}", true, Speaker::Man).contains("سالب أربعة درجة"));
    }

    /// Fetches what is missing for real and writes what it says to `SPEECH_OUT`, with the
    /// files in the folder of the island.
    #[test]
    #[ignore]
    fn live_speech() {
        crate::system::com_init();
        let out = PathBuf::from(std::env::var("SPEECH_OUT").unwrap());
        install(&AtomicBool::new(false), |percent| println!("{percent} %")).unwrap();
        assert!(is_ready());
        let mut engine = Engine::start().unwrap();
        for (i, text) in ["hello", "عاصمة فرنسا باريس، وفيها حوالي 2 مليون واحد.", "عندك meeting بكرة الساعة 7:45 الصبح.", "The capital of France is Paris.", "Cairo, 17°"].iter().enumerate() {
            for speaker in [Speaker::Man, Speaker::Woman] {
                let start = Instant::now();
                let sound = engine.say(text, is_arabic(text), speaker).unwrap();
                println!("{text}: {} ms, {} bytes", start.elapsed().as_millis(), sound.len());
                std::fs::write(out.join(format!("{i}-{speaker:?}.wav")), sound).unwrap();
            }
        }
    }
}
