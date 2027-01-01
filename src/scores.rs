// The page of football: what is played now and around today, one match with all that
// has happened in it, and the leagues that the user likes. Where all of it comes from
// is in football.rs.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::app::{App, Hit, Panel, H_EMPTY, LIST_TOP, LIST_VIEW};
use crate::clips::unix_ms;
use crate::crests::{Crest, SIZES};
use crate::decor::crescent;
use crate::football::{
    day_number, figure_name, known, Ask, Date, Details, Figure, Fixture, Flag, Followed, Found, Kind, Leagues, Moment, News,
    Stage, Team, What, LEAGUES,
};
use crate::gfx::{Align, Canvas, Picture};
use crate::pages::{row_button, scroll_bar, small_button};
use crate::settings::{settings_path, Language, Settings};
use crate::system;
use crate::theme::Palette;
use crate::ui::clip_page;
use crate::util::{ease_out, fade, rgb, smoothstep, weekday};
use crate::widgets::{self, add_hit, button, card, empty, icon, rolling, segments, MARGIN};
use crate::workers::{CrestCmd, ScoresCmd};

/// One league in the list: its name, and its matches below that.
const HEAD_H: f32 = 28.0;
const ROW_H: f32 = 37.0;
const FOOT_H: f32 = 4.0;
/// Space between two leagues.
const SPACE: f32 = 7.0;
/// Distance between two rows of the list, for the wheel.
pub const PITCH: f32 = ROW_H;

/// The card with the two teams of a match, and what is below it.
const TEAMS_H: f32 = 92.0;
const DETAILS_TOP: f32 = LIST_TOP + TEAMS_H + 8.0;
const MOMENT_H: f32 = 27.0;
const FIGURE_H: f32 = 34.0;
const INSIDE: f32 = 5.0;
/// A card that only says that there is nothing.
const NOTHING_H: f32 = 44.0;

/// The leagues stand in two columns.
const CHOICE_PITCH: f32 = 30.0;
const CHOICE_H: f32 = 26.0;

/// The button that follows a match.
const FOLLOW_W: f32 = 92.0;
/// Most matches that are followed, and when one is forgotten that never ended.
const MOST_FOLLOWED: usize = 12;
const FORGOTTEN: i64 = 8 * 3600;

/// An answer is shown for so long after a new one was due.
const OLD: Duration = Duration::from_secs(2 * 60);
/// Most answers that are kept, and crests.
const MOST_ANSWERS: usize = 12;
const MOST_CRESTS: usize = 240;

/// Which matches are shown. In the order of the buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum When {
    Live,
    Yesterday,
    Today,
    Tomorrow,
}

impl When {
    const ALL: [When; 4] = [When::Live, When::Yesterday, When::Today, When::Tomorrow];

    fn name(self, l: Language) -> &'static str {
        match self {
            When::Live => l.t("Live", "الآن"),
            When::Yesterday => l.t("Yesterday", "أمس"),
            When::Today => l.t("Today", "اليوم"),
            When::Tomorrow => l.t("Tomorrow", "غدًا"),
        }
    }
}

/// A question, and the language of its answer.
pub type Question = (Ask, Language);

/// The matches of one league, and their place in the list.
#[derive(Clone, PartialEq, Debug)]
struct Group {
    y: f32,
    h: f32,
    /// The place in `LEAGUES`.
    league: Option<usize>,
    name: String,
    fixtures: Vec<Fixture>,
}

/// The crest of a team.
pub enum Badge {
    Coming,
    /// The team has none, or there is no answer.
    Missing,
    Here(Picture),
}

pub struct Scores {
    pub when: When,
    /// The leagues are being chosen.
    choosing: bool,
    /// The match that is open, and how far the list was scrolled before.
    open: Option<(Fixture, f32)>,
    /// Its numbers are shown, not what has happened.
    pub figures: bool,
    /// The answers, and when each of them gets old.
    answers: HashMap<Question, (Found, Instant)>,
    /// What is asked for at the moment.
    wanted: Option<Question>,
    /// The last question had no answer.
    offline: bool,
    groups: Vec<Group>,
    /// The goals before the last answer where they were others, and how far their
    /// digits have rolled to those of now, 0 to 1.
    before: HashMap<u32, [u32; 2]>,
    pub goal_t: f32,
    /// Matches whose goals are told while the island is folded, and what the worker
    /// knows of that.
    followed: Vec<Followed>,
    sent: (Vec<Followed>, Language),
    /// The matches of today are wanted before anyone opens the page.
    pub early: bool,
    /// The page opens with this match, because someone goes to its goal.
    pub next: Option<Fixture>,
    pub crests: HashMap<Crest, Badge>,
    /// Counts the changes that are seen on the page.
    pub version: u32,
}

fn followed_path() -> PathBuf {
    settings_path().with_file_name("matches.txt")
}

/// One line for each match: its number and its start.
fn parse_followed(text: &str, now: i64) -> Vec<Followed> {
    let line = |line: &str| {
        let (id, start) = line.split_once(' ')?;
        Some((id.parse().ok()?, start.trim().parse().ok()?))
    };
    // Those of yesterday are over.
    let mut all: Vec<Followed> = text.lines().filter_map(line).filter(|m| now - m.1 < FORGOTTEN).collect();
    all.truncate(MOST_FOLLOWED);
    all
}

fn save_followed(all: &[Followed]) {
    let path = followed_path();
    if all.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    let _ = crate::util::save_file(&path, all.iter().map(|(id, start)| format!("{id} {start}\n")).collect::<String>());
}

impl Scores {
    pub fn new() -> Scores {
        let text = std::fs::read_to_string(followed_path()).unwrap_or_default();
        Scores {
            followed: parse_followed(&text, unix_ms() as i64 / 1000),
            sent: (Vec::new(), Language::English),
            early: false,
            next: None,
            crests: HashMap::new(),
            when: When::Live,
            choosing: false,
            open: None,
            figures: false,
            answers: HashMap::new(),
            wanted: None,
            offline: false,
            groups: Vec::new(),
            before: HashMap::new(),
            goal_t: 1.0,
            version: 0,
        }
    }

    /// Football was switched off. Only the matches that are followed are kept.
    pub fn forget(&mut self) {
        self.answers.clear();
        self.groups.clear();
        self.crests.clear();
        (self.open, self.next) = (None, None);
    }

    /// Someone comes to the page.
    pub fn open(&mut self) {
        (self.choosing, self.figures) = (false, false);
        self.open = self.next.take().map(|fixture| (fixture, 0.0));
        // There may be an answer by now.
        self.crests.retain(|_, badge| !matches!(badge, Badge::Missing));
        self.version += 1;
    }

    /// Does the user follow this match?
    pub fn follows(&self, id: u32) -> bool {
        self.followed.iter().any(|m| m.0 == id)
    }

    /// There is a way back to the list.
    pub fn is_deep(&self) -> bool {
        self.choosing || self.open.is_some()
    }

