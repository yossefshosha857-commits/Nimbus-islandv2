// The page of today: the prayer times and the tasks, and the city that they and the
// weather on the folded island are for. Where all of it comes from is in today.rs.

use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_BACK, VK_ESCAPE, VK_RETURN, VK_V};

use crate::adhkar::{Dhikr, Time};
use crate::app::{App, Hit, Panel};
use crate::clips;
use crate::decor::{cloud as puff, crescent};
use crate::football;
use crate::orders;
use crate::gfx::{Align, Canvas};
use crate::pages::{caret, field, list_in_view, row_button, scroll_bar, Field, FIELD_H};
use crate::settings::{Language, Prayer};
use crate::system::{self, Notice};
use crate::theme::{self, Palette};
use crate::today::{self, Forecast, Place, Sky, Task, Weather, MOST_PLACES, MOST_TASKS, NOTE_BETWEEN, NOTE_CHARS, PRAYERS, TASK_CHARS};
use crate::ui::{broken, clip_page, told_rows};
use crate::util::{self, rgb};
use crate::widgets::{add_hit, button, card, icon, icon_button, Kind, CARD_R, MARGIN};
use crate::workers::TodayCmd;

/// Distance between two tasks, and how many are seen at once.
pub const TASK_PITCH: f32 = 35.0;
const TASKS_SEEN: f32 = 6.0;
const TASK_H: f32 = TASK_PITCH - 3.5;

const TOP: f32 = 54.0;
/// The card with the prayers, and the line above them.
const PRAYER_H: f32 = NEXT_H + 48.0;
const NEXT_H: f32 = 30.0;
/// The card that asks for a city.
const ASK_H: f32 = 54.0;
const SPACE: f32 = 8.0;

/// Height of a row while a city is chosen.
const CITY_PITCH: f32 = 41.0;
/// Pause after the last letter until cities are looked for.
const WRITTEN: Duration = Duration::from_millis(350);
/// Longest name of a city that is looked for.
const CITY_CHARS: usize = 60;

pub struct Today {
    pub place: Option<Place>,
    /// The last answer about the weather. It is also there right after a start.
    pub weather: Option<Forecast>,
    pub tasks: Vec<Task>,
    /// A new task, while it is written.
    draft: String,
    /// The quick note, the copy that was kept, and whether it is written now.
    pub note: String,
    note_saved: String,
    notes: bool,
    /// The note as it is read, in rows.
    note_rows: Vec<String>,
    /// Which of the adhkar is shown, and how many rows the longest of them has.
    pub dhikr: usize,
    dhikr_rows: usize,
    /// The user looks for a city, and what was written for that.
    choosing: bool,
    city: String,
    found: Vec<Place>,
    search: Search,
    /// When to look for the city that is written.
    pub find_at: Option<Instant>,
    city_request: u64,
    /// Counts the changes that are seen on the page.
    pub version: u32,
}

#[derive(Clone, Copy, PartialEq, Hash)]
enum Search {
    Resting,
    Busy,
    Nothing,
    Offline,
}

impl Today {
    pub fn load() -> Today {
        let place = Place::load();
        let note = today::load_note();
        let mut today = Today {
            weather: place.as_ref().and_then(today::kept_weather),
            place,
            tasks: today::load_tasks(),
            draft: String::new(),
            note: note.clone(),
            note_saved: note,
            notes: false,
            note_rows: Vec::new(),
            dhikr: 0,
            dhikr_rows: 2,
            choosing: false,
            city: String::new(),
            found: Vec::new(),
            search: Search::Resting,
            find_at: None,
            city_request: 0,
            version: 0,
        };
        today.open();
        today
    }

    /// Someone comes to the page. Tasks that are done go below the others now, and
    /// not under the mouse.
    pub fn open(&mut self) {
        self.tasks.sort_by_key(|t| t.done);
        self.keep_note();
        self.stop_choosing();
    }

    /// Whoever leaves the note while writing does not lose it.
    fn keep_note(&mut self) {
        if std::mem::take(&mut self.notes) {
            self.note = self.note.split_whitespace().collect::<Vec<_>>().join(" ");
            self.note_saved = self.note.clone();
            today::save_note(&self.note);
            self.version += 1;
        }
    }

    fn reset_results(&mut self) {
        self.city_request = self.city_request.wrapping_add(1);
        self.found.clear();
    }

    fn stop_choosing(&mut self) {
        (self.choosing, self.search, self.find_at) = (false, Search::Resting, None);
        self.city.clear();
        self.reset_results();
        self.version += 1;
    }

    pub fn set_weather(&mut self, weather: Forecast) {
        // An answer for the city before is of no use.
        if self.place.as_ref() == Some(&weather.place) {
            self.weather = Some(weather);
        }
    }

    /// The weather, if it is known for this moment.
    pub fn sky_now(&self) -> Option<Weather> {
        self.weather.as_ref()?.at(clips::unix_ms() as i64 / 1000)
    }

    pub fn set_found(&mut self, request: u64, found: Option<Vec<Place>>) {
        if !self.choosing || self.find_at.is_some() || request != self.city_request {
            return; // Something else is written by now.
        }
        self.search = match &found {
            None => Search::Offline,
            Some(list) if list.is_empty() => Search::Nothing,
            Some(_) => Search::Resting,
        };
        self.found = found.unwrap_or_default();
        self.version += 1;
    }

    /// Minutes after midnight of the prayers on this day.
    pub fn prayers(&self, date: (i32, u32, u32)) -> Option<[i32; PRAYERS]> {
        self.place.as_ref().map(|place| today::prayer_times(place, date, system::utc_offset()))
    }

