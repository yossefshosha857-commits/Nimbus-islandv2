// A little cloud with a face. It says hello when the computer is switched on or when
// someone comes back to it, and it looks in now and then. It is painted, and nothing
// of it runs while it is not on the island.

use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use crate::app::{App, Panel};
use crate::clips::unix_ms;
use crate::day::degrees;
use crate::decor::crescent;
use crate::desk::AFTER_HELLO;
use crate::gfx::{Align, Canvas};
use crate::settings::{Language, Pal, Settings};
use crate::system::{self, Notice};
use crate::theme;
use crate::today::{Sky, Task, Weather};
use crate::updates::Version;
use crate::util::{argb, ease_out, fade, rgb, smoothstep};
use crate::widgets::icon;

/// How the cloud feels, and what is behind it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mood {
    /// The sun rises behind it.
    Sunny,
    Happy,
    /// The moon is behind it.
    Dreamy,
    /// And it can hardly keep its eyes open.
    Sleepy,
    /// It winks.
    Cheeky,
    /// It asks something.
    Curious,
    /// It jumps, with stars around it.
    Proud,
    /// Little hearts come out of it.
    Loving,
    /// It is not seen, only the word that it writes (`hello.rs`).
    Writes,
}

/// What it wears, whatever its mood is: that follows the weather outside.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Wear {
    #[default]
    Usual,
    /// Sweat, and the tongue hangs out.
    Hot,
    /// A jacket, a scarf and a hat.
    Cold,
    /// An umbrella.
    Rain,
}

/// From so many degrees on it is hot, and up to so many it is cold.
const HOT: i32 = 29;
const COLD: i32 = 16;

impl Wear {
    fn of(weather: Weather) -> Wear {
        match weather.sky {
            Sky::Rain | Sky::Storm => Wear::Rain,
            Sky::Snow => Wear::Cold,
            _ if weather.now >= HOT => Wear::Hot,
            _ if weather.now <= COLD => Wear::Cold,
            _ => Wear::Usual,
        }
    }

    fn words(self, now: i32, l: Language) -> Option<(String, &'static str)> {
        let now = degrees(now);
        let title = match (self, l) {
            (Wear::Usual, _) => return None,
            (Wear::Hot, Language::English) => format!("Phew, {now} outside"),
            (Wear::Hot, Language::Arabic) => format!("يا للحر، {now} في الخارج"),
            (Wear::Cold, Language::English) => format!("Brr, {now} outside"),
            (Wear::Cold, Language::Arabic) => format!("الجو بارد، {now} في الخارج"),
            (Wear::Rain, Language::English) => format!("It is raining, {now}"),
            (Wear::Rain, Language::Arabic) => format!("إنها تمطر، {now}"),
        };
        let body = match self {
            Wear::Hot => l.t("I am sweating. Drink something cold", "أنا أتصبب عرقًا. اشرب شيئًا باردًا"),
            Wear::Cold => l.t("I have my jacket on. And you?", "لبست معطفي. وأنت؟"),
            _ => l.t("Take an umbrella with you", "خذ المظلة معك"),
        };
        Some((title, body))
    }
}

/// Parts of a day, each with a greeting of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    Morning,
    Afternoon,
    Evening,
    Night,
}

impl Part {
    fn of(hour: u16) -> Part {
        match hour {
            5..=11 => Part::Morning,
            12..=16 => Part::Afternoon,
            17..=22 => Part::Evening,
            _ => Part::Night,
        }
    }

    fn greeting(self, l: Language) -> &'static str {
        match self {
            Part::Morning => l.t("Good morning", "صباح الخير"),
            Part::Afternoon => l.t("Good afternoon", "طاب يومك"),
            Part::Evening => l.t("Good evening", "مساء الخير"),
            Part::Night => l.t("Hello, night owl", "أهلًا بمحب السهر"),
        }
    }

    fn mood(self) -> Mood {
        match self {
            Part::Morning => Mood::Sunny,
            Part::Afternoon => Mood::Happy,
            Part::Evening => Mood::Dreamy,
            Part::Night => Mood::Sleepy,
        }
    }
}

/// What it says now and then, by day and late in the evening.
const DAY: [(&str, &str, &str, &str, Mood); 10] = [
    ("Time for some water", "A glass of it does you good", "وقت شرب الماء", "كوب منه يفيدك", Mood::Happy),
    ("Rest your eyes", "Look at something far away", "أرح عينيك", "انظر قليلًا إلى شيء بعيد", Mood::Cheeky),
    ("Stretch a little", "Your back will thank you", "تمدّد قليلًا", "ظهرك سيشكرك", Mood::Happy),
    ("Just passing by", "It is nice to be with you", "مررت لأسلّم عليك", "تسعدني صحبتك", Mood::Loving),
    ("Take a deep breath", "In… and out again", "خذ نفسًا عميقًا", "شهيق… ثم زفير", Mood::Happy),
    ("You are doing great", "Keep it up", "أداؤك رائع", "واصل هكذا", Mood::Proud),
    ("Sit up straight", "I am watching", "اعتدل في جلستك", "أنا أراقبك", Mood::Cheeky),
    ("A little smile?", "It suits you", "ابتسم قليلًا", "الابتسامة تليق بك", Mood::Loving),
    ("Blink a few times", "Screens make us forget it", "ارمش عدة مرات", "الشاشة تُنسينا ذلك", Mood::Curious),
    ("A few steps?", "A short walk clears the head", "ما رأيك في بضع خطوات؟", "المشي القصير يصفّي الذهن", Mood::Happy),
];
const LATE: [(&str, &str, &str, &str, Mood); 3] = [
    ("It is getting late", "Sleep well when you are done", "تأخر الوقت", "نومًا هنيئًا حين تنتهي", Mood::Sleepy),
    ("Yawn…", "I am a little sleepy", "أشعر بالنعاس…", "وأنت؟", Mood::Sleepy),
    ("Still awake?", "Tomorrow is another day", "ما زلت مستيقظًا؟", "غدًا يوم جديد", Mood::Dreamy),
];

