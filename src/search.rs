// Finds words in the kept copies. Capital letters do not matter, and neither do
// the ways of writing an Arabic letter that people mix up when they type.

/// How a letter is compared, or None for marks that are left out.
pub fn fold(c: char) -> Option<char> {
    Some(match c {
        _ if c.is_ascii() => c.to_ascii_lowercase(),
        // Vowel marks and the line that stretches a word.
        '\u{064B}'..='\u{065F}' | '\u{0670}' | '\u{0640}' => return None,
        'أ' | 'إ' | 'آ' | 'ٱ' => 'ا',
        'ى' | 'ئ' => 'ي',
        'ؤ' => 'و',
        'ة' => 'ه',
        '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
        _ => c.to_lowercase().next().unwrap_or(c),
    })
}

/// Where a word that is already folded starts in the text.
fn position(text: &str, word: &[char]) -> Option<usize> {
    text.char_indices().map(|(at, _)| at).find(|at| {
        let mut letters = text[*at..].chars().filter_map(fold);
        word.iter().all(|w| letters.next() == Some(*w))
    })
}

/// Where the first word of the query starts, if the text has all of its words.
pub fn find(text: &str, query: &str) -> Option<usize> {
    let words = query.split_whitespace().map(|w| w.chars().filter_map(fold).collect::<Vec<_>>());
    let mut first = None;
    for word in words.filter(|w| !w.is_empty()) {
        let at = position(text, &word)?;
        first.get_or_insert(at);
    }
    first
}

/// Letters that fit on a row before what was found.
const BEFORE: usize = 14;
/// Up to here a row shows what was found without any help.
const VISIBLE: usize = 26;

/// The part of a long text around what was found, or None when the beginning
/// already shows it.
pub fn around(text: &str, at: usize, max: usize) -> Option<String> {
    let before: Vec<usize> = text[..at].char_indices().map(|(i, _)| i).collect();
    if before.len() <= VISIBLE {
        return None;
    }
    let from = before[before.len() - BEFORE];
    // Begin with a whole word if there is one.
    let from = text[from..at].find(' ').map_or(from, |space| from + space + 1);
    Some(crate::util::truncate_chars(&format!("…{}", &text[from..]), max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_found_however_they_are_written() {
        let text = "Meeting at the Café, أحمد في المدرسة الساعة ٥";
        for query in ["meeting", "MEET", "café", "احمد", "أحمد", "المدرسه", "مدرسة", "5", "ساعة meeting", "  at   the "] {
            assert!(find(text, query).is_some(), "{query}");
        }
        for query in ["meetings", "محمد", "", "  ", "ـ", "meeting tomorrow"] {
            assert!(find(text, query).is_none(), "{query}");
        }
        assert_eq!(find("كِتَاب جديد", "كتاب"), Some(0));
        assert_eq!(find("واحد كتـــاب", "كتاب"), Some("واحد ".len()));
        assert_eq!(find("aab", "ab"), Some(1));
    }

    #[test]
    fn a_long_text_shows_the_part_that_was_found() {
        let text = "one two three four five six seven eight nine ten eleven twelve";
        assert_eq!(around(text, find(text, "three").unwrap(), 120), None);
        assert_eq!(around(text, find(text, "ten").unwrap(), 120).unwrap(), "…eight nine ten eleven twelve");
        assert_eq!(around(text, find(text, "ten").unwrap(), 12).unwrap(), "…eight nine…");
        let word = "س".repeat(50) + "كلمة";
        assert_eq!(around(&word, find(&word, "كلمه").unwrap(), 120).unwrap(), format!("…{}كلمة", "س".repeat(14)));
    }
}
