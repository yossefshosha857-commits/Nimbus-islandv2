// What someone wants who speaks to the island: "Hey Nimbus, open Brave". Only the
// words are looked at here, in English and in Arabic as it is spoken in Egypt. No
// other program and no service is asked. What is done then is in obey.rs.
//
// All words are compared the way `search::fold` writes them.

use crate::app::Panel;
use crate::search::fold;
use crate::system::Front;

#[derive(Clone, PartialEq, Debug)]
pub enum Order {
    /// Open an app or a website that is called like this.
    Open(String),
    /// Close its windows.
    Close(String),
    Show(Panel),
    Play,
    Pause,
    Next,
    Previous,
    /// The same song again and again.
    Repeat(bool),
    Volume(Level),
    Mute(bool),
    Light(Level),
    /// Switch the microphone on or off.
    Mic(bool),
    /// Let everything sound there.
    Output(String),
    Lock,
    Screenshot,
    Time,
    Weather,
    Prayer,
    /// Count down so many minutes, or stop that.
    Timer(u32),
    TimerOff,
    /// Tell this again in so many seconds.
    Remind(u64, String),
    /// Something to remember, but no word about when.
    RemindWhen,
    Task(String),
    /// Type this where the cursor is.
    Write(String),
    /// Write to this person. The text may be missing, then only the chat opens.
    Message(String, String),
    /// The number that was copied belongs to this person.
    Number(String),
    /// Look for this there.
    Search(String, Place),
    /// Open the channel of someone on YouTube.
    Channel(String),
    /// Play this: an app, or else a song with this name.
    Song(String),
    /// Something that is done with keys, or with the window in front.
    Press(&'static Act),
    /// Switch the notifications off, or on again.
    Quiet(bool),
    /// Tell what the day brings.
    Morning,
    /// Do this with the text that is selected.
    Selected(Edit),
    /// What fills the disk.
    Disk,
    /// Which program slows the computer.
    Busy,
    /// Keep this in the quick note.
    Note(String),
    /// This is asked about what is on the screen.
    Screen(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Edit {
    /// Into Arabic, or into English. Nobody has to say which.
    Translate(Option<bool>),
    Shorten,
    Correct,
}

/// Where to look for something.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// On the site in front, if it is one that can be searched.
    Here,
    Google,
    YouTube,
    Spotify,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    /// From 0 to 1.
    To(f32),
    Up,
    Down,
}

// ---------------------------------------------------------------------------
// Words
// ---------------------------------------------------------------------------

struct Word<'a> {
    /// As it was written, and as it is compared.
    raw: &'a str,
    plain: String,
}

impl Word<'_> {
    fn is(&self, words: &[&str]) -> bool {
        words.contains(&self.plain.as_str())
    }

    fn does(&self, what: Verb) -> bool {
        self.is(what.0) || what.1.iter().any(|root| is_form_of(&self.plain, root))
    }
}

/// English words, and the roots of Arabic ones.
#[derive(Clone, Copy)]
struct Verb(&'static [&'static str], &'static [&'static str]);

const OPEN: Verb = Verb(&["open", "launch", "start", "run", "show"], &["فتح", "شغل", "وريني"]);
const ENTER: Verb = Verb(&["go", "goto", "enter"], &["دخل", "خش", "روح"]);
const SEND: Verb = Verb(&["send", "text", "message"], &["بعت", "رسل"]);
const PLAY: Verb = Verb(&["play", "resume", "continue"], &["شغل", "كمل"]);
/// In Egypt the first letter of "قفل" and the second of "وقف" are hardly heard.
const HALT: Verb = Verb(&["pause", "stop", "cancel", "قف", "تقف", "واف", "وافلي"], &["وقف", "بطل", "لغي", "ايقاف"]);
const CLOSE: Verb = Verb(&["close", "off", "disable", "mute", "افل", "ايفل"], &["قفل", "طفي", "كتم", "سكت"]);
const HUSH: Verb = Verb(&["mute", "silence", "off", "افل", "ايفل"], &["كتم", "سكت", "قفل", "طفي"]);
/// Those that let something else come to an end too.
const END: Verb = Verb(&["close", "off", "end", "افل", "ايفل"], &["قفل", "طفي"]);
const HEAR: Verb = Verb(&["unmute", "on", "enable"], &["فتح", "شغل", "رجع"]);
const UP: Verb = Verb(&["up", "raise", "louder", "higher", "increase", "brighter", "more"], &["علي", "زود", "رفع", "كبر"]);
const DOWN: Verb =
    Verb(&["down", "lower", "quieter", "decrease", "reduce", "dim", "less"], &["وطي", "قلل", "خفض", "نزل", "هدي"]);
const REMIND: Verb = Verb(&["remind", "reminder"], &["فكرني", "ذكرني", "زكرني", "دكرني", "نبهني"]);
const ADD: Verb = Verb(&["add", "note"], &["ضيف", "ضف", "سجل", "كتب"]);
const FIND: Verb = Verb(&["search", "google", "find"], &["بحث", "دور", "سيرش"]);
const LOCK: Verb = Verb(&["lock"], &["قفل"]);
/// "Right" sounds the same.
const WRITE: Verb = Verb(&["write", "right", "type"], &["كتب"]);
const SHUT: Verb = Verb(&["close", "quit", "exit", "افل", "ايفل"], &["قفل"]);

/// "تفتح", "افتحلي" and "افتحي" are all forms of "فتح".
fn is_form_of(word: &str, root: &str) -> bool {
    const BEFORE: [&str; 4] = ["", "ا", "ت", "ي"];
    const AFTER: [&str; 13] = ["", "ي", "لي", "ليا", "ها", "ه", "هالي", "هولي", "لنا", "له", "لها", "لهم", "ليه"];
    let Some(at) = word.find(root) else { return false };
    BEFORE.contains(&&word[..at]) && AFTER.contains(&&word[at + root.len()..])
}

fn plain(text: &str) -> String {
    text.chars().filter_map(fold).collect()
}

fn words(text: &str) -> Vec<Word<'_>> {
    let mut all = Vec::new();
    for raw in text.split_whitespace() {
        let raw = raw.trim_matches(|c: char| !c.is_alphanumeric());
        let whole = plain(raw);
        // "ونص" and "وعشرين" are two words.
        if let Some(rest) = raw.strip_prefix('و').filter(|rest| is_measure(&plain(rest))) {
            all.push(Word { raw: "", plain: "و".to_string() });
            all.push(Word { raw: rest, plain: plain(rest) });
        } else if !whole.is_empty() {
            all.push(Word { raw, plain: whole });
        }
    }
    all
}

/// Said to be polite, or to begin with something.
const POLITE: [&str; 48] = [
    "معلش", "بقولك", "يعني", "بص", "اسمع", "خالص", "حالا", "بس", "يا", "نمبس", "nimbus",
    "please", "can", "could", "would", "will", "you", "i", "want", "to", "just", "now", "and", "me", "for", "ok", "ممكن",
    "عايزك", "عاوزك", "عايز", "عاوز", "لو", "سمحت", "من", "فضلك", "يلا", "طب", "طيب", "انك", "ان", "ليا", "لي", "بقي",
    "دلوقتي", "كده", "شكرا", "thanks", "ياريت",
];
/// Those that also mean something at the end of a sentence.
const NOT_LAST: [&str; 6] = ["to", "you", "me", "من", "can", "will"];

fn without_courtesy<'a, 'b>(mut w: &'b [Word<'a>]) -> &'b [Word<'a>] {
    while let [first, rest @ ..] = w {
        if !first.is(&POLITE) {
            break;
        }
        w = rest;
    }
    while let [rest @ .., last] = w {
        if !last.is(&POLITE) || last.is(&NOT_LAST) {
            break;
        }
        w = rest;
    }
    w
}

// ---------------------------------------------------------------------------
// How a word sounds
// ---------------------------------------------------------------------------

/// The consonants of a word, written the same way for Latin and Arabic letters.
/// "Brave" and "بريف" are both "brf".
pub fn sounds(word: &str) -> String {
    let letters: Vec<char> = word.chars().filter_map(fold).collect();
    let mut out = String::new();
    let mut before = "";
    let mut i = 0;
    while i < letters.len() {
        let next = letters.get(i + 1).copied().unwrap_or(' ');
        let (sound, long) = match (letters[i], next) {
            ('c', 'h') if matches!(letters.get(i + 2), Some('r' | 'l')) => ("k", 2),
            ('c' | 's', 'h') | ('ت', 'ش') => ("S", 2),
            ('p', 'h') => ("f", 2),
            ('t', 'h') => ("t", 2),
            ('c', 'k') => ("k", 2),
            ('c', 'e' | 'i' | 'y') => ("s", 1),
            ('g', 'h') => ("", 2),
            ('b' | 'p' | 'ب' | 'پ', _) => ("b", 1),
            ('f' | 'v' | 'ف' | 'ڤ', _) => ("f", 1),
            ('c' | 'k' | 'q' | 'ك' | 'ق', _) => ("k", 1),
            ('g' | 'j' | 'ج' | 'غ' | 'چ', _) => ("g", 1),
            ('s' | 'z' | 'س' | 'ص' | 'ث' | 'ز' | 'ذ' | 'ظ', _) => ("s", 1),
            ('t' | 'ت' | 'ط', _) => ("t", 1),
            ('d' | 'د' | 'ض', _) => ("d", 1),
            ('l' | 'ل', _) => ("l", 1),
            ('m' | 'م', _) => ("m", 1),
            ('n' | 'ن', _) => ("n", 1),
            ('r' | 'ر', _) => ("r", 1),
            ('x', _) => ("ks", 1),
            ('ش', _) => ("S", 1),
            ('خ', _) => ("x", 1),
            ('ح', _) => ("H", 1),
            _ => ("", 1),
        };
        if letters[i].is_ascii_digit() {
            out.push(letters[i]);
        } else if sound != before {
            // Both letters in the middle of "Messenger" are one sound.
            out.push_str(sound);
        }
        before = sound;
        i += long;
    }
    // "Exc" in Excel is one sound.
    out.replace("kss", "ks")
}

/// How many sounds have to be changed, added or left out.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let changed = before + (x != y) as usize;
            before = row[j + 1];
            row[j + 1] = changed.min(before + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// How different two sentences sound, from 0 to 1. The language of the letters does
/// not matter.
pub fn difference(a: &str, b: &str) -> f32 {
    let [a, b] = [a, b].map(|text| text.split_whitespace().map(sounds).collect::<String>());
    let longer = a.chars().count().max(b.chars().count());
    if longer == 0 { 1.0 } else { distance(&a, &b) as f32 / longer as f32 }
}

// ---------------------------------------------------------------------------
// The name of the island
// ---------------------------------------------------------------------------

const GREETINGS: [&str; 24] = [
    "hey", "hi", "hay", "hei", "he", "hello", "ok", "okay", "هاي", "هاى", "هي", "يا", "اي", "اوكي", "الو", "اهلا", "هاا",
    "ازيك", "سلام", "مرحبا", "بقولك", "ازاي", "welcome", "ahlan",
];
const NAME: &str = "nmbs";

/// Someone has called the island.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Called<'a> {
    /// With a greeting and the right name, so it was certainly meant.
    pub sure: bool,
    /// What was said after that.
    pub rest: &'a str,
}

/// Was the island called? Then its name comes first, and before it only a greeting.
/// People and the program that listens have many ways to say it.
pub fn called(text: &str) -> Option<Called<'_>> {
    // The first words and where they end.
    let mut first: Vec<(String, usize)> = Vec::new();
    for raw in text.split_whitespace().take(4) {
        let end = raw.as_ptr() as usize - text.as_ptr() as usize + raw.len();
        let word = plain(raw.trim_matches(|c: char| !c.is_alphanumeric()));
        if !word.is_empty() {
            first.push((word, end));
        }
    }
    // "ازيك يا نمبس" has two of them.
    let from = first.iter().take(2).take_while(|(word, _)| GREETINGS.contains(&word.as_str())).count();
    let greeted = from > 0;
    // "هاينمبس" is one word, and "Nim bus" are two.
    for long in [1, 2] {
        let name: String = first.get(from..from + long)?.iter().map(|(word, _)| word.as_str()).collect();
        let greeted = greeted || ["هاي", "hey"].iter().any(|g| name.starts_with(g));
        let (heard, rest) = (sounds(&name), &text[first[from + long - 1].1..]);
        let exact = heard == NAME;
        // Something like it only counts after a greeting.
        if exact || (greeted && heard.starts_with('n') && heard.len() > 2 && distance(&heard, NAME) == 1) {
            return Some(Called { sure: exact && greeted, rest: rest.trim_start_matches(|c: char| !c.is_alphanumeric()) });
        }
    }
    None
}

/// The same where someone was speaking already: "… see you. Hey Nimbus, open Brave".
/// Only the whole name counts there.
pub fn called_later(text: &str) -> Option<Called<'_>> {
    let ends = text.match_indices(['.', '!', '?', ',', '؟', '،']);
    called(text).or_else(|| ends.filter_map(|(at, end)| called(&text[at + end.len()..])).find(|c| c.sure))
}

// ---------------------------------------------------------------------------
// Numbers and times
// ---------------------------------------------------------------------------

