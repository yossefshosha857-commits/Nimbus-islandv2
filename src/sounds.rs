// Where the sound comes out, and which microphone listens. The first page shows it
// below the volume, and one click on the name opens the list to choose from.

use std::hash::Hash;
use std::time::{Duration, Instant};

use crate::app::{App, Hit};
use crate::gfx::{Align, Canvas};
use crate::system::{SoundDevice, SoundKind};
use crate::util::smoothstep;
use crate::widgets::{add_hit, icon, MARGIN};

/// Height of the row with the names, and of one device in the open list.
pub const ROW: f32 = 34.0;
const PITCH: f32 = 29.0;
/// More than these are never connected at once. If they are, the one that is used
/// is among those that are shown.
const MOST: usize = 5;
/// The row with the longest list.
pub const LONGEST: f32 = ROW + MOST as f32 * PITCH + BELOW;
const BELOW: f32 = 5.0;
/// Other speakers have another volume. That is not told on its own.
const SETTLE: Duration = Duration::from_millis(1200);

pub struct Sounds {
    /// The speakers, then the microphones.
    pub lists: [Vec<SoundDevice>; 2],
    /// Which of the lists is open, and which one was open last.
    pub open: Option<bool>,
    seen: bool,
    /// How far it is open, 0 to 1.
    pub t: f32,
    /// Something else sounds since then.
    changed: Option<Instant>,
}

impl Sounds {
    pub fn new() -> Sounds {
        Sounds { lists: Default::default(), open: None, seen: false, t: 0.0, changed: None }
    }

    /// Is there something to choose?
    fn has(&self, mic: bool) -> bool {
        self.lists[mic as usize].len() > 1
    }

    fn rows(&self, mic: bool) -> usize {
        self.lists[mic as usize].len().min(MOST)
    }

    /// The room below the levels that the page needs in the end.
    pub fn height(&self) -> f32 {
        let list = self.open.map_or(0.0, |mic| self.rows(mic) as f32 * PITCH + BELOW);
        if self.has(false) || self.has(true) { ROW + list } else { 0.0 }
    }

    /// The same at the moment, while the list opens or folds.
    pub fn height_now(&self) -> f32 {
        let list = smoothstep(self.t) * (self.rows(self.seen) as f32 * PITCH + BELOW);
        if self.has(false) || self.has(true) { ROW + list } else { 0.0 }
    }

    pub fn is_settling(&self, now: Instant) -> bool {
        self.changed.is_some_and(|at| now < at + SETTLE)
    }

    pub fn hash(&self, h: &mut impl std::hash::Hasher) {
        (&self.lists, self.open, self.t.to_bits()).hash(h);
    }
}

pub fn sign(kind: SoundKind) -> char {
    match kind {
        SoundKind::Speakers => icon::SPEAKERS,
        SoundKind::Headphones => icon::HEADPHONES,
        SoundKind::Screen => icon::WINDOW,
        SoundKind::Microphone => icon::MIC,
    }
}

impl App {
    /// Windows tells what can be chosen now, and what it uses.
    pub fn set_sounds(&mut self, mic: bool, list: Vec<SoundDevice>, now: Instant) {
        let used = |list: &[SoundDevice]| list.iter().find(|d| d.used).cloned();
        let before = used(&self.sounds.lists[mic as usize]);
        let after = used(&list);
        self.sounds.lists[mic as usize] = list;
        if self.sounds.open.is_some_and(|open| !self.sounds.has(open)) {
            self.sounds.open = None;
        }
        let (Some(before), Some(after)) = (before, after) else { return };
        if before.id == after.id {
            return;
        }
        if !mic {
            self.sounds.changed = Some(now);
        }
        // Headphones that were connected just now have already told their name.
        if self.settings.devices && self.key_shown.as_ref().is_none_or(|k| k.name != after.name) {
            self.tell_sound(&after, now);
        }
    }

    /// Say on the folded island where the sound is now.
    pub fn tell_sound(&mut self, device: &SoundDevice, now: Instant) {
        let state = if device.kind == SoundKind::Microphone { self.t("Listens", "يستمع") } else { self.t("Plays here", "الصوت هنا") };
        self.flash(sign(device.kind), device.name.clone(), state, true, now);
    }

