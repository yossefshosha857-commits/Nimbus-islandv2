// Writing by voice, as far as the island shows it: its key, what is seen while
// someone speaks, and the files that it needs. Hearing and understanding is in
// voice.rs.

use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::App;
use crate::gfx::Canvas;
use crate::mind::{self, Before};
use crate::settings::{Key, Speaker, VoiceKey};
use crate::speech;
use crate::system;
use crate::voice::{self, Trouble};
use crate::widgets::icon;
use crate::workers::{MindCmd, ProgramCmd, SpeechCmd, VoiceCmd};

/// Whoever holds the key for this long speaks until it is released. After a short
/// press the island listens until the next one.
const HOLD: Duration = Duration::from_millis(350);
/// Longest time that someone speaks at once.
const MOST: Duration = Duration::from_secs(120);
/// For so long the next sentence may belong to what the island has answered.
const BEFORE: Duration = Duration::from_secs(90);

/// Bars that show how loud the voice is, and the room for them.
const LEVELS: usize = 15;
const LEVEL_PITCH: f32 = 5.0;
pub const LEVELS_W: f32 = LEVELS as f32 * LEVEL_PITCH - 2.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Stage {
    Listening,
    /// The words are looked for, and then typed.
    Writing,
}

/// What becomes of the words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wanted {
    /// They are typed, unless they begin with the name of the island.
    Text,
    /// They are a command.
    Order,
    /// The island heard its name without a key. Everything else is not for it.
    Name,
}

/// The program that understands speech, and what it has learned.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Files {
    Missing,
    /// So many percent are here.
    Fetching(u32),
    Ready,
    Failed(Trouble),
}

/// Files that are fetched when someone wants them.
pub struct Download {
    pub files: Files,
    /// Ends the download that is running, and tells it from those before.
    stop: Arc<AtomicBool>,
    turn: u32,
}

impl Download {
    fn new(ready: bool) -> Download {
        Download { files: if ready { Files::Ready } else { Files::Missing }, stop: Arc::default(), turn: 0 }
    }

    /// Its number, and what stops it. None if there is nothing to do.
    fn start(&mut self) -> Option<(u32, Arc<AtomicBool>)> {
        if matches!(self.files, Files::Fetching(_) | Files::Ready) {
            return None;
        }
        (self.turn, self.stop, self.files) = (self.turn + 1, Arc::default(), Files::Fetching(0));
        Some((self.turn, self.stop.clone()))
    }

    pub fn stop(&mut self) {
        if let Files::Fetching(_) = self.files {
            self.stop.store(true, Ordering::Relaxed);
            (self.turn, self.files) = (self.turn + 1, Files::Failed(Trouble::Stopped));
        }
    }

    /// Is this still the one that is running?
    fn told(&mut self, turn: u32, files: Files) -> bool {
        if turn == self.turn {
            self.files = files;
        }
        turn == self.turn
    }

    fn hash(&self, h: &mut impl Hasher) {
        match self.files {
            Files::Missing => 0.hash(h),
            Files::Fetching(percent) => (1, percent).hash(h),
            Files::Ready => 2.hash(h),
            Files::Failed(trouble) => (3, trouble as u32).hash(h),
        }
    }
}

/// What the thread that listens tells.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Heard {
    /// How loud it is at the moment, 0 to 1.
    Level(f32),
    /// The island was called.
    Name,
    /// Nobody speaks any more. Now the words are looked for.
    Enough,
    /// Windows cannot listen for the name.
    NoEar,
    /// The words were typed.
    Done,
    Nothing,
    NoMicrophone,
    Failed,
}

pub struct Talk {
    pub stage: Option<Stage>,
    since: Instant,
    /// The newest one is the last.
    levels: [f32; LEVELS],
    /// When the key went down, until it is released.
    pressed: Option<Instant>,
    /// Its letter is kept from other programs until then.
    kept: bool,
    /// What writing by voice needs, and the model that understands every sentence.
    pub voice: Download,
    pub mind: Download,
    /// What it needs to say its answers aloud, and whether it may do that now.
    pub speech: Download,
    /// What the model needs to see a picture of the screen.
    pub eyes: Download,
    speaks: bool,
    /// The last question was in Arabic.
    pub arabic: bool,
    /// The model may be used now.
    pub thinks: bool,
    /// The sentence that it thinks about, and its number.
    question: Option<String>,
    questions: u32,
    /// What the island has answered, and when.
    before: Option<(Before, Instant)>,
    /// The keys that Windows was asked for, to write and for commands, and whether
    /// they were free.
    key: Key,
    pub key_free: bool,
    order_key: Key,
    pub order_free: bool,
    /// The one that is down.
    down: Key,
    /// The island listens for its name, and whether Windows can do that.
    wakes: bool,
    pub no_ear: bool,
}

