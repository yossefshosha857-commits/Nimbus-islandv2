// Lyrics of the song that is playing. They come from lrclib.net, a free service
// that needs no account. Only the title and the artist are sent, and only when
// what is playing looks like a song. Nothing is written to the disk.

use std::thread;
use std::time::Duration;

use windows::core::HSTRING;
use windows::Data::Json::{JsonArray, JsonObject};

use crate::system::MediaInfo;
use crate::web::{self, Offline, Reply};

/// What is playing, as Windows reports it.
#[derive(Clone, Debug)]
pub struct Song {
    title: String,
    artist: String,
    /// Seconds.
    duration: f64,
    /// Reported by a music player, so title and artist are exactly that. A
    /// browser reports the title of a video and the name of its channel.
    exact: bool,
}

/// Players report the length a little later or not to the same fraction.
impl PartialEq for Song {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && (self.duration - other.duration).abs() <= 2.0
    }
}

pub struct Line {
    /// Seconds from the start of the song. 0 when the lyrics have no times.
    pub at: f64,
    /// Empty while nobody sings.
    pub text: String,
}

pub struct Lyrics {
    /// The lines come with times that fit this recording.
    pub timed: bool,
    pub lines: Vec<Line>,
}

/// Lines appear this much early, so they can be read in time.
const LEAD: f64 = 0.2;
/// Seconds two recordings of the same length may differ.
const SAME_LENGTH: f64 = 3.0;
const MAX_LINES: usize = 400;

impl Lyrics {
    /// The line that is being sung.
    pub fn line_at(&self, position: f64) -> Option<usize> {
        if !self.timed {
            return None;
        }
        self.lines.partition_point(|l| l.at <= position + LEAD).checked_sub(1)
    }

    /// Seconds until the next line.
    pub fn next_in(&self, position: f64) -> Option<f64> {
        if !self.timed {
            return None;
        }
        let next = self.lines.partition_point(|l| l.at <= position + LEAD);
        Some(self.lines.get(next)?.at - LEAD - position)
    }

    /// A line in parts of this width at most, and when each of them is sung, as far
    /// as their lengths tell.
    pub fn parts(&self, line: usize, room: f32, width: impl FnMut(&str) -> f32) -> Vec<Line> {
        let Line { at, text } = &self.lines[line];
        let texts = split(text, room, width);
        let letters = |text: &str| text.chars().count() as f64;
        let all: f64 = texts.iter().map(|t| letters(t)).sum();
        // The silence after a line does not belong to it.
        let next = self.lines.get(line + 1).map_or(f64::MAX, |l| l.at - at);
        let each = next.min(all * SLOW) / all.max(1.0);
        let mut at = *at;
        let part = |text: String| {
            let part = Line { at, text };
            at += letters(&part.text) * each;
            part
        };
        texts.into_iter().map(part).collect()
    }
}

/// Seconds that a letter takes in a slow song.
const SLOW: f64 = 0.13;

/// Break a text between two words, into parts of about the same width.
fn split(text: &str, room: f32, mut width: impl FnMut(&str) -> f32) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let all = width(text);
    let mut parts = Vec::new();
    for count in ((all / room).ceil() as usize).clamp(1, words.len().max(1))..=words.len() {
        let wanted = all / count as f32;
        parts = vec![String::new()];
        for word in &words {
            let left = count - parts.len();
            let last = parts.last_mut().unwrap();
            if last.is_empty() {
                last.push_str(word);
                continue;
            }
            let longer = format!("{last} {word}");
            if left > 0 && width(&longer) - wanted > wanted - width(last) {
                parts.push(word.to_string());
            } else {
                *last = longer;
            }
        }
        if parts.iter().all(|part| width(part) <= room) {
            break;
        }
    }
    parts
}

/// What is sung at this moment: a line, and which part of it if it is a long one.
pub fn part_at(parts: &[Line], position: f64) -> usize {
    parts.partition_point(|p| p.at <= position + LEAD).saturating_sub(1)
}

/// Seconds until the next part of a long line.
pub fn next_part_in(parts: &[Line], position: f64) -> Option<f64> {
    parts.iter().map(|p| p.at - LEAD - position).find(|wait| *wait > 0.0)
}

