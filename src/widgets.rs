// The parts that every page is made of, so all pages look and behave alike.
// Coordinates are logical pixels on a page.

use crate::app::{App, Hit, Panel, RectF};
use crate::gfx::{Align, Canvas};
use crate::settings::Switch;
use crate::theme::Palette;
use crate::util::{argb, fade, rgb};

/// Space around the content of a page.
pub const MARGIN: f32 = 12.0;
/// Corner radius of the cards.
const CARD_R: f32 = 16.0;

/// Icons from the icon font of Windows.
pub mod icon {
    pub const HOME: char = '\u{E80F}';
    pub const MIC: char = '\u{E720}';
    pub const STOPWATCH: char = '\u{E916}';
    pub const CALENDAR: char = '\u{E787}';
    pub const COPIES: char = '\u{F0E3}';
    pub const PALETTE: char = '\u{E790}';
    pub const SETTINGS: char = '\u{E713}';
    pub const PLAY: char = '\u{F5B0}';
    pub const PAUSE: char = '\u{F8AE}';
    pub const PREV: char = '\u{F8AC}';
    pub const NEXT: char = '\u{F8AD}';
    pub const MUTED: char = '\u{E74F}';
    pub const LEFT: char = '\u{E76B}';
    pub const RIGHT: char = '\u{E76C}';
    pub const RESET: char = '\u{E72C}';
    pub const TRASH: char = '\u{E74D}';
    pub const CLOSE: char = '\u{E711}';
    pub const BELL: char = '\u{EA8F}';
    pub const GAMEPAD: char = '\u{E7FC}';
    pub const NOTE: char = '\u{EC4F}';
    pub const TEXT: char = '\u{E8E4}';
    pub const FILE: char = '\u{E8A5}';
    pub const PICTURE: char = '\u{E8B9}';
    pub const POWER: char = '\u{E7E8}';
    pub const CLOCK: char = '\u{E823}';
    pub const SPEED: char = '\u{EC4A}';
    pub const MOUSE: char = '\u{E962}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const SHIELD: char = '\u{EA18}';
    pub const WIDTH: char = '\u{E8AB}';
    pub const SIZE: char = '\u{E740}';
    pub const PIN: char = '\u{E718}';
    pub const PINNED: char = '\u{E842}';
    pub const UNPIN: char = '\u{E77A}';
    pub const SEARCH: char = '\u{E721}';
    pub const GLOBE: char = '\u{E774}';
    pub const INFO: char = '\u{E946}';
    pub const DOWNLOAD: char = '\u{E896}';
    pub const SYNC: char = '\u{E895}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const APPS: char = '\u{ECA5}';
    pub const APP: char = '\u{ECAA}';
    pub const ADD: char = '\u{E710}';
    pub const REMOVE: char = '\u{E738}';
    pub const ADDED: char = '\u{E73E}';
    pub const LOCKED: char = '\u{E72E}';
    pub const UNLOCKED: char = '\u{E785}';
    pub const CLOUD: char = '\u{E753}';
    pub const SUN: char = '\u{E706}';
    pub const CRESCENT: char = '\u{E708}';
    pub const PLACE: char = '\u{E707}';
    pub const AIM: char = '\u{E81D}';
    pub const MIC_OFF: char = '\u{F781}';
    pub const HEADPHONES: char = '\u{E7F6}';
    pub const DRIVE: char = '\u{E88E}';
    pub const CHARGING: char = '\u{E945}';
    pub const BATTERY_LOW: char = '\u{E851}';
    pub const WINDOW: char = '\u{E7F4}';
    pub const LANGUAGE: char = '\u{E8C1}';
    pub const PASTE: char = '\u{E77F}';
    pub const SPEAK: char = '\u{EFA9}';
    const TEXT_FROM_RIGHT: char = '\u{E8E2}';

    /// The icon that means the same on a page that reads from the right.
    pub fn mirrored(icon: char) -> char {
        match icon {
            LEFT => RIGHT,
            RIGHT => LEFT,
            TEXT => TEXT_FROM_RIGHT,
            same => same,
        }
    }

    pub fn volume(volume: f32, muted: bool) -> char {
        match volume {
            _ if muted => MUTED,
            v if v < 0.01 => '\u{E992}',
            v if v < 0.34 => '\u{E993}',
            v if v < 0.67 => '\u{E994}',
            _ => '\u{E995}',
        }
    }
}

