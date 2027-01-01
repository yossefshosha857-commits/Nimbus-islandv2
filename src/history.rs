// The games that were played: how long, how fast they ran and how busy the computer
// was. While a game runs only sums are kept in memory. One entry is written, as JSON,
// when the game is over.

use std::path::PathBuf;

use windows::core::HSTRING;
use windows::Data::Json::{JsonArray, JsonObject, JsonValue};

use crate::settings::settings_path;

#[derive(Clone, PartialEq, Debug)]
pub struct Played {
    /// When it was over, in milliseconds since 1970. No two games share it.
    pub ended: u64,
    pub name: String,
    pub seconds: u64,
    /// Average frames in a second, which only an administrator can measure, and how
    /// much of the computer was in use, in percent.
    pub fps: Option<u32>,
    pub cpu: Option<u32>,
    pub gpu: Option<u32>,
    /// The memory in use and all there was, in MB.
    pub ram: Option<(u32, u32)>,
}

pub const MB: f64 = 1024.0 * 1024.0;

/// What was measured during a game, once a second.
#[derive(Clone, Copy, Default)]
pub struct Loads([(f64, u32); 3]);

impl Loads {
    /// The load of the processor and of the graphics, and the memory in use.
    pub fn add(&mut self, now: [Option<f32>; 3]) {
        for ((sum, count), load) in self.0.iter_mut().zip(now) {
            if let Some(load) = load {
                (*sum, *count) = (*sum + load as f64, *count + 1);
            }
        }
    }

    pub fn averages(&self) -> [Option<u32>; 3] {
        self.0.map(|(sum, count)| (count > 0).then(|| (sum / count as f64).round() as u32))
    }
}

/// Older games are forgotten.
const MOST: usize = 200;

fn path() -> PathBuf {
    settings_path().with_file_name("games.json")
}

/// The last one first.
pub fn load() -> Vec<Played> {
    parse(&std::fs::read_to_string(path()).unwrap_or_default())
}

fn parse(text: &str) -> Vec<Played> {
    let Ok(all) = JsonArray::Parse(&HSTRING::from(text.trim_start_matches('\u{FEFF}'))) else { return Vec::new() };
    let games = (0..all.Size().unwrap_or(0)).filter_map(|i| one(&all.GetObjectAt(i).ok()?));
    games.take(MOST).collect()
}

fn one(o: &JsonObject) -> Option<Played> {
    let number = |name: &str| o.GetNamedNumber(&HSTRING::from(name)).ok().filter(|n| *n >= 0.0);
    let small = |name: &str| number(name).map(|n| n as u32);
    // Version 4.3 wrote a percentage.
    let share = |percent: u32| {
        let all = (crate::system::sample_ram().1 / MB) as u32;
        (all / 100 * percent.min(100), all)
    };
    Some(Played {
        ended: number("ended")? as u64,
        name: o.GetNamedString(&HSTRING::from("name")).ok()?.to_string_lossy(),
        seconds: number("seconds")? as u64,
        fps: small("fps"),
        cpu: small("cpu"),
        gpu: small("gpu"),
        ram: small("ram_used").zip(small("ram_all")).or_else(|| small("ram").map(share)),
    })
}

fn text(games: &[Played]) -> String {
    let game = |g: &Played| {
        let name = JsonValue::CreateStringValue(&HSTRING::from(&g.name)).and_then(|v| v.Stringify());
        let name = name.map_or("\"\"".to_string(), |name| name.to_string_lossy());
        let mut line = format!("{{\"ended\":{},\"name\":{name},\"seconds\":{}", g.ended, g.seconds);
        let ram = (g.ram.map(|r| r.0), g.ram.map(|r| r.1));
        for (name, value) in [("fps", g.fps), ("cpu", g.cpu), ("gpu", g.gpu), ("ram_used", ram.0), ("ram_all", ram.1)] {
            if let Some(value) = value {
                line += &format!(",\"{name}\":{value}");
            }
        }
        line + "}"
    };
    format!("[\n{}\n]\n", games.iter().map(game).collect::<Vec<_>>().join(",\n"))
}

pub fn save(games: &[Played]) {
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // The old list stays until the new one is complete.
    let new = path.with_extension("new");
    if std::fs::write(&new, text(games)).is_ok() {
        let _ = std::fs::rename(new, path);
    }
}

/// Put a game before the others.
pub fn add(games: &mut Vec<Played>, mut game: Played) {
    game.ended = game.ended.max(games.first().map_or(0, |last| last.ended + 1));
    games.insert(0, game);
    games.truncate(MOST);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(ended: u64, name: &str) -> Played {
        Played { ended, name: name.into(), seconds: 5_400, fps: Some(143), cpu: Some(35), gpu: Some(90), ram: Some((9_830, 16_384)) }
    }

    #[test]
    fn the_percentage_of_4_3_becomes_gigabytes() {
        let old = "[{\"ended\":1,\"name\":\"a\",\"seconds\":2,\"cpu\":38,\"ram\":50}]";
        let (used, all) = parse(old)[0].ram.unwrap();
        assert!(all > 0 && used <= all / 2 && used + 100 > all / 2, "{used} of {all}");
        assert_eq!(parse(&text(&parse(old))), parse(old), "it is written the new way");
    }

    #[test]
    fn games_survive_a_round_trip() {
        let games = vec![
            game(1_798_372_790_671, "Harbour \"Night\" \\ 2"),
            Played { fps: None, gpu: None, ..game(1_798_000_000_000, "لعبة القارب\tواحد") },
        ];
        assert_eq!(parse(&text(&games)), games);
        assert_eq!(parse(&format!("\u{FEFF}{}", text(&games))), games, "someone has edited it");
        assert_eq!(parse(&text(&[])), []);
        for broken in ["", "nothing", "{}", "[1, \"a\"]", "[{\"name\":\"a\"}]", "[{\"ended\":1,\"name\":\"a\",\"seconds\":2}"] {
            assert!(parse(broken).is_empty(), "{broken}");
        }
        // One that cannot be read does not take the others with it.
        assert_eq!(parse("[{\"name\":\"a\"},{\"ended\":1,\"name\":\"b\",\"seconds\":2}]").len(), 1);
    }

    #[test]
    fn the_last_game_comes_first() {
        let mut games = Vec::new();
        for n in 0..MOST as u64 + 5 {
            add(&mut games, game(1000 + n, "a"));
        }
        assert_eq!((games.len(), games[0].ended), (MOST, 1000 + MOST as u64 + 4));
        add(&mut games, game(7, "the clock was set back"));
        assert!(games[0].ended > games[1].ended);
    }

    #[test]
    fn loads_are_averaged() {
        let mut loads = Loads::default();
        assert_eq!(loads.averages(), [None; 3]);
        loads.add([Some(20.0), None, Some(50.0)]);
        loads.add([Some(41.0), Some(88.0), Some(51.0)]);
        assert_eq!(loads.averages(), [Some(31), Some(88), Some(51)]);
    }
}