// ---------------------------------------------------------------------------
// What is playing
// ---------------------------------------------------------------------------

const BROWSERS: &[&str] = &[
    "chrome", "chromium", "edge", "brave", "firefox", "opera", "vivaldi", "librewolf", "waterfox",
    "floorp", "thorium", "whale", "comet", "duckduckgo", "maxthon", "youtube",
];

/// Browsers report the title of a video and the name of its channel. Every
/// other program is taken for a music player.
pub fn is_browser(source: &str) -> bool {
    let name = source.to_lowercase();
    // Firefox calls itself by a long number.
    let number = name.len() >= 12 && name.bytes().all(|b| b.is_ascii_hexdigit());
    number || name == "arc" || name == "zen" || BROWSERS.iter().any(|b| name.contains(b))
}

/// Words that only occur in the titles of music videos.
const SONG_WORDS: &[&str] = &[
    "official video", "official audio", "official music", "music video", "official visualizer",
    "lyric", "visualizer", "remix", " ft.", " ft ", " feat.", " feat ", "prod.", "prod by",
    "اغنية", "أغنية", "اغنيه", "أغنيه", "كليب", "مهرجان", "كلمات", "شيلة", "نشيد",
];

/// Additions to a title that are not part of the name of the song.
const NOISE: &[&str] = &[
    "official", "officiel", "video", "audio", "lyric", "lyrics", "visualizer", "visualiser",
    "remaster", "remastered", "hd", "hq", "4k", "mv", "clip", "explicit", "حصريا", "حصري", "كليب", "فيديو",
    "كلمات", "الرسمي", "رسمي", "أوفيشال", "اوفيشال", "اغنية", "أغنية", "اغنيه", "أغنيه",
];
/// The same, but only between brackets.
const BRACKET_NOISE: &[&str] = &["live", "music", "ft", "feat", "featuring", "prod", "with", "version", "edit"];
/// The name of the song ends before these.
const CUT: &[&str] = &["ft", "feat", "featuring", "prod"];

impl Song {
    /// None when it does not look like a song.
    pub fn of(m: &MediaInfo) -> Option<Song> {
        let exact = !is_browser(&m.source_label);
        let title = m.title.trim();
        let mut artist = m.artist.trim();
        if !artist.contains(' ') && artist.contains('.') && !exact {
            artist = ""; // A browser reports the address when it knows no name.
        }
        let long_enough = m.has_session && (45.0..=1200.0).contains(&m.duration);
        if title.is_empty() || !long_enough {
            return None;
        }
        if exact {
            let named = !artist.is_empty() || split_name(title).is_some();
            return named.then(|| Song::new(title, artist, m.duration, true));
        }
        // Most of what browsers play is not music. Look for signs of a song.
        let lower = title.to_lowercase();
        let channel = artist.to_lowercase();
        let song = !m.album.trim().is_empty()
            || channel.ends_with("- topic")
            || channel.ends_with("vevo")
            || SONG_WORDS.iter().any(|w| lower.contains(w))
            || split_name(title).is_some();
        song.then(|| Song::new(title, artist, m.duration, !m.album.trim().is_empty()))
    }

    fn new(title: &str, artist: &str, duration: f64, exact: bool) -> Song {
        Song { title: title.into(), artist: artist.into(), duration, exact }
    }

    /// Possible readings of the title as (artist, song), the likeliest first.
    fn names(&self) -> Vec<(String, String)> {
        let artist = clean_artist(&self.artist);
        let mut names = Vec::new();
        let mut swapped = Vec::new();
        if self.exact && !artist.is_empty() {
            // "Song - Remastered 2011", but not "Song - Part 2".
            let name = match split_name(&self.title) {
                Some((name, extra)) if words(&extra).any(|w| is_in(NOISE, w) || is_in(BRACKET_NOISE, w)) => name,
                _ => self.title.clone(),
            };
            names.push((artist.clone(), clean(&name)));
        }
        // Some titles give the name in two alphabets.
        for part in self.title.split(['|', '｜', '•']).flat_map(split_alphabets) {
            match split_name(&part) {
                Some((a, b)) => {
                    let (a, b) = (clean(&a), clean(&b));
                    names.push((clean_artist(&a), b.clone()));
                    swapped.push((clean_artist(&b), a));
                }
                None => names.push((artist.clone(), clean(&part))),
            }
        }
        names.append(&mut swapped);
        let mut seen: Vec<(String, String)> = Vec::new();
        names.retain(|(a, t)| {
            let key = (plain(a), plain(t));
            let new = !key.1.is_empty() && !seen.contains(&key);
            seen.push(key);
            new
        });
        names.truncate(4);
        names
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty())
}

