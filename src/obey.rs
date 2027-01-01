// Does what someone has asked the island for. What was meant is found out in
// orders.rs. Every order is answered in a few words on the folded island.

use std::time::{Duration, Instant};

use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::app::{App, Hit, Panel};
use crate::clips;
use crate::mind::{Thought, Trouble};
use crate::orders::{self, Act, Called, Does, Level, Order, Place};
use crate::people;
use crate::programs::Program;
use crate::reach::{self, Goal};
use crate::settings::Language;
use crate::sounds;
use crate::speech;
use crate::system::{self, SoundDevice, SoundKind};
use crate::talk::{Stage, Wanted};
use crate::today;
use crate::util::{truncate_chars, weekday};
use crate::voice;
use crate::web;
use crate::widgets::icon;
use crate::workers::{AudioCmd, ProgramCmd, VoiceCmd};

/// How much "louder" is.
const STEP: f32 = 0.1;
/// The answer to an order is read, so it stays a little longer than others.
const ANSWER: Duration = Duration::from_millis(2600);
/// Longest name in an answer.
const NAME_CHARS: usize = 30;

/// Keep each text with its own command, including when several are dictated.
fn typing_commands(wanted: &[Order]) -> impl Iterator<Item = VoiceCmd> + '_ {
    let mut opens = false;
    wanted.iter().filter_map(move |order| match order {
        Order::Open(_) | Order::Song(_) => {
            opens = true;
            None
        }
        Order::Press(Act { does: Does::Keys(keys), .. }) => Some(VoiceCmd::Keys(keys, std::mem::take(&mut opens))),
        Order::Write(text) if !text.is_empty() => Some(VoiceCmd::Type(text.clone(), std::mem::take(&mut opens))),
        _ => None,
    })
}

impl App {
    /// This was said to the island, or it begins with its name.
    pub fn on_called(&mut self, text: String, way: Wanted, now: Instant) {
        // Without a key it may not have shown yet that it heard its name.
        let waits = self.talk.stage.is_none() && way == Wanted::Name && self.hud.is_none();
        if self.talk.stage != Some(Stage::Writing) && !waits {
            return; // It was stopped.
        }
        let called = match way {
            Wanted::Name => orders::called_later(&text),
            Wanted::Order => orders::called(&text).or(Some(Called { sure: true, rest: &text })),
            Wanted::Text => orders::called(&text),
        };
        let called = called.filter(|_| self.settings.orders);
        self.talk.arabic = speech::is_arabic(&text);
        let mode = called.and_then(|c| orders::mode(c.rest)).and_then(|name| self.modes.named(&name));
        if let Some(index) = mode {
            return self.start_mode(index, now);
        }
        let wanted = called.map_or(Vec::new(), |c| orders::understand_all(c.rest, self.clock_now()));
        match called {
            Some(_) if !wanted.is_empty() => self.obey_all(wanted, now),
            Some(called) if called.sure && called.rest.is_empty() => {
                // Only the name. The command follows.
                self.end_talk();
                self.collapse();
                self.start_talking(Wanted::Order, true, now);
            }
            Some(called) if called.sure && self.talk.thinks => self.think_about(called.rest, now),
            Some(called) if called.sure => self.puzzled(called.rest, now),
            // It only sounded like that, so it is written like everything else. What
            // nobody wanted to write is forgotten.
            _ if way == Wanted::Text => self.workers.voice(VoiceCmd::Type(text, false)),
            _ => self.end_talk(),
        }
        self.next_frame = now;
    }

    /// The model has thought about a sentence that the rules did not know.
    pub fn on_thought(&mut self, number: u32, thought: Result<Thought, Trouble>, now: Instant) {
        let Some(text) = self.thought_about(number) else { return }; // It was stopped.
        match thought {
            Ok(Thought::Orders(orders)) => self.obey_all(orders, now),
            Ok(Thought::Say(answer)) => {
                self.end_talk();
                self.collapse();
                self.say(answer.clone(), now);
                self.remember((text, answer), now);
            }
            Err(_) => self.puzzled(&text, now),
        }
    }

    /// Nobody knows what this means. A question can still be looked up.
    fn puzzled(&mut self, text: &str, now: Instant) {
        self.end_talk();
        self.collapse();
        match orders::question(text) {
            Some(search) => self.obey(search, now),
            None => self.answer(icon::SPEAK, text, self.t("Not understood", "لم أفهم"), false, now),
        }
    }

