// Football: which matches are played, how they stand, and what has happened in one
// of them. All of it comes from the website of 365Scores, which knows the leagues of
// the whole world, has the names in Arabic too and asks for no account. It is made
// for their own pages and promised to nobody, so whatever is missing in an answer is
// left out, and the island asks only while someone looks at the page.

use std::cell::RefCell;
use std::time::Duration;

use windows::core::HSTRING;
use windows::Data::Json::JsonObject;

use crate::settings::Language;
use crate::util::{add_days, rgb};
use crate::web::{list, number, part, string, Files, Offline};

const AGENT: &str = "island-scores/1.0";
const HOST: &str = "webws.365scores.com";

// ---------------------------------------------------------------------------
// Leagues
// ---------------------------------------------------------------------------

/// What stands in front of the name of a league. It is painted.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Flag {
    /// Three stripes, from top to bottom.
    Rows([u32; 3]),
    /// Three stripes next to each other.
    Columns([u32; 3]),
    /// A cross on another colour.
    Cross(u32, u32),
    /// A white line on this colour.
    Line(u32),
    /// A white moon on this colour.
    Moon(u32),
    /// Red and white stripes with a blue corner.
    Stripes,
    /// Clubs or teams of several countries.
    Cup,
}

pub struct League {
    /// The number that the service knows it by.
    id: u32,
    english: &'static str,
    arabic: &'static str,
    pub flag: Flag,
}

impl League {
    pub fn name(&self, l: Language) -> &'static str {
        l.t(self.english, self.arabic)
    }
}

const fn league(id: u32, english: &'static str, arabic: &'static str, flag: Flag) -> League {
    League { id, english, arabic, flag }
}

const WHITE: u32 = rgb(248, 248, 250);
const BLACK: u32 = rgb(26, 26, 30);
const RED: u32 = rgb(214, 38, 48);
const GOLD: u32 = rgb(255, 200, 24);
const GREEN: u32 = rgb(18, 138, 74);
const BLUE: u32 = rgb(28, 70, 160);

/// The leagues that can be chosen, in the order in which they are shown.
pub const LEAGUES: [League; 18] = [
    league(552, "Egyptian League", "الدوري المصري", Flag::Rows([RED, WHITE, BLACK])),
    league(7, "Premier League", "الدوري الإنجليزي", Flag::Cross(WHITE, RED)),
    league(11, "LaLiga", "الدوري الإسباني", Flag::Rows([RED, GOLD, RED])),
    league(17, "Serie A", "الدوري الإيطالي", Flag::Columns([GREEN, WHITE, RED])),
    league(25, "Bundesliga", "الدوري الألماني", Flag::Rows([BLACK, RED, GOLD])),
    league(35, "Ligue 1", "الدوري الفرنسي", Flag::Columns([BLUE, WHITE, RED])),
    league(649, "Saudi League", "الدوري السعودي", Flag::Line(GREEN)),
    league(73, "Liga Portugal", "الدوري البرتغالي", Flag::Columns([GREEN, RED, RED])),
    league(57, "Eredivisie", "الدوري الهولندي", Flag::Rows([RED, WHITE, BLUE])),
    league(78, "Süper Lig", "الدوري التركي", Flag::Moon(RED)),
    league(104, "MLS", "الدوري الأمريكي", Flag::Stripes),
    league(553, "Egypt Cup", "كأس مصر", Flag::Rows([RED, WHITE, BLACK])),
    league(572, "Champions League", "دوري أبطال أوروبا", Flag::Cup),
    league(573, "Europa League", "الدوري الأوروبي", Flag::Cup),
    league(624, "CAF Champions", "دوري أبطال أفريقيا", Flag::Cup),
    league(167, "Africa Cup of Nations", "كأس أمم أفريقيا", Flag::Cup),
    league(5930, "World Cup", "كأس العالم", Flag::Cup),
    league(570, "Friendlies", "وديات المنتخبات", Flag::Cup),
];

/// The place of a league in `LEAGUES`.
pub fn known(id: u32) -> Option<usize> {
    LEAGUES.iter().position(|l| l.id == id)
}

/// The leagues that the user likes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Leagues(u32);

impl Leagues {
    /// Egypt, England, Spain, Italy and Germany.
    pub const USUAL: Leagues = Leagues(0b1_1111);