impl Panel {
    pub fn icon(self) -> char {
        [
            icon::HOME,
            icon::CLOUD,
            icon::APPS,
            icon::MIC,
            icon::STOPWATCH,
            icon::CALENDAR,
            icon::COPIES,
            icon::BELL,
            icon::PALETTE,
            icon::SETTINGS,
        ][self as usize]
    }
}

/// Draw from right to left, or as usual again.
pub fn mirror(app: &mut App, c: &mut Canvas, on: bool) {
    app.mirrored = on;
    c.mirror = on.then_some(app.page_w());
}

/// Songs run from left to right in every language, and so do the buttons of a
/// player. Only their place on the page changes. `draw` gets their left edge.
pub fn same_way(app: &mut App, c: &mut Canvas, x: f32, w: f32, draw: impl FnOnce(&mut App, &mut Canvas, f32)) {
    let (left, was) = (c.place(x, w), app.mirrored);
    mirror(app, c, false);
    draw(app, c, left);
    mirror(app, c, was);
}

/// The part of the page where this is really seen.
pub fn place(app: &App, x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF::new(if app.mirrored { app.page_w() - x - w } else { x }, y, w, h)
}

pub fn add_hit(app: &mut App, hit: Hit, x: f32, y: f32, w: f32, h: f32) {
    let at = place(app, x, y, w, h);
    app.hits.push((hit, at));
}

pub fn card(c: &mut Canvas, p: Palette, x: f32, y: f32, w: f32, h: f32) {
    c.fill_round(x, y, w, h, CARD_R, p.card);
    c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, CARD_R - 0.5, 1.0, p.hair);
}

/// A round button that only shows an icon.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(app: &mut App, c: &mut Canvas, hit: Hit, icon: char, cx: f32, cy: f32, r: f32, size: f32, enabled: bool) {
    let p = app.palette;
    if app.hover_hit == Some(hit) && enabled {
        c.fill_round(cx - r, cy - r, r * 2.0, r * 2.0, r, p.control_hover);
    }
    c.icon(icon, cx, cy, size, if enabled { p.text } else { p.text3 });
    add_hit(app, hit, cx - r - 2.0, cy - r - 2.0, r * 2.0 + 4.0, r * 2.0 + 4.0);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The one that a page is about.
    Main,
    Usual,
    /// Asks before it deletes something.
    Sure,
}

#[allow(clippy::too_many_arguments)]
pub fn button(app: &mut App, c: &mut Canvas, hit: Hit, label: &str, kind: Kind, x: f32, y: f32, w: f32, h: f32) {
    let p = app.palette;
    let hovered = app.hover_hit == Some(hit);
    let (fill, text) = match kind {
        Kind::Main => (if hovered { fade(p.accent, 0.86) } else { p.accent }, p.on_accent),
        Kind::Usual => (if hovered { p.control_hover } else { p.control }, p.text),
        Kind::Sure => (fade(p.red, if hovered { 0.34 } else { 0.24 }), p.text),
    };
    c.fill_round(x, y, w, h, h / 2.0, fill);
    let size = if h > 30.0 { 13.0 } else { 12.0 };
    c.text(label, x, y + (h - 20.0) / 2.0, w, 20.0, size, 1, text, Align::Center);
    add_hit(app, hit, x, y - 1.0, w, h + 2.0);
}

/// A row of choices. The marker glides to the one that was chosen.
#[allow(clippy::too_many_arguments)]
pub fn segments(app: &mut App, c: &mut Canvas, choices: &[(Hit, &str)], chosen: Option<usize>, x: f32, y: f32, w: f32, h: f32, enabled: bool) {
    let p = app.palette;
    let cell = (w - 4.0) / choices.len() as f32;
    c.fill_round(x, y, w, h, h / 2.0, p.control);
    if let Some(chosen) = chosen {
        let at = app.slid(choices[0].0, chosen);
        c.fill_round(x + 2.0 + at * cell, y + 2.0, cell, h - 4.0, (h - 4.0) / 2.0, p.marker);
    }
    for (i, (hit, name)) in choices.iter().enumerate() {
        let cx = x + 2.0 + i as f32 * cell;
        let color = match chosen {
            Some(chosen) if chosen == i => p.text,
            _ if !enabled => p.text3,
            _ if app.hover_hit == Some(*hit) => p.text,
            _ => p.text2,
        };
        c.text(name, cx, y + (h - 20.0) / 2.0, cell, 20.0, 12.0, 1, color, Align::Center);
        add_hit(app, *hit, cx, y - 1.0, cell, h + 2.0);
    }
}

