// The page of today: the weather, the prayer times and the tasks. What they are
// and where they come from is in today.rs.

use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_BACK, VK_ESCAPE, VK_RETURN, VK_V};

use crate::app::{App, Hit, Panel};
use crate::clips;
use crate::decor::{cloud as puff, crescent};
use crate::gfx::{Align, Canvas};
use crate::pages::{caret, field, list_in_view, row_button, scroll_bar, Field};
use crate::settings::{Language, Prayer};
use crate::system::{self, Notice};
use crate::theme::{self, Palette};
use crate::today::{self, Place, Sky, Task, Weather, MOST_PLACES, MOST_TASKS, PRAYERS, TASK_CHARS};
use crate::ui::clip_page;
use crate::util::{self, rgb};
use crate::widgets::{add_hit, button, card, icon, icon_button, Kind, MARGIN};
use crate::workers::TodayCmd;

/// Distance between two tasks, and how many are seen at once.
pub const TASK_PITCH: f32 = 35.0;
const TASKS_SEEN: f32 = 5.0;
const TASK_H: f32 = TASK_PITCH - 3.5;

const TOP: f32 = 54.0;
const WEATHER_H: f32 = 76.0;
const PRAYER_H: f32 = 50.0;
/// The card that asks for a city.
const ASK_H: f32 = 54.0;
const SPACE: f32 = 8.0;
const FIELD_H: f32 = 30.0;

/// Height of a row while a city is chosen.
const CITY_PITCH: f32 = 41.0;
/// Pause after the last letter until cities are looked for.
const WRITTEN: Duration = Duration::from_millis(350);
/// Longest name of a city that is looked for.
const CITY_CHARS: usize = 60;