const NUMBERS: [(&str, u32); 82] = [
    ("zero", 0), ("one", 1), ("two", 2), ("three", 3), ("four", 4), ("five", 5), ("six", 6), ("seven", 7), ("eight", 8),
    ("nine", 9), ("ten", 10), ("eleven", 11), ("twelve", 12), ("thirteen", 13), ("fourteen", 14), ("fifteen", 15),
    ("sixteen", 16), ("seventeen", 17), ("eighteen", 18), ("nineteen", 19), ("twenty", 20), ("thirty", 30),
    ("forty", 40), ("fifty", 50), ("sixty", 60), ("seventy", 70), ("eighty", 80), ("ninety", 90), ("hundred", 100),
    ("صفر", 0), ("واحد", 1), ("واحده", 1), ("اتنين", 2), ("اثنين", 2), ("تلاته", 3), ("ثلاثه", 3), ("تلات", 3),
    ("ثلاث", 3), ("تلت", 3), ("اربعه", 4), ("اربع", 4), ("خمسه", 5), ("خمس", 5), ("سته", 6), ("ست", 6), ("سبعه", 7),
    ("سبع", 7), ("تمانيه", 8), ("ثمانيه", 8), ("تمن", 8), ("تمان", 8), ("ثماني", 8), ("تسعه", 9), ("تسع", 9),
    ("عشره", 10), ("عشر", 10), ("حداشر", 11), ("اتناشر", 12), ("تلتاشر", 13), ("تلاتاشر", 13), ("اربعتاشر", 14),
    ("خمستاشر", 15), ("خمسطاشر", 15), ("ستاشر", 16), ("سبعتاشر", 17), ("تمنتاشر", 18), ("تسعتاشر", 19), ("عشرين", 20),
    ("تلاتين", 30), ("ثلاثين", 30), ("اربعين", 40), ("خمسين", 50), ("ستين", 60), ("سبعين", 70), ("تمانين", 80),
    ("ثمانين", 80), ("تسعين", 90), ("ميه", 100), ("مايه", 100), ("مييه", 100), ("eleventh", 11), ("twelfth", 12),
];

const SECONDS: [&str; 5] = ["second", "seconds", "sec", "ثانيه", "ثواني"];
const MINUTES: [&str; 8] = ["minute", "minutes", "min", "mins", "دقيقه", "دقايق", "دقيقة", "دقاءق"];
const HOURS: [&str; 5] = ["hour", "hours", "ساعه", "ساعات", "الساعات"];
const DAYS: [&str; 5] = ["day", "days", "يوم", "ايام", "يومًا"];
/// Two of them are one word in Arabic.
const TWICE: [(&str, u64); 4] = [("ثانيتين", 2), ("دقيقتين", 120), ("ساعتين", 7200), ("يومين", 172_800)];

const HALF: [&str; 5] = ["half", "نص", "نصف", "النص", "النصف"];
const QUARTER: [&str; 3] = ["quarter", "ربع", "الربع"];
const THIRD: [&str; 3] = ["third", "تلت", "ثلث"];

const TOMORROW: [&str; 5] = ["tomorrow", "بكره", "بكرا", "غدا", "بكرة"];
const TODAY: [&str; 3] = ["today", "النهارده", "اليوم"];
const TONIGHT: [&str; 3] = ["tonight", "الليله", "الليلادي"];
const MORNING: [&str; 8] = ["am", "a.m", "morning", "الصبح", "صباحا", "الصباح", "الفجر", "صباح"];
const EVENING: [&str; 17] = [
    "pm", "p.m", "evening", "afternoon", "night", "tonight", "بالليل", "بليل", "ليلا", "مساء", "المسا", "المساء",
    "العصر", "الضهر", "الظهر", "المغرب", "الليله",
];

/// Something that a number may be followed by, or a number.
fn is_measure(plain: &str) -> bool {
    let lists: [&[&str]; 3] = [&HALF, &QUARTER, &THIRD];
    let part = lists.iter().any(|list| list.contains(&plain));
    part || number_of(plain).is_some() || unit(plain).is_some() || TWICE.iter().any(|(word, _)| *word == plain)
}

fn number_of(plain: &str) -> Option<u32> {
    let digits = plain.trim_end_matches('%');
    let written = || NUMBERS.iter().find(|(word, _)| *word == plain).map(|(_, n)| *n);
    digits.parse().ok().filter(|n| *n < 100_000).or_else(written)
}

/// How many seconds this is.
fn unit(plain: &str) -> Option<u64> {
    let units: [(&[&str], u64); 4] = [(&SECONDS, 1), (&MINUTES, 60), (&HOURS, 3600), (&DAYS, 86_400)];
    units.into_iter().find(|(words, _)| words.contains(&plain)).map(|(_, seconds)| seconds)
}

fn part_of(word: &Word) -> Option<f64> {
    match () {
        _ if word.is(&HALF) => Some(0.5),
        _ if word.is(&QUARTER) => Some(0.25),
        _ if word.is(&THIRD) => Some(1.0 / 3.0),
        _ => None,
    }
}

/// The number that begins here, and how many words it has: "twenty five", "خمسة
/// وعشرين".
fn number(w: &[Word]) -> Option<(u32, usize)> {
    let first = number_of(&w.first()?.plain)?;
    let second = |at: usize| w.get(at).and_then(|word| number_of(&word.plain));
    match (first, second(1)) {
        (20..=90, Some(ones @ 1..=9)) if first % 10 == 0 => return Some((first + ones, 2)),
        (1..=9, Some(100)) => return Some((first * 100, 2)),
        _ => {}
    }
    let joined = w.get(1).is_some_and(|word| word.is(&["و"]));
    match second(2).filter(|_| joined) {
        Some(tens @ (20 | 30 | 40 | 50 | 60 | 70 | 80 | 90)) if (1..=9).contains(&first) => Some((first + tens, 3)),
        _ => Some((first, 1)),
    }
}

/// The length of time that begins here in seconds, and how many words it has.
fn length(w: &[Word]) -> Option<(u64, usize)> {
    let first = w.first()?;
    let unit_at = |at: usize| w.get(at).and_then(|word| unit(&word.plain));
    let one = |at: usize| at + w.get(at).is_some_and(|word| word.is(&["a", "an", "of"])) as usize;
    if let Some((_, seconds)) = TWICE.iter().find(|(word, _)| *word == first.plain) {
        return Some(with_rest(w, *seconds, 3600, 1));
    }
    if let Some(part) = part_of(first) {
        let at = one(one(1));
        return unit_at(at).map(|unit| ((unit as f64 * part) as u64, at + 1));
    }
    if let Some((n, long)) = number(w) {
        let unit = unit_at(long)?;
        return Some(with_rest(w, n as u64 * unit, unit, long + 1));
    }
    let at = one(0);
    unit_at(at).map(|unit| with_rest(w, unit, unit, at + 1))
}

/// "… and a half", "… ونص", "… الا ربع" and "… and ten minutes".
fn with_rest(w: &[Word], seconds: u64, unit_is: u64, used: usize) -> (u64, usize) {
    let Some(join) = w.get(used) else { return (seconds, used) };
    let less = join.is(&["الا"]);
    if !less && !join.is(&["و", "and"]) {
        return (seconds, used);
    }
    let at = used + 1 + w.get(used + 1).is_some_and(|word| word.is(&["a"])) as usize;
    if let Some(part) = w.get(at).and_then(part_of) {
        // "Half" on its own is one of what came before, and else it is an hour.
        let alone = w.get(at + 1).and_then(|word| unit(&word.plain));
        let long = (alone.unwrap_or(unit_is) as f64 * part) as u64;
        let used = at + 1 + alone.is_some() as usize;
        return (if less { seconds.saturating_sub(long) } else { seconds + long }, used);
    }
    if let Some((n, long)) = w.get(at..).and_then(number) {
        if let Some(unit) = w.get(at + long).and_then(|word| unit(&word.plain)) {
            return (seconds + n as u64 * unit, at + long + 1);
        }
    }
    (seconds, used)
}

/// The time of day that begins here, in minutes, whether its hour is certain, and how
/// many words it has. "7", "7:30", "سبعة ونص", "half past seven".
fn time_of_day(w: &[Word]) -> Option<(u32, usize)> {
    let first = w.first()?;
    if let Some((h, m)) = first.plain.split_once([':', '.']) {
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        return (h < 24 && m < 60).then_some((h * 60 + m, 1));
    }
    if let (Some(part), Some(join)) = (part_of(first), w.get(1)) {
        if join.is(&["past", "to"]) {
            let (h, long) = number(&w[2..]).filter(|(h, _)| (1..13).contains(h))?;
            let part = (part * 60.0) as u32;
            let minutes = if join.is(&["to"]) { (h * 60 + 720 - part) % 720 } else { h * 60 + part };
            return Some((minutes, 2 + long));
        }
    }
    let h = number_of(&first.plain).filter(|h| *h < 24)?;
    let mut used = 1 + w.get(1).is_some_and(|word| word.is(&["oclock", "o'clock", "o’clock"])) as usize;
    let mut minutes = h * 60;
    match w.get(used) {
        Some(join) if join.is(&["و", "الا"]) => {
            let less = join.is(&["الا"]);
            let after = &w[used + 1..];
            let part = after.first().and_then(part_of).map(|part| ((part * 60.0) as u32, 1));
            if let Some((m, long)) = part.or_else(|| number(after)).filter(|(m, _)| *m < 60) {
                minutes = if less { (minutes + 720 - m) % 720 } else { minutes + m };
                used += 1 + long;
                used += w.get(used).is_some_and(|word| word.is(&MINUTES)) as usize;
            }
        }
        // "Seven thirty", but not "at seven two eggs".
        Some(_) => {
            if let Some((m, long)) = number(&w[used..]).filter(|(m, _)| (10..60).contains(m)) {
                if w.get(used + long).is_none_or(|word| unit(&word.plain).is_none()) {
                    minutes += m;
                    used += long;
                }
            }
        }
        None => {}
    }
    Some((minutes, used))
}

/// What the clock shows, in minutes and seconds.
pub type Clock = (u32, u32);

/// When something is to be told, in seconds from now. The words that say so are
/// crossed out in `used`.
fn moment(w: &[Word], used: &mut [bool], (now, second): Clock) -> Option<u64> {
    let mark = |used: &mut [bool], from: usize, long: usize| used[from..from + long].iter_mut().for_each(|u| *u = true);
    let mut days = None;
    let mut evening = None;
    for i in 0..w.len() {
        if w[i].is(&TOMORROW) {
            let after = i > 0 && w[i - 1].is(&["بعد"]);
            days = Some(1 + after as u64);
            mark(used, i - after as usize, 1 + after as usize);
        } else if w[i].is(&TODAY) || w[i].is(&TONIGHT) {
            days = days.or(Some(0));
            evening = w[i].is(&TONIGHT).then_some(true).or(evening);
            mark(used, i, 1);
        }
    }
    // "In twenty minutes", "بعد ساعة ونص".
    for i in 0..w.len() {
        if !used[i] && w[i].is(&["in", "after", "بعد", "كمان"]) {
            if let Some((seconds, long)) = length(&w[i + 1..]) {
                mark(used, i, long + 1);
                return Some(seconds.clamp(1, 366 * 86_400));
            }
        }
    }
    // "At seven", "الساعة سبعة ونص", "7 pm".
    let sun = |i: usize| w.get(i).and_then(|word| (word.is(&MORNING) || word.is(&EVENING)).then(|| word.is(&EVENING)));
    let mut found = None;
    for i in 0..w.len() {
        let intro = w[i].is(&["at", "الساعه", "ساعه", "علي", "for", "by"]);
        let from = i + intro as usize + (w[i].is(&["علي", "at"]) && w.get(i + 1).is_some_and(|x| x.is(&["الساعه"]))) as usize;
        let Some((minutes, long)) = w.get(from..).and_then(time_of_day) else { continue };
        // The part of the day may follow, with "in the" or "at" before it.
        let end = from + long;
        let gap = (0..3).find(|gap| sun(end + gap).is_some());
        let gap = gap.filter(|gap| w[end..end + gap].iter().all(|x| x.is(&["in", "the", "at", "في", "o'clock", "oclock"])));
        let certain = w[from].plain.contains(':');
        if !intro && gap.is_none() && !certain {
            continue;
        }
        if let Some(gap) = gap {
            evening = sun(end + gap);
            mark(used, end, gap + 1);
        }
        mark(used, i, end - i);
        found = Some(minutes);
        break;
    }
    let Some(minutes) = found else {
        // Tomorrow in the morning, tonight at nine.
        let minutes = match (days?, evening) {
            (0, Some(true)) => 21 * 60,
            (0, _) => return None,
            _ => 9 * 60,
        };
        return Some(ahead(days.unwrap_or(0), minutes, now, second));
    };
    let hour = minutes / 60;
    let half = minutes % 720;
    let minutes = match evening {
        _ if hour > 12 || (hour == 0 && minutes == half) => minutes,
        Some(true) => half + 720,
        Some(false) => half,
        // Nobody says which half of the day. It is the next one, and on another day
        // the one in which people are awake.
        None if days.unwrap_or(0) == 0 => {
            if half > now { half } else if half + 720 > now { half + 720 } else { half + 1440 }
        }
        None if half < 6 * 60 => half + 720,
        None => half,
    };
    Some(ahead(days.unwrap_or(0), minutes, now, second))
}

/// Seconds until this minute of the day, so many days from now.
fn ahead(days: u64, minutes: u32, now: u32, second: u32) -> u64 {
    let left = days as i64 * 1440 + minutes as i64 - now as i64;
    let left = if left <= 0 { left + 1440 } else { left };
    (left * 60 - second as i64).max(1) as u64
}

