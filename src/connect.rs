// The steps that connect the account of Spotify, in the settings. What happens at
// Spotify is in spotify.rs.

use std::hash::{Hash, Hasher};
use std::time::Instant;

use crate::app::{App, Hit, Panel, FEATURES};
use crate::clips;
use crate::gfx::{Align, Canvas};
use crate::pages::{caret, field, Field};
use crate::spotify::{self, Link, CLIENT_CHARS, DASHBOARD, REDIRECT};
use crate::system;
use crate::widgets::{button, card, icon, icon_button, Kind, MARGIN};
use crate::workers::ClipCmd;

/// Stands for the address in `App::clip_copied`.
const ADDRESS: u64 = u64::MAX;

const TOP: f32 = 90.0;
const CARD: f32 = TOP + 36.0;
const STEP_H: f32 = 44.0;
const FIELD: f32 = CARD + 3.0 * STEP_H + 8.0;
const FIELD_H: f32 = 30.0;
pub const HEIGHT: f32 = FIELD + FIELD_H + 6.0 + 18.0 + MARGIN;

pub struct Connect {
    pub link: Link,
    /// The steps are shown.
    open: bool,
    /// The number of the user's app at Spotify.
    client: String,
}

impl Connect {
    pub fn new() -> Connect {
        Connect { link: Link::Off, open: false, client: String::new() }
    }

    pub fn hash(&self, h: &mut impl Hasher) {
        (self.link, self.open, &self.client).hash(h);
    }

    pub fn close(&mut self) {
        self.open = false;
    }
}

impl App {
    /// The page shows the steps.
    pub fn linking(&self) -> bool {
        self.connect.open && self.panel == Panel::Settings && self.section == FEATURES
    }

    pub fn show_steps(&mut self, on: bool) {
        if self.connect.link == Link::Waiting {
            self.stop_linking();
        }
        self.connect.open = on;
        (self.panel_t, self.page_side, self.hover_hit) = (0.0, if on { 1.0 } else { -1.0 }, None);
        if on {
            self.take_keyboard();
        }
        self.next_frame = Instant::now();
    }

    /// What the keyboard has written into the field.
    pub fn client(&self) -> &str {
        &self.connect.client
    }

    /// Whatever else was copied with the number is left out.
    pub fn set_client(&mut self, text: &str) {
        self.connect.client = text.chars().filter(char::is_ascii_alphanumeric).take(CLIENT_CHARS).collect();
        if self.connect.link != Link::On {
            self.connect.link = Link::Off;
        }
        self.next_frame = Instant::now();
    }

    pub fn paste_client(&mut self) {
        self.take_keyboard();
        if let Some(text) = clips::copied_line(self.hwnd) {
            self.set_client(&text);
        }
    }

    pub fn copy_address(&mut self, now: Instant) {
        self.workers.clips(ClipCmd::Put(REDIRECT.to_string()));
        self.clip_copied = Some((ADDRESS, now + crate::app::COPIED_TIME));
    }

    pub fn open_dashboard(&mut self) {
        system::open_web_page(DASHBOARD);
    }

    /// Open the page of Spotify where the user agrees.
    pub fn link_spotify(&mut self) {
        if spotify::is_client(&self.connect.client) && self.connect.link != Link::Waiting {
            self.connect.link = Link::Waiting;
            self.workers.connect_spotify(self.connect.client.clone());
        }
    }

    fn stop_linking(&mut self) {
        self.workers.stop_connecting();
        self.connect.link = Link::Off;
    }

    /// Forget the account, or do not wait for it any longer.
    pub fn unlink_spotify(&mut self) {
        if self.connect.link == Link::Waiting {
            return self.stop_linking();
        }
        self.connect.link = Link::Off;
        self.workers.forget_spotify();
        self.look_at_music();
    }

    pub fn on_link(&mut self, link: Link, client: Option<String>, now: Instant) {
        if let Some(client) = client {
            // What was kept, when the island starts.
            (self.connect.client, self.connect.link) = (client, link);
            return;
        }
        let before = std::mem::replace(&mut self.connect.link, link);
        match link {
            Link::On => {
                self.connect.close();
                self.look_at_music();
                let title = self.t("Spotify is connected", "تم ربط Spotify");
                let body = self.t("The island moves its own volume now", "الجزيرة تتحكم الآن في صوته من داخله");
                self.tell_own(title, body.to_string(), icon::NOTE, now);
            }
            Link::Refused if before == Link::On => {
                let title = self.t("Spotify is not connected any more", "لم يعد Spotify مربوطًا");
                let body = self.t("Connect it again in the settings", "اربطه من جديد من الإعدادات");
                self.tell_own(title, body.to_string(), icon::NOTE, now);
            }
            Link::Refused | Link::Offline => {
                let title = self.t("Spotify was not connected", "لم يتم ربط Spotify");
                let body = self.t("Look at the steps in the settings", "راجع الخطوات في الإعدادات");
                self.tell_own(title, body.to_string(), icon::NOTE, now);
            }
            Link::Off | Link::Waiting => {}
        }
    }
}