    pub fn has(self, index: usize) -> bool {
        self.0 & (1 << index) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn turned(self, index: usize) -> Leagues {
        Leagues(self.0 ^ (1 << index))
    }

    /// No line in the file is something else than an empty one.
    pub fn parse(text: Option<&str>) -> Leagues {
        let Some(text) = text else { return Leagues::USUAL };
        let chosen = text.split(',').filter_map(|id| known(id.trim().parse().ok()?));
        Leagues(chosen.fold(0, |all, index| all | 1 << index))
    }

    pub fn text(self) -> String {
        let chosen = LEAGUES.iter().enumerate().filter(|(i, _)| self.has(*i));
        chosen.map(|(_, l)| l.id.to_string()).collect::<Vec<_>>().join(",")
    }
}

// ---------------------------------------------------------------------------
// Matches
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Ahead,
    Live,
    Over,
    /// It was called off.
    Off,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Team {
    pub id: u32,
    pub name: String,
    pub goals: u32,
    /// Players that had to leave.
    pub reds: u32,
    /// It won, also after a shoot-out.
    pub won: bool,
    /// The colour of its shirt, and the second one.
    pub color: u32,
    pub other: u32,
    /// The version of its crest.
    pub crest: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Fixture {
    pub id: u32,
    pub league: u32,
    pub league_name: String,
    /// The country of the league, and how many people follow it.
    pub land: String,
    pub rank: u64,
    /// Seconds since 1970.
    pub start: i64,
    pub stage: Stage,
    /// The minute of a match that is played, or a word such as "Halftime". For the
    /// others something that is not usual, such as "Postponed".
    pub note: String,
    /// The one that plays at home comes first.
    pub teams: [Team; 2],
}

/// Something that has happened in a match.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Goal,
    Penalty,
    OwnGoal,
    /// A penalty that was not scored.
    Missed,
    /// A goal that did not count.
    Refused,
    Yellow,
    Red,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Moment {
    /// 0 for the team that plays at home.
    pub side: usize,
    pub kind: Kind,
    pub minute: String,
    pub player: String,
}

/// One number of a match for both teams.
#[derive(Clone, PartialEq, Debug)]
pub struct Figure {
    /// Index in `FIGURES`.
    pub what: usize,
    pub values: [String; 2],
    /// The part of all that each of them has, from 0 to 1.
    pub parts: [f32; 2],
}

#[derive(Clone, PartialEq, Debug)]
pub struct Details {
    pub fixture: Fixture,
    pub venue: String,
    /// Goals of the shoot-out.
    pub shootout: Option<[u32; 2]>,
    /// In their order.
    pub moments: Vec<Moment>,
    pub figures: Vec<Figure>,
}

/// The numbers of a match that are shown, of about fifty that there are.
const FIGURES: [(u32, &str, &str); 12] = [
    (10, "Possession", "الاستحواذ"),
    (76, "Expected goals", "الأهداف المتوقعة"),
    (3, "Shots", "التسديدات"),
    (4, "On target", "على المرمى"),
    (24, "Big chances", "فرص خطيرة"),
    (8, "Corners", "الركنيات"),
    (12, "Fouls", "الأخطاء"),
    (9, "Offsides", "التسلل"),
    (23, "Saves", "التصديات"),
    (19, "Accurate passes", "تمريرات صحيحة"),
    (1, "Yellow cards", "البطاقات الصفراء"),
    (2, "Red cards", "البطاقات الحمراء"),
];

pub fn figure_name(what: usize, l: Language) -> &'static str {
    let (_, english, arabic) = FIGURES[what.min(FIGURES.len() - 1)];
    l.t(english, arabic)
}

/// The kicks from the penalty spot after a draw are no goals of the match.
const SHOOTOUT: u32 = 11;

pub type Date = (i32, u32, u32);

/// Days since the first of January 1970.
pub fn day_number((y, m, d): Date) -> i64 {
    let (y, m) = ((y - (m <= 2) as i32) as i64, m as i64);
    let (era, year) = (y.div_euclid(400), y.rem_euclid(400));
    let day = (153 * ((m + 9) % 12) + 2) / 5 + d as i64 - 1;
    era * 146_097 + year * 365 + year / 4 - year / 100 + day - 719_468
}

/// A time in UTC such as "2026-12-27T14:00:00+00:00" in seconds since 1970.
fn seconds(text: &str) -> Option<i64> {
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<u32>().ok();
    let days = day_number((part(0, 4)? as i32, part(5, 7)?, part(8, 10)?));
    Some(days * 86_400 + part(11, 13)? as i64 * 3600 + part(14, 16)? as i64 * 60)
}

/// "#5FC9EC", or a grey when there is nothing like that.
fn color(text: &str) -> u32 {
    let value = text.strip_prefix('#').filter(|t| t.len() == 6).and_then(|t| u32::from_str_radix(t, 16).ok());
    0xFF00_0000 | value.unwrap_or(0x8A_90_9C)
}

fn team(all: &JsonObject, name: &str) -> Option<Team> {
    let o = part(all, name)?;
    let count = |name: &str| number(&o, name).unwrap_or(0.0).max(0.0) as u32;
    Some(Team {
        id: number(&o, "id")? as u32,
        name: string(&o, "name"),
        goals: count("score"),
        reds: count("redCards"),
        won: o.GetNamedBoolean(&HSTRING::from("isWinner")).unwrap_or(false),
        color: color(&string(&o, "color")),
        other: color(&string(&o, "awayColor")),
        crest: number(&o, "imageVersion").map_or(1, |v| v.max(1.0) as u32),
    })
}

/// How the service calls a match that begins as planned.
const PLANNED: [&str; 3] = ["Sched.", "Scheduled", "لم تبدأ"];

fn fixture(o: &JsonObject) -> Option<Fixture> {
    let teams = [team(o, "homeCompetitor")?, team(o, "awayCompetitor")?];
    let (word, short) = (string(o, "statusText"), string(o, "shortStatusText"));
    // Before a match and when it was called off the goals are -1.
    let counted = part(o, "homeCompetitor").and_then(|t| number(&t, "score")).is_some_and(|goals| goals >= 0.0);
    let stage = match number(o, "statusGroup")? as i32 {
        3 => Stage::Live,
        4 if counted => Stage::Over,
        4 => Stage::Off,
        _ => Stage::Ahead,
    };
    let minute = string(o, "gameTimeDisplay");
    let note = match stage {
        Stage::Live if !minute.is_empty() => minute,
        Stage::Live | Stage::Off => word,
        Stage::Over => String::new(),
        Stage::Ahead if PLANNED.contains(&short.as_str()) || PLANNED.contains(&word.as_str()) => String::new(),
        Stage::Ahead => word,
    };
    Some(Fixture {
        id: number(o, "id")? as u32,
        league: number(o, "competitionId")? as u32,
        league_name: string(o, "competitionDisplayName"),
        land: String::new(),
        rank: 0,
        start: seconds(&string(o, "startTime"))?,
        stage,
        note,
        teams,
    })
}

/// The matches of an answer, with the countries of their leagues.
fn fixtures(reply: &str) -> Vec<Fixture> {
    let Ok(all) = JsonObject::Parse(&HSTRING::from(reply)) else { return Vec::new() };
    let id = |o: &JsonObject, name: &str| number(o, name).map(|n| n as u32);
    let lands: Vec<_> = list(&all, "countries").iter().map(|o| (id(o, "id"), string(o, "name"))).collect();
    let leagues: Vec<_> = list(&all, "competitions")
        .iter()
        .map(|o| (id(o, "id"), id(o, "countryId"), number(o, "popularityRank").unwrap_or(0.0).max(0.0) as u64))
        .collect();
    let mut found: Vec<Fixture> = list(&all, "games").iter().filter_map(fixture).collect();
    for f in &mut found {
        if let Some((_, land, rank)) = leagues.iter().find(|l| l.0 == Some(f.league)) {
            f.rank = *rank;
            f.land = lands.iter().find(|l| l.0 == *land).map(|l| l.1.clone()).unwrap_or_default();
        }
    }
    found
}

fn kind(event: &JsonObject) -> Option<Kind> {
    let of = part(event, "eventType")?;
    let (id, sort) = (number(&of, "id")? as i32, number(&of, "subTypeId").unwrap_or(0.0) as i32);
    Some(match (id, sort) {
        (1, 2) => Kind::OwnGoal,
        (1, 3) => Kind::Penalty,
        (1, _) => Kind::Goal,
        (2, _) => Kind::Yellow,
        (3, _) => Kind::Red,
        (6, _) => Kind::Missed,
        (11, _) => Kind::Refused,
        _ => return None, // Players that change, and other things that are not shown.
    })
}

fn details(reply: &str, figures: &str) -> Option<Details> {
    let all = JsonObject::Parse(&HSTRING::from(reply)).ok()?;
    let game = part(&all, "game")?;
    let mut fixture = fixture(&game)?;
    let is = |o: &JsonObject, name: &str, id: u32| number(o, name) == Some(id as f64);
    let players: Vec<_> = list(&game, "members").iter().map(|o| (number(o, "id"), string(o, "name"))).collect();
    let mut moments = Vec::new();
    for event in list(&game, "events") {
        let Some(kind) = kind(&event).filter(|_| !is(&event, "stageId", SHOOTOUT)) else { continue };
        let side = is(&event, "competitorId", fixture.teams[1].id) as usize;
        let player = number(&event, "playerId");
        let extra = number(&event, "addedTime").unwrap_or(0.0) as u32;
        let minute = match number(&event, "gameTime") {
            Some(minute) if extra > 0 => format!("{}+{extra}'", minute as u32),
            Some(minute) => format!("{}'", minute as u32),
            None => String::new(),
        };
        let player = players.iter().find(|p| p.0.is_some() && p.0 == player).map(|p| p.1.clone()).unwrap_or_default();
        moments.push(Moment { side, kind, minute, player });
    }
    // Only the lists of matches count them.
    for (side, team) in fixture.teams.iter_mut().enumerate() {
        team.reds = moments.iter().filter(|m| m.side == side && m.kind == Kind::Red).count() as u32;
    }
    let shootout = list(&game, "stages").iter().find(|o| is(o, "id", SHOOTOUT)).and_then(|o| {
        let goals = |name: &str| number(o, name).filter(|n| *n >= 0.0).map(|n| n as u32);
        Some([goals("homeCompetitorScore")?, goals("awayCompetitorScore")?])
    });
    let venue = part(&game, "venue").map(|o| string(&o, "name")).unwrap_or_default();
    let figures = self::figures(figures, [fixture.teams[0].id, fixture.teams[1].id]);
    Some(Details { fixture, venue, shootout, moments, figures })
}

fn figures(reply: &str, teams: [u32; 2]) -> Vec<Figure> {
    let Ok(all) = JsonObject::Parse(&HSTRING::from(reply)) else { return Vec::new() };
    let all = list(&all, "statistics");
    let of = |id: u32, team: u32| {
        let o = all.iter().find(|o| number(o, "id") == Some(id as f64) && number(o, "competitorId") == Some(team as f64))?;
        Some((string(o, "value"), number(o, "valuePercentage").unwrap_or(0.0).clamp(0.0, 1.0) as f32))
    };
    let known = FIGURES.iter().enumerate().filter_map(|(what, (id, ..))| {
        let (home, away) = (of(*id, teams[0])?, of(*id, teams[1])?);
        // Some values name more, such as "4/8 (50%)".
        let first = |text: String| text.split(['/', ' ']).next().unwrap_or_default().to_string();
        Some(Figure { what, values: [first(home.0), first(away.0)], parts: [home.1, away.1] })
    });
    known.filter(|f| f.values.iter().all(|v| !v.is_empty())).collect()
}

// ---------------------------------------------------------------------------
// Asking
// ---------------------------------------------------------------------------

/// What someone looks at.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Ask {
    /// Everything that is played now, on this day.
    Live(Date),
    /// The leagues that were chosen, around this day.
    Days(Leagues, Date),
    One(u32),
}