    fn insert_task(&mut self, text: String, at: Option<u64>, save: impl FnOnce(&[Task]) -> bool) -> Option<(usize, u64)> {
        if text.is_empty() || self.tasks.len() >= MOST_TASKS {
            return None;
        }
        let id = self.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        let place = self.tasks.iter().rposition(|t| !t.done).map_or(0, |last| last + 1);
        self.tasks.insert(place, Task { id, text, done: false, at });
        if !save(&self.tasks) {
            self.tasks.remove(place);
            return None;
        }
        self.version += 1;
        Some((place, id))
    }

    fn save(&mut self) {
        self.version += 1;
        today::save_tasks(&self.tasks);
    }

    /// When the next task tells about itself.
    pub fn next_reminder(&self) -> Option<u64> {
        self.tasks.iter().filter(|t| !t.done).filter_map(|t| t.at).min()
    }
}

/// What the page shows, for `ui::scene_key`.
pub fn hash(app: &App, now: Instant, h: &mut impl Hasher) {
    let t = &app.today;
    (t.version, t.choosing, &t.draft, &t.note, t.notes, t.dhikr, &t.city, t.search, app.local.wDay).hash(h);
    dhikr_time(app).hash(h);
    (app.focused, caret(app, now), app.list_y.to_bits(), app.drag.is_some(), app.selected).hash(h);
}

// ---------------------------------------------------------------------------
// What happens on the page
// ---------------------------------------------------------------------------

impl App {
    pub fn next_dhikr(&mut self) {
        self.today.dhikr = self.today.dhikr.wrapping_add(1);
        self.today.version += 1;
        self.next_frame = Instant::now();
    }

    /// The keyboard writes a task, the name of a city or a mode.
    pub fn drafts(&self) -> bool {
        match self.panel {
            Panel::Today => !self.searching,
            Panel::Focus => self.modes.writes,
            _ => false,
        }
    }

    /// Keys that mean something else while there is a field. Returns whether this
    /// was one.
    pub fn on_draft_key(&mut self, key: VIRTUAL_KEY, ctrl: bool) -> bool {
        let written = !self.draft().is_empty();
        match key {
            VK_V if ctrl => {
                if let Some(text) = clips::copied_line(self.hwnd) {
                    self.write_draft(&text);
                }
            }
            VK_BACK => {
                let text = util::shortened(self.draft(), ctrl);
                self.set_draft(text);
            }
            VK_RETURN => self.finish_draft(),
            VK_ESCAPE if self.today.notes => self.cancel_note(),
            VK_ESCAPE if written => self.set_draft(String::new()),
            VK_ESCAPE if self.today.choosing => self.choose_city(false),
            _ => return false,
        }
        true
    }

    fn draft(&self) -> &str {
        if self.panel == Panel::Focus {
            &self.modes.draft
        } else if self.today.choosing {
            &self.today.city
        } else if self.today.notes {
            &self.today.note
        } else {
            &self.today.draft
        }
    }

    pub fn write_draft(&mut self, text: &str) {
        let most = if self.today.choosing { CITY_CHARS } else if self.today.notes { NOTE_CHARS } else { TASK_CHARS };
        // The space bar alone writes nothing.
        let all = format!("{}{text}", self.draft());
        if self.panel == Panel::Focus {
            return self.write_mode(all);
        }
        self.set_draft(all.trim_start().chars().take(most).collect());
    }

    fn set_draft(&mut self, text: String) {
        let now = Instant::now();
        if self.panel == Panel::Focus {
            return self.write_mode(text);
        }
        if self.today.choosing {
            // Every letter would be a question to the service, so it waits for the last.
            self.today.find_at = (text.trim().chars().count() > 1).then_some(now + WRITTEN);
            self.today.search = if self.today.find_at.is_some() { Search::Busy } else { Search::Resting };
            self.today.reset_results();
            self.today.city = text;
        } else if self.today.notes {
            self.today.note = text;
        } else {
            self.today.draft = text;
        }
        self.today.version += 1;
        self.next_frame = now;
    }

    /// Add the task that was written, or take the first city.
    pub fn finish_draft(&mut self) {
        if self.panel == Panel::Focus {
            return self.finish_mode();
        }
        if self.today.choosing {
            if self.today.search == Search::Resting {
                self.pick_city(0);
            }
            return;
        }
        if self.today.notes {
            return self.finish_note();
        }
        let text = self.today.draft.split_whitespace().collect::<Vec<_>>().join(" ");
        // "Remind me at seven to call the bank" can be written too.
        let added = match orders::reminder(&text, self.clock_now()) {
            Some((seconds, what)) => {
                let what = if what.is_empty() { text } else { what };
                self.add_task(&what, Some(clips::unix_ms() + seconds * 1000))
            }
            None => self.add_task(&text, None),
        };
        if added {
            self.today.draft.clear();
        }
    }

    /// Put something on the list. With a time it tells about itself.
    pub fn add_task(&mut self, text: &str, at: Option<u64>) -> bool {
        let text = util::truncate_chars(text.trim(), TASK_CHARS);
        if text.is_empty() {
            return false;
        }
        let Some((place, id)) = self.today.insert_task(text, at, today::save_tasks) else {
            let reason = if self.today.tasks.len() >= MOST_TASKS {
                self.t("Task list full", "قائمة المهام ممتلئة")
            } else {
                self.t("Could not save", "تعذّر الحفظ")
            };
            self.answer(icon::BELL, self.t("Tasks", "المهام"), reason, false, Instant::now());
            return false;
        };
        self.buddy.leave_for_now(id);
        if self.panel == Panel::Today {
            let below = (place + 1) as f32 * TASK_PITCH - list_area(self).1;
            self.scroll_list(below.max(0.0) - self.list_to);
        }
        true
    }

