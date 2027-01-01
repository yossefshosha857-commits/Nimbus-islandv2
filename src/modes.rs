// Modes: several commands with one name, such as "gaming". The user writes them on the
// page with the timer, and starts them there or by saying the name.

use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::Instant;

use crate::app::{App, Hit};
use crate::gfx::{Align, Canvas};
use crate::orders::{self, Clock, Order};
use crate::pages::{field, row_button, Field, FIELD_H};
use crate::settings::{settings_path, Language};
use crate::speech;
use crate::widgets::{add_hit, icon, MARGIN};

/// All of them are on the page at once.
const MOST: usize = 6;
/// Longest text of a mode with its name.
const CHARS: usize = 240;
/// Distance between two modes, and the height of one.
const PITCH: f32 = 42.0;
const ROW: f32 = 38.0;

#[derive(Clone, PartialEq, Debug, Hash)]
pub struct Mode {
    pub name: String,
    /// The commands, as someone would say them.
    pub does: String,
}

#[derive(Default)]
pub struct Modes {
    pub list: Vec<Mode>,
    /// A new one, while it is written: "name: commands".
    pub draft: String,
    /// The keyboard writes there, and does not start the timer.
    pub writes: bool,
}

fn path() -> PathBuf {
    settings_path().with_file_name("modes.txt")
}

fn parse(text: &str) -> Vec<Mode> {
    let modes = text.trim_start_matches('\u{FEFF}').lines().filter_map(|line| line.split_once('\t'));
    let modes = modes.map(|(name, does)| Mode { name: name.trim().into(), does: does.trim().into() });
    modes.filter(|m| !m.name.is_empty() && !m.does.is_empty()).take(MOST).collect()
}

/// Something to begin with.
fn usual(l: Language) -> Vec<Mode> {
    parse(l.t(
        "Gaming\topen Discord, switch the sound to the headphones, turn off notifications\n\
         Study\tpause the song, turn off notifications, set a timer for 25 minutes\n\
         Normal\tturn on notifications, stop the timer",
        "اللعب\tافتح ديسكورد، حوّل الصوت للسماعة، اقفل الإشعارات\n\
         المذاكرة\tوقف الأغنية، اقفل الإشعارات، شغّل التايمر 25 دقيقة\n\
         العادي\tشغّل الإشعارات، وقف التايمر",
    ))
}

/// "Gaming" answers to "اللعب" too, whatever language the island is shown in.
fn in_other_language(name: &str) -> Option<String> {
    let (en, ar) = (usual(Language::English), usual(Language::Arabic));
    en.into_iter().zip(ar).find_map(|(en, ar)| match name {
        _ if name == en.name => Some(ar.name),
        _ if name == ar.name => Some(en.name),
        _ => None,
    })
}

/// What is to be done, and the first part of the text that nobody understands.
fn orders_of(does: &str, clock: Clock) -> (Vec<Order>, Option<&str>) {
    let (mut all, mut unclear) = (Vec::new(), None);
    for part in does.split([',', '،', ';', '؛', '+']).map(str::trim).filter(|part| !part.is_empty()) {
        match orders::understand_all(part, clock) {
            wanted if wanted.is_empty() => unclear = unclear.or(Some(part)),
            wanted => all.extend(wanted),
        }
    }
    (all, unclear)
}

/// "Gaming: open Discord" with the name and the commands.
fn split(draft: &str) -> Option<Mode> {
    let (name, does) = draft.split_once(':')?;
    let whole = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(Mode { name: whole(name), does: whole(does) }).filter(|m| !m.name.is_empty() && !m.does.is_empty())
}

impl Modes {
    pub fn load(l: Language) -> Modes {
        let list = std::fs::read_to_string(path()).map_or_else(|_| usual(l), |text| parse(&text));
        Modes { list, ..Modes::default() }
    }

    fn save(&self) {
        let path = path();
        let _ = crate::util::save_file(&path, self.list.iter().map(|m| format!("{}\t{}\n", m.name, m.does)).collect::<String>());
    }

    /// The one that is called like this.
    pub fn named(&self, said: &str) -> Option<usize> {
        let fit = |m: &Mode| orders::fits(said, &m.name).max(in_other_language(&m.name).map_or(0, |name| orders::fits(said, &name)));
        let fits = self.list.iter().enumerate().map(|(i, m)| (fit(m), usize::MAX - i));
        fits.max().filter(|(fit, _)| *fit >= orders::SURE).map(|(_, i)| usize::MAX - i)
    }

    /// A mode with the same name takes the place of the old one.
    fn put(&mut self, mode: Mode) {
        match self.list.iter().position(|m| m.name == mode.name) {
            Some(index) => self.list[index] = mode,
            None if self.list.len() < MOST => self.list.push(mode),
            None => return,
        }
        self.save();
    }
}

impl App {
    pub fn write_mode(&mut self, text: String) {
        self.modes.draft = text.trim_start().chars().take(CHARS).collect();
        self.next_frame = Instant::now();
    }

    pub fn finish_mode(&mut self) {
        match split(&self.modes.draft) {
            Some(mode) => {
                self.modes.put(mode);
                self.modes.draft.clear();
            }
            // Only the name so far. The commands follow.
            None if !self.modes.draft.is_empty() && !self.modes.draft.contains(':') => self.modes.draft.push_str(": "),
            None => {}
        }
        self.next_frame = Instant::now();
    }

    pub fn edit_mode(&mut self, index: usize) {
        if let Some(mode) = self.modes.list.get(index) {
            self.modes.draft = format!("{}: {}", mode.name, mode.does);
            self.modes.writes = true;
            self.take_keyboard();
        }
    }

    pub fn delete_mode(&mut self, index: usize) {
        if index < self.modes.list.len() {
            self.modes.list.remove(index);
            self.modes.save();
        }
    }