pub const SWITCH_W: f32 = 38.0;

/// Shows whether something is on. The whole row that it stands in is the button.
pub fn switch(app: &App, c: &mut Canvas, switch: Switch, on: bool, x: f32, cy: f32) {
    let p = app.palette;
    let at = app.slid(Hit::Switch(switch), on as usize);
    let (w, h) = (SWITCH_W, 21.0);
    c.fill_round(x, cy - h / 2.0, w, h, h / 2.0, fade(p.track, 1.0 - at));
    c.fill_round(x, cy - h / 2.0, w, h, h / 2.0, fade(p.accent, at));
    let knob = h - 5.0;
    let left = x + 2.5 + at * (w - knob - 5.0);
    c.fill_round(left - 0.7, cy - knob / 2.0 - 0.3, knob + 1.4, knob + 1.6, knob / 2.0 + 0.7, argb(46, 0, 0, 0));
    c.fill_round(left, cy - knob / 2.0, knob, knob, knob / 2.0, rgb(255, 255, 255));
}

/// A bar that is filled up to `value`. While the mouse is on it, it is thicker
/// and has a knob.
#[allow(clippy::too_many_arguments)]
pub fn slider(c: &mut Canvas, p: Palette, x: f32, cy: f32, w: f32, value: f32, held: bool, color: u32) {
    let h = if held { 6.0 } else { 4.0 };
    c.fill_round(x, cy - h / 2.0, w, h, h / 2.0, p.track);
    let value = value.clamp(0.0, 1.0);
    if value > 0.001 {
        c.fill_round(x, cy - h / 2.0, (w * value).max(h), h, h / 2.0, color);
    }
    if held {
        c.fill_round(x + w * value - 6.5, cy - 6.5, 13.0, 13.0, 6.5, p.text);
    }
}

/// What a page shows while it has nothing.
pub fn empty(app: &App, c: &mut Canvas, icon: char, line: &str, hint: &str, y: f32) {
    let (p, page_w) = (app.palette, app.page_w());
    c.icon(icon, page_w / 2.0, y, 28.0, p.text3);
    c.text(line, 20.0, y + 24.0, page_w - 40.0, 22.0, 14.0, 1, p.text, Align::Center);
    c.text(hint, 20.0, y + 45.0, page_w - 40.0, 18.0, 12.0, 0, p.text2, Align::Center);
}

const TABS_W: f32 = TAB * Panel::ALL.len() as f32 + 6.0;
const TAB: f32 = 30.0;

/// The tabs stay in the middle of every page. Their signs say enough, so no page
/// has a title.
pub fn tabs(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let (left, y, h) = ((app.page_w() - TABS_W) / 2.0, 12.0, 32.0);
    c.fill_round(left, y, TABS_W, h, h / 2.0, p.card);
    c.stroke_round(left + 0.5, y + 0.5, TABS_W - 1.0, h - 1.0, h / 2.0 - 0.5, 1.0, p.hair);
    let at = app.slid(Hit::Tab(Panel::Home), app.panel as usize);
    c.fill_round(left + 3.0 + at * TAB, y + 3.0, TAB, h - 6.0, (h - 6.0) / 2.0, p.marker);
    for (i, panel) in Panel::ALL.into_iter().enumerate() {
        let hit = Hit::Tab(panel);
        let x = left + 3.0 + i as f32 * TAB;
        let hovered = app.hover_hit == Some(hit) && panel != app.panel;
        if hovered {
            c.fill_round(x, y + 3.0, TAB, h - 6.0, (h - 6.0) / 2.0, p.control);
        }
        let lit = hovered || panel == app.panel;
        c.icon(panel.icon(), x + TAB / 2.0, y + h / 2.0, 15.0, if lit { p.text } else { p.text2 });
        let news = match panel {
            Panel::Notices => app.unread() > 0,
            Panel::Settings => app.update.is_some() && !app.update_seen,
            _ => false,
        };
        if news && panel != app.panel {
            c.fill_circle(x + TAB / 2.0 + 6.5, y + h / 2.0 - 6.5, 3.2, p.accent);
        }
        // Up to the edge of the screen, so the mouse cannot miss them.
        add_hit(app, hit, x, 0.0, TAB, y + h + 3.0);
    }
}