pub struct Today {
    pub place: Option<Place>,
    pub weather: Option<Weather>,
    /// The weather service did not answer.
    pub offline: bool,
    pub tasks: Vec<Task>,
    /// A new task, while it is written.
    draft: String,
    /// The user looks for a city, and what was written for that.
    choosing: bool,
    city: String,
    found: Vec<Place>,
    search: Search,
    /// When to look for the city that is written.
    pub find_at: Option<Instant>,
    /// Counts the changes that are seen on the page.
    version: u32,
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
        let mut today = Today {
            place: Place::load(),
            weather: None,
            offline: false,
            tasks: today::load_tasks(),
            draft: String::new(),
            choosing: false,
            city: String::new(),
            found: Vec::new(),
            search: Search::Resting,
            find_at: None,
            version: 0,
        };
        today.open();
        today
    }

    /// Someone comes to the page. Tasks that are done go below the others now, and
    /// not under the mouse.
    pub fn open(&mut self) {
        self.tasks.sort_by_key(|t| t.done);
        self.stop_choosing();
    }

    fn stop_choosing(&mut self) {
        (self.choosing, self.search, self.find_at) = (false, Search::Resting, None);
        self.city.clear();
        self.found.clear();
        self.version += 1;
    }

    pub fn set_weather(&mut self, place: &Place, weather: Option<Weather>) {
        // An answer for the city before is of no use.
        if self.place.as_ref() == Some(place) {
            (self.weather, self.offline) = (weather, false);
            self.version += 1;
        }
    }

    pub fn set_found(&mut self, found: Option<Vec<Place>>) {
        if !self.choosing || self.find_at.is_some() {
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
    fn prayers(&self, date: (i32, u32, u32)) -> Option<[i32; PRAYERS]> {
        self.place.as_ref().map(|place| today::prayer_times(place, date, system::utc_offset()))
    }

    fn save(&mut self) {
        self.version += 1;
        today::save_tasks(&self.tasks);
    }
}

/// What the page shows, for `ui::scene_key`.
pub fn hash(app: &App, now: Instant, h: &mut impl Hasher) {
    let t = &app.today;
    (t.version, t.offline, t.choosing, &t.draft, &t.city, t.search).hash(h);
    (app.focused, caret(app, now), app.list_y.to_bits(), app.drag.is_some(), app.selected).hash(h);
}

// ---------------------------------------------------------------------------
// What happens on the page
// ---------------------------------------------------------------------------

impl App {
    /// The keyboard writes a task, the name of a city or what connects Spotify.
    pub fn drafts(&self) -> bool {
        (self.panel == Panel::Today || self.linking()) && !self.searching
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
            VK_ESCAPE if self.linking() => self.show_steps(false),
            VK_ESCAPE if written => self.set_draft(String::new()),
            VK_ESCAPE if self.today.choosing => self.choose_city(false),
            _ => return false,
        }
        true
    }

    fn draft(&self) -> &str {
        if self.linking() {
            self.client()
        } else if self.today.choosing {
            &self.today.city
        } else {
            &self.today.draft
        }
    }

    pub fn write_draft(&mut self, text: &str) {
        let most = if self.today.choosing { CITY_CHARS } else { TASK_CHARS };
        // The space bar alone writes nothing.
        let all = format!("{}{text}", self.draft());
        self.set_draft(all.trim_start().chars().take(most).collect());
    }

    fn set_draft(&mut self, text: String) {
        let now = Instant::now();
        if self.linking() {
            return self.set_client(&text);
        }
        if self.today.choosing {
            // Every letter would be a question to the service, so it waits for the last.
            self.today.find_at = (text.trim().chars().count() > 1).then_some(now + WRITTEN);
            self.today.search = if self.today.find_at.is_some() { Search::Busy } else { Search::Resting };
            if text.trim().is_empty() {
                self.today.found.clear();
            }
            self.today.city = text;
        } else {
            self.today.draft = text;
        }
        self.today.version += 1;
        self.next_frame = now;
    }

    /// Add the task that was written, or take the first city.
    pub fn finish_draft(&mut self) {
        if self.linking() {
            return self.link_spotify();
        }
        if self.today.choosing {
            if self.today.search == Search::Resting {
                self.pick_city(0);
            }
            return;
        }
        let text = std::mem::take(&mut self.today.draft).split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || self.today.tasks.len() >= MOST_TASKS {
            return;
        }
        let id = self.today.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        // Below the others that are still to be done.
        let at = self.today.tasks.iter().rposition(|t| !t.done).map_or(0, |last| last + 1);
        self.today.tasks.insert(at, Task { id, text, done: false });
        self.today.save();
        let below = (at + 1) as f32 * TASK_PITCH - list_area(self).1;
        self.scroll_list(below.max(0.0) - self.list_to);
    }

    pub fn do_task(&mut self, id: u64) {
        if let Some(task) = self.today.tasks.iter_mut().find(|t| t.id == id) {
            task.done = !task.done;
            self.today.save();
        }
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

    pub fn choose_city(&mut self, on: bool) {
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
        self.workers.today(TodayCmd::Find(self.today.city.clone(), self.settings.language));
    }

    pub fn find_city_here(&mut self) {
        (self.today.search, self.today.find_at) = (Search::Busy, None);
        self.today.city.clear();
        self.today.found.clear();
        self.today.version += 1;
        self.workers.today(TodayCmd::Here);
    }

    pub fn pick_city(&mut self, index: usize) {
        if let Some(place) = self.today.found.get(index).cloned() {
            self.set_city(Some(place));
        }
    }

    pub fn set_city(&mut self, place: Option<Place>) {
        Place::save(place.as_ref());
        self.workers.today(TodayCmd::Place(place.clone()));
        (self.today.place, self.today.weather, self.today.offline) = (place, None, false);
        self.choose_city(false);
    }

    /// A new minute has started.
    pub fn on_minute(&mut self, now: Instant) {
        let minute = self.local.wHour as i32 * 60 + self.local.wMinute as i32;
        let Some(times) = self.today.prayers(self.local_today()) else { return };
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
        self.tell(Notice { title, body, ..Notice::default() }, icon::CRESCENT, Panel::Today, now);
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// Top edge of the field for a new task.
fn field_top(app: &App) -> f32 {
    let above = if app.today.place.is_some() { WEATHER_H + SPACE + PRAYER_H } else { ASK_H };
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

pub fn height(app: &App) -> f32 {
    if app.today.choosing {
        return TOP + FIELD_H + SPACE + city_rows(app) as f32 * CITY_PITCH + MARGIN - 4.0;
    }
    let (top, view) = list_area(app);
    match app.today.tasks.is_empty() {
        true => field_top(app) + FIELD_H + MARGIN,
        false => top + app.list_height().min(view) + MARGIN - 4.0,
    }
}

pub fn draw(app: &mut App, c: &mut Canvas, now: Instant) {
    if app.today.choosing {
        return draw_cities(app, c, now);
    }
    if app.today.place.is_some() {
        draw_weather(app, c);
        draw_prayers(app, c);
    } else {
        draw_ask(app, c);
    }
    draw_tasks(app, c, now);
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

fn degrees(value: i32) -> String {
    // The marks keep a minus on the left side in Arabic.
    format!("\u{200E}{value}°\u{200E}")
}

fn draw_weather(app: &mut App, c: &mut Canvas) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    card(c, p, MARGIN, TOP, inner, WEATHER_H);
    let name = app.today.place.as_ref().map_or(String::new(), |place| place.name.clone());
    // Only the city, the country is known.
    let city = name.split(['،', ',']).next().unwrap_or(&name).trim().to_string();
    let (x, days_w) = (MARGIN + 68.0, 3.0 * DAY_W + 8.0);
    let w = page_w - MARGIN - days_w - x - 6.0;
    let below = |app: &mut App, c: &mut Canvas, y: f32| {
        let hovered = app.hover_hit == Some(Hit::City);
        let color = if hovered { p.text } else { p.text2 };
        c.icon(icon::PLACE, x + 5.0, y + 8.5, 10.0, color);
        c.text(&city, x + 14.0, y, w - 14.0, 17.0, 11.0, hovered as u8, color, Align::Left);
        add_hit(app, Hit::City, MARGIN, TOP, x + w - MARGIN, WEATHER_H);
    };
    let Some(weather) = app.today.weather.clone() else {
        c.icon(icon::CLOUD, MARGIN + 36.0, TOP + WEATHER_H / 2.0, 26.0, p.text3);
        let line = match app.today.offline {
            true => l.t("The weather service does not answer", "خدمة الطقس لا تستجيب"),
            false => l.t("Looking at the sky…", "جارٍ معرفة الطقس…"),
        };
        c.text(line, x, TOP + 18.0, page_w - MARGIN - 12.0 - x, 20.0, 13.0, 1, p.text, Align::Left);
        return below(app, c, TOP + 40.0);
    };
    draw_sky(c, p, weather.sky, weather.day, MARGIN + 36.0, TOP + WEATHER_H / 2.0, 46.0);
    c.text(&degrees(weather.now), x, TOP + 5.0, w, 32.0, 25.0, 1, p.text, Align::Left);
    c.text(weather.sky.name(l), x, TOP + 36.0, w, 18.0, 12.0, 1, p.text, Align::Left);
    below(app, c, TOP + 53.0);

    let today = app.local_today();
    for (i, day) in weather.days.iter().enumerate() {
        let left = page_w - MARGIN - days_w + i as f32 * DAY_W;
        let (y, m, d) = day.date;
        let name = if day.date == today { l.t("Today", "اليوم") } else { l.weekday_short(util::weekday(y, m, d)) };
        c.text(name, left, TOP + 7.0, DAY_W, 16.0, 11.0, 1, p.text2, Align::Center);
        draw_sky(c, p, day.sky, true, left + DAY_W / 2.0, TOP + 34.0, 21.0);
        // The highest one of the day, and the lowest one of the night.
        let (high, low) = (degrees(day.high), degrees(day.low));
        c.text(&high, left, TOP + 51.0, DAY_W / 2.0 - 1.0, 17.0, 11.5, 1, p.text, Align::Right);
        c.text(&low, left + DAY_W / 2.0 + 2.0, TOP + 51.0, DAY_W / 2.0, 17.0, 11.5, 0, p.text2, Align::Left);
    }
}

/// Width of one day in the weather.
const DAY_W: f32 = 54.0;

fn draw_prayers(app: &mut App, c: &mut Canvas) {
    let (p, l, (_, inner)) = (app.palette, app.settings.language, app.widths());
    let top = TOP + WEATHER_H + SPACE;
    let Some(times) = app.today.prayers(app.local_today()) else { return };
    let next = today::next_prayer(&times, app.local.wHour as i32 * 60 + app.local.wMinute as i32);
    card(c, p, MARGIN, top, inner, PRAYER_H);
    let w = (inner - 8.0) / PRAYERS as f32;
    for (i, minute) in times.into_iter().enumerate() {
        let (x, on) = (MARGIN + 4.0 + i as f32 * w, i == next);
        if on {
            c.fill_round(x, top + 4.0, w, PRAYER_H - 8.0, 12.0, p.marker);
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
    field(app, c, now, Field { x: MARGIN, y, w: inner - room, h: FIELD_H, sign: icon::ADD, hint, text: &text, hit: Hit::Draft, end });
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
        let (x, w) = (MARGIN + 36.0, inner - 36.0 - 36.0);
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
    let f = Field { x: MARGIN + 34.0, y: TOP, w: inner - 34.0, h: FIELD_H, sign: icon::SEARCH, hint, text: &text, hit: Hit::Draft, end: None };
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
fn draw_sky(c: &mut Canvas, p: Palette, sky: Sky, day: bool, cx: f32, cy: f32, size: f32) {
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
        let tasks = [(1, true), (2, false), (3, true), (4, false)].map(|(id, done)| Task { id, text: id.to_string(), done });
        let mut t = Today {
            place,
            weather: None,
            offline: true,
            tasks: tasks.into(),
            draft: "half".into(),
            choosing: true,
            city: "Cai".into(),
            found: vec![city("Cairo")],
            search: Search::Busy,
            find_at: Some(Instant::now()),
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
    fn late_answers_are_ignored() {
        let mut t = page(Some(city("Giza")));
        let weather = Weather { now: 20, sky: Sky::Clear, day: true, days: Vec::new() };
        t.set_weather(&city("Cairo"), Some(weather.clone()));
        assert!(t.weather.is_none() && t.offline);
        t.set_weather(&city("Giza"), Some(weather));
        assert!(t.weather.is_some() && !t.offline);

        t.set_found(Some(vec![city("Cairo")]));
        assert!(t.found.is_empty(), "nobody looks for a city any more");
        t.choosing = true;
        t.find_at = Some(Instant::now());
        t.set_found(Some(vec![city("Cairo")]));
        assert!(t.found.is_empty(), "more was written");
        t.find_at = None;
        t.set_found(Some(vec![city("Cairo")]));
        assert!(t.found.len() == 1 && t.search == Search::Resting);
        t.set_found(None);
        assert!(t.found.is_empty() && t.search == Search::Offline);
    }
}