/// The words that are left, without those that only join them.
fn text_of(w: &[Word], used: &[bool]) -> String {
    const FIRST: [&str; 10] = ["me", "to", "that", "about", "ان", "اني", "انا", "انك", "و", "and"];
    const LAST: [&str; 9] = ["at", "on", "in", "by", "في", "علي", "يوم", "و", "and"];
    let mut left: Vec<&Word> = w.iter().zip(used).filter(|(_, used)| !**used).map(|(word, _)| word).collect();
    while left.first().is_some_and(|word| word.is(&FIRST)) {
        left.remove(0);
    }
    while left.last().is_some_and(|word| word.is(&LAST)) {
        left.pop();
    }
    let mut text = String::new();
    let mut glue = false;
    for word in left {
        if !text.is_empty() && !glue {
            text.push(' ');
        }
        // "و" was cut off from the next word.
        glue = word.raw.is_empty();
        text.push_str(if glue { "و" } else { word.raw });
    }
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// A task that begins with "remind me" tells about itself. Returns when and what.
pub fn reminder(text: &str, clock: Clock) -> Option<(u64, String)> {
    match understand(text, clock) {
        Some(Order::Remind(seconds, text)) => Some((seconds, text)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Orders
// ---------------------------------------------------------------------------

const MUSIC: [&str; 22] = [
    "music", "song", "track", "video", "playback", "it", "one", "المزيكا", "مزيكا", "الموسيقي", "موسيقي", "الاغنيه", "اغنيه",
    "الاغاني", "اغاني", "الفيديو", "فيديو", "الصوت", "دي", "ده", "المقطع", "الاغنية",
];
const NEXT: [&str; 11] =
    ["next", "skip", "بعدها", "بعده", "التاليه", "التالي", "الجايه", "الجاي", "بعديها", "تاليه", "عديها"];
const BEFORE: [&str; 8] = ["previous", "last", "back", "قبلها", "قبله", "السابقه", "السابق", "قبليها"];
const VOLUME: [&str; 7] = ["volume", "sound", "audio", "الصوت", "صوت", "الفوليوم", "فوليوم"];
const LIGHT: [&str; 11] = [
    "brightness", "light", "الاضاءه", "اضاءه", "السطوع", "سطوع", "النور", "نور", "الاضاءة", "برايتنس", "البرايتنس",
];
const MIC: [&str; 8] = ["mic", "microphone", "mike", "المايك", "مايك", "الميكروفون", "المايكروفون", "الميك"];
/// Words that tell where something sounds.
const PLACES: [&str; 25] = [
    "speaker", "speakers", "headphones", "headphone", "headset", "earphones", "screen", "monitor", "tv", "hdmi",
    "السبيكر", "سبيكر", "السماعه", "سماعه", "السماعات", "سماعات", "الهيدفون", "هيدفون", "الهيدسيت", "هيدسيت", "الشاشه",
    "شاشه", "التليفزيون", "السبيكرز", "الهيدفونز",
];
const MOST: [&str; 6] = ["max", "maximum", "full", "الاخر", "للاخر", "لاخر"];
const TIMER: [&str; 9] = ["timer", "countdown", "focus", "تايمر", "التايمر", "موقت", "الموقت", "تركيز", "التركيز"];
const TASK: [&str; 7] = ["task", "todo", "مهمه", "المهمه", "تاسك", "مهام", "المهام"];
const NOTE: [&str; 5] = ["note", "ملاحظه", "الملاحظه", "نوت", "النوت"];
const SCREENSHOT: [&str; 7] =
    ["screenshot", "سكرينشوت", "سكرين", "اسكرين", "السكرين", "سكريين", "اسكرينشوت"];
/// What may stand before the name of an app.
const ARTICLES: [&str; 15] = [
    "the", "app", "my", "up", "me", "برنامج", "تطبيق", "موقع", "لي", "ليا", "صفحه", "علي", "website", "page", "البرنامج",
];
const PAGES: [(&[&str], Panel); 8] = [
    (
        &["control center", "control centre", "مركز التحكم", "كنترول سنتر", "الكنترول سنتر", "الكنترول", "كونترول سنتر", "الكونترول سنتر"],
        Panel::Control,
    ),
    (&["shelf", "downloads", "الشلف", "الرف", "التحميلات", "التنزيلات"], Panel::Shelf),
    (&["modes", "الاوضاع"], Panel::Focus),
    (&["matches", "football", "الماتشات", "ماتشات", "الكوره", "المباريات"], Panel::Matches),
    (&["notifications", "الاشعارات", "اشعارات"], Panel::Notices),
    (&["clipboard", "copies", "المنسوخات", "الحافظه", "الكوبي"], Panel::Clips),
    (&["tasks", "المهام", "التاسكات"], Panel::Today),
    (&["calendar", "التقويم", "النتيجه"], Panel::Calendar),
];

/// Everything that is wanted, in this order: "Open Spotify and turn the volume up".
/// Empty if it is not clear.
pub fn understand_all(text: &str, clock: Clock) -> Vec<Order> {
    let mut all = one_by_one(text, clock, words(text).iter().any(is_chat));
    if all.iter().any(|order| matches!(order, Order::Message(..))) {
        // The message opens WhatsApp itself.
        let chat = |name: &str| site(name).is_some_and(|(name, _)| name == "WhatsApp");
        all.retain(|order| !matches!(order, Order::Open(name) | Order::Song(name) if chat(name)));
    }
    if all.is_empty() {
        if let Some(text) = in_english(text) {
            return understand_all(&text, clock);
        }
    }
    all
}

/// "ستوب ذا سونج" with English letters. None if there is nothing like that.
fn in_english(text: &str) -> Option<String> {
    const BY_SOUND: [&str; 9] = ["stop", "close", "next", "song", "music", "previous", "minimize", "maximize", "desktop"];
    const SHORT: [(&str, &str); 18] = [
        ("ذا", "the"), ("زا", "the"), ("ذه", "the"), ("اوبن", "open"), ("اوبين", "open"), ("بلاي", "play"), ("بوز", "pause"),
        ("سكيب", "skip"), ("ميوت", "mute"), ("تيرن", "turn"), ("اب", "up"), ("داون", "down"), ("اون", "on"), ("اوف", "off"),
        ("سيف", "save"), ("لوك", "lock"), ("باك", "back"), ("جو", "go"),
    ];
    let word = |raw: &str| {
        let bare = plain(raw.trim_matches(|c: char| !c.is_alphanumeric()));
        let short = SHORT.iter().find(|(said, _)| *said == bare).map(|(_, word)| *word);
        // "Stob" and "step" are how some say it.
        let all = if bare.is_ascii() { &BY_SOUND[..(bare != "stop") as usize] } else { &BY_SOUND[..] };
        short.or_else(|| all.iter().copied().find(|word| sounds(&bare) == sounds(word)))
    };
    let changed = text.split_whitespace().any(|raw| word(raw).is_some());
    changed.then(|| text.split_whitespace().map(|raw| word(raw).unwrap_or(raw)).collect::<Vec<_>>().join(" "))
}

/// A question that nothing here can answer. The internet can. Only in Arabic, because
/// Arabic that was not heard well comes out as an English question.
pub fn question(text: &str) -> Option<Order> {
    const ASKS: [&str; 10] = ["مين", "ايه", "ازاي", "فين", "ليه", "امتي", "كام", "هل", "ما", "يعني"];
    let w = words(text);
    let asks = w.len() > 2 && (w[0].is(&ASKS) || w[w.len() - 1].is(&ASKS)) && !w.iter().any(|x| x.is(&["عامل", "عامله"]));
    asks.then(|| Order::Search(text.trim().to_string(), Place::Google))
}

// ---------------------------------------------------------------------------
// Keys and windows
// ---------------------------------------------------------------------------

#[derive(PartialEq, Debug)]
pub enum Does {
    Keys(&'static [u16]),
    /// Make the window in front small or big, or close it.
    Front(Front),
    /// Shut the computer down, or start it again.
    Leave(bool),
    /// Two windows side by side, each on half of the screen.
    Side,
    /// Show the Dock, or put it away and bring the taskbar back.
    Dock(bool),
}

#[derive(PartialEq, Debug)]
pub struct Act {
    pub en: &'static str,
    pub ar: &'static str,
    pub does: Does,
    /// Ways to say it, without "the" and "ال".
    said: &'static [&'static str],
}

const CTRL: u16 = 0x11;
const SHIFT: u16 = 0x10;
const ALT: u16 = 0x12;
const WINDOWS: u16 = 0x5B;
const TAB: u16 = 0x09;

#[rustfmt::skip]
const ACTS: [Act; 26] = [
    Act { en: "New tab", ar: "تبويب جديد", does: Does::Keys(&[CTRL, b'T' as u16]), said: &["new tab", "open new tab", "تاب جديد", "تاب جديده", "فتح تاب جديد", "فتح تاب جديده", "فتح تاب", "تبويب جديد", "فتح تبويب جديد", "صفحه جديده", "فتح صفحه جديده"] },
    Act { en: "Close tab", ar: "إغلاق التبويب", does: Does::Keys(&[CTRL, b'W' as u16]), said: &["close tab", "قفل تاب", "افل تاب", "قفل تبويب", "قفل صفحه", "افل صفحه"] },
    Act { en: "Reopen tab", ar: "إعادة التبويب", does: Does::Keys(&[CTRL, SHIFT, b'T' as u16]), said: &["reopen tab", "رجع تاب", "رجع تبويب", "رجع صفحه"] },
    Act { en: "Next tab", ar: "التبويب التالي", does: Does::Keys(&[CTRL, TAB]), said: &["next tab", "switch tab", "تاب تاني", "تاب تانيه", "تاب بعده", "تاب جاي", "تاب جايه"] },
    Act { en: "Refresh", ar: "تحديث", does: Does::Keys(&[0x74]), said: &["refresh", "reload", "refresh page", "reload page", "ريفريش", "ريفرش", "حدث صفحه", "ريلود"] },
    Act { en: "Back", ar: "رجوع", does: Does::Keys(&[ALT, 0x25]), said: &["go back", "رجع ورا", "رجع لورا", "صفحه قبلها"] },
    Act { en: "Full screen", ar: "ملء الشاشة", does: Does::Keys(&[0x7A]), said: &["full screen", "fullscreen", "فول سكرين", "فولسكرين", "ملء شاشه", "شاشه كامله", "كبر شاشه"] },
    Act { en: "Escape", ar: "Esc", does: Does::Keys(&[0x1B]), said: &["escape", "exit full screen", "اسكيب", "خرج فول سكرين", "طلع فول سكرين"] },
    Act { en: "Down", ar: "لأسفل", does: Does::Keys(&[0x22]), said: &["scroll down", "page down", "go down", "نزل تحت", "نزل لتحت", "نزل صفحه", "سكرول تحت"] },
    Act { en: "Up", ar: "لأعلى", does: Does::Keys(&[0x21]), said: &["scroll up", "page up", "go up", "طلع فوق", "طلع لفوق", "طلع صفحه", "سكرول فوق"] },
    Act { en: "Zoom in", ar: "تكبير", does: Does::Keys(&[CTRL, 0xBB]), said: &["zoom in", "كبر صفحه", "كبر خط", "كبر كلام"] },
    Act { en: "Zoom out", ar: "تصغير", does: Does::Keys(&[CTRL, 0xBD]), said: &["zoom out", "صغر صفحه", "صغر خط", "صغر كلام"] },
    Act { en: "Copy", ar: "نسخ", does: Does::Keys(&[CTRL, b'C' as u16]), said: &["copy", "copy text", "نسخ", "نسخ كلام", "كوبي"] },
    Act { en: "Paste", ar: "لصق", does: Does::Keys(&[CTRL, b'V' as u16]), said: &["paste", "paste here", "لصق", "لزق", "بيست"] },
    Act { en: "Select all", ar: "تحديد الكل", does: Does::Keys(&[CTRL, b'A' as u16]), said: &["select all", "select everything", "حدد كل", "حدد كل حاجه", "علم كل"] },
    Act { en: "Undo", ar: "تراجع", does: Does::Keys(&[CTRL, b'Z' as u16]), said: &["undo", "تراجع", "رجع مسحته", "اندو"] },
    Act { en: "Save", ar: "حفظ", does: Does::Keys(&[CTRL, b'S' as u16]), said: &["save", "save file", "حفظ", "حفظ ملف"] },
    Act { en: "Enter", ar: "Enter", does: Does::Keys(&[0x0D]), said: &["enter", "send", "send message", "انتر", "بعت", "بعت الرساله"] },
    Act { en: "Desktop", ar: "سطح المكتب", does: Does::Keys(&[WINDOWS, b'D' as u16]), said: &["desktop", "show desktop", "open desktop", "minimize everything", "minimize all", "minimize all windows", "سطح مكتب", "فتح سطح مكتب", "وريني سطح مكتب", "ديسكتوب", "ديسك توب", "فتح ديسكتوب", "فتح ديسك توب", "وريني ديسكتوب", "صغر كل حاجه", "نزل كل حاجه"] },
    Act { en: "Next window", ar: "النافذة التالية", does: Does::Keys(&[ALT, TAB]), said: &["switch window", "next window", "other window", "شباك تاني", "برنامج تاني", "نافذه تانيه", "قلب شباك"] },
    Act { en: "Side by side", ar: "شبابيك جنب بعض", does: Does::Side, said: &["side by side", "windows side by side", "two windows side by side", "snap side by side", "شبابيك جنب بعض", "شباكين جنب بعض", "شباكين جانب بعض", "نافذتين جنب بعض", "نافذتين جانب بعض", "حطهم جنب بعض", "حط الشبابيك جنب بعض"] },
    Act { en: "Open the Dock", ar: "فتح الدوك", does: Does::Dock(true), said: &["open dock", "show dock", "فتح دوك", "افتح دوك", "اظهر دوك", "وريني دوك"] },
    Act { en: "Close the Dock", ar: "إغلاق الدوك", does: Does::Dock(false), said: &["close dock", "hide dock", "قفل دوك", "اقفل دوك", "اخفي دوك", "خبي دوك"] },
    Act { en: "Smaller", ar: "تصغير", does: Does::Front(Front::Smaller), said: &["minimize", "minimize window", "صغر", "صغر شباك", "صغر نافذه", "صغر برنامج", "نزل شباك", "نزل برنامج", "مينيمايز"] },
    Act { en: "Bigger", ar: "تكبير", does: Does::Front(Front::Bigger), said: &["maximize", "maximize window", "كبر شباك", "كبر نافذه", "كبر برنامج", "ماكسيمايز"] },
    Act { en: "Closes", ar: "يُغلق", does: Does::Front(Front::Close), said: &["close window", "close this", "close it", "قفل شباك", "قفل نافذه", "قفل برنامج", "قفل ده", "قفل دي", "افل ده", "افل برنامج"] },
];
#[rustfmt::skip]
const LEAVE: [Act; 2] = [
    Act { en: "Shuts down", ar: "إيقاف التشغيل", does: Does::Leave(false), said: &["shut down", "shutdown", "shut down computer", "shut down pc", "shutdown computer", "turn off computer", "turn off pc", "turn computer off", "طفي جهاز", "طفي كمبيوتر", "طفي لابتوب"] },
    Act { en: "Restarts", ar: "إعادة التشغيل", does: Does::Leave(true), said: &["restart", "restart computer", "restart pc", "reboot", "ريستارت", "ريستارت جهاز", "ريستارت كمبيوتر", "عيد تشغيل", "عيد تشغيل جهاز", "اعاده تشغيل", "اعاده تشغيل جهاز"] },
];

/// Every order that does something at once: its name in English and in Arabic, and
/// one way to say it in each language. An empty way means there is none.
pub fn catalogue() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let arabic = |said: &&str| said.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
    ACTS.iter()
        .chain(LEAVE.iter())
        .map(|act| {
            let en = act.said.iter().find(|said| !arabic(said)).copied().unwrap_or("");
            let ar = act.said.iter().find(|said| arabic(said)).copied().unwrap_or("");
            (act.en, act.ar, en, ar)
        })
        .collect()
}

/// What a language model may ask for. "Enter" is not among it, because that sends a
/// message, and only the user does that.
pub fn act_names() -> impl Iterator<Item = &'static str> {
    ACTS.iter().map(|act| act.en).filter(|name| *name != "Enter")
}

pub fn act_named(name: &str) -> Option<&'static Act> {
    ACTS.iter().find(|act| act.en == name && name != "Enter")
}

pub fn leave(restart: bool) -> &'static Act {
    &LEAVE[restart as usize]
}