/// How it asks about a task.
const ASKS: [(&str, &str); 3] = [
    ("Did you finish this?", "هل انتهيت من هذه؟"),
    ("How is this going?", "كيف تسير هذه؟"),
    ("Do not forget this one", "لا تنسَ هذه"),
];
/// The question waits this long for a click.
const ASK_TIME: Duration = Duration::from_secs(10);
/// It asks about any task once in so long, and about the same one once in so long. A new
/// task is left in peace for a while too.
const ASK_AGAIN: Duration = Duration::from_secs(60 * 60);
const ASK_SAME: Duration = Duration::from_secs(3 * 60 * 60);
/// The weather is told again after this, if it is still worth a word, and sooner if it
/// has turned.
const WEATHER_AGAIN: Duration = Duration::from_secs(3 * 60 * 60);
const WEATHER_TURNED: Duration = Duration::from_secs(45 * 60);

/// Milliseconds after which someone comes back, and does not only go on.
const LONG_AWAY: u64 = 15 * 60_000;
/// Minutes at the computer between two visits. A break starts them again. It comes
/// earlier when the weather has turned.
const VISIT: u32 = 20;
const TURNED: u32 = 8;
const BREAK: u64 = 5 * 60_000;
/// The computer was switched on this recently when the island starts.
/// At first everything arrives at once. It is told together after that.
const GATHER: Duration = Duration::from_secs(30);
/// It waits until the desktop is there. After a while it is too late to say it.
const SETTLE: Duration = Duration::from_millis(2500);
const TOO_LATE: Duration = Duration::from_secs(4 * 60);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Word {
    /// "hello" in handwriting: the computer was switched on, or this version runs for
    /// the first time.
    Written,
    /// The greeting of this part of the day.
    Hello,
    /// Someone was away for so many minutes.
    Back(u64),
    /// One of `DAY` or `LATE`.
    Visit,
}

/// How long the written word stays.
const FIRST: Duration = Duration::from_millis(5200);
/// How long an answer stays: this, and so much for every word.
const READING: Duration = Duration::from_millis(3500);
const READ_WORD: Duration = Duration::from_millis(350);

#[derive(Default)]
pub struct Buddy {
    /// What it wants to say, from when on and until when.
    word: Option<(Word, Instant, Instant)>,
    /// Since when nobody is at the computer, and when it was last looked at. Both in
    /// milliseconds since 1970, so the time in which the computer slept counts.
    gone: Option<u64>,
    seen: u64,
    /// Minutes since the last visit or break.
    minutes: u32,
    visits: usize,
    /// The day and its part that were greeted already.
    greeted: Option<((i32, u32, u32), Part)>,
    /// The task that it asks about now, when it may ask again, and until when it leaves
    /// each task in peace.
    asks: Option<u64>,
    next_ask: Option<Instant>,
    asked: Vec<(u64, Instant)>,
    /// The weather that it told about, and when.
    felt: Option<(Wear, Instant)>,
}

/// What the island begins with. Whoever does not want the cloud gets no "hello" from a
/// start either, only once from a new version.
fn begins_with(first: bool, on: bool, pal: Pal, new_day: bool) -> Option<Word> {
    match on {
        _ if first || (on && pal != Pal::Off) => Some(Word::Written),
        true if new_day => Some(Word::Hello),
        _ => None,
    }
}

impl Buddy {
    /// It has something to say now, or will say it in a moment.
    pub fn talks(&self) -> bool {
        self.word.is_some()
    }

    fn say(&mut self, word: Word, after: Duration, now: Instant) {
        self.word = Some((word, now + after, now + after + TOO_LATE));
    }

    /// Something else is more important now.
    pub fn hush(&mut self) {
        self.word = None;
    }

    /// It is new, or the user was reminded of it just now.
    pub fn leave_for_now(&mut self, id: u64) {
        self.leave(id, Instant::now() + ASK_AGAIN);
    }

    /// There is something to say about this weather.
    fn feels(&self, wear: Wear, now: Instant) -> bool {
        let wait = |told| if told == wear { WEATHER_AGAIN } else { WEATHER_TURNED };
        wear != Wear::Usual && self.felt.is_none_or(|(told, at)| now.saturating_duration_since(at) >= wait(told))
    }

    fn leave(&mut self, id: u64, until: Instant) {
        self.asked.retain(|(other, _)| *other != id);
        self.asked.push((id, until));
    }

    /// The first task that is to be done and was left in peace for long enough. One
    /// with a time still ahead tells about itself.
    fn next_task<'a>(&self, tasks: &'a [Task], now: Instant, time: u64) -> Option<&'a Task> {
        if self.next_ask.is_some_and(|at| now < at) {
            return None;
        }
        let rests = |id: u64| self.asked.iter().any(|(other, until)| *other == id && now < *until);
        tasks.iter().find(|t| !t.done && t.at.is_none_or(|at| at <= time) && !rests(t.id))
    }

    /// Someone is at the computer, or not. Tells how long nobody was there.
    fn look(&mut self, away: bool, at: u64) -> Option<u64> {
        // It was asleep, and nobody saw them go.
        if self.seen > 0 && at.saturating_sub(self.seen) >= BREAK {
            self.gone.get_or_insert(self.seen);
        }
        self.seen = at;
        if away {
            self.gone.get_or_insert(at);
            return None;
        }
        self.gone.take().map(|since| at.saturating_sub(since))
    }
}

