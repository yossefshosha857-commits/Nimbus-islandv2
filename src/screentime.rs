// How long each program sat in front of the user today. It is kept on this
// computer only, and only the last seven days are kept.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The days that are kept. Older ones are forgotten.
const DAYS: u32 = 7;
/// The longest gap between two looks that still counts, in milliseconds.
const CAP: u64 = 3000;
/// How often the time is written to the disk while the island runs.
const SAVE_EVERY: Duration = Duration::from_secs(30);

pub struct ScreenTime {
    /// For every day, the milliseconds of every program.
    days: BTreeMap<u32, BTreeMap<String, u64>>,
    last: Option<Instant>,
    saved: Instant,
    dirty: bool,
    path: PathBuf,
}

impl ScreenTime {
    /// The time of this computer, or an empty one when there is no file yet.
    pub fn load() -> ScreenTime {
        let path = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("NimbusIsland")
            .join("screen_time.txt");
        ScreenTime::from_file(path)
    }

    fn from_file(path: PathBuf) -> ScreenTime {
        let days = std::fs::read_to_string(&path).map(|text| parse(&text)).unwrap_or_default();
        let now = Instant::now();
        ScreenTime { days, last: None, saved: now, dirty: false, path }
    }

    /// Add the time that passed since the last look to the program in front.
    pub fn tick(&mut self, now: Instant, day: u32, who: Option<&str>) {
        let passed = self
            .last
            .map_or(0, |last| now.saturating_duration_since(last).as_millis().min(CAP as u128) as u64);
        self.last = Some(now);
        let (Some(app), true) = (who, passed > 0) else { return };
        *self.days.entry(day).or_default().entry(app.to_string()).or_default() += passed;
        // Also without those of a clock that was once ahead.
        self.days.retain(|d, _| (day.saturating_sub(DAYS - 1)..=day).contains(d));
        self.dirty = true;
    }

    /// What was used on this day, the longest first.
    pub fn today(&self, day: u32) -> Vec<(String, u64)> {
        let mut rows: Vec<(String, u64)> = self
            .days
            .get(&day)
            .map(|apps| apps.iter().map(|(name, ms)| (name.clone(), *ms)).collect())
            .unwrap_or_default();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        rows
    }

    pub fn total(&self, day: u32) -> u64 {
        self.days.get(&day).map_or(0, |apps| apps.values().sum())
    }

    /// Write to the disk when enough time has passed and something has changed.
    pub fn maybe_save(&mut self, now: Instant) {
        if self.dirty && now.duration_since(self.saved) >= SAVE_EVERY {
            self.save();
            self.saved = now;
        }
    }

    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        let mut text = String::new();
        for (day, apps) in &self.days {
            for (name, ms) in apps {
                text.push_str(&format!("{day}\t{ms}\t{name}\n"));
            }
        }
        self.dirty = crate::util::save_file(&self.path, text).is_err();
    }
}

fn parse(text: &str) -> BTreeMap<u32, BTreeMap<String, u64>> {
    let mut days: BTreeMap<u32, BTreeMap<String, u64>> = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(day), Some(ms), Some(name)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let (Ok(day), Ok(ms)) = (day.parse::<u32>(), ms.parse::<u64>()) else { continue };
        if name.is_empty() {
            continue;
        }
        *days.entry(day).or_default().entry(name.to_string()).or_default() += ms;
    }
    days
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nimbus_time_test_{}", std::process::id()));
        let _ = std::fs::remove_file(dir.join(name));
        dir.join(name)
    }

    #[test]
    fn time_goes_to_the_app_in_front() {
        let path = file("front.txt");
        let mut screen = ScreenTime::from_file(path.clone());
        let start = Instant::now();
        screen.tick(start, 100, Some("Browser"));
        screen.tick(start + Duration::from_millis(600), 100, Some("Browser"));
        screen.tick(start + Duration::from_millis(1000), 100, Some("Editor"));
        screen.tick(start + Duration::from_millis(1500), 100, None);
        screen.tick(start + Duration::from_millis(3000), 100, None);
        let rows = screen.today(100);
        assert_eq!(rows, vec![("Browser".to_string(), 600), ("Editor".to_string(), 400)]);
        assert_eq!(screen.total(100), 1000);
        assert_eq!(screen.total(101), 0);
        screen.save();
        // A new day loads what the last one wrote.
        let again = ScreenTime::from_file(path.clone());
        assert_eq!(again.today(100), rows);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn failed_save_is_retried_without_another_tick() {
        let path = file("retry.txt");
        let mut screen = ScreenTime::from_file(path.clone());
        let start = Instant::now();
        screen.tick(start, 100, Some("Editor"));
        screen.tick(start + Duration::from_secs(1), 100, Some("Editor"));
        screen.path = path.join("blocked");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "").unwrap();
        screen.save();
        assert!(screen.dirty);
        screen.path = path.clone();
        screen.maybe_save(start + SAVE_EVERY);
        assert!(!screen.dirty);
        assert_eq!(ScreenTime::from_file(path.clone()).total(100), 1000);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_long_gap_counts_only_a_little() {
        let path = file("gap.txt");
        let mut screen = ScreenTime::from_file(path);
        let start = Instant::now();
        screen.tick(start, 100, Some("Browser"));
        // The computer slept for an hour.
        screen.tick(start + Duration::from_secs(3600), 100, Some("Browser"));
        assert_eq!(screen.total(100), CAP);
    }
}