    pub fn do_task(&mut self, id: u64) {
        if let Some(task) = self.today.tasks.iter_mut().find(|t| t.id == id) {
            task.done = !task.done;
            // Its time may have passed while it was done.
            task.at = task.at.filter(|at| task.done || *at > clips::unix_ms());
            self.today.save();
        }
    }

    /// Tell about the tasks whose time has come. Those of a time at which the
    /// computer was off are told as soon as the island runs again.
    pub fn watch_reminders(&mut self, now: Instant) {
        if self.today.next_reminder().is_none_or(|at| at > clips::unix_ms()) {
            return;
        }
        let time = clips::unix_ms();
        let due = |t: &&mut Task| !t.done && t.at.is_some_and(|at| at <= time);
        let mut texts = Vec::new();
        for task in self.today.tasks.iter_mut().filter(due) {
            task.at = None;
            texts.push(task.text.clone());
            self.buddy.leave_for_now(task.id);
        }
        self.today.save();
        let title = self.t("Reminder", "تذكير").to_string();
        self.remind(Notice { title, body: texts.join(" · "), ..Notice::default() }, now);
    }

    /// When something is on, in words: "7:00 PM", "Tomorrow 9:00 AM".
    pub fn time_at(&self, at: u64) -> String {
        let l = self.settings.language;
        let minutes = ((at + 30_000) / 60_000) as i64 + system::utc_offset() as i64;
        let (time, period) = self.clock_at(minutes.rem_euclid(1440) as i32);
        let time = [time, period].join(" ").trim().to_string();
        let today = self.local_today();
        let days = minutes.div_euclid(1440) - football::day_number(today);
        match days {
            0 => time,
            1 => format!("{} {time}", l.t("Tomorrow", "غدًا")),
            _ => {
                let (y, m, d) = util::add_days(today.0, today.1, today.2, days as i32);
                format!("{} {time}", l.date_short(util::weekday(y, m, d), d, m))
            }
        }
    }

    /// The next prayer and how far it is, as the answer to a question.
    pub fn prayer_ahead(&self) -> Option<(char, String, String)> {
        let l = self.settings.language;
        let times = self.today.prayers(self.local_today())?;
        let minute = self.local.wHour as i32 * 60 + self.local.wMinute as i32;
        let next = today::next_prayer(&times, minute);
        let left = l.length((times[next] - minute).rem_euclid(24 * 60) as u64);
        let state = match l {
            Language::English => format!("in {left}"),
            Language::Arabic => format!("بعد {left}"),
        };
        Some((icon::CRESCENT, today::prayer_name(next, l).to_string(), state))
    }

    /// The same for the weather.
    pub fn weather_here(&self) -> Option<(char, String, String)> {
        let name = &self.today.place.as_ref()?.name;
        let city = name.split(['،', ',']).next().unwrap_or(name).trim().to_string();
        Some(match self.today.sky_now() {
            Some(weather) => (if weather.day { icon::SUN } else { icon::CRESCENT }, city, degrees(weather.now)),
            None => (icon::GLOBE, city, self.t("No answer", "لا يوجد رد").to_string()),
        })
    }

    pub fn delete_task(&mut self, id: u64) {
        self.today.tasks.retain(|t| t.id != id);
        self.today.save();
        self.scroll_list(0.0);
    }

    /// Delete everything that is done.
    pub fn delete_done(&mut self) {
        self.today.tasks.retain(|t| !t.done);
        self.today.save();
        self.scroll_list(0.0);
    }

    /// The keyboard writes in the quick note now.
    pub fn edit_note(&mut self) {
        self.today.stop_choosing();
        self.today.note = self.today.note_saved.clone();
        self.today.notes = true;
        self.take_keyboard();
        self.today.version += 1;
        self.next_frame = Instant::now();
    }

    /// Keep what was written in the note, and leave the field.
    pub fn finish_note(&mut self) {
        self.today.keep_note();
        self.next_frame = Instant::now();
    }

    /// Add what was said to the note. Returns false if there is no room for it.
    pub fn add_note(&mut self, text: &str) -> bool {
        self.today.keep_note();
        let before = if self.today.note.is_empty() { "" } else { NOTE_BETWEEN };
        let note = format!("{}{before}{}", self.today.note, text.trim());
        if note.chars().count() > NOTE_CHARS {
            return false;
        }
        (self.today.note, self.today.notes) = (note, true);
        self.finish_note();
        true
    }

    /// Leave the note as it was kept before.
    pub fn cancel_note(&mut self) {
        if self.today.notes {
            self.today.note = self.today.note_saved.clone();
            self.today.notes = false;
            self.today.version += 1;
            self.next_frame = Instant::now();
        }
    }

    /// Take the note away from the page and from the disk.
    pub fn clear_note(&mut self) {
        self.today.note.clear();
        self.today.note_saved.clear();
        today::save_note("");
        self.today.notes = false;
        self.today.version += 1;
        self.next_frame = Instant::now();
    }

    pub fn choose_city(&mut self, on: bool) {
        self.finish_note();
        self.today.stop_choosing();
        self.today.choosing = on;
        (self.list_y, self.list_to, self.hover_hit) = (0.0, 0.0, None);
        if on {
            self.take_keyboard();
        }
        self.next_frame = Instant::now();
    }

    /// Look for the city that was written.
    pub fn find_city(&mut self) {
        self.today.find_at = None;
        self.workers.today(TodayCmd::Find(self.today.city_request, self.today.city.clone(), self.settings.language));
    }