impl App {
    /// The island has just started. Was the computer switched on a moment ago?
    pub fn greet(&mut self, now: Instant) {
        let on = system::just_on().is_some();
        if on {
            self.gathers = Some(now + GATHER);
        }
        if let Some(word) = begins_with(self.is_first(), on, self.settings.pal, self.is_new_day()) {
            if word == Word::Written {
                // The word is the first thing on the island, so it begins before the
                // first picture is drawn instead of after a wait.
                self.write_hello(now);
            } else {
                self.buddy.say(word, SETTLE, now);
            }
        }
        self.watch_desk(now);
    }

    /// This version has not said hello yet.
    pub fn is_first(&self) -> bool {
        self.settings.hello < Version::ours()
    }

    fn write_hello(&mut self, now: Instant) {
        self.change_settings(Settings { hello: Version::ours(), ..self.settings });
        self.pop_up(Notice::default(), None, icon::SMILE, Panel::Home, now);
        // The clock on the desktop comes together with it.
        self.desk.from = Some(now + AFTER_HELLO);
        if let Some(notice) = &mut self.notice {
            (notice.until, notice.pal) = (now + FIRST, Some(Mood::Writes));
        }
        // After that how the day looks, which is told once a day.
        if system::just_on().is_some() && self.is_new_day() {
            self.buddy.say(Word::Hello, FIRST + SETTLE, now);
        }
    }

    /// Say something soon, to show what was switched on.
    pub fn meet(&mut self, now: Instant) {
        self.buddy.word = None;
        if self.settings.pal != Pal::Off {
            self.buddy.say(Word::Hello, Duration::ZERO, now);
        }
    }

    /// Another minute has passed.
    pub fn count_minute(&mut self, now: Instant) {
        let free = self.buddy.gone.is_none() && self.hud.is_none() && !self.fullscreen;
        if self.settings.pal != Pal::Often || !free {
            return;
        }
        self.buddy.minutes += 1;
        let wear = self.wear();
        let turned = self.buddy.felt.map(|felt| felt.0) != Some(wear) && self.buddy.feels(wear, now);
        if self.buddy.minutes >= if turned { TURNED } else { VISIT } {
            self.buddy.minutes = 0;
            self.buddy.say(Word::Visit, Duration::ZERO, now);
        }
    }

    /// Look who is there, and say what waits as soon as nothing is in the way.
    pub fn watch_buddy(&mut self, now: Instant) {
        self.watch_day(now);
        if self.settings.pal == Pal::Off && !self.is_new_day() && !self.is_first() {
            self.buddy.word = None;
            return;
        }
        // Whoever watches a film or listens is there, also without the mouse.
        let still = !self.media.playing && !self.fullscreen && self.hud.is_none();
        let away = system::is_away(self.front.as_ref());
        if let Some(long) = self.buddy.look(away && still, unix_ms()) {
            if long >= BREAK {
                self.buddy.minutes = 0;
            }
            if long >= LONG_AWAY {
                self.buddy.say(Word::Back(long / 60_000), Duration::from_millis(700), now);
            }
        }
        let Some((word, from, until)) = self.buddy.word else { return };
        if now >= until {
            self.buddy.word = None;
            return;
        }
        if now >= from && !away && self.is_free() {
            self.buddy.word = None;
            self.speak(word, now);
        }
    }

    /// The cloud answers. All of it is shown, for as long as it takes to read it.
    pub fn say(&mut self, text: String, now: Instant) {
        self.say_aloud(text.clone());
        let words = text.split_whitespace().count() as u32;
        let rows = crate::ui::said_rows(self, &text);
        self.pop_up(Notice { title: text, ..Notice::default() }, None, icon::SMILE, Panel::Home, now);
        if let Some(notice) = &mut self.notice {
            notice.until = now + (READING + READ_WORD * words);
            (notice.pal, notice.rows) = (Some(Mood::Happy), rows);
        }
    }

    /// What the cloud wears in this weather.
    pub fn wear(&self) -> Wear {
        self.today.sky_now().map_or(Wear::Usual, Wear::of)
    }

    /// A word about the weather, if it was not said a moment ago.
    fn feel(&mut self, now: Instant) -> Option<(String, &'static str)> {
        let wear = self.wear();
        if !self.buddy.feels(wear, now) {
            return None;
        }
        let words = wear.words(self.today.sky_now()?.now, self.settings.language);
        self.buddy.felt = Some((wear, now));
        words
    }

    fn ask(&mut self, id: u64, now: Instant) {
        let Some(task) = self.today.tasks.iter().find(|t| t.id == id) else { return };
        let body = task.text.clone();
        let (title, arabic) = ASKS[self.buddy.visits % ASKS.len()];
        let title = self.t(title, arabic).to_string();
        self.buddy.visits += 1;
        self.buddy.asked.retain(|(_, until)| now < *until);
        self.buddy.leave(id, now + ASK_SAME);
        (self.buddy.asks, self.buddy.next_ask) = (Some(id), Some(now + ASK_AGAIN));
        self.show_cloud(Mood::Curious, title, body, now);
        if let Some(notice) = &mut self.notice {
            (notice.offers, notice.until) = (true, now + ASK_TIME);
        }
    }

