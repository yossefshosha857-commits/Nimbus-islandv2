// The pages of the open island. Every page has the same width, the same margins
// and is made of the parts in widgets.rs.

use std::time::Instant;

use crate::app::{
    App, Drag, Filter, Hit, LyricsState, Panel, RectF, ABOUT, ALERTS, CLIP_PITCH, DESKTOP, DOCK, FEATURES, FOCUS_LENGTHS, GAMES, H_SHEET, ISLAND,
    LEVELS_TOP, LEVEL_H, LIST_TOP, LIST_VIEW, LOOK_ROW, LYRICS_VIEW, NOTICE_PITCH, PICK_PITCH, TILES, VOICE, WINDOWS, W_SHEET,
};
use crate::clips::{unix_ms, ClipInfo, ClipKind};
use crate::gfx::{Align, ArtImages, Canvas, ART_LARGE};
use crate::history::MB;
use crate::mind;
use crate::programs::Program;
use crate::sensors::part_of;
use crate::settings::{Language, Measure, Pick, Settings, Stat, Stats, Switch, USUAL};
use crate::sounds;
use crate::talk::Files;
use crate::text::is_rtl;
use crate::updates::{self, Version};
use crate::speech;
use crate::system::BatteryInfo;
use crate::theme::{self, group_name, theme_name, Look, Palette, GROUP, GROUPS, THEMES};
use crate::ui::{self, clip_page, LYRIC_ROW, LYRIC_SIZE};
use crate::util::{add_days, argb, fade, format_countdown, format_time, iso_week_number, smoothstep, weekday};
use crate::voice::{self, Trouble};
use crate::widgets::{
    add_hit, button, card, empty, icon, icon_button, place, rolling, same_way, segments, slider, switch, turn_arrow, two_switches,
    Kind, MARGIN, SWITCH_W,
};
use crate::workers::{ClipCmd, CLIP_THUMB, NOTICE_ICON, PROGRAM_ICON};

pub fn draw(app: &mut App, c: &mut Canvas, now: Instant) {
    match app.panel {
        Panel::Home => draw_home(app, c),
        Panel::Control => {} // A window of its own.
        Panel::Today => crate::day::draw(app, c, now),
        Panel::Programs if app.adding => draw_installed(app, c, now),
        Panel::Programs => draw_programs(app, c),

        Panel::Focus => draw_focus(app, c, now),
        Panel::Matches => crate::scores::draw(app, c),
        Panel::Calendar => draw_calendar(app, c),
        Panel::Disk => crate::disk::draw(app, c),
        Panel::Clips => draw_clips(app, c, now),
        Panel::Shelf => crate::shelf::draw(app, c),
        Panel::Notices => draw_notices(app, c),
        Panel::Looks => draw_looks(app, c),
        Panel::Settings if app.settings_index => overview(app, c, now),
        Panel::Settings if app.history => draw_games(app, c),
        Panel::Settings if app.keys_open => draw_keys(app, c),
        Panel::Settings if app.screen_open => draw_time(app, c),
        Panel::Settings => draw_settings(app, c, now),
    }
}

// ---------------------------------------------------------------------------
// Home
// ---------------------------------------------------------------------------

pub fn media_texts(app: &App) -> (String, String) {
    let m = &app.media;
    if !m.ok {
        let (line, hint) = ("الوسائط غير متاحة", "جارٍ الاتصال بويندوز…");
        return (app.t("Media unavailable", line).to_string(), app.t("Reconnecting to Windows…", hint).to_string());
    }
    if !m.has_session {
        let (line, hint) = ("لا شيء يعمل الآن", "شغّل أي شيء في أي برنامج");
        return (app.t("Nothing playing", line).to_string(), app.t("Play something in any app", hint).to_string());
    }
    let title = if m.title.trim().is_empty() { app.t("Unknown title", "عنوان غير معروف") } else { m.title.trim() };
    let by = [m.artist.trim(), m.album.trim()].into_iter().find(|s| !s.is_empty());
    let source = Some(m.source_label.as_str()).filter(|s| !s.is_empty());
    let source = source.filter(|s| !by.is_some_and(|by| by.eq_ignore_ascii_case(s)));
    let about = [by, source].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    (title.to_string(), if about.is_empty() { app.t("Now playing", "يعمل الآن").to_string() } else { about })
}

/// Small battery symbol with its level, `right` is the right edge.
fn draw_battery(c: &mut Canvas, p: Palette, b: &BatteryInfo, right: f32, cy: f32) {
    let color = match b {
        b if b.charging => p.green,
        b if b.percent <= 20 => p.red,
        _ => p.text2,
    };
    let label = format!("{}%", b.percent);
    let x = right - c.measure(&label, 11.5, 1) - 28.0;
    c.stroke_round(x, cy - 5.0, 19.0, 10.0, 3.0, 1.2, fade(color, 0.7));
    c.fill_round(x + 20.2, cy - 2.0, 1.8, 4.0, 0.9, fade(color, 0.7));
    let level = (b.percent as f32 / 100.0).clamp(0.0, 1.0);
    c.fill_round(x + 2.0, cy - 3.0, (15.0 * level).max(2.0), 6.0, 1.6, color);
    c.text(&label, x + 26.0, cy - 9.0, right - x - 24.0, 18.0, 11.5, 1, color, Align::Left);
}

/// Previous, play and next with their middles 34 apart. `x` is the first one.
fn draw_player(app: &mut App, c: &mut Canvas, x: f32, cy: f32) {
    same_way(app, c, x - 16.0, 100.0, |app, c, left| player_buttons(app, c, left + 16.0, cy));
}

fn player_buttons(app: &mut App, c: &mut Canvas, x: f32, cy: f32) {
    let (p, playing) = (app.palette, app.media.playing);
    let track = app.media.ok && app.media.has_session;
    let (can_prev, can_next) = (track && app.media.can_prev, track && app.media.can_next);
    icon_button(app, c, Hit::Prev, icon::PREV, x, cy, 14.0, 13.0, can_prev);
    icon_button(app, c, Hit::Next, icon::NEXT, x + 68.0, cy, 14.0, 13.0, can_next);
    let hovered = app.hover_hit == Some(Hit::Play) && track;
    let (px, r) = (x + 34.0, 16.0);
    let fill = match track {
        true if hovered => p.primary_hover,
        true => p.text,
        false => p.control,
    };
    c.fill_round(px - r, cy - r, r * 2.0, r * 2.0, r, fill);
    let sign = if track && playing { icon::PAUSE } else { icon::PLAY };
    c.icon(sign, px, cy, 14.0, if track { p.bg } else { p.text3 });
    add_hit(app, Hit::Play, px - r - 1.0, cy - r - 1.0, r * 2.0 + 2.0, r * 2.0 + 2.0);
}

/// Width of the times beside the progress of a song.
const TIME_W: f32 = 36.0;

/// How far the bar of a song is filled, or None if its length is not known.
pub fn progress(app: &App) -> Option<f32> {
    let (position, length) = app.media_position();
    (length > 0.0).then(|| (position / length).clamp(0.0, 1.0) as f32)
}

/// Room for the button that repeats the song.
const REPEAT_W: f32 = 28.0;

fn draw_progress(app: &mut App, c: &mut Canvas, x: f32, cy: f32, w: f32) {
    same_way(app, c, x, w, |app, c, left| {
        song_bar(app, c, left, cy, w - REPEAT_W);
        repeat_button(app, c, left + w - 14.0, cy);
    });
}

fn repeat_button(app: &mut App, c: &mut Canvas, cx: f32, cy: f32) {
    let (p, can, on) = (app.palette, app.can_repeat(), app.repeats());
    let back = match () {
        _ if can && app.hover_hit == Some(Hit::Repeat) => p.control_hover,
        _ if can && on => fade(p.accent, 0.2),
        _ => 0,
    };
    c.fill_round(cx - 11.0, cy - 11.0, 22.0, 22.0, 11.0, back);
    let color = match can {
        true if on => p.accent,
        true => p.text2,
        false => p.text3,
    };
    c.icon(icon::REPEAT, cx, cy, 13.0, color);
    add_hit(app, Hit::Repeat, cx - 13.0, cy - 13.0, 26.0, 26.0);
}

fn song_bar(app: &mut App, c: &mut Canvas, x: f32, cy: f32, w: f32) {
    let p = app.palette;
    let (position, length) = app.media_position();
    let value = progress(app);
    let elapsed = format_time(if app.media.has_session { position } else { 0.0 });
    let total = match value {
        Some(_) => format_time(length),
        None if app.media.has_session => "--:--".to_string(),
        None => "0:00".to_string(),
    };
    let (bar_x, bar_w) = (x + TIME_W, w - TIME_W * 2.0);
    c.text(&elapsed, x, cy - 9.0, TIME_W, 18.0, 11.0, 1, p.text2, Align::Left);
    c.text(&total, x + w - TIME_W, cy - 9.0, TIME_W, 18.0, 11.0, 1, p.text2, Align::Right);
    let seekable = app.media.can_seek && value.is_some();
    let held = seekable && (app.hover_hit == Some(Hit::SeekTrack) || app.drag == Some(Drag::Seek));
    slider(c, p, bar_x, cy, bar_w, value.unwrap_or(0.0), held, p.accent);
    app.seek_rect = RectF::new(bar_x, cy - 9.0, bar_w, 18.0);
    add_hit(app, Hit::SeekTrack, bar_x - 4.0, cy - 9.0, bar_w + 8.0, 18.0);
}

fn draw_home(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    // ---- Clock and date ----
    let (time, period) = app.clock_strings();
    let time_w = c.measure(&time, 28.0, 1);
    // Room for any two digits, so nothing beside the seconds moves.
    let all_w = time_w + 4.0 + c.measure("00", 17.0, 1);
    let left = c.place(18.0, all_w);
    if app.is_settled() {
        // The digits roll every second, and the rest of the page keeps still.
        app.overlay.clock = Some(left + c.ox);
    } else {
        let (mirror, ox) = (c.mirror.take(), c.ox);
        draw_clock(app, c, left + ox);
        c.mirror = mirror;
    }
    c.text(&period, 18.0 + all_w + 5.0, 62.0, 34.0, 18.0, 12.0, 1, p.text2, Align::Left);
    let (y, m, d) = app.local_today();
    let right = page_w - 20.0;
    c.text(l.weekday(weekday(y, m, d)), right - 160.0, 49.0, 160.0, 18.0, 13.0, 1, p.text, Align::Right);
    let date = format!("{d} {} {y}", l.month(m));
    c.text(&date, right - 160.0, 65.0, 160.0, 17.0, 11.5, 0, p.text2, Align::Right);
    // The month is one click away.
    let date_w = c.measure(&date, 11.5, 0).max(c.measure(l.weekday(weekday(y, m, d)), 13.0, 1));
    let (month, month_x) = (Hit::Tab(Panel::Calendar), right - date_w - 21.0);
    let hovered = app.hover_hit == Some(month);
    if hovered {
        c.fill_round(month_x - 14.0, 52.0, 28.0, 28.0, 14.0, p.control_hover);
    }
    c.icon(icon::CALENDAR, month_x, 66.0, 15.0, if hovered { p.text } else { p.text2 });
    add_hit(app, month, month_x - 15.0, 48.0, right - month_x + 21.0, 36.0);
    if let Some(b) = &app.battery {
        draw_battery(c, p, b, month_x - 20.0, 66.0);
    }
    draw_network(app, c);

    // ---- Song, with its words below it ----
    let top = 124.0;
    // What is below moves down while the words open.
    let words = smoothstep(app.words_t) * LYRICS_VIEW;
    card(c, p, MARGIN, top, inner, 92.0 + WORDS_H + words);
    draw_words(app, c, top + 92.0, words);
    let text_x = MARGIN + 12.0 + ART_LARGE + 12.0;
    let player_x = page_w - MARGIN - 12.0 - 14.0 - 68.0;
    draw_song(app, c, top, text_x, player_x - 20.0 - text_x);
    if app.media.other {
        turn_button(app, c, top + 12.0);
    }
    draw_player(app, c, player_x, top + 32.0);
    draw_progress(app, c, text_x, top + 71.0, page_w - MARGIN - 12.0 - text_x);

    // ---- Volume of the music, of the computer and of the microphone, and the light ----
    let (mic, light, music) = (app.mic, app.light, app.music);
    let count = 2 + mic.is_some() as usize + light.is_some() as usize;
    let levels = LEVELS_TOP + words;
    let below = levels + count.div_ceil(2) as f32 * LEVEL_H + 4.0;
    card(c, p, MARGIN, levels, inner, below - levels + app.sounds.height_now());
    let cell = |i: usize| {
        let (half, y) = (inner / 2.0, levels + 2.0 + (i / 2) as f32 * LEVEL_H);
        // The last one takes the whole row if nothing stands beside it.
        (MARGIN + (i % 2) as f32 * half, y, if i % 2 == 0 && i + 1 == count { inner } else { half })
    };
    let silent = music.is_some_and(|v| v <= 0.0);
    let sign = if silent { icon::MUTED } else { icon::NOTE };
    app.music_rect = level(app, c, cell(0), (Hit::MusicMute, sign), (Hit::MusicTrack, Drag::Music), music, silent);
    let (volume, muted) = (app.audio.ok.then(|| app.audio.volume.clamp(0.0, 1.0)), app.audio.ok && app.audio.muted);
    let sign = icon::volume(volume.unwrap_or(0.0), muted);
    app.slider_rect = level(app, c, cell(1), (Hit::Mute, sign), (Hit::VolumeTrack, Drag::Volume), volume, muted);
    if let Some((volume, muted)) = mic {
        let sign = if muted { icon::MIC_OFF } else { icon::MIC };
        app.mic_rect = level(app, c, cell(2), (Hit::MicMute, sign), (Hit::MicTrack, Drag::Mic), Some(volume), muted);
    }
    if light.is_some() {
        app.light_rect = level(app, c, cell(count - 1), (Hit::ScreenDim, icon::SUN), (Hit::ScreenTrack, Drag::Screen), light, false);
    }
    sounds::draw(app, c, below);
}

/// The cover and the names of what plays. When another app takes its place, they move
/// aside like pictures on a phone and the new ones follow, each in its own frame.
fn draw_song(app: &App, c: &mut Canvas, top: f32, text_x: f32, text_w: f32) {
    let (texts, art, art_x) = (media_texts(app), app.art.as_ref(), MARGIN + 12.0);
    let Some(old) = &app.rolled else {
        draw_cover(app, c, art, art_x, top + 12.0);
        draw_names(app, c, &texts, top, text_x, text_w);
        return;
    };
    let turn = smoothstep(old.t);
    let step = ART_LARGE + 8.0;
    c.clip_view(art_x, top + 12.0, ART_LARGE, ART_LARGE);
    draw_cover(app, c, old.art.as_ref(), art_x - step * turn, top + 12.0);
    draw_cover(app, c, art, art_x + step * (1.0 - turn), top + 12.0);
    let step = text_w + 8.0;
    c.clip_view(text_x, top, text_w, 56.0);
    draw_names(app, c, &old.texts, top, text_x - step * turn, text_w);
    draw_names(app, c, &texts, top, text_x + step * (1.0 - turn), text_w);
    clip_page(app, c);
}

fn draw_cover(app: &App, c: &mut Canvas, art: Option<&ArtImages>, x: f32, y: f32) {
    let p = app.palette;
    if let Some(art) = art {
        c.draw_art(art, x, y, ART_LARGE);
    } else {
        c.fill_round(x, y, ART_LARGE, ART_LARGE, 12.0, p.control);
        c.icon(icon::NOTE, x + ART_LARGE / 2.0, y + ART_LARGE / 2.0, 24.0, p.text2);
    }
}