    pub fn find_city_here(&mut self) {
        (self.today.search, self.today.find_at) = (Search::Busy, None);
        self.today.city.clear();
        self.today.reset_results();
        self.today.version += 1;
        self.workers.today(TodayCmd::Here(self.today.city_request));
    }

    pub fn pick_city(&mut self, index: usize) {
        if let Some(place) = self.today.found.get(index).cloned() {
            self.set_city(Some(place));
        }
    }

    pub fn set_city(&mut self, place: Option<Place>) {
        Place::save(place.as_ref());
        self.workers.today(TodayCmd::Place(place.clone()));
        (self.today.place, self.today.weather) = (place, None);
        self.choose_city(false);
    }

    /// A new minute has started.
    pub fn on_minute(&mut self, now: Instant) {
        let minute = self.local.wHour as i32 * 60 + self.local.wMinute as i32;
        let times = self.today.prayers(self.local_today());
        if let Some(time) = Time::due(minute, times.as_ref()).filter(|_| self.settings.adhkar) {
            self.tell_dhikr(time, now);
        }
        let Some(times) = times else { return };
        let Some((prayer, early)) = today::prayer_news(&times, minute) else { return };
        let wanted = match self.settings.prayer {
            Prayer::Early => true,
            Prayer::Time => !early,
            Prayer::Off => false,
        };
        if !wanted {
            return;
        }
        let name = today::prayer_name(prayer, self.settings.language);
        let title = match (self.settings.language, early) {
            (Language::English, true) => format!("{name} in {} minutes", today::EARLY),
            (Language::English, false) => format!("Time for {name}"),
            (Language::Arabic, true) => format!("{name} بعد {} دقائق", today::EARLY),
            (Language::Arabic, false) => format!("حان وقت {name}"),
        };
        let (time, period) = self.clock_at(times[prayer]);
        let body = [time, period].join(" ").trim().to_string();
        self.tell_in_time(Notice { title, body, ..Notice::default() }, icon::CRESCENT, Panel::Today, now);
    }

    /// One of the adhkar comes down from the island. Nobody has to see it, so it does
    /// not wait for a better moment.
    pub fn tell_dhikr(&mut self, time: Time, now: Instant) {
        if !self.is_free() || system::is_away(self.front.as_ref()) {
            return;
        }
        let list = time.list();
        let dhikr = &list[self.local.wDay as usize % list.len()];
        let rows = told_rows(self, &words(dhikr));
        let title = time.name(self.settings.language).to_string();
        self.pop_up(Notice { title, ..Notice::default() }, None, icon::CRESCENT, Panel::Today, now);
        if let Some(notice) = &mut self.notice {
            (notice.rows, notice.until) = (rows, now + DHIKR_TIME);
        }
    }
}

/// The words, and how often they are said if that is more than once.
fn words(dhikr: &Dhikr) -> String {
    match dhikr.times {
        1 => dhikr.arabic.to_string(),
        times => format!("{} ×{times}", dhikr.arabic),
    }
}