    /// The answer to its question.
    pub fn on_asked(&mut self, done: bool, now: Instant) {
        let Some(id) = self.buddy.asks.take() else { return };
        self.hover_hit = None;
        if !done {
            let title = self.t("No hurry", "لا داعي للعجلة").to_string();
            let body = self.t("I will ask again later", "سأسأل مرة أخرى لاحقًا").to_string();
            return self.show_cloud(Mood::Loving, title, body, now);
        }
        if self.today.tasks.iter().any(|t| t.id == id && !t.done) {
            self.do_task(id);
        }
        let left = self.today.tasks.iter().filter(|t| !t.done).count();
        let body = match (left, self.settings.language) {
            (0, l) => l.t("That was the last one", "كانت هذه الأخيرة").to_string(),
            (_, Language::English) => format!("{left} to go"),
            (_, Language::Arabic) => format!("بقي {left}"),
        };
        let title = self.t("Well done!", "أحسنت!").to_string();
        self.show_cloud(Mood::Proud, title, body, now);
    }

    fn show_cloud(&mut self, mood: Mood, title: String, body: String, now: Instant) {
        self.pop_up(Notice { title, body, ..Notice::default() }, None, icon::SMILE, Panel::Home, now);
        if let Some(notice) = &mut self.notice {
            notice.pal = Some(mood);
        }
    }

    /// It looks in: the weather comes first, then a task, and at last something nice.
    fn look_in(&mut self, now: Instant) {
        if let Some((title, body)) = self.feel(now) {
            return self.show_cloud(Mood::Happy, title, body.to_string(), now);
        }
        let task = self.buddy.next_task(&self.today.tasks, now, unix_ms()).map(|t| t.id);
        if let Some(id) = task {
            return self.ask(id, now);
        }
        let l = self.settings.language;
        let lines: &[_] = if matches!(self.local.wHour, 23 | 0..=4) { &LATE } else { &DAY };
        let (title, body, title_ar, body_ar, mood) = lines[(self.local.wDay as usize + self.buddy.visits) % lines.len()];
        self.buddy.visits += 1;
        self.show_cloud(mood, l.t(title, title_ar).to_string(), l.t(body, body_ar).to_string(), now);
    }

    /// The words for this part of the day.
    pub fn greeting(&self, l: Language) -> &'static str {
        Part::of(self.local.wHour).greeting(l)
    }

    fn speak(&mut self, word: Word, now: Instant) {
        // Whoever comes for the first time today hears how the day looks.
        if word != Word::Visit && self.is_new_day() {
            self.buddy.greeted = Some((self.local_today(), Part::of(self.local.wHour)));
            return self.tell_day(self.settings.language, now);
        }
        if self.settings.pal == Pal::Off {
            return;
        }
        let l = self.settings.language;
        let (day, part) = (self.local_today(), Part::of(self.local.wHour));
        let known = self.buddy.greeted == Some((day, part));
        let welcome = l.t("Welcome back", "مرحبًا بعودتك");
        let (title, body, mood) = match word {
            Word::Visit => return self.look_in(now),
            Word::Back(minutes) if known => {
                let long = l.length(minutes);
                let body = match l {
                    Language::English => format!("You were away for {long}"),
                    Language::Arabic => format!("غبت {long}"),
                };
                (welcome, body, part.mood())
            }
            _ => {
                self.buddy.greeted = Some((day, part));
                let weather = self.feel(now).map(|(weather, _)| weather);
                (part.greeting(l), weather.unwrap_or(welcome.to_string()), part.mood())
            }
        };
        self.show_cloud(mood, title.to_string(), body, now);
    }
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// Room for the cloud with what is behind it.
pub const WIDTH: f32 = 54.0;
/// It moves for so many seconds, a little longer than a message stays.
pub const LIVES: f32 = 7.0;
/// After this it only breathes and blinks, which needs fewer pictures.
pub const CALM: f32 = 1.0;

/// How far something is that happens from one moment to another one.
fn part(age: f32, from: f32, to: f32) -> f32 {
    smoothstep((age - from) / (to - from))
}

/// There and back again.
fn once(age: f32, from: f32, long: f32) -> f32 {
    let t = (age - from) / long;
    if (0.0..=1.0).contains(&t) { (t * PI).sin() } else { 0.0 }
}

/// The upper half of a flat circle, as a hat or an umbrella has it.
fn dome(c: &mut Canvas, x: f32, y: f32, wide: f32, high: f32, color: u32) {
    let around: Vec<(f32, f32)> = (0..=18).map(|i| (i as f32 * PI / 18.0).sin_cos()).map(|(sin, cos)| (x - cos * wide, y - sin * high)).collect();
    c.fill_polygon(&around, color);
}

fn heart(c: &mut Canvas, x: f32, y: f32, r: f32, color: u32) {
    c.fill_circle(x - r * 0.5, y, r * 0.56, color);
    c.fill_circle(x + r * 0.5, y, r * 0.56, color);
    c.fill_triangle([(x - r * 0.98, y + r * 0.26), (x + r * 0.98, y + r * 0.26), (x, y + r * 1.25)], color);
}

fn sparkle(c: &mut Canvas, x: f32, y: f32, r: f32, color: u32) {
    let points: Vec<(f32, f32)> = (0..8).map(|i| ((i as f32 * TAU / 8.0).sin_cos(), if i % 2 == 0 { r } else { r * 0.3 })).map(|((sin, cos), r)| (x + sin * r, y - cos * r)).collect();
    c.fill_polygon(&points, color);
}