/// Nothing may be said that does not belong to it.
fn act(w: &[Word]) -> Option<&'static Act> {
    const MORE: [&str; 26] = [
        "the", "this", "that", "it", "a", "my", "on", "press", "click", "hit", "do", "key", "اعمل", "اعملي", "اضغط", "دوس", "علي",
        "ده", "دي", "من", "زرار", "شويه", "كليك", "في", "اللي", "هنا",
    ];
    let fits = |phrase: &str| {
        let mut parts = phrase.split(' ').peekable();
        let is = |x: &Word, part: &str| x.plain == part || x.plain.strip_prefix("ال") == Some(part) || (!part.is_ascii() && is_form_of(&x.plain, part));
        let all = w.iter().all(|x| parts.next_if(|part| is(x, part)).is_some() || x.is(&MORE));
        all && parts.next().is_none()
    };
    ACTS.iter().chain(&LEAVE).find(|act| act.said.iter().any(|phrase| fits(phrase)))
}

/// `chat` tells that WhatsApp was mentioned somewhere.
fn one_by_one(text: &str, clock: Clock, chat: bool) -> Vec<Order> {
    let whole = understand_part(text, clock, chat);
    // What is written down or looked for may have an "and" in it.
    let text_order = |o: &Order| {
        use Order::*;
        matches!(o, Remind(..) | RemindWhen | Task(_) | Search(..) | Write(_) | Message(..) | Screen(_))
    };
    if !whole.as_ref().is_some_and(text_order) {
        for (at, _) in text.match_indices(' ') {
            let (before, after) = (&text[..at], text[at..].trim_start());
            let joins = ["and then ", "and ", "then ", "وبعدين ", "ثم ", "و"];
            let after = match joins.iter().find_map(|join| after.strip_prefix(join)) {
                Some(after) => after,
                None if before.ends_with([',', '.', '،', '؛', '!', '?', '؟']) => after,
                None => continue,
            };
            if let Some(first) = understand_part(before, clock, chat) {
                let rest = one_by_one(after, clock, chat);
                if !rest.is_empty() {
                    return std::iter::once(first).chain(rest).collect();
                }
            }
        }
    }
    whole.into_iter().collect()
}

/// The text after "write", as it was said. A word such as "message" is not a part
/// of it.
fn dictated(text: &str, w: &[Word]) -> Option<String> {
    const LETTER: [&str; 6] = ["message", "sentence", "رساله", "الرساله", "جمله", "الجمله"];
    const JOINS: [&str; 8] = ["saying", "that", "says", "فيها", "بتقول", "تقول", "ان", "انها"];
    let mut last = w.first().filter(|word| word.does(WRITE))?;
    if let Some(at) = w.iter().take(4).position(|word| word.is(&LETTER)) {
        last = &w[at];
        for word in w[at + 1..].iter().take_while(|word| word.is(&JOINS)) {
            last = word;
        }
    }
    let end = last.raw.as_ptr() as usize - text.as_ptr() as usize + last.raw.len();
    let marks = |c: char| c.is_whitespace() || matches!(c, ':' | '،' | ',' | '.' | '-' | '؛');
    Some(text[end..].trim_start_matches(marks).trim_end().to_string())
}

fn is_song(word: &Word) -> bool {
    // "لغنية" and "الأغنيا" are the same word.
    word.is(&MUSIC) || (!word.plain.is_ascii() && ["lgn", "gn"].contains(&sounds(&word.plain).as_str()))
}

fn is_chat(word: &Word) -> bool {
    ["واتس", "وتس", "whatsapp"].iter().any(|name| word.plain.contains(name))
}

/// Someone to write to, and the text as it was said: "ادخل على بابا واكتب له …",
/// "ابعت لبابا …", "text Dad …". What is only typed says nothing about a person.
fn message(text: &str, w: &[Word], chat: bool) -> Option<Order> {
    const HIM: [&str; 11] = ["له", "لها", "ليه", "ليها", "لهم", "ليهم", "him", "her", "them", "to", "a"];
    const LETTER: [&str; 5] = ["message", "رساله", "مسج", "a", "my"];
    const SAYS: [&str; 14] =
        ["saying", "that", "say", "tell", "قوله", "قولها", "قوللها", "قول", "وقوله", "وقولها", "وقول", "فيها", "ان", "and"];
    const ON: [&str; 3] = ["on", "علي", "في"];
    const WEB: [&str; 3] = ["web", "ويب", "اب"];
    let first = w.first()?;
    // Everything from this word on, as it was said.
    let from = |at: usize| w.get(at).map_or("", |word| &text[word.raw.as_ptr() as usize - text.as_ptr() as usize..]);
    let order = |name: &[Word], at: usize| {
        // "علي" is a name too, if WhatsApp does not follow.
        let place = |i: usize, x: &Word| is_chat(x) || x.is(&WEB) || (x.is(&ON) && name.get(i + 1).is_some_and(is_chat));
        let name = name.iter().enumerate().filter(|(i, x)| !place(*i, x) && !x.raw.is_empty()).map(|(_, x)| x.raw);
        let name = name.collect::<Vec<_>>().join(" ").trim_end_matches("'s").to_string();
        let whole = from(at).trim_end().to_string();
        (!name.is_empty()).then_some(Order::Message(name, whole))
    };
    let writes = |word: &Word| {
        let bare = word.plain.strip_prefix('و').map(|rest| Word { raw: "", plain: rest.to_string() });
        let tells = |x: &Word| x.is(&["قول", "قوله", "قولها", "قوللها", "قولهم", "tell", "say"]);
        [WRITE, SEND].iter().any(|verb| word.does(*verb) || bare.as_ref().is_some_and(|x| x.does(*verb)))
            || tells(word)
            || bare.as_ref().is_some_and(tells)
    };
    const CHAT: [&str; 6] = ["شات", "الشات", "chat", "محادثه", "المحادثه", "دردشه"];

    // "Go to Dad and write to him …"
    if first.does(ENTER) || first.does(OPEN) {
        let at = w.iter().skip(1).position(writes).map(|at| at + 1);
        let mut name = &w[1..at.unwrap_or(w.len())];
        // "شات جي بي تي" is a website.
        let whole = name.iter().map(|x| x.plain.as_str()).collect::<Vec<_>>().join(" ");
        let asked = name.len() > 1 && name.iter().any(|x| x.is(&CHAT)) && site(&whole).is_none();
        let chat = chat || asked;
        while let [x, rest @ ..] = name {
            if rest.is_empty() || (!x.is(&ARTICLES) && !x.is(&CHAT) && !x.is(&["to", "with", "of", "مع"])) {
                break;
            }
            name = rest;
        }
        while let [rest @ .., last] = name {
            if rest.is_empty() || !last.is(&["and", "و", "chat"]) {
                break;
            }
            name = rest;
        }
        let known = name.len() < 4 && !name.iter().any(|x| x.does(ENTER) || x.does(OPEN));
        return match at {
            // "Open Notepad and write …" is meant for the window.
            Some(at) => {
                let to_him = |word: &Word| ["له", "لها", "ليه", "لهم"].iter().any(|end| word.plain.ends_with(end));
                let him = to_him(&w[at]) || w.get(at + 1).is_some_and(|word| word.is(&HIM));
                let skip = w[at + 1..].iter().take_while(|x| x.is(&HIM) || x.is(&LETTER) || x.is(&SAYS)).count();
                (known && (him || chat)).then(|| order(name, at + 1 + skip)).flatten()
            }
            None => (known && chat && (asked || first.does(ENTER))).then(|| order(name, w.len())).flatten(),
        };
    }

    // "Send Dad a message saying …". Without WhatsApp "write" only types.
    if !first.does(SEND) && !(chat && first.does(WRITE)) {
        return None;
    }
    let mut at = 1 + w[1..].iter().take_while(|x| x.is(&LETTER) || is_chat(x)).count();
    let who = w.get(at)?;
    let marked = who.is(&["to", "الي", "ل"]);
    at += marked as usize + (marked && w.get(at + 1).is_some_and(|x| x.is(&["my"]))) as usize;
    let who = w.get(at)?;
    // "لبابا" and "للمدير" are for someone.
    let bare = who.raw.strip_prefix("لل").map(|rest| format!("ال{rest}")).or(who.raw.strip_prefix('ل').map(str::to_string));
    let latin = who.plain.is_ascii() && first.plain.is_ascii();
    let name = match bare {
        Some(bare) if !marked && !bare.is_empty() => bare,
        _ if marked || latin => who.raw.to_string(),
        _ => return None,
    };
    if who.is(&HIM) || who.is(&SAYS) || who.is(&["me", "us", "it", "this", "them"]) {
        return None;
    }
    // More than one word belongs to the name if "saying" comes after it.
    let more = (1..3).find(|n| w.get(at + n).is_some_and(|x| x.is(&SAYS) || x.is(&LETTER))).unwrap_or(1);
    let mut name = vec![name];
    name.extend(w[at + 1..at + more].iter().map(|x| x.raw.to_string()));
    let skipped = |i: usize| {
        let x = &w[i];
        x.is(&LETTER) || x.is(&SAYS) || is_chat(x) || (x.is(&WEB) && is_chat(&w[i - 1])) || (x.is(&ON) && w.get(i + 1).is_some_and(is_chat))
    };
    at += more;
    at += (at..w.len()).take_while(|i| skipped(*i)).count();
    Some(Order::Message(name.join(" ").trim_end_matches("'s").to_string(), from(at).trim_end().to_string()))
}

/// "ده رقم بابا", "this is Dad's number", "save this number as Dad".
fn number_for(w: &[Word]) -> Option<Order> {
    let at = w.iter().position(|x| x.is(&["رقم", "الرقم", "number"]))?;
    let named = w.iter().rposition(|x| x.is(&["as", "باسم", "بتاع"])).filter(|named| *named > at);
    let name: Vec<&str> = match named {
        Some(named) => w[named + 1..].iter().map(|x| x.raw).collect(),
        None if w[at].is(&["رقم"]) => w[at + 1..].iter().map(|x| x.raw).collect(),
        None => w[..at].last().and_then(|x| x.raw.strip_suffix("'s").or(x.raw.strip_suffix("’s"))).into_iter().collect(),
    };
    (!name.is_empty() && name.len() < 4 && w.len() < 9).then(|| Order::Number(name.join(" ")))
}

/// "وضع اللعب", "start gaming mode": the name of a mode that someone may have.
pub fn mode(text: &str) -> Option<String> {
    const MODE: [&str; 5] = ["وضع", "الوضع", "مود", "المود", "mode"];
    let all = words(text);
    let mut w = without_courtesy(&all);
    while w.first().is_some_and(|x| {
        [OPEN, PLAY, ENTER].iter().any(|verb| x.does(*verb)) || x.is(&["switch", "turn", "to", "on", "the", "علي", "في", "الي", "فعل", "حول"])
    }) {
        w = &w[1..];
    }
    let name = match w {
        [first, rest @ ..] if first.is(&MODE) => rest,
        [rest @ .., last] if last.is(&MODE) => rest,
        _ => return None,
    };
    (1..4).contains(&name.len()).then(|| name.iter().map(|x| x.raw).collect::<Vec<_>>().join(" "))
}