fn draw_names(app: &App, c: &mut Canvas, (title, about): &(String, String), top: f32, x: f32, w: f32) {
    let p = app.palette;
    c.text(title, x, top + 13.0, w, 21.0, 14.0, 1, p.text, Align::Left);
    c.text(about, x, top + 33.0, w, 18.0, 12.0, 0, p.text2, Align::Left);
}

/// A small arrow on the corner of the cover. The whole cover can be clicked.
fn turn_button(app: &mut App, c: &mut Canvas, y: f32) {
    let x = MARGIN + 12.0;
    let size = if app.hover_hit == Some(Hit::Turn) { 20.0 } else { 17.0 };
    turn_arrow(c, x + ART_LARGE - 11.0, y + ART_LARGE - 12.0, size);
    add_hit(app, Hit::Turn, x, y, ART_LARGE + 4.0, ART_LARGE + 4.0);
}

/// The time with its seconds. `left` is a place on the island, not on the page.
pub fn draw_clock(app: &App, c: &mut Canvas, left: f32) {
    let (p, t) = (app.palette, app.clock_t);
    let [before, now] = [&app.clock_before, &app.local].map(|at| {
        (app.clock_at(at.wHour as i32 * 60 + at.wMinute as i32).0, format!("{:02}", at.wSecond))
    });
    let ox = std::mem::replace(&mut c.ox, 0.0);
    let w = rolling(c, &before.0, &now.0, t, left, 48.0, 36.0, 28.0, p.text);
    rolling(c, &before.1, &now.1, t, left + w + 4.0, 57.5, 24.0, 17.0, p.text2);
    c.ox = ox;
}

/// What goes through the network now, and all of it since Windows was started.
fn draw_network(app: &App, c: &mut Canvas) {
    let (p, (_, inner)) = (app.palette, app.widths());
    let (top, h) = (90.0, 27.0);
    card(c, p, MARGIN, top, inner, h);
    let parts = ui::net_parts(app.senses.as_ref());
    let step = inner / parts.len() as f32;
    for (i, (sign, text, _)) in parts.into_iter().enumerate() {
        let left = MARGIN + (i as f32 + 0.5) * step - (17.0 + c.measure(&text, 12.0, 1)) / 2.0;
        c.icon(sign, left + 6.0, top + h / 2.0, 11.0, p.accent);
        c.text(&text, left + 17.0, top + h / 2.0 - 10.0, step, 20.0, 12.0, 1, p.text, Align::Left);
    }
}

/// Height of the row with the words of the song.
const WORDS_H: f32 = 34.0;

/// The switch for the words of the song, and what came of the search for them. If
/// there are any, they stand in the `room` below it.
fn draw_words(app: &mut App, c: &mut Canvas, y: f32, room: f32) {
    let (p, (page_w, inner), cy) = (app.palette, app.widths(), y + WORDS_H / 2.0);
    c.fill_rect(MARGIN + 12.0, y, inner - 24.0, 1.0, p.hair);
    let on = app.settings.lyrics;
    let line = match app.lyrics {
        LyricsState::Searching if on => app.t("Looking for the lyrics…", "جارٍ البحث عن الكلمات…"),
        LyricsState::Missing if on => app.t("No lyrics for this song", "لا توجد كلمات لهذه الأغنية"),
        LyricsState::Offline if on => app.t("No answer from lrclib.net", "لا يوجد رد من lrclib.net"),
        LyricsState::NoSong if on && app.media.has_session => app.t("Lyrics are only for songs", "الكلمات للأغاني فقط"),
        _ => app.t("Lyrics", "الكلمات"),
    };
    let hovered = app.hover_hit == Some(Hit::Switch(Switch::Lyrics));
    let color = if hovered { p.text } else { p.text2 };
    c.icon(icon::MIC, MARGIN + 24.0, cy, 14.0, if on { p.accent } else { p.text3 });
    let (x, right) = (MARGIN + 42.0, page_w - MARGIN - 12.0 - SWITCH_W);
    c.text(line, x, cy - 10.0, right - 12.0 - x, 20.0, 12.5, 1, color, Align::Left);
    switch(app, c, Switch::Lyrics, on, right, cy);
    add_hit(app, Hit::Switch(Switch::Lyrics), MARGIN, y + 1.0, inner, WORDS_H - 1.0);
    if room < 1.0 {
        return;
    }

    let (top, bottom) = (y + WORDS_H, y + WORDS_H + room);
    let shift = top + LYRICS_VIEW / 2.0 - app.lyric_y;
    let timed = matches!(&app.lyrics, LyricsState::Found(l) if l.timed);
    let alpha = c.alpha;
    for row in &app.lyric_rows {
        let y = row.y + shift;
        // Rows fade out near the edges of the view.
        let edge = (y - top).min(bottom - y - LYRIC_ROW);
        let visible = smoothstep((edge + 7.0) / 20.0);
        if visible < 0.02 {
            continue;
        }
        c.alpha = alpha * visible;
        let color = if !timed || Some(row.line) == app.lyric_line { p.text } else { p.text3 };
        c.text(&row.text, MARGIN + 8.0, y, inner - 16.0, LYRIC_ROW, LYRIC_SIZE, 1, color, Align::Center);
    }
    c.alpha = alpha;
    add_hit(app, Hit::Words, MARGIN, top, inner, room);
}

/// One level: a button with its sign, which switches it off, a slider and the
/// number. Returns the place of the slider.
#[allow(clippy::too_many_arguments)]
pub(crate) fn level(app: &mut App, c: &mut Canvas, (left, y, wide): (f32, f32, f32), (mute, sign): (Hit, char), (track, drag): (Hit, Drag), value: Option<f32>, muted: bool) -> RectF {
    let (p, cy) = (app.palette, y + LEVEL_H / 2.0);
    let ok = value.is_some();
    icon_button(app, c, mute, sign, left + 24.0, cy, 12.0, 14.0, ok);
    let (x, w) = (left + 45.0, wide - 45.0 - 50.0);
    let held = ok && (app.hover_hit == Some(track) || app.drag == Some(drag));
    slider(c, p, x, cy, w, value.unwrap_or(0.0), held, if muted { p.text3 } else { p.accent });
    add_hit(app, track, x - 4.0, y, w + 8.0, LEVEL_H);
    let label = value.map_or("--".to_string(), |v| format!("{}%", (v * 100.0).round() as i32));
    c.text(&label, left + wide - 12.0 - 36.0, cy - 9.0, 36.0, 18.0, 11.5, 1, p.text2, Align::Right);
    place(app, x, y, w, LEVEL_H)
}

/// Where the sign stands on a page that has nothing to show.
pub const EMPTY_Y: f32 = 88.0;

// ---------------------------------------------------------------------------
// Focus
// ---------------------------------------------------------------------------

fn draw_focus(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l, (_, inner)) = (app.palette, app.settings.language, app.widths());

    let remaining = app.timer_remaining_ms(now);
    let paused = app.timer_paused(now);
    let (running, done) = (app.timer.running, app.timer.done);

    let top = 54.0;
    card(c, p, MARGIN, top, inner, 132.0);
    let (cx, cy, r) = (MARGIN + 70.0, top + 66.0, 47.0);
    c.stroke_circle(cx, cy, r, 7.0, p.control);
    let color = if done { p.green } else { p.accent };
    c.arc(cx, cy, r, 7.0, -90.0, 360.0 * app.timer_fraction(now), color);
    c.text(&format_countdown(remaining as u128), cx - 40.0, cy - 21.0, 80.0, 30.0, 23.0, 1, p.text, Align::Center);
    c.text(&format!("{} {}", l.t("of", "من"), l.minutes(app.timer.minutes)), cx - 38.0, cy + 7.0, 76.0, 16.0, 11.0, 0, p.text2, Align::Center);

    let (x, w) = (MARGIN + 142.0, inner - 142.0 - 14.0);
    let names = FOCUS_LENGTHS.map(|m| format!("{m} {}", l.t("min", "د")));
    let choices: Vec<_> = FOCUS_LENGTHS.iter().zip(&names).map(|(m, name)| (Hit::Chip(*m), name.as_str())).collect();
    let chosen = FOCUS_LENGTHS.iter().position(|m| *m == app.timer.minutes);
    segments(app, c, &choices, chosen, x, top + 17.0, w, 30.0, !running);

    let (label, kind) = match () {
        _ if done => (l.t("Start again", "ابدأ من جديد"), Kind::Main),
        _ if running => (l.t("Pause", "إيقاف مؤقت"), Kind::Usual),
        _ if paused => (l.t("Resume", "استئناف"), Kind::Main),
        _ => (l.t("Start", "ابدأ"), Kind::Main),
    };
    button(app, c, Hit::FocusStart, label, kind, x, top + 57.0, w - 44.0, 34.0);
    let can_reset = running || done || paused;
    let (rx, ry) = (x + w - 17.0, top + 74.0);
    c.fill_round(rx - 17.0, ry - 17.0, 34.0, 34.0, 17.0, p.control);
    icon_button(app, c, Hit::FocusReset, icon::RESET, rx, ry, 17.0, 14.0, can_reset);

    let hint = match () {
        _ if done => l.t("Nice work. Take a short break.", "أحسنت. خذ استراحة قصيرة."),
        _ if running => l.t("It keeps running when the island folds.", "يستمر العد عندما تُغلق الجزيرة."),
        _ if paused => l.t("Resume when you are ready.", "استأنف عندما تكون مستعدًا."),
        _ => l.t("The mouse wheel changes the length.", "عجلة الفأرة تغيّر المدة."),
    };
    c.text(hint, x + 2.0, top + 99.0, w, 18.0, 11.5, 0, p.text2, Align::Left);
    let below = top + 132.0 + 8.0;
    let names = [(Switch::Silent, l.t("Do not disturb", "عدم الإزعاج")), (Switch::QuietFocus, l.t("During focus", "أثناء التركيز"))];
    two_switches(app, c, below, names);
    crate::modes::draw(app, c, now, below + LOOK_ROW + 8.0);
}

// ---------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------

fn draw_calendar(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    let (vy, vm) = (app.calendar.view_year, app.calendar.view_month);
    let selected = (app.calendar.selected_y, app.calendar.selected_m, app.calendar.selected_d);
    let today = app.local_today();

    let cy = 66.0;
    c.fill_round(MARGIN, cy - 14.0, 28.0, 28.0, 14.0, p.control);
    icon_button(app, c, Hit::Tab(Panel::Home), icon::LEFT, MARGIN + 14.0, cy, 14.0, 11.0, true);
    let month = format!("{} {vy}", l.month(vm));
    let (month_x, month_w) = (MARGIN + 38.0, c.measure(&month, 15.0, 1));
    c.text(&month, month_x, cy - 11.0, month_w + 8.0, 22.0, 15.0, 1, p.text, Align::Left);
    let week = format!("{} {}", l.t("Week", "أسبوع"), iso_week_number(selected.0, selected.1, selected.2));
    c.text(&week, month_x + month_w + 9.0, cy - 8.5, 80.0, 18.0, 12.0, 0, p.text2, Align::Left);
    let right = page_w - MARGIN;
    icon_button(app, c, Hit::CalNext, icon::RIGHT, right - 14.0, cy, 13.0, 11.0, true);
    button(app, c, Hit::CalToday, l.t("Today", "اليوم"), Kind::Usual, right - 32.0 - 62.0, cy - 13.0, 62.0, 26.0);
    icon_button(app, c, Hit::CalPrev, icon::LEFT, right - 112.0, cy, 13.0, 11.0, true);

    let col_w = inner / 7.0;
    for col in 0..7 {
        let x = MARGIN + col as f32 * col_w;
        c.text(l.weekday_short(col), x, 84.0, col_w, 16.0, 11.0, 1, p.text2, Align::Center);
    }
    let (grid_y, row_h) = (102.0, 30.0);
    let (gy, gm, gd) = add_days(vy, vm, 1, -(weekday(vy, vm, 1) as i32));
    for i in 0..42 {
        let day = add_days(gy, gm, gd, i);
        let (x, y) = (MARGIN + (i % 7) as f32 * col_w, grid_y + (i / 7) as f32 * row_h);
        let (cx, cy) = (x + col_w / 2.0, y + row_h / 2.0);
        let hit = Hit::CalDay(day.0, day.1, day.2);
        let r = 13.5;
        let mut weight = 1;
        let color = if day == selected {
            c.fill_round(cx - r, cy - r, r * 2.0, r * 2.0, r, p.accent);
            p.on_accent
        } else if day == today {
            c.stroke_round(cx - r + 0.6, cy - r + 0.6, r * 2.0 - 1.2, r * 2.0 - 1.2, r - 0.6, 1.3, p.accent);
            p.text
        } else {
            if app.hover_hit == Some(hit) {
                c.fill_round(cx - r, cy - r, r * 2.0, r * 2.0, r, p.control);
            }
            weight = 0;
            if day.1 == vm { p.text } else { p.text3 }
        };
        c.text(&day.2.to_string(), cx - 16.0, cy - 10.0, 32.0, 20.0, 12.5, weight, color, Align::Center);
        add_hit(app, hit, x, y, col_w, row_h);
    }
}

// ---------------------------------------------------------------------------
// Copies
// ---------------------------------------------------------------------------

/// Height of one copy. The rest of `CLIP_PITCH` is the space to the next.
const CLIP_H: f32 = 41.5;

/// Numbers of the entries that are at least partly visible.
pub fn list_in_view(app: &App) -> std::ops::Range<usize> {
    let (pitch, (_, view)) = (app.list_pitch(), app.list_area());
    let first = (app.list_y / pitch).max(0.0) as usize;
    first..first + (view / pitch) as usize + 2
}

/// The way back, on a page whose content is switched off.
fn switch_on(app: &mut App, c: &mut Canvas, which: Switch) {
    let (label, x) = (app.t("Switch on", "تشغيل"), (app.page_w() - 120.0) / 2.0);
    button(app, c, Hit::Switch(which), label, Kind::Main, x, 162.0, 120.0, 30.0);
}

/// Deletes the whole list with a second click.
fn clear_button(app: &mut App, c: &mut Canvas, hit: Hit) {
    let sure = app.armed.is_some_and(|(armed, _)| armed == hit);
    let (label, kind) = if sure { (app.t("Delete all?", "حذف الكل؟"), Kind::Sure) } else { (app.t("Clear", "مسح"), Kind::Usual) };
    let left = app.page_w() - MARGIN - 84.0;
    button(app, c, hit, label, kind, left, 52.0, 84.0, 28.0);
}

/// Shows where the list is, and moves it.
pub fn scroll_bar(app: &mut App, c: &mut Canvas) {
    let (p, page_w, all, (top, view)) = (app.palette, app.page_w(), app.list_height(), app.list_area());
    if all <= view {
        return;
    }
    let size = (view * view / all).max(24.0);
    let y = top + (view - size) * app.list_y / (all - view);
    let held = app.hover_hit == Some(Hit::ListBar) || app.drag == Some(Drag::ListBar);
    let w = if held { 5.0 } else { 3.0 };
    c.fill_round(page_w - 6.0 - w / 2.0, y, w, size, w / 2.0, if held { p.text2 } else { p.text3 });
    add_hit(app, Hit::ListBar, page_w - MARGIN, top, MARGIN, view);
}