fn is_in(list: &[&str], word: &str) -> bool {
    list.contains(&word.to_lowercase().as_str())
}

/// "Artist - Song" as its two parts.
fn split_name(text: &str) -> Option<(String, String)> {
    let (a, b) = [" - ", " – ", " — "].iter().find_map(|s| text.split_once(s))?;
    let (a, b) = (a.trim(), b.trim());
    (!a.is_empty() && !b.is_empty()).then(|| (a.to_string(), b.to_string()))
}

/// "Artist - Song" given twice in a row, in Latin and in Arabic letters. Other
/// texts stay in one piece.
fn split_alphabets(text: &str) -> Vec<String> {
    let mut runs: Vec<(bool, String)> = Vec::new();
    for word in text.split_whitespace() {
        let letter = word.chars().find(|c| c.is_alphabetic());
        let arabic = letter.map(|_| is_arabic(word));
        match runs.last_mut() {
            Some((kind, run)) if arabic.is_none_or(|a| a == *kind) => {
                run.push(' ');
                run.push_str(word);
            }
            _ => runs.push((arabic.unwrap_or(false), word.to_string())),
        }
    }
    let named: Vec<String> = runs.iter().filter(|r| split_name(&r.1).is_some()).map(|r| r.1.clone()).collect();
    if runs.len() > 1 && !named.is_empty() {
        named
    } else {
        vec![text.to_string()]
    }
}

/// The name of a song without "(Official Video)", "feat. …" and the like.
fn clean(text: &str) -> String {
    let mut open = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(['(', '[', '{', '【']) {
        let Some(end) = rest[start..].find([')', ']', '}', '】']).map(|e| start + e) else { break };
        let after = end + rest[end..].chars().next().map_or(1, char::len_utf8);
        open.push_str(&rest[..start]);
        let group = &rest[start..after];
        if !words(group).any(|w| is_in(NOISE, w) || is_in(BRACKET_NOISE, w)) {
            open.push_str(group);
        }
        rest = &rest[after..];
    }
    open.push_str(rest);

    let bare = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let mut list: Vec<&str> = open.split_whitespace().filter(|w| !w.starts_with('#')).collect();
    if let Some(cut) = list.iter().skip(1).position(|w| is_in(CUT, &bare(w))) {
        list.truncate(cut + 1);
    }
    while list.len() > 1 && list.last().is_some_and(|w| bare(w).is_empty() || is_in(NOISE, &bare(w))) {
        let last = list.pop();
        // "Official Music Video"
        if last.is_some_and(|w| is_in(&["video"], &bare(w))) && list.len() > 1 && list.last().is_some_and(|w| is_in(&["music"], w)) {
            list.pop();
        }
    }
    list.join(" ").trim_matches(['"', '“', '”', '«', '»', '\'']).trim().to_string()
}

/// The first artist, without what channels add to their names.
fn clean_artist(text: &str) -> String {
    let mut name = text.trim().to_string();
    if name.to_ascii_lowercase().ends_with("vevo") {
        // "TwoWordsVEVO"
        let mut spaced = String::new();
        for c in name[..name.len() - 4].chars() {
            if c.is_uppercase() && spaced.chars().last().is_some_and(char::is_lowercase) {
                spaced.push(' ');
            }
            spaced.push(c);
        }
        name = spaced;
    }
    if let Some(cut) = name.find(" - Topic") {
        name.truncate(cut);
    }
    let first = name.split([',', ';', '،']).next().unwrap_or("");
    let mut list: Vec<&str> = first.split_whitespace().collect();
    if let Some(cut) = list.iter().skip(1).position(|w| {
        is_in(&["&", "x", "ft", "ft.", "feat", "feat."], w)
    }) {
        list.truncate(cut + 1);
    }
    list.retain(|w| !is_in(&["official", "channel"], w));
    list.join(" ")
}