    /// The matches of today in the leagues that the user likes, in the order of the
    /// page. None if nobody has asked for them lately.
    pub fn of_today(&self, app: &App) -> Option<Vec<Fixture>> {
        let (l, liked, date) = (app.settings.language, app.settings.leagues, app.local_today());
        if !app.settings.football || liked.is_empty() {
            return None;
        }
        let Found::Fixtures(all) = self.answer((Ask::Days(liked, date), l))? else { return None };
        let (today, ahead) = (day_number(date), system::utc_offset());
        let seen = all.iter().filter(|f| local(f.start, ahead).0 == today && known(f.league).is_some_and(|i| liked.has(i)));
        Some(groups(seen.cloned(), liked, l).into_iter().flat_map(|g| g.fixtures).collect())
    }

    fn answer(&self, question: Question) -> Option<&Found> {
        self.answers.get(&question).filter(|(_, due)| Instant::now() < *due + OLD).map(|(found, _)| found)
    }
}

/// The goals of the matches that have others by now.
fn scored(before: &Found, now: &Found) -> HashMap<u32, [u32; 2]> {
    let all = |found: &Found| match found {
        Found::Fixtures(all) => all.iter().map(|f| (f.id, f.score())).collect(),
        Found::Match(details) => HashMap::from([(details.fixture.id, details.fixture.score())]),
    };
    let now: HashMap<u32, [u32; 2]> = all(now);
    all(before).into_iter().filter(|(id, goals)| now.get(id).is_some_and(|new| new != goals)).collect()
}

/// The matches of the leagues, those that the user likes first and then those that
/// most people follow.
fn groups(fixtures: impl Iterator<Item = Fixture>, liked: Leagues, l: Language) -> Vec<Group> {
    let mut all: Vec<Group> = Vec::new();
    for f in fixtures {
        match all.iter_mut().find(|g| g.fixtures[0].league == f.league) {
            Some(group) => group.fixtures.push(f),
            None => {
                let league = known(f.league);
                let name = match league {
                    Some(index) => LEAGUES[index].name(l).to_string(),
                    None if f.land.is_empty() => f.league_name.clone(),
                    None => format!("{} · {}", f.land, f.league_name),
                };
                all.push(Group { y: 0.0, h: 0.0, league, name, fixtures: vec![f] });
            }
        }
    }
    all.sort_by_cached_key(|g| {
        let place = g.league.filter(|index| liked.has(*index)).unwrap_or(usize::MAX);
        (place, Reverse(g.fixtures[0].rank), g.name.clone())
    });
    let mut y = 0.0;
    for group in &mut all {
        group.fixtures.sort_by_key(|f| (f.start, f.id));
        (group.y, group.h) = (y, HEAD_H + group.fixtures.len() as f32 * ROW_H + FOOT_H);
        y += group.h + SPACE;
    }
    all
}

/// The day of a match on the calendar of this computer, which is `ahead` minutes
/// ahead of UTC, and the minute of that day.
fn local(start: i64, ahead: i32) -> (i64, i32) {
    let here = start + ahead as i64 * 60;
    (here.div_euclid(86_400), (here.rem_euclid(86_400) / 60) as i32)
}

// ---------------------------------------------------------------------------
// What happens on the page
// ---------------------------------------------------------------------------

impl App {
    /// What has to be known for what is seen. Nothing is asked for while nobody
    /// looks.
    fn question(&self) -> Option<Question> {
        let s = &self.scores;
        if !self.expanded || self.panel != Panel::Matches || s.choosing {
            let wanted = s.early || self.cards.wants_matches;
            return wanted.then(|| (Ask::Days(self.settings.leagues, self.local_today()), self.settings.language));
        }
        let ask = match (&s.open, s.when) {
            (Some((fixture, _)), _) => Ask::One(fixture.id),
            (None, When::Live) => Ask::Live(self.local_today()),
            (None, _) if self.settings.leagues.is_empty() => return None,
            (None, _) => Ask::Days(self.settings.leagues, self.local_today()),
        };
        Some((ask, self.settings.language))
    }

    /// Ask for something else when something else is seen, or followed.
    pub fn watch_scores(&mut self) {
        let (l, sent) = (self.settings.language, &self.scores.sent);
        let followed = if self.settings.football { self.scores.followed.as_slice() } else { &[] };
        if sent.0 != followed || (sent.1 != l && !followed.is_empty()) {
            self.scores.sent = (followed.to_vec(), l);
            self.workers.scores(ScoresCmd::Follow(followed.to_vec(), l));
        }
        let question = self.question();
        if question == self.scores.wanted {
            return;
        }
        (self.scores.wanted, self.scores.offline) = (question, false);
        let due = question.and_then(|q| self.scores.answers.get(&q)).map(|(_, due)| *due);
        self.workers.scores(ScoresCmd::Look(question.map(|q| (q, due))));
        if question.is_some() {
            self.arrange();
        }
    }

    /// An answer came, or None did.
    pub fn set_scores(&mut self, question: Question, found: Option<Found>, due: Instant) {
        self.scores.early = false;
        let answers = &mut self.scores.answers;
        let offline = found.is_none();
        let mut same = offline == self.scores.offline;
        if let Some(found) = found {
            let before = answers.get(&question).map(|(before, _)| before);
            same &= before == Some(&found);
            let news = before.map(|before| scored(before, &found)).unwrap_or_default();
            if !news.is_empty() && self.scores.wanted == Some(question) {
                (self.scores.before, self.scores.goal_t) = (news, 0.0);
            }
            answers.insert(question, (found, due));
            while answers.len() > MOST_ANSWERS {
                let Some(oldest) = answers.iter().min_by_key(|(_, (_, due))| *due).map(|(q, _)| *q) else { break };
                answers.remove(&oldest);
            }
        }
        if self.scores.wanted == Some(question) {
            self.scores.offline = offline;
            // An old answer goes away when no new one comes.
            if !same || offline {
                self.arrange();
            }
        }
    }

    /// Put what is known into its places.
    fn arrange(&mut self) {
        let (l, liked) = (self.settings.language, self.settings.leagues);
        let answer = self.question().and_then(|q| self.scores.answer(q));
        if self.scores.open.is_some() {
            if let Some(Found::Match(details)) = answer {
                let fixture = details.fixture.clone();
                self.scores.open = self.scores.open.take().map(|(_, y)| (fixture, y));
            }
        } else {
            let all = match answer {
                Some(Found::Fixtures(all)) => all.as_slice(),
                _ => &[],
            };
            let (today, ahead) = (day_number(self.local_today()), system::utc_offset());
            let day = match self.scores.when {
                When::Live => None,
                When::Yesterday => Some(today - 1),
                When::Today => Some(today),
                When::Tomorrow => Some(today + 1),
            };
            let seen = all.iter().filter(|f| day.is_none_or(|day| local(f.start, ahead).0 == day));
            self.scores.groups = groups(seen.cloned(), liked, l);
        }
        self.scores.version += 1;
        let last = (list_height(self) - LIST_VIEW).max(0.0);
        if self.list_to > last {
            (self.list_y, self.list_to) = (last, last);
        }
        self.next_frame = Instant::now();
    }