/// Notifications, the morning, the disk, what is selected and what is on the screen.
fn around(text: &str, w: &[Word], says: impl Fn(&[&str]) -> bool) -> Option<Order> {
    const NOTICES: [&str; 6] = ["notifications", "notification", "الاشعارات", "اشعارات", "التنبيهات", "الاشعار"];
    const DISK: [&str; 9] = ["disk", "drive", "storage", "الهارد", "هارد", "الديسك", "المساحه", "مساحه", "بارتشن"];
    const FULL: [&str; 13] =
        ["full", "space", "filling", "fills", "taking", "biggest", "مليان", "مليانه", "مليت", "اتملي", "واخد", "واكل", "راحت"];
    const LARGEST: [&str; 8] = ["biggest files", "largest files", "biggest folders", "اكبر الملفات", "اكبر ملفات", "اكبر الفولدرات", "اكبر فولدرات", "اكبر ملف"];
    const SLOW: [&str; 11] = [
        "slowing", "slows", "computer slow", "computer so slow", "pc slow", "pc so slow", "مبطا الجهاز", "مبطئ الجهاز", "مبطي الجهاز",
        "الجهاز بطي", "الجهاز تقيل",
    ];
    const THIS: [&str; 34] = [
        "this", "that", "it", "the", "for", "me", "selected", "selection", "text", "to", "into", "in", "grammar", "spelling", "mistakes",
        "ده", "دي", "دا", "النص", "الكلام", "كلام", "اللي", "محدده", "المحدد", "محدد", "انا", "الي", "ل", "لي", "ليا", "الجمله", "جمله", "الغلط", "بس",
    ];
    const ARABIC: [&str; 7] = ["arabic", "عربي", "العربي", "بالعربي", "للعربي", "لعربي", "العربيه"];
    const ENGLISH: [&str; 8] = ["english", "انجليزي", "الانجليزي", "بالانجليزي", "للانجليزي", "لانجليزي", "الانجليزيه", "انجلش"];
    const SEEN: [&str; 17] = [
        "on my screen", "on the screen", "on screen", "this error", "this picture", "this image", "this window", "علي شاشتي", "علي الشاشه",
        "ع الشاشه", "عالشاشه", "شاشتي", "اللي قدامي", "الايرور ده", "الايرور دي", "الخطا ده", "الصوره دي",
    ];
    const ASKS: [&str; 22] = [
        "what", "whats", "what's", "explain", "read", "see", "look", "why", "mean", "means", "meaning", "how", "ايه", "معني", "معناه", "ليه",
        "ازاي", "شوف", "بص", "شايف", "يعني", "بيقول",
    ];
    let first = w.first()?;
    let has = |list: &[&str]| w.iter().any(|x| x.is(list));
    let does = |what: Verb| w.iter().any(|x| x.does(what));

    if has(&NOTICES) {
        if does(HUSH) || does(HALT) {
            return Some(Order::Quiet(true));
        }
        // "افتح الإشعارات" shows them.
        if has(&["on", "enable"]) || does(Verb(&[], &["شغل", "رجع"])) {
            return Some(Order::Quiet(false));
        }
    }
    if says(&["do not disturb", "don't disturb", "dont disturb", "عدم الازعاج", "محدش يزعجني", "متزعجنيش", "ما تزعجنيش"]) {
        return Some(Order::Quiet(!does(CLOSE)));
    }
    if (w.len() < 5 && says(&["good morning", "صباح الخير", "صباح الفل", "صباح النور"]))
        || says(&["my day look", "ملخص اليوم", "ملخص النهارده", "ملخص يومي", "يومي فيه ايه", "عندي ايه النهارده"])
    {
        return Some(Order::Morning);
    }
    if says(&LARGEST) || (has(&DISK) && has(&FULL)) {
        return Some(Order::Disk);
    }
    if says(&SLOW) {
        return Some(Order::Busy);
    }
    if says(&["التحميل وصل", "التنزيل وصل", "how far is the download"]) {
        return Some(Order::Show(Panel::Shelf));
    }
    let edits = [
        (Verb(&["translate"], &["ترجم"]), Edit::Translate(None)),
        (Verb(&["summarize", "summarise", "shorten"], &["لخص", "اختصر"]), Edit::Shorten),
        (Verb(&["correct", "fix", "proofread"], &["صلح", "صحح"]), Edit::Correct),
    ];
    if let Some((_, edit)) = edits.into_iter().find(|(verb, _)| first.does(*verb)) {
        if w[1..].iter().all(|x| x.is(&THIS) || x.is(&ARABIC) || x.is(&ENGLISH)) {
            return Some(Order::Selected(match edit {
                Edit::Translate(_) if has(&ARABIC) => Edit::Translate(Some(true)),
                Edit::Translate(_) if has(&ENGLISH) => Edit::Translate(Some(false)),
                edit => edit,
            }));
        }
    }
    let asks = has(&ASKS) || does(Verb(&[], &["شرح", "فسر", "قرا", "فهم"]));
    (asks && says(&SEEN)).then(|| Order::Screen(text.trim().to_string()))
}

/// What is wanted, or None if that is not clear.
pub fn understand(text: &str, clock: Clock) -> Option<Order> {
    understand_part(text, clock, false)
}

fn understand_part(text: &str, clock: Clock, chat: bool) -> Option<Order> {
    let all = words(text);
    let w = without_courtesy(&all);
    let first = w.first()?;
    let has = |list: &[&str]| w.iter().any(|word| word.is(list));
    let does = |what: Verb| w.iter().any(|word| word.does(what));
    let joined = w.iter().map(|word| word.plain.as_str()).collect::<Vec<_>>().join(" ");
    let says = |parts: &[&str]| parts.iter().any(|part| joined.contains(part));

    // These may have any other words in them.
    let set = first.is(&["set", "make", "create", "اعمل", "اعملي", "حط", "ضيف"]) as usize;
    let skip = set + (set > 0 && w.get(set).is_some_and(|word| word.is(&["a", "an", "لي", "ليا"]))) as usize;
    let noun = w.get(skip).is_some_and(|word| word.is(&["reminder", "alarm", "تذكير", "منبه", "المنبه"]));
    if first.does(REMIND) || (noun && set > 0) {
        let mut used = vec![false; w.len()];
        used[..=skip].fill(true);
        let Some(seconds) = moment(w, &mut used, clock) else { return Some(Order::RemindWhen) };
        return Some(Order::Remind(seconds, text_of(w, &used)));
    }
    if first.does(ADD) {
        let at = w.iter().take(4).position(|word| word.is(&TASK));
        if let Some(at) = at.filter(|at| w.len() > at + 1) {
            let mut used = vec![false; w.len()];
            used[..=at].fill(true);
            // "Add bread to my tasks" is said the other way round.
            return Some(Order::Task(text_of(w, &used)));
        }
    }
    if first.is(&NOTE) || first.does(ADD) || first.is(&["take", "write", "make", "اعمل", "اعملي", "خد"]) {
        if let Some(at) = w.iter().take(4).position(|word| word.is(&NOTE)).filter(|at| w.len() > at + 1) {
            let mut used = vec![false; w.len()];
            used[..=at].fill(true);
            return Some(Order::Note(text_of(w, &used)));
        }
    }
    if let Some(act) = act(w) {
        return Some(Order::Press(act));
    }
    if let Some(order) = message(text, w, chat) {
        return Some(order);
    }
    if let Some(text) = dictated(text, w) {
        return Some(Order::Write(text));
    }
    if let Some(order) = around(text, w, says) {
        return Some(order);
    }
    if first.does(FIND) {
        return search(w);
    }

    if has(&TIMER) {
        if does(HALT) || does(CLOSE) || has(&["مش", "خلاص", "don't", "dont"]) {
            return Some(Order::TimerOff);
        }
        let minutes = (0..w.len()).find_map(|i| length(&w[i..])).map(|(seconds, _)| seconds.div_ceil(60) as u32);
        let minutes = minutes.or_else(|| (0..w.len()).find_map(|i| number(&w[i..])).map(|(n, _)| n));
        return Some(Order::Timer(minutes.unwrap_or(25).clamp(1, 180)));
    }
    if has(&MIC) {
        return if does(CLOSE) && !has(&["unmute"]) {
            Some(Order::Mic(false))
        } else {
            does(HEAR).then_some(Order::Mic(true))
        };
    }
    if has(&SCREENSHOT) || says(&["لقطه شاشه", "لقطه للشاشه", "screen shot"]) {
        return Some(Order::Screenshot);
    }
    if let Some(order) = sound(w, &joined) {
        return Some(order);
    }
    if has(&LIGHT) {
        return level(w).map(Order::Light);
    }
    if w.iter().any(|word| word.does(LOCK)) && (w.len() == 1 && first.is(&["lock"]) || has(&LOCKED)) {
        return Some(Order::Lock);
    }
    if let Some(order) = media(w, &joined) {
        return Some(order);
    }
    // "المغرب بيأذن الساعة كام"
    if has(&["بياذن", "هياذن", "ياذن"]) {
        return Some(Order::Prayer);
    }
    if says(&["الساعه كام", "كام الساعه", "what time", "time is it", "whats the time", "what's the time"]) || joined == "time" {
        return Some(Order::Time);
    }
    if w.len() < 6 && (has(&["date", "التاريخ"]) || says(&["what day", "النهارده ايه", "النهارده كام", "يوم ايه"])) {
        return Some(Order::Time);
    }
    if let Some(order) = number_for(w) {
        return Some(order);
    }
    // "هات المغني …", "جيب لي أغنية …".
    let mut rest = &w[1..];
    while rest.first().is_some_and(|word| word.is(&ARTICLES)) {
        rest = &rest[1..];
    }
    let brings = first.does(Verb(&["bring", "get"], &["هات", "جيب", "سمع"]));
    let brings = brings && rest.first().is_some_and(|word| word.is(&SINGER) || word.is(&["اغنيه", "اغاني", "songs"]));
    if brings || first.does(OPEN) || first.does(SHUT) || first.does(ENTER) || first.is(&["play"]) {
        let shut = first.does(SHUT);
        let mut name = &w[1..];
        while name.first().is_some_and(|word| word.is(&ARTICLES) || word.is(&["to"])) {
            name = &name[1..];
        }
        let as_said = |name: &[Word]| name.iter().map(|word| word.raw).collect::<Vec<_>>().join(" ");
        let singer = !shut && name.len() > 1 && name[0].is(&SINGER);
        if brings || singer || first.is(&["play"]) || first.does(Verb(&[], &["شغل"])) {
            while name.first().is_some_and(|word| is_song(word) || word.is(&SINGER) || word.is(&["songs", "by"])) {
                name = &name[1..];
            }
            let (song, place) = placed(name);
            let song = as_said(song);
            return (!song.is_empty()).then_some(match place {
                Some(place) => Order::Search(song, place),
                None => Order::Song(song),
            });
        }
        // "افتح قناة …", "open the channel of …", "open …'s channel".
        const CHANNEL: [&str; 3] = ["channel", "قناه", "القناه"];
        let whose = match placed(name).0 {
            _ if shut => None,
            [x, rest @ ..] if x.is(&CHANNEL) => Some(if rest.first().is_some_and(|x| x.is(&["of", "بتاعه"])) { &rest[1..] } else { rest }),
            [rest @ .., x] if x.is(&["channel"]) => Some(rest),
            _ => None,
        };
        if let Some(whose) = whose.filter(|whose| !whose.is_empty()) {
            return Some(Order::Channel(as_said(whose).trim_end_matches("'s").trim_end_matches("’s").to_string()));
        }
        let said = name.iter().map(|word| word.plain.as_str()).collect::<Vec<_>>().join(" ");
        // "وريني جدول الماتشات بتاع النهارده"
        let list = name.first().is_some_and(|word| word.is(&["جدول", "مواعيد", "نتايج", "نتاءج"]));
        let page = PAGES.iter().find(|(names, _)| names.contains(&said.as_str()) || (list && name.iter().any(|word| word.is(names))));
        return match page {
            _ if shut => (!said.is_empty()).then_some(Order::Close(said)),
            Some((_, panel)) => Some(Order::Show(*panel)),
            None => (!said.is_empty()).then_some(Order::Open(said)),
        };
    }
    if has(&["prayer", "الصلاه", "صلاه", "الاذان", "اذان"]) {
        return Some(Order::Prayer);
    }
    if has(&["weather", "temperature", "الجو", "الطقس", "الحراره"]) {
        return Some(Order::Weather);
    }
    None
}

const LOCKED: [&str; 11] = [
    "computer", "pc", "screen", "laptop", "windows", "الجهاز", "الكمبيوتر", "اللابتوب", "الشاشه", "جهاز", "الويندوز",
];

