// Every shortcut of the island and every spoken command, in one list that can be
// searched. The page of the shortcuts only shows this list.

use crate::orders;
use crate::settings::{Key, Language, Settings, Shortcut as OpenKey};

/// One row of the list.
#[derive(Clone, PartialEq, Debug)]
pub struct Shortcut {
    /// What it does, in the language of the page.
    pub name: String,
    /// The keys to press, or one way to say a spoken command.
    pub how: String,
    /// True for a spoken command, false for keys.
    pub voice: bool,
}

/// Every key that the island takes, then every spoken command.
pub fn rows(settings: &Settings, l: Language) -> Vec<Shortcut> {
    let mut rows = Vec::new();
    let mut add = |name: (&'static str, &'static str), how: String| {
        rows.push(Shortcut { name: l.t(name.0, name.1).to_string(), how, voice: false });
    };
    let shortcut = match settings.shortcut {
        OpenKey::AltQ => "Alt+Q",
        OpenKey::CtrlSpace => "Ctrl+Space",
        OpenKey::Off => "",
    };
    if !shortcut.is_empty() {
        add(("Open the island", "افتح الجزيرة"), shortcut.to_string());
    }
    if settings.control {
        add(("Control center", "مركز التحكم"), "Alt+C".to_string());
    }
    let write = settings.voice.key().name();
    if !write.is_empty() {
        add(("Write by voice", "الكتابة بالصوت"), write);
    }
    let order = settings.order_key.name();
    if settings.orders && !order.is_empty() {
        add(("Spoken commands", "أوامر الصوت"), order);
    }
    let mic = settings.mic_key.name();
    if !mic.is_empty() {
        add(("Mute the microphone", "اكتم المايك"), mic);
    }
    if settings.copy_text {
        add(("Copy text from the screen", "انسخ الكلام من الصور"), Key::COPY.name());
    }
    drop(add);
    // The words that have a sentence of their own.
    let phrases: [((&str, &str), &str, &str); 8] = [
        (("Open an app or a site", "افتح برنامج أو موقع"), "Open Brave", "افتح بريف"),
        (("Search the web", "ابحث في النت"), "Search for the weather", "ابحث عن الطقس"),
        (("Ask the time, the prayer or the weather", "اسأل عن الوقت أو الصلاة أو الطقس"), "What is the time", "الساعة كام"),
        (("Write a text", "اكتب نص"), "Write hello", "اكتب مرحبا"),
        (("Remind me of something", "فكّرني بحاجة"), "Remind me at five", "فكرني الساعة خمسة"),
        (("Close a program", "اقفل برنامج"), "Close Brave", "اقفل بريف"),
        (("Mute or unmute", "اكتم الصوت أو شغّله"), "Mute", "اكتم"),
        (("Stop or cancel", "وقف أو الغي"), "Stop", "ستوب"),
    ];
    for ((en, ar), en_said, ar_said) in phrases {
        let how = match l {
            Language::English => en_said,
            Language::Arabic => ar_said,
        };
        rows.push(Shortcut { name: l.t(en, ar).to_string(), how: how.to_string(), voice: true });
    }
    // And every order that does something at once.
    for (en, ar, en_said, ar_said) in orders::catalogue() {
        let (name, how) = match l {
            Language::English => (en, if en_said.is_empty() { en } else { en_said }),
            Language::Arabic => (ar, if ar_said.is_empty() { ar } else { ar_said }),
        };
        rows.push(Shortcut { name: name.to_string(), how: how.to_string(), voice: true });
    }
    rows
}

/// The rows that hold the word that is written in the search field. All of them
/// while the field is empty.
pub fn found(settings: &Settings, l: Language, query: &str) -> Vec<Shortcut> {
    let has = |text: &str| query.trim().is_empty() || crate::search::find(text, query).is_some();
    rows(settings, l).into_iter().filter(|row| has(&row.name) || has(&row.how)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_holds_keys_and_spoken_commands() {
        let settings = Settings::parse("");
        let list = rows(&settings, Language::English);
        assert!(list.iter().any(|row| row.name == "Copy text from the screen" && !row.voice), "{list:?}");
        assert!(list.iter().any(|row| row.name == "Side by side" && row.how == "side by side" && row.voice), "{list:?}");
        let mut keys: Vec<&str> = list.iter().filter(|row| !row.voice).map(|row| row.how.as_str()).collect();
        assert_eq!(keys, ["Alt+Q", "Alt+C", "Alt+W", "Alt+X", "Alt+T"]);
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 5, "no key does two things");
        let arabic = rows(&settings, Language::Arabic);
        assert!(arabic.iter().any(|row| row.name == "شبابيك جنب بعض"), "{arabic:?}");
        assert!(found(&settings, Language::English, "mute").iter().any(|row| row.name == "Mute or unmute"));
        assert!(found(&settings, Language::Arabic, "اكتم").iter().any(|row| row.name == "اكتم الصوت أو شغّله"));
    }

    #[test]
    fn a_word_narrows_the_list() {
        let settings = Settings::parse("");
        let word = found(&settings, Language::English, "side");
        assert!(word.iter().any(|row| row.name == "Side by side"));
        assert!(!word.iter().any(|row| row.name == "New tab"));
        let arabic = found(&settings, Language::Arabic, "الصور");
        assert!(arabic.iter().any(|row| row.name == "انسخ الكلام من الصور"), "{arabic:?}");
        assert!(!found(&settings, Language::Arabic, "الجزيره").is_empty(), "the letters that people mix up");
        assert!(found(&settings, Language::English, "zzzz").is_empty());
        assert_eq!(found(&settings, Language::English, "  ").len(), rows(&settings, Language::English).len());
    }
}