    pub fn obey_all(&mut self, wanted: Vec<Order>, now: Instant) {
        let typing = wanted.iter().any(|order| matches!(order, Order::Write(text) if !text.is_empty()));
        if !typing || wanted.len() > 1 {
            self.collapse();
        }
        if !typing {
            self.end_talk();
        }
        // Keys and text arrive there one after the other.
        for cmd in typing_commands(&wanted) {
            self.workers.voice(cmd);
        }
        for order in wanted {
            self.obey(order, now);
        }
    }

    /// The time in minutes, and its seconds.
    pub fn clock_now(&self) -> orders::Clock {
        let t = unsafe { GetLocalTime() };
        (t.wHour as u32 * 60 + t.wMinute as u32, t.wSecond as u32)
    }
    /// Show in a few words what came of an order.
    pub fn answer(&mut self, sign: char, name: &str, state: &str, on: bool, now: Instant) {
        self.key_shown = None;
        self.flash(sign, truncate_chars(name, NAME_CHARS), state, on, now);
        if let Some(shown) = &mut self.key_shown {
            shown.until = now + ANSWER;
        }
    }

    /// Say the time, the next prayer or the weather in the language of the question,
    /// which may be the other one than that of the island.
    fn tell_aloud(&mut self, order: &Order) {
        let asked = if self.talk.arabic { Language::Arabic } else { Language::English };
        let shown = std::mem::replace(&mut self.settings.language, asked);
        let at = |(time, period): (String, String)| match asked {
            Language::English => format!("{time} {period}").trim().to_string(),
            Language::Arabic => format!("الساعة {time}"),
        };
        let text = match order {
            Order::Time => Some(at(self.clock_strings())),
            Order::Prayer => self.today.prayers(self.local_today()).map(|times| {
                let next = today::next_prayer(&times, self.local.wHour as i32 * 60 + self.local.wMinute as i32);
                format!("{} {}{}", today::prayer_name(next, asked), asked.t("at ", ""), at(self.clock_at(times[next])))
            }),
            _ => self.weather_here().map(|(_, city, state)| format!("{} {city}: {state}", asked.t("The weather in", "الجو في"))),
        };
        self.settings.language = shown;
        if let Some(text) = text {
            self.say_aloud(text);
        }
    }
    pub fn obey(&mut self, order: Order, now: Instant) {
        match order {
            Order::Open(name) => self.open_by_name(name, false, false, now),
            Order::Song(name) => self.open_by_name(name, true, false, now),
            Order::Press(act) => {
                let name = self.t(act.en, act.ar);
                match act.does {
                    Does::Keys(_) => self.answer(icon::KEYBOARD, name, "", true, now), // They are on their way.
                    Does::Front(how) if system::change_front(how) => self.answer(icon::WINDOW, name, "", true, now),
                    Does::Front(_) => self.answer(icon::WINDOW, self.t("No window", "لا توجد نافذة"), "", false, now),
                    Does::Side if system::side_by_side() => self.answer(icon::WINDOW, name, "", true, now),
                    Does::Side => self.answer(icon::WINDOW, self.t("No second window", "لا توجد نافذة ثانية"), "", false, now),
                    Does::Dock(on) => {
                        if self.settings.dock != on {
                            let mut settings = self.settings;
                            settings.dock = on;
                            self.change_settings(settings);
                        }
                        let state = if on { self.t("Open", "مفتوح") } else { self.t("Closed", "مقفول") };
                        self.answer(icon::APPS, name, state, on, now);
                    }
                    Does::Leave(restart) => {
                        system::leave(Some(restart));
                        self.leaves = Some(now + system::LEAVES_IN);
                        let state = self.t("in a minute. “Stop” cancels", "بعد دقيقة، «وقف» يلغي");
                        self.answer(icon::POWER, name, state, true, now);
                    }
                }
            }
            Order::Pause if self.leaves.take().is_some_and(|at| at > now) => {
                system::leave(None);
                self.answer(icon::POWER, self.t("Stays on", "يبقى يعمل"), "", false, now);
            }
            Order::Close(name) => self.close_by_name(&name, now),
            Order::Write(text) if text.is_empty() => {
                self.answer(icon::KEYBOARD, self.t("Write what?", "أكتب ماذا؟"), self.t("Say the text too", "قل النص أيضًا"), false, now);
            }
            Order::Write(_) => {} // It is on its way.
            Order::Message(name, text) => self.write_to(name, text, now),
            Order::Number(name) => {
                let code = people::code_of(self.today.place.as_ref().map(|p| p.country.as_str()));
                let copied = clips::copied_line(self.hwnd).and_then(|line| people::number(&line, code.as_deref()));
                let Some(number) = copied else {
                    return self.answer(icon::COPIES, self.t("Copy the number first", "انسخ الرقم أولًا"), "", false, now);
                };
                self.answer(icon::ADDED, &name, self.t("Number saved", "حُفظ الرقم"), true, now);
                self.people.retain(|(other, _)| orders::fits(&name, other) < orders::SURE);
                self.people.push((name, number));
                people::save(&self.people);
            }
            Order::Show(Panel::Matches) if !self.settings.football => {
                self.answer(icon::BALL, self.t("Football", "كرة القدم"), self.t("Off", "مغلقة"), false, now);
            }
            Order::Show(panel) => self.open_page(panel),
            Order::Play | Order::Pause => {
                let play = order == Order::Play;
                if !self.media.has_session {
                    return self.answer(icon::NOTE, self.t("Nothing to play", "لا يوجد ما يعمل"), "", false, now);
                }
                if self.media.playing != play {
                    self.activate(Hit::Play);
                }
                let (sign, state) = if play { (icon::PLAY, self.t("Plays", "يعمل")) } else { (icon::PAUSE, self.t("Paused", "متوقف")) };
                let title = self.media.title.clone();
                self.answer(sign, &title, state, play, now);
            }
            Order::Next | Order::Previous => {
                if !self.media.has_session {
                    return self.answer(icon::NOTE, self.t("Nothing to play", "لا يوجد ما يعمل"), "", false, now);
                }
                let next = order == Order::Next;
                self.activate(if next { Hit::Next } else { Hit::Prev });
                let (sign, name) = if next { (icon::NEXT, self.t("Next", "التالي")) } else { (icon::PREV, self.t("Previous", "السابق")) };
                self.answer(sign, name, "", true, now);
            }
            Order::Repeat(on) if self.can_repeat() => {
                self.set_repeat(on);
                let (title, state) = (self.media.title.clone(), if on { self.t("Repeats", "يتكرر") } else { self.t("Once", "مرة واحدة") });
                self.answer(icon::REPEAT, &title, state, on, now);
            }
            Order::Repeat(_) => self.answer(icon::NOTE, self.t("Nothing to repeat", "لا يوجد ما يتكرر"), "", false, now),
            Order::Volume(level) => {
                self.set_volume(wanted(level, self.audio.volume));
                let (volume, muted) = (self.audio.volume, self.audio.muted);
                self.answer(icon::volume(volume, muted), self.t("Volume", "الصوت"), &percent(volume), true, now);
            }
            Order::Mute(mute) => {
                if self.audio.ok {
                    self.audio.muted = mute;
                    self.workers.audio(AudioCmd::Mute(mute));
                }
                let state = if mute { self.t("Off", "مغلق") } else { self.t("On", "مفتوح") };
                self.answer(icon::volume(self.audio.volume, mute), self.t("Sound", "الصوت"), state, !mute, now);
            }
            Order::Light(level) => match self.light {
                Some(light) => {
                    self.set_light(wanted(level, light));
                    let light = percent(self.light.unwrap_or(light));
                    self.answer(icon::SUN, self.t("Brightness", "الإضاءة"), &light, true, now);
                }
                None => self.answer(icon::SUN, self.t("Brightness", "الإضاءة"), self.t("Not on this screen", "لا تدعمها الشاشة"), false, now),
            },
            Order::Mic(on) => match self.mic {
                Some((_, muted)) => {
                    if muted == on {
                        self.activate(Hit::MicMute);
                    }
                    self.tell_mic(!on, now);
                }
                None => self.answer(icon::MIC_OFF, self.t("Microphone", "المايك"), self.t("Not found", "غير موجود"), false, now),
            },
            Order::Output(name) => self.sound_by_name(&name, now),
            Order::Quiet(quiet) => {
                self.set_silent(quiet);
                let (sign, state) = if quiet { (icon::BELL_OFF, self.t("On", "شغّال")) } else { (icon::BELL, self.t("Off", "مغلق")) };
                self.answer(sign, self.t("Do not disturb", "عدم الإزعاج"), state, quiet, now);
            }
            Order::Morning => self.tell_day(if self.talk.arabic { Language::Arabic } else { Language::English }, now),
            Order::Disk => self.show_disk(now),
            Order::Busy => self.answer_busy(now),
            Order::Note(text) => {
                let (state, kept) = match self.add_note(&text) {
                    true => (self.t("Added to the note", "اتضافت للملاحظة"), true),
                    false => (self.t("The note is full", "الملاحظة مليانة"), false),
                };
                self.answer(icon::EDIT, &text, state, kept, now);
            }
            Order::Selected(edit) => self.rework(edit, now),
            Order::Screen(question) => self.look_at_window(question, now),
            Order::Lock => system::lock(),
            Order::Screenshot => voice::take_screenshot(),
            Order::Time => {
                let ((time, period), (y, m, d)) = (self.clock_strings(), self.local_today());
                let date = self.settings.language.date_short(weekday(y, m, d), d, m);
                self.answer(icon::CLOCK, format!("{time} {period}").trim(), &date, true, now);
                self.tell_aloud(&order);
            }
            Order::Weather | Order::Prayer => {
                let found = if order == Order::Prayer { self.prayer_ahead() } else { self.weather_here() };
                match found {
                    Some((sign, name, state)) => {
                        self.answer(sign, &name, &state, true, now);
                        self.tell_aloud(&order);
                    }
                    None => {
                        let state = self.t("on the Today page", "من صفحة اليوم");
                        self.answer(icon::PLACE, self.t("Choose your city", "اختر مدينتك"), state, false, now);
                    }
                }
            }
            Order::Timer(minutes) => {
                self.reset_timer();
                self.set_minutes(minutes);
                self.start_timer(now);
                let long = self.settings.language.minutes(minutes);
                self.answer(icon::STOPWATCH, self.t("Timer", "المؤقت"), &long, true, now);
            }
            Order::TimerOff => {
                self.reset_timer();
                self.answer(icon::STOPWATCH, self.t("Timer", "المؤقت"), self.t("Off", "متوقف"), false, now);
            }
            Order::Remind(seconds, text) => {
                let at = crate::clips::unix_ms() + seconds * 1000;
                let text = if text.is_empty() { self.t("Reminder", "تذكير").to_string() } else { text };
                let when = self.time_at(at);
                if self.add_task(&text, Some(at)) {
                    self.answer(icon::BELL, &text, &when, true, now);
                }
            }
            Order::RemindWhen => {
                let state = self.t("“… in 20 minutes”", "«… بعد 20 دقيقة»");
                self.answer(icon::BELL, self.t("When?", "متى؟"), state, false, now);
            }
            Order::Task(text) => {
                if self.add_task(&text, None) {
                    self.answer(icon::ADDED, &text, self.t("Added", "أُضيفت"), true, now);
                }
            }
            Order::Search(text, place) => {
                let (name, goal) = match place {
                    Place::Here => (self.t("Looks for it", "يبحث عنه"), Goal::Look(text.clone())),
                    Place::Google => ("Google", Goal::Page(reach::google(&text))),
                    Place::YouTube => ("YouTube", Goal::Page(reach::youtube(&text))),
                    Place::Spotify => ("Spotify", Goal::Song(text.clone())),
                };
                self.workers.reach(goal);
                self.answer(icon::SEARCH, &text, name, true, now);
            }
            Order::Channel(name) => {
                self.answer(icon::GLOBE, &name, "YouTube", true, now);
                self.workers.reach(Goal::Channel(name));
            }
        }
        self.next_frame = now;
    }

