// What the page for today is about: the weather, the prayer times and the tasks.
// The weather comes from open-meteo.com. The prayer times are calculated here.

use std::path::PathBuf;

use windows::core::HSTRING;
use windows::Data::Json::{JsonArray, JsonObject};

use crate::settings::{settings_path, Language};
use crate::web::{self, escaped, Offline, Reply};

const AGENT: &str = "island-weather/1.0";

// ---------------------------------------------------------------------------
// The place
// ---------------------------------------------------------------------------

/// Where the user is. Nothing is asked for before a place was chosen.
#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub name: String,
    /// Two letters, such as EG.
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

fn place_path() -> PathBuf {
    settings_path().with_file_name("place.txt")
}

impl Place {
    fn text(&self) -> String {
        format!("{}\t{}\t{}\t{}\n", self.lat, self.lon, self.country, self.name)
    }

    fn parse(text: &str) -> Option<Place> {
        let mut parts = text.lines().next()?.splitn(4, '\t');
        let mut number = |limit: f64| parts.next()?.trim().parse::<f64>().ok().filter(|n| n.abs() <= limit);
        let (lat, lon) = (number(90.0)?, number(180.0)?);
        let country = parts.next()?.trim().to_string();
        let name = parts.next()?.trim().to_string();
        (!name.is_empty()).then_some(Place { name, country, lat, lon })
    }

    pub fn load() -> Option<Place> {
        Place::parse(&std::fs::read_to_string(place_path()).ok()?)
    }