impl Talk {
    pub fn new() -> Talk {
        Talk {
            stage: None,
            since: Instant::now(),
            levels: [0.0; LEVELS],
            pressed: None,
            kept: false,
            voice: Download::new(voice::is_ready()),
            mind: Download::new(mind::is_ready()),
            speech: Download::new(speech::is_ready()),
            eyes: Download::new(mind::has_eyes()),
            speaks: false,
            arabic: false,
            thinks: false,
            question: None,
            questions: 0,
            before: None,
            key: Key::default(),
            key_free: true,
            order_key: Key::default(),
            order_free: true,
            down: Key::default(),
            wakes: false,
            no_ear: false,
        }
    }

    /// The key is down, so its end must not be missed.
    pub fn is_held(&self) -> bool {
        self.pressed.is_some() || self.kept
    }

    /// The number of the answer that someone waits for.
    pub fn waits_for(&self) -> Option<u32> {
        self.question.is_some().then_some(self.questions)
    }

    /// How long it listens, or looks for the words.
    pub fn passed(&self, now: Instant) -> f32 {
        now.duration_since(self.since).as_secs_f32()
    }

    /// When someone has spoken for too long.
    pub fn end(&self) -> Option<Instant> {
        (self.stage == Some(Stage::Listening)).then(|| self.since + MOST)
    }

    /// What the island shows of it, for `ui::scene_key`.
    pub fn hash(&self, now: Instant, h: &mut impl Hasher) {
        self.levels.map(f32::to_bits).hash(h);
        if self.stage == Some(Stage::Writing) {
            (now.duration_since(self.since).as_millis() / 30).hash(h);
        }
    }
}

/// What the settings show of it.
pub fn hash_files(talk: &Talk, h: &mut impl Hasher) {
    (talk.key_free, talk.order_free, talk.no_ear).hash(h);
    talk.voice.hash(h);
    talk.mind.hash(h);
    talk.speech.hash(h);
    talk.eyes.hash(h);
}

impl App {
    /// Ask Windows for the keys. A game in front keeps all of its own.
    pub fn update_voice_key(&mut self, game: bool) {
        let off = game || self.talk.voice.files != Files::Ready;
        let key = if off { Key::default() } else { self.settings.voice.key() };
        // While a key is chosen, this one can be chosen again.
        let off = off || !self.settings.orders || self.is_catching();
        let order_key = if off { Key::default() } else { self.settings.order_key };
        if key != self.talk.key {
            self.talk.key = key;
            self.talk.key_free = system::listen_for_voice(self.hwnd, system::VOICE_ID, key);
            self.next_frame = Instant::now();
        }
        if order_key != self.talk.order_key {
            self.talk.order_key = order_key;
            self.talk.order_free = system::listen_for_voice(self.hwnd, system::ORDER_ID, order_key);
            self.next_frame = Instant::now();
        }
    }

    /// The program that had a key may be gone.
    pub fn retry_voice_key(&mut self) {
        let t = &mut self.talk;
        let keys = [(&mut t.key_free, system::VOICE_ID, t.key), (&mut t.order_free, system::ORDER_ID, t.order_key)];
        for (free, id, key) in keys {
            if !*free && system::listen_for_voice(self.hwnd, id, key) {
                *free = true;
                self.next_frame = Instant::now();
            }
        }
    }

    /// Listen for the name or stop that. The microphone is closed in games, and when
    /// it is switched off.
    pub fn watch_wake(&mut self) {
        let s = &self.settings;
        let game = self.hud.is_some() || self.mic_in_game;
        let quiet = game || self.mic.is_none_or(|(_, muted)| muted);
        let wakes = s.wake && s.orders && !quiet && self.talk.voice.files == Files::Ready;
        // A game needs the memory itself.
        let thinks = s.mind && s.orders && !game && self.talk.mind.files == Files::Ready;
        let speaks = s.speaker != Speaker::Off && s.orders && !game && self.talk.speech.files == Files::Ready;
        if speaks != self.talk.speaks {
            self.talk.speaks = speaks;
            if !speaks {
                self.workers.speech(SpeechCmd::Rest);
            }
        }
        if wakes != self.talk.wakes {
            self.talk.wakes = wakes;
            self.workers.voice(VoiceCmd::Wake(wakes));
        }
        if thinks != self.talk.thinks {
            self.talk.thinks = thinks;
            if !thinks {
                self.workers.mind(MindCmd::Rest);
            }
        }
    }

