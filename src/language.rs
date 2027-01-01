// The languages of the interface. Every text stands next to its translation in
// the place where it is used. Here is what several places need.

use windows::Win32::Globalization::GetUserDefaultUILanguage;

use crate::settings::Language;
use crate::util::{month_name, short, weekday_name};

const WEEKDAYS: [&str; 7] = ["الأحد", "الاثنين", "الثلاثاء", "الأربعاء", "الخميس", "الجمعة", "السبت"];
const MONTHS: [&str; 12] = [
    "يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو", "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر",
];

pub const MINUTES: [&str; 4] = ["دقيقة", "دقيقتين", "دقائق", "دقيقة"];
const HOURS: [&str; 4] = ["ساعة", "ساعتين", "ساعات", "ساعة"];
const DAYS: [&str; 4] = ["يوم", "يومين", "أيام", "يومًا"];

const NOTICES: [&str; 4] = ["إشعار واحد", "إشعاران", "إشعارات", "إشعارًا"];

const FILES: [&str; 4] = ["ملف", "ملفان", "ملفات", "ملفًا"];

const GAMES: [&str; 4] = ["لعبة واحدة", "لعبتان", "ألعاب", "لعبة"];

const WORDS: [&str; 4] = ["كلمة واحدة", "كلمتان", "كلمات", "كلمة"];
const LINES: [&str; 4] = ["سطر واحد", "سطران", "أسطر", "سطرًا"];

/// Arabic words change with the number: one, two, 3 to 10, 11 to 99.
pub fn counted(n: u64, [one, two, few, many]: [&str; 4]) -> String {
    match (n, n % 100) {
        (1, _) => one.to_string(),
        (2, _) => two.to_string(),
        (_, 3..=10) => format!("{n} {few}"),
        (_, 11..=99) => format!("{n} {many}"),
        _ => format!("{n} {}", many.trim_end_matches("ًا")),
    }
}

impl Language {
    /// The language that Windows itself is shown in, if the island has it.
    pub fn of_windows() -> Self {
        const ARABIC: u16 = 0x01;
        match unsafe { GetUserDefaultUILanguage() } & 0x3FF {
            ARABIC => Language::Arabic,
            _ => Language::English,
        }
    }