    /// Open the chat with someone in WhatsApp and write this there. The user sends it.
    fn write_to(&mut self, name: String, text: String, now: Instant) {
        let opens = self.t("Opens", "يفتح");
        let best = self.people.iter().map(|p| (orders::fits(&name, &p.0), p)).max_by_key(|(fit, _)| *fit);
        let best = best.filter(|(fit, _)| *fit >= orders::LIKELY).map(|(_, person)| person.clone());
        let Some((name, number)) = best else {
            // Without a number the chat is found by its name.
            self.answer(icon::SPEAK, &name, opens, true, now);
            return self.workers.reach(Goal::Chat(name, text));
        };
        let state = if text.is_empty() { opens } else { self.t("Press Enter to send", "اضغط Enter للإرسال") };
        let text = if text.is_empty() { String::new() } else { format!("&text={}", web::escaped(&text)) };
        self.workers.reach(Goal::Page(format!("https://web.whatsapp.com/send?phone={number}{text}")));
        self.answer(icon::SPEAK, &name, state, true, now);
    }

    /// What came of something that was to be done in another window.
    pub fn on_reached(&mut self, goal: Goal, done: bool, now: Instant) {
        match goal {
            Goal::Peek if done => self.offer_marks(now),
            Goal::Marked(edit, text) => self.on_marked(edit, text, now),
            Goal::Give(text, true) => self.on_given(text, done, now),
            Goal::Chat(name, text) if done => {
                let state = if text.is_empty() { self.t("Is open", "مفتوحة") } else { self.t("Press Enter to send", "اضغط Enter للإرسال") };
                self.answer(icon::SPEAK, &name, state, true, now);
            }
            // WhatsApp asks who it is for.
            Goal::Chat(name, text) => {
                let text = if text.is_empty() { String::new() } else { format!("send?text={}", web::escaped(&text)) };
                self.workers.reach(Goal::Page(format!("https://web.whatsapp.com/{text}")));
                self.answer(icon::SPEAK, &name, self.t("Choose the chat", "اختر المحادثة"), true, now);
            }
            Goal::Named(name) if done => self.answer(icon::APP, &name, self.t("Opens", "يفتح"), true, now),
            Goal::Named(name) => self.answer(icon::APPS, &name, self.t("Not found", "غير موجود"), false, now),
            Goal::Song(name) if !done => self.obey(Order::Search(name, Place::YouTube), now),
            _ => return,
        }
        self.next_frame = now;
    }