    pub fn start_mode(&mut self, index: usize, now: Instant) {
        let Some(mode) = self.modes.list.get(index).cloned() else { return };
        let (wanted, _) = orders_of(&mode.does, self.clock_now());
        self.talk.arabic = speech::is_arabic(&mode.name);
        let any = !wanted.is_empty();
        self.obey_all(wanted, now);
        let state = if any { self.t("Is on", "شغّال") } else { self.t("Not understood", "لم أفهم") };
        self.answer(icon::STAR, &mode.name, state, any, now);
    }
}

pub fn hash(app: &App, h: &mut impl Hasher) {
    (&app.modes.list, &app.modes.draft, app.modes.writes).hash(h);
}

pub fn height(app: &App) -> f32 {
    let room = app.modes.list.len() < MOST || !app.modes.draft.is_empty();
    app.modes.list.len() as f32 * PITCH + if room { FIELD_H + 4.0 } else { 0.0 }
}

/// All modes from `top` on, and the field for another one.
pub fn draw(app: &mut App, c: &mut Canvas, now: Instant, top: f32) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    let clock = app.clock_now();
    for (i, mode) in app.modes.list.clone().into_iter().enumerate() {
        let y = top + i as f32 * PITCH;
        let (hit, edit, delete) = (Hit::Mode(i), Hit::ModeEdit(i), Hit::ModeDelete(i));
        let on = app.hover_hit.is_some_and(|h| h == hit || h == edit || h == delete);
        c.fill_round(MARGIN, y, inner, ROW, 12.0, if on { p.control } else { p.card });
        c.fill_circle(MARGIN + 22.0, y + ROW / 2.0, 11.0, if on { p.accent } else { p.control });
        c.icon(icon::PLAY, MARGIN + 22.5, y + ROW / 2.0, 9.0, if on { p.on_accent } else { p.accent });
        let (x, w) = (MARGIN + 43.0, inner - 55.0 - if on { 52.0 } else { 0.0 });
        let about = match orders_of(&mode.does, clock).1 {
            Some(part) => format!("{} {part}", l.t("Not understood:", "لم أفهم:")),
            None => mode.does,
        };
        c.text(&mode.name, x, y + 1.5, w, 19.0, 13.0, 1, p.text, Align::Left);
        c.text(&about, x, y + 18.5, w, 16.0, 11.0, 0, p.text2, Align::Left);
        add_hit(app, hit, MARGIN, y, inner, ROW);
        if on {
            row_button(app, c, edit, icon::EDIT, p.text2, page_w - MARGIN - 44.0, y + ROW / 2.0, y, y + ROW);
            row_button(app, c, delete, icon::TRASH, p.text2, page_w - MARGIN - 18.0, y + ROW / 2.0, y, y + ROW);
        }
    }
    if height(app) > app.modes.list.len() as f32 * PITCH {
        let y = top + app.modes.list.len() as f32 * PITCH;
        let text = app.modes.draft.clone();
        let end = (!text.is_empty()).then_some((Hit::DraftDone, icon::ADDED));
        let hint = l.t("New mode: open Discord, volume 40", "وضع جديد: افتح ديسكورد، الصوت 40");
        field(app, c, now, Field { x: MARGIN, y, w: inner, h: FIELD_H, sign: icon::ADD, hint, text: &text, hit: Hit::Draft, end, active: true });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Panel;
    use crate::orders::{Act, Does};

    #[test]
    fn every_part_of_the_first_modes_is_understood() {
        for l in [Language::English, Language::Arabic] {
            let modes = Modes { list: usual(l), ..Modes::default() };
            assert_eq!(modes.list.len(), 3);
            for mode in &modes.list {
                let (wanted, unclear) = orders_of(&mode.does, (600, 0));
                assert_eq!(unclear, None, "{mode:?}");
                assert_eq!(wanted.len(), mode.does.split([',', '،']).count(), "{wanted:?}");
                assert!(wanted.iter().any(|order| matches!(order, Order::Quiet(_))), "{wanted:?}");
            }
            let text: String = modes.list.iter().map(|m| format!("{}\t{}\n", m.name, m.does)).collect();
            assert_eq!(parse(&text), modes.list);
        }
    }

    #[test]
    fn a_mode_is_found_by_its_name() {
        let ways = [["وضع اللعب", "شغل وضع المذاكرة", "خش على الوضع العادي"], ["gaming mode", "start study mode", "switch to normal mode"]];
        for l in [Language::Arabic, Language::English] {
            let modes = Modes { list: usual(l), ..Modes::default() };
            for (i, said) in ways.iter().flat_map(|way| way.iter().enumerate()) {
                let name = orders::mode(said).unwrap_or_else(|| panic!("{said}"));
                assert_eq!(modes.named(&name), Some(i), "{said}: {name}");
            }
            assert_eq!(modes.named("الطيران"), None);
        }
        assert_eq!(orders::mode("افتح ديسكورد"), None);
    }

    #[test]
    fn it_is_written_as_a_name_and_its_commands() {
        let mode = split(" النوم :  وطي الإضاءة،  اقفل الصوت ").unwrap();
        assert_eq!((mode.name.as_str(), mode.does.as_str()), ("النوم", "وطي الإضاءة، اقفل الصوت"));
        assert_eq!((split("النوم"), split("النوم:"), split(": x")), (None, None, None));
        let (wanted, unclear) = orders_of("open the calendar; زغزغ القطة, close window", (600, 0));
        assert_eq!(unclear, Some("زغزغ القطة"));
        assert!(matches!(wanted[..], [Order::Show(Panel::Calendar), Order::Press(Act { does: Does::Front(_), .. })]), "{wanted:?}");
    }
}
