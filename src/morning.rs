// The first greeting of a day tells how the day looks: the weather, the next prayer,
// the matches and what is to be done. The same is said to whoever asks for it.

use std::time::{Duration, Instant};

use crate::app::{App, Panel};
use crate::football::{day_number, Stage};
use crate::settings::{Language, Settings};
use crate::today;

/// How long it waits for the weather and the matches.
const PATIENCE: Duration = Duration::from_secs(8);
/// So many matches and tasks are told. Of the others only their number.
const MOST: usize = 3;

/// "Bread, milk and 2 more".
fn some(all: &[String], l: Language) -> String {
    let more = all.len().saturating_sub(MOST);
    let told = all[..all.len().min(MOST)].join(l.t(", ", "، "));
    match l {
        _ if more == 0 => told,
        Language::English => format!("{told} and {more} more"),
        Language::Arabic => format!("{told} و{more} غيرها"),
    }
}

impl App {
    /// Has nobody told this day yet? It is told once, however often the computer starts.
    pub fn is_new_day(&self) -> bool {
        self.settings.morning && self.settings.day != day_number(self.local_today())
    }

    /// Tell how the day looks, as soon as the weather and the matches are known.
    pub fn tell_day(&mut self, l: Language, now: Instant) {
        self.scores.early = self.settings.football && !self.settings.leagues.is_empty() && self.scores.of_today(self).is_none();
        self.day_waits = Some((now + PATIENCE, l));
        self.next_frame = now;
    }

    pub fn watch_day(&mut self, now: Instant) {
        let unknown = self.scores.early || (self.today.place.is_some() && self.today.sky_now().is_none());
        let Some((_, l)) = self.day_waits.filter(|(until, _)| !unknown || now >= *until) else { return };
        if !self.is_free() {
            return;
        }
        (self.day_waits, self.scores.early) = (None, false);
        let day = day_number(self.local_today());
        self.change_settings(Settings { day, ..self.settings });
        let lines = self.day_lines(l);
        self.say(lines.join(". "), now);
        // Each of them begins a new row.
        let rows = lines.iter().flat_map(|line| crate::ui::said_rows(self, line)).collect();
        if let Some(notice) = &mut self.notice {
            (notice.rows, notice.opens) = (rows, Panel::Today);
        }
    }

    fn day_lines(&self, l: Language) -> Vec<String> {
        let at = |minute: i32| match (l, self.clock_at(minute).0) {
            (Language::Arabic, time) => format!("الساعة {time}"),
            (_, time) if self.settings.clock24 => format!("at {time}"),
            (_, time) => format!("at {time} {}", if minute < 720 { "AM" } else { "PM" }),
        };
        let mut lines = vec![self.greeting(l).to_string()];
        if let Some(weather) = self.today.sky_now() {
            let city = self.weather_here().map(|(_, city, _)| city).unwrap_or_default();
            let degrees = crate::day::degrees(weather.now);
            lines.push(match l {
                Language::English => format!("{degrees} in {city}"),
                Language::Arabic => format!("الجو في {city} {degrees}"),
            });
        }
        if let Some(times) = self.today.prayers(self.local_today()) {
            let next = today::next_prayer(&times, self.local.wHour as i32 * 60 + self.local.wMinute as i32);
            lines.push(format!("{} {}", today::prayer_name(next, l), at(times[next])));
        }
        let matches: Vec<String> = self.scores.of_today(self).into_iter().flatten().filter(|f| matches!(f.stage, Stage::Ahead | Stage::Live)).map(|f| {
            let [home, away] = f.teams.each_ref().map(|team| team.name.as_str());
            let when = if f.stage == Stage::Live { l.t("now", "الآن").to_string() } else { at(minute_of(f.start)) };
            format!("{home} {} {away} {when}", l.t("against", "ضد"))
        }).collect();
        if !matches.is_empty() {
            lines.push(some(&matches, l));
        }
        let tasks: Vec<String> = self.today.tasks.iter().filter(|t| !t.done).map(|t| t.text.clone()).collect();
        if !tasks.is_empty() {
            lines.push(format!("{} {}", l.t("To do:", "عليك:"), some(&tasks, l)));
        }
        lines
    }
}

/// The minute of the day at this moment, on the clock of this computer.
fn minute_of(seconds: i64) -> i32 {
    (seconds.div_euclid(60) + crate::system::utc_offset() as i64).rem_euclid(1440) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_cut() {
        let all: Vec<String> = ["bread", "milk", "bank", "dentist", "tyres"].map(String::from).to_vec();
        assert_eq!(some(&all[..2], Language::English), "bread, milk");
        assert_eq!(some(&all, Language::English), "bread, milk, bank and 2 more");
        assert_eq!(some(&all[..4], Language::Arabic), "bread، milk، bank و1 غيرها");
    }
}
