// The people that messages are written to: a name and a number for WhatsApp. They
// are kept in a file that only this user of Windows can read.

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Globalization::{GetGeoInfoEx, GetUserDefaultGeoName, GEO_DIALINGCODE};

use crate::search::fold;
use crate::secure;
use crate::settings::settings_path;
use crate::util::wide;

pub type Person = (String, String);

fn path() -> PathBuf {
    settings_path().with_file_name("people.bin")
}

pub fn load() -> Vec<Person> {
    let text = std::fs::read(path()).ok().and_then(|data| secure::unprotect(&data)).unwrap_or_default();
    read(&String::from_utf8_lossy(&text))
}

fn read(text: &str) -> Vec<Person> {
    text.lines().filter_map(|line| line.split_once('\t')).map(|(n, name)| (name.to_string(), n.to_string())).collect()
}

fn text(people: &[Person]) -> String {
    people.iter().map(|(name, number)| format!("{number}\t{name}\n")).collect()
}

pub fn save(people: &[Person]) {
    if let Some(data) = secure::protect(text(people).as_bytes()) {
        let _ = crate::util::save_file(&path(), data);
    }
}

/// The digits of a number that was copied, with its country first, as WhatsApp wants
/// it. `code` belongs to the country of the user.
pub fn number(copied: &str, code: Option<&str>) -> Option<String> {
    let mut digits = String::new();
    // Numbers are copied with signs that tell in which direction to read.
    for c in copied.chars().filter_map(fold) {
        match c {
            '0'..='9' => digits.push(c),
            '+' | ' ' | '-' | '(' | ')' | '.' | '\u{A0}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' => {}
            _ => return None,
        }
    }
    let whole = match digits.strip_prefix("00") {
        Some(rest) => rest.to_string(),
        None if copied.contains('+') => digits,
        None => match digits.strip_prefix('0') {
            Some(rest) => format!("{}{rest}", code?),
            None => digits,
        },
    };
    (9..=15).contains(&whole.len()).then_some(whole)
}

/// The dialling code of a country, or of the one that Windows is set to.
pub fn code_of(country: Option<&str>) -> Option<String> {
    let mut name = [0u16; 16];
    unsafe {
        match country {
            Some(country) => wide(country).into_iter().take(15).zip(&mut name).for_each(|(from, to)| *to = from),
            None => drop(GetUserDefaultGeoName(&mut name)),
        }
        let mut code = [0u16; 16];
        let long = GetGeoInfoEx(PCWSTR(name.as_ptr()), GEO_DIALINGCODE, Some(&mut code));
        let code = String::from_utf16_lossy(&code[..(long.max(1) - 1) as usize]);
        let code: String = code.chars().filter(char::is_ascii_digit).collect();
        (!code.is_empty()).then_some(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_get_their_country() {
        let egypt = code_of(Some("EG"));
        assert_eq!(egypt.as_deref(), Some("20"));
        for (copied, wanted) in [
            ("01001234567", Some("201001234567")),
            ("0100 123 4567", Some("201001234567")),
            ("+20 100 123 4567", Some("201001234567")),
            ("\u{202A}+20 100 123 4567\u{202C}", Some("201001234567")),
            ("00966 50 123 4567", Some("966501234567")),
            ("٠١٠٠١٢٣٤٥٦٧", Some("201001234567")),
            ("hello", None),
            ("https://example.com/0100", None),
            ("12", None),
            ("", None),
        ] {
            assert_eq!(number(copied, egypt.as_deref()).as_deref(), wanted, "{copied}");
        }
        let people = vec![("بابا".to_string(), "201001234567".to_string())];
        assert_eq!(read(&text(&people)), people);
    }
}