    /// Say an answer that is also shown.
    pub fn say_aloud(&mut self, text: String) {
        if self.talk.speaks {
            // "35" is an answer in the language of the question.
            let arabic = speech::is_arabic(&text) || (self.talk.arabic && !text.chars().any(char::is_alphabetic));
            self.workers.speech(SpeechCmd::Say(text, arabic, self.settings.speaker));
        }
    }

    /// Let the model find out what was meant. The island goes on looking busy.
    pub fn think_about(&mut self, text: &str, now: Instant) {
        let number = self.wait_for_answer(text, now);
        let before = self.talk.before.take().filter(|(_, at)| now < *at + BEFORE).map(|(before, _)| before);
        self.workers.mind(MindCmd::Think(number, text.to_string(), self.clock_now(), before));
    }

    /// The island looks busy until the answer with this number is there.
    pub fn wait_for_answer(&mut self, text: &str, now: Instant) -> u32 {
        self.talk.questions += 1;
        self.talk.question = Some(text.to_string());
        if self.talk.stage != Some(Stage::Writing) {
            (self.talk.stage, self.talk.since) = (Some(Stage::Writing), now);
        }
        self.next_frame = now;
        self.talk.questions
    }

    /// The sentence with this number, if someone still waits for an answer.
    pub fn thought_about(&mut self, number: u32) -> Option<String> {
        self.talk.question.take_if(|_| number == self.talk.questions)
    }

    /// The next sentence may be about this answer.
    pub fn remember(&mut self, before: Before, now: Instant) {
        self.talk.before = Some((before, now));
    }

    /// One of the keys went down.
    pub fn on_voice_key(&mut self, wanted: Wanted) {
        let now = Instant::now();
        if self.hud.is_some() || self.talk.voice.files != Files::Ready {
            return;
        }
        let key = if wanted == Wanted::Text { self.talk.key } else { self.talk.order_key };
        self.talk.down = key;
        if key.held & Key::ALT != 0 {
            voice::calm_alt();
        }
        if key.held != 0 {
            // Whoever releases Alt first would write the letter.
            self.talk.kept = system::keep_letter(self.hwnd, key.key, true);
        }
        match self.talk.stage {
            None => self.start_talking(wanted, false, now),
            Some(Stage::Listening) => self.finish_talking(now),
            // Whoever does not want to wait says something else.
            Some(Stage::Writing) if self.talk.question.is_some() => self.start_talking(wanted, false, now),
            Some(Stage::Writing) => {}
        }
        self.next_cursor = now;
    }

    /// Look whether the key was released.
    pub fn watch_voice_key(&mut self, now: Instant) {
        if !self.talk.is_held() || voice::is_held(self.talk.down) {
            return;
        }
        if std::mem::take(&mut self.talk.kept) {
            system::keep_letter(self.hwnd, self.talk.down.key, false);
        }
        let held = self.talk.pressed.take().is_some_and(|at| now >= at + HOLD);
        if held && self.talk.stage == Some(Stage::Listening) {
            self.finish_talking(now);
        }
    }

    /// Listen until the key is released or pressed again, or `alone` until nobody
    /// speaks any more.
    pub fn start_talking(&mut self, wanted: Wanted, alone: bool, now: Instant) {
        let trouble = match self.mic {
            None => Some(self.t("Not found", "غير موجود")),
            Some((_, true)) => Some(self.t("Off", "مغلق")),
            Some(_) => None,
        };
        if self.expanded && !(self.focused && (self.searching || self.drafts())) {
            // The words go to the window from before.
            self.collapse();
        }
        if let Some(trouble) = trouble {
            return self.flash(icon::MIC_OFF, self.t("Microphone", "المايك").to_string(), trouble, false, now);
        }
        if self.talk.speaks {
            // Writing by voice needs no answer.
            self.workers.speech(if wanted == Wanted::Order { SpeechCmd::Wake } else { SpeechCmd::Hush });
        }
        self.workers.voice(VoiceCmd::Listen(wanted, alone));
        self.talk.question = None;
        if self.talk.thinks && wanted == Wanted::Order {
            self.workers.mind(MindCmd::Wake);
        }
        if self.settings.orders && self.installed.is_none() {
            // Someone may ask for an app.
            self.workers.programs(ProgramCmd::List);
        }
        (self.talk.stage, self.talk.since, self.talk.pressed) = (Some(Stage::Listening), now, (!alone).then_some(now));
        self.talk.levels = [0.0; LEVELS];
        self.hud_t = 0.0;
        (self.key_shown, self.level_until) = (None, None);
        self.next_frame = now;
    }