    /// Follow a match from now on, or not any more.
    pub fn follow_match(&mut self, id: u32) {
        let s = &mut self.scores;
        if s.followed.iter().any(|m| m.0 == id) {
            s.followed.retain(|m| m.0 != id);
        } else {
            let open = s.open.iter().map(|(fixture, _)| fixture);
            let Some(fixture) = open.chain(s.groups.iter().flat_map(|g| &g.fixtures)).find(|f| f.id == id) else { return };
            s.followed.push((id, fixture.start));
            // The oldest one goes.
            let more = s.followed.len().saturating_sub(MOST_FOLLOWED);
            s.followed.drain(..more);
        }
        s.version += 1;
        save_followed(&s.followed);
        self.next_frame = Instant::now();
    }

    pub fn set_news(&mut self, news: News, now: Instant) {
        if !self.settings.football || !self.scores.follows(news.fixture.id) {
            return; // Found just before that was given up.
        }
        if matches!(news.what, What::Over | What::Off) {
            self.follow_match(news.fixture.id);
        }
        // Whoever looks at the match sees it there.
        let open = self.scores.open.as_ref().is_some_and(|(fixture, _)| fixture.id == news.fixture.id);
        if !(open && self.expanded && self.panel == Panel::Matches) {
            self.tell_match(news, now);
        }
    }

    /// Get a crest, unless it is here or on its way.
    fn ask_for_crest(&mut self, crest: Crest) {
        let crests = &mut self.scores.crests;
        if crests.contains_key(&crest) {
            return;
        }
        if crests.len() >= MOST_CRESTS {
            // Those that are seen come back from the disk.
            crests.retain(|_, badge| matches!(badge, Badge::Coming));
        }
        crests.insert(crest, Badge::Coming);
        self.workers.crests(CrestCmd::Get(crest));
    }

    pub fn set_crest(&mut self, crest: Crest, picture: Option<Picture>) {
        self.scores.crests.insert(crest, picture.map_or(Badge::Missing, Badge::Here));
        self.scores.version += 1;
        self.next_frame = Instant::now();
    }

    pub fn show_day(&mut self, when: When) {
        self.scores.when = when;
        (self.list_y, self.list_to) = (0.0, 0.0);
        self.arrange();
    }

    /// Another part of the page comes in from this side.
    fn turn_scores(&mut self, side: f32, scrolled: f32) {
        self.turn(side);
        (self.list_y, self.list_to) = (scrolled, scrolled);
        self.hover_hit = None;
        self.hits.clear();
        self.scores.version += 1;
        self.next_frame = Instant::now();
    }

    pub fn open_fixture(&mut self, id: u32) {
        let fixture = self.scores.groups.iter().flat_map(|g| &g.fixtures).find(|f| f.id == id).cloned();
        if let Some(fixture) = fixture {
            (self.scores.open, self.scores.figures) = (Some((fixture, self.list_to)), false);
            self.turn_scores(1.0, 0.0);
        }
    }

    pub fn show_figures(&mut self, figures: bool) {
        self.scores.figures = figures;
        (self.list_y, self.list_to) = (0.0, 0.0);
        self.scores.version += 1;
    }

    pub fn choose_leagues(&mut self) {
        self.scores.choosing = true;
        self.turn_scores(1.0, 0.0);
    }

    /// Back to the list.
    pub fn leave_scores(&mut self) {
        let scrolled = self.scores.open.take().map_or(0.0, |(_, y)| y);
        self.scores.choosing = false;
        self.arrange();
        self.turn_scores(-1.0, scrolled);
    }
}

/// What the page shows, for `ui::scene_key`.
pub fn hash(app: &App, h: &mut impl Hasher) {
    let s = &app.scores;
    (s.version, s.when, s.choosing, s.figures, s.offline, s.goal_t.to_bits()).hash(h);
    (app.list_y.to_bits(), app.drag.is_some()).hash(h);
}

// ---------------------------------------------------------------------------
// Sizes
// ---------------------------------------------------------------------------

/// What is known about the match that is open.
fn details(app: &App) -> Option<&Details> {
    let (fixture, _) = app.scores.open.as_ref()?;
    match app.scores.answer((Ask::One(fixture.id), app.settings.language)) {
        Some(Found::Match(details)) => Some(details),
        _ => None,
    }
}

pub fn list_height(app: &App) -> f32 {
    let s = &app.scores;
    if s.open.is_none() {
        return s.groups.last().map_or(0.0, |g| g.y + g.h);
    }
    let rows = details(app).map_or(0.0, |d| match s.figures {
        true => d.figures.len() as f32 * FIGURE_H,
        false => d.moments.len() as f32 * MOMENT_H,
    });
    if rows > 0.0 { rows + 2.0 * INSIDE } else { 0.0 }
}

/// Top edge and height of the part that scrolls.
pub fn list_area(app: &App) -> (f32, f32) {
    (if app.scores.open.is_some() { DETAILS_TOP } else { LIST_TOP }, LIST_VIEW)
}