fn dhikr_time(app: &App) -> Time {
    let minute = app.local.wHour as i32 * 60 + app.local.wMinute as i32;
    Time::at(minute, app.today.prayers(app.local_today()).as_ref())
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// Top edge of the field for a new task.
fn field_top(app: &App) -> f32 {
    let above = if app.today.place.is_some() { PRAYER_H } else { ASK_H };
    TOP + above + SPACE
}

/// Top edge and height of the part with the tasks.
pub fn list_area(app: &App) -> (f32, f32) {
    (field_top(app) + FIELD_H + SPACE - 1.0, TASKS_SEEN * TASK_PITCH)
}

/// The rows below the field while a city is chosen: what was found, and then what
/// else can be done.
fn city_rows(app: &App) -> usize {
    let found = match app.today.search {
        Search::Resting => app.today.found.len(),
        Search::Busy => app.today.found.len().max(1),
        Search::Nothing | Search::Offline => 1,
    };
    found.min(MOST_PLACES) + 1 + app.today.place.is_some() as usize
}

/// How long the island shows one of the adhkar.
const DHIKR_TIME: Duration = Duration::from_secs(12);
/// Height of a row of the note, and how many of them are shown.
const NOTE_ROW: f32 = 19.0;
const NOTE_SEEN: usize = 5;
/// The words of the adhkar: their size, the height of a row and the title above them.
const DHIKR_SIZE: f32 = 15.0;
const DHIKR_ROW: f32 = 25.0;
const DHIKR_TOP: f32 = 27.0;

/// Where the tasks end, just above the quick note.
fn tasks_bottom(app: &App) -> f32 {
    match app.today.tasks.is_empty() {
        true => field_top(app) + FIELD_H,
        false => {
            let (top, view) = list_area(app);
            top + app.list_height().min(view) - 4.0
        }
    }
}

fn note_top(app: &App) -> f32 {
    tasks_bottom(app) + SPACE
}

fn note_h(app: &App) -> f32 {
    match app.today.note_rows.len() {
        0 => FIELD_H,
        rows => rows as f32 * NOTE_ROW + 13.0,
    }
}

fn dhikr_top(app: &App) -> f32 {
    note_top(app) + note_h(app) + SPACE
}

fn dhikr_h(app: &App) -> f32 {
    DHIKR_TOP + app.today.dhikr_rows as f32 * DHIKR_ROW + 9.0
}

/// Each note begins a row of its own. What has no room is seen when it is written in.
fn note_rows(note: &str, wide: f32, mut width: impl FnMut(&str) -> f32) -> Vec<String> {
    let notes = note.split(NOTE_BETWEEN).filter(|part| !part.is_empty());
    let mut rows: Vec<String> = notes.flat_map(|part| broken(part, wide, &mut width)).collect();
    if rows.len() > NOTE_SEEN {
        rows.truncate(NOTE_SEEN);
        rows[NOTE_SEEN - 1].push('…');
    }
    rows
}

pub fn height(app: &App) -> f32 {
    if app.today.choosing {
        return TOP + FIELD_H + SPACE + city_rows(app) as f32 * CITY_PITCH + MARGIN - 4.0;
    }
    match app.settings.adhkar {
        true => dhikr_top(app) + dhikr_h(app) + MARGIN,
        false => dhikr_top(app) - SPACE + MARGIN,
    }
}

pub fn draw(app: &mut App, c: &mut Canvas, now: Instant) {
    if app.today.choosing {
        return draw_cities(app, c, now);
    }
    if app.today.place.is_some() {
        draw_prayers(app, c);
    } else {
        draw_ask(app, c);
    }
    draw_tasks(app, c, now);
    draw_note(app, c, now);
    if app.settings.adhkar {
        draw_dhikr(app, c, now);
    }
}

/// The page is as high as what stands on it, which is only known once it was drawn.
fn sizes_changed(app: &mut App, now: Instant) {
    app.today.version += 1;
    app.next_frame = now;
}

/// The words for this time of the day. A click brings the next ones.
fn draw_dhikr(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, (page_w, inner)) = (app.palette, app.widths());
    let time = dhikr_time(app);
    let list = time.list();
    let wide = inner - 36.0;
    let mut rows_of = |dhikr: &Dhikr| broken(dhikr.arabic, wide, |text| c.measure(text, DHIKR_SIZE, 1));
    // The card is as high for all of them, so nothing moves under the mouse.
    let most = list.iter().map(|dhikr| rows_of(dhikr).len()).max().unwrap_or(1);
    let at = app.today.dhikr % list.len();
    let rows = rows_of(&list[at]);
    if std::mem::replace(&mut app.today.dhikr_rows, most) != most {
        sizes_changed(app, now);
    }
    let (y, h) = (dhikr_top(app), dhikr_h(app));
    card(c, p, MARGIN, y, inner, h);
    if app.hover_hit == Some(Hit::NextDhikr) {
        c.fill_round(MARGIN, y, inner, h, CARD_R, p.card);
    }
    add_hit(app, Hit::NextDhikr, MARGIN, y, inner, h);
    let sign = if time == Time::Morning { icon::SUN } else { icon::CRESCENT };
    c.icon(sign, MARGIN + 18.0, y + 16.0, 12.0, p.accent);
    c.text(time.name(app.settings.language), MARGIN + 31.0, y + 6.5, inner * 0.6, 18.0, 11.5, 1, p.text2, Align::Left);
    if list[at].times > 1 {
        let times = format!("\u{200E}×{}", list[at].times);
        let w = c.measure(&times, 12.0, 1);
        c.text(&times, page_w - MARGIN - 14.0 - w, y + 6.5, w + 2.0, 18.0, 12.0, 1, p.accent, Align::Left);
    }
    let mut row_y = y + DHIKR_TOP + (most - rows.len()) as f32 * DHIKR_ROW / 2.0;
    for row in &rows {
        c.text(row, MARGIN + 16.0, row_y, inner - 32.0, DHIKR_ROW, DHIKR_SIZE, 1, p.text, Align::Center);
        row_y += DHIKR_ROW;
    }
}

/// The quick note below the tasks: a line to write in, or what was written. A click
/// writes in it, and whatever closes the line keeps it.
fn draw_note(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    let wide = inner - 36.0 - 36.0;
    let rows = match app.today.notes {
        true => Vec::new(),
        false => note_rows(&app.today.note, wide, |text| c.measure(text, 13.0, 1)),
    };
    if rows != app.today.note_rows {
        app.today.note_rows = rows.clone();
        sizes_changed(app, now);
    }
    let (y, h) = (note_top(app), note_h(app));
    if rows.is_empty() {
        let text = app.today.note.clone();
        let hint = l.t("Quick note…", "ملاحظة سريعة…");
        let end = (!text.is_empty()).then_some((Hit::NoteDone, icon::ADDED));
        let active = app.today.notes;
        return field(app, c, now, Field { x: MARGIN, y, w: inner, h: FIELD_H, sign: icon::EDIT, hint, text: &text, hit: Hit::Note, end, active });
    }
    let hovered = matches!(app.hover_hit, Some(Hit::Note | Hit::NoteClear));
    c.fill_round(MARGIN, y, inner, h, 11.0, if hovered { p.control } else { p.card });
    c.icon(icon::EDIT, MARGIN + 18.0, y + 6.5 + NOTE_ROW / 2.0, 12.0, p.accent);
    for (i, row) in rows.iter().enumerate() {
        c.text(row, MARGIN + 36.0, y + 6.0 + i as f32 * NOTE_ROW, wide + 2.0, NOTE_ROW, 13.0, 1, p.text, Align::Left);
    }
    add_hit(app, Hit::Note, MARGIN, y, inner, h);
    if hovered {
        row_button(app, c, Hit::NoteClear, icon::TRASH, p.text2, page_w - MARGIN - 18.0, y + h / 2.0, y, y + h);
    }
}