    pub fn finish_talking(&mut self, now: Instant) {
        self.workers.voice(VoiceCmd::Write);
        (self.talk.stage, self.talk.since, self.talk.pressed) = (Some(Stage::Writing), now, None);
        self.next_frame = now;
    }

    /// Nobody speaks any more, and nothing is typed.
    pub fn end_talk(&mut self) {
        (self.talk.stage, self.talk.pressed, self.talk.question) = (None, None, None);
        self.next_frame = Instant::now();
    }

    /// Forget what was said, and give the memory back.
    pub fn stop_talking(&mut self) {
        (self.talk.stage, self.talk.pressed, self.talk.question) = (None, None, None);
        self.workers.voice(VoiceCmd::Rest);
        self.next_frame = Instant::now();
    }

    pub fn on_heard(&mut self, heard: Heard, now: Instant) {
        match heard {
            Heard::NoEar => {
                self.talk.no_ear = true;
                self.next_frame = now;
            }
            Heard::Name if self.talk.stage.is_none() && self.talk.wakes => {
                (self.talk.stage, self.talk.since) = (Some(Stage::Writing), now);
                self.talk.levels = [0.0; LEVELS];
                (self.key_shown, self.level_until) = (None, None);
                self.next_frame = now;
                if self.talk.thinks {
                    self.workers.mind(MindCmd::Wake);
                }
                if self.talk.speaks {
                    self.workers.speech(SpeechCmd::Wake);
                }
            }
            _ => {}
        }
        if self.talk.stage.is_none() {
            return; // Sent just before it was stopped.
        }
        let name = self.t("Voice", "الصوت").to_string();
        let trouble = match heard {
            Heard::Level(level) => {
                if self.talk.stage == Some(Stage::Listening) {
                    self.talk.levels.rotate_left(1);
                    self.talk.levels[LEVELS - 1] = level;
                }
                return;
            }
            Heard::Enough => {
                (self.talk.stage, self.talk.since) = (Some(Stage::Writing), now);
                return;
            }
            Heard::Name | Heard::NoEar => return,
            Heard::Done => None,
            Heard::Nothing => Some(self.t("Nothing heard", "لم أسمع شيئًا")),
            Heard::NoMicrophone => Some(self.t("No microphone", "لا يوجد مايك")),
            Heard::Failed => Some(self.t("Did not work", "لم تنجح")),
        };
        (self.talk.stage, self.talk.pressed) = (None, None);
        if let Some(trouble) = trouble {
            self.flash(icon::MIC_OFF, name, trouble, false, now);
        }
    }

    // ------------------------------------------------------------------
    // The files
    // ------------------------------------------------------------------

    pub fn fetch_voice(&mut self) {
        if let Some((turn, stop)) = self.talk.voice.start() {
            self.workers.fetch_voice(turn, stop);
        }
    }

    pub fn fetch_mind(&mut self) {
        if let Some((turn, stop)) = self.talk.mind.start() {
            self.workers.fetch_mind(turn, stop);
        }
    }

    pub fn fetch_speech(&mut self) {
        if let Some((turn, stop)) = self.talk.speech.start() {
            self.workers.fetch_speech(turn, stop);
        }
    }

    pub fn fetch_eyes(&mut self) {
        if let Some((turn, stop)) = self.talk.eyes.start() {
            self.workers.fetch_eyes(turn, stop);
        }
    }

    pub fn on_eyes_files(&mut self, turn: u32, files: Files, now: Instant) {
        if !self.talk.eyes.told(turn, files) {
            return; // That one was stopped.
        }
        match files {
            Files::Ready => {
                let title = self.t("The island sees your screen now", "الجزيرة أصبحت ترى شاشتك");
                let body = self.t("Ask “What is on my screen?”", "اسأل «إيه اللي على شاشتي؟»").to_string();
                self.tell_own(title, body, icon::PICTURE, now);
            }
            Files::Failed(_) => self.tell_unfinished(now),
            Files::Missing | Files::Fetching(_) => {}
        }
    }