/// The page is as long as what it has to show.
pub fn height(app: &App) -> f32 {
    let s = &app.scores;
    if s.choosing {
        return LIST_TOP + LEAGUES.len().div_ceil(2) as f32 * CHOICE_PITCH + MARGIN - 4.0;
    }
    let list = list_height(app).min(LIST_VIEW);
    match s.open {
        Some(_) => DETAILS_TOP + if list > 0.0 { list } else { NOTHING_H } + MARGIN,
        None if s.groups.is_empty() => H_EMPTY + if app.settings.leagues.is_empty() && s.when != When::Live { 34.0 } else { 10.0 },
        None => LIST_TOP + list + MARGIN,
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

pub fn draw(app: &mut App, c: &mut Canvas) {
    if app.scores.choosing {
        draw_leagues(app, c);
    } else if let Some((fixture, _)) = app.scores.open.clone() {
        draw_match(app, c, &fixture);
    } else {
        draw_list(app, c);
    }
}

/// The round button that goes back to the list. What is beside it begins at the
/// returned place, and is so wide.
fn back(app: &mut App, c: &mut Canvas) -> (f32, f32) {
    let color = app.palette.text;
    small_button(app, c, Hit::ScoresBack, icon::LEFT, MARGIN + 14.0, 66.0, color);
    (MARGIN + 34.0, app.widths().1 - 34.0)
}

fn draw_list(app: &mut App, c: &mut Canvas) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    let days = When::ALL.map(|when| (Hit::When(when), when.name(l)));
    segments(app, c, &days, Some(app.scores.when as usize), MARGIN, 52.0, inner - 34.0, 28.0, true);
    small_button(app, c, Hit::Leagues, icon::STAR, page_w - MARGIN - 14.0, 66.0, p.accent);

    if app.scores.groups.is_empty() {
        return draw_nothing(app, c);
    }
    let groups = std::mem::take(&mut app.scores.groups);
    // Less than the whole view while the island is still growing.
    let view = LIST_VIEW.min(app.island_h - LIST_TOP);
    c.clip_view(MARGIN, LIST_TOP, inner, view);
    for group in &groups {
        let y = LIST_TOP + group.y - app.list_y;
        if y + group.h < LIST_TOP || y > LIST_TOP + view {
            continue;
        }
        card(c, p, MARGIN, y, inner, group.h);
        let cy = y + HEAD_H / 2.0 + 1.0;
        match group.league {
            Some(index) => flag(c, LEAGUES[index].flag, MARGIN + 13.0, cy - 6.0),
            None => c.icon(icon::GLOBE, MARGIN + 22.0, cy, 12.0, p.text2),
        }
        c.text(&group.name, MARGIN + 38.0, cy - 10.0, inner - 50.0, 20.0, 12.0, 1, p.text2, Align::Left);
        for (i, fixture) in group.fixtures.iter().enumerate() {
            let y = y + HEAD_H + i as f32 * ROW_H;
            let (from, to) = (y.max(LIST_TOP), (y + ROW_H).min(LIST_TOP + view));
            if to - from > 1.0 {
                draw_fixture(app, c, fixture, y);
                add_hit(app, Hit::Fixture(fixture.id), MARGIN, from, inner, to - from);
                let (open, follow) = (Hit::Fixture(fixture.id), Hit::Follow(fixture.id));
                let on = app.scores.follows(fixture.id);
                let hovered = app.hover_hit.is_some_and(|hit| hit == open || hit == follow);
                if on || (hovered && can_be_followed(fixture)) {
                    let color = if on { p.accent } else { p.text2 };
                    row_button(app, c, follow, icon::BELL, color, page_w - MARGIN - 17.0, y + ROW_H / 2.0, from, to);
                }
            }
        }
    }
    app.scores.groups = groups;
    clip_page(app, c);
    scroll_bar(app, c);
}

fn draw_nothing(app: &mut App, c: &mut Canvas) {
    let l = app.settings.language;
    let s = &app.scores;
    let none = app.settings.leagues.is_empty() && s.when != When::Live;
    let known = s.wanted.is_some_and(|q| s.answer(q).is_some());
    let (line, hint) = match s.when {
        _ if none => (l.t("No league is chosen", "لم تختر أي دوري"), ""),
        _ if s.offline && !known => (
            l.t("No answer from 365Scores", "لا يوجد رد من 365Scores"),
            l.t("Another try follows by itself.", "ستتكرر المحاولة تلقائيًا."),
        ),
        _ if !known => (l.t("Looking for matches…", "جارٍ البحث عن المباريات…"), ""),
        When::Live => (
            l.t("Nothing is played right now", "لا توجد مباريات الآن"),
            l.t("The other days are above.", "بقية الأيام في الأعلى."),
        ),
        _ => (
            l.t("No matches on this day", "لا توجد مباريات في هذا اليوم"),
            l.t("The star has more leagues.", "ستجد دوريات أخرى عند النجمة."),
        ),
    };
    empty(app, c, icon::BALL, line, hint, 112.0);
    if none {
        let x = (app.page_w() - 140.0) / 2.0;
        button(app, c, Hit::Leagues, l.t("Choose leagues", "اختر الدوريات"), widgets::Kind::Main, x, 170.0, 140.0, 30.0);
    }
}

/// The colour of the name and the goals of a team. Whoever lost steps back.
fn color_of(p: Palette, fixture: &Fixture, side: usize) -> u32 {
    let [team, other] = [side, 1 - side].map(|side| &fixture.teams[side]);
    let lost = fixture.stage == Stage::Over && (other.goals > team.goals || (other.won && !team.won));
    if lost || fixture.stage == Stage::Off { p.text2 } else { p.text }
}

/// The goals of both teams on the two sides of `cx`, `away` from it.
#[allow(clippy::too_many_arguments)]
fn draw_goals(app: &App, c: &mut Canvas, f: &Fixture, cx: f32, away: f32, y: f32, h: f32, size: f32) {
    let now = f.score();
    let before = app.scores.before.get(&f.id).copied().unwrap_or(now);
    for side in [0, 1] {
        let [before, now] = [before, now].map(|goals| goals[side].to_string());
        let x = if side == 0 { cx - away - c.measure(&now, size, 1) } else { cx + away };
        rolling(c, &before, &now, app.scores.goal_t, x, y, h, size, color_of(app.palette, f, side));
    }
}

/// One match: the teams, and between them how it stands or when it begins.
fn draw_fixture(app: &mut App, c: &mut Canvas, f: &Fixture, y: f32) {
    let (p, (page_w, inner)) = (app.palette, app.widths());
    let (cx, cy) = (page_w / 2.0, y + ROW_H / 2.0);
    if app.hover_hit.is_some_and(|hit| hit == Hit::Fixture(f.id) || hit == Hit::Follow(f.id)) {
        c.fill_round(MARGIN + 4.0, y + 1.0, inner - 8.0, ROW_H - 2.0, 11.0, p.control);
    }
    let started = matches!(f.stage, Stage::Live | Stage::Over);
    let (above, below) = if started { (String::new(), f.note.clone()) } else { app.clock_at(local(f.start, system::utc_offset()).1) };
    // Something unusual is more important than morning or evening.
    let below = match f.stage {
        _ if !f.note.is_empty() => f.note.clone(),
        Stage::Over if app.scores.when == When::Live => app.t("Ended", "انتهت").to_string(),
        _ => below,
    };
    let line = if below.is_empty() { cy } else { cy - 6.0 };
    if started {
        draw_goals(app, c, f, cx, 6.0, line - 10.0, 20.0, 14.5);
        c.text(":", cx - 5.0, line - 11.0, 10.0, 20.0, 13.0, 1, p.text3, Align::Center);
    } else {
        let color = if f.stage == Stage::Off { p.text3 } else { p.text };
        c.text(&above, cx - 28.0, line - 10.0, 56.0, 20.0, 13.0, 1, color, Align::Center);
    }
    if !below.is_empty() {
        let color = if f.stage == Stage::Live { p.accent } else { p.text2 };
        c.text(&upright(&below), cx - 29.0, cy + 0.5, 58.0, 16.0, 10.5, 1, color, Align::Center);
    }
    // Beside the names is room for the bell.
    let room = inner / 2.0 - 58.0 - 32.0;
    for (side, team) in f.teams.iter().enumerate() {
        let (crest_x, name_x, align) = match side {
            0 => (cx - 51.0, cx - 58.0 - room, Align::Right),
            _ => (cx + 31.0, cx + 58.0, Align::Left),
        };
        crest(app, c, team, crest_x, cy - 10.0, SIZES.0);
        c.text(&team.name, name_x, cy - 10.0, room, 20.0, 12.5, 1, color_of(p, f, side), align);
        if team.reds > 0 {
            let x = if side == 0 { cx - 53.5 } else { cx + 49.0 };
            c.fill_round(x, cy - 11.5, 4.5, 6.5, 1.2, p.red);
        }
    }
}

/// Minutes such as 45+2' keep their order between Arabic words.
fn upright(text: &str) -> String {
    if text.starts_with(|c: char| c.is_ascii_digit()) { format!("\u{200E}{text}\u{200E}") } else { text.to_string() }
}

/// The crest of a team, or a shirt in its colours when it has none.
fn crest(app: &mut App, c: &mut Canvas, team: &Team, x: f32, y: f32, size: f32) {
    let crest = (team.id, team.crest, size > SIZES.0);
    app.ask_for_crest(crest);
    let p = app.palette;
    match app.scores.crests.get(&crest) {
        Some(Badge::Here(picture)) => c.draw_picture(picture, x, y, size, size),
        Some(Badge::Missing) => shirt(c, p, team, x + size * 0.08, y + size * 0.08, size * 0.84),
        _ => c.fill_circle(x + size / 2.0, y + size / 2.0, size * 0.4, p.control),
    }
}

/// A shirt in the colours of a team.
fn shirt(c: &mut Canvas, p: Palette, team: &Team, x: f32, y: f32, size: f32) {
    const BODY: [(f32, f32); 13] = [
        (0.30, 0.06), (0.40, 0.15), (0.50, 0.18), (0.60, 0.15), (0.70, 0.06), (1.0, 0.26), (0.89, 0.48), (0.77, 0.41),
        (0.77, 0.96), (0.23, 0.96), (0.23, 0.41), (0.11, 0.48), (0.0, 0.26),
    ];
    const SLEEVES: [[usize; 4]; 2] = [[0, 12, 11, 10], [4, 5, 6, 7]];
    let at = |(across, down): (f32, f32)| (x + across * size, y + down * size);
    let body = BODY.map(at);
    c.fill_polygon(&body, team.color);
    for sleeve in SLEEVES {
        c.fill_polygon(&sleeve.map(|i| body[i]), team.other);
    }
    // White shirts are seen on white pages, and black ones on black pages.
    let round: Vec<_> = body.into_iter().chain([body[0]]).collect();
    c.stroke_polyline(&round, (size * 0.045).max(0.7), fade(p.text, 0.42));
}

fn draw_match(app: &mut App, c: &mut Canvas, f: &Fixture) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    let (x, w) = back(app, c);
    let parts = [
        (Hit::Figures(false), l.t("Events", "الأحداث")),
        (Hit::Figures(true), l.t("Statistics", "الإحصائيات")),
    ];
    let on = app.scores.follows(f.id);
    let follow = on || can_be_followed(f);
    let w = if follow { w - FOLLOW_W - 6.0 } else { w };
    segments(app, c, &parts, Some(app.scores.figures as usize), x, 52.0, w, 28.0, true);
    if follow {
        let (left, hit) = (page_w - MARGIN - FOLLOW_W, Hit::Follow(f.id));
        let hovered = app.hover_hit == Some(hit);
        let back = if on { p.accent } else if hovered { p.control_hover } else { p.control };
        let color = if on { p.on_accent } else { p.text };
        c.fill_round(left, 52.0, FOLLOW_W, 28.0, 14.0, back);
        let name = if on { l.t("Following", "تتابعها") } else { l.t("Follow", "تابع") };
        let start = left + (FOLLOW_W - 17.0 - c.measure(name, 12.0, 1)) / 2.0;
        c.icon(icon::BELL, start + 5.5, 66.0, 12.0, color);
        c.text(name, start + 17.0, 56.0, FOLLOW_W, 20.0, 12.0, 1, color, Align::Left);
        add_hit(app, hit, left, 51.0, FOLLOW_W, 30.0);
    }

    let d = details(app).cloned();
    let (top, cx) = (LIST_TOP, page_w / 2.0);
    card(c, p, MARGIN, top, inner, TEAMS_H);
    let league = known(f.league).map_or(f.league_name.as_str(), |index| LEAGUES[index].name(l));
    let venue = d.as_ref().map_or("", |d| d.venue.as_str());
    let line = [league, venue].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    c.text(&line, MARGIN + 14.0, top + 6.0, inner - 28.0, 17.0, 11.0, 0, p.text2, Align::Center);

    let side_w = inner * 0.36;
    for (side, team) in f.teams.iter().enumerate() {
        let mid = if side == 0 { MARGIN + side_w / 2.0 } else { page_w - MARGIN - side_w / 2.0 };
        crest(app, c, team, mid - SIZES.1 / 2.0, top + 24.0, SIZES.1);
        for card in 0..team.reds.min(3) {
            c.fill_round(mid + 25.0 + card as f32 * 8.0, top + 29.0, 6.0, 9.0, 1.4, p.red);
        }
        c.text(&team.name, mid - side_w / 2.0 + 8.0, top + 65.0, side_w - 16.0, 20.0, 12.5, 1, color_of(p, f, side), Align::Center);
    }
    let (day, minute) = local(f.start, system::utc_offset());
    let note = match (f.stage, d.as_ref().and_then(|d| d.shootout)) {
        (_, Some([home, away])) => format!("{} {home} – {away}", l.t("Penalties", "الترجيح")),
        (Stage::Over, None) => l.t("Full time", "انتهت").to_string(),
        (Stage::Ahead, None) if f.note.is_empty() => date_of(day, l),
        _ => upright(&f.note),
    };
    if matches!(f.stage, Stage::Live | Stage::Over) {
        draw_goals(app, c, f, cx, 10.0, top + 26.0, 36.0, 28.0);
        c.text(":", cx - 8.0, top + 24.0, 16.0, 36.0, 24.0, 1, p.text3, Align::Center);
    } else {
        let (time, period) = app.clock_at(minute);
        c.text(&format!("{time} {period}"), cx - 54.0, top + 30.0, 108.0, 28.0, 19.0, 1, p.text, Align::Center);
    }
    let color = if f.stage == Stage::Live { p.accent } else { p.text2 };
    c.text(&note, cx - 56.0, top + 63.0, 112.0, 18.0, 11.5, 1, color, Align::Center);

    let nothing = match (&d, f.stage) {
        (None, _) if app.scores.offline => l.t("No answer from 365Scores", "لا يوجد رد من 365Scores"),
        (None, _) => l.t("Loading…", "جارٍ التحميل…"),
        (_, Stage::Ahead) => l.t("It has not begun yet", "لم تبدأ بعد"),
        (Some(d), _) if app.scores.figures && d.figures.is_empty() => l.t("No statistics for this match", "لا توجد إحصائيات لهذه المباراة"),
        (Some(d), _) if !app.scores.figures && d.moments.is_empty() => l.t("No goals and no cards", "لا أهداف ولا بطاقات"),
        _ => "",
    };
    let list = list_height(app);
    let Some(d) = d.filter(|_| list > 0.0) else {
        card(c, p, MARGIN, DETAILS_TOP, inner, NOTHING_H);
        c.text(nothing, MARGIN + 10.0, DETAILS_TOP + NOTHING_H / 2.0 - 10.0, inner - 20.0, 20.0, 12.5, 1, p.text2, Align::Center);
        return;
    };
    let view = LIST_VIEW.min(app.island_h - DETAILS_TOP);
    c.clip_view(MARGIN, DETAILS_TOP, inner, view);
    let y = DETAILS_TOP - app.list_y;
    card(c, p, MARGIN, y, inner, list);
    let seen = |y: f32, h: f32| y + h > DETAILS_TOP && y < DETAILS_TOP + view;
    if app.scores.figures {
        for (i, figure) in d.figures.iter().enumerate() {
            let y = y + INSIDE + i as f32 * FIGURE_H;
            if seen(y, FIGURE_H) {
                draw_figure(app, c, figure, y);
            }
        }
    } else {
        for (i, moment) in d.moments.iter().enumerate() {
            let y = y + INSIDE + i as f32 * MOMENT_H;
            if seen(y, MOMENT_H) {
                draw_moment(app, c, moment, y);
            }
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

/// "Sun 27 Dec" for days since 1970.
fn date_of(day: i64, l: Language) -> String {
    let (y, m, d) = date(day);
    l.date_short(weekday(y, m, d), d, m)
}

/// The other way round than `day_number`.
fn date(day: i64) -> Date {
    let day = day + 719_468;
    let (era, of_era) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    ((year + era * 400) as i32 + (month <= 2) as i32, month as u32, (of_year - (153 * shifted + 2) / 5 + 1) as u32)
}

/// What a team did stands on its side, with the minute in the middle.
fn draw_moment(app: &App, c: &mut Canvas, m: &Moment, y: f32) {
    let text = moment_text(m, app.settings.language);
    let (p, (page_w, inner)) = (app.palette, app.widths());
    let (cx, cy) = (page_w / 2.0, y + MOMENT_H / 2.0);
    c.text(&upright(&m.minute), cx - 26.0, cy - 10.0, 52.0, 20.0, 11.5, 1, p.text2, Align::Center);
    let way = if m.side == 0 { -1.0 } else { 1.0 };
    sign(c, p, m.kind, cx + way * 37.0, cy);

    let room = inner / 2.0 - 50.0 - 12.0;
    let (x, align) = if m.side == 0 { (cx - 50.0 - room, Align::Right) } else { (cx + 50.0, Align::Left) };
    let goal = matches!(m.kind, Kind::Goal | Kind::Penalty | Kind::OwnGoal);
    c.text(&text, x, cy - 10.0, room, 20.0, 12.0, goal as u8, if goal { p.text } else { p.text2 }, align);
}

/// Who it was, and what is special about it.
fn moment_text(m: &Moment, l: Language) -> String {
    let more = match m.kind {
        Kind::Goal | Kind::Yellow | Kind::Red => "",
        Kind::Penalty => l.t("penalty", "ركلة جزاء"),
        Kind::OwnGoal => l.t("own goal", "في مرماه"),
        Kind::Missed => l.t("missed", "ركلة ضائعة"),
        Kind::Refused => l.t("no goal", "هدف ملغى"),
    };
    [m.player.as_str(), more].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// It is still to come, or it is played.
fn can_be_followed(f: &Fixture) -> bool {
    matches!(f.stage, Stage::Ahead | Stage::Live)
}

// ---------------------------------------------------------------------------
// A goal on the folded island
// ---------------------------------------------------------------------------

/// Seconds until everything about a goal stands still: the ball rolls in, the score
/// rolls on, and then whoever scored takes the place of the cheer.
pub const NEWS_MOVES: f32 = 2.3;
const BALL_IN: f32 = 0.75;
const NAME_FROM: f32 = 1.75;
const NEWS_BALL: f32 = 28.0;
/// Room for the ball on the left, and for the score between the teams.
const NEWS_X: f32 = 14.0 + NEWS_BALL + 14.0;
const SCORE_W: f32 = 50.0;
const NEWS_NAME: f32 = 104.0;

/// What is written about news: a cheer, and what follows it.
fn news_lines(news: &News, l: Language) -> (&'static str, String) {
    let by = news.by.as_ref().map(|m| format!("{} · {}", moment_text(m, l), upright(&m.minute)));
    let minute = || upright(&news.fixture.note);
    match news.what {
        What::Begun => (l.t("Kick-off", "بدأت المباراة"), String::new()),
        What::Goal(_) => (l.t("GOAL!", "جوووون!"), by.unwrap_or_else(minute)),
        What::Refused => (l.t("No goal", "هدف ملغى"), minute()),
        What::Over => (l.t("Full time", "انتهت المباراة"), String::new()),
        What::Off => (l.t("Not played", "لن تُلعب"), news.fixture.note.clone()),
    }
}

/// The same for the list of notifications.
pub fn told(news: &News, l: Language) -> (String, String) {
    let ([home, away], [a, b]) = (news.fixture.teams.each_ref().map(|t| t.name.as_str()), news.fixture.score());
    let (cheer, more) = news_lines(news, l);
    let body = if more.is_empty() { cheer.to_string() } else { format!("{cheer} {more}") };
    (format!("{home} {a} – {b} {away}"), body)
}

/// Width of the names of both teams. Both sides have the same room, so the score is
/// in the middle of the text.
fn news_name_w(app: &mut App, news: &News) -> f32 {
    let widths = news.fixture.teams.each_ref().map(|t| app.fonts.measure(&t.name, 13.0, 1, app.scale));
    widths[0].max(widths[1]).min(NEWS_NAME).ceil() + 2.0
}

pub fn news_width(app: &mut App, news: &News) -> f32 {
    let (cheer, more) = news_lines(news, app.settings.language);
    let teams = 2.0 * (news_name_w(app, news) + 28.0) + SCORE_W;
    let line = app.fonts.measure(cheer, 13.0, 1, app.scale).max(app.fonts.measure(&more, 12.0, 1, app.scale)).min(300.0);
    NEWS_X + teams.max(line) + 22.0
}

pub fn draw_news(app: &mut App, c: &mut Canvas, news: &News, x: f32, y: f32, width: f32) {
    let (p, l) = (app.palette, app.settings.language);
    let age = app.notice.as_ref().map_or(NEWS_MOVES, |n| n.age);
    // The part of a movement that is done, from one moment to another one.
    let part = |from: f32, to: f32| smoothstep((age - from) / (to - from));
    let goal = matches!(news.what, What::Goal(_));
    let (cx, cy) = (x + 14.0 + NEWS_BALL / 2.0, y + 28.0);

    // The ball rolls in, bounces twice and lies still.
    let rolled = ease_out(age / BALL_IN);
    let bounce = if age < BALL_IN { (age / BALL_IN * std::f32::consts::TAU).sin().abs() * (1.0 - rolled) * 15.0 } else { 0.0 };
    if goal {
        // Sparks in the colours of the team fly away from it.
        let team = &news.fixture.teams[if let What::Goal(side) = news.what { side } else { 0 }];
        let fly = part(BALL_IN * 0.55, BALL_IN + 0.55);
        if fly > 0.0 && fly < 1.0 {
            for i in 0..10 {
                let (sin, cos) = (i as f32 * 36.0 + 12.0).to_radians().sin_cos();
                let far = NEWS_BALL * 0.5 + fly * (9.0 + (i % 3) as f32 * 4.0);
                let color = [p.accent, team.color, team.other][i % 3];
                c.fill_circle(cx + cos * far, cy + sin * far, 2.1 * (1.0 - fly * 0.6), fade(color, 1.0 - fly));
            }
        }
    }
    let color = if news.what == What::Refused { p.text3 } else { p.text };
    c.ball(cx - (1.0 - rolled) * 46.0, cy - bounce, NEWS_BALL, (rolled - 1.0) * 540.0, color);
    if news.what == What::Refused {
        c.line(cx - 11.0, cy + 11.0, cx + 11.0, cy - 11.0, 2.4, p.red, true);
    }

    // The teams, and the score between them.
    let (from, room) = (x + NEWS_X, width - NEWS_X - 22.0);
    let (mid, name_w) = (from + room / 2.0, news_name_w(app, news));
    let turn = if news.before == news.fixture.score() { 1.0 } else { ((age - 0.5) / 0.55).clamp(0.0, 1.0) };
    for (side, team) in news.fixture.teams.iter().enumerate() {
        let scored = news.what == What::Goal(side);
        let (crest_x, name_x, align) = match side {
            0 => (mid - SCORE_W / 2.0 - 21.0, mid - SCORE_W / 2.0 - 27.0 - name_w, Align::Right),
            _ => (mid + SCORE_W / 2.0 + 1.0, mid + SCORE_W / 2.0 + 27.0, Align::Left),
        };
        crest(app, c, team, crest_x, y + 7.0, SIZES.0);
        c.text(&team.name, name_x, y + 7.0, name_w, 20.0, 13.0, 1, p.text, align);
        let [before, now] = [news.before[side], team.goals].map(|goals| goals.to_string());
        let digit_x = if side == 0 { mid - 7.0 - c.measure(&now, 16.0, 1) } else { mid + 7.0 };
        rolling(c, &before, &now, turn, digit_x, y + 6.0, 22.0, 16.0, if scored { p.accent } else { p.text });
    }
    c.text(":", mid - 5.0, y + 5.0, 10.0, 22.0, 14.0, 1, p.text3, Align::Center);

    // First the cheer, then who it was.
    let (cheer, more) = news_lines(news, l);
    let next = if more.is_empty() { 0.0 } else { part(NAME_FROM, NAME_FROM + 0.4) };
    let come = part(0.25, 0.6);
    let color = match news.what {
        What::Goal(_) => p.accent,
        What::Refused => p.red,
        _ => p.text2,
    };
    c.text(cheer, from, y + 29.0 + (1.0 - come) * 7.0 - next * 9.0, room, 19.0, 13.0, 1, fade(color, come * (1.0 - next)), Align::Center);
    if next > 0.0 {
        c.text(&more, from, y + 29.0 + (1.0 - next) * 9.0, room, 19.0, 12.0, 1, fade(p.text2, next), Align::Center);
    }
}

fn sign(c: &mut Canvas, p: Palette, kind: Kind, cx: f32, cy: f32) {
    match kind {
        Kind::Goal | Kind::Penalty => c.icon(icon::BALL, cx, cy, 13.0, p.text),
        Kind::OwnGoal => c.icon(icon::BALL, cx, cy, 13.0, p.red),
        Kind::Missed | Kind::Refused => {
            c.icon(icon::BALL, cx, cy, 13.0, p.text3);
            c.line(cx - 5.5, cy + 5.5, cx + 5.5, cy - 5.5, 1.6, p.red, true);
        }
        Kind::Yellow => c.fill_round(cx - 3.8, cy - 5.2, 7.6, 10.4, 1.8, p.yellow),
        Kind::Red => c.fill_round(cx - 3.8, cy - 5.2, 7.6, 10.4, 1.8, p.red),
    }
}

/// One number of both teams, and a bar that grows from the middle to each side.
fn draw_figure(app: &App, c: &mut Canvas, f: &Figure, y: f32) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    let (cx, left, right) = (page_w / 2.0, MARGIN + 14.0, page_w - MARGIN - 14.0);
    c.text(figure_name(f.what, l), cx - inner / 4.0, y + 4.0, inner / 2.0, 18.0, 11.5, 0, p.text2, Align::Center);
    c.text(&f.values[0], left, y + 3.0, 70.0, 20.0, 13.0, 1, p.text, Align::Left);
    c.text(&f.values[1], right - 70.0, y + 3.0, 70.0, 20.0, 13.0, 1, p.text, Align::Right);
    let (bar, h) = (cx - 3.0 - left, 4.0);
    for (side, part) in f.parts.into_iter().enumerate() {
        let from = if side == 0 { left } else { cx + 3.0 };
        c.fill_round(from, y + 25.0, bar, h, h / 2.0, p.track);
        let w = bar * part;
        if w >= 1.0 {
            let x = if side == 0 { cx - 3.0 - w } else { from };
            let ahead = part >= f.parts[1 - side];
            c.fill_round(x, y + 25.0, w.max(h), h, h / 2.0, if ahead { p.accent } else { p.text3 });
        }
    }
}

fn draw_leagues(app: &mut App, c: &mut Canvas) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    back(app, c);
    c.text(l.t("Your leagues", "دورياتك"), MARGIN + 34.0, 56.0, inner - 68.0, 20.0, 13.0, 1, p.text, Align::Center);
    let w = (inner - 6.0) / 2.0;
    for (i, league) in LEAGUES.iter().enumerate() {
        let (x, y) = (if i % 2 == 0 { MARGIN } else { page_w - MARGIN - w }, LIST_TOP + (i / 2) as f32 * CHOICE_PITCH);
        let (hit, on) = (Hit::League(i), app.settings.leagues.has(i));
        let hovered = app.hover_hit == Some(hit);
        c.fill_round(x, y, w, CHOICE_H, CHOICE_H / 2.0, if hovered { p.control_hover } else if on { p.control } else { p.card });
        flag(c, league.flag, x + 12.0, y + CHOICE_H / 2.0 - 6.0);
        c.text(league.name(l), x + 37.0, y + 3.0, w - 37.0 - 26.0, 20.0, 12.0, 1, if on { p.text } else { p.text2 }, Align::Left);
        if on {
            c.icon(icon::ADDED, x + w - 16.0, y + CHOICE_H / 2.0, 11.0, p.accent);
        }
        add_hit(app, hit, x, y - 2.0, w, CHOICE_PITCH);
    }
}

/// Size of a flag.
const FLAG: (f32, f32) = (18.0, 12.0);

/// Flags are the same in every language, so they are never mirrored.
fn flag(c: &mut Canvas, flag: Flag, x: f32, y: f32) {
    let x = c.place(x, FLAG.0);
    let mirror = c.mirror.take();
    paint_flag(c, flag, x, y);
    c.mirror = mirror;
}

fn paint_flag(c: &mut Canvas, flag: Flag, x: f32, y: f32) {
    const WHITE: u32 = rgb(248, 248, 250);
    const RED: u32 = rgb(206, 36, 48);
    let ((w, h), r) = (FLAG, 2.6);
    match flag {
        Flag::Rows([a, b, d]) => {
            c.fill_round(x, y, w, h / 3.0 + r, r, a);
            c.fill_round(x, y + h * 2.0 / 3.0 - r, w, h / 3.0 + r, r, d);
            c.fill_rect(x, y + h / 3.0, w, h / 3.0, b);
        }
        Flag::Columns([a, b, d]) => {
            c.fill_round(x, y, w / 3.0 + r, h, r, a);
            c.fill_round(x + w * 2.0 / 3.0 - r, y, w / 3.0 + r, h, r, d);
            c.fill_rect(x + w / 3.0, y, w / 3.0, h, b);
        }
        Flag::Cross(back, cross) => {
            c.fill_round(x, y, w, h, r, back);
            c.fill_rect(x + w / 2.0 - 1.4, y, 2.8, h, cross);
            c.fill_rect(x, y + h / 2.0 - 1.4, w, 2.8, cross);
        }
        Flag::Line(back) => {
            c.fill_round(x, y, w, h, r, back);
            c.fill_round(x + 4.5, y + 3.0, w - 9.0, 2.2, 1.0, WHITE);
            c.fill_round(x + 4.0, y + 7.4, w - 8.0, 1.2, 0.6, WHITE);
        }
        Flag::Moon(back) => {
            c.fill_round(x, y, w, h, r, back);
            crescent(c, x + w * 0.42, y + h / 2.0, 3.7, WHITE);
            c.fill_circle(x + w * 0.70, y + h / 2.0, 1.1, WHITE);
        }
        Flag::Stripes => {
            c.fill_round(x, y, w, h, r, WHITE);
            for i in 0..3 {
                c.fill_rect(x, y + 1.7 + i as f32 * 3.4, w, 1.7, RED);
            }
            c.fill_round(x, y, w * 0.45, h * 0.55, 1.6, rgb(40, 62, 130));
        }
        Flag::Cup => {
            let (cx, gold) = (x + w / 2.0, rgb(240, 182, 46));
            c.arc(cx - 4.0, y + 3.4, 2.3, 1.2, 80.0, 200.0, gold);
            c.arc(cx + 4.0, y + 3.4, 2.3, 1.2, 260.0, 200.0, gold);
            let bowl = [(-4.2, 0.0), (4.2, 0.0), (3.9, 3.4), (2.6, 5.9), (0.9, 7.2), (-0.9, 7.2), (-2.6, 5.9), (-3.9, 3.4)];
            c.fill_polygon(&bowl.map(|(dx, dy)| (cx + dx, y + dy)), gold);
            c.fill_rect(cx - 0.8, y + 6.6, 1.6, 3.4, gold);
            c.fill_round(cx - 3.4, y + 9.8, 6.8, 2.0, 0.9, gold);
        }
    }
}

/// Like this league from now on, or not any more.
pub fn turned(settings: Settings, index: usize) -> Settings {
    Settings { leagues: settings.leagues.turned(index), ..settings }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn team(name: &str, goals: u32) -> Team {
        Team { id: 1, name: name.to_string(), goals, reds: 0, won: false, color: rgb(1, 2, 3), other: rgb(4, 5, 6), crest: 1 }
    }

    fn fixture(id: u32, league: u32, rank: u64, start: i64) -> Fixture {
        Fixture {
            id,
            league,
            league_name: format!("League {league}"),
            land: "Seeland".to_string(),
            rank,
            start,
            stage: Stage::Live,
            note: "5'".to_string(),
            teams: [team("A", 0), team("B", 0)],
        }
    }

    #[test]
    fn leagues_that_are_liked_come_first() {
        let all = vec![
            fixture(1, 900, 10, 50),
            fixture(2, 25, 5, 50),
            fixture(3, 901, 99, 50),
            fixture(4, 552, 1, 90),
            fixture(5, 552, 1, 50),
            fixture(6, 35, 500, 50),
        ];
        let found = groups(all.into_iter(), Leagues::USUAL, Language::English);
        let names: Vec<_> = found.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["Egyptian League", "Bundesliga", "Ligue 1", "Seeland · League 901", "Seeland · League 900"]);
        assert_eq!(found[0].fixtures.iter().map(|f| f.id).collect::<Vec<_>>(), [5, 4], "the first one comes first");
        for pair in found.windows(2) {
            assert_eq!(pair[1].y, pair[0].y + pair[0].h + SPACE);
        }
        assert_eq!(found[0].h, HEAD_H + 2.0 * ROW_H + FOOT_H);
        assert!(groups(std::iter::empty(), Leagues::USUAL, Language::Arabic).is_empty());
    }

    #[test]
    fn a_match_is_on_the_day_of_this_computer() {
        let day = day_number((2026, 12, 27));
        let late = day * 86_400 + 22 * 3600 + 30 * 60;
        assert_eq!(local(late, 0), (day, 22 * 60 + 30));
        assert_eq!(local(late, 120), (day + 1, 30));
        assert_eq!(local(day * 86_400, -60), (day - 1, 23 * 60));
        for day in (-1000..40_000).step_by(17) {
            assert_eq!(day_number(date(day)), day);
        }
        assert_eq!(date_of(day, Language::English), "Sun 27 Dec");
    }

    #[test]
    fn a_goal_is_noticed() {
        let mut all = vec![fixture(1, 7, 1, 0), fixture(2, 7, 1, 0)];
        let before = Found::Fixtures(all.clone());
        assert!(scored(&before, &before).is_empty());
        all[1].teams[0].goals = 1;
        all.push(fixture(3, 7, 1, 0));
        all.remove(0);
        assert_eq!(scored(&before, &Found::Fixtures(all)), HashMap::from([(2, [0, 0])]), "only where the score has changed");
    }

    #[test]
    fn matches_are_followed_until_they_are_over() {
        let now = 1_800_000_000;
        let text = format!("5 {}\nnothing\n6 {}\n7 {} \nx 1\n", now + 3600, now - FORGOTTEN, now - 60);
        assert_eq!(parse_followed(&text, now), [(5, now + 3600), (7, now - 60)]);
        assert!(parse_followed("", now).is_empty());
        let many: String = (0..40).map(|id| format!("{id} {now}\n")).collect();
        assert_eq!(parse_followed(&many, now).len(), MOST_FOLLOWED);
    }

    #[test]
    fn news_are_told_in_words() {
        let mut f = fixture(1, 7, 1, 0);
        f.teams = [team("Harbour", 2), team("Lighthouse", 1)];
        let by = Moment { side: 0, kind: Kind::Penalty, minute: "45+2'".into(), player: "Ann One".into() };
        let mut news = News { fixture: f, what: What::Goal(0), before: [1, 1], by: Some(by) };
        let tell = |news: &News| told(news, Language::English);
        assert_eq!(tell(&news).0, "Harbour 2 – 1 Lighthouse");
        assert_eq!(tell(&news).1.replace('\u{200E}', ""), "GOAL! Ann One · penalty · 45+2'");
        news.by = None;
        assert_eq!(tell(&news).1.replace('\u{200E}', ""), "GOAL! 5'", "the minute is always known");
        news.what = What::Over;
        assert_eq!(tell(&news).1, "Full time");
    }

    #[test]
    fn whoever_lost_steps_back() {
        let p = Palette::new(0);
        let mut f = fixture(1, 7, 1, 0);
        f.teams = [team("A", 1), team("B", 1)];
        f.stage = Stage::Over;
        assert_eq!([0, 1].map(|side| color_of(p, &f, side)), [p.text, p.text]);
        f.teams[1].won = true; // After a shoot-out.
        assert_eq!([0, 1].map(|side| color_of(p, &f, side)), [p.text2, p.text]);
        f.teams = [team("A", 3), team("B", 1)];
        assert_eq!([0, 1].map(|side| color_of(p, &f, side)), [p.text, p.text2]);
        f.stage = Stage::Live;
        assert_eq!([0, 1].map(|side| color_of(p, &f, side)), [p.text, p.text], "it is not over yet");
    }
}