/// A match that is followed: its number and its start.
pub type Followed = (u32, i64);

/// What has happened in a match that is followed.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum What {
    Begun,
    /// By the team with this index.
    Goal(usize),
    /// A goal that was told does not count.
    Refused,
    Over,
    /// It is not played as planned.
    Off,
}

#[derive(Clone, PartialEq, Debug)]
pub struct News {
    pub fixture: Fixture,
    pub what: What,
    /// The goals before that.
    pub before: [u32; 2],
    /// The goal, once it is known who scored it.
    pub by: Option<Moment>,
}

#[derive(PartialEq)]
pub enum Found {
    Fixtures(Vec<Fixture>),
    Match(Box<Details>),
}

/// While something is played, while nothing is, and after no answer came.
const PLAYED: Duration = Duration::from_secs(20);
const QUIET: Duration = Duration::from_secs(2 * 60);
pub const NO_ANSWER: Duration = Duration::from_secs(12);
/// The name of whoever scored often comes a little after the goal. So long, and so
/// often, it is looked for.
const NAME: Duration = Duration::from_secs(8);
const NAME_TRIES: u32 = 8;
/// A match may be moved to an earlier time.
const LONGEST: Duration = Duration::from_secs(30 * 60);
/// A match that begins so soon is looked at more often.
const SOON: i64 = 5 * 60;