    /// Keep this place, or forget the one that was kept.
    pub fn save(place: Option<&Place>) {
        let path = place_path();
        match place {
            Some(place) => {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(path, place.text());
            }
            None => {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn string(o: &JsonObject, name: &str) -> String {
    o.GetNamedString(&HSTRING::from(name)).map(|v| v.to_string_lossy()).unwrap_or_default()
}

fn number(o: &JsonObject, name: &str) -> Option<f64> {
    o.GetNamedNumber(&HSTRING::from(name)).ok().filter(|n| n.is_finite())
}


fn fetch(host: &str, path: &str) -> Result<String, Offline> {
    match web::get(AGENT, host, path)? {
        Reply::Text(text) => Ok(text),
        Reply::TooQuick => Err(Offline),
    }
}

/// How many cities with the same name are offered.
pub const MOST_PLACES: usize = 4;

/// Cities with this name.
pub fn find_places(name: &str, language: Language) -> Result<Vec<Place>, Offline> {
    let path = format!("/v1/search?name={}&count={MOST_PLACES}&format=json&language={}", escaped(name.trim()), language.t("en", "ar"));
    Ok(places(&fetch("geocoding-api.open-meteo.com", &path)?))
}

fn places(reply: &str) -> Vec<Place> {
    let read = || {
        let list = JsonObject::Parse(&HSTRING::from(reply)).ok()?.GetNamedArray(&HSTRING::from("results")).ok()?;
        Some((0..list.Size().ok()?).filter_map(|i| {
            let o = list.GetObjectAt(i).ok()?;
            let (city, land) = (string(&o, "name"), string(&o, "country"));
            let name = if land.is_empty() || land == city { city } else { format!("{city}, {land}") };
            let place = Place { name, country: string(&o, "country_code"), lat: number(&o, "latitude")?, lon: number(&o, "longitude")? };
            (!place.name.is_empty()).then_some(place)
        }).collect::<Vec<_>>())
    };
    let mut found: Vec<Place> = read().unwrap_or_default();
    found.truncate(MOST_PLACES);
    found
}

/// The city that belongs to the internet address of this computer.
pub fn place_of_address() -> Result<Option<Place>, Offline> {
    Ok(address(&fetch("ipwho.is", "/?fields=success,city,country_code,latitude,longitude")?))
}

fn address(reply: &str) -> Option<Place> {
    let o = JsonObject::Parse(&HSTRING::from(reply)).ok()?;
    let place = Place {
        name: string(&o, "city"),
        country: string(&o, "country_code"),
        lat: number(&o, "latitude")?,
        lon: number(&o, "longitude")?,
    };
    (!place.name.is_empty()).then_some(place)
}

// ---------------------------------------------------------------------------
// Weather
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Sky {
    Clear,
    /// Some clouds and some sun.
    Partly,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Storm,
}

impl Sky {
    /// Weather codes of the World Meteorological Organization.
    fn of(code: i32) -> Sky {
        match code {
            0 => Sky::Clear,
            1 | 2 => Sky::Partly,
            45 | 48 => Sky::Fog,
            51..=67 | 80..=82 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            95..=99 => Sky::Storm,
            _ => Sky::Cloudy,
        }
    }

    pub fn name(self, l: Language) -> &'static str {
        match self {
            Sky::Clear => l.t("Clear", "صافٍ"),
            Sky::Partly => l.t("Some clouds", "غائم جزئيًا"),
            Sky::Cloudy => l.t("Cloudy", "غائم"),
            Sky::Fog => l.t("Fog", "ضباب"),
            Sky::Rain => l.t("Rain", "مطر"),
            Sky::Snow => l.t("Snow", "ثلج"),
            Sky::Storm => l.t("Storm", "عاصفة رعدية"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Day {
    pub date: (i32, u32, u32),
    pub sky: Sky,
    pub high: i32,
    pub low: i32,
}

/// Degrees Celsius.
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub struct Weather {
    pub now: i32,
    pub sky: Sky,
    /// The sun is up.
    pub day: bool,
    /// Today and the two days after it.
    pub days: Vec<Day>,
}

pub fn weather(place: &Place) -> Result<Option<Weather>, Offline> {
    // Two decimals are about a kilometre. The service does not need more.
    let path = format!(
        "/v1/forecast?latitude={:.2}&longitude={:.2}&current=temperature_2m,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min&forecast_days=3&timezone=auto",
        place.lat, place.lon
    );
    Ok(forecast(&fetch("api.open-meteo.com", &path)?))
}

fn date(text: &str) -> Option<(i32, u32, u32)> {
    let mut parts = text.split('-');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

fn forecast(reply: &str) -> Option<Weather> {
    let all = JsonObject::Parse(&HSTRING::from(reply)).ok()?;
    let part = |name: &str| all.GetNamedObject(&HSTRING::from(name)).ok();
    let (current, daily) = (part("current")?, part("daily")?);
    let list = |name: &str| -> Option<JsonArray> { daily.GetNamedArray(&HSTRING::from(name)).ok() };
    let (dates, codes) = (list("time")?, list("weather_code")?);
    let (highs, lows) = (list("temperature_2m_max")?, list("temperature_2m_min")?);
    let degrees = |n: f64| n.round() as i32;
    let days = (0..dates.Size().ok()?.min(3)).map_while(|i| {
        Some(Day {
            date: date(&dates.GetStringAt(i).ok()?.to_string_lossy())?,
            sky: Sky::of(codes.GetNumberAt(i).ok()? as i32),
            high: degrees(highs.GetNumberAt(i).ok()?),
            low: degrees(lows.GetNumberAt(i).ok()?),
        })
    });
    Some(Weather {
        now: degrees(number(&current, "temperature_2m")?),
        sky: Sky::of(number(&current, "weather_code")? as i32),
        day: number(&current, "is_day") != Some(0.0),
        days: days.collect(),
    })
}

// ---------------------------------------------------------------------------
// Prayer times
// ---------------------------------------------------------------------------

pub const PRAYERS: usize = 5;

pub fn prayer_name(prayer: usize, l: Language) -> &'static str {
    let names = [("Fajr", "الفجر"), ("Dhuhr", "الظهر"), ("Asr", "العصر"), ("Maghrib", "المغرب"), ("Isha", "العشاء")];
    let (english, arabic) = names[prayer.min(PRAYERS - 1)];
    l.t(english, arabic)
}

/// How a country calculates its times.
struct Method {
    /// How far the sun is below the horizon, in degrees.
    fajr: f64,
    isha: Isha,
    /// Length of a shadow in the afternoon, compared to what makes it.
    shadow: f64,
}

enum Isha {
    Angle(f64),
    /// So many minutes after sunset.
    After(f64),
}

fn method(country: &str) -> Method {
    let of = |fajr, isha, shadow| Method { fajr, isha, shadow };
    match country.to_ascii_uppercase().as_str() {
        // The Egyptian General Authority of Survey.
        "EG" | "SD" | "SS" | "LY" | "SY" | "LB" | "PS" | "IQ" | "JO" => of(19.5, Isha::Angle(17.5), 1.0),
        // Umm al-Qura.
        "SA" | "YE" | "BH" | "OM" => of(18.5, Isha::After(90.0), 1.0),
        "QA" => of(18.0, Isha::After(90.0), 1.0),
        "AE" => of(18.2, Isha::Angle(18.2), 1.0),
        "KW" => of(18.0, Isha::Angle(17.5), 1.0),
        "PK" | "IN" | "BD" | "AF" => of(18.0, Isha::Angle(18.0), 2.0),
        "US" | "CA" => of(15.0, Isha::Angle(15.0), 1.0),
        // The Muslim World League.
        _ => of(18.0, Isha::Angle(17.0), 1.0),
    }
}

/// Days from the first of January 2000 to this day.
fn days_since_2000((y, m, d): (i32, u32, u32)) -> f64 {
    let (y, m) = if m <= 2 { (y - 1, m + 12) } else { (y, m) };
    let century = y.div_euclid(100);
    let whole = (365.25 * (y + 4716) as f64).floor() + (30.6001 * (m + 1) as f64).floor() + d as f64;
    whole + (2 - century + century.div_euclid(4)) as f64 - 1524.5 - 2_451_545.0
}

/// The height of the sun over the equator in radians, and how many hours a clock
/// is ahead of it.
fn sun(days: f64) -> (f64, f64) {
    let anomaly = (357.529 + 0.985_600_28 * days).to_radians();
    let mean = (280.459 + 0.985_647_36 * days).rem_euclid(360.0);
    let along = (mean + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
    let tilt = (23.439 - 0.000_000_36 * days).to_radians();
    let right = (tilt.cos() * along.sin()).atan2(along.cos()).to_degrees() / 15.0;
    let ahead = mean / 15.0 - right.rem_euclid(24.0);
    ((tilt.sin() * along.sin()).asin(), (ahead + 12.0).rem_euclid(24.0) - 12.0)
}

/// Minutes after midnight of the five prayers. `offset` is what the clock of this
/// place is ahead of UTC, in minutes.
pub fn prayer_times(place: &Place, date: (i32, u32, u32), offset: i32) -> [i32; PRAYERS] {
    let how = method(&place.country);
    // The sun moves on during the day, so every time is found with its own place.
    let start = days_since_2000(date) - place.lon / 360.0;
    // Where it does not rise or set on this day, the closest place counts where it does.
    let limit = std::f64::consts::FRAC_PI_2 - sun(start + 0.5).0.abs() - 0.035;
    let lat = place.lat.to_radians().clamp(-limit, limit);
    let noon = |guess: f64| 12.0 - sun(start + guess / 24.0).1;
    // Hours between noon and the sun at this height, or None if it never gets there.
    let away = |height: f64, guess: f64| {
        let (up, _) = sun(start + guess / 24.0);
        let cos = (height.sin() - lat.sin() * up.sin()) / (lat.cos() * up.cos());
        (-1.0..=1.0).contains(&cos).then(|| cos.acos().to_degrees() / 15.0)
    };
    let below = |angle: f64| (-angle).to_radians();
    let horizon = below(0.833);
    let sunrise = away(horizon, 6.0).map_or(6.0, |h| noon(6.0) - h);
    let sunset = away(horizon, 18.0).map_or(18.0, |h| noon(18.0) + h);
    let night = 24.0 - (sunset - sunrise);
    // Far in the north a summer night never gets dark. Then a part of it counts.
    let dark = |angle: f64, guess: f64| {
        let part = night * angle / 60.0;
        let from_noon = if guess < 12.0 { noon(guess) - sunrise } else { sunset - noon(guess) };
        away(below(angle), guess).map_or(part, |h| (h - from_noon).min(part))
    };
    let afternoon = {
        let (up, _) = sun(start + 15.0 / 24.0);
        let height = (1.0 / (how.shadow + (lat - up).abs().tan())).atan();
        // Where the sun hardly rises, it sets before the shadow is that long.
        (noon(15.0) + away(height, 15.0).unwrap_or(3.0)).min(sunset)
    };
    let isha = match how.isha {
        Isha::Angle(angle) => sunset + dark(angle, 18.0),
        Isha::After(minutes) => sunset + minutes / 60.0,
    };
    // A minute after noon the sun has really passed its highest point.
    let times = [sunrise - dark(how.fajr, 5.0), noon(12.0) + 1.0 / 60.0, afternoon, sunset, isha];
    times.map(|hours| {
        let minutes = (hours - place.lon / 15.0) * 60.0 + offset as f64;
        (minutes.round() as i32).rem_euclid(24 * 60)
    })
}

/// The prayer that comes next at this minute of the day. After the last one that
/// is the first one of tomorrow.
pub fn next_prayer(times: &[i32; PRAYERS], minute: i32) -> usize {
    // Isha can be after midnight in summer.
    let passed = |t: i32| t <= minute;
    if times[4] < times[0] && minute < times[4] {
        return 4;
    }
    (0..PRAYERS).find(|i| !passed(times[*i]) || (*i == 4 && times[4] < times[0])).unwrap_or(0)
}

/// How many minutes before a prayer the first notice comes.
pub const EARLY: i32 = 10;

/// What there is to tell at this minute: a prayer, and whether it is still to come.
pub fn prayer_news(times: &[i32; PRAYERS], minute: i32) -> Option<(usize, bool)> {
    let at = |minute: i32| times.iter().position(|t| *t == minute.rem_euclid(24 * 60));
    at(minute).map(|p| (p, false)).or_else(|| at(minute + EARLY).map(|p| (p, true)))
}

// ---------------------------------------------------------------------------
// Tasks
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug)]
pub struct Task {
    pub id: u64,
    pub text: String,
    pub done: bool,
}

/// Longest task, and how many are kept.
pub const TASK_CHARS: usize = 90;
pub const MOST_TASKS: usize = 200;

fn tasks_path() -> PathBuf {
    settings_path().with_file_name("tasks.txt")
}

pub fn load_tasks() -> Vec<Task> {
    parse_tasks(&std::fs::read_to_string(tasks_path()).unwrap_or_default())
}

fn parse_tasks(text: &str) -> Vec<Task> {
    let tasks = text.trim_start_matches('\u{FEFF}').lines().filter_map(|line| {
        let (done, text) = line.split_once('\t')?;
        let text = text.trim();
        (!text.is_empty()).then(|| (done == "1", text.to_string()))
    });
    tasks.take(MOST_TASKS).enumerate().map(|(i, (done, text))| Task { id: i as u64 + 1, text, done }).collect()
}

fn tasks_text(tasks: &[Task]) -> String {
    tasks.iter().map(|t| format!("{}\t{}\n", t.done as u8, t.text)).collect()
}

pub fn save_tasks(tasks: &[Task]) {
    let path = tasks_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // The old list stays until the new one is complete.
    let new = path.with_extension("new");
    if std::fs::write(&new, tasks_text(tasks)).is_ok() {
        let _ = std::fs::rename(new, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(country: &str, lat: f64, lon: f64) -> Place {
        Place { name: "Somewhere".into(), country: country.into(), lat, lon }
    }

    fn clock(times: [i32; PRAYERS]) -> [String; PRAYERS] {
        times.map(|t| format!("{}:{:02}", t / 60, t % 60))
    }

    #[test]
    fn a_place_survives_a_round_trip() {
        for p in [
            Place { name: "القاهرة, مصر".into(), country: "EG".into(), lat: 30.06263, lon: 31.24967 },
            Place { name: "Punta Arenas".into(), country: String::new(), lat: -53.16282, lon: -70.90922 },
        ] {
            assert_eq!(Place::parse(&p.text()), Some(p));
        }
        for bad in ["", "1\t2", "x\t2\tEG\tCairo", "91\t2\tEG\tCairo", "30\t31\tEG\t", "NaN\t31\tEG\tCairo"] {
            assert_eq!(Place::parse(bad), None, "{bad}");
        }
        assert_eq!(escaped("New York"), "New%20York");
        assert_eq!(escaped("قنا&x=1"), "%D9%82%D9%86%D8%A7%26x%3D1");
    }

    #[test]
    fn replies_are_read() {
        crate::system::com_init();
        let found = places(r#"{"results":[{"name":"Cairo","latitude":30.06,"longitude":31.25,"country_code":"EG","country":"Egypt"},
            {"name":"Monaco","latitude":43.7,"longitude":7.4,"country":"Monaco"},{"name":"","latitude":1,"longitude":1},{"name":"Nowhere"}]}"#);
        assert_eq!(found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Cairo, Egypt", "Monaco"]);
        assert_eq!((found[0].country.as_str(), found[0].lat), ("EG", 30.06));

        let here = address(r#"{"success":true,"city":"Giza","country_code":"EG","latitude":30.01,"longitude":31.21}"#).unwrap();
        assert_eq!((here.name.as_str(), here.lon), ("Giza", 31.21));
        assert_eq!(address(r#"{"success":false,"message":"limit"}"#), None);

        let reply = r#"{"current":{"temperature_2m":18.6,"weather_code":2,"is_day":0},"daily":{"time":["2026-12-26","2026-12-27","2026-12-28"],
            "weather_code":[2,61,95],"temperature_2m_max":[21.4,19.5,-0.4],"temperature_2m_min":[11.5,10.2,-5.6]}}"#;
        let w = forecast(reply).unwrap();
        assert_eq!((w.now, w.sky, w.day), (19, Sky::Partly, false));
        assert_eq!(w.days[1], Day { date: (2026, 12, 27), sky: Sky::Rain, high: 20, low: 10 });
        assert_eq!((w.days[2].sky, w.days[2].high, w.days[2].low), (Sky::Storm, 0, -6));
        for bad in ["", "[]", "{}", r#"{"error":true,"reason":"x"}"#, r#"{"current":{},"daily":{}}"#] {
            assert_eq!((forecast(bad), address(bad), places(bad).len()), (None, None, 0), "{bad}");
        }
    }

    /// Compared with the tables of aladhan.com for these cities, to the minute or
    /// almost.
    #[test]
    fn prayer_times_are_right() {
        let near = |place: &Place, date, offset, wanted: [&str; PRAYERS]| {
            let times = prayer_times(place, date, offset);
            for (i, wanted) in wanted.iter().enumerate() {
                let (h, m) = wanted.split_once(':').unwrap();
                let wanted_at = h.parse::<i32>().unwrap() * 60 + m.parse::<i32>().unwrap();
                assert!((times[i] - wanted_at).abs() <= 2, "{i}: {wanted} but {:?}", clock(times));
            }
        };
        let cairo = place("EG", 30.0444, 31.2357);
        // The longest and the shortest day, and summer time in the first.
        near(&cairo, (2026, 6, 21), 180, ["4:08", "12:57", "16:32", "19:59", "21:33"]);
        near(&cairo, (2026, 12, 21), 120, ["5:14", "11:53", "14:41", "16:59", "18:23"]);
        // Mecca on the days when the sun stands right above it at noon.
        let mecca = place("SA", 21.4225, 39.8262);
        let times = prayer_times(&mecca, (2026, 5, 28), 180);
        near(&mecca, (2026, 5, 28), 180, ["4:13", "12:18", "15:33", "18:58", "20:28"]);
        assert_eq!(times[4] - times[3], 90);
    }

    #[test]
    fn prayers_keep_their_order_everywhere() {
        for (country, lat, lon, offset) in [
            ("EG", 30.0, 31.2, 120), ("NO", 69.6, 18.9, 60), ("GB", 51.5, -0.1, 0), ("AU", -33.9, 151.2, 600),
            ("US", 40.7, -74.0, -300), ("ID", -6.2, 106.8, 420), ("NZ", -45.9, 170.5, 720), ("CL", -53.2, -70.9, -180),
        ] {
            for month in 1..=12 {
                let t = prayer_times(&place(country, lat, lon), (2027, month, 15), offset);
                assert!(t[0] < t[1] && t[1] < t[2] && t[2] <= t[3], "{country} {month}: {:?}", clock(t));
                // Isha may come after midnight, but never long after it.
                assert!(t[4] > t[3] || t[4] < 3 * 60, "{country} {month}: {:?}", clock(t));
                let next: Vec<usize> = (0..24 * 60).map(|m| next_prayer(&t, m)).collect();
                for i in 0..PRAYERS {
                    let before = (t[i] - 1).rem_euclid(24 * 60) as usize;
                    assert_eq!(next[before], i, "{country} {month}: before {i} {:?}", clock(t));
                    assert_eq!(next[t[i] as usize], (i + 1) % PRAYERS, "{country} {month}: after {i} {:?}", clock(t));
                }
            }
        }
    }

    #[test]
    fn prayers_are_told_twice() {
        let times = [300, 720, 900, 1080, 5];
        let news: Vec<_> = (0..24 * 60).filter_map(|m| prayer_news(&times, m).map(|n| (m, n))).collect();
        let early = |p| (p, true);
        let now = |p| (p, false);
        let wanted = [
            (5, now(4)), (290, early(0)), (300, now(0)), (710, early(1)), (720, now(1)), (890, early(2)), (900, now(2)),
            (1070, early(3)), (1080, now(3)), (1435, early(4)),
        ];
        assert_eq!(news, wanted);
    }

    #[test]
    fn tasks_survive_a_round_trip() {
        let tasks = vec![
            Task { id: 1, text: "Call the bank".into(), done: false },
            Task { id: 2, text: "اشتري عيش".into(), done: true },
        ];
        assert_eq!(parse_tasks(&tasks_text(&tasks)), tasks);
        assert_eq!(parse_tasks("\u{FEFF}0\tone\n\nnothing\n1\t \n1\ttwo\r\n").len(), 2);
    }

    /// Asks the real services about a well-known city, not about the user.
    #[test]
    #[ignore]
    fn live_weather() {
        crate::system::com_init();
        let ok = |r: Result<Vec<Place>, Offline>| r.unwrap_or_else(|_| panic!("offline"));
        let found = ok(find_places("Cairo", Language::Arabic));
        println!("{found:?}");
        println!("{:?}", ok(find_places("الإسكندرية", Language::Arabic)));
        println!("{:?}", weather(&found[0]).unwrap_or_else(|_| panic!("offline")).unwrap());
    }
}