pub fn draw(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l, (page_w, inner)) = (app.palette, app.settings.language, app.widths());
    c.fill_round(MARGIN, TOP, 28.0, 28.0, 14.0, p.control);
    icon_button(app, c, Hit::SpotifySteps(false), icon::LEFT, MARGIN + 14.0, TOP + 14.0, 14.0, 11.0, true);
    let title = l.t("Connect Spotify", "ربط Spotify");
    c.text(title, MARGIN + 40.0, TOP + 3.0, inner - 40.0, 22.0, 14.0, 1, p.text, Align::Left);

    card(c, p, MARGIN, CARD, inner, 3.0 * STEP_H);
    let copied = app.clip_copied.is_some_and(|(id, _)| id == ADDRESS);
    let copy = if copied { l.t("Copied", "تم النسخ") } else { l.t("Copy", "نسخ") };
    let steps = [
        (
            l.t("Open the page for developers", "افتح صفحة المطورين"),
            l.t("Log in there and choose Create app", "سجّل الدخول ثم اختر Create app"),
            Some((Hit::SpotifyPage, l.t("Open", "فتح"))),
        ),
        (l.t("Enter this as Redirect URI", "اكتب هذا في Redirect URI"), REDIRECT, Some((Hit::SpotifyCopy, copy))),
        (
            l.t("Tick Web API and save", "اختر Web API ثم احفظ"),
            l.t("Then copy the Client ID from its settings to here", "ثم انسخ Client ID من إعداداته إلى هنا"),
            None,
        ),
    ];
    let right = page_w - MARGIN - 12.0;
    for (i, (name, about, action)) in steps.into_iter().enumerate() {
        let y = CARD + i as f32 * STEP_H;
        if i > 0 {
            c.fill_rect(MARGIN + 44.0, y, inner - 44.0, 1.0, p.hair);
        }
        c.fill_circle(MARGIN + 23.0, y + STEP_H / 2.0, 10.5, p.control);
        c.text(&(i + 1).to_string(), MARGIN + 13.0, y + STEP_H / 2.0 - 10.0, 20.0, 20.0, 11.5, 1, p.text, Align::Center);
        let w = action.map_or(0.0, |(_, label)| (c.measure(label, 12.0, 1) + 26.0).max(72.0));
        let (x, room) = (MARGIN + 44.0, right - w - 8.0 - MARGIN - 44.0);
        c.text(name, x, y + 4.0, room, 20.0, 13.0, 1, p.text, Align::Left);
        c.text(about, x, y + 22.0, room, 17.0, 11.0, 0, p.text2, Align::Left);
        if let Some((hit, label)) = action {
            button(app, c, hit, label, Kind::Usual, right - w, y + STEP_H / 2.0 - 13.0, w, 26.0);
        }
    }

    let label = l.t("Connect", "ربط");
    let w = 86.0;
    let text = app.connect.client.clone();
    let end = Some((Hit::SpotifyPaste, icon::PASTE));
    let place = Field {
        x: MARGIN,
        y: FIELD,
        w: inner - w - 8.0,
        h: FIELD_H,
        sign: icon::LOCKED,
        hint: "Client ID",
        text: &text,
        hit: Hit::Draft,
        end,
    };
    field(app, c, now, place);
    let whole = spotify::is_client(&text);
    let kind = if whole && app.connect.link != Link::Waiting { Kind::Main } else { Kind::Usual };
    button(app, c, Hit::SpotifyLink, label, kind, page_w - MARGIN - w, FIELD, w, FIELD_H);

    let line = match app.connect.link {
        Link::Waiting => l.t("Now agree on the page in your browser…", "وافق الآن على الصفحة في المتصفح…"),
        Link::Refused => l.t("Spotify said no. Look at the three steps again.", "رفض Spotify ذلك. راجع الخطوات الثلاث."),
        Link::Offline => l.t("No answer from Spotify", "لا يوجد رد من Spotify"),
        _ if !text.is_empty() && !whole => l.t("A Client ID has 32 letters and digits", "يتكون Client ID من 32 حرفًا ورقمًا"),
        _ => l.t("Spotify only allows this with Premium", "يسمح Spotify بهذا مع Premium فقط"),
    };
    c.text(line, MARGIN + 12.0, FIELD + FIELD_H + 5.0, inner - 24.0, 18.0, 11.5, 0, p.text2, Align::Left);
}

/// What the steps show, for `ui::scene_key`.
pub fn hash(app: &App, now: Instant, h: &mut impl Hasher) {
    app.connect.hash(h);
    if app.linking() {
        (app.focused, caret(app, now), app.clip_copied.map(|c| c.0)).hash(h);
    }
}