    /// Open what is called like this: an app, or else a website. `looked` tells that
    /// the list of what is installed is new.
    /// A `song` with this name is looked for if there is no such app.
    fn open_by_name(&mut self, said: String, song: bool, looked: bool, now: Instant) {
        let least = if looked && !song { orders::LIKELY } else { orders::SURE };
        let own = self.programs.iter().chain(self.installed.iter().flatten());
        let best = own.map(|p| (orders::fits(&said, &p.name), p)).filter(|(fit, _)| *fit >= least);
        // Of two that fit as well, the shorter name is meant.
        let best: Option<Program> = best.min_by_key(|(fit, p)| (100 - fit, p.name.chars().count())).map(|(_, p)| p.clone());
        let opens = self.t("Opens", "يفتح");
        if let Some(program) = best {
            self.answer(icon::APP, &program.name, opens, true, now);
            self.workers.open_program(program);
        } else if !looked {
            // It may be new, or nothing was looked up yet.
            self.asked = Some((said, song));
            self.workers.programs(ProgramCmd::List);
        } else if let Some((name, address)) = orders::site(&said) {
            self.workers.reach(Goal::Page(address));
            self.answer(icon::GLOBE, &name, opens, true, now);
        } else if song {
            self.obey(Order::Search(said, Place::Spotify), now);
        } else {
            // It may stand somewhere on the screen.
            self.workers.reach(Goal::Named(said));
        }
    }