impl Fixture {
    /// It is played, or it is about to begin. It may begin a little late.
    fn moves(&self, now: i64) -> bool {
        let soon = self.note.is_empty() && (-3 * 3600..SOON).contains(&(self.start - now));
        self.stage == Stage::Live || (self.stage == Stage::Ahead && soon)
    }

    pub fn score(&self) -> [u32; 2] {
        [self.teams[0].goals, self.teams[1].goals]
    }
}

impl Found {
    /// How long this is good for.
    pub fn pause(&self, now: i64) -> Duration {
        let any = match self {
            Found::Fixtures(all) => all.iter().any(|f| f.moves(now)),
            Found::Match(details) => details.fixture.moves(now),
        };
        if any { PLAYED } else { QUIET }
    }
}

/// Looks after the matches that are followed while nobody looks at them.
#[derive(Default)]
pub struct Follower {
    known: Vec<Fixture>,
    /// Goals of which nobody knows yet who scored them, and how often that was asked.
    nameless: Vec<(u32, usize, u32)>,
}

impl Follower {
    /// Only these from now on.
    pub fn follow(&mut self, matches: &[Followed]) {
        let kept = |id: u32| matches.iter().any(|m| m.0 == id);
        self.known.retain(|f| kept(f.id));
        self.nameless.retain(|n| kept(n.0));
    }

    /// Compare the matches with those that were known. `scorer` looks up a goal, by
    /// the match, the team and how many goals it has. Returns what is new, and when to
    /// ask again.
    pub fn compare(&mut self, all: Vec<Fixture>, now: i64, mut scorer: impl FnMut(u32, usize, u32) -> Option<Moment>) -> (Vec<News>, Duration) {
        let mut news = Vec::new();
        for fixture in all {
            let (id, score) = (fixture.id, fixture.score());
            let old = self.known.iter().position(|f| f.id == id).map(|at| self.known.swap_remove(at));
            self.known.push(fixture.clone());
            let Some(old) = old else {
                if matches!(fixture.stage, Stage::Over | Stage::Off) {
                    let what = if fixture.stage == Stage::Over { What::Over } else { What::Off };
                    news.push(News { fixture, what, before: score, by: None });
                }
                continue;
            };
            let before = old.score();
            let mut tell = |what: What, before: [u32; 2], by: Option<Moment>| {
                news.push(News { fixture: fixture.clone(), what, before, by });
            };
            if fixture.stage != Stage::Off {
                if old.stage == Stage::Ahead && fixture.stage == Stage::Live && score == [0, 0] {
                    tell(What::Begun, before, None);
                }
                if let Some(side) = [0, 1].into_iter().find(|side| score[*side] > before[*side]) {
                    let by = scorer(id, side, score[side]);
                    self.nameless.retain(|n| n.0 != id);
                    if by.is_none() {
                        self.nameless.push((id, side, 0));
                    }
                    tell(What::Goal(side), before, by);
                } else if score != before {
                    self.nameless.retain(|n| n.0 != id);
                    tell(What::Refused, before, None);
                } else if let Some(at) = self.nameless.iter().position(|n| n.0 == id) {
                    let (_, side, tries) = self.nameless[at];
                    let by = scorer(id, side, score[side]);
                    if by.is_some() || tries + 1 >= NAME_TRIES {
                        self.nameless.remove(at);
                    } else {
                        self.nameless[at].2 += 1;
                    }
                    if by.is_some() {
                        tell(What::Goal(side), score, by);
                    }
                }
            }
            match fixture.stage {
                Stage::Over if old.stage != Stage::Over => tell(What::Over, score, None),
                Stage::Off if old.stage != Stage::Off => tell(What::Off, score, None),
                _ => {}
            }
        }
        (news, self.pause(now))
    }