    pub fn t(self, english: &'static str, arabic: &'static str) -> &'static str {
        match self {
            Language::English => english,
            Language::Arabic => arabic,
        }
    }

    /// How long a copied text is. One line needs no words about it.
    pub fn length_of_text(self, words: u64, lines: u64) -> String {
        let count = |n: u64, one: &str, forms| match self {
            Language::English => format!("{n} {one}{}", if n == 1 { "" } else { "s" }),
            Language::Arabic => counted(n, forms),
        };
        let words = count(words, "word", WORDS);
        if lines < 2 { words } else { format!("{words} · {}", count(lines, "line", LINES)) }
    }

    /// Pages are laid out from right to left.
    pub fn rtl(self) -> bool {
        self == Language::Arabic
    }

    /// Sunday is 0.
    pub fn weekday(self, day: u32) -> &'static str {
        self.t(weekday_name(day), WEEKDAYS[day as usize % 7])
    }

    /// For the narrow columns of the calendar.
    pub fn weekday_short(self, day: u32) -> &'static str {
        self.t(short(weekday_name(day)), WEEKDAYS[day as usize % 7])
    }

    /// "Sat 26 Dec". Arabic names have no short form.
    pub fn date_short(self, weekday: u32, day: u32, month: u32) -> String {
        let month = self.t(short(month_name(month)), self.month(month));
        format!("{} {day} {month}", self.weekday_short(weekday))
    }

    pub fn month(self, month: u32) -> &'static str {
        self.t(month_name(month), MONTHS[(month.clamp(1, 12) - 1) as usize])
    }

    pub fn minutes(self, n: u32) -> String {
        match self {
            Language::English => format!("{n} min"),
            Language::Arabic => counted(n as u64, MINUTES),
        }
    }


    /// A time in minutes, also a long one.
    pub fn length(self, minutes: u64) -> String {
        match (minutes / 60, self) {
            (0, _) => self.minutes(minutes as u32),
            (hours, Language::English) => format!("{hours} h {:02} min", minutes % 60),
            (hours, Language::Arabic) => format!("{hours}:{:02} ساعة", minutes % 60),
        }
    }

    pub fn notices(self, n: usize) -> String {
        match self {
            Language::English if n == 1 => "1 notification".to_string(),
            Language::English => format!("{n} notifications"),
            Language::Arabic => counted(n as u64, NOTICES),
        }
    }


    pub fn files(self, n: usize) -> String {
        match self {
            Language::English if n == 1 => "File".to_string(),
            Language::English => format!("{n} files"),
            Language::Arabic => counted(n as u64, FILES),
        }
    }

    pub fn games(self, n: usize) -> String {
        match self {
            Language::English if n == 1 => "1 game".to_string(),
            Language::English => format!("{n} games"),
            Language::Arabic => counted(n as u64, GAMES),
        }
    }

    /// How long ago something happened. Both times are in milliseconds.
    pub fn ago(self, now: u64, at: u64) -> String {
        let minutes = now.saturating_sub(at) / 60_000;
        let (n, english, arabic) = match minutes {
            0 => return self.t("now", "الآن").to_string(),
            1..=59 => (minutes, "min", MINUTES),
            60..=1439 => (minutes / 60, "h", HOURS),
            _ => (minutes / 1440, "d", DAYS),
        };
        match self {
            Language::English => format!("{n} {english} ago"),
            Language::Arabic => format!("منذ {}", counted(n, arabic)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_told_in_words() {
        let (min, hour, day) = (60_000, 3_600_000, 86_400_000);
        let cases = [
            (0, "now", "الآن"),
            (59_999, "now", "الآن"),
            (min, "1 min ago", "منذ دقيقة"),
            (2 * min, "2 min ago", "منذ دقيقتين"),
            (7 * min, "7 min ago", "منذ 7 دقائق"),
            (11 * min, "11 min ago", "منذ 11 دقيقة"),
            (hour, "1 h ago", "منذ ساعة"),
            (10 * hour, "10 h ago", "منذ 10 ساعات"),
            (49 * hour, "2 d ago", "منذ يومين"),
            (12 * day, "12 d ago", "منذ 12 يومًا"),
            (100 * day, "100 d ago", "منذ 100 يوم"),
            (103 * day, "103 d ago", "منذ 103 أيام"),
        ];
        for (passed, english, arabic) in cases {
            assert_eq!(Language::English.ago(1000 + passed, 1000), english);
            assert_eq!(Language::Arabic.ago(1000 + passed, 1000), arabic);
        }
        assert_eq!(Language::English.ago(5, 10), "now", "the clock was set back");
    }

    #[test]
    fn numbers_and_dates() {
        let ar = Language::Arabic;
        assert_eq!([5, 15, 60, 180].map(|n| ar.minutes(n)), ["5 دقائق", "15 دقيقة", "60 دقيقة", "180 دقيقة"]);

        assert_eq!([1, 2, 7, 12].map(|n| ar.notices(n)), ["إشعار واحد", "إشعاران", "7 إشعارات", "12 إشعارًا"]);
        assert_eq!([1, 3].map(|n| ar.files(n)), ["ملف", "3 ملفات"]);
        assert_eq!([1, 3].map(|n| Language::English.files(n)), ["File", "3 files"]);
        assert_eq!([1, 2, 9, 40].map(|n| ar.games(n)), ["لعبة واحدة", "لعبتان", "9 ألعاب", "40 لعبة"]);
        assert_eq!([1, 40].map(|n| Language::English.games(n)), ["1 game", "40 games"]);
        assert_eq!((ar.weekday(5), ar.month(12), Language::English.month(1)), ("الجمعة", "ديسمبر", "January"));
        assert_eq!((ar.weekday_short(0), Language::English.weekday_short(6)), ("الأحد", "Sat"));
    }
}
