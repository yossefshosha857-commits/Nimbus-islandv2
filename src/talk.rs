// Writing by voice, as far as the island shows it: its key, what is seen while
// someone speaks, and the files that it needs. Hearing and understanding is in
// voice.rs.

use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::App;
use crate::gfx::Canvas;
use crate::settings::VoiceKey;
use crate::system;
use crate::voice::{self, Trouble};
use crate::widgets::icon;
use crate::workers::VoiceCmd;

/// Whoever holds the key for this long speaks until it is released. After a short
/// press the island listens until the next one.
const HOLD: Duration = Duration::from_millis(350);
/// Longest time that someone speaks at once.
const MOST: Duration = Duration::from_secs(120);

/// Bars that show how loud the voice is, and the room for them.
const LEVELS: usize = 13;
const LEVEL_PITCH: f32 = 5.0;
pub const LEVELS_W: f32 = LEVELS as f32 * LEVEL_PITCH - 2.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Stage {
    Listening,
    /// The words are looked for, and then typed.
    Writing,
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

/// What the thread that listens tells.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Heard {
    /// How loud it is at the moment, 0 to 1.
    Level(f32),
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
    pub files: Files,
    /// Ends the download that is running, and tells it from those before.
    stop: Arc<AtomicBool>,
    turn: u32,
    /// The key that Windows was asked for, and whether it was free.
    key: VoiceKey,
    pub key_free: bool,
}

impl Talk {
    pub fn new() -> Talk {
        Talk {
            stage: None,
            since: Instant::now(),
            levels: [0.0; LEVELS],
            pressed: None,
            kept: false,
            files: if voice::is_ready() { Files::Ready } else { Files::Missing },
            stop: Arc::default(),
            turn: 0,
            key: VoiceKey::Off,
            key_free: true,
        }
    }

    /// The key is down, so its end must not be missed.
    pub fn is_held(&self) -> bool {
        self.pressed.is_some() || self.kept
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
    talk.key_free.hash(h);
    match talk.files {
        Files::Missing => 0.hash(h),
        Files::Fetching(percent) => (1, percent).hash(h),
        Files::Ready => 2.hash(h),
        Files::Failed(trouble) => (3, trouble as u32).hash(h),
    }
}

impl App {
    /// Ask Windows for the key. A game in front keeps all of its keys.
    pub fn update_voice_key(&mut self, game: bool) {
        let wanted = if game || self.talk.files != Files::Ready { VoiceKey::Off } else { self.settings.voice };
        if wanted != self.talk.key {
            self.talk.key = wanted;
            self.talk.key_free = system::listen_for_voice(self.hwnd, wanted);
            self.next_frame = Instant::now();
        }
    }

    /// The program that had the key may be gone.
    pub fn retry_voice_key(&mut self) {
        if !self.talk.key_free && system::listen_for_voice(self.hwnd, self.talk.key) {
            self.talk.key_free = true;
            self.next_frame = Instant::now();
        }
    }

    /// The key went down.
    pub fn on_voice_key(&mut self) {
        let now = Instant::now();
        if self.hud.is_some() || self.talk.files != Files::Ready {
            return;
        }
        if self.talk.key == VoiceKey::AltW {
            voice::calm_alt();
            // Whoever releases Alt first would write a W.
            self.talk.kept = system::keep_letter(self.hwnd, true);
        }
        match self.talk.stage {
            None => self.start_talking(now),
            Some(Stage::Listening) => self.finish_talking(now),
            Some(Stage::Writing) => {}
        }
        self.next_cursor = now;
    }

    /// Look whether the key was released.
    pub fn watch_voice_key(&mut self, now: Instant) {
        if !self.talk.is_held() || voice::is_held(self.talk.key) {
            return;
        }
        if std::mem::take(&mut self.talk.kept) {
            system::keep_letter(self.hwnd, false);
        }
        let held = self.talk.pressed.take().is_some_and(|at| now >= at + HOLD);
        if held && self.talk.stage == Some(Stage::Listening) {
            self.finish_talking(now);
        }
    }

    fn start_talking(&mut self, now: Instant) {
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
        self.workers.voice(VoiceCmd::Listen);
        (self.talk.stage, self.talk.since, self.talk.pressed) = (Some(Stage::Listening), now, Some(now));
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

    /// Forget what was said, and give the memory back.
    pub fn stop_talking(&mut self) {
        (self.talk.stage, self.talk.pressed) = (None, None);
        self.workers.voice(VoiceCmd::Rest);
        self.next_frame = Instant::now();
    }

    pub fn on_heard(&mut self, heard: Heard, now: Instant) {
        if self.talk.stage.is_none() {
            return; // Sent just before it was stopped.
        }
        let name = self.t("Voice typing", "الكتابة بالصوت").to_string();
        let trouble = match heard {
            Heard::Level(level) => {
                if self.talk.stage == Some(Stage::Listening) {
                    self.talk.levels.rotate_left(1);
                    self.talk.levels[LEVELS - 1] = level;
                }
                return;
            }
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
        if matches!(self.talk.files, Files::Fetching(_) | Files::Ready) {
            return;
        }
        self.talk.turn += 1;
        self.talk.stop = Arc::default();
        self.talk.files = Files::Fetching(0);
        self.workers.fetch_voice(self.talk.turn, self.talk.stop.clone());
    }

    pub fn stop_fetching(&mut self) {
        if let Files::Fetching(_) = self.talk.files {
            self.talk.stop.store(true, Ordering::Relaxed);
            self.talk.turn += 1;
            self.talk.files = Files::Failed(Trouble::Stopped);
        }
    }

    pub fn on_voice_files(&mut self, turn: u32, files: Files, now: Instant) {
        if turn != self.talk.turn {
            return; // That one was stopped.
        }
        self.talk.files = files;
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
    let passed = now.duration_since(app.talk.since).as_secs_f32();
    for (i, level) in app.talk.levels.into_iter().enumerate() {
        let wave = ((passed * 7.0 - i as f32 * 0.55).sin() * 0.5 + 0.5).powi(3);
        let level = if writing { wave * 0.42 } else { level };
        let h = 3.0 + level.clamp(0.0, 1.0) * 14.0;
        let color = if writing { p.text2 } else { p.accent };
        c.fill_round(x + i as f32 * LEVEL_PITCH, cy - h / 2.0, 2.5, h, 1.25, color);
    }
}