fn draw_ask(app: &mut App, c: &mut Canvas) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    card(c, p, MARGIN, TOP, inner, ASK_H);
    c.icon(icon::PLACE, MARGIN + 25.0, TOP + ASK_H / 2.0, 18.0, p.accent);
    let x = MARGIN + 48.0;
    let w = inner - 48.0 - 110.0;
    c.text(l.t("Where are you?", "أين أنت؟"), x, TOP + 8.0, w, 20.0, 13.0, 1, p.text, Align::Left);
    let hint = l.t("For the weather and prayer times", "للطقس ومواقيت الصلاة");
    c.text(hint, x, TOP + 27.0, w, 17.0, 11.0, 0, p.text2, Align::Left);
    let label = l.t("Choose", "اختيار");
    button(app, c, Hit::City, label, Kind::Main, page_w - MARGIN - 12.0 - 86.0, TOP + 13.0, 86.0, 28.0);
}

pub fn degrees(value: i32) -> String {
    // The marks keep a minus on the left side in Arabic.
    format!("\u{200E}{value}°\u{200E}")
}

/// The next prayer and the city, and below them all prayers of the day.
fn draw_prayers(app: &mut App, c: &mut Canvas) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    let Some(times) = app.today.prayers(app.local_today()) else { return };
    let minute = app.local.wHour as i32 * 60 + app.local.wMinute as i32;
    let next = today::next_prayer(&times, minute);
    card(c, p, MARGIN, TOP, inner, PRAYER_H);

    // Only the city, the country is known.
    let name = app.today.place.as_ref().map_or("", |place| place.name.as_str());
    let city = name.split(['،', ',']).next().unwrap_or(name).trim().to_string();
    let (cy, right) = (TOP + 5.0 + NEXT_H / 2.0, page_w - MARGIN - 14.0);
    let city_w = c.measure(&city, 12.0, 1).min(inner * 0.4);
    let hovered = app.hover_hit == Some(Hit::City);
    let color = if hovered { p.text } else { p.text2 };
    c.icon(icon::PLACE, right - city_w - 11.0, cy, 12.0, color);
    c.text(&city, right - city_w - 2.0, cy - 10.0, city_w + 4.0, 20.0, 12.0, 1, color, Align::Left);
    add_hit(app, Hit::City, right - city_w - 24.0, TOP, city_w + 24.0 + 14.0, NEXT_H + 5.0);
    let left = l.length((times[next] - minute).rem_euclid(24 * 60) as u64);
    let line = match l {
        Language::English => format!("{} in {left}", today::prayer_name(next, l)),
        Language::Arabic => format!("{} بعد {left}", today::prayer_name(next, l)),
    };
    c.icon(icon::CRESCENT, MARGIN + 20.0, cy, 13.0, p.accent);
    c.text(&line, MARGIN + 34.0, cy - 10.0, right - city_w - 24.0 - MARGIN - 34.0, 20.0, 13.0, 1, p.text, Align::Left);

    let top = TOP + NEXT_H;
    let w = (inner - 8.0) / PRAYERS as f32;
    for (i, minute) in times.into_iter().enumerate() {
        let (x, on) = (MARGIN + 4.0 + i as f32 * w, i == next);
        if on {
            c.fill_round(x, top + 4.0, w, PRAYER_H - NEXT_H - 8.0, 12.0, p.marker);
        }
        let color = if on { p.text } else { p.text2 };
        c.text(today::prayer_name(i, l), x, top + 7.5, w, 17.0, 11.5, 1, color, Align::Center);
        // Everyone knows whether it is morning.
        c.text(&app.clock_at(minute).0, x, top + 24.0, w, 19.0, 13.0, on as u8, p.text, Align::Center);
    }
}