/// Other common spellings: no hamza on the alef, and one of the two forms of
/// the last letter.
fn spellings(text: &str) -> Vec<String> {
    let spell = |from: char, to: char| {
        let words = text.split_whitespace().map(|word| {
            let mut letters: Vec<char> =
                word.chars().map(|c| if matches!(c, 'أ' | 'إ' | 'آ') { 'ا' } else { c }).collect();
            if let Some(last) = letters.last_mut().filter(|c| **c == from) {
                *last = to;
            }
            letters.into_iter().collect::<String>()
        });
        words.collect::<Vec<_>>().join(" ")
    };
    let mut list = vec![spell('ي', 'ى'), spell('ى', 'ي')];
    list.dedup();
    list.retain(|t| t != text);
    list
}

fn is_arabic(text: &str) -> bool {
    text.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c))
}

/// Only the letters and digits, so that small differences do not matter.
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() && !matches!(c, 'ـ' | '\u{064B}'..='\u{0652}'))
        .map(|c| match c {
            'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
            'ى' => 'ي',
            'ة' => 'ه',
            'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (plain(a), plain(b));
    let short = a.chars().count().min(b.chars().count());
    !a.is_empty() && !b.is_empty() && (a == b || (short >= 4 && (a.contains(&b) || b.contains(&a))))
}

// ---------------------------------------------------------------------------
// Looking it up
// ---------------------------------------------------------------------------

/// Ask the service. `Ok(None)` means that it does not have the song.
pub fn find(song: &Song) -> Result<Option<Lyrics>, Offline> {
    let names = song.names();
    // Every way the artist is written, for example in Latin and Arabic letters.
    let mut artists: Vec<String> = names.iter().map(|n| n.0.clone()).collect();
    artists.push(clean_artist(&song.artist)); // Often only the name of a channel.
    artists.retain(|a| !a.is_empty());
    let mut untimed = None;
    let mut queries: Vec<(String, &(String, String))> = names
        .iter()
        .map(|name| {
            let (artist, track) = (encode(&name.0), encode(&name.1));
            let query = if artist.is_empty() {
                format!("q={track}")
            } else {
                format!("track_name={track}&artist_name={artist}")
            };
            (query, name)
        })
        .collect();
    if let Some(name) = names.first().filter(|n| !n.0.is_empty()) {
        // This also finds the words in other fields.
        queries.push((format!("q={}", encode(&format!("{} {}", name.0, name.1))), name));
    }
    // Last, only the name of the song. Its artist may be written differently.
    for name in names.iter().filter(|n| !n.0.is_empty()).take(2) {
        queries.push((format!("track_name={}", encode(&name.1)), name));
    }
    // Arabic is spelled in several ways, and the service compares every letter.
    let arabic = names.iter().find(|n| is_arabic(&n.1));
    let spellings: Vec<(String, String)> =
        arabic.iter().flat_map(|n| spellings(&n.1).into_iter().map(|t| (n.0.clone(), t))).collect();
    for name in &spellings {
        queries.push((format!("track_name={}", encode(&name.1)), name));
    }
    for (i, (query, name)) in queries.into_iter().take(8).enumerate() {
        if i > 0 {
            thread::sleep(PAUSE);
        }
        let reply = match search(&query) {
            Ok(reply) => reply,
            Err(_) if untimed.is_some() => break,
            Err(offline) => return Err(offline),
        };
        match choose(&parse_reply(&reply), name, &artists, song.duration) {
            Some(found) if found.timed => return Ok(Some(found)),
            Some(found) => untimed = untimed.or(Some(found)),
            None => {}
        }
    }
    Ok(untimed)
}

/// The service turns away programs that ask too quickly.
const PAUSE: Duration = Duration::from_millis(250);

fn search(query: &str) -> Result<String, Offline> {
    let ask = || web::get("lyrics-client/1.0", "lrclib.net", &format!("/api/search?{query}"));
    match ask()? {
        Reply::Text(text) => Ok(text),
        Reply::TooQuick => {
            thread::sleep(PAUSE * 8);
            match ask()? {
                Reply::Text(text) => Ok(text),
                Reply::TooQuick => Err(Offline),
            }
        }
    }
}

/// One entry of the reply.
struct Entry {
    track: String,
    artist: String,
    duration: f64,
    synced: String,
    plain: String,
}

fn parse_reply(text: &str) -> Vec<Entry> {
    let Ok(list) = JsonArray::Parse(&HSTRING::from(text)) else { return Vec::new() };
    let string = |o: &JsonObject, name: &str| {
        // Missing and null values give an empty text.
        o.GetNamedString(&HSTRING::from(name)).map(|v| v.to_string_lossy()).unwrap_or_default()
    };
    (0..list.Size().unwrap_or(0))
        .filter_map(|i| {
            let o = list.GetObjectAt(i).ok()?;
            Some(Entry {
                track: string(&o, "trackName"),
                artist: string(&o, "artistName"),
                duration: o.GetNamedNumber(&HSTRING::from("duration")).unwrap_or(0.0),
                synced: string(&o, "syncedLyrics"),
                plain: string(&o, "plainLyrics"),
            })
        })
        .collect()
}

/// The entry that fits best. Times are only used when the recording has the
/// same length, because lines at the wrong moment are worse than none.
fn choose(entries: &[Entry], (artist, track): &(String, String), artists: &[String], duration: f64) -> Option<Lyrics> {
    let off = |e: &Entry| (e.duration - duration).abs();
    let mut fitting: Vec<&Entry> = entries.iter().filter(|e| same_name(&e.track, track)).collect();
    fitting.sort_by(|a, b| off(a).total_cmp(&off(b)));
    let by_artist = |e: &Entry| artists.iter().any(|a| same_name(&e.artist, a));

    // Names in two alphabets cannot be compared. The length has to be exact then.
    let other_letters = |e: &Entry| artist.is_empty() || is_arabic(artist) != is_arabic(&e.artist);
    let maybe = |e: &Entry| off(e) <= 1.5 && other_letters(e);

    let timed = fitting.iter().filter(|e| off(e) <= SAME_LENGTH);
    let mut timed: Vec<_> = timed.filter(|e| by_artist(e) || maybe(e)).collect();
    timed.sort_by_key(|e| !by_artist(e));
    for entry in timed {
        let lines = parse_lrc(&entry.synced);
        if lines.iter().filter(|l| !l.text.is_empty()).count() >= 3 {
            return Some(Lyrics { timed: true, lines });
        }
    }
    for entry in fitting.into_iter().filter(|e| by_artist(e)) {
        let mut lines: Vec<Line> = if entry.plain.trim().is_empty() {
            parse_lrc(&entry.synced)
        } else {
            entry.plain.lines().map(|l| Line { at: 0.0, text: tidy(l) }).collect()
        };
        if lines.iter().filter(|l| !l.text.is_empty()).count() >= 3 {
            lines.truncate(MAX_LINES);
            lines.iter_mut().for_each(|l| l.at = 0.0);
            return Some(Lyrics { timed: false, lines });
        }
    }
    None
}

fn tidy(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

/// Read "[01:23.45] text". A line can have several times, and single words can
/// have their own, "<01:23.45>".
fn parse_lrc(text: &str) -> Vec<Line> {
    let time = |tag: &str| -> Option<f64> {
        let (minutes, seconds) = tag.split_once(':')?;
        let (minutes, seconds) = (minutes.trim().parse::<u32>().ok()?, seconds.trim().parse::<f64>().ok()?);
        (0.0..60.0).contains(&seconds).then_some(minutes as f64 * 60.0 + seconds)
    };
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            times.extend(time(tag));
            rest = after.trim_start();
        }
        let mut words = String::new();
        while let Some((before, after)) = rest.split_once('<') {
            words.push_str(before);
            match after.split_once('>').filter(|(tag, _)| time(tag).is_some()) {
                Some((_, tail)) => rest = tail,
                None => {
                    words.push('<');
                    rest = after;
                }
            }
        }
        words.push_str(rest);
        let words = tidy(&words);
        lines.extend(times.into_iter().map(|at| Line { at, text: words.clone() }));
    }
    lines.sort_by(|a, b| a.at.total_cmp(&b.at));
    lines.truncate(MAX_LINES);
    lines
}