/// A small icon at the end of a row. `cy` is the middle of the icon, and the
/// row is visible from `from` to `to`.
#[allow(clippy::too_many_arguments)]
pub fn row_button(app: &mut App, c: &mut Canvas, hit: Hit, sign: char, color: u32, cx: f32, cy: f32, from: f32, to: f32) {
    let p = app.palette;
    let on = app.hover_hit == Some(hit);
    if on {
        c.fill_round(cx - 13.0, cy - 13.0, 26.0, 26.0, 13.0, p.control_hover);
    }
    c.icon(sign, cx, cy, 13.0, if on { p.text } else { color });
    add_hit(app, hit, cx - 14.0, from, 28.0, to - from);
}

/// Does the marker of the field on the page show at the moment?
pub fn caret(app: &App, now: Instant) -> bool {
    let written = app.searching || app.drafts();
    written && app.focused && now.duration_since(app.started).as_millis() / 500 % 2 == 0
}

/// A line to write in. `hint` stands in it until something is written, and `end`
/// is a button at its end.
pub struct Field<'a> {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub sign: char,
    pub hint: &'a str,
    pub text: &'a str,
    pub hit: Hit,
    pub end: Option<(Hit, char)>,
    /// This is the field that the keyboard writes in now.
    pub active: bool,
}

pub const FIELD_H: f32 = 30.0;

pub fn field(app: &mut App, c: &mut Canvas, now: Instant, f: Field) {
    let (p, cy) = (app.palette, f.y + f.h / 2.0);
    c.fill_round(f.x, f.y, f.w, f.h, f.h / 2.0, p.control);
    if f.active && app.focused {
        c.stroke_round(f.x + 0.6, f.y + 0.6, f.w - 1.2, f.h - 1.2, f.h / 2.0 - 0.6, 1.2, p.accent);
    }
    // What is said is written here.
    let (sign, color) = if app.talk.stage.is_some() && app.focused { (icon::MIC, p.accent) } else { (f.sign, p.text2) };
    c.icon(sign, f.x + 17.0, cy, 12.5, color);
    let (x, w) = (f.x + 32.0, f.w - 32.0 - 34.0);
    if f.text.is_empty() {
        c.text(f.hint, x + 4.0, cy - 10.0, w, 20.0, 12.5, 0, p.text3, Align::Left);
    }
    // The end of a long text is what someone is writing.
    let long = c.measure(f.text, 13.0, 1) > w;
    let shown = if long { last_part(c, f.text, w) } else { f.text };
    c.text(shown, x, cy - 10.0, w + 2.0, 20.0, 13.0, 1, p.text, Align::Left);
    if f.active && caret(app, now) {
        // At the end of what was written, which is on the left in Arabic.
        let along = !shown.is_empty() && is_rtl(shown) == app.settings.language.rtl();
        let end = if along { c.measure(shown, 13.0, 1).min(w) + 1.0 } else { -1.0 };
        c.fill_rect(x + end, cy - 7.5, 1.3, 15.0, p.accent);
    }
    add_hit(app, f.hit, f.x, f.y - 1.0, f.w - 34.0, f.h + 2.0);
    if let Some((hit, sign)) = f.end {
        icon_button(app, c, hit, sign, f.x + f.w - 15.0, cy, 10.0, 10.0, true);
    }
}

/// As many of the last letters as there is room for.
fn last_part<'a>(c: &mut Canvas, text: &'a str, w: f32) -> &'a str {
    let starts: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let first = starts.partition_point(|at| c.measure(&text[*at..], 13.0, 1) > w);
    starts.get(first).map_or("", |at| &text[*at..])
}

/// Takes the place of the filter while someone searches.
fn search_field(app: &mut App, c: &mut Canvas, now: Instant, left: f32, wide: f32, hint: &str) {
    let text = app.search.clone();
    // The list of installed apps always has its field, so there is only the text to remove.
    let end = (!app.adding || !text.is_empty()).then_some((Hit::SearchClose, icon::CLOSE));
    field(app, c, now, Field { x: left, y: 52.0, w: wide, h: 28.0, sign: icon::SEARCH, hint, text: &text, hit: Hit::Search, end, active: true });
}

/// What is written on a copy: its name, and what it is.
fn clip_texts(clip: &ClipInfo, l: Language) -> (&str, String) {
    match clip.kind {
        ClipKind::Text => (&clip.label, l.t("Text", "نص").to_string()),
        ClipKind::Files => {
            let count = clip.detail.split(' ').next().and_then(|n| n.parse().ok());
            (&clip.label, l.files(count.unwrap_or(1)))
        }
        // The marks keep width and height in this order between Arabic words.
        kind => {
            let name = if kind == ClipKind::Screenshot { l.t("Screenshot", "لقطة شاشة") } else { l.t("Picture", "صورة") };
            (name, if l.rtl() { format!("\u{200E}{}\u{200E}", clip.detail) } else { clip.detail.clone() })
        }
    }
}

/// A round button with a sign on a disc of its own.
pub fn small_button(app: &mut App, c: &mut Canvas, hit: Hit, sign: char, cx: f32, cy: f32, color: u32) {
    let p = app.palette;
    let on = app.hover_hit == Some(hit);
    c.fill_round(cx - 14.0, cy - 14.0, 28.0, 28.0, 14.0, if on { p.control_hover } else { p.control });
    c.icon(sign, cx, cy, 13.0, color);
    add_hit(app, hit, cx - 15.5, cy - 16.0, 31.0, 32.0);
}

/// Keep what is copied, and tell about it. Both stand where the copies are.
fn clip_switches(app: &mut App, c: &mut Canvas, cy: f32) {
    let (p, right) = (app.palette, app.page_w() - MARGIN - 14.0);
    let color = |on: bool| if on { p.accent } else { p.text3 };
    let (kept, told) = (app.settings.clips, app.settings.copied);
    small_button(app, c, Hit::Switch(Switch::Clips), icon::POWER, right - 64.0, cy, color(kept));
    let bell = if told { icon::BELL } else { icon::BELL_OFF };
    small_button(app, c, Hit::Switch(Switch::Copied), bell, right - 32.0, cy, color(told));
}