    /// The list of what is installed is here. Someone may wait for an app.
    pub fn open_asked(&mut self, now: Instant) {
        if let Some((said, song)) = self.asked.take() {
            self.open_by_name(said, song, true, now);
        }
    }

    /// Close the windows of what is called like this, as its own button does.
    fn close_by_name(&mut self, said: &str, now: Instant) {
        let fits: Vec<_> = system::open_windows()
            .into_iter()
            .map(|w| {
                // "Letter - Word" belongs to Word.
                let last = w.title.rsplit(" - ").next().unwrap_or(&w.title).to_string();
                let (program, title) = (orders::fits(said, &w.program), orders::fits(said, &last));
                (program.max(title), if title >= program { last } else { w.program }, w.window)
            })
            .collect();
        let best = fits.iter().map(|(fit, ..)| *fit).max().filter(|fit| *fit >= orders::SURE);
        let Some(best) = best else {
            return self.answer(icon::WINDOW, said, self.t("Not open", "غير مفتوح"), false, now);
        };
        let mut name = String::new();
        for (_, called, window) in fits.into_iter().filter(|(fit, ..)| *fit == best) {
            system::close_window(window);
            name = called;
        }
        self.answer(icon::WINDOW, &name, self.t("Closes", "يُغلق"), true, now);
    }