fn drop_of(c: &mut Canvas, x: f32, y: f32, r: f32, color: u32) {
    c.fill_circle(x, y, r, color);
    c.fill_triangle([(x - r * 0.86, y - r * 0.5), (x + r * 0.86, y - r * 0.5), (x, y - r * 2.3)], color);
}

/// `cx`, `cy` is the middle of the cloud, `age` how many seconds it is there.
#[allow(clippy::too_many_arguments)]
pub fn draw(c: &mut Canvas, bg: u32, mood: Mood, wear: Wear, cx: f32, cy: f32, age: f32) {
    let light = theme::on(bg) == rgb(10, 10, 14);
    let (body, shade) = if light { (rgb(150, 186, 246), rgb(118, 158, 228)) } else { (rgb(244, 248, 255), rgb(196, 212, 242)) };
    let ink = rgb(38, 44, 70);
    let sleepy = mood == Mood::Sleepy;
    // The heat goes to its head.
    let heat = if wear == Wear::Hot { part(age, 0.6, 1.8) } else { 0.0 };
    let body = theme::mix(body, rgb(255, 176, 158), heat * 0.3);
    // It shivers, and stops for a moment.
    let cold = if wear == Wear::Cold && age % 2.4 > 1.6 { 1.0 } else { 0.0 };
    let cx = cx + (age * 42.0).sin() * 0.55 * cold;
    let jump = if mood == Mood::Proud { (age * 7.0).sin().abs() * 4.5 * (1.0 - part(age, 1.2, 2.2)) } else { 0.0 };
    let cy = cy - jump;

    // It jumps out of the ground, a little too far, and floats from then on.
    let t = (age / 0.5).min(1.0) - 1.0;
    let size = 1.0 + 2.7 * t * t * t + 1.7 * t * t;
    let k = size.max(0.05);
    let breath = (age * 2.1).sin();
    let cy = cy + (1.0 - ease_out(age / 0.45)) * 14.0 + breath * 0.7;

    // Behind it.
    let up = part(age, 0.35, 1.1);
    match mood {
        Mood::Sunny if wear != Wear::Rain => {
            let (x, y) = (cx + 13.5 * k, cy - 8.0 * k + (1.0 - up) * 13.0);
            let sun = fade(rgb(255, 196, 56), up);
            c.fill_circle(x, y, 7.6 * k, sun);
            for i in 0..8 {
                let (sin, cos) = (i as f32 * TAU / 8.0 + age * 0.35).sin_cos();
                let far = 10.4 + breath * 0.5;
                c.line(x + cos * far * k, y + sin * far * k, x + cos * (far + 2.8) * k, y + sin * (far + 2.8) * k, 1.8 * k, sun, true);
            }
        }
        Mood::Dreamy | Mood::Sleepy => {
            let moon = if light { rgb(96, 108, 160) } else { rgb(255, 226, 150) };
            crescent(c, cx + 15.5 * k, cy - 11.5 * k + (1.0 - up) * 12.0, 6.8 * k, fade(moon, up));
            for (i, (x, y)) in [(-19.0, -12.0), (-12.5, -17.0), (24.0, -1.0)].into_iter().enumerate() {
                let glow = 0.35 + 0.65 * (age * 2.6 + i as f32 * 2.1).sin().abs();
                c.fill_circle(cx + x * k, cy + y * k, 1.1 * k, fade(moon, up * glow));
            }
        }
        Mood::Proud => {
            for (i, (x, y)) in [(-21.0, -11.0), (-10.0, -20.0), (13.0, -18.0), (24.0, -7.0)].into_iter().enumerate() {
                let glow = (age * 3.4 + i as f32 * 1.6).sin().abs();
                sparkle(c, cx + x * k, cy + y * k, (2.2 + 2.4 * glow) * k, fade(rgb(255, 204, 64), up * (0.4 + 0.6 * glow)));
            }
        }
        Mood::Loving => {
            for i in 0..3 {
                let t = (age * 0.55 - 0.25 - i as f32 * 0.34).rem_euclid(1.0);
                let shown = (t * PI).sin() * up * if age * 0.55 - 0.25 > i as f32 * 0.34 { 1.0 } else { 0.0 };
                let x = cx + [15.0, 22.0, 9.0][i] * k + (t * 7.0).sin() * 1.6;
                heart(c, x, cy - (6.0 + t * 14.0) * k, (2.6 + t * 1.4) * k, fade(rgb(255, 92, 128), shown));
            }
        }
        Mood::Curious => {
            // Beside the umbrella, if there is one.
            let (x, y) = if wear == Wear::Rain { (17.5, 2.0) } else { (13.0, 12.0) };
            let y = cy - (y + breath * 1.2) * k;
            c.text("?", cx + x * k, y - 11.0, 14.0, 22.0, 15.0, 1, fade(if light { ink } else { rgb(255, 204, 64) }, up), Align::Center);
        }
        _ => {}
    }
    if wear == Wear::Hot && !matches!(mood, Mood::Sunny | Mood::Curious | Mood::Loving | Mood::Proud) {
        c.fill_circle(cx + 14.0 * k, cy - 9.0 * k + (1.0 - up) * 13.0, 7.2 * k, fade(rgb(255, 150, 46), up));
    }

    // The little arm waves first, and hangs down when it is tired.
    let waves = part(age, 0.45, 0.75) * (1.0 - part(age, 2.1, 2.5));
    if waves > 0.0 && !sleepy {
        let turn = (-0.95 + (age * 13.0).sin() * 0.38) * waves + 0.5 * (1.0 - waves);
        let (sin, cos) = turn.sin_cos();
        let (x, y) = (cx - 18.0 * k, cy + 6.0 * k);
        c.line(x, y, x - cos * 8.0 * k, y + sin * 8.0 * k, 5.4 * k, shade, true);
        c.line(x, y, x - cos * 8.0 * k, y + sin * 8.0 * k, 4.0 * k, body, true);
    }

    // The cloud: a flat ground and three round heaps, first the shade below it.
    let puff = |c: &mut Canvas, down: f32, more: f32, color: u32| {
        let r = |r: f32| r * k + more;
        c.fill_circle(cx - 11.5 * k, cy + 3.6 * k + down, r(8.6), color);
        c.fill_circle(cx - 1.5 * k, cy - 3.6 * k + down, r(11.6 + breath * 0.15), color);
        c.fill_circle(cx + 11.5 * k, cy + 2.4 * k + down, r(9.4), color);
        c.fill_round(cx - 20.0 * k - more, cy - more + down, 41.0 * k + 2.0 * more, 12.6 * k + 2.0 * more, r(6.3), color);
    };
    puff(c, 1.0 * k, 0.5, shade);
    puff(c, 0.0, 0.0, body);
    match wear {
        Wear::Cold => {
            let (wool, dark, red) = (rgb(58, 110, 214), rgb(38, 78, 164), rgb(232, 74, 74));
            // The jacket with its zip, the scarf and its end, and the hat.
            c.fill_round(cx - 20.8 * k, cy + 6.9 * k, 42.6 * k, 8.4 * k, 4.0 * k, wool);
            c.line(cx + 0.5 * k, cy + 8.0 * k, cx + 0.5 * k, cy + 15.0 * k, 1.0 * k, dark, false);
            for side in [-1.0, 1.0] {
                c.line(cx + (0.5 + side * 8.0) * k, cy + 12.2 * k, cx + (0.5 + side * 13.0) * k, cy + 11.4 * k, 1.1 * k, dark, true);
            }
            c.fill_round(cx - 18.0 * k, cy + 6.3 * k, 37.0 * k, 3.2 * k, 1.6 * k, red);
            c.line(cx + 9.0 * k, cy + 8.0 * k, cx + (10.0 + breath * 0.8) * k, cy + 14.0 * k, 3.4 * k, red, true);
            dome(c, cx - 1.5 * k, cy - 10.4 * k, 9.2 * k, 7.6 * k, red);
            c.fill_round(cx - 12.0 * k, cy - 12.2 * k, 21.0 * k, 3.6 * k, 1.8 * k, rgb(255, 255, 255));
            c.fill_circle(cx - 1.5 * k, cy - 18.6 * k, 2.5 * k, rgb(255, 255, 255));
        }
        Wear::Rain => {
            let (roof, dark) = (rgb(120, 96, 232), rgb(92, 70, 196));
            for i in 0..4 {
                let t = (age * 1.3 + i as f32 * 0.27).rem_euclid(1.0);
                let x = cx + [-25.0, 25.5, -22.0, 28.0][i] * k;
                c.line(x, cy + (t * 24.0 - 13.0) * k, x - 0.8 * k, cy + (t * 24.0 - 9.5) * k, 1.4 * k, fade(rgb(110, 184, 255), (t * PI).sin()), true);
            }
            let turn = breath * 0.6;
            c.line(cx + 17.0 * k, cy + 7.0 * k, cx + turn, cy - 14.0 * k, 1.5 * k, rgb(150, 156, 176), true);
            dome(c, cx + turn, cy - 11.6 * k, 21.0 * k, 11.5 * k, roof);
            dome(c, cx + turn, cy - 11.6 * k, 7.0 * k, 11.5 * k, dark);
            c.fill_circle(cx + turn, cy - 23.4 * k, 1.2 * k, dark);
        }
        Wear::Usual | Wear::Hot => {}
    }

    // The face looks at the text, then around.
    let look = part(age, 0.7, 1.0) - part(age, 2.2, 2.5) - 0.8 * part(age, 3.2, 3.5) + 0.8 * part(age, 4.3, 4.6);
    let (fx, fy) = (cx + (look * 2.4 - 0.5) * k, cy + 1.6 * k);
    let yawn = if sleepy { once(age, 1.5, 1.7) } else { 0.0 };
    #[expect(clippy::approx_constant, reason = "Blink times in seconds, not angles")]
    let blink = [1.35, 2.9, 3.14, 4.9, 6.2].into_iter().map(|at| once(age, at, 0.17)).fold(yawn, f32::max);
    let wink = if mood == Mood::Cheeky { once(age, 1.7, 0.7).powf(0.4) } else { 0.0 };
    let blink = match mood {
        // Too happy to look.
        Mood::Proud => blink.max(part(age, 0.3, 0.5) * (1.0 - part(age, 2.6, 2.8))),
        Mood::Loving => blink.max(part(age, 1.0, 1.2) * (1.0 - part(age, 2.4, 2.6))),
        _ => blink,
    };
    let tired = if sleepy { 0.55 } else { heat * 0.22 };
    for (side, closed) in [(-1.0, blink), (1.0, blink.max(wink))] {
        let x = fx + side * 5.6 * k;
        let open = (1.0 - closed.max(tired)).max(0.0);
        if open < 0.3 {
            // A closed eye smiles too.
            let pts = [-2.3, -1.2, 0.0, 1.2, 2.3].map(|d: f32| (x + d * k, fy + (0.4 - (1.0 - d * d / 5.3) * 1.3) * k));
            c.stroke_polyline(&pts, 1.5 * k, ink);
            continue;
        }
        let (w, h) = (3.7 * k, 5.6 * open * k);
        c.fill_round(x - w / 2.0, fy - h / 2.0, w, h, w.min(h) / 2.0, ink);
        c.fill_circle(x + (0.5 + look * 0.4) * k, fy - h * 0.22, 0.85 * k, argb(230, 255, 255, 255));
    }
    if mood == Mood::Curious {
        // One of the brows goes up.
        let high = 5.6 + 1.6 * part(age, 0.7, 1.0);
        c.line(fx - 7.6 * k, fy - 4.6 * k, fx - 3.8 * k, fy - 4.9 * k, 1.2 * k, ink, true);
        c.line(fx + 3.8 * k, fy - high * k, fx + 7.6 * k, fy - (high - 0.9) * k, 1.2 * k, ink, true);
    }
    for side in [-1.0, 1.0] {
        let strong = 0.42 + 0.08 * breath + 0.3 * heat + if mood == Mood::Loving { 0.25 } else { 0.0 };
        let blush = fade(rgb(255, 112, 136), strong.min(1.0));
        c.fill_round(fx + side * 9.6 * k - 1.9 * k, fy + 3.0 * k, 3.8 * k, 2.4 * k, 1.2 * k, blush);
    }
    if yawn > 0.12 {
        c.fill_circle(fx, fy + 4.6 * k, 2.6 * yawn * k, ink);
    } else if heat > 0.5 && mood != Mood::Curious {
        // It pants.
        let open = 3.4 + (age * 9.0).sin() * 0.5;
        c.fill_round(fx - 2.7 * k, fy + 2.8 * k, 5.4 * k, open * k, 1.6 * k, ink);
        c.fill_round(fx - 1.5 * k, fy + 4.0 * k, 3.0 * k, (open - 0.2) * k, 1.5 * k, rgb(255, 122, 140));
    } else {
        let wide = 2.5 + 0.5 * waves;
        let pts: Vec<(f32, f32)> = (0..=8).map(|i| i as f32 / 4.0 - 1.0).map(|d| (fx + d * wide * k, fy + (2.9 + (1.0 - d * d) * wide * 0.62) * k)).collect();
        c.stroke_polyline(&pts, 1.4 * k, ink);
    }

    if wear == Wear::Hot {
        for (i, (x, y)) in [(-13.5, -5.0), (12.5, -4.0)].into_iter().enumerate() {
            let t = (age * 0.7 + i as f32 * 0.5).rem_euclid(1.0);
            drop_of(c, cx + x * k, cy + (y + t * 10.0) * k, 1.8 * k, fade(rgb(84, 172, 255), (t * PI).sin() * heat));
        }
    }
    if wear == Wear::Cold {
        // Its breath is seen.
        let t = (age * 0.5).rem_euclid(1.0);
        let mist = if light { rgb(118, 158, 228) } else { rgb(214, 226, 248) };
        c.fill_circle(fx + (9.0 + t * 15.0) * k, fy + (3.6 - t * 5.0) * k, (1.2 + t * 2.6) * k, fade(mist, (1.0 - t) * 0.55));
    }

    if sleepy {
        // It snores a little.
        for i in 0..3 {
            let t = (age - 3.1 - i as f32 * 0.9) / 2.0;
            if (0.0..1.0).contains(&t) {
                let (x, y) = (cx - (15.0 + t * 6.0 - (t * 9.0).sin() * 1.4) * k, cy - (7.0 + t * 12.0) * k);
                let z = fade(if light { ink } else { rgb(200, 212, 255) }, (t * PI).sin());
                c.text("z", x - 6.0, y - 8.0, 12.0, 16.0, 8.0 + t * 4.0, 1, z, Align::Center);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_start_of_the_computer_begins_with_hello() {
        for pal in [Pal::Often, Pal::Hello] {
            assert_eq!(begins_with(false, true, pal, false), Some(Word::Written));
            assert_eq!(begins_with(false, true, pal, true), Some(Word::Written));
            // Only the island was started again.
            assert_eq!(begins_with(false, false, pal, true), None);
        }
        assert_eq!(begins_with(false, true, Pal::Off, false), None);
        assert_eq!(begins_with(false, true, Pal::Off, true), Some(Word::Hello), "how the day looks has its own switch");
        assert_eq!(begins_with(true, false, Pal::Off, false), Some(Word::Written), "a new version");
    }

    #[test]
    fn it_dresses_for_the_weather() {
        let wear = |now, sky| Wear::of(Weather { now, sky, day: true });
        assert_eq!([28, 29, 41].map(|now| wear(now, Sky::Clear)), [Wear::Usual, Wear::Hot, Wear::Hot]);
        assert_eq!([17, 16, -3].map(|now| wear(now, Sky::Cloudy)), [Wear::Usual, Wear::Cold, Wear::Cold]);
        assert_eq!([wear(10, Sky::Rain), wear(33, Sky::Storm), wear(18, Sky::Snow)], [Wear::Rain, Wear::Rain, Wear::Cold]);
        for l in [Language::English, Language::Arabic] {
            assert!(Wear::Usual.words(20, l).is_none());
            for wear in [Wear::Hot, Wear::Cold, Wear::Rain] {
                assert!(wear.words(7, l).unwrap().0.contains('7'));
            }
        }
    }

    #[test]
    fn nothing_it_wears_is_cut_or_reaches_the_words() {
        crate::gfx::start_for_tests();
        let mut fonts = crate::text::Fonts::new();
        let (w, h) = (110, crate::app::H_NOTICE as i32);
        let mut target = crate::gfx::GdiTarget::new(w, h).unwrap();
        for wear in [Wear::Usual, Wear::Hot, Wear::Cold, Wear::Rain] {
            for mood in [Mood::Sunny, Mood::Happy, Mood::Dreamy, Mood::Sleepy, Mood::Cheeky, Mood::Curious, Mood::Proud, Mood::Loving] {
                let mut seen = [w, h, 0, 0];
                for step in 1..80 {
                    target.clear(w, h);
                    target.set_transform(1.0, 0.0, 0.0);
                    let mut c = target.canvas(&mut fonts, 0.0);
                    draw(&mut c, rgb(20, 20, 24), mood, wear, 14.0 + WIDTH / 2.0, 31.0, step as f32 * 0.09);
                    drop(c);
                    let pixels = unsafe { std::slice::from_raw_parts(target.bits as *const u32, (w * h) as usize) };
                    for (i, _) in pixels.iter().enumerate().filter(|(_, p)| *p >> 24 > 60) {
                        let (x, y) = (i as i32 % w, i as i32 / w);
                        seen = [seen[0].min(x), seen[1].min(y), seen[2].max(x), seen[3].max(y)];
                    }
                }
                println!("{wear:?} {mood:?}: {seen:?}");
                assert!(seen[0] >= 6 && seen[1] >= 1 && seen[2] <= 14 + WIDTH as i32 + 6 && seen[3] <= h - 3, "{wear:?} {mood:?}: {seen:?}");
            }
        }
    }

    #[test]
    fn it_does_not_repeat_the_weather() {
        let (mut b, now) = (Buddy::default(), Instant::now());
        let later = |minutes: u64| now + Duration::from_secs(minutes * 60);
        assert!(b.feels(Wear::Cold, now) && !b.feels(Wear::Usual, now));
        b.felt = Some((Wear::Cold, now));
        assert!(!b.feels(Wear::Cold, later(179)) && b.feels(Wear::Cold, later(180)));
        assert!(!b.feels(Wear::Rain, later(44)) && b.feels(Wear::Rain, later(45)));
    }

    #[test]
    fn it_asks_about_tasks_but_not_too_often() {
        let task = |id, done, at| Task { id, text: "x".into(), done, at };
        let tasks = [task(1, true, None), task(2, false, Some(5000)), task(3, false, None), task(4, false, None)];
        let (mut b, now) = (Buddy::default(), Instant::now());
        let hours = |n: u64| now + Duration::from_secs(n * 3600 + 1);
        let next = |b: &Buddy, at: Instant, time: u64| b.next_task(&tasks, at, time).map(|t| t.id);
        assert_eq!(next(&b, now, 4000), Some(3), "not the one that is done, nor the one with a time ahead");
        assert_eq!(next(&b, now, 5000), Some(2), "its time is over");
        // As `App::ask` does it.
        b.leave(3, now + ASK_SAME);
        b.next_ask = Some(now + ASK_AGAIN);
        assert_eq!(next(&b, now, 4000), None);
        assert_eq!(next(&b, hours(1), 4000), Some(4), "another one after an hour");
        b.leave(4, hours(1) + ASK_SAME);
        b.next_ask = Some(hours(1) + ASK_AGAIN);
        assert_eq!(next(&b, hours(2) + Duration::from_secs(5), 4000), None, "both rest");
        assert_eq!(next(&b, hours(3), 4000), Some(3));
        b.leave(3, hours(9));
        assert_eq!(b.asked.iter().filter(|(id, _)| *id == 3).count(), 1);
    }

    #[test]
    fn the_day_has_four_parts() {
        let parts = [(5, Part::Morning), (11, Part::Morning), (12, Part::Afternoon), (17, Part::Evening), (22, Part::Evening), (23, Part::Night), (0, Part::Night), (4, Part::Night)];
        for (hour, part) in parts {
            assert_eq!(Part::of(hour), part, "{hour}");
        }
    }

    #[test]
    #[ignore = "looks at this computer"]
    fn real_sign_in() {
        let long = system::signed_in().expect("Windows knows when this user has signed in");
        println!("signed in {} minutes ago", long.as_secs() / 60);
        assert!(long < Duration::from_secs(400 * 24 * 3600));
    }

    #[test]
    fn it_knows_who_was_away() {
        const MINUTE: u64 = 60_000;
        let mut b = Buddy::default();
        assert_eq!(b.look(false, 1000 * MINUTE), None, "it has just started");
        for i in 1..=20 {
            assert_eq!(b.look(true, 1000 * MINUTE + i * 1000), None);
        }
        assert_eq!(b.look(false, 1000 * MINUTE + 21_000), Some(20_000));
        assert_eq!(b.look(false, 1000 * MINUTE + 22_000), None, "only once");
        // The computer slept, and nothing was seen before that.
        assert_eq!(b.look(false, 1060 * MINUTE + 22_000), Some(60 * MINUTE));
        // It wakes up, but the screen is still locked.
        assert_eq!(b.look(true, 1120 * MINUTE), None);
        assert!(b.look(false, 1121 * MINUTE).unwrap() > 60 * MINUTE);
        // The clock was set back.
        assert_eq!(b.look(false, 3 * MINUTE), None);
    }
}