fn draw_clips(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    if app.clips.is_empty() {
        let (line, hint) = if app.settings.clips {
            let hint = "Copy something or take a screenshot, and it is kept here.";
            (l.t("Nothing here yet", "لا يوجد شيء بعد"), l.t(hint, "انسخ شيئًا أو التقط صورة للشاشة وستُحفظ هنا."))
        } else {
            let hint = "Nothing that you copy is kept.";
            (l.t("Saving is switched off", "الحفظ متوقف"), l.t(hint, "لا يُحفظ أي شيء تنسخه."))
        };
        empty(app, c, icon::COPIES, line, hint, EMPTY_Y);
        if app.settings.clips {
            clip_switches(app, c, 66.0);
        } else {
            switch_on(app, c, Switch::Clips);
        }
        return;
    }

    if app.searching {
        let hint = l.t("Write a word…", "اكتب كلمة…");
        search_field(app, c, now, MARGIN, inner, hint);
    } else {
        c.fill_round(MARGIN, 52.0, 28.0, 28.0, 14.0, p.control);
        icon_button(app, c, Hit::Search, icon::SEARCH, MARGIN + 14.0, 66.0, 14.0, 13.0, true);
        let sure = app.armed.is_some_and(|(hit, _)| hit == Hit::ClipsClear);
        if sure {
            clear_button(app, c, Hit::ClipsClear);
        } else {
            clip_switches(app, c, 66.0);
            // Pinned copies are not deleted, so there may be nothing to clear.
            if app.clips.iter().any(|c| !c.pinned) {
                small_button(app, c, Hit::ClipsClear, icon::TRASH, page_w - MARGIN - 14.0, 66.0, p.text);
            }
        }
        let (x, w) = (MARGIN + 34.0, inner - 34.0 - 3.0 * 32.0 - 2.0);
        let told = match app.hover_hit {
            Some(Hit::Switch(which @ (Switch::Clips | Switch::Copied))) => {
                let on = app.switched_on(which);
                Some(match which {
                    Switch::Clips if on => l.t("Copies are kept", "تُحفظ كل النسخ"),
                    Switch::Clips => l.t("Nothing is kept", "لا يُحفظ شيء"),
                    _ if on => l.t("The island tells about copies", "تظهر رسالة عند النسخ"),
                    _ => l.t("No message about copies", "بدون رسالة عند النسخ"),
                })
            }
            _ => None,
        };
        if let Some(told) = told {
            // What the button under the mouse stands for.
            c.fill_round(x, 52.0, w, 28.0, 14.0, p.control);
            c.text(told, x + 8.0, 56.0, w - 16.0, 20.0, 12.0, 1, p.text, Align::Center);
        } else {
            let choices: Vec<_> = Filter::ALL.iter().map(|f| (Hit::Filter(*f), f.name(l))).collect();
            segments(app, c, &choices, Some(app.clips_filter as usize), x, 52.0, w, 28.0, true);
        }
    }

    let (range, now) = (list_in_view(app), unix_ms());
    let rows: Vec<_> = app.shown_clips().cloned().enumerate().skip(range.start).take(range.len()).collect();
    if rows.is_empty() && app.is_searched() {
        let hint = l.t("Try another word.", "جرّب كلمة أخرى.");
        empty(app, c, icon::SEARCH, l.t("Nothing found", "لا توجد نتائج"), hint, 160.0);
        return;
    }
    if rows.is_empty() {
        let name = app.clips_filter.name(l);
        let line = match l {
            Language::English => format!("No {} yet", name.to_lowercase()),
            Language::Arabic => format!("لا توجد {name} بعد"),
        };
        empty(app, c, icon::COPIES, &line, l.t("They appear here as soon as you copy some.", "ستظهر هنا فور نسخها."), 160.0);
        return;
    }
    // Less than the whole view while the island is still growing.
    let view = LIST_VIEW.min(app.island_h - LIST_TOP);
    c.clip_view(MARGIN, LIST_TOP, inner, view);
    for (i, clip) in rows {
        let y = LIST_TOP + i as f32 * CLIP_PITCH - app.list_y;
        let (from, to) = (y.max(LIST_TOP), (y + CLIP_PITCH).min(LIST_TOP + LIST_VIEW));
        if to - from < 1.0 {
            continue;
        }
        let (open, delete, pin) = (Hit::Clip(clip.id), Hit::ClipDelete(clip.id), Hit::ClipPin(clip.id));
        let hovered = app.hover_hit.is_some_and(|hit| [open, delete, pin].contains(&hit));
        let chosen = app.selected == Some(i);
        c.fill_round(MARGIN, y, inner, CLIP_H, 12.0, if hovered || chosen { p.control } else { p.card });
        if chosen {
            c.stroke_round(MARGIN + 0.7, y + 0.7, inner - 1.4, CLIP_H - 1.4, 11.3, 1.4, p.accent);
        }

        let (tw, th) = CLIP_THUMB;
        let (tx, ty) = (MARGIN + 5.0, y + (CLIP_H - th) / 2.0);
        if clip.kind.is_image() && !app.clip_thumbs.contains_key(&clip.id) {
            app.clip_thumbs.insert(clip.id, None);
            app.workers.clips(ClipCmd::Thumb(clip.id));
        }
        if let Some(Some(thumb)) = app.clip_thumbs.get(&clip.id) {
            c.draw_picture(thumb, tx, ty, tw, th);
        } else {
            let sign = match clip.kind {
                ClipKind::Text => icon::TEXT,
                ClipKind::Files => icon::FILE,
                _ => icon::PICTURE,
            };
            c.icon(sign, tx + tw / 2.0, ty + th / 2.0, 17.0, p.text2);
        }

        let text_x = tx + tw + 9.0;
        let text_w = page_w - MARGIN - 66.0 - text_x;
        let (label, detail) = clip_texts(&clip, l);
        let label = app.found.get(&clip.id).and_then(|part| part.as_deref()).unwrap_or(label);
        c.text(label, text_x, y + 3.0, text_w, 19.0, 13.0, 1, p.text, Align::Left);
        let copied = app.clip_copied.is_some_and(|(id, _)| id == clip.id);
        let detail = format!("{detail} · {}", l.ago(now, clip.at));
        let (about, weight, color) = if copied { (l.t("Copied, now paste it", "تم النسخ، يمكنك اللصق الآن"), 1, p.green) } else { (detail.as_str(), 0, p.text2) };
        c.text(about, text_x, y + 20.5, text_w, 17.0, 11.0, weight, color, Align::Left);
        add_hit(app, open, MARGIN, from, inner, to - from);

        // A pinned copy has to be unpinned before it can be deleted.
        let (cx, cy) = (page_w - MARGIN - 20.0, y + CLIP_H / 2.0);
        if clip.pinned || hovered {
            let sign = match clip.pinned {
                true if app.hover_hit == Some(pin) => icon::UNPIN,
                true => icon::PINNED,
                false => icon::PIN,
            };
            row_button(app, c, pin, sign, if clip.pinned { p.accent } else { p.text2 }, cx, cy, from, to);
        }
        if hovered && !clip.pinned {
            row_button(app, c, delete, icon::TRASH, p.text2, cx - 28.0, cy, from, to);
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

// ---------------------------------------------------------------------------
// Apps
// ---------------------------------------------------------------------------

/// Height of one app that can be added. The rest of `PICK_PITCH` is the space
/// to the next.
const PICK_H: f32 = PICK_PITCH - 3.5;

pub fn program_icon(app: &mut App, c: &mut Canvas, program: &Program, large: bool, x: f32, y: f32) {
    let p = app.palette;
    let size = if large { PROGRAM_ICON.1 } else { PROGRAM_ICON.0 };
    app.ask_for_icon(program, large);
    if let Some(Some(icon)) = app.program_icons.get(&(program.id, large)) {
        c.draw_picture(icon, x, y, size, size);
    } else {
        c.icon(icon::APP, x + size / 2.0, y + size / 2.0, size * 0.62, p.text2);
    }
}

/// One app on the page: its icon and its name.
fn tile(app: &mut App, c: &mut Canvas, program: &Program, x: f32, y: f32) {
    let (p, size, tile_w) = (app.palette, PROGRAM_ICON.1, app.widths().1 / TILES as f32);
    let gone = app.gone.contains(&program.id);
    if gone && !app.settings.names {
        // Nobody would know which one it was.
        c.icon(icon::APP, x + tile_w / 2.0, y + 19.0, 18.0, p.text3);
        c.text(&program.name, x + 5.0, y + 32.0, tile_w - 10.0, 17.0, 11.0, 0, p.text3, Align::Center);
    } else if gone {
        c.icon(icon::APP, x + tile_w / 2.0, y + 7.0 + size / 2.0, size * 0.62, p.text3);
    } else {
        program_icon(app, c, program, true, x + (tile_w - size) / 2.0, y + 7.0);
    }
    if app.settings.names {
        let color = if gone { p.text3 } else { p.text };
        c.text(&program.name, x + 5.0, y + 51.0, tile_w - 10.0, 17.0, 11.0, 0, color, Align::Center);
    }
}

fn draw_programs(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();
    let (tile_w, tile_h) = (inner / TILES as f32, app.tile_h());

    if app.programs.is_empty() {
        let hint = l.t("Add the ones that you use most.", "أضف ما تستخدمه أكثر من غيره.");
        empty(app, c, icon::APPS, l.t("Open your apps from here", "افتح برامجك من هنا"), hint, EMPTY_Y);
        button(app, c, Hit::ProgramsAdd, l.t("Add apps", "إضافة برامج"), Kind::Main, (page_w - 136.0) / 2.0, 166.0, 136.0, 32.0);
        return;
    }
    let pulled = if let Some(Drag::Program(id)) = app.drag { Some(id) } else { None };
    let (range, (top, view)) = (list_in_view(app), app.list_area());
    c.clip_view(MARGIN, top, inner, view.min(app.island_h - top));
    for i in range.start * TILES..(range.end * TILES).min(app.programs.len() + 1) {
        let (x, y) = (MARGIN + (i % TILES) as f32 * tile_w, top + (i / TILES) as f32 * tile_h - app.list_y);
        let (from, to) = (y.max(top), (y + tile_h).min(top + view));
        if to - from < 1.0 {
            continue;
        }
        let program = app.programs.get(i).cloned();
        let hit = program.as_ref().map_or(Hit::ProgramsAdd, |program| Hit::Program(program.id));
        let remove = program.as_ref().map(|program| Hit::ProgramRemove(program.id));
        let hovered = pulled.is_none() && app.hover_hit.is_some_and(|on| on == hit || Some(on) == remove);
        let (w, h) = (tile_w - 4.0, tile_h - 4.0);
        if hovered || (program.is_some() && program.as_ref().map(|p| p.id) == pulled) {
            c.fill_round(x + 2.0, y, w, h, 14.0, p.control);
        }
        if app.selected == Some(i) {
            c.stroke_round(x + 2.7, y + 0.7, w - 1.4, h - 1.4, 13.3, 1.4, p.accent);
        }
        add_hit(app, hit, x, from, tile_w, to - from);
        let Some(program) = program else {
            let (size, left) = (PROGRAM_ICON.1, x + (tile_w - PROGRAM_ICON.1) / 2.0);
            c.fill_round(left, y + 7.0, size, size, 12.0, if hovered { p.control_hover } else { p.control });
            c.icon(icon::ADD, left + size / 2.0, y + 7.0 + size / 2.0, 15.0, p.text);
            if app.settings.names {
                c.text(l.t("Add", "إضافة"), x + 5.0, y + 51.0, tile_w - 10.0, 17.0, 11.0, 0, p.text2, Align::Center);
            }
            continue;
        };
        if pulled == Some(program.id) {
            continue; // It is with the mouse.
        }
        tile(app, c, &program, x, y);
        if hovered {
            let (cx, cy) = (x + tile_w - 13.0, y + 11.0);
            let on = app.hover_hit == remove;
            c.fill_circle(cx, cy, 8.5, if on { p.red } else { p.control_hover });
            c.icon(icon::CLOSE, cx, cy, 7.5, if on { theme::on(p.red) } else { p.text });
            let (from, to) = ((y - 1.0).max(top), (y + 23.0).min(top + view));
            if to > from {
                add_hit(app, Hit::ProgramRemove(program.id), x + tile_w - 26.0, from, 25.0, to - from);
            }
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
    if let Some(program) = app.programs.iter().find(|program| Some(program.id) == pulled).cloned() {
        // The canvas turns it around again on a page that reads from the right.
        let (x, y) = app.drag_at;
        let x = if app.mirrored { page_w - x } else { x };
        program_icon(app, c, &program, true, x - PROGRAM_ICON.1 / 2.0, y - PROGRAM_ICON.1 / 2.0);
    }
}

/// Everything that is installed, to add it with a click.
fn draw_installed(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    c.fill_round(MARGIN, 52.0, 28.0, 28.0, 14.0, p.control);
    icon_button(app, c, Hit::ProgramsBack, icon::LEFT, MARGIN + 14.0, 66.0, 14.0, 11.0, true);
    let browse = 92.0;
    search_field(app, c, now, MARGIN + 34.0, inner - 34.0 - browse - 6.0, l.t("Search your apps…", "ابحث في برامجك…"));
    button(app, c, Hit::ProgramsBrowse, l.t("From disk…", "من الجهاز…"), Kind::Usual, page_w - MARGIN - browse, 52.0, browse, 28.0);

    let range = list_in_view(app);
    let rows: Vec<Program> = app.shown_programs().skip(range.start).take(range.len()).cloned().collect();
    if rows.is_empty() {
        let (line, hint) = if app.installed.is_none() {
            (l.t("Looking for your apps…", "جارٍ البحث عن برامجك…"), "")
        } else {
            let hint = l.t("Another name, or look for it with \"From disk\".", "جرّب اسمًا آخر، أو ابحث عنه بزر «من الجهاز».");
            (l.t("Nothing found", "لا توجد نتائج"), hint)
        };
        empty(app, c, icon::APPS, line, hint, 160.0);
        return;
    }
    c.clip_view(MARGIN, LIST_TOP, inner, LIST_VIEW.min(app.island_h - LIST_TOP));
    for (i, program) in rows.into_iter().enumerate().map(|(i, program)| (i + range.start, program)) {
        let y = LIST_TOP + i as f32 * PICK_PITCH - app.list_y;
        let (from, to) = (y.max(LIST_TOP), (y + PICK_PITCH).min(LIST_TOP + LIST_VIEW));
        if to - from < 1.0 {
            continue;
        }
        let (hit, added) = (Hit::ProgramPick(program.id), app.is_added(program.id));
        let (hovered, chosen) = (app.hover_hit == Some(hit), app.selected == Some(i));
        c.fill_round(MARGIN, y, inner, PICK_H, 11.0, if hovered || chosen { p.control } else { p.card });
        if chosen {
            c.stroke_round(MARGIN + 0.7, y + 0.7, inner - 1.4, PICK_H - 1.4, 10.3, 1.4, p.accent);
        }
        let size = PROGRAM_ICON.0;
        program_icon(app, c, &program, false, MARGIN + 9.0, y + (PICK_H - size) / 2.0);
        let x = MARGIN + 9.0 + size + 11.0;
        c.text(&program.name, x, y + PICK_H / 2.0 - 10.0, page_w - MARGIN - 44.0 - x, 20.0, 13.0, 1, p.text, Align::Left);
        let (sign, color) = match added {
            true if hovered => (icon::REMOVE, p.text),
            true => (icon::ADDED, p.accent),
            false => (icon::ADD, if hovered { p.text } else { p.text3 }),
        };
        c.icon(sign, page_w - MARGIN - 20.0, y + PICK_H / 2.0, 13.0, color);
        add_hit(app, hit, MARGIN, from, inner, to - from);
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

// ---------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------

/// Height of one notification. The rest of `NOTICE_PITCH` is the space to the next.
const NOTICE_H: f32 = NOTICE_PITCH - 4.5;

fn draw_notices(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    if app.notices.is_empty() {
        let (line, hint) = if !app.settings.notices {
            let hint = "Settings, Alerts switches them on again.";
            (l.t("Notifications are switched off", "الإشعارات متوقفة"), l.t(hint, "يمكنك تشغيلها من الإعدادات، التنبيهات."))
        } else if app.notices_blocked {
            let hint = "Settings, Alerts shows how to allow it.";
            (l.t("Windows does not allow it", "ويندوز يمنع قراءة الإشعارات"), l.t(hint, "يمكنك السماح بها من الإعدادات، التنبيهات."))
        } else {
            let hint = "They are listed here, also those you missed in a game.";
            (l.t("No notifications yet", "لا توجد إشعارات بعد"), l.t(hint, "ستجدها هنا، ومعها ما فاتك أثناء اللعب."))
        };
        empty(app, c, icon::BELL, line, hint, EMPTY_Y);
        return;
    }

    let choices = [(Hit::Missed(false), l.t("All", "الكل")), (Hit::Missed(true), l.t("Missed", "ما فاتك"))];
    segments(app, c, &choices, Some(app.missed_only as usize), MARGIN, 52.0, 180.0, 28.0, true);
    clear_button(app, c, Hit::NoticesClear);

    let (range, now) = (list_in_view(app), unix_ms());
    let count = app.shown_notices().count();
    if count == 0 {
        let hint = l.t("What comes in a game or while you are away is here.", "هنا ما يصل أثناء اللعب أو وأنت بعيد عن الجهاز.");
        empty(app, c, icon::BELL, l.t("You missed nothing", "لم يفتك شيء"), hint, 160.0);
        return;
    }
    let view = LIST_VIEW.min(app.island_h - LIST_TOP);
    c.clip_view(MARGIN, LIST_TOP, inner, view);
    for i in range.start..range.end.min(count) {
        let y = LIST_TOP + i as f32 * NOTICE_PITCH - app.list_y;
        let (from, to) = (y.max(LIST_TOP), (y + NOTICE_PITCH).min(LIST_TOP + LIST_VIEW));
        let Some(kept) = app.shown_notices().nth(i).filter(|_| to - from >= 1.0) else { continue };
        let (n, icon, sign, unread) = (kept.notice.clone(), kept.icon.clone(), kept.sign, kept.unread);
        let (open, delete, ago) = (Hit::Notice(kept.id), Hit::NoticeDelete(kept.id), l.ago(now, kept.at));
        let hovered = app.hover_hit == Some(open) || app.hover_hit == Some(delete);
        c.fill_round(MARGIN, y, inner, NOTICE_H, 12.0, if hovered { p.control } else { p.card });

        let (ix, iy) = (MARGIN + 10.0, y + (NOTICE_H - NOTICE_ICON) / 2.0);
        match &icon {
            Some(icon) => c.draw_picture(icon, ix, iy, NOTICE_ICON, NOTICE_ICON),
            None => {
                c.fill_round(ix, iy, NOTICE_ICON, NOTICE_ICON, 9.0, p.control);
                c.icon(sign, ix + NOTICE_ICON / 2.0, iy + NOTICE_ICON / 2.0, 16.0, p.text2);
            }
        }
        if unread {
            c.fill_circle(ix + NOTICE_ICON - 1.0, iy + 1.0, 4.2, p.accent);
        }

        // The name of the program, unless the title already tells it.
        let x = ix + NOTICE_ICON + 11.0;
        let right = page_w - MARGIN - 12.0;
        let about = if n.app.is_empty() || n.app == n.title { ago } else { format!("{} · {ago}", n.app) };
        let about_w = (c.measure(&about, 10.5, 0) + 1.0).min(150.0);
        let title_y = if n.body.is_empty() { y + 17.0 } else { y + 3.5 };
        c.text(&n.title, x, title_y, right - about_w - 10.0 - x, 19.0, 13.0, 1, p.text, Align::Left);
        c.text(&about, right - about_w, title_y, about_w, 19.0, 10.5, 0, p.text2, Align::Right);
        c.text_wrap(&n.body, x, y + 21.0, right - 22.0 - x, 32.0, 11.5, 0, p.text2);
        add_hit(app, open, MARGIN, from, inner, to - from);
        if hovered {
            row_button(app, c, delete, icon::TRASH, p.text2, right - 7.0, y + 37.0, (y + 23.0).clamp(from, to), to);
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

// ---------------------------------------------------------------------------
// Looks
// ---------------------------------------------------------------------------

fn draw_looks(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    // The wallpapers come after the looks.
    let mut choices: Vec<_> = (0..GROUPS.len()).map(|i| (Hit::Group(i), group_name(i, l))).collect();
    choices.push((Hit::Group(GROUPS.len()), l.t("Desktop", "خلفيات")));
    segments(app, c, &choices, Some(app.group), MARGIN, 52.0, inner, 28.0, true);
    if app.group == GROUPS.len() {
        return crate::desk::draw(app, c);
    }

    // Samples that look like the island itself.
    let (time, _) = app.clock_strings();
    let (cell_w, cell_h) = (inner / 4.0, 62.0);
    let (w, h) = (80.0, 34.0);
    for n in 0..GROUP {
        let i = GROUPS[app.group].1 + n;
        let theme = &THEMES[i];
        let own = Palette::new(i);
        let plain = Look::plain(own.bg, own.edge);
        // The chosen one wears the colour of the song, like the island.
        let worn = app.look().copied().filter(|_| i == app.settings.theme);
        let own = if worn.is_some() { p } else { own };
        let look = worn.as_ref().or(theme.look).unwrap_or(&plain);
        let (x, y) = (MARGIN + (n % 4) as f32 * cell_w, 88.0 + (n / 4) as f32 * cell_h);
        let (px, py) = (x + (cell_w - w) / 2.0, y + 5.0);
        let r = ui::sample(app, c, look, own, px, py, w, h, false);
        c.text(&time, px, py + 7.0, w, 20.0, 12.5, 1, own.text, Align::Center);
        let hit = Hit::Color(i);
        let chosen = i == app.settings.theme;
        if chosen || app.hover_hit == Some(hit) {
            let r = (r + 3.0) / c.soft.max(0.01);
            c.stroke_round(px - 3.0, py - 3.0, w + 6.0, h + 6.0, r, 1.8, if chosen { p.accent } else { p.text3 });
        }
        let (weight, color) = if chosen { (1, p.text) } else { (0, p.text2) };
        c.text(theme_name(i, l), x, y + 42.0, cell_w, 16.0, 11.0, weight, color, Align::Center);
        add_hit(app, hit, x, y, cell_w, cell_h);
    }

    let top = 280.0;
    card(c, p, MARGIN, top, inner, 4.0 * LOOK_ROW);
    let rows = [
        (l.t("Corners", "الزوايا"), None),
        (l.t("Colour of the album cover", "لون من غلاف الأغنية"), Some(Switch::Dye)),
        (l.t("Bars move with the sound", "موجات تتحرك مع الصوت"), Some(Switch::Waves)),
        (l.t("Moving themes", "ثيمات متحركة"), Some(Switch::Motion)),
    ];
    for (i, (name, which)) in rows.into_iter().enumerate() {
        let (y, cy) = (top + i as f32 * LOOK_ROW, top + (i as f32 + 0.5) * LOOK_ROW);
        if i > 0 {
            c.fill_rect(MARGIN + 14.0, y, inner - 14.0, 1.0, p.hair);
        }
        let w = if which.is_some() { inner - 80.0 } else { 90.0 };
        c.text(name, MARGIN + 14.0, cy - 10.0, w, 20.0, 13.0, 1, p.text, Align::Left);
        match which {
            None => pick(app, c, Pick::Corners, page_w - MARGIN - 4.0, cy, 256.0),
            Some(which) => {
                switch(app, c, which, app.switched_on(which), page_w - MARGIN - 12.0 - SWITCH_W, cy);
                add_hit(app, Hit::Switch(which), MARGIN, y, inner, LOOK_ROW);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

const ROW_H: f32 = 46.0;
pub const LEFT: f32 = 18.0;
const RAIL: f32 = H_SHEET - 14.0;
const PARTS: [(char, &str, &str); ABOUT + 1] = [
    (icon::SETTINGS, "Basics", "الأساسيات"),
    (icon::SIZE, "Island", "الجزيرة"),
    (icon::APPS, "App rules", "سلوك البرامج"),
    (icon::BELL, "Alerts", "التنبيهات"),
    (icon::GAMEPAD, "Games", "الألعاب"),
    (icon::STAR, "Extras", "المزايا"),
    (icon::WINDOW, "Desktop", "سطح المكتب"),
    (icon::MIC, "Voice", "الصوت"),
    (icon::PIN, "Dock", "الدوك"),
    (icon::INFO, "About", "حول"),
];
/// The numbers of a game that can be chosen, below the rows about games: their
/// order, then all of them.
const NUMBERS_H: f32 = 10.0 + PLACE_H + 10.0 + 58.0 + 10.0;
const PLACE_H: f32 = 40.0;
/// A picture of the folded island stands above the rows that change its shape.
const STAGE_TOP: f32 = 56.0;
const STAGE_H: f32 = 56.0;

fn rows_top(section: usize) -> f32 {
    STAGE_TOP + if matches!(section, ISLAND | DOCK | DESKTOP) { STAGE_H + 8.0 } else { 0.0 }
}

/// Length of the slider of a `Measure`, the space from its end to the right edge
/// of the page, and the width of the number that stands there.
const TRACK_W: f32 = 118.0;
const TRACK_END: f32 = MARGIN + 12.0 + NUMBER_W + 12.0;
const NUMBER_W: f32 = 46.0;

/// Distance of the knob from the middle of the island with these settings, on a
/// screen that enlarges nothing.
pub fn knob(which: Measure, settings: &Settings) -> f32 {
    let left = TRACK_W * (1.0 - which.place(settings.measured(which)));
    (W_SHEET / 2.0 - TRACK_END - left) * settings.scale()
}

// A single overview, with direct access to the two appearance editors.
pub fn draw_parts(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l, (w, _)) = (app.palette, app.settings.language, app.widths());
    if app.settings_index {
        c.text(l.t("Settings", "الإعدادات"), LEFT + 4.0, 8.0, 300.0, 43.0, 26.0, 1, p.text, Align::Left);
    } else {
        let (_, name, arabic) = PARTS[app.section];
        let (name,arabic) = if app.cursor_options { ("Glide cursor","مؤشر Glide") } else { (name,arabic) };
        let hit = if app.cursor_options { Hit::CursorOptions } else { Hit::SettingsIndex };
        let hot = app.hover_hit == Some(hit);
        c.fill_circle(LEFT+18.0,27.0,16.0,if hot {p.control} else {p.card});
        c.icon(icon::LEFT,LEFT+18.0,27.0,14.0,p.text);
        c.text(if app.cursor_options { l.t("Desktop","سطح المكتب") } else { l.t("Settings", "الإعدادات") },LEFT+43.0,12.0,90.0,30.0,14.0,1,if hot {p.text}else{p.text2},Align::Left);
        add_hit(app,hit,LEFT,7.0,120.0,40.0);
        c.icon(icon::RIGHT,LEFT+121.0,27.0,10.0,p.text3);
        c.text(l.t(name,arabic),LEFT+140.0,7.0,278.0,38.0,22.0,1,p.text,Align::Left);
    }
    if app.settings.pulse {
        let time = if crate::widgets::pulse(app, now).is_some() {
            format_countdown(app.timer_remaining_ms(now) as u128)
        } else { app.hour_and_minute().to_string() };
        c.text(&time, w - 158.0, 14.0, 92.0, 24.0, 13.0, 1, p.text2, Align::Right);
    }
    icon_button(app, c, Hit::Close, icon::CLOSE, w - 31.0, 26.0, 15.0, 13.0, true);
}

fn overview(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l, (_, inner)) = (app.palette, app.settings.language, app.widths());
    let landscape = 316.0;
    let x = LEFT;
    let middle = x + landscape * 0.5;
    let shape_hot = app.hover_hit == Some(Hit::Section(ISLAND));
    let dock_hot = app.hover_hit == Some(Hit::Section(DOCK));
    // One miniature desktop. Its sky and its shelf are separate controls.
    c.fill_round(x,60.0,landscape,440.0,24.0,0xff101327);
    for j in 0..165 {
        let u = j as f32/165.0;
        c.fill_rect(x+1.0,92.0+u*360.0,landscape-2.0,3.0,
            theme::mix(0xff101327,0xff747ae6,(u*std::f32::consts::PI).sin().powi(2)*0.76));
    }
    for i in 0..72 {
        let dx = ((i*127+53)%280) as f32;
        let dy = ((i*i*13+61*i+9)%179) as f32;
        c.fill_circle(x+18.0+dx,81.0+dy,if i%9==0 {1.1}else{0.6},fade(0xffffffff,0.28+(i%5) as f32*0.10));
    }
    for j in 0..16 {
        c.fill_circle(middle+44.0,258.0,73.0-3.0*j as f32,0x0efeb8ff);
    }
    c.fill_circle(middle+44.0,258.0,26.0,0xfff6e6fc);
    for layer in 0..6 {
        let k = layer as f32;
        let mut points = [(0.0,0.0);68];
        for (j,pt) in points[..66].iter_mut().enumerate() {
            let u=j as f32/65.0;
            let y=259.0 + k*18.0 + 22.0*(u*5.0+k*1.3).sin()+8.0*(u*9.0-k).cos();
            *pt=(x+0.5+u*(landscape-1.0),y);
        }
        points[66]=(x+landscape-0.5,465.0);
        points[67]=(x+0.5,465.0);
        let tone = [0xff8586eb,0xff6066c9,0xff494da2,0xff303979,0xff202755,0xff101327][layer];
        c.fill_polygon(&points,tone);
        c.stroke_polyline(&points[..66],1.0,fade(0xffbdc8ff,0.40-k*0.055));
    }
    let white=0xfff9faff;
    for (section,y,title,subtitle,hot) in [
        (ISLAND,60.0,l.t("Island","الجزيرة"),l.t("Shape, color & position","الشكل واللون والمكان"),shape_hot),
        (DOCK,280.0,l.t("Dock","الدوك"),l.t("Apps, size & motion","البرامج والحجم والحركة"),dock_hot),
    ] {
        let by = if section == DOCK {420.0} else {78.0};
        if hot {c.fill_round(x+6.0,y+6.0,landscape-12.0,208.0,20.0,0x16ffffff);}
        c.text(title,x+20.0,by,210.0,32.0,22.0,1,white,Align::Left);
        c.text(subtitle,x+20.0,by+34.0,232.0,21.0,13.0,0,0xffcdd4f6,Align::Left);
        c.fill_circle(x+landscape-36.0,by+25.0,16.0,if hot {0xffffffff}else{0x24ffffff});
        c.icon(icon::RIGHT,x+landscape-36.0,by+25.0,12.0,if hot {0xff16182e}else{white});
        add_hit(app,Hit::Section(section),x,y,landscape,220.0);
    }
    same_way(app,c,x,landscape,|app,c,x| {
        let m=x+landscape*0.5;
        c.fill_round(m-91.0,158.0,182.0,43.0,21.5,0x33000000);
        c.fill_round(m-91.0,155.0,182.0,43.0,21.5,0xff090a10);
        c.stroke_round(m-90.5,155.5,181.0,42.0,21.0,1.0,0x40ffffff);
        c.text(&app.hour_and_minute(),m-82.0,162.0,83.0,28.0,15.0,1,white,Align::Center);
        for (i,h) in [7.,13.,19.,11.,23.,16.,9.,5.].into_iter().enumerate() {
            c.fill_round(m+21.0+i as f32*6.0,176.5-h/2.0,3.5,h,1.75,0xffafbaff);
        }
        crate::dock::preview(app,c,x,324.0,landscape,86.0,now);
    });
    c.stroke_round(x+0.5,60.5,landscape-1.0,439.0,23.5,1.0,0x35ffffff);
    let items = [
        (0,"Language, startup & shortcuts","اللغة والتشغيل والاختصارات"),
        (DESKTOP,"Cursor, clock & widgets","المؤشر والساعة والويدجز"),
        (ALERTS,"Notifications & sounds","الإشعارات والأصوات"),
        (WINDOWS,"Behavior for each app","سلوك كل برنامج"),
        (GAMES,"Frame rate & play time","معدل الإطارات ووقت اللعب"),
        (VOICE,"Microphone & commands","الميكروفون والأوامر"),
        (FEATURES,"Tools & quick actions","الأدوات والإجراءات السريعة"),
        (ABOUT,"Version & updates","الإصدار والتحديثات"),
    ];
    let col=x+landscape+15.0;
    let w=inner-landscape-15.0;
    for (slot,(i,en,ar)) in items.into_iter().enumerate() {
        let y=60.0+slot as f32*55.0;
        let hit=Hit::Section(i);
        let hot=app.hover_hit==Some(hit);
        let (sign,name,arabic)=PARTS[i];
        if hot { c.fill_round(col,y+1.0,w,53.0,14.0,fade(p.accent,0.12)); }
        if slot!=0 { c.fill_rect(col+49.0,y,w-61.0,1.0,fade(p.text,0.075)); }
        c.icon(sign,col+22.0,y+27.0,19.0,theme::mix(p.accent,p.text,if hot {0.05}else{0.40}));
        c.text(l.t(name,arabic),col+49.0,y+6.0,w-80.0,23.0,15.0,1,p.text,Align::Left);
        c.text(l.t(en,ar),col+49.0,y+28.0,w-80.0,19.0,12.0,0,p.text2,Align::Left);
        c.icon(icon::RIGHT,col+w-17.0,y+27.0,11.0,if hot {p.text}else{p.text3});
        add_hit(app,hit,col,y,w,55.0);
    }
}

fn stat_name(stat: Stat, l: Language) -> &'static str {
    match stat {
        Stat::Fps => "FPS",
        Stat::Low => l.t("1% low", "أقل 1%"),
        Stat::Cpu => "CPU",
        Stat::Gpu => "GPU",
        Stat::Heat => l.t("GPU °C", "حرارة GPU"),
        Stat::Ram => "RAM",
        Stat::Memory => "VRAM",
        Stat::Clock => l.t("Clock", "الساعة"),
        Stat::Played => l.t("Played", "وقت اللعب"),
    }
}

/// The places of the HUD from left to right, as in a game. The mouse moves a number
/// to another place.
fn draw_places(app: &mut App, c: &mut Canvas, x: f32, y: f32, w: f32) {
    const GAP: f32 = 6.0;
    let (p, l) = (app.palette, app.settings.language);
    app.stats_rect = RectF::new(x, y, w, PLACE_H);
    let step = (w + GAP) / Stats::MOST as f32;
    let one = step - GAP;
    let held = app.held_stat();
    let chosen: Vec<Stat> = app.settings.stats.iter().collect();
    for place in 0..Stats::MOST {
        let left = x + place as f32 * step;
        let number = (place + 1).to_string();
        let stat = chosen.get(place).copied();
        if stat.is_none() || held.is_some_and(|(held, _)| Some(held) == stat) {
            // Free, or on its way with the mouse.
            c.stroke_round(left + 0.5, y + 0.5, one - 1.0, PLACE_H - 1.0, 10.5, 1.0, p.track);
            c.text(&number, left, y + (PLACE_H - 20.0) / 2.0, one, 20.0, 12.0, 1, p.text3, Align::Center);
            continue;
        }
        let Some(stat) = stat else { continue };
        let hovered = app.hover_hit == Some(Hit::StatPlace(stat));
        place_tile(c, p, &number, stat_name(stat, l), left, y, one, if hovered { p.control_hover } else { p.control });
        add_hit(app, Hit::StatPlace(stat), left - GAP / 2.0, y - 2.0, step, PLACE_H + 4.0);
    }
    if let Some((stat, mouse)) = held {
        let left = (mouse - one / 2.0).clamp(x, x + w - one);
        let number = chosen.iter().position(|s| *s == stat).map_or(String::new(), |i| (i + 1).to_string());
        c.fill_round(left - 1.0, y, one + 2.0, PLACE_H + 1.5, 12.0, argb(60, 0, 0, 0));
        c.fill_round(left, y - 1.0, one, PLACE_H, 11.0, p.accent);
        c.text(&number, left, y + 2.0, one, 16.0, 11.0, 1, fade(p.on_accent, 0.75), Align::Center);
        c.text(stat_name(stat, l), left, y + 17.0, one, 18.0, 11.0, 1, p.on_accent, Align::Center);
    }
}

#[allow(clippy::too_many_arguments)]
fn place_tile(c: &mut Canvas, p: Palette, number: &str, name: &str, x: f32, y: f32, w: f32, back: u32) {
    c.fill_round(x, y, w, PLACE_H, 11.0, back);
    c.text(number, x, y + 3.0, w, 16.0, 11.0, 1, p.accent, Align::Center);
    c.text(name, x, y + 18.0, w, 18.0, 11.0, 1, p.text, Align::Center);
}

/// The numbers of a game: their order, and each on a button of its own.
fn draw_numbers(app: &mut App, c: &mut Canvas, top: f32) {
    let (p, l, (_, inner)) = (app.palette, app.settings.language, app.widths());
    card(c, p, LEFT, top, inner, NUMBERS_H);
    let wide = inner - 20.0;
    same_way(app, c, LEFT + 10.0, wide, |app, c, x| draw_places(app, c, x, top + 10.0, wide));
    let top = top + 10.0 + PLACE_H;
    let stats = app.settings.stats;
    for (row, chosen) in Stat::ALL.chunks(5).enumerate() {
        let (gap, room) = (6.0, inner - 20.0);
        let w = (room - gap * (chosen.len() - 1) as f32) / chosen.len() as f32;
        for (i, stat) in chosen.iter().enumerate() {
            let (x, y) = (LEFT + 10.0 + i as f32 * (w + gap), top + 10.0 + row as f32 * 32.0);
            let (on, hit) = (stats.has(*stat), Hit::Stat(*stat));
            let back = match app.hover_hit == Some(hit) {
                _ if on => p.accent,
                true => p.control_hover,
                false => p.control,
            };
            c.fill_round(x, y, w, 26.0, 13.0, back);
            let color = match on {
                true => p.on_accent,
                false if stats.is_full() => p.text3,
                false => p.text,
            };
            c.text(stat_name(*stat, l), x + 2.0, y + 3.0, w - 4.0, 20.0, 12.0, 1, color, Align::Center);
            add_hit(app, hit, x - 3.0, y - 3.0, w + 6.0, 32.0);
        }
    }
}

/// Distance between two games in the list of those that were played.
pub const GAME_PITCH: f32 = LIST_VIEW / 4.0;
const GAME_H: f32 = GAME_PITCH - 4.5;

/// How long the programs were in front today, in short.
fn screen_time_text(app: &App) -> String {
    let l = app.settings.language;
    let total = app.screen_time.total(app.local_day());
    if total < 60_000 {
        l.t("Nothing yet", "لا شيء بعد").to_string()
    } else {
        l.length((total + 30_000) / 60_000)
    }
}

/// Every shortcut and spoken command, with a field to search them.
fn draw_keys(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (_page_w, inner) = app.widths();
    small_button(app, c, Hit::Keys(false), icon::LEFT, LEFT + 14.0, 66.0, p.text);
    let query = app.key_query.clone();
    let (bx, bw) = (LEFT + 38.0, inner - 38.0 - 10.0);
    c.fill_round(bx, 52.0, bw, 28.0, 10.0, p.control);
    c.icon(icon::SEARCH, bx + 16.0, 66.0, 13.0, p.text2);
    if query.trim().is_empty() {
        c.text(l.t("Search keys and commands…", "ابحث في الأزرار والأوامر…"), bx + 30.0, 59.0, bw - 40.0, 18.0, 12.0, 0, p.text2, Align::Left);
    } else {
        c.text(&query, bx + 30.0, 59.0, bw - 40.0, 18.0, 12.5, 0, p.text, Align::Left);
    }
    let found = crate::keys::found(&app.settings, l, &app.key_query);
    if found.is_empty() {
        let (title, hint) = (l.t("Nothing found", "لا توجد نتائج"), l.t("Try another word.", "جرّب كلمة أخرى."));
        empty(app, c, icon::KEYBOARD, title, hint, EMPTY_Y + 22.0);
        return;
    }
    let range = list_in_view(app);
    let view = app.list_area().1;
    c.clip_view(LEFT, LIST_TOP, inner, view.min(app.island_h - LIST_TOP));
    for i in range.start..range.end.min(found.len()) {
        let y = LIST_TOP + i as f32 * GAME_PITCH - app.list_y;
        let (from, to) = (y.max(LIST_TOP), (y + GAME_PITCH).min(LIST_TOP + view));
        if to - from < 1.0 {
            continue;
        }
        let entry = &found[i];
        c.fill_round(LEFT, y, inner, GAME_H, 12.0, p.card);
        let how_w = (c.measure(&entry.how, 11.0, 0) + 22.0).min(inner * 0.45);
        let name_x = LEFT + 14.0 + if entry.voice { 24.0 } else { 0.0 };
        if entry.voice {
            c.icon(icon::MIC, LEFT + 24.0, y + GAME_H / 2.0, 14.0, p.text2);
        }
        let name_w = (LEFT + inner - 14.0 - how_w - 10.0 - name_x).max(10.0);
        c.text(&entry.name, name_x, y + 9.0, name_w, 20.0, 12.5, 1, p.text, Align::Left);
        c.text(&entry.how, LEFT + inner - 14.0 - how_w, y + 10.0, how_w, 20.0, 11.0, 0, p.text2, Align::Right);
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

/// What the user sat at today, the longest first.
fn draw_time(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();
    small_button(app, c, Hit::ScreenTime(false), icon::LEFT, LEFT + 14.0, 66.0, p.text);
    let day = app.local_day();
    let rows = app.screen_time.today(day);
    if rows.is_empty() {
        let hint = l.t("The island counts which app sits in front, and for how long.", "الجزيرة تحسب كل برنامج يقعد أمامك، وكم وقتًا.");
        empty(app, c, icon::CLOCK, l.t("Nothing yet today", "لا شيء اليوم بعد"), hint, EMPTY_Y + 22.0);
        return;
    }
    let minutes = |ms: u64| (ms + 30_000) / 60_000;
    let total = app.screen_time.total(day).max(1);
    let title = format!("{} · {}", l.t("Today", "اليوم"), l.length(minutes(total)));
    c.text(&title, LEFT + 40.0, 56.0, inner - 40.0 - 20.0, 20.0, 13.0, 1, p.text, Align::Left);

    let range = list_in_view(app);
    let view = app.list_area().1;
    c.clip_view(LEFT, LIST_TOP, inner, view.min(app.island_h - LIST_TOP));
    for i in range.start..range.end.min(rows.len()) {
        let y = LIST_TOP + i as f32 * GAME_PITCH - app.list_y;
        let (from, to) = (y.max(LIST_TOP), (y + GAME_PITCH).min(LIST_TOP + view));
        if to - from < 1.0 {
            continue;
        }
        let (name, ms) = &rows[i];
        c.fill_round(LEFT, y, inner, GAME_H, 12.0, p.card);
        let (left, right) = (LEFT + 14.0, page_w - MARGIN - 14.0);
        let tile = 26.0;
        let ty = y + (GAME_H - tile) / 2.0;
        c.fill_round(left, ty, tile, tile, 8.0, p.control);
        let letter = name.chars().next().and_then(|ch| ch.to_uppercase().next()).unwrap_or('?').to_string();
        c.text(&letter, left, ty + 5.0, tile, 18.0, 13.0, 1, p.text, Align::Center);
        let time = l.length(minutes(*ms));
        let time_w = c.measure(&time, 11.5, 1) + 2.0;
        let text_x = left + tile + 10.0;
        let text_w = (right - time_w - 10.0 - text_x).max(10.0);
        c.text(name, text_x, y + 8.0, text_w, 20.0, 13.0, 1, p.text, Align::Left);
        c.text(&time, right - time_w, y + 9.0, time_w, 20.0, 11.5, 0, p.text2, Align::Right);
        // How much of the whole day this program took.
        let bar_w = right - text_x;
        let share = (*ms as f32 / total as f32).clamp(0.0, 1.0);
        c.fill_round(text_x, y + 34.0, bar_w, 4.0, 2.0, p.track);
        c.fill_round(text_x, y + 34.0, (bar_w * share).max(3.0), 4.0, 2.0, p.accent);
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

fn games_played(app: &App) -> String {
    let l = app.settings.language;
    if app.games.is_empty() {
        return l.t("Nothing yet", "لا شيء بعد").to_string();
    }
    let seconds: u64 = app.games.iter().map(|g| g.seconds).sum();
    format!("{} · {}", l.games(app.games.len()), l.length(seconds / 60))
}

/// The games that were played, the last one first.
fn draw_games(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();
    small_button(app, c, Hit::History(false), icon::LEFT, LEFT + 14.0, 66.0, p.text);
    if app.games.is_empty() {
        let hint = l.t("Each game is here once you have closed it.", "ستجد هنا كل لعبة بعد أن تغلقها.");
        empty(app, c, icon::GAMEPAD, l.t("No games yet", "لا توجد ألعاب بعد"), hint, EMPTY_Y + 22.0);
        return;
    }
    c.text(&games_played(app), LEFT + 40.0, 56.0, inner - 40.0 - 94.0, 20.0, 13.0, 1, p.text, Align::Left);
    clear_button(app, c, Hit::GamesClear);

    let (range, now) = (list_in_view(app), unix_ms());
    let view = app.list_area().1;
    c.clip_view(LEFT, LIST_TOP, inner, view.min(app.island_h - LIST_TOP));
    for i in range.start..range.end.min(app.games.len()) {
        let y = LIST_TOP + i as f32 * GAME_PITCH - app.list_y;
        let (from, to) = (y.max(LIST_TOP), (y + GAME_PITCH).min(LIST_TOP + view));
        if to - from < 1.0 {
            continue;
        }
        let game = app.games[i].clone();
        let (row, delete) = (Hit::Game(game.ended), Hit::GameDelete(game.ended));
        c.fill_round(LEFT, y, inner, GAME_H, 12.0, p.card);
        add_hit(app, row, LEFT, from, inner, to - from);

        let (left, right) = (LEFT + 14.0, page_w - MARGIN - 14.0);
        let ago = l.ago(now, game.ended);
        let ago_w = c.measure(&ago, 11.0, 0) + 2.0;
        c.text(&game.name, left, y + 5.0, right - left - ago_w - 12.0, 20.0, 13.5, 1, p.text, Align::Left);
        if app.hover_hit == Some(row) || app.hover_hit == Some(delete) {
            row_button(app, c, delete, icon::TRASH, p.text2, right - 6.0, y + 15.0, from, (y + 30.0).clamp(from, to));
        } else {
            c.text(&ago, right - ago_w, y + 5.0, ago_w, 20.0, 11.0, 0, p.text2, Align::Right);
        }

        // The same numbers stand in the same places in every row.
        let minutes = game.seconds / 60;
        let percent = |v: Option<u32>| v.map_or("--".to_string(), |v| format!("{v}%"));
        let memory = |(used, all): (u32, u32)| {
            let (used, rest) = part_of(used as f64 * MB, all as f64 * MB);
            used + &rest
        };
        // The last one needs the most room.
        let cells = [
            (0.16, "", format!("{}:{:02}", minutes / 60, minutes % 60)),
            (0.17, "FPS", game.fps.map_or("--".to_string(), |v| v.to_string())),
            (0.19, "CPU", percent(game.cpu)),
            (0.19, "GPU", percent(game.gpu)),
            (0.29, "RAM", game.ram.map_or("--".to_string(), memory)),
        ];
        let mut next = left;
        for (share, name, value) in cells {
            let step = (right - left) * share;
            let x = next;
            next += step;
            let name_w = if name.is_empty() {
                c.icon(icon::CLOCK, x + 6.0, y + 38.0, 11.5, p.accent);
                17.0
            } else {
                c.text(name, x, y + 29.0, 30.0, 19.0, 10.5, 1, p.text2, Align::Left);
                c.measure(name, 10.5, 1) + 5.0
            };
            c.text(&value, x + name_w, y + 28.0, step - name_w, 20.0, 12.5, 1, p.text, Align::Left);
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

const MARK_W: f32 = 15.0;

/// The mark of GitHub, which is the same in every language.
fn github(c: &mut Canvas, x: f32, y: f32, color: u32) {
    let left = c.place(x, MARK_W);
    let mirror = c.mirror.take();
    c.fill_polygon(&MARK.map(|(px, py)| (left + px * MARK_W / 16.0, y + py * MARK_W / 16.0)), color);
    c.mirror = mirror;
}

/// The mark of GitHub, 16 units wide.
const MARK: [(f32, f32); 124] = [
    (8.01, 0.0), (6.39, 0.17), (4.89, 0.63), (3.53, 1.37), (2.34, 2.34), (1.37, 3.53), (0.63, 4.89), (0.17, 6.39),
    (0.0, 8.01), (0.11, 9.32), (0.41, 10.55), (0.9, 11.69), (1.55, 12.74), (2.34, 13.67), (3.29, 14.46), (4.32, 15.12),
    (5.47, 15.6), (5.73, 15.6), (5.91, 15.51), (6.03, 15.21), (6.03, 15.0), (6.03, 14.66), (6.01, 14.22), (6.01, 13.73),
    (5.33, 13.82), (4.77, 13.8), (4.32, 13.71), (3.98, 13.56), (3.53, 13.17), (3.33, 12.78), (3.21, 12.54), (3.02, 12.21),
    (2.76, 11.88), (2.51, 11.66), (2.3, 11.51), (2.15, 11.34), (2.18, 11.19), (2.3, 11.15), (2.49, 11.13), (2.93, 11.22),
    (3.29, 11.45), (3.56, 11.72), (3.72, 11.94), (4.01, 12.33), (4.32, 12.59), (4.65, 12.74), (4.98, 12.81), (5.6, 12.75),
    (6.06, 12.6), (6.26, 11.96), (6.57, 11.54), (5.9, 11.43), (5.25, 11.27), (4.64, 11.01), (4.08, 10.64), (3.62, 10.13),
    (3.24, 9.46), (3.02, 8.62), (2.93, 7.59), (2.99, 6.96), (3.15, 6.41), (3.41, 5.88), (3.75, 5.43), (3.66, 5.18),
    (3.59, 4.71), (3.62, 4.08), (3.83, 3.32), (3.96, 3.3), (4.35, 3.35), (5.04, 3.57), (5.49, 3.81), (6.03, 4.14),
    (7.01, 3.95), (8.03, 3.87), (9.04, 3.95), (10.02, 4.14), (10.56, 3.81), (11.01, 3.57), (11.7, 3.33), (12.09, 3.3),
    (12.23, 3.32), (12.44, 4.08), (12.47, 4.71), (12.39, 5.18), (12.3, 5.43), (12.65, 5.88), (12.9, 6.39), (13.07, 6.96),
    (13.13, 7.59), (13.04, 8.62), (12.81, 9.46), (12.44, 10.13), (11.97, 10.64), (11.42, 11.01), (10.8, 11.27), (10.14, 11.43),
    (9.48, 11.54), (9.69, 11.78), (9.86, 12.09), (9.97, 12.51), (10.02, 13.02), (10.02, 13.77), (10.02, 14.42), (10.01, 14.91),
    (10.01, 15.21), (10.13, 15.51), (10.31, 15.6), (10.56, 15.6), (11.7, 15.12), (12.74, 14.46), (13.67, 13.67), (14.46, 12.74),
    (15.12, 11.69), (15.6, 10.55), (15.9, 9.32), (16.01, 8.01), (15.84, 6.39), (15.38, 4.89), (14.64, 3.53), (13.67, 2.34),
    (12.48, 1.37), (11.12, 0.63), (9.62, 0.17), (8.01, 0.0),
];

/// The choices of a setting. `right` is their right edge.
fn pick(app: &mut App, c: &mut Canvas, pick: Pick, right: f32, cy: f32, w: f32) {
    let choices: Vec<_> = pick.names(app.settings.language).iter().enumerate().map(|(i, name)| (Hit::Pick(pick, i), *name)).collect();
    let chosen = app.settings.picked(pick);
    segments(app, c, &choices, Some(chosen), right - w, cy - 13.0, w, 26.0, true);
}

/// What stands at the right end of a row.
enum Control {
    Switch(Switch),
    Pick(Pick, f32),
    Pull(Measure),
    /// What the island does over the program that was used last.
    Rule,
    Button(Hit, &'static str, Kind),
    /// A key that can be chosen, with this name.
    Key(Hit, String),
    None,
}

const RULE_W: f32 = 226.0;

fn rule(app: &mut App, c: &mut Canvas, right: f32, cy: f32) {
    let l = app.settings.language;
    let covers = Pick::Others.names(l);
    let names = std::iter::once(l.t("Auto", "تلقائي")).chain(covers.iter().copied());
    let choices: Vec<_> = names.enumerate().map(|(i, name)| (Hit::Rule(i), name)).collect();
    segments(app, c, &choices, Some(app.rule()), right - RULE_W, cy - 13.0, RULE_W, 26.0, app.last_program.is_some());
}

/// The name of a program as people write it.
pub fn program_name(process: &str) -> String {
    let name = process.strip_suffix(".exe").unwrap_or(process);
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// The slider of a `Measure`. A mark shows where it is 100%, and a click on the
/// number brings it back there.
fn pull(app: &mut App, c: &mut Canvas, which: Measure, y: f32, pitch: f32) {
    let (p, page_w, cy) = (app.palette, app.page_w(), y + pitch / 2.0);
    let (value, x) = (app.settings.measured(which), page_w - TRACK_END - TRACK_W);
    let held = app.hover_hit == Some(Hit::Track(which)) || app.drag == Some(Drag::Track(which));
    c.fill_round(x + TRACK_W * which.place(USUAL) - 1.0, cy - 6.0, 2.0, 12.0, 1.0, p.track);
    slider(c, p, x, cy, TRACK_W, which.place(value), held, p.accent);
    add_hit(app, Hit::Track(which), x - 9.0, y, TRACK_W + 18.0, pitch);

    let (left, back) = (page_w - MARGIN - 12.0 - NUMBER_W, Hit::Usual(which));
    if value != USUAL {
        let color = if app.hover_hit == Some(back) { p.control_hover } else { p.control };
        c.fill_round(left, cy - 11.5, NUMBER_W, 23.0, 11.5, color);
        add_hit(app, back, left - 2.0, y, NUMBER_W + 14.0, pitch);
    }
    c.text(&format!("{value}%"), left, cy - 10.0, NUMBER_W, 20.0, 12.0, 1, p.text, Align::Center);
}

/// Are spoken commands possible? Then there is more to choose about them.
fn commands(app: &App) -> bool {
    app.settings.orders && app.talk.voice.files == Files::Ready
}

/// A key that can be chosen: what is said about it, and its button.
fn key_row(app: &App, hit: Hit) -> (&'static str, Control) {
    let l = app.settings.language;
    let orders = hit == Hit::OrderKey;
    let (key, free, line) = match orders {
        true => (app.settings.order_key, app.talk.order_free, l.t("Hold it and say “Open Brave”", "اضغطه وقل «افتح بريف»")),
        false => (app.settings.mic_key, app.mic_key_free, l.t("Off and on, wherever you are", "يغلقه ويفتحه من أي مكان")),
    };
    let catching = app.catching && app.for_orders == orders;
    let name = match key {
        _ if catching => l.t("Press it…", "اضغطه الآن…").to_string(),
        key if key.is_none() => l.t("Choose", "اختيار").to_string(),
        key => key.name(),
    };
    let line = match () {
        _ if catching && !app.key_refused => l.t("Any key you like, Esc: none", "أي زر تختاره، وEsc: بدون زر"),
        _ if catching || !free => l.t("Already in use, try another", "مستخدم بالفعل، جرّب غيره"),
        _ if key.writes() => l.t("This key does only this now", "هذا الزر أصبح لهذا فقط"),
        _ => line,
    };
    (line, Control::Key(hit, name))
}

/// Something that is downloaded first, or None when it is there. `about` tells what
/// it is, and how large.
fn download_row(l: Language, files: Files, about: String, (get, stop): (Hit, Hit)) -> Option<(String, Control)> {
    let line = match files {
        Files::Ready => return None,
        Files::Missing => about,
        Files::Fetching(percent) => {
            let line = match l {
                Language::English => format!("Downloading, {percent}%"),
                Language::Arabic => format!("جارٍ التحميل، {percent}%"),
            };
            return Some((line, Control::Button(stop, l.t("Stop", "إيقاف"), Kind::Usual)));
        }
        Files::Failed(Trouble::Stopped) => l.t("It goes on from where it was", "يكمل من حيث توقف").into(),
        Files::Failed(Trouble::Offline) => l.t("No answer from the internet", "لا يوجد رد من الإنترنت").into(),
        Files::Failed(Trouble::Broken) => l.t("Is there room on the disk?", "هل توجد مساحة على القرص؟").into(),
    };
    Some((line, Control::Button(get, l.t("Download", "تحميل"), Kind::Usual)))
}

/// Writing by voice: its files first, then its key.
fn voice_row(app: &App) -> (String, Control) {
    let l = app.settings.language;
    let about = match l {
        Language::English => format!("Speak and it writes, {} MB", voice::MEGABYTES),
        Language::Arabic => format!("تتحدث وهي تكتب، {} ميجابايت", voice::MEGABYTES),
    };
    download_row(l, app.talk.voice.files, about, (Hit::VoiceGet, Hit::VoiceStop)).unwrap_or_else(|| {
        let line = match app.talk.key_free {
            false => l.t("Another app has this key", "يستخدمه برنامج آخر"),
            true => l.t("Hold it and speak", "اضغط وتحدّث"),
        };
        (line.into(), Control::Pick(Pick::Voice, 190.0))
    })
}

/// The model that understands every sentence: its files first, then its switch.
fn mind_row(app: &App) -> (String, Control) {
    let l = app.settings.language;
    let about = match l {
        Language::English => format!("Works offline, {:.1} GB", mind::GIGABYTES),
        Language::Arabic => format!("يعمل بدون إنترنت، {:.1} جيجابايت", mind::GIGABYTES),
    };
    download_row(l, app.talk.mind.files, about, (Hit::MindGet, Hit::MindStop)).unwrap_or_else(|| {
        let line = l.t("Say it the way you like, offline too", "قلها كما تحب، وبدون إنترنت");
        (line.into(), Control::Switch(Switch::Mind))
    })
}

/// What the model needs to see the screen. There is nothing to switch: it only looks
/// when someone asks.
fn eyes_row(app: &App) -> (String, Control) {
    let l = app.settings.language;
    let about = match l {
        Language::English => format!("Explains an error or a picture, {} MB", mind::EYES_MEGABYTES),
        Language::Arabic => format!("تشرح خطأ أو صورة، {} ميجابايت", mind::EYES_MEGABYTES),
    };
    if app.talk.mind.files != Files::Ready {
        return (l.t("Needs the one above", "يحتاج الذي فوقه").into(), Control::None);
    }
    download_row(l, app.talk.eyes.files, about, (Hit::EyesGet, Hit::EyesStop))
        .unwrap_or_else(|| (l.t("Only when you ask “What is on my screen?”", "فقط عندما تسأل «إيه اللي على شاشتي؟»").into(), Control::None))
}

/// Whether the island also says its answers: the files first, then whose voice.
fn speech_row(app: &App) -> (String, Control) {
    let l = app.settings.language;
    let about = match l {
        Language::English => format!("Works offline, {:.1} GB", speech::GIGABYTES),
        Language::Arabic => format!("يعمل بدون إنترنت، {:.1} جيجابايت", speech::GIGABYTES),
    };
    download_row(l, app.talk.speech.files, about, (Hit::SpeechGet, Hit::SpeechStop))
        .unwrap_or_else(|| (l.t("To your questions", "على أسئلتك").into(), Control::Pick(Pick::Speaker, 170.0)))
}

fn draw_settings(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();


    use Control::{Button, Pick as Choose, Pull, Switch as Flip};
    let back = |which: Measure| app.hover_hit == Some(Hit::Usual(which)) && app.settings.measured(which) != USUAL;
    let blocked = app.settings.notices && app.notices_blocked;
    let sure = app.armed.is_some_and(|(hit, _)| hit == Hit::ResetSettings);
    let (reset, kind) = if sure { (l.t("Sure?", "تأكيد؟"), Kind::Sure) } else { (l.t("Reset", "استعادة"), Kind::Usual) };
    let version = concat!("Nimbus Island ", env!("CARGO_PKG_VERSION"));
    let (new, have) = match (app.update, l) {
        (None, _) => Default::default(),
        (Some(new), Language::English) => (format!("Version {new} is out"), format!("You have {}", Version::ours())),
        (Some(new), Language::Arabic) => (format!("صدر الإصدار {new}"), format!("لديك الإصدار {}", Version::ours())),
    };
    let last = match (app.last_program.as_deref().map(program_name), l) {
        (Some(name), Language::English) => format!("Only in {name}"),
        (Some(name), Language::Arabic) => format!("في {name} فقط"),
        (None, _) => l.t("Open an app first", "افتح برنامجًا أولًا").to_string(),
    };
    let (talk, talk_control) = voice_row(app);
    let (mind, mind_control) = mind_row(app);
    let (eyes, eyes_control) = eyes_row(app);
    let (speech, speech_control) = speech_row(app);
    let played = games_played(app);
    let used_now = screen_time_text(app);
    let (mic_line, mic_key) = key_row(app, Hit::MicKey);
    let row = |icon: char, english: (&'static str, &'static str), arabic: (&'static str, &'static str), control: Control| {
        (icon, l.t(english.0, arabic.0), l.t(english.1, arabic.1), control)
    };
    let mut rows = match app.section {
        0 => vec![
            row(
                icon::LANGUAGE,
                ("Language", "Of the whole island"),
                ("اللغة", "لغة الجزيرة كلها"),
                Choose(Pick::Language, 156.0),
            ),
            row(
                icon::POWER,
                ("Start with Windows", "Ready after every start"),
                ("التشغيل مع ويندوز", "جاهزة كلما شغّلت الجهاز"),
                Flip(Switch::AutoStart),
            ),
            row(
                icon::CLOCK,
                ("24-hour clock", "18:30 instead of 6:30 PM"),
                ("نظام 24 ساعة", "18:30 بدلًا من 6:30 م"),
                Flip(Switch::Clock24),
            ),
            row(
                icon::NOTE,
                ("One sound at a time", "A video pauses the song, and back"),
                ("صوت واحد فقط", "الفيديو يوقف الأغنية والعكس"),
                Flip(Switch::OneSound),
            ),
            row(
                icon::SPEED,
                ("Speed", "How fast it reacts"),
                ("السرعة", "سرعة الاستجابة"),
                Choose(Pick::Speed, 176.0),
            ),
            row(
                icon::MOUSE,
                ("Open with", "Point at it or click it"),
                ("طريقة الفتح", "بالمؤشر أو بالنقر"),
                Choose(Pick::Open, 124.0),
            ),
            row(
                icon::KEYBOARD,
                ("Shortcut", if app.shortcut_free { "Opens and closes it" } else { "Another app has it" }),
                ("اختصار المفاتيح", if app.shortcut_free { "يفتحها دون الفأرة" } else { "يستخدمه برنامج آخر" }),
                Choose(Pick::Shortcut, 202.0),
            ),
        ],
        ISLAND => vec![
            row(
                icon::PIN,
                ("Place", "Or pull it wherever you like"),
                ("المكان", "أو اسحبها إلى أي مكان"),
                Choose(Pick::Place, 156.0),
            ),
            row(
                icon::WIDTH,
                ("Width", if back(Measure::Width) { "Back to 100%" } else { "Wider or narrower" }),
                ("العرض", if back(Measure::Width) { "العودة إلى 100%" } else { "أعرض أو أضيق" }),
                Pull(Measure::Width),
            ),
            row(
                icon::SIZE,
                ("Size", if back(Measure::Size) { "Back to 100%" } else { "Of the whole island" }),
                ("الحجم", if back(Measure::Size) { "العودة إلى 100%" } else { "حجم الجزيرة كلها" }),
                Pull(Measure::Size),
            ),
            row(
                icon::CLOCK,
                ("Always wide", "With the date or the singer"),
                ("عريضة دائمًا", "مع التاريخ أو اسم المغني"),
                Flip(Switch::Wide),
            ),
            row(
                icon::GLOBE,
                ("Internet", "Takes turns with the clock"),
                ("الإنترنت", "يتبدل مع الساعة"),
                Flip(Switch::TurnNet),
            ),
            row(
                icon::HEAT,
                ("Temperatures", "Take turns with the clock"),
                ("الحرارة", "تتبدل مع الساعة"),
                Flip(Switch::TurnHeat),
            ),
            row(
                icon::PALETTE,
                ("Colour of the edge", "Green in games"),
                ("لون الحافة", "أخضر في الألعاب"),
                Flip(Switch::Edge),
            ),
        ],
        WINDOWS => vec![
            row(
                icon::GLOBE,
                ("In browsers", "How it shows itself"),
                ("في المتصفح", "كيف تظهر الجزيرة"),
                Choose(Pick::Browsers, 190.0),
            ),
            row(
                icon::WINDOW,
                ("In other apps", "How it shows itself"),
                ("في باقي البرامج", "كيف تظهر الجزيرة"),
                Choose(Pick::Others, 190.0),
            ),
            row(
                icon::FILM,
                ("In full screen", "Films, never over games"),
                ("ملء الشاشة", "للفيديو وليس الألعاب"),
                Choose(Pick::Film, 190.0),
            ),
            row(
                icon::TEXT,
                ("Marked text", if app.talk.thinks { "Translate, shorten or correct it" } else { "Needs “Understands everything”, in Voice" }),
                ("النص المحدد", if app.talk.thinks { "ترجمة أو اختصار أو تصحيح" } else { "يحتاج «يفهم أي كلام» من الصوت" }),
                Flip(Switch::Marks),
            ),
            row(
                icon::SPEED,
                ("Slow programs", "Tells which one slows the PC"),
                ("البرامج التقيلة", "يقولك مين مبطّأ الجهاز"),
                Flip(Switch::Slow),
            ),
            row(
                icon::APPS,
                ("App names", "Below the icons on the Apps page"),
                ("أسماء البرامج", "تحت الأيقونات في صفحة البرامج"),
                Flip(Switch::Names),
            ),
            row(
                icon::SLIDERS,
                ("Bar at the top right", "Sound, control center, rest, clock"),
                ("الشريط أعلى اليمين", "الصوت ومركز التحكم والراحة والساعة"),
                Flip(Switch::ControlButton),
            ),
            (
                icon::APP,
                l.t("Last app", "آخر برنامج"),
                &*last,
                Control::Rule,
            ),
        ],
        ALERTS => vec![
            row(
                icon::BELL,
                ("Notifications", if blocked { "Blocked by Windows, click to allow" } else { "Shows them and lists what you missed" }),
                ("الإشعارات", if blocked { "يمنعها ويندوز، انقر للسماح" } else { "تظهر على الجزيرة وتجد ما فاتك" }),
                Flip(Switch::Notices),
            ),
            row(
                icon::CRESCENT,
                ("Prayer times", "No city yet"),
                ("الصلاة", "اختر مدينتك"),
                Choose(Pick::Prayer, 236.0),
            ),
            row(
                icon::volume(1.0, false),
                ("Volume", "Appears when the volume changes"),
                ("مستوى الصوت", "يظهر عندما يتغير الصوت"),
                Flip(Switch::Volume),
            ),
            row(
                icon::KEYBOARD,
                ("Keyboard", "Language, Caps Lock and Num Lock"),
                ("لوحة المفاتيح", "اللغة وCaps Lock وNum Lock"),
                Flip(Switch::Keys),
            ),
            row(
                icon::COPIES,
                ("Copying", "When you copy or take a screenshot"),
                ("النسخ", "عند نسخ شيء أو أخذ لقطة شاشة"),
                Flip(Switch::Copied),
            ),
            row(
                icon::HEADPHONES,
                ("Headphones and USB drives", "When you connect or remove them"),
                ("السماعات والفلاشات", "عند توصيلها أو فصلها"),
                Flip(Switch::Devices),
            ),
        ],
        GAMES => vec![
            row(
                icon::GAMEPAD,
                ("Gaming mode", "Pull the numbers into your order"),
                ("وضع الألعاب", "اسحب الأرقام لترتيبها كما تحب"),
                Flip(Switch::Gaming),
            ),
            row(
                icon::PIN,
                ("Place", "On top of the game"),
                ("المكان", "فوق اللعبة"),
                Choose(Pick::Corner, 190.0),
            ),
            row(
                icon::CHART,
                ("After a game", "Time, average FPS and temperature"),
                ("بعد اللعبة", "الوقت ومتوسط FPS والحرارة"),
                Flip(Switch::Report),
            ),
            (
                icon::CLOCK,
                l.t("Played games", "سجل الألعاب"),
                &*played,
                Button(Hit::History(true), l.t("Show", "عرض"), Kind::Usual),
            ),
        ],
        FEATURES => vec![
            row(
                icon::SLIDERS,
                ("Control center", "Alt+C, or the bar at the top right"),
                ("مركز التحكم", "بزر Alt+C أو الشريط أعلى اليمين"),
                Flip(Switch::Control),
            ),
            row(
                icon::COPIES,
                ("Copies", "Keeps texts, pictures and files"),
                ("المنسوخات", "حفظ النصوص والصور والملفات"),
                Flip(Switch::Clips),
            ),
            row(
                icon::MIC,
                ("Lyrics", "Looked up at lrclib.net"),
                ("كلمات الأغاني", "يُبحث عنها في lrclib.net"),
                Flip(Switch::Lyrics),
            ),
            row(
                icon::BALL,
                ("Football", "Matches from 365scores.com"),
                ("كرة القدم", "المباريات من 365scores.com"),
                Flip(Switch::Football),
            ),
            row(
                icon::SMILE,
                ("Little cloud", "Weather, tasks and a hello"),
                ("السحابة الصغيرة", "الطقس والمهام والتحية"),
                Choose(Pick::Pal, 156.0),
            ),
            row(
                icon::SUN,
                ("Good morning", "Tells how your day looks"),
                ("صباح الخير", "ملخص يومك أول ما تفتح الجهاز"),
                Flip(Switch::Morning),
            ),
            row(
                icon::CRESCENT,
                ("Adhkar", "Morning, evening and after prayers"),
                ("الأذكار", "الصباح والمساء وبعد الصلاة"),
                Flip(Switch::Adhkar),
            ),
            row(
                icon::DOWNLOAD,
                ("Downloads", "Size and speed, then on the shelf"),
                ("التحميلات", "الحجم والسرعة، ثم على الرف"),
                Flip(Switch::Downloads),
            ),
        ],
        DOCK => vec![
            row(icon::APPS, ("Dock", "Drag pinned apps to reorder them"),
                ("الدوك", "اسحب برامجك المثبّتة على الدوك لترتيبها"), Flip(Switch::Dock)),
            row(icon::WINDOW, ("Keep the Windows taskbar", "Float above it instead of replacing it"),
                ("إبقاء شريط ويندوز", "يطفو الدوك فوق الشريط"), Flip(Switch::DockFloat)),
            row(icon::PALETTE, ("Glass Dock", "Translucent surface with a moving highlight"),
                ("دوك زجاجي", "شفافية ولمعة تتبع المؤشر"), Flip(Switch::GlassDock)),
            row(icon::SIZE, ("Dock size", "Scales icons and spacing together"),
                ("حجم الدوك", "حجم الأيقونات والمسافات بينها"), Choose(Pick::DockSize, 220.0)),
            row(icon::WIDTH, ("Magnify", "Enlarge icons under the pointer"),
                ("تكبير الأيقونات", "عند مرور المؤشر فوقها"), Flip(Switch::DockZoom)),
            row(icon::WINDOW, ("Window animations", "Pull windows toward the Dock on minimize or close"),
                ("حركة النوافذ", "سحب النافذة نحو الدوك عند التصغير أو الإغلاق"), Flip(Switch::Sweep)),
            row(icon::STAR, ("Launch bounce", "Lift an icon while its app opens"),
                ("قفزة الأيقونة", "عند فتح البرنامج"), Flip(Switch::Genie)),
            row(icon::TRASH, ("Recycle Bin", "At the end of the Dock"),
                ("سلة المحذوفات", "في نهاية الدوك"), Flip(Switch::DockBin)),
            row(icon::STOPWATCH, ("Focus progress", "Show focus time left on the Dock and island"),
                ("تقدّم التركيز", "يعرض الوقت المتبقي للتركيز على الدوك والجزيرة"), Flip(Switch::Pulse)),
        ],
        DESKTOP if app.cursor_options => vec![
            row(icon::MOUSE, ("Glide cursor", "Glass samples the area under the pointer locally"),
                ("مؤشر Glide", "الزجاج يقرأ المنطقة تحت المؤشر محليًا"), Flip(Switch::GlassCursor)),
            row(icon::SIZE, ("Cursor size", "Relative to the original Glide size"), ("حجم المؤشر", "نسبة من حجم جلايد الأصلي"), Pull(Measure::CursorSize)),
            row(icon::PALETTE, ("Material", "Surface and contrast"), ("الخامة", "المظهر والتباين"), Choose(Pick::CursorMaterial, 320.0)),
            row(icon::MOUSE, ("Motion", "How the pointer follows your hand"), ("الحركة", "استجابة المؤشر لحركة إيدك"), Choose(Pick::CursorFeel, 240.0)),
        ],
        DESKTOP => vec![
            row(icon::APPS, ("Windows key launchpad", "Apps, search and power buttons instead of Start"),
                ("قائمة زر ويندوز", "تطبيقات وبحث وأزرار الطاقة بدل قائمة ابدأ"), Flip(Switch::WinMenu)),
            row(icon::STAR, ("Winter snow", "Snow falls inside the island on the Snow look"),
                ("ثلج الشتاء", "تلج نازل جوه الجزيرة في مظهر الثلج"), Flip(Switch::Snow)),
            row(icon::MOUSE, ("Glide cursor", "Size, material and motion"), ("مؤشر Glide", "الحجم والخامة والحركة"),
                Button(Hit::CursorOptions, l.t("Customize", "تخصيص"), Kind::Usual)),
            row(
                icon::PICTURE,
                ("Widgets", "Pictures, weather, prayer and song"),
                ("الويدجز", "الصور والطقس والصلاة والأغنية"),
                Flip(Switch::Widgets),
            ),
            row(
                icon::CLOCK,
                ("Screen time", "How long each app was in front"),
                ("وقت الشاشة", "كم بقي كل برنامج أمامك"),
                Flip(Switch::ScreenTime),
            ),
            (
                icon::CHART,
                l.t("What you used today", "ما استخدمته اليوم"),
                &*used_now,
                Button(Hit::ScreenTime(true), l.t("Show", "عرض"), Kind::Usual),
            ),
            row(
                icon::TEXT,
                ("Copy text from the screen", if app.copy_free { "Alt+T, then mark it with the mouse" } else { "Another app has Alt+T" }),
                ("نسخ الكلام من الشاشة", if app.copy_free { "Alt+T، ثم حدده بالماوس" } else { "Alt+T يستخدمه برنامج آخر" }),
                Flip(Switch::CopyText),
            ),
            row(
                icon::KEYBOARD,
                ("All shortcuts", "Every key and spoken command"),
                ("كل الاختصارات", "كل الأزرار والأوامر الصوتية"),
                Button(Hit::Keys(true), l.t("Show", "عرض"), Kind::Usual),
            ),
        ],
        VOICE => vec![
            (icon::SPEAK, l.t("Voice typing", "الكتابة بالصوت"), &*talk, talk_control),
            row(
                icon::ORDER,
                ("Spoken commands", "“Hey Nimbus, open Brave”"),
                ("الأوامر الصوتية", "«هاي نمبس، افتح بريف»"),
                Flip(Switch::Orders),
            ),
            (
                icon::MIC_OFF,
                l.t("Microphone key", "مفتاح المايك"),
                mic_line,
                mic_key,
            ),
        ],
        _ => vec![
            match app.update {
                Some(_) => (icon::DOWNLOAD, &*new, &*have, Button(Hit::Download, l.t("Download", "تحميل"), Kind::Main)),
                None => (icon::INFO, version, l.t("For Windows 10 and 11", "لويندوز 10 و11"), Control::None),
            },
            row(
                icon::FOLDER,
                ("Program folder", "Where the island is installed"),
                ("مجلد البرنامج", "مكان تثبيت الجزيرة"),
                Button(Hit::Folder, l.t("Open", "فتح"), Kind::Usual),
            ),
            row(
                icon::FILE,
                ("Back up settings", "Save all your choices in a file"),
                ("احفظ إعداداتك", "احفظ كل اختياراتك في ملف"),
                Button(Hit::BackupSettings, l.t("Save", "حفظ"), Kind::Usual),
            ),
            row(
                icon::BOX,
                ("Restore settings", "From a file you saved before"),
                ("رجّع إعداداتك", "من ملف حفظته قبل كده"),
                Button(Hit::RestoreSettings, l.t("Restore", "استرجاع"), Kind::Usual),
            ),
            row(
                icon::RESET,
                ("All settings", "Back to the start, your look stays"),
                ("كل الإعدادات", "العودة إلى البداية مع بقاء الشكل"),
                Button(Hit::ResetSettings, reset, kind),
            ),
            row(
                icon::CLOSE,
                ("Quit the island", "The desktop icon starts it again"),
                ("إغلاق الجزيرة", "أيقونة سطح المكتب تشغّلها من جديد"),
                Button(Hit::Quit, l.t("Quit", "خروج"), Kind::Usual),
            ),
        ],
    };
    if app.section == ABOUT && updates::available() {
        rows.insert(1, row(
            icon::SYNC,
            ("New versions", "Asks GitHub once a day"),
            ("الإصدارات الجديدة", "يسأل GitHub مرة كل يوم"),
            Flip(Switch::Updates),
        ));
    }
    if app.section == VOICE && commands(app) {
        let (line, key) = key_row(app, Hit::OrderKey);
        rows.insert(2, (icon::KEYBOARD, l.t("Commands key", "مفتاح الأوامر"), line, key));
        let line = match app.talk.no_ear {
            true => l.t("Needs English speech in Windows", "يحتاج التعرف على الكلام الإنجليزي في ويندوز"),
            false => l.t("No key needed, the microphone stays open", "بدون مفتاح، ويبقى المايك مفتوحًا"),
        };
        rows.insert(3, (icon::MIC, l.t("Answers to “Hey Nimbus”", "يرد على «هاي نمبس»"), line, Flip(Switch::Wake)));
        rows.insert(4, (icon::STAR, l.t("Understands everything", "يفهم أي كلام"), &*mind, mind_control));
        rows.insert(5, (icon::PICTURE, l.t("Sees the screen", "ترى الشاشة"), &*eyes, eyes_control));
        rows.insert(6, (icon::volume(1.0, false), l.t("Answers aloud", "يرد بصوت"), &*speech, speech_control));
    }
    if app.section == ALERTS && app.mic.is_some() {
        rows.push(row(
            icon::MIC,
            ("Microphone", "When it is switched on or off"),
            ("المايك", "عندما يُفتح أو يُغلق"),
            Flip(Switch::Mic),
        ));
    }
    if app.section == ALERTS && app.battery.is_some() {
        rows.push(row(
            icon::CHARGING,
            ("Battery", "When it is low, and when it charges"),
            ("البطارية", "عندما تنخفض، وعند توصيل الشاحن"),
            Flip(Switch::Battery),
        ));
    }
    if app.section == ALERTS && app.today.place.is_some() {
        rows[1].2 = l.t("On the island", "على الجزيرة");
    }
    if app.section == GAMES && !app.elevated {
        rows.push(row(
            icon::SHIELD,
            ("FPS in games", "Needs administrator rights"),
            ("قياس FPS في الألعاب", "يحتاج صلاحيات المسؤول"),
            Button(Hit::Admin, l.t("Restart", "إعادة تشغيل"), Kind::Usual),
        ));
    }
    if app.section == ISLAND {
        card(c, p, LEFT, STAGE_TOP, inner, STAGE_H);
        ui::preview(app, c, STAGE_TOP, inner - 16.0, now);
    }
    if app.section == DOCK {
        same_way(app, c, LEFT, inner, |app, c, x| {
            crate::dock::preview(app, c, x, STAGE_TOP, inner, STAGE_H, now);
        });
    }
    if app.section == DESKTOP && app.cursor_options {
        if app.cursor_samples.is_none() {
            app.cursor_samples = crate::pointer::samples(app.settings.cursor_material);
        }
        if let Some(samples) = &app.cursor_samples {
            let center = app.middle();
            let cy = STAGE_TOP + 68.0;
            for (i, picture) in samples.iter().enumerate() {
                let x = center + (i as f32 - 0.5) * 104.0;
                let tint = if i == 0 { p.accent } else { p.yellow };
                c.fill_round(x - 48.0, cy - 48.0, 96.0, 96.0, 20.0, fade(tint, 0.13));
                c.fill_circle(x + 10.0, cy + 2.0, 18.0, fade(tint, 0.64));
                let side = 42.0 * app.settings.cursor_size as f32 / 100.0;
                c.draw_picture(picture, x - side/2.0, cy - side/2.0, side, side);
            }
        }
    }
    if app.cursor_options {
        let presets = [(35,"35%"),(50,"50%"),(65,"65%"),(80,"80%"),(100,"100%"),(125,"125%"),(150,"150%"),(200,"200%")];
        let options: Vec<_> = presets.iter().map(|&(pct,label)| (Hit::CursorPreset(pct),label)).collect();
        let selected = presets.iter().position(|&(pct,_)| pct == app.settings.cursor_size as u16);
        segments(app,c,&options,selected,LEFT+25.0,185.0,inner-50.0,30.0,true);
    }
    let top = if app.cursor_options { 231.0 } else if app.section == DESKTOP { STAGE_TOP } else { rows_top(app.section) };
    let pitch = match app.section {
        DOCK => (RAIL - top) / rows.len() as f32,
        GAMES | ISLAND | ABOUT => ROW_H,
        _ => ((RAIL - top) / rows.len().max(1) as f32).min(62.0),
    };
    let bottom = top + rows.len() as f32 * pitch;
    debug_assert!(bottom <= RAIL);
    if app.section == GAMES {
        draw_numbers(app, c, bottom + 8.0);
    }
    if app.section == ABOUT {
        // On the right in both languages. Arabic pages are drawn the other way round.
        let side = if l.rtl() { Align::Left } else { Align::Right };
        let author = l.t(crate::AUTHOR, crate::AUTHOR_ARABIC);
        let (w, beside) = (c.measure(author, 11.5, 0) + 2.0, MARK_W + 7.0);
        let x = if l.rtl() { LEFT + 12.0 } else { LEFT + inner - 12.0 - beside - w };
        let link = updates::available();
        let color = if link && app.hover_hit == Some(Hit::Project) { p.text } else { p.text2 };
        c.text(author, x, bottom + 8.0, w, 18.0, 11.5, 0, color, side);
        if link {
            github(c, x + w + beside - MARK_W, bottom + 9.5, color);
            add_hit(app, Hit::Project, x - 6.0, bottom + 4.0, w + beside + 12.0, 26.0);
        }
    }
    let right = page_w - MARGIN - 12.0;
    c.fill_round(LEFT,top,inner,bottom-top,18.0,fade(p.text,0.038));
    c.stroke_round(LEFT+0.5,top+0.5,inner-1.0,bottom-top-1.0,17.5,1.0,fade(p.text,0.08));
    for (i, (sign, name, about, control)) in rows.into_iter().enumerate() {
        let y = top + i as f32 * pitch;
        let cy = y + pitch / 2.0;
        let active = matches!(&control, Flip(which) if app.hover_hit == Some(Hit::Switch(*which)));
        if i > 0 { c.fill_rect(LEFT+50.0,y,inner-68.0,1.0,fade(p.text,0.078)); }
        if active { c.fill_round(LEFT+4.0,y+2.0,inner-8.0,pitch-4.0,13.0,fade(p.accent,0.10)); }
        c.icon(sign,LEFT+26.0,cy,17.0,theme::mix(p.accent,p.text,0.36));
        let taken = match control {
            Flip(_) => SWITCH_W,
            Choose(_, w) => w,
            Pull(_) => TRACK_W + 12.0 + NUMBER_W,
            Control::Rule => RULE_W,
            Control::Key(..) => 124.0,
            Button(_, label, _) => c.measure(label, 12.0, 1) + 26.0,
            Control::None => 0.0,
        };
        let text_x = LEFT + 51.0;
        let text_w = right - taken - 8.0 - text_x;
        c.text(name, text_x, cy - 19.0, text_w, 21.0, 14.0, 1, p.text, Align::Left);
        c.text(about, text_x, cy + 1.0, text_w, 18.0, 12.0, 0, p.text2, Align::Left);
        match control {
            Flip(which) => {
                let on = app.switched_on(which) && !(which == Switch::Notices && blocked);
                switch(app, c, which, on, right - SWITCH_W, cy);
                add_hit(app, Hit::Switch(which), LEFT, y, inner, pitch);
            }
            Choose(which, w) => pick(app, c, which, right, cy, w),
            Pull(which) => pull(app, c, which, y, pitch),
            Control::Rule => rule(app, c, right, cy),
            Button(hit, label, kind) => {
                let w = (c.measure(label, 12.0, 1) + 26.0).max(72.0);
                button(app, c, hit, label, kind, right - w, cy - 13.0, w, 26.0);
            }
            Control::Key(hit, name) => {
                let w = (c.measure(&name, 12.0, 1) + 26.0).max(72.0);
                let waits = app.catching && app.for_orders == (hit == Hit::OrderKey);
                button(app, c, hit, &name, if waits { Kind::Main } else { Kind::Usual }, right - w, cy - 13.0, w, 26.0);
            }
            Control::None => {}
        }
    }
}