/// The volume, and where it comes out.
fn sound(w: &[Word], joined: &str) -> Option<Order> {
    let has = |list: &[&str]| w.iter().any(|word| word.is(list));
    let first = w.first()?;
    let about = has(&VOLUME);
    let place = w.iter().position(|word| word.is(&PLACES) || word.plain.strip_prefix("لل").is_some_and(is_place));
    let moves = has(&["switch", "change", "move"]) || w.iter().any(|x| x.does(Verb(&[], &["خلي", "حول", "غير", "نقل", "طلع"])));
    if about || (moves && place.is_some()) {
        // "على" is "on" here, and "raise" only as the first word.
        let to = w.iter().skip(1).rposition(|word| word.is(&["to", "on", "through", "from", "علي", "من", "الي", "في"]));
        let level_word = w.iter().any(|x| number_of(&x.plain).is_some() || x.is(&["up", "down", "louder", "quieter"]) || x.is(&MOST) || part_of(x).is_some());
        let named = match (place, to) {
            (Some(at), _) => Some(at),
            (None, Some(to)) if moves || first.does(PLAY) => Some(to + 2),
            _ => None,
        };
        if let Some(at) = named.filter(|at| *at < w.len() && !level_word) {
            let name = w[at..].iter().map(|word| word.plain.as_str()).collect::<Vec<_>>().join(" ");
            let name = name.strip_prefix("لل").map(|rest| format!("ال{rest}")).unwrap_or(name);
            return Some(Order::Output(name));
        }
    }
    let ends = first.does(END) && !about && w.len() > 1;
    let quiet = first.does(HUSH) && !ends && (about || w.len() == 1 || has(&MUSIC));
    if quiet && !first.is(&["off"]) {
        return Some(Order::Mute(true));
    }
    if first.is(&["unmute"]) || (about && (first.does(HEAR) || joined.contains("turn on"))) {
        return Some(Order::Mute(false));
    }
    // "Turn it down", "وطي شوية".
    let short = w.len() <= 3 && (first.does(UP) || first.does(DOWN) || first.is(&["turn", "louder", "quieter"]));
    let song = w.iter().any(is_song) && w.iter().any(|x| x.is(&["up", "down", "louder", "quieter"]) || x.does(DOWN));
    if !(about || song || (short && !has(&LIGHT))) {
        return None;
    }
    level(w).map(Order::Volume)
}

fn is_place(rest: &str) -> bool {
    PLACES.iter().any(|place| place.strip_prefix("ال") == Some(rest) || *place == rest)
}

/// How much is wanted.
fn level(w: &[Word]) -> Option<Level> {
    // "Skip this one" is not a number.
    let counts = |i: &usize| !(*i > 0 && w[*i].is(&["one"]) && w[*i - 1].is(&["this", "that", "the", "next"]));
    if let Some((n, _)) = (0..w.len()).filter(counts).find_map(|i| number(&w[i..])).filter(|(n, _)| *n <= 100) {
        // "Turn it up by ten" is a step, and so is everything else that is small.
        return Some(Level::To(n as f32 / 100.0));
    }
    if w.iter().any(|word| word.is(&HALF)) {
        return Some(Level::To(0.5));
    }
    if w.iter().any(|word| word.is(&MOST)) {
        let least = w.iter().any(|word| word.does(DOWN));
        return Some(Level::To(if least { 0.0 } else { 1.0 }));
    }
    // "علي" in the middle of a sentence is "on".
    let up = w.iter().enumerate().any(|(i, word)| word.does(UP) && (i == 0 || word.plain != "علي"));
    match (up, w.iter().any(|word| word.does(DOWN))) {
        (_, true) => Some(Level::Down),
        (true, _) => Some(Level::Up),
        _ => None,
    }
}

fn media(w: &[Word], joined: &str) -> Option<Order> {
    let first = w.first()?;
    let has = |list: &[&str]| w.iter().any(|word| word.is(list));
    // Nothing but the song is spoken of.
    const SMALL: [&str; 13] =
        ["the", "my", "this", "شويه", "اي", "some", "playing", "تاني", "something", "anything", "حاجه", "اللي", "شغاله"];
    let only = w[1..].iter().all(|word| is_song(word) || word.is(&SMALL));
    let named = w.iter().any(is_song);
    let song = named || w.len() <= 2;
    let app = first.does(OPEN) && !first.does(PLAY);
    if app || w.len() > 6 {
        return None;
    }
    if (has(&NEXT) && song) || joined.contains("اللي بعد") {
        return Some(Order::Next);
    }
    if (has(&BEFORE) && song) || joined.contains("اللي قبل") {
        return Some(Order::Previous);
    }
    if only && first.does(HALT) {
        return Some(Order::Pause);
    }
    if only && first.does(PLAY) {
        return Some(Order::Play);
    }
    if only && w.len() > 1 && first.does(Verb(&["change"], &["غير"])) {
        return Some(Order::Next);
    }
    // Whatever is to stop, it is what plays: "stop the sun", "خلي الأغنية تقف", "turn
    // the music off", "الغي الأغنية".
    let stops = first.does(Verb(&["stop", "pause"], &["وقف"])) && w.len() <= 4;
    if stops || (named && w.iter().any(|word| word.does(HALT) || word.does(END))) {
        return Some(Order::Pause);
    }
    (named && first.is(&["turn"]) && has(&["on"])).then_some(Order::Play)
}

const SINGER: [&str; 9] = ["المغني", "المغنيه", "المطرب", "المطربه", "الفنان", "الفنانه", "مغني", "singer", "artist"];

fn place_of(word: &Word) -> Option<Place> {
    const PLACES: [(Place, &[&str]); 3] = [
        (Place::YouTube, &["youtube", "يوتيوب", "اليوتيوب", "يوتوب", "اليوتوب"]),
        (Place::Google, &["google", "جوجل", "النت", "internet", "web", "الانترنت"]),
        (Place::Spotify, &["spotify", "spotifast", "سبوتيفاي", "السبوتيفاي", "سبوتفاي", "سبوتيفي", "سبوتيفاست"]),
    ];
    PLACES.iter().find(|(_, names)| word.is(names)).map(|(place, _)| *place)
}

/// "… on YouTube", "… جوه سبوتيفاي": what stands before that, and the place.
fn placed<'a, 'b>(name: &'b [Word<'a>]) -> (&'b [Word<'a>], Option<Place>) {
    match name {
        [rest @ .., on, last] if !rest.is_empty() && on.is(&["on", "in", "from", "علي", "في", "جوه", "من"]) => match place_of(last) {
            Some(place) => (rest, Some(place)),
            None => (name, None),
        },
        _ => (name, None),
    }
}

/// "Search YouTube for …", "دور على …", "ابحث في يوتيوب عن …".
fn search(w: &[Word]) -> Option<Order> {
    let mut used = vec![false; w.len()];
    used[0] = true;
    let mut place = Place::Here;
    // The place stands at the beginning or at the end, with a word before it.
    for i in 1..w.len() {
        let named = place_of(&w[i]).filter(|_| i < 4 || i + 1 == w.len());
        if let Some(named) = named {
            place = named;
            used[i] = true;
            let mut before = i;
            while before > 1 && w[before - 1].is(&["in", "on", "the", "في", "علي", "جوه"]) {
                before -= 1;
                used[before] = true;
            }
            break;
        }
    }
    if let Some(next) = (1..w.len()).find(|i| !used[*i]).filter(|i| w[*i].is(&["for", "عن", "علي", "up"])) {
        used[next] = true;
    }
    let text: Vec<&str> = w.iter().zip(&used).filter(|(_, used)| !**used).map(|(word, _)| word.raw).collect();
    let text = text.join(" ").trim().to_string();
    (!text.is_empty()).then_some(Order::Search(text, place))
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// What things are called in Arabic, where that does not sound like their name.
const CALLED: [(&str, &[&str]); 39] = [
    ("واتساب ويب", &["whatsapp"]),
    ("واتس ويب", &["whatsapp"]),
    ("واتس اب ويب", &["whatsapp"]),
    ("whatsapp web", &["whatsapp"]),
    ("whats app web", &["whatsapp"]),
    ("الاعدادات", &["settings"]),
    ("اعدادات", &["settings"]),
    ("الحاسبه", &["calculator"]),
    ("الاله الحاسبه", &["calculator"]),
    ("المفكره", &["notepad"]),
    ("النوت", &["notepad"]),
    ("الرسام", &["paint"]),
    ("الكاميرا", &["camera"]),
    ("الصور", &["photos"]),
    ("المتجر", &["microsoft store"]),
    ("الملفات", &["files", "file explorer"]),
    ("ملفاتي", &["files", "file explorer"]),
    ("مدير المهام", &["task manager"]),
    ("لوحه التحكم", &["control panel"]),
    ("المنبه", &["clock"]),
    ("الساعه", &["clock"]),
    ("الخرايط", &["maps"]),
    ("الايميل", &["mail", "outlook", "gmail"]),
    ("ايميل", &["mail", "outlook", "gmail"]),
    ("واتس", &["whatsapp"]),
    ("واتس اب", &["whatsapp"]),
    ("انستا", &["instagram"]),
    ("فيس", &["facebook"]),
    ("فيس بوك", &["facebook"]),
    ("يوتيوب", &["youtube"]),
    ("يوتوب", &["youtube"]),
    ("جوجل", &["google"]),
    ("تويتر", &["twitter"]),
    ("اوبس", &["obs"]),
    ("ادج", &["edge"]),
    ("وورد", &["word"]),
    ("تيك توك", &["tiktok"]),
    ("شات جي بي تي", &["chatgpt"]),
    ("نت فليكس", &["netflix"]),
];

/// Websites that people ask for by their name.
const SITES: [(&str, &str); 19] = [
    ("YouTube", "https://www.youtube.com/"),
    ("Google", "https://www.google.com/"),
    ("Gmail", "https://mail.google.com/"),
    ("Facebook", "https://www.facebook.com/"),
    ("Instagram", "https://www.instagram.com/"),
    ("WhatsApp", "https://web.whatsapp.com/"),
    ("Twitter", "https://x.com/"),
    ("TikTok", "https://www.tiktok.com/"),
    ("Netflix", "https://www.netflix.com/"),
    ("GitHub", "https://github.com/"),
    ("Reddit", "https://www.reddit.com/"),
    ("Twitch", "https://www.twitch.tv/"),
    ("LinkedIn", "https://www.linkedin.com/"),
    ("Amazon", "https://www.amazon.com/"),
    ("Telegram", "https://web.telegram.org/"),
    ("Messenger", "https://www.messenger.com/"),
    ("Wikipedia", "https://www.wikipedia.org/"),
    ("Maps", "https://maps.google.com/"),
    ("ChatGPT", "https://chatgpt.com/"),
];

/// From here on a name is certainly meant, and from here on it is good enough.
pub const SURE: u32 = 70;
pub const LIKELY: u32 = 45;

/// How well a name fits to what was said, 0 to 100.
pub fn fits(said: &str, name: &str) -> u32 {
    let said = plain(said);
    // "الواتساب" is called "واتساب" too.
    let bare = said.strip_prefix("ال").filter(|rest| rest.chars().count() > 2);
    let known = |said: &str| CALLED.iter().find(|(word, _)| *word == said).map_or(&[][..], |(_, names)| names);
    let others = known(&said).iter().chain(bare.map_or(&[][..], known)).copied();
    std::iter::once(said.as_str()).chain(bare).chain(others).map(|said| fits_exactly(said, name)).max().unwrap_or(0)
}

fn fits_exactly(said: &str, name: &str) -> u32 {
    let name = plain(name);
    if said == name {
        return 100;
    }
    let split = |text: &str| text.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let (a, b) = (split(said), split(&name));
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    // "Chrome" is a part of "Google Chrome". The fewer other words, the better.
    let more = 4 * (b.len().saturating_sub(a.len())).min(4) as u32;
    let within = |a: &[String], b: &[String]| b.windows(a.len()).any(|part| part == a);
    if within(&a, &b) {
        return 92 - more;
    }
    if a.concat() == b.concat() {
        return 90;
    }
    let heard = |words: &[String]| words.iter().map(|w| sounds(w)).filter(|s| !s.is_empty()).collect::<Vec<_>>();
    let (x, y) = (heard(&a), heard(&b));
    let (all, whole) = (x.concat(), y.concat());
    if all.len() < 3 {
        return 0; // Two sounds are in many names.
    }
    if all == whole {
        return 85;
    }
    if within(&x, &y) || y.contains(&all) {
        return 74 - more;
    }
    if said.chars().count() > 2 && name.contains(said) {
        return 60;
    }
    if all.len() > 4 && distance(&all, &whole) == 1 {
        return 50;
    }
    0
}

/// The website that is called like this: its name and its address.
pub fn site_at(address: &str) -> Option<&'static str> {
    let whole = format!("https://{address}/");
    SITES.iter().find(|site| site.1 == whole).map(|site| site.0)
}