    fn pause(&self, now: i64) -> Duration {
        if !self.nameless.is_empty() {
            return NAME;
        }
        let until = |f: &Fixture| match f.stage {
            _ if f.moves(now) => PLAYED,
            Stage::Ahead if f.start > now => Duration::from_secs((f.start - SOON - now).max(20) as u64),
            _ => LONGEST,
        };
        self.known.iter().map(until).min().unwrap_or(NO_ANSWER).min(LONGEST)
    }
}

/// How these matches stand now. That is a very short answer.
pub fn look_at(matches: &[Followed], l: Language) -> Result<Vec<Fixture>, Offline> {
    let ids = matches.iter().map(|m| m.0.to_string()).collect::<Vec<_>>().join(",");
    let path = format!("/web/games/allscores/?appTypeId=5&langId={}&timezoneName=UTC&games={ids}", l.t("1", "27"));
    let mut all = fixtures(&fetch(&path)?);
    all.retain(|f| matches.iter().any(|m| m.0 == f.id));
    Ok(all)
}

/// The goal with which a team has so many, if it is known who scored it.
pub fn scorer(id: u32, side: usize, goals: u32, l: Language) -> Option<Moment> {
    goal_of(&details(&fetch(&path(Ask::One(id), l)).ok()?, "")?.moments, side, goals)
}

fn goal_of(moments: &[Moment], side: usize, goals: u32) -> Option<Moment> {
    let counts = |m: &&Moment| m.side == side && matches!(m.kind, Kind::Goal | Kind::Penalty | Kind::OwnGoal);
    let all: Vec<_> = moments.iter().filter(counts).collect();
    all.last().filter(|last| all.len() as u32 == goals && !last.player.is_empty()).map(|last| (*last).clone())
}

thread_local! {
    /// The connection is kept for the next question. Opening one takes longer, and
    /// moves more, than most answers.
    static SERVICE: RefCell<Option<Files<'static>>> = const { RefCell::new(None) };
}

fn fetch(path: &str) -> Result<String, Offline> {
    SERVICE.with_borrow_mut(|service| {
        let line = match service.take() {
            Some(line) => line,
            None => Files::open(AGENT, HOST, true)?,
        };
        let answer = line.get(path)?.unwrap_or_default();
        *service = Some(line); // After an error the next question begins anew.
        Ok(String::from_utf8_lossy(&answer).into_owned())
    })
}

fn path(ask: Ask, l: Language) -> String {
    let usual = format!("appTypeId=5&langId={}&timezoneName=UTC", l.t("1", "27"));
    let days = |(y, m, d): Date, before: i32, after: i32| {
        let text = |(y, m, d): Date| format!("{d:02}/{m:02}/{y}");
        format!("&startDate={}&endDate={}", text(add_days(y, m, d, -before)), text(add_days(y, m, d, after)))
    };
    match ask {
        // Around the world it may still be yesterday, or tomorrow already.
        Ask::Live(today) => format!("/web/games/allscores/?{usual}&sports=1{}&onlyLiveGames=true", days(today, 1, 1)),
        Ask::Days(leagues, today) => format!("/web/games/?{usual}&competitions={}{}", leagues.text(), days(today, 2, 2)),
        Ask::One(id) => format!("/web/game/?{usual}&gameId={id}"),
    }
}