/// Percent encoding for a value in an address.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_is_shown_in_parts() {
        // Every letter is one wide.
        let width = |text: &str| text.chars().count() as f32;
        assert_eq!(split("one boat", 10.0, width), ["one boat"]);
        assert_eq!(split("one little boat goes out to the harbour", 24.0, width), ["one little boat goes", "out to the harbour"]);
        let long = "one little boat goes out to the harbour and another one comes home again";
        let parts = split(long, 20.0, width);
        assert!(parts.iter().all(|p| width(p) <= 20.0), "{parts:?}");
        assert_eq!(parts.join(" "), long, "nothing is lost");
        assert_eq!(split("abcdefghijklmnop", 5.0, width), ["abcdefghijklmnop"], "one word stays whole");

        let line = |at, text: &str| Line { at, text: text.into() };
        let lyrics = Lyrics { timed: true, lines: vec![line(10.0, "one two six ten"), line(14.0, ""), line(90.0, "one two six ten")] };
        let parts = lyrics.parts(0, 8.0, width);
        assert_eq!(parts.iter().map(|p| (p.at, p.text.as_str())).collect::<Vec<_>>(), [(10.0, "one two"), (10.0 + 7.0 * SLOW, "six ten")]);
        assert_eq!((part_at(&parts, 10.0), part_at(&parts, 12.0)), (0, 1));
        assert_eq!(next_part_in(&parts, 12.0), None);
        assert!((next_part_in(&parts, 10.0).unwrap() - (7.0 * SLOW - LEAD)).abs() < 1e-9);
        // The next line comes soon, so both parts have to be sung before it.
        let quick = Lyrics { timed: true, lines: vec![line(10.0, "one two six ten"), line(11.0, "ha")] };
        assert_eq!(quick.parts(0, 8.0, width)[1].at, 10.5);
    }

    fn media(source: &str, title: &str, artist: &str, album: &str, duration: f64) -> MediaInfo {
        let mut m = MediaInfo::empty();
        m.has_session = true;
        m.playing = true;
        m.source_label = source.into();
        m.title = title.into();
        m.artist = artist.into();
        m.album = album.into();
        m.duration = duration;
        m
    }

    fn names(source: &str, title: &str, artist: &str) -> Vec<(String, String)> {
        Song::of(&media(source, title, artist, "", 200.0)).unwrap().names()
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    #[test]
    fn only_songs_are_looked_up() {
        let is_song = |m: MediaInfo| Song::of(&m).is_some();
        for (title, channel) in [
            ("The Paper Boats - Harbour Light (Official Video)", "The Paper Boats"),
            ("Harbour Light", "The Paper Boats - Topic"),
            ("Harbour Light", "PaperBoatsVEVO"),
            ("فرقة المركب - نور المينا", "فرقة المركب"),
            ("أغنية نور المينا", "قناة"),
        ] {
            assert!(is_song(media("Brave", title, channel, "", 200.0)), "{title}");
        }
        assert!(is_song(media("Chrome", "Harbour Light", "The Paper Boats", "First Tide", 200.0)));
        for player in ["Spotify", "spotifast", "Media Player", "SomePlayer"] {
            let song = Song::of(&media(player, "Harbour Light", "The Paper Boats", "", 200.0));
            assert!(song.is_some_and(|s| s.exact), "{player}");
        }
        for browser in ["Brave", "Edge", "308046B0AF4A39CB", "OperaStable", "Zen"] {
            assert!(!is_song(media(browser, "A holiday film", "Someone", "", 200.0)), "{browser}");
        }

        // Ordinary videos, films, short clips and pages without a name.
        assert!(!is_song(media("Brave", "How to fix a bicycle chain", "Workshop", "", 400.0)));
        assert!(!is_song(media("Brave", "A page", "video.example.com", "", 200.0)));
        assert!(!is_song(media("Brave", "The Paper Boats - Whole concert", "x", "", 5400.0)));
        assert!(!is_song(media("Spotify", "Harbour Light", "The Paper Boats", "", 20.0)));
        assert!(!is_song(media("Media Player", "recording 7", "", "", 200.0)));
        assert!(!is_song(MediaInfo::empty()));
    }

    #[test]
    fn names_are_read_from_video_titles() {
        let got = names("Brave", "The Paper Boats - Harbour Light (Official Music Video) [4K]", "PaperBoatsVEVO");
        assert_eq!(got[0], pair("The Paper Boats", "Harbour Light"));
        let got = names("Brave", "Harbour Light", "The Paper Boats - Topic");
        assert_eq!(got, [pair("The Paper Boats", "Harbour Light")]);
        let got = names("Brave", "Boats - Harbour | مراكب - نور المينا (حصريا) prod. Someone", "Boats");
        assert_eq!(got[..2], [pair("Boats", "Harbour"), pair("مراكب", "نور المينا")]);
        let got = names("Brave", "Boats - Harbour (Official Video) مراكب - نور المينا", "Boats");
        assert_eq!(got[..2], [pair("Boats", "Harbour"), pair("مراكب", "نور المينا")]);
        let got = names("Brave", "مراكب - Harbour Light", "x");
        assert_eq!(got[0], pair("مراكب", "Harbour Light"));
        let got = names("Brave", "Boats ft. Gulls - Harbour Light feat. Terns #new", "x");
        assert_eq!(got[0], pair("Boats", "Harbour Light"));
        let got = names("Spotify", "Harbour Light - Remastered 2011", "The Paper Boats, Gulls");
        assert_eq!(got[0], pair("The Paper Boats", "Harbour Light"));
        // Brackets that belong to the name stay.
        assert_eq!(clean("(I Saw) Harbour Light (Live)"), "(I Saw) Harbour Light");
        assert_eq!(clean("Harbour Light Official Music Video"), "Harbour Light");
        assert_eq!(clean("Video"), "Video");
        assert_eq!(clean("Broken (bracket"), "Broken (bracket");
        assert_eq!(clean_artist("TwoWordsVEVO"), "Two Words");
    }

    #[test]
    fn names_match_in_spite_of_small_differences() {
        assert!(same_name("Harbour Light", "harbour light!"));
        assert!(same_name("أغنية المركب", "اغنيه المركب"));
        assert!(same_name("Café", "CAFE"));
        assert!(same_name("Harbour Light (Radio)", "Harbour Light"));
        assert!(!same_name("Sea", "Season") && !same_name("Harbour", "") && !same_name("Tide", "Wave"));
    }

    const LRC: &str = "[ar:Nobody]\n[00:05.50]First invented line\n[00:10.00][00:30.00] The part that returns\n\
        [00:20.25]<00:20.25>word <00:20.75>by <00:21.00>word\n[00:40.00]\n[00:45.1] a < b\nno time";

    #[test]
    fn times_are_read() {
        let lines = parse_lrc(LRC);
        let got: Vec<(f64, &str)> = lines.iter().map(|l| (l.at, l.text.as_str())).collect();
        assert_eq!(
            got,
            [
                (5.5, "First invented line"),
                (10.0, "The part that returns"),
                (20.25, "word by word"),
                (30.0, "The part that returns"),
                (40.0, ""),
                (45.1, "a < b"),
            ]
        );
        let lyrics = Lyrics { timed: true, lines };
        assert_eq!(lyrics.line_at(0.0), None);
        assert_eq!(lyrics.line_at(5.4), Some(0));
        assert_eq!(lyrics.line_at(25.0), Some(2));
        assert_eq!(lyrics.line_at(500.0), Some(5));
        assert!((lyrics.next_in(0.0).unwrap() - 5.3).abs() < 1e-9);
        assert_eq!(lyrics.next_in(60.0), None);
        let lyrics = Lyrics { timed: false, ..lyrics };
        assert!(lyrics.line_at(25.0).is_none() && lyrics.next_in(0.0).is_none());
    }

    #[test]
    fn the_recording_with_the_right_length_is_chosen() {
        crate::system::com_init();
        let entry = |artist: &str, track: &str, duration: f64, first: &str| {
            format!(
                r#"{{"id":1,"trackName":"{track}","artistName":"{artist}","duration":{duration},"instrumental":false,"plainLyrics":"{first}\ntwo\nthree","syncedLyrics":"[00:01.00]{first}\n[00:02.00]two\n[00:03.00]three"}}"#
            )
        };
        let reply = format!(
            r#"[{},{},{},{{"trackName":"Harbour Light","artistName":"Boats","duration":200,"plainLyrics":null,"syncedLyrics":null}}]"#,
            entry("Boats", "Harbour Light", 260.0, "concert"),
            entry("Boats", "Harbour Light", 201.0, "studio"),
            entry("Others", "Different Name", 200.0, "wrong"),
        );
        let entries = parse_reply(&reply);
        assert_eq!(entries.len(), 4);
        let pick = |track: &str, artists: &[&str], duration: f64| {
            let artists: Vec<String> = artists.iter().map(|a| a.to_string()).collect();
            choose(&entries, &(artists[0].clone(), track.to_string()), &artists, duration)
        };
        let found = pick("Harbour Light", &["Boats"], 200.0).unwrap();
        assert!(found.timed && found.lines[0].text == "studio" && found.lines[1].at == 2.0);
        // No recording of this length: the text without its times.
        let found = pick("Harbour Light", &["Boats"], 230.0).unwrap();
        assert!(!found.timed && found.lines.len() == 3 && found.lines[2].at == 0.0);
        // The artist is written in another alphabet, the length is right.
        assert!(pick("Harbour Light", &["مراكب"], 200.0).unwrap().timed);
        assert!(pick("Harbour Light", &["مراكب"], 230.0).is_none());
        assert!(pick("Harbour Light", &["Gulls", "مراكب"], 200.0).is_none(), "another artist");
        assert!(pick("Harbour Light", &["Gulls", "Boats"], 200.0).is_some());
        assert!(pick("Another Song", &["Boats"], 200.0).is_none());
        for broken in ["", "<html>", "{}", "[1,null]", "[{}]"] {
            assert!(parse_reply(broken).iter().all(|e| e.track.is_empty()), "{broken}");
        }
    }

    #[test]
    fn arabic_is_also_searched_in_its_other_spellings() {
        assert_eq!(spellings("أحلى مركب في مينتي"), ["احلى مركب فى مينتى", "احلي مركب في مينتي"]);
        assert_eq!(spellings("نور"), Vec::<String>::new());
        assert_eq!(spellings("أمواج"), ["امواج"]);
    }

    #[test]
    fn addresses_are_encoded() {
        assert_eq!(encode("a b&c=d/é"), "a%20b%26c%3Dd%2F%C3%A9");
        assert_eq!(encode("نور"), "%D9%86%D9%88%D8%B1");
    }

    /// Asks the real service. Run with `cargo test live -- --ignored --nocapture`.
    /// Only numbers are printed.
    #[test]
    #[ignore]
    fn live_lookup() {
        crate::system::com_init();
        for (source, title, artist, duration) in [
            ("Spotify", "Bohemian Rhapsody - Remastered 2011", "Queen", 354.0),
            ("Brave", "Queen – Bohemian Rhapsody (Official Video Remastered)", "Queen Official", 359.0),
            ("Brave", "Amr Diab - Tamally Maak (Official Video) عمرو دياب - تملي معاك", "Amr Diab", 268.0),
            ("Brave", "Wegz - ElBakht | ويجز - البخت (Official Audio) prod. Rahal", "Wegz", 206.0),
            ("Brave", "ويجز - البخت", "x", 206.0),
            ("Brave", "Mohamed Hamaki - Mabalash | محمد حماقي - ما بلاش", "Mazzika", 248.0),
            ("Brave", "محمد حماقي - أحلى حاجة فيكي", "Nogoum Records", 223.0),
            ("Brave", "عمرو دياب - تقدر تتكلم", "Rotana", 289.0),
            ("Brave", "MARWAN PABLO - AL ARBA3 (Official Music Video)", "MARWAN PABLO", 200.0),
            ("Brave", "Cairokee - Hodna كايروكي - هدنة", "CairokeeOfficial", 269.0),
            ("Brave", "Nobody Known - A Song That Is Not There 91827", "x", 200.0),
        ] {
            let song = Song::of(&media(source, title, artist, "", duration)).unwrap();
            let start = std::time::Instant::now();
            let result = match find(&song) {
                Ok(Some(l)) => format!("{} lines, timed: {}", l.lines.len(), l.timed),
                Ok(None) => "not found".to_string(),
                Err(Offline) => "offline".to_string(),
            };
            println!("{title}: {result}, {} ms", start.elapsed().as_millis());
        }
    }
}