pub fn site(said: &str) -> Option<(String, String)> {
    let best = SITES.iter().map(|site| (fits(said, site.0), site)).max_by_key(|(fit, _)| *fit)?;
    if best.0 >= SURE {
        return Some((best.1 .0.to_string(), best.1 .1.to_string()));
    }
    // An address that was spelled out: "example.com".
    let fine = said.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    let parts: Vec<&str> = said.split('.').collect();
    let whole = parts.len() > 1 && parts.iter().all(|p| !p.is_empty()) && parts.last().is_some_and(|end| end.len() > 1);
    (fine && whole).then(|| (said.to_string(), format!("https://{said}/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quarter past four in the afternoon.
    const NOW: Clock = (16 * 60 + 15, 0);

    fn order(text: &str) -> Option<Order> {
        understand(text, NOW)
    }

    #[test]
    fn two_windows_side_by_side_is_said() {
        for text in ["side by side", "windows side by side", "شبابيك جنب بعض", "حط الشبابيك جنب بعض"] {
            let wanted = understand(text, NOW);
            assert!(matches!(wanted, Some(Order::Press(Act { does: Does::Side, .. }))), "{text}: {wanted:?}");
        }
    }

    #[test]
    fn the_dock_opens_and_closes_by_voice() {
        for (text, on) in [("open the dock", true), ("show dock", true), ("افتح الدوك", true), ("close the dock", false), ("hide the dock", false), ("اقفل الدوك", false)] {
            let wanted = understand(text, NOW);
            assert!(matches!(wanted, Some(Order::Press(Act { does: Does::Dock(said), .. })) if *said == on), "{text}: {wanted:?}");
        }
    }

    #[test]
    fn it_hears_its_name() {
        for (text, rest) in [
            ("Hey Nimbus, open Brave.", "open Brave."),
            ("hi nimbus open the settings", "open the settings"),
            ("Hey, Nimbus! Open Brave", "Open Brave"),
            ("هاي نمبس، افتح بريف", "افتح بريف"),
            ("هاي نيمبوس افتح بريف", "افتح بريف"),
            ("هاينمبس افتح بريف", "افتح بريف"),
            ("يا نمبس شغل الأغنية", "شغل الأغنية"),
            ("Hey Nim bus, next song", "next song"),
            ("هاي نيم بس وطي الصوت", "وطي الصوت"),
            ("Hey Nimbus", ""),
        ] {
            let heard = called(text).unwrap_or_else(|| panic!("{text}"));
            assert!(heard.sure, "{text}");
            assert_eq!(heard.rest, rest);
        }
        // Without a greeting, or not quite the name: less certain.
        for (text, rest) in [("Nimbus, open Brave", "open Brave"), ("نمبس افتح بريف", "افتح بريف"), ("Hey Nimbles, open Brave", "open Brave"), ("هاي نبس افتح بريف", "افتح بريف")] {
            assert_eq!(called(text), Some(Called { sure: false, rest }), "{text}");
        }
        for text in ["Open Brave", "I like Nimbus", "Hey Nina, how are you?", "يا نبيل افتح الباب", "هاي يا جماعة", "Nimble fingers", "يا ناس", "", "...", "Hey", "Number seven", "نفسي أنام"] {
            assert_eq!(called(text), None, "{text}");
        }
    }

    #[test]
    fn long_sentences_are_not_mistaken() {
        for (text, wanted) in [
            ("خلاص مش عايز التايمر ده", Order::TimerOff),
            ("I don't want the timer", Order::TimerOff),
            ("المغرب بيأذن الساعة كام", Order::Prayer),
            ("وريني جدول الماتشات بتاع النهارده", Order::Show(Panel::Matches)),
            ("افتح مواعيد المباريات", Order::Show(Panel::Matches)),

            ("volume one", Order::Volume(Level::To(0.01))),
        ] {
            assert_eq!(order(text), Some(wanted), "{text}");
        }
        assert_eq!(understand_all("make it quieter and skip this one", NOW), [Order::Volume(Level::Down), Order::Next]);
    }

    #[test]
    fn apps_are_opened() {
        for (text, name) in [
            ("open Brave", "brave"),
            ("Open Brave, please.", "brave"),
            ("Can you open the Visual Studio Code app now", "visual studio code app"),
            ("launch Steam", "steam"),

            ("افتح بريف", "بريف"),
            ("افتحلي بريف لو سمحت", "بريف"),
            ("ممكن تفتح برنامج سبوتيفاي", "سبوتيفاي"),
            ("اوبن بريف", "بريف"),
            ("عايزك تفتح يوتيوب", "يوتيوب"),
            ("افتحي الإعدادات", "الاعدادات"),
        ] {
            assert_eq!(understand_all(text, NOW), [Order::Open(name.into())], "{text}");
        }
        for (text, name) in [
            ("play Spotify", "Spotify"),
            ("شغل ديسكورد", "ديسكورد"),
            ("شغلي أغنية بحبك يا ليلى", "بحبك يا ليلى"),
            ("play the song Red Boat", "Red Boat"),
            ("هات لي المغني جورج وسوف", "جورج وسوف"),
            ("هاتلي أغاني أم كلثوم", "أم كلثوم"),
            ("شغل المطرب علي الحجار", "علي الحجار"),
            ("افتحلي الفنان محمد منير", "محمد منير"),
            ("play songs by Adele", "Adele"),
        ] {
            assert_eq!(order(text), Some(Order::Song(name.into())), "{text}");
        }
        for (text, name) in [
            ("افتح لي قناة عمرو شريف", "عمرو شريف"),
            ("ادخل على قناة الجزيرة على يوتيوب", "الجزيرة"),
            ("open the channel of Red Boat", "Red Boat"),
            ("open Sara's channel", "Sara"),
        ] {
            assert_eq!(understand_all(text, NOW), [Order::Channel(name.into())], "{text}");
        }
        assert_eq!(order("افتح الماتشات"), Some(Order::Show(Panel::Matches)));
        assert_eq!(order("show my notifications"), Some(Order::Show(Panel::Notices)));
        for text in ["open", "افتح", "how are you", "عامل ايه", "", "the door is open"] {
            assert_eq!(order(text), None, "{text}");
        }
    }

    #[test]
    fn keys_and_windows() {
        for act in ACTS.iter().chain(&LEAVE) {
            for phrase in act.said {
                assert_eq!(plain(phrase), *phrase, "as it is compared");
                assert_eq!(order(phrase), Some(Order::Press(act)), "{phrase}");
            }
        }
        for (text, en) in [
            ("open a new tab, please", "New tab"),
            ("افتحلي تاب جديدة", "New tab"),
            ("اقفل التاب دي", "Close tab"),
            ("اعمل ريفريش للصفحة", ""),
            ("اعمل ريفريش", "Refresh"),
            ("ارجع لورا", "Back"),
            ("انزل تحت شوية", "Down"),
            ("press Enter", "Enter"),
            ("send it", "Enter"),
            ("ابعتها", "Enter"),
            ("دوس على انتر", "Enter"),
            ("انسخ الكلام ده", "Copy"),
            ("وريني سطح المكتب", "Desktop"),
            ("صغر الشباك", "Smaller"),
            ("اقفل البرنامج ده", "Closes"),
            ("اطفي الجهاز", "Shuts down"),
            ("اعمل ريستارت للجهاز", ""),
            ("restart the computer", "Restarts"),
            // Something else is meant, or the opposite.
            ("don't shut down", ""),
            ("متطفيش الجهاز", ""),
            ("اقفل برنامج بريف", ""),
        ] {
            let found = match order(text) {
                Some(Order::Press(act)) => act.en,
                _ => "",
            };
            assert_eq!(found, en, "{text}");
        }
        assert_eq!(question("عاصمة فرنسا إيه"), Some(Order::Search("عاصمة فرنسا إيه".into(), Place::Google)));
        assert_eq!(question("يعني إيه بركان"), Some(Order::Search("يعني إيه بركان".into(), Place::Google)));
        for text in ["What else are you doing?", "أهلا وسهلا بيك", "انت عامل ايه", "ايه ده"] {
            assert_eq!(question(text), None, "{text}");
        }
    }

    #[test]
    fn it_writes_what_is_said() {
        for (text, written) in [
            ("write I am on my way.", "I am on my way."),
            ("Type: hello there, how are you?", "hello there, how are you?"),
            ("right, I will be there", "I will be there"),
            ("write a message saying I will be late", "I will be late"),
            ("اكتب أنا جاي في الطريق، استنّاني.", "أنا جاي في الطريق، استنّاني."),
            ("اكتبلي رسالة: وحشتني يا صاحبي", "وحشتني يا صاحبي"),
            ("اكتب افتح الباب وتعالى", "افتح الباب وتعالى"),
            ("اكتب", ""),
        ] {
            assert_eq!(understand_all(text, NOW), [Order::Write(written.into())], "{text}");
        }
        assert_eq!(order("اكتب مهمة أشتري عيش"), Some(Order::Task("أشتري عيش".into())));
        assert_eq!(order("close Spotify"), Some(Order::Close("spotify".into())));
        assert_eq!(order("اقفل بريف"), Some(Order::Close("بريف".into())));
    }

    #[test]
    fn messages_go_to_someone() {
        let to = |name: &str, text: &str| Order::Message(name.into(), text.into());
        let open = |name: &str| Order::Open(name.into());
        for (text, orders) in [
            (
                "افتح لي بريف وادخل لي على واتساب ويب وادخل على بابا واكتب له هتيجي امتى",
                vec![open("بريف"), to("بابا", "هتيجي امتى")],
            ),
            ("افتح بريف، وادخل على واتساب، وادخل على أحمد علي واكتبله أنا جاي وهجيب عيش", vec![open("بريف"), to("أحمد علي", "أنا جاي وهجيب عيش")]),
            ("ادخل على علي واكتب له صباح الخير", vec![to("علي", "صباح الخير")]),
            ("ابعت لماما أنا وصلت البيت", vec![to("ماما", "أنا وصلت البيت")]),
            ("ابعت رسالة لمحمد حسن قوله هتأخر شوية", vec![to("محمد حسن", "هتأخر شوية")]),
            ("ابعت للمدير على الواتساب انا تعبان النهارده", vec![to("المدير", "انا تعبان النهارده")]),
            ("افتح الواتساب واكتب لبابا وحشتني", vec![to("بابا", "وحشتني")]),
            ("ادخل على واتساب وادخل على سارة", vec![to("سارة", "")]),
            ("ادخل على شات بابا وقول له أنا جاي في الطريق", vec![to("بابا", "أنا جاي في الطريق")]),
            ("ادخل لي على شات أحمد علي وقوله هكلمك بالليل", vec![to("أحمد علي", "هكلمك بالليل")]),
            ("افتح واتساب وادخل على شات ماما وقول لها وصلت", vec![to("ماما", "وصلت")]),
            ("افتح شات سارة", vec![to("سارة", "")]),
            ("go to Dad's chat and tell him I am late", vec![to("Dad", "I am late")]),
            ("open the chat with Sara", vec![to("Sara", "")]),
            ("Open Brave, go to WhatsApp Web, go to Dad and write to him when are you coming?", vec![open("brave"), to("Dad", "when are you coming?")]),
            ("text Sara I am on my way", vec![to("Sara", "I am on my way")]),
            ("send a message to Dad saying I will be late", vec![to("Dad", "I will be late")]),
            ("send Dad a message that dinner is ready", vec![to("Dad", "dinner is ready")]),
            // These say nothing about a person.
            ("اكتب لو سمحت الباب مفتوح", vec![Order::Write("لو سمحت الباب مفتوح".into())]),
            ("ادخل على يوتيوب", vec![open("يوتيوب")]),
            ("افتح شات جي بي تي", vec![open("شات جي بي تي")]),
            ("افتح واتساب ويب", vec![open("واتساب ويب")]),
            ("افتح واتساب واكتب أهلا", vec![open("واتساب"), Order::Write("أهلا".into())]),
            ("ده رقم بابا", vec![Order::Number("بابا".into())]),
            ("this is Dad's number", vec![Order::Number("Dad".into())]),
            ("احفظ الرقم ده باسم أحمد علي", vec![Order::Number("أحمد علي".into())]),
        ] {
            assert_eq!(understand_all(text, NOW), orders, "{text}");
        }
        for text in ["أهلا نمبس افتح بريف", "إزيك يا نمبس، افتح بريف", "ازيك نمبس افتح بريف", "Hello Nimbus, open Brave"] {
            assert!(called(text).is_some_and(|c| c.sure && !c.rest.is_empty()), "{text}");
        }
        assert_eq!(called_later("I will be there. Hey Nimbus, open Brave").unwrap().rest, "open Brave");
        assert!(called_later("Look at Nimbus, open Brave").is_none());
        assert_eq!(site("واتساب ويب").unwrap().0, "WhatsApp");
    }

    #[test]
    fn one_after_the_other() {
        let open = |name: &str| Order::Open(name.into());
        for (text, orders) in [
            ("ستوب ذا سونج", vec![Order::Pause]),
            ("stob ze song", vec![Order::Pause]),
            ("tell me a story", vec![]),
            ("نيكست سونج", vec![Order::Next]),
            ("افتح بريف ووقف الأغنية", vec![open("بريف"), Order::Pause]),
            ("open Spotify and turn the volume up", vec![open("spotify"), Order::Volume(Level::Up)]),
            ("Open Brave. Next song.", vec![open("brave"), Order::Next]),
            ("افتح سبوتيفاي وشغل الأغنية", vec![open("سبوتيفاي"), Order::Play]),
            ("افتح بريف وخلي الصوت على 30 وبعدين اقفل المايك", vec![open("بريف"), Order::Volume(Level::To(0.3)), Order::Mic(false)]),
            ("افتح المفكرة واكتب أهلا وسهلا", vec![open("المفكره"), Order::Write("أهلا وسهلا".into())]),
            ("open Command and Conquer", vec![open("command and conquer")]),
            ("افتح وورد", vec![open("وورد")]),
            ("خلي الصوت خمسة وعشرين", vec![Order::Volume(Level::To(0.25))]),
            ("remind me in 5 minutes to open the door and call mom", vec![Order::Remind(300, "Open the door and call mom".into())]),
            ("open Brave, please", vec![open("brave")]),
            ("hello and good night", vec![]),
        ] {
            assert_eq!(understand_all(text, NOW), orders, "{text}");
        }
    }

    #[test]
    fn the_song_and_the_volume() {
        use Level::*;
        for (text, wanted) in [
            ("play", Order::Play),
            ("play the music", Order::Play),
            ("شغل الأغنية", Order::Play),
            ("شغل المزيكا", Order::Play),
            ("كمل", Order::Play),
            ("pause", Order::Pause),
            ("stop the music", Order::Pause),
            ("وقف الأغنية", Order::Pause),
            ("اوقف", Order::Pause),
            ("stop the song", Order::Pause),
            ("stop this song", Order::Pause),
            ("stop the son", Order::Pause),
            ("stop the sound", Order::Pause),
            ("stop it", Order::Pause),
            ("شغل اللي بعدها", Order::Next),
            ("stop playing", Order::Pause),
            ("turn the music off", Order::Pause),
            ("turn off the music", Order::Pause),
            ("turn the music on", Order::Play),
            ("turn down the music", Order::Volume(Down)),
            ("وقف الأغنية دي", Order::Pause),
            ("وأّف الأغنية", Order::Pause),
            ("وقف لغنية", Order::Pause),
            ("وقفلي الأغنية اللي شغالة دلوقتي", Order::Pause),
            ("وقف الصوت", Order::Pause),
            ("اقفل الأغنية", Order::Pause),
            ("أفل الأغنية", Order::Pause),
            ("اطفي المزيكا", Order::Pause),
            ("خلي الأغنية تقف", Order::Pause),
            ("وقف الأغنية يا نمبس", Order::Pause),
            ("شغل أي حاجة", Order::Play),
            ("next song", Order::Next),
            ("skip this song", Order::Next),
            ("الأغنية اللي بعدها", Order::Next),
            ("غير الأغنية", Order::Next),
            ("previous song", Order::Previous),
            ("هات الأغنية اللي قبلها", Order::Previous),
            ("volume 40", Order::Volume(To(0.4))),
            ("Set the volume to 40%.", Order::Volume(To(0.4))),
            ("set the volume to twenty five", Order::Volume(To(0.25))),
            ("خلي الصوت على 30", Order::Volume(To(0.3))),
            ("خلي الصوت خمسة وعشرين", Order::Volume(To(0.25))),
            ("الصوت على النص", Order::Volume(To(0.5))),
            ("علي الصوت على الآخر", Order::Volume(To(1.0))),
            ("turn the volume up", Order::Volume(Up)),
            ("turn it down", Order::Volume(Down)),
            ("louder", Order::Volume(Up)),
            ("علي الصوت", Order::Volume(Up)),
            ("عليّ الصوت شوية", Order::Volume(Up)),
            ("وطي الصوت", Order::Volume(Down)),
            ("وطّي شوية", Order::Volume(Down)),
            ("mute", Order::Mute(true)),
            ("اكتم الصوت", Order::Mute(true)),
            ("اقفل الصوت", Order::Mute(true)),
            ("unmute", Order::Mute(false)),
            ("افتح الصوت", Order::Mute(false)),
            ("brightness 70", Order::Light(To(0.7))),
            ("قلل الإضاءة", Order::Light(Down)),
            ("زود النور", Order::Light(Up)),
            ("mute the microphone", Order::Mic(false)),
            ("اقفل المايك", Order::Mic(false)),
            ("افتح المايك", Order::Mic(true)),
            ("unmute the mic", Order::Mic(true)),
        ] {
            assert_eq!(order(text), Some(wanted), "{text}");
        }
    }

    #[test]
    fn the_sound_goes_somewhere_else() {
        for (text, name) in [
            ("switch the sound to the speakers", "speakers"),
            ("switch to headphones", "headphones"),
            ("play the sound on the screen", "screen"),
            ("خلي الصوت على الشاشة", "الشاشه"),
            ("خلي الصوت من السماعة", "السماعه"),
            ("حول الصوت للشاشة", "الشاشه"),
            ("شغل الصوت على السبيكر", "السبيكر"),
            ("switch the sound to Arctis", "arctis"),
            ("خلي الصوت على اف اكس ساوند", "اف اكس ساوند"),
        ] {
            assert_eq!(order(text), Some(Order::Output(name.into())), "{text}");
        }
    }

    #[test]
    fn the_rest_of_the_orders() {
        for (text, wanted) in [
            ("lock the computer", Order::Lock),
            ("lock", Order::Lock),
            ("اقفل الجهاز", Order::Lock),
            ("take a screenshot", Order::Screenshot),
            ("خد سكرين شوت", Order::Screenshot),
            ("what time is it?", Order::Time),
            ("الساعة كام", Order::Time),
            ("what's the weather", Order::Weather),
            ("الجو عامل إيه النهارده", Order::Weather),
            ("الصلاة الجاية إمتى", Order::Prayer),
            ("when is the next prayer", Order::Prayer),
            ("set a timer for 10 minutes", Order::Timer(10)),
            ("تايمر ربع ساعة", Order::Timer(15)),
            ("شغل المؤقت 25 دقيقة", Order::Timer(25)),
            ("اعمل تايمر ساعة ونص", Order::Timer(90)),
            ("stop the timer", Order::TimerOff),
            ("وقف التايمر", Order::TimerOff),
            ("add a task: call the bank", Order::Task("Call the bank".into())),
            ("ضيف مهمة أشتري عيش ولبن", Order::Task("أشتري عيش ولبن".into())),
            ("take a note: the code is 42", Order::Note("The code is 42".into())),
            ("note call the bank", Order::Note("Call the bank".into())),
            ("سجل ملاحظة رقم الشقة 12", Order::Note("رقم الشقة 12".into())),
            ("ملاحظة أشتري لبن", Order::Note("أشتري لبن".into())),
            ("إيه اللي مبطّأ الجهاز", Order::Busy),
            ("الجهاز بطيء ليه", Order::Busy),
            ("why is my computer slow", Order::Busy),
            ("what is slowing down my PC", Order::Busy),
            ("search for cheap flights", Order::Search("cheap flights".into(), Place::Here)),
            ("search Google for cheap flights", Order::Search("cheap flights".into(), Place::Google)),
            ("search YouTube for lofi music", Order::Search("lofi music".into(), Place::YouTube)),
            ("دور على مطعم سمك", Order::Search("مطعم سمك".into(), Place::Here)),
            ("ابحث في يوتيوب عن طريقة عمل الكشري", Order::Search("طريقة عمل الكشري".into(), Place::YouTube)),
            ("دور على جورج وسوف في سبوتيفاي", Order::Search("جورج وسوف".into(), Place::Spotify)),
            ("شغل بحبك يا ليلى على يوتيوب", Order::Search("بحبك يا ليلى".into(), Place::YouTube)),
            ("play Red Boat on Spotify", Order::Search("Red Boat".into(), Place::Spotify)),
        ] {
            assert_eq!(order(text), Some(wanted), "{text}");
        }
    }

    #[test]
    fn it_knows_what_is_around() {
        for (text, wanted) in [
            ("اقفل الإشعارات", Order::Quiet(true)),
            ("turn off notifications", Order::Quiet(true)),
            ("mute the notifications", Order::Quiet(true)),
            ("شغل الإشعارات تاني", Order::Quiet(false)),
            ("turn notifications on", Order::Quiet(false)),
            ("افتح الإشعارات", Order::Show(Panel::Notices)),
            ("صباح الخير", Order::Morning),
            ("good morning", Order::Morning),
            ("عندي إيه النهارده", Order::Morning),
            ("الهارد مليان من إيه", Order::Disk),
            ("what is taking up space on my disk", Order::Disk),
            ("وريني أكبر الملفات", Order::Disk),
            ("ترجم ده", Order::Selected(Edit::Translate(None))),
            ("ترجملي الكلام ده بالإنجليزي", Order::Selected(Edit::Translate(Some(false)))),
            ("translate this to Arabic", Order::Selected(Edit::Translate(Some(true)))),
            ("لخصه", Order::Selected(Edit::Shorten)),
            ("لخّصلي النص ده", Order::Selected(Edit::Shorten)),
            ("صلّحه", Order::Selected(Edit::Correct)),
            ("fix the spelling", Order::Selected(Edit::Correct)),
            ("افتح التحميلات", Order::Show(Panel::Shelf)),
        ] {
            assert_eq!(order(text), Some(wanted), "{text}");
        }
        for text in ["إيه اللي على شاشتي", "اشرحلي الإيرور ده", "what does this error mean", "بص على الصورة دي وقولي فيها إيه"] {
            assert_eq!(order(text), Some(Order::Screen(text.into())), "{text}");
        }
        for text in ["translate good evening into French", "fix my car", "زود الإضاءة على الشاشة", "حول الصوت على الشاشة"] {
            let other = matches!(order(text), Some(Order::Selected(_) | Order::Screen(_) | Order::Quiet(_)));
            assert!(!other, "{text}");
        }
    }

    #[test]
    fn it_reminds_at_the_right_time() {
        let (min, hour) = (60, 3600);
        for (text, seconds, what) in [
            ("remind me in 20 minutes to drink water", 20 * min, "Drink water"),
            ("Remind me to call mom at 7.", 2 * hour + 45 * min, "Call mom"),
            ("remind me at 7:30 pm to call mom", 3 * hour + 15 * min, "Call mom"),
            ("remind me to sleep at 3", 10 * hour + 45 * min, "Sleep"),
            ("remind me tomorrow at 9 to buy bread", 16 * hour + 45 * min, "Buy bread"),
            ("remind me in an hour and a half to stretch", 90 * min, "Stretch"),
            ("remind me in half an hour", 30 * min, ""),
            ("remind me at half past six to cook", 2 * hour + 15 * min, "Cook"),
            ("remind me tonight to lock the door", 4 * hour + 45 * min, "Lock the door"),
            ("فكرني بعد 20 دقيقة أشرب مية", 20 * min, "أشرب مية"),
            ("فكّرني بعد عشر دقايق أطفي الفرن", 10 * min, "أطفي الفرن"),
            ("فكرني كمان ربع ساعة", 15 * min, ""),
            ("فكرني بعد ساعة ونص أكلم ماما", 90 * min, "أكلم ماما"),
            ("فكرني بعد ساعتين", 2 * hour, ""),
            ("فكرني بعد خمسة وعشرين دقيقة أقوم", 25 * min, "أقوم"),
            ("فكرني أكلم ماما الساعة سبعة", 2 * hour + 45 * min, "أكلم ماما"),
            ("فكرني الساعة 7 ونص أكلم ماما", 3 * hour + 15 * min, "أكلم ماما"),
            ("فكرني الساعة تمانية إلا ربع أنزل", 3 * hour + 30 * min, "أنزل"),
            ("فكرني بكرة الساعة 9 الصبح أروح البنك", 16 * hour + 45 * min, "أروح البنك"),
            ("ذكرني بكرة أدفع الفاتورة", 16 * hour + 45 * min, "أدفع الفاتورة"),
            ("فكرني بعد بكرة الساعة 5 أسافر", 48 * hour + 45 * min, "أسافر"),
        ] {
            assert_eq!(order(text), Some(Order::Remind(seconds, what.into())), "{text}");
        }
        assert_eq!(order("remind me to call mom"), Some(Order::RemindWhen));
        assert_eq!(order("فكرني أكلم ماما"), Some(Order::RemindWhen));
        // The seconds of this minute are over already.
        assert_eq!(understand("remind me at 16:20", (16 * 60 + 15, 40)), Some(Order::Remind(260, String::new())));
        assert_eq!(reminder("buy bread at 7", NOW), None, "only when it is asked for");
    }

    #[test]
    fn names_are_found_in_both_languages() {
        for (said, name) in [
            ("brave", "Brave"),
            ("بريف", "Brave"),
            ("كروم", "Google Chrome"),
            ("جوجل كروم", "Google Chrome"),
            ("ديسكورد", "Discord"),
            ("سبوتيفاي", "Spotify"),
            ("سبوتيفاست", "Spotifast"),
            ("ستيم", "Steam"),
            ("الواتساب", "WhatsApp"),
            ("واتس", "WhatsApp"),
            ("تليجرام", "Telegram Desktop"),
            ("فوتوشوب", "Adobe Photoshop 2025"),
            ("اكسل", "Excel"),
            ("باوربوينت", "PowerPoint"),
            ("الاعدادات", "Settings"),
            ("visual studio code", "Visual Studio Code"),
            ("visual studio", "Visual Studio Code"),
            ("فالورانت", "VALORANT"),
            ("الملفات", "RustyFiles"),
            ("obs", "OBS Studio"),
        ] {
            assert!(fits(said, name) >= LIKELY, "{said} is {name}: {}", fits(said, name));
        }
        for (said, name) in [("بريف", "Discord"), ("الباب", "Brave"), ("word", "WordPad"), ("steam", "Store"), ("ستيم", "System Information"), ("edge", "Google Chrome")] {
            assert!(fits(said, name) < SURE, "{said} is not {name}: {}", fits(said, name));
        }
        // The whole name is better than a part of another one.
        assert!(fits("visual studio", "Visual Studio") > fits("visual studio", "Visual Studio Code"));
        assert!(fits("chrome", "Google Chrome") > fits("chrome", "Chrome Remote Desktop Host"));
        assert_eq!(site("يوتيوب").unwrap().1, "https://www.youtube.com/");
        assert_eq!(site("example.com").unwrap().1, "https://example.com/");
        assert!(site("door").is_none() && site("a.").is_none() && site("..").is_none() && site("الباب").is_none());
    }

    #[test]
    fn all_words_are_written_as_they_are_compared() {
        let verbs = [OPEN, ENTER, SEND, PLAY, HALT, CLOSE, HUSH, HEAR, UP, DOWN, REMIND, ADD, FIND, LOCK, WRITE, SHUT];
        for root in verbs.iter().flat_map(|v| v.0.iter().chain(v.1)) {
            assert_eq!(plain(root), *root);
        }
        for (word, _) in CALLED {
            assert_eq!(plain(word), word);
        }
        assert_eq!((distance("nmbs", "nmbs"), distance("nbs", "nmbs"), distance("", "ab")), (0, 1, 2));
        assert_eq!(["Brave", "بريف", "Chrome", "كروم", "Excel", "اكسل"].map(sounds), ["brf", "brf", "krm", "krm", "ksl", "ksl"]);
    }
}