pub fn look(ask: Ask, l: Language) -> Result<Found, Offline> {
    let reply = fetch(&path(ask, l))?;
    let Ask::One(id) = ask else { return Ok(Found::Fixtures(fixtures(&reply))) };
    // The numbers stand on a page of their own. A match is good without them.
    let figures = fetch(&format!("/web/game/stats/?appTypeId=5&langId=1&timezoneName=UTC&games={id}")).unwrap_or_default();
    details(&reply, &figures).map(|d| Found::Match(Box::new(d))).ok_or(Offline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leagues_are_kept_by_their_numbers() {
        assert_eq!(Leagues::parse(None), Leagues::USUAL);
        assert_eq!(Leagues::USUAL.text(), "552,7,11,17,25");
        let some = Leagues::parse(Some(" 7, 572 ,nothing,99999"));
        assert_eq!((some.text().as_str(), some.has(1), some.has(0)), ("7,572", true, false));
        assert!(Leagues::parse(Some("")).is_empty(), "nobody has to like one");
        let all = (0..LEAGUES.len()).fold(Leagues::parse(Some("")), Leagues::turned);
        assert_eq!(Leagues::parse(Some(&all.text())), all);
        assert!((0..LEAGUES.len()).fold(all, Leagues::turned).is_empty());
        for (i, l) in LEAGUES.iter().enumerate() {
            assert_eq!(known(l.id), Some(i), "{} is there twice", l.english);
        }
    }

    #[test]
    fn times_and_colours_are_read() {
        assert_eq!(day_number((1970, 1, 1)), 0);
        assert_eq!(day_number((2000, 3, 1)), 11_017);
        assert_eq!(day_number((2026, 12, 27)) - day_number((2026, 2, 28)), 302);
        assert_eq!(day_number((2028, 3, 1)) - day_number((2028, 2, 28)), 2);
        assert_eq!(seconds("1970-01-02T01:30:00+00:00"), Some(86_400 + 5400));
        assert_eq!(seconds("soon"), None);
        assert_eq!(color("#5FC9EC"), rgb(0x5F, 0xC9, 0xEC));
        assert_eq!(color(""), rgb(0x8A, 0x90, 0x9C));
    }

    const LIST: &str = r##"{"countries":[{"id":1,"name":"Seeland"}],
        "competitions":[{"id":7,"countryId":1,"popularityRank":500.0}],
        "games":[
        {"id":1,"competitionId":7,"competitionDisplayName":"First League","startTime":"2026-12-27T14:00:00+00:00","statusGroup":3,"statusText":"2nd Half","shortStatusText":"2nd Half","gameTimeDisplay":"61'",
         "homeCompetitor":{"id":10,"name":"Harbour","score":2.0,"color":"#102030","awayColor":"#FFFFFF","redCards":1},
         "awayCompetitor":{"id":11,"name":"Lighthouse","score":0.0,"color":"#FFFFFF"}},
        {"id":2,"competitionId":7,"startTime":"2026-12-27T16:00:00+00:00","statusGroup":2,"statusText":"Scheduled","shortStatusText":"Sched.",
         "homeCompetitor":{"id":12,"name":"Dunes","score":-1.0},"awayCompetitor":{"id":13,"name":"Pier","score":-1.0}},
        {"id":3,"competitionId":8,"startTime":"2026-12-26T16:00:00+00:00","statusGroup":4,"statusText":"After Penalties","shortStatusText":"After Penalties",
         "homeCompetitor":{"id":14,"name":"Reef","score":1.0,"isWinner":false},"awayCompetitor":{"id":15,"name":"Bay","score":1.0,"isWinner":true}},
        {"id":4,"competitionId":8,"startTime":"2026-12-26T16:00:00+00:00","statusGroup":4,"statusText":"Canceled","shortStatusText":"Canc.",
         "homeCompetitor":{"id":14,"name":"Reef","score":-1.0},"awayCompetitor":{"id":15,"name":"Bay","score":-1.0}},
        {"id":5,"competitionId":8,"startTime":"2026-12-26T16:00:00+00:00","statusGroup":3,"statusText":"Halftime","shortStatusText":"HT","gameTimeDisplay":"",
         "homeCompetitor":{"id":14,"name":"Reef","score":0.0},"awayCompetitor":{"id":15,"name":"Bay","score":0.0}},
        {"id":6,"statusGroup":3}]}"##;

    #[test]
    fn a_list_of_matches_is_understood() {
        let all = fixtures(LIST);
        assert_eq!(all.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 2, 3, 4, 5], "half a match is left out");
        let f = &all[0];
        assert_eq!((f.stage, f.note.as_str(), f.land.as_str(), f.rank), (Stage::Live, "61'", "Seeland", 500));
        assert_eq!((f.teams[0].goals, f.teams[0].reds, f.teams[1].goals, f.teams[1].reds), (2, 1, 0, 0));
        assert_eq!((f.teams[0].color, f.teams[0].other), (rgb(16, 32, 48), rgb(255, 255, 255)));
        assert_eq!((all[1].stage, all[1].note.as_str(), all[1].teams[0].goals), (Stage::Ahead, "", 0));
        assert_eq!((all[2].stage, all[2].teams[0].won, all[2].teams[1].won), (Stage::Over, false, true));
        assert_eq!((all[3].stage, all[3].note.as_str()), (Stage::Off, "Canceled"));
        assert_eq!((all[4].stage, all[4].note.as_str(), all[4].land.as_str()), (Stage::Live, "Halftime", ""));
        assert!(fixtures("<html>").is_empty() && fixtures("{}").is_empty());
    }

    const GAME: &str = r##"{"game":{"id":9,"competitionId":7,"competitionDisplayName":"Cup","startTime":"2026-12-20T18:00:00+00:00","statusGroup":4,"statusText":"After Penalties",
        "homeCompetitor":{"id":10,"name":"Harbour","score":1.0},"awayCompetitor":{"id":11,"name":"Lighthouse","score":1.0,"isWinner":true},
        "venue":{"name":"North Ground"},
        "stages":[{"id":7,"homeCompetitorScore":1.0,"awayCompetitorScore":0.0},{"id":11,"homeCompetitorScore":1.0,"awayCompetitorScore":3.0}],
        "members":[{"id":1,"name":"Ann One"},{"id":2,"name":"Ben Two"}],
        "events":[
         {"competitorId":10,"stageId":7,"gameTime":45.0,"addedTime":2,"playerId":1,"eventType":{"id":1,"subTypeId":3}},
         {"competitorId":11,"stageId":9,"gameTime":60.0,"addedTime":0,"playerId":1,"eventType":{"id":1,"subTypeId":2}},
         {"competitorId":11,"stageId":9,"gameTime":70.0,"playerId":2,"eventType":{"id":1000,"subTypeId":-1}},
         {"competitorId":11,"stageId":9,"gameTime":71.0,"playerId":7,"eventType":{"id":2,"subTypeId":-1}},
         {"competitorId":10,"stageId":10,"gameTime":99.0,"playerId":2,"eventType":{"id":3,"subTypeId":-1}},
         {"competitorId":10,"stageId":11,"gameTime":121.0,"playerId":2,"eventType":{"id":1,"subTypeId":3}}]}}"##;
    const FIGURES_OF_IT: &str = r##"{"statistics":[
        {"id":10,"competitorId":10,"value":"57%","valuePercentage":0.57},{"id":10,"competitorId":11,"value":"43%","valuePercentage":0.43},
        {"id":19,"competitorId":11,"value":"43/50 (86%)","valuePercentage":0.25},{"id":19,"competitorId":10,"value":"130/150 (87%)","valuePercentage":0.75},
        {"id":8,"competitorId":10,"value":"3","valuePercentage":1.0},
        {"id":999,"competitorId":10,"value":"3","valuePercentage":1.0},{"id":999,"competitorId":11,"value":"0","valuePercentage":0.0}]}"##;

    #[test]
    fn one_match_is_understood() {
        let d = details(GAME, FIGURES_OF_IT).unwrap();
        assert_eq!((d.venue.as_str(), d.shootout, d.fixture.stage), ("North Ground", Some([1, 3]), Stage::Over));
        let told: Vec<_> = d.moments.iter().map(|m| (m.side, m.kind, m.minute.as_str(), m.player.as_str())).collect();
        let wanted = [
            (0, Kind::Penalty, "45+2'", "Ann One"),
            (1, Kind::OwnGoal, "60'", "Ann One"),
            (1, Kind::Yellow, "71'", ""),
            (0, Kind::Red, "99'", "Ben Two"),
        ];
        assert_eq!(told, wanted, "no changes of players, and nothing of the shoot-out");
        assert_eq!((d.fixture.teams[0].reds, d.fixture.teams[1].reds), (1, 0));
        let names: Vec<_> = d.figures.iter().map(|f| (figure_name(f.what, Language::English), f.values[0].as_str(), f.values[1].as_str())).collect();
        assert_eq!(names, [("Possession", "57%", "43%"), ("Accurate passes", "130", "43")], "only what both have");
        assert_eq!(d.figures[0].parts, [0.57, 0.43]);
        assert!(details(GAME, "").is_some_and(|d| d.figures.is_empty()), "good without the numbers");
        assert!(details("{}", "").is_none());
    }

    #[test]
    fn it_asks_only_as_often_as_something_can_change() {
        let mut all = fixtures(LIST);
        let now = all[1].start;
        assert_eq!(Found::Fixtures(all.clone()).pause(now - 9 * 3600), PLAYED, "one is played");
        all.retain(|f| f.stage != Stage::Live);
        assert_eq!(Found::Fixtures(all.clone()).pause(now - 3600), QUIET);
        assert_eq!(Found::Fixtures(all.clone()).pause(now - 60), PLAYED, "it is about to begin");
        assert_eq!(Found::Fixtures(all.clone()).pause(now + 600), PLAYED, "it begins late");
        assert_eq!(Found::Fixtures(all).pause(now + 5 * 3600), QUIET);
        assert_eq!(Found::Fixtures(Vec::new()).pause(now), QUIET);
    }

    #[test]
    fn matches_that_are_followed_tell_their_news() {
        let at = |stage: Stage, score: [u32; 2]| {
            let mut f = fixtures(LIST).remove(0);
            (f.stage, f.teams[0].goals, f.teams[1].goals) = (stage, score[0], score[1]);
            f
        };
        let (mut follower, start) = (Follower::default(), at(Stage::Ahead, [0, 0]).start);
        let goal = Moment { side: 1, kind: Kind::Goal, minute: "61'".into(), player: "Ann One".into() };
        let nobody = |_: u32, _: usize, _: u32| None;
        let mut step = |f: Fixture, now: i64, by: Option<Moment>| {
            let (news, pause) = follower.compare(vec![f], now, |_, _, _| by.clone());
            (news.into_iter().map(|n| (n.what, n.before, n.by.is_some())).collect::<Vec<_>>(), pause)
        };
        let ahead = |note: &str| Fixture { note: note.into(), ..at(Stage::Ahead, [0, 0]) };
        assert_eq!(step(ahead(""), start - 7200, None), (vec![], LONGEST), "it begins in two hours");
        assert_eq!(step(ahead(""), start - 900, None), (vec![], Duration::from_secs(600)));
        assert_eq!(step(ahead(""), start + 60, None), (vec![], PLAYED));
        assert_eq!(step(at(Stage::Live, [0, 0]), start + 90, None), (vec![(What::Begun, [0, 0], false)], PLAYED));
        assert_eq!(step(at(Stage::Live, [0, 0]), start + 90, None), (vec![], PLAYED));
        assert_eq!(step(at(Stage::Live, [0, 1]), start, Some(goal.clone())), (vec![(What::Goal(1), [0, 0], true)], PLAYED));
        // Nobody knows yet who scored, so it is told again.
        assert_eq!(step(at(Stage::Live, [1, 1]), start, None), (vec![(What::Goal(0), [0, 1], false)], NAME));
        assert_eq!(step(at(Stage::Live, [1, 1]), start, None), (vec![], NAME));
        assert_eq!(step(at(Stage::Live, [1, 1]), start, Some(goal.clone())), (vec![(What::Goal(0), [1, 1], true)], PLAYED));
        assert_eq!(step(at(Stage::Live, [0, 1]), start, None), (vec![(What::Refused, [1, 1], false)], PLAYED));
        assert_eq!(step(at(Stage::Over, [0, 2]), start, Some(goal)), (vec![(What::Goal(1), [0, 1], true), (What::Over, [0, 2], false)], LONGEST));
        assert_eq!(step(at(Stage::Over, [0, 2]), start, None), (vec![], LONGEST));

        // The name never comes.
        let mut follower = Follower::default();
        follower.compare(vec![at(Stage::Live, [0, 0])], start, nobody);
        let asked = (0..20).take_while(|_| follower.compare(vec![at(Stage::Live, [1, 0])], start, nobody).1 == NAME).count();
        assert_eq!(asked as u32, NAME_TRIES);
        // One that was over before the island was started again.
        let mut follower = Follower::default();
        assert_eq!(follower.compare(vec![at(Stage::Over, [1, 0])], start, nobody).0[0].what, What::Over);
        follower.follow(&[]);
        assert!(follower.known.is_empty());
        assert_eq!(follower.compare(vec![at(Stage::Off, [0, 0])], start, nobody).0[0].what, What::Off);
    }

    #[test]
    fn a_goal_has_its_player() {
        let moments = details(GAME, "").unwrap().moments;
        assert_eq!(goal_of(&moments, 0, 1).map(|m| m.player), Some("Ann One".to_string()));
        assert_eq!(goal_of(&moments, 0, 2), None, "the second goal is not in the answer yet");
        assert_eq!(goal_of(&moments, 1, 1).map(|m| m.kind), Some(Kind::OwnGoal));
        let nameless: Vec<_> = moments.into_iter().map(|m| Moment { player: String::new(), ..m }).collect();
        assert_eq!(goal_of(&nameless, 0, 1), None);
    }

    #[test]
    fn questions_name_only_what_is_wanted() {
        let live = path(Ask::Live((2026, 12, 31)), Language::English);
        assert!(live.contains("langId=1&") && live.contains("startDate=30/12/2026&endDate=01/01/2027&onlyLiveGames=true"), "{live}");
        let days = path(Ask::Days(Leagues::parse(Some("7,572")), (2026, 3, 1)), Language::Arabic);
        assert!(days.contains("langId=27&") && days.contains("competitions=7,572&startDate=27/02/2026&endDate=03/03/2026"), "{days}");
        assert!(path(Ask::One(77), Language::English).ends_with("&gameId=77"));
    }

    /// Asks the real service: `cargo test real_matches -- --ignored --nocapture`.
    #[test]
    #[ignore = "asks the real service, and takes half a minute"]
    fn real_connection_stays() {
        let today = (2026, 12, 27);
        let ask = || {
            let began = std::time::Instant::now();
            look(Ask::Live(today), Language::English).unwrap();
            began.elapsed()
        };
        let first = ask();
        std::thread::sleep(PLAYED + Duration::from_secs(1));
        println!("{first:?} for the first answer, {:?} for the one after a pause", ask());
    }

    #[test]
    #[ignore]
    fn real_matches() {
        let (y, m, d) = (2026, 12, 27);
        let ask = |ask| match look(ask, Language::English).unwrap() {
            Found::Fixtures(all) => all,
            Found::Match(_) => panic!("a list was asked for"),
        };
        let live = ask(Ask::Live((y, m, d)));
        println!("{} are played", live.len());
        // Those that have just ended are still there.
        let played = |f: &Fixture| (f.stage == Stage::Live && !f.note.is_empty()) || f.stage == Stage::Over;
        assert!(live.iter().all(|f| played(f) && !f.league_name.is_empty()));
        let days = ask(Ask::Days(Leagues::USUAL, (y, m, d)));
        println!("{} in five leagues", days.len());
        assert!(!days.is_empty() && days.iter().all(|f| known(f.league).is_some_and(|i| i < 5)));
        let over = days.iter().rfind(|f| f.stage == Stage::Over).unwrap();
        let Ok(Found::Match(one)) = look(Ask::One(over.id), Language::Arabic) else { panic!("no match") };
        println!("{} moments, {} numbers", one.moments.len(), one.figures.len());
        assert!(one.figures.len() > 8 && one.moments.iter().all(|m| !m.minute.is_empty()));
        let goals = |side| one.moments.iter().filter(|m| m.side == side && matches!(m.kind, Kind::Goal | Kind::Penalty | Kind::OwnGoal)).count() as u32;
        assert_eq!([goals(0), goals(1)], one.fixture.score());
        let again = look_at(&[(over.id, over.start)], Language::English).unwrap();
        assert_eq!((again.len(), again[0].id, again[0].score()), (1, over.id, over.score()));
        if let Some(side) = [0, 1].into_iter().find(|side| goals(*side) > 0) {
            println!("the last goal of one side: {:?}", scorer(over.id, side, goals(side), Language::English).map(|m| (m.minute, m.kind)));
        }
    }
}