fn draw_tasks(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    let any_done = app.today.tasks.iter().any(|t| t.done);
    let room = if any_done { 98.0 } else { 0.0 };
    let text = app.today.draft.clone();
    let end = (!text.is_empty()).then_some((Hit::DraftDone, icon::ADDED));
    let hint = l.t("Write a task…", "اكتب مهمة…");
    let y = field_top(app);
    let active = !app.today.notes;
    field(app, c, now, Field { x: MARGIN, y, w: inner - room, h: FIELD_H, sign: icon::ADD, hint, text: &text, hit: Hit::Draft, end, active });
    if any_done {
        let label = l.t("Clear done", "مسح المنتهي");
        button(app, c, Hit::TasksClear, label, Kind::Usual, page_w - MARGIN - room + 6.0, y + 1.0, room - 6.0, FIELD_H - 2.0);
    }
    if app.today.tasks.is_empty() {
        return;
    }
    let ((top, view), range) = (list_area(app), list_in_view(app));
    let rows: Vec<(usize, Task)> = app.today.tasks.iter().cloned().enumerate().skip(range.start).take(range.len()).collect();
    c.clip_view(MARGIN, top, inner, view.min(app.island_h - top));
    for (i, task) in rows {
        let y = top + i as f32 * TASK_PITCH - app.list_y;
        let (from, to) = (y.max(top), (y + TASK_PITCH).min(top + view));
        if to - from < 1.0 {
            continue;
        }
        let (check, delete) = (Hit::Task(task.id), Hit::TaskDelete(task.id));
        let hovered = app.hover_hit.is_some_and(|hit| hit == check || hit == delete);
        c.fill_round(MARGIN, y, inner, TASK_H, 11.0, if hovered { p.control } else { p.card });
        let (cx, cy) = (MARGIN + 18.0, y + TASK_H / 2.0);
        if task.done {
            c.fill_circle(cx, cy, 8.0, p.accent);
            c.icon(icon::ADDED, cx, cy, 9.0, p.on_accent);
        } else {
            c.stroke_circle(cx, cy, 7.3, 1.4, if hovered { p.accent } else { p.text3 });
        }
        // When it tells about itself. The button to delete it stands there too.
        let when = task.at.filter(|_| !task.done && !hovered).map(|at| app.time_at(at)).unwrap_or_default();
        let when_w = if when.is_empty() { 36.0 } else { c.measure(&when, 11.5, 1) + 32.0 };
        if !when.is_empty() {
            let left = page_w - MARGIN - when_w + 18.0;
            c.text(&when, left, cy - 9.0, when_w - 28.0, 18.0, 11.5, 1, p.text2, Align::Left);
            c.icon(icon::BELL, left - 9.0, cy, 10.5, p.accent);
        }
        let (x, w) = (MARGIN + 36.0, inner - 36.0 - when_w - if when.is_empty() { 0.0 } else { 6.0 });
        let color = if task.done { p.text3 } else { p.text };
        c.text(&task.text, x, cy - 10.0, w, 20.0, 13.0, 1, color, Align::Left);
        if task.done {
            let long = c.measure(&task.text, 13.0, 1).min(w);
            c.fill_rect(x, cy + 0.6, long, 1.0, p.text3);
        }
        add_hit(app, check, MARGIN, from, inner, to - from);
        if hovered {
            row_button(app, c, delete, icon::TRASH, p.text2, page_w - MARGIN - 18.0, cy, from, to);
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

fn draw_cities(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l, (_, inner)) = (app.palette, app.settings.language, app.widths());
    c.fill_round(MARGIN, TOP + 1.0, 28.0, 28.0, 14.0, p.control);
    icon_button(app, c, Hit::CityBack, icon::LEFT, MARGIN + 14.0, TOP + 15.0, 14.0, 11.0, true);
    let text = app.today.city.clone();
    let hint = l.t("Name of your city…", "اسم مدينتك…");
    let f = Field { x: MARGIN + 34.0, y: TOP, w: inner - 34.0, h: FIELD_H, sign: icon::SEARCH, hint, text: &text, hit: Hit::Draft, end: None, active: true };
    field(app, c, now, f);

    let mut y = TOP + FIELD_H + SPACE;
    let mut row = |app: &mut App, c: &mut Canvas, hit: Option<Hit>, sign: char, name: &str, about: &str| {
        let hovered = hit.is_some() && app.hover_hit == hit;
        let h = CITY_PITCH - 3.5;
        c.fill_round(MARGIN, y, inner, h, 11.0, if hovered { p.control } else { p.card });
        c.icon(sign, MARGIN + 20.0, y + h / 2.0, 14.0, if hit.is_some() { p.accent } else { p.text3 });
        let (x, w) = (MARGIN + 40.0, inner - 52.0);
        let line = if about.is_empty() { y + h / 2.0 - 10.0 } else { y + 2.0 };
        c.text(name, x, line, w, 20.0, 13.0, 1, if hit.is_some() { p.text } else { p.text2 }, Align::Left);
        c.text(about, x, y + 19.0, w, 16.0, 11.0, 0, p.text2, Align::Left);
        if let Some(hit) = hit {
            add_hit(app, hit, MARGIN, y, inner, CITY_PITCH);
        }
        y += CITY_PITCH;
    };
    let found = app.today.found.clone();
    match app.today.search {
        Search::Busy if found.is_empty() => row(app, c, None, icon::SEARCH, l.t("Looking…", "جارٍ البحث…"), ""),
        Search::Nothing => row(app, c, None, icon::SEARCH, l.t("Nothing found", "لا توجد نتائج"), ""),
        Search::Offline => row(app, c, None, icon::GLOBE, l.t("No answer from the internet", "لا يوجد رد من الإنترنت"), ""),
        _ => {}
    }
    for (i, place) in found.iter().take(MOST_PLACES).enumerate() {
        row(app, c, Some(Hit::CityPick(i)), icon::PLACE, &place.name, "");
    }
    let hint = l.t("Asks ipwho.is where your internet address is", "يسأل ipwho.is عن مكان عنوان الإنترنت الخاص بك");
    row(app, c, Some(Hit::CityHere), icon::AIM, l.t("Find it by itself", "معرفتها تلقائيًا"), hint);
    if app.today.place.is_some() {
        let hint = l.t("No weather and no prayer times", "بدون طقس ومواقيت صلاة");
        row(app, c, Some(Hit::CityForget), icon::TRASH, l.t("Forget my city", "نسيان مدينتي"), hint);
    }
}

/// The weather as a small picture, `size` wide.
pub fn draw_sky(c: &mut Canvas, p: Palette, sky: Sky, day: bool, cx: f32, cy: f32, size: f32) {
    let s = size / 40.0;
    let dark = theme::on(p.bg) != rgb(10, 10, 14);
    let sun = if dark { rgb(255, 204, 72) } else { rgb(240, 158, 10) };
    let moon = if dark { rgb(222, 228, 246) } else { rgb(96, 108, 150) };
    let cloud = if dark { rgb(226, 232, 242) } else { rgb(142, 156, 178) };
    let grey = if dark { rgb(166, 176, 194) } else { rgb(108, 120, 142) };
    let water = if dark { rgb(112, 186, 255) } else { rgb(24, 112, 214) };
    let light = |c: &mut Canvas, x: f32, y: f32, r: f32| {
        if day {
            c.fill_circle(x, y, r * 0.62, sun);
            for i in 0..8 {
                let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                c.line(x + cos * r * 0.84, y + sin * r * 0.84, x + cos * r * 1.12, y + sin * r * 1.12, r * 0.15, sun, true);
            }
        } else {
            crescent(c, x, y, r * 0.92, moon);
        }
    };
    match sky {
        Sky::Clear => light(c, cx, cy, 15.0 * s),
        Sky::Partly => {
            light(c, cx + 7.0 * s, cy - 6.0 * s, 11.0 * s);
            puff(c, cx - 3.0 * s, cy + 5.0 * s, s, cloud);
        }
        Sky::Cloudy => {
            puff(c, cx + 5.0 * s, cy - 5.0 * s, s * 0.85, grey);
            puff(c, cx - 2.0 * s, cy + 4.0 * s, s, cloud);
        }
        Sky::Fog => {
            puff(c, cx, cy - 5.0 * s, s, cloud);
            for (i, long) in [24.0, 18.0].into_iter().enumerate() {
                c.fill_round(cx - long / 2.0 * s, cy + (7.0 + i as f32 * 5.0) * s, long * s, 2.4 * s, 1.2 * s, grey);
            }
        }
        Sky::Rain => {
            puff(c, cx, cy - 5.0 * s, s, cloud);
            for x in [-7.0, 0.5, 8.0] {
                c.line(cx + x * s, cy + 6.5 * s, cx + (x - 2.4) * s, cy + 14.0 * s, 2.2 * s, water, true);
            }
        }
        Sky::Snow => {
            puff(c, cx, cy - 5.0 * s, s, cloud);
            for (x, y) in [(-7.5, 8.0), (0.0, 12.0), (7.5, 8.0)] {
                c.fill_circle(cx + x * s, cy + y * s, 1.9 * s, if dark { rgb(255, 255, 255) } else { water });
            }
        }
        Sky::Storm => {
            puff(c, cx, cy - 5.0 * s, s, grey);
            let bolt = [(2.5, 0.0), (-4.5, 8.5), (-0.5, 8.5), (-2.5, 16.0), (5.5, 6.0), (1.2, 6.0)];
            c.fill_polygon(&bolt.map(|(x, y)| (cx + x * s, cy + y * s)), sun);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn city(name: &str) -> Place {
        Place { name: name.into(), country: "EG".into(), lat: 30.0, lon: 31.0 }
    }

    fn page(place: Option<Place>) -> Today {
        let tasks = [(1, true), (2, false), (3, true), (4, false)].map(|(id, done)| Task { id, text: id.to_string(), done, at: None });
        let mut t = Today {
            place,
            weather: None,
            tasks: tasks.into(),
            draft: "half".into(),
            note: "buy milk".into(),
            note_saved: "buy milk".into(),
            notes: false,
            note_rows: Vec::new(),
            dhikr: 0,
            dhikr_rows: 1,
            choosing: true,
            city: "Cai".into(),
            found: vec![city("Cairo")],
            search: Search::Busy,
            find_at: Some(Instant::now()),
            city_request: 0,
            version: 0,
        };
        t.open();
        t
    }

    #[test]
    fn coming_to_the_page_tidies_up() {
        let t = page(None);
        assert_eq!(t.tasks.iter().map(|t| t.id).collect::<Vec<_>>(), [2, 4, 1, 3]);
        assert_eq!((t.draft.as_str(), t.city.as_str(), t.choosing, t.find_at), ("half", "", false, None), "a task is kept");
        assert!(t.prayers((2026, 12, 26)).is_none());
    }

    #[test]
    fn each_note_has_rows_of_its_own() {
        let rows = |note: &str| note_rows(note, 10.0, |text| text.chars().count() as f32);
        assert!(rows("").is_empty());
        assert_eq!(rows("buy milk • call the bank now"), ["buy milk", "call the", "bank now"]);
        let many = rows("a • b • c • d • e • f");
        assert_eq!((many.len(), many[NOTE_SEEN - 1].as_str()), (NOTE_SEEN, "e…"));
    }

    #[test]
    fn failed_tasks_leave_the_list_and_draft_intact() {
        let mut t = page(None);
        let before = t.tasks.clone();
        assert_eq!(t.insert_task("task".into(), None, |_| false), None);
        assert_eq!(t.tasks, before);
        assert_eq!(t.insert_task("task".into(), Some(42), |_| true), Some((2, 5)));
        t.tasks.resize(MOST_TASKS, before[0].clone());
        assert_eq!(t.insert_task("extra".into(), None, |_| panic!()), None);
        assert_eq!(t.tasks.len(), MOST_TASKS);
        assert_eq!(t.draft, "half");
    }

    #[test]
    fn late_answers_are_ignored() {
        let mut t = page(Some(city("Giza")));
        t.set_weather(Forecast::steady(city("Cairo"), 20, Sky::Clear));
        assert_eq!(t.sky_now(), None);
        t.set_weather(Forecast::steady(city("Giza"), 20, Sky::Clear));
        assert!(t.sky_now().is_some_and(|w| (w.now, w.sky) == (20, Sky::Clear)));

        t.set_found(t.city_request, Some(vec![city("Cairo")]));
        assert!(t.found.is_empty(), "nobody looks for a city any more");
        t.choosing = true;
        t.find_at = Some(Instant::now());
        t.set_found(t.city_request, Some(vec![city("Cairo")]));
        assert!(t.found.is_empty(), "more was written");
        let previous = t.city_request;
        t.reset_results();
        t.find_at = None;
        t.set_found(previous, Some(vec![city("Alexandria")]));
        assert!(t.found.is_empty(), "another search has already started");
        t.set_found(t.city_request, Some(vec![city("Cairo")]));
        assert!(t.found.len() == 1 && t.search == Search::Resting);
        t.set_found(t.city_request, None);
        assert!(t.found.is_empty() && t.search == Search::Offline);
    }
}
