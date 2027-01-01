// The adhkar of the morning, of the evening and after a prayer: short words that are
// said at those times. The page of today shows them, and the island tells about them.

use crate::settings::Language;
use crate::today::PRAYERS;

pub struct Dhikr {
    /// The words in Arabic.
    pub arabic: &'static str,
    /// How often they are said.
    pub times: u32,
}

const fn dhikr(arabic: &'static str, times: u32) -> Dhikr {
    Dhikr { arabic, times }
}

const MORNING: [Dhikr; 5] = [
    dhikr("أَصْبَحْنَا وَأَصْبَحَ الْمُلْكُ لِلَّهِ، وَالْحَمْدُ لِلَّهِ، لَا إِلَهَ إِلَّا اللَّهُ وَحْدَهُ لَا شَرِيكَ لَهُ", 1),
    dhikr("اللَّهُمَّ بِكَ أَصْبَحْنَا، وَبِكَ أَمْسَيْنَا، وَبِكَ نَحْيَا، وَبِكَ نَمُوتُ، وَإِلَيْكَ النُّشُورُ", 1),
    dhikr("اللَّهُمَّ إِنِّي أَسْأَلُكَ الْعَفْوَ وَالْعَافِيَةَ فِي الدُّنْيَا وَالْآخِرَةِ", 1),
    dhikr("سُبْحَانَ اللَّهِ وَبِحَمْدِهِ", 100),
    dhikr("أَسْتَغْفِرُ اللَّهَ وَأَتُوبُ إِلَيْهِ", 100),
];

const EVENING: [Dhikr; 5] = [
    dhikr("أَمْسَيْنَا وَأَمْسَى الْمُلْكُ لِلَّهِ، وَالْحَمْدُ لِلَّهِ، لَا إِلَهَ إِلَّا اللَّهُ وَحْدَهُ لَا شَرِيكَ لَهُ", 1),
    dhikr("اللَّهُمَّ بِكَ أَمْسَيْنَا، وَبِكَ أَصْبَحْنَا، وَبِكَ نَحْيَا، وَبِكَ نَمُوتُ، وَإِلَيْكَ الْمَصِيرُ", 1),
    dhikr("اللَّهُمَّ إِنِّي أَسْأَلُكَ الْعَفْوَ وَالْعَافِيَةَ فِي الدُّنْيَا وَالْآخِرَةِ", 1),
    dhikr("سُبْحَانَ اللَّهِ وَبِحَمْدِهِ", 100),
    dhikr("أَسْتَغْفِرُ اللَّهَ وَأَتُوبُ إِلَيْهِ", 100),
];

const PRAYER: [Dhikr; 6] = [
    dhikr("أَسْتَغْفِرُ اللَّهَ", 3),
    dhikr("اللَّهُمَّ أَنْتَ السَّلَامُ وَمِنْكَ السَّلَامُ، تَبَارَكْتَ يَا ذَا الْجَلَالِ وَالْإِكْرَامِ", 1),
    dhikr("سُبْحَانَ اللَّهِ", 33),
    dhikr("الْحَمْدُ لِلَّهِ", 33),
    dhikr("اللَّهُ أَكْبَرُ", 33),
    dhikr("لَا إِلَهَ إِلَّا اللَّهُ وَحْدَهُ لَا شَرِيكَ لَهُ، لَهُ الْمُلْكُ وَلَهُ الْحَمْدُ وَهُوَ عَلَى كُلِّ شَيْءٍ قَدِيرٌ", 1),
];

const DAY: i32 = 24 * 60;
/// When the island tells about them: the clock, and so long after a prayer began.
const MORNING_AT: i32 = 9 * 60;
const EVENING_AT: i32 = 17 * 60;
const AFTER_PRAYER: i32 = 15;
/// The page shows those of a prayer until so long after it began.
const PRAYER_LASTS: i32 = 45;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Time {
    Morning,
    Evening,
    Prayer,
}

impl Time {
    /// Which of them belong to this minute of the day. The evening begins after the
    /// afternoon, and the morning at the first light.
    pub fn at(minute: i32, prayers: Option<&[i32; PRAYERS]>) -> Time {
        let after = |at: &i32| (minute - at).rem_euclid(DAY) < PRAYER_LASTS;
        if prayers.is_some_and(|times| times.iter().any(after)) {
            Time::Prayer
        } else if (4 * 60..16 * 60).contains(&minute) {
            Time::Morning
        } else {
            Time::Evening
        }
    }

    /// The ones to tell about in just this minute.
    pub fn due(minute: i32, prayers: Option<&[i32; PRAYERS]>) -> Option<Time> {
        let after = |at: &i32| (minute - at).rem_euclid(DAY) == AFTER_PRAYER;
        match minute {
            _ if prayers.is_some_and(|times| times.iter().any(after)) => Some(Time::Prayer),
            MORNING_AT => Some(Time::Morning),
            EVENING_AT => Some(Time::Evening),
            _ => None,
        }
    }

    pub fn list(self) -> &'static [Dhikr] {
        match self {
            Time::Morning => &MORNING,
            Time::Evening => &EVENING,
            Time::Prayer => &PRAYER,
        }
    }

    pub fn name(self, l: Language) -> &'static str {
        match self {
            Time::Morning => l.t("Morning adhkar", "أذكار الصباح"),
            Time::Evening => l.t("Evening adhkar", "أذكار المساء"),
            Time::Prayer => l.t("After the prayer", "أذكار بعد الصلاة"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMES: [i32; PRAYERS] = [5 * 60 + 15, 11 * 60 + 56, 14 * 60 + 44, 17 * 60 + 2, 23 * 60 + 50];

    #[test]
    fn each_time_has_its_own() {
        for (minute, time) in [
            (3 * 60 + 59, Time::Evening), (4 * 60, Time::Morning), (5 * 60 + 15, Time::Prayer), (6 * 60, Time::Morning),
            (14 * 60 + 43, Time::Morning), (14 * 60 + 44, Time::Prayer), (15 * 60 + 28, Time::Prayer), (15 * 60 + 29, Time::Morning),
            (16 * 60, Time::Evening), (10, Time::Prayer), (40, Time::Evening),
        ] {
            assert_eq!(Time::at(minute, Some(&TIMES)), time, "{minute}");
        }
        assert_eq!(Time::at(14 * 60 + 44, None), Time::Morning);
    }

    #[test]
    fn they_come_once_for_each_prayer_and_twice_a_day() {
        let told = |times| (0..DAY).filter_map(|minute| Time::due(minute, times).map(|time| (minute, time))).collect::<Vec<_>>();
        assert_eq!(told(None), [(9 * 60, Time::Morning), (17 * 60, Time::Evening)]);
        assert_eq!(told(Some(&TIMES)).len(), PRAYERS + 2);
        assert_eq!(told(Some(&TIMES))[0], (5, Time::Prayer), "after midnight");
    }
}