    pub fn on_speech_files(&mut self, turn: u32, files: Files, now: Instant) {
        if !self.talk.speech.told(turn, files) {
            return; // That one was stopped.
        }
        match files {
            Files::Ready => {
                self.watch_wake();
                // It introduces itself, which also gets the graphics card ready.
                let hello = self.t("Hello, now I can talk to you.", "أهلا بيك، دلوقتي بقيت أقدر أتكلم معاك.");
                self.say_aloud(hello.to_string());
                let title = self.t("The island can talk now", "الجزيرة أصبحت تتكلم");
                self.tell_own(title, self.t("Ask it something", "اسألها عن شيء").to_string(), icon::SPEAK, now);
            }
            Files::Failed(_) => self.tell_unfinished(now),
            Files::Missing | Files::Fetching(_) => {}
        }
    }

    fn tell_unfinished(&mut self, now: Instant) {
        let title = self.t("The download is not complete", "لم يكتمل التحميل");
        let body = self.t("Open the settings to go on", "افتح الإعدادات للمتابعة").to_string();
        self.tell_own(title, body, icon::DOWNLOAD, now);
    }

    pub fn on_mind_files(&mut self, turn: u32, files: Files, now: Instant) {
        if !self.talk.mind.told(turn, files) {
            return; // That one was stopped.
        }
        match files {
            Files::Ready => {
                self.watch_wake();
                if self.talk.thinks {
                    // The graphics card needs longer for the first time.
                    self.workers.mind(MindCmd::Wake);
                }
                let title = self.t("The island understands you now", "الجزيرة أصبحت تفهمك");
                let body = self.t("Say it the way you like", "قلها كما تحب").to_string();
                self.tell_own(title, body, icon::SPEAK, now);
            }
            Files::Failed(_) => {
                let title = self.t("The download is not complete", "لم يكتمل التحميل");
                let body = self.t("Open the settings to go on", "افتح الإعدادات للمتابعة").to_string();
                self.tell_own(title, body, icon::DOWNLOAD, now);
            }
            Files::Missing | Files::Fetching(_) => {}
        }
    }

    pub fn on_voice_files(&mut self, turn: u32, files: Files, now: Instant) {
        if !self.talk.voice.told(turn, files) {
            return; // That one was stopped.
        }
        match files {
            Files::Ready => {
                self.update_voice_key(false);
                let key = self.settings.voice;
                let body = match key {
                    VoiceKey::Off => self.t("Choose its key in the settings", "اختر مفتاحها من الإعدادات").to_string(),
                    _ => {
                        let key = crate::settings::Pick::Voice.names(self.settings.language)[key as usize];
                        format!("{} \u{200E}{key}\u{200E}", self.t("Speak while you hold", "تحدّث وأنت تضغط على"))
                    }
                };
                self.tell_own(self.t("Voice typing is ready", "الكتابة بالصوت جاهزة"), body, icon::MIC, now);
            }
            Files::Failed(_) => {
                let title = self.t("Voice typing was not downloaded", "لم يكتمل تحميل الكتابة بالصوت");
                let body = self.t("Open the settings to go on", "افتح الإعدادات للمتابعة").to_string();
                self.tell_own(title, body, icon::DOWNLOAD, now);
            }
            Files::Missing | Files::Fetching(_) => {}
        }
    }
}

/// The bars of the voice. While the words are looked for, a wave runs through them.
pub fn draw_levels(app: &App, c: &mut Canvas, x: f32, cy: f32, now: Instant) {
    let p = app.palette;
    let writing = app.talk.stage == Some(Stage::Writing);
    let passed = app.talk.passed(now);
    for (i, level) in app.talk.levels.into_iter().enumerate() {
        let wave = ((passed * 7.0 - i as f32 * 0.55).sin() * 0.5 + 0.5).powi(3);
        // Even in silence the bars move a little, so they show that the island listens.
        let quiet = ((passed * 3.5 - i as f32 * 0.4).sin() * 0.5 + 0.5) * 0.09;
        let level = if writing { wave * 0.42 } else { level.max(quiet) };
        let h = 3.0 + level.clamp(0.0, 1.0) * 14.0;
        let color = if writing { p.text2 } else { p.accent };
        c.fill_round(x + i as f32 * LEVEL_PITCH, cy - h / 2.0, 2.5, h, 1.25, color);
    }
}