    /// Let everything sound there.
    fn sound_by_name(&mut self, said: &str, now: Instant) {
        match find_sound(&self.sounds.lists[0], said) {
            Some(index) => {
                let device = self.sounds.lists[0][index].clone();
                self.use_sound(false, index);
                self.answer(sounds::sign(device.kind), &device.name, self.t("Plays here", "الصوت هنا"), true, now);
            }
            None => self.answer(icon::SPEAKERS, said, self.t("Not found", "غير موجود"), false, now),
        }
    }
}

fn wanted(level: Level, now: f32) -> f32 {
    match level {
        Level::To(value) => value,
        Level::Up => now + STEP,
        Level::Down => now - STEP,
    }
    .clamp(0.0, 1.0)
}

fn percent(value: f32) -> String {
    format!("{}%", (value * 100.0).round() as i32)
}

/// The device that is meant. People say what it is, or a part of its name.
fn find_sound(list: &[SoundDevice], said: &str) -> Option<usize> {
    const EARS: [&str; 7] = ["head", "earph", "هيد", "سماعه الراس", "سماعات الراس", "سماعه الودن", "airpod"];
    const SPEAKERS: [&str; 3] = ["speaker", "سبيكر", "سماع"];
    const SCREEN: [&str; 7] = ["screen", "monitor", "tv", "hdmi", "شاشه", "تليفزيون", "تلفزيون"];
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    let of = |kind: SoundKind| list.iter().position(|d| d.kind == kind);
    let named = || {
        let best = list.iter().enumerate().map(|(i, d)| (orders::fits(said, &d.name), i)).max_by_key(|(fit, i)| (*fit, usize::MAX - i));
        best.filter(|(fit, _)| *fit >= orders::LIKELY).map(|(_, i)| i)
    };
    match () {
        _ if has(&EARS) => of(SoundKind::Headphones).or_else(named),
        _ if has(&SCREEN) => of(SoundKind::Screen).or_else(named),
        // "سماعة" is said for both, and whoever has headphones on means those.
        _ if has(&["سماع"]) => of(SoundKind::Headphones).or_else(|| of(SoundKind::Speakers)),
        _ if has(&SPEAKERS) => of(SoundKind::Speakers).or_else(named),
        _ => named(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_write_keeps_its_own_words() {
        let orders = [
            Order::Open("Editor".into()), Order::Write(String::new()),
            Order::Write("أول".into()), Order::Write("second".into()),
        ];
        let mut cmds = typing_commands(&orders);
        assert!(matches!(cmds.next(), Some(VoiceCmd::Type(t, true)) if t == "أول"));
        assert!(matches!(cmds.next(), Some(VoiceCmd::Type(t, false)) if t == "second"));
        assert!(cmds.next().is_none());
    }

    #[test]
    fn the_device_that_is_meant() {
        let device = |name: &str, kind| SoundDevice { id: name.into(), name: name.into(), kind, used: false };
        let list = [
            device("Speakers", SoundKind::Speakers),
            device("Sound Booster", SoundKind::Speakers),
            device("XG27", SoundKind::Screen),
        ];
        for (said, index) in [("speakers", Some(0)), ("السبيكر", Some(0)), ("السماعه", Some(0)), ("الشاشه", Some(2)), ("the tv", Some(2)), ("sound booster", Some(1)), ("ساوند بوستر", Some(1)), ("headphones", None), ("الباب", None)] {
            assert_eq!(find_sound(&list, said), index, "{said}");
        }
        let with = [&list[..], &[device("AirPods", SoundKind::Headphones)]].concat();
        for said in ["headphones", "الهيدفون", "السماعه", "airpods", "سماعه الراس"] {
            assert_eq!(find_sound(&with, said), Some(3), "{said}");
        }
        assert_eq!(find_sound(&[], "speakers"), None);
        assert_eq!((wanted(Level::Up, 0.95), wanted(Level::Down, 0.05), wanted(Level::To(0.4), 0.9)), (1.0, 0.0, 0.4));
    }
}