    /// Open one of the lists, or fold it.
    pub fn show_sounds(&mut self, mic: bool) {
        self.sounds.open = (self.sounds.open != Some(mic)).then_some(mic);
        self.sounds.seen = mic;
    }

    /// Everything sounds there from now on.
    pub fn use_sound(&mut self, mic: bool, index: usize) {
        let list = &mut self.sounds.lists[mic as usize];
        let Some(id) = list.get(index).map(|d| d.id.clone()) else { return };
        // The page does not wait for Windows.
        list.iter_mut().for_each(|d| d.used = d.id == id);
        self.sounds.open = None;
        if !mic {
            self.sounds.changed = Some(Instant::now());
        }
        self.workers.use_sound(id);
        self.next_frame = Instant::now();
    }
}

/// The names of what is used, and the open list. `y` is below the levels.
pub fn draw(app: &mut App, c: &mut Canvas, y: f32) {
    let (p, (_, inner)) = (app.palette, app.widths());
    let sides: Vec<bool> = [false, true].into_iter().filter(|mic| app.sounds.has(*mic)).collect();
    if sides.is_empty() {
        return;
    }
    c.fill_rect(MARGIN + 12.0, y, inner - 24.0, 1.0, p.hair);
    let w = inner / sides.len() as f32;
    for (i, mic) in sides.into_iter().enumerate() {
        let (left, cy) = (MARGIN + i as f32 * w, y + ROW / 2.0);
        let (hit, open) = (Hit::Sounds(mic), app.sounds.open == Some(mic));
        let color = if app.hover_hit == Some(hit) || open { p.text } else { p.text2 };
        let used = app.sounds.lists[mic as usize].iter().find(|d| d.used).cloned();
        let (kind, name) = match used {
            Some(device) => (device.kind, device.name),
            None if mic => (SoundKind::Microphone, app.t("Microphone", "المايك").to_string()),
            None => (SoundKind::Speakers, app.t("Sound", "الصوت").to_string()),
        };
        c.icon(sign(kind), left + 24.0, cy, 14.0, p.accent);
        c.text(&name, left + 45.0, cy - 10.0, w - 45.0 - 36.0, 20.0, 12.5, 1, color, Align::Left);
        c.icon(if open { icon::FOLD } else { icon::UNFOLD }, left + w - 22.0, cy, 10.0, color);
        add_hit(app, hit, left, y + 1.0, w, ROW - 1.0);
    }

    let room = app.sounds.height_now() - ROW;
    if room < 1.0 {
        return;
    }
    let (mic, top, alpha) = (app.sounds.seen, y + ROW, c.alpha);
    let list = app.sounds.lists[mic as usize].clone();
    let used = list.iter().position(|d| d.used).unwrap_or(0);
    // The one that is used is always among those that are shown.
    let from = (used + 1).saturating_sub(MOST);
    for (i, device) in list.into_iter().enumerate().skip(from).take(MOST) {
        let y = top + (i - from) as f32 * PITCH;
        // Rows appear as soon as there is room for them.
        let visible = smoothstep((top + room - y) / PITCH);
        if visible < 0.02 {
            break;
        }
        c.alpha = alpha * visible;
        let (hit, cy) = (Hit::Sound(mic, i), y + PITCH / 2.0);
        let hovered = app.hover_hit == Some(hit);
        if hovered || device.used {
            let color = if hovered { p.control_hover } else { p.control };
            c.fill_round(MARGIN + 8.0, y + 1.0, inner - 16.0, PITCH - 2.0, 9.0, color);
        }
        let color = if device.used || hovered { p.text } else { p.text2 };
        c.icon(sign(device.kind), MARGIN + 24.0, cy, 13.0, color);
        c.text(&device.name, MARGIN + 45.0, cy - 10.0, inner - 45.0 - 36.0, 20.0, 12.5, 1, color, Align::Left);
        if device.used {
            c.icon(icon::ADDED, MARGIN + inner - 22.0, cy, 11.0, p.accent);
        }
        if app.sounds.open == Some(mic) {
            add_hit(app, hit, MARGIN, y, inner, PITCH);
        }
    }
    c.alpha = alpha;
}
