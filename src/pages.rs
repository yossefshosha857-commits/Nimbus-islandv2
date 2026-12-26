// The pages of the open island. Every page has the same width, the same margins
// and is made of the parts in widgets.rs.

use std::time::Instant;

use crate::app::{
    App, Drag, Filter, Hit, LyricsState, Panel, RectF, ABOUT, ALERTS, CLIP_PITCH, FEATURES, FOCUS_LENGTHS, ISLAND,
    LEVELS_TOP, LEVEL_H, LIST_TOP, LIST_VIEW, LOOK_ROW, LYRICS_VIEW, NOTICE_PITCH, PICK_PITCH, TILES,
};
use crate::clips::{unix_ms, ClipInfo, ClipKind};
use crate::connect;
use crate::gfx::{Align, Canvas, ART_LARGE};
use crate::programs::Program;
use crate::settings::{Language, Measure, Pick, Settings, Switch, USUAL};
use crate::spotify::Link;
use crate::talk::Files;
use crate::text::is_rtl;
use crate::updates::{self, Version};
use crate::system::BatteryInfo;
use crate::theme::{self, group_name, theme_name, Look, Palette, GROUP, GROUPS, THEMES};
use crate::ui::{self, clip_page, LYRIC_ROW, LYRIC_SIZE};
use crate::util::{add_days, fade, format_countdown, format_time, iso_week_number, smoothstep, weekday};
use crate::voice::{self, Trouble};
use crate::widgets::{
    add_hit, button, card, empty, icon, icon_button, place, same_way, segments, slider, switch, Kind, MARGIN, SWITCH_W,
};
use crate::workers::{ClipCmd, CLIP_THUMB, NOTICE_ICON, PROGRAM_ICON};

pub fn draw(app: &mut App, c: &mut Canvas, now: Instant) {
    match app.panel {
        Panel::Home => draw_home(app, c),
        Panel::Today => crate::day::draw(app, c, now),
        Panel::Programs if app.adding => draw_installed(app, c, now),
        Panel::Programs => draw_programs(app, c),
        Panel::Lyrics => draw_lyrics(app, c),
        Panel::Focus => draw_focus(app, c, now),
        Panel::Calendar => draw_calendar(app, c),
        Panel::Clips => draw_clips(app, c, now),
        Panel::Notices => draw_notices(app, c),
        Panel::Looks => draw_looks(app, c),
        Panel::Settings => draw_settings(app, c, now),
    }
}

// ---------------------------------------------------------------------------
// Home
// ---------------------------------------------------------------------------

fn media_texts(app: &App) -> (String, String) {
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

fn draw_progress(app: &mut App, c: &mut Canvas, x: f32, cy: f32, w: f32) {
    same_way(app, c, x, w, |app, c, left| song_bar(app, c, left, cy, w));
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
    let time_w = c.measure(&time, 36.0, 1);
    c.text(&time, 19.0, 51.0, time_w + 8.0, 44.0, 36.0, 1, p.text, Align::Left);
    c.text(&period, 19.0 + time_w + 6.0, 70.0, 34.0, 20.0, 14.0, 1, p.text2, Align::Left);
    let (y, m, d) = app.local_today();
    let right = page_w - 20.0;
    c.text(l.weekday(weekday(y, m, d)), right - 160.0, 56.0, 160.0, 20.0, 14.0, 1, p.text, Align::Right);
    let date = format!("{d} {} {y}", l.month(m));
    c.text(&date, right - 160.0, 74.0, 160.0, 18.0, 12.0, 0, p.text2, Align::Right);
    if let Some(b) = &app.battery {
        let date_w = c.measure(&date, 12.0, 0);
        draw_battery(c, p, b, right - date_w - 14.0, 83.5);
    }

    // ---- Song ----
    let (title, about) = media_texts(app);
    let top = 104.0;
    card(c, p, MARGIN, top, inner, 92.0);
    let (art_x, art_y) = (MARGIN + 12.0, top + 12.0);
    if let Some(art) = &app.art {
        c.draw_art(art, art_x, art_y, ART_LARGE);
    } else {
        c.fill_round(art_x, art_y, ART_LARGE, ART_LARGE, 12.0, p.control);
        c.icon(icon::NOTE, art_x + ART_LARGE / 2.0, art_y + ART_LARGE / 2.0, 24.0, p.text2);
    }
    let text_x = art_x + ART_LARGE + 12.0;
    let player_x = page_w - MARGIN - 12.0 - 14.0 - 68.0;
    let text_w = player_x - 20.0 - text_x;
    c.text(&title, text_x, top + 13.0, text_w, 21.0, 14.0, 1, p.text, Align::Left);
    c.text(&about, text_x, top + 33.0, text_w, 18.0, 12.0, 0, p.text2, Align::Left);
    draw_player(app, c, player_x, top + 32.0);
    draw_progress(app, c, text_x, top + 71.0, page_w - MARGIN - 12.0 - text_x);

    // ---- Volume of the music, of the computer and of the microphone, and the light ----
    let (mic, light) = (app.mic, app.light);
    let mut top = LEVELS_TOP;
    let rows = 2 + mic.is_some() as u32 + light.is_some() as u32;
    card(c, p, MARGIN, top, inner, rows as f32 * LEVEL_H + 4.0);
    let music = app.music;
    let silent = music.is_some_and(|v| v <= 0.0);
    let sign = if silent { icon::MUTED } else { icon::NOTE };
    app.music_rect = level(app, c, top + 2.0, (Hit::MusicMute, sign), (Hit::MusicTrack, Drag::Music), l.t("Music", "الأغاني"), music, silent);
    let (volume, muted) = (app.audio.ok.then(|| app.audio.volume.clamp(0.0, 1.0)), app.audio.ok && app.audio.muted);
    let sign = icon::volume(volume.unwrap_or(0.0), muted);
    top += 2.0 + LEVEL_H;
    app.slider_rect = level(app, c, top, (Hit::Mute, sign), (Hit::VolumeTrack, Drag::Volume), l.t("System", "الجهاز"), volume, muted);
    if let Some((volume, muted)) = mic {
        top += LEVEL_H;
        let sign = if muted { icon::MIC_OFF } else { icon::MIC };
        app.mic_rect = level(app, c, top, (Hit::MicMute, sign), (Hit::MicTrack, Drag::Mic), l.t("Mic", "المايك"), Some(volume), muted);
    }
    if light.is_some() {
        top += LEVEL_H;
        app.light_rect = level(app, c, top, (Hit::ScreenDim, icon::SUN), (Hit::ScreenTrack, Drag::Screen), l.t("Screen", "الإضاءة"), light, false);
    }
}

/// A volume with its name: a button that switches the sound off, a slider and
/// the number. Returns the place of the slider.
#[allow(clippy::too_many_arguments)]
fn level(app: &mut App, c: &mut Canvas, y: f32, (mute, sign): (Hit, char), (track, drag): (Hit, Drag), name: &str, value: Option<f32>, muted: bool) -> RectF {
    let (p, (page_w, inner), cy) = (app.palette, app.widths(), y + LEVEL_H / 2.0);
    let ok = value.is_some();
    icon_button(app, c, mute, sign, MARGIN + 20.0, cy, 12.0, 14.0, ok);
    c.text(name, MARGIN + 39.0, cy - 9.5, 56.0, 19.0, 12.0, 1, if ok { p.text } else { p.text3 }, Align::Left);
    let (x, w) = (MARGIN + 98.0, inner - 98.0 - 52.0);
    let held = ok && (app.hover_hit == Some(track) || app.drag == Some(drag));
    slider(c, p, x, cy, w, value.unwrap_or(0.0), held, if muted { p.text3 } else { p.accent });
    add_hit(app, track, x - 4.0, y, w + 8.0, LEVEL_H);
    let label = value.map_or("--".to_string(), |v| format!("{}%", (v * 100.0).round() as i32));
    c.text(&label, page_w - MARGIN - 12.0 - 40.0, cy - 9.0, 40.0, 18.0, 11.5, 1, p.text2, Align::Right);
    place(app, x, y, w, LEVEL_H)
}

// ---------------------------------------------------------------------------
// Lyrics
// ---------------------------------------------------------------------------

const EMPTY_Y: f32 = 88.0;
/// Top edge of the rows on the lyrics page.
const LYRICS_TOP: f32 = 52.0;

fn draw_lyrics(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let (page_w, inner) = app.widths();

    let LyricsState::Found(lyrics) = &app.lyrics else {
        let quiet = !app.media.has_session || app.media.title.trim().is_empty();
        let (english, arabic) = match app.lyrics {
            _ if !app.settings.lyrics => (
                ("Lyrics are switched off", "Settings, Features switches them on again."),
                ("كلمات الأغاني متوقفة", "يمكنك تشغيلها من الإعدادات، المزايا."),
            ),
            LyricsState::Searching => (
                ("Looking for the lyrics…", "This takes a few seconds."),
                ("جارٍ البحث عن الكلمات…", "قد يستغرق ذلك بضع ثوانٍ."),
            ),
            LyricsState::Missing => (
                ("No lyrics for this song", "lrclib.net does not have them yet."),
                ("لا توجد كلمات لهذه الأغنية", "ليست متوفرة بعد في lrclib.net."),
            ),
            LyricsState::Offline => (
                ("No answer from lrclib.net", "The island tries again by itself."),
                ("لا يوجد رد من lrclib.net", "ستحاول الجزيرة مرة أخرى تلقائيًا."),
            ),
            _ if quiet => (
                ("Nothing is playing", "Play a song and its lyrics appear here."),
                ("لا شيء يعمل الآن", "شغّل أغنية وستظهر كلماتها هنا."),
            ),
            _ => (
                ("This does not look like a song", "Lyrics are only looked up for music."),
                ("لا يبدو أن هذه أغنية", "البحث عن الكلمات للأغاني فقط."),
            ),
        };
        empty(app, c, icon::MIC, app.t(english.0, arabic.0), app.t(english.1, arabic.1), EMPTY_Y);
        return;
    };

    let bottom = LYRICS_TOP + LYRICS_VIEW;
    let shift = (LYRICS_TOP + bottom) / 2.0 - app.lyric_y;
    let alpha = c.alpha;
    for row in &app.lyric_rows {
        let y = row.y + shift;
        // Rows fade out near the edges of the view.
        let edge = (y - LYRICS_TOP).min(bottom - y - LYRIC_ROW);
        let visible = smoothstep((edge + 7.0) / 20.0);
        if visible < 0.02 {
            continue;
        }
        c.alpha = alpha * visible;
        let color = if !lyrics.timed || Some(row.line) == app.lyric_line { p.text } else { p.text3 };
        c.text(&row.text, 20.0, y, page_w - 40.0, LYRIC_ROW, LYRIC_SIZE, 1, color, Align::Center);
    }
    c.alpha = alpha;

    let top = bottom + 10.0;
    card(c, p, MARGIN, top, inner, 42.0);
    draw_player(app, c, MARGIN + 22.0, top + 21.0);
    let x = MARGIN + 22.0 + 68.0 + 26.0;
    draw_progress(app, c, x, top + 21.0, page_w - MARGIN - 14.0 - x);
}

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
    let month = format!("{} {vy}", l.month(vm));
    let month_w = c.measure(&month, 15.0, 1);
    c.text(&month, 20.0, cy - 11.0, month_w + 8.0, 22.0, 15.0, 1, p.text, Align::Left);
    let week = format!("{} {}", l.t("Week", "أسبوع"), iso_week_number(selected.0, selected.1, selected.2));
    c.text(&week, 20.0 + month_w + 10.0, cy - 8.5, 80.0, 18.0, 12.0, 0, p.text2, Align::Left);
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
}

pub fn field(app: &mut App, c: &mut Canvas, now: Instant, f: Field) {
    let (p, cy) = (app.palette, f.y + f.h / 2.0);
    c.fill_round(f.x, f.y, f.w, f.h, f.h / 2.0, p.control);
    if app.focused {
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
    if caret(app, now) {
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
    field(app, c, now, Field { x: left, y: 52.0, w: wide, h: 28.0, sign: icon::SEARCH, hint, text: &text, hit: Hit::Search, end });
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

fn draw_clips(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    if app.clips.is_empty() {
        let (line, hint) = if app.settings.clips {
            let hint = "Copy something or take a screenshot, and it is kept here.";
            (l.t("Nothing here yet", "لا يوجد شيء بعد"), l.t(hint, "انسخ شيئًا أو التقط صورة للشاشة وستُحفظ هنا."))
        } else {
            let hint = "Settings, Features switches it on again.";
            (l.t("Saving is switched off", "الحفظ متوقف"), l.t(hint, "يمكنك تشغيله من الإعدادات، المزايا."))
        };
        empty(app, c, icon::COPIES, line, hint, EMPTY_Y);
        return;
    }

    if app.searching {
        let hint = l.t("Write a word…", "اكتب كلمة…");
        search_field(app, c, now, MARGIN, inner, hint);
    } else {
        c.fill_round(MARGIN, 52.0, 28.0, 28.0, 14.0, p.control);
        icon_button(app, c, Hit::Search, icon::SEARCH, MARGIN + 14.0, 66.0, 14.0, 13.0, true);
        // Pinned copies are not deleted, so there may be nothing to clear.
        let clear = if app.clips.iter().all(|c| c.pinned) { 0.0 } else { 92.0 };
        let choices: Vec<_> = Filter::ALL.iter().map(|f| (Hit::Filter(*f), f.name(l))).collect();
        segments(app, c, &choices, Some(app.clips_filter as usize), MARGIN + 34.0, 52.0, inner - 34.0 - clear, 28.0, true);
        if clear > 0.0 {
            clear_button(app, c, Hit::ClipsClear);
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

fn program_icon(app: &mut App, c: &mut Canvas, program: &Program, large: bool, x: f32, y: f32) {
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

    let choices: Vec<_> = (0..GROUPS.len()).map(|i| (Hit::Group(i), group_name(i, l))).collect();
    segments(app, c, &choices, Some(app.group), MARGIN, 52.0, inner, 28.0, true);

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
/// A picture of the folded island stands above the rows that change its shape.
const STAGE_TOP: f32 = 90.0;
const STAGE_H: f32 = 56.0;

fn rows_top(section: usize) -> f32 {
    STAGE_TOP + if section == ISLAND { STAGE_H + 8.0 } else { 0.0 }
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
    (settings.page_w() / 2.0 - TRACK_END - left) * settings.scale()
}

/// The parts of the page have different numbers of rows.
pub fn settings_height(app: &App) -> f32 {
    if app.linking() {
        return connect::HEIGHT;
    }
    let rows = match app.section {
        ALERTS => 5 + app.mic.is_some() as u32 + app.battery.is_some() as u32,
        FEATURES => 6 + !app.elevated as u32,
        ABOUT => 4 + updates::available() as u32,
        _ => 6,
    };
    let name = if app.section == ABOUT { AUTHOR_H } else { 0.0 };
    rows_top(app.section) + rows as f32 * ROW_H + name + MARGIN
}

/// Room below the last part for who made the island.
const AUTHOR_H: f32 = 22.0;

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
fn program_name(process: &str) -> String {
    let name = process.strip_suffix(".exe").unwrap_or(process);
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// The slider of a `Measure`. A mark shows where it is 100%, and a click on the
/// number brings it back there.
fn pull(app: &mut App, c: &mut Canvas, which: Measure, y: f32) {
    let (p, page_w, cy) = (app.palette, app.page_w(), y + ROW_H / 2.0);
    let (value, x) = (app.settings.measured(which), page_w - TRACK_END - TRACK_W);
    let held = app.hover_hit == Some(Hit::Track(which)) || app.drag == Some(Drag::Track(which));
    c.fill_round(x + TRACK_W * which.place(USUAL) - 1.0, cy - 6.0, 2.0, 12.0, 1.0, p.track);
    slider(c, p, x, cy, TRACK_W, which.place(value), held, p.accent);
    add_hit(app, Hit::Track(which), x - 9.0, y, TRACK_W + 18.0, ROW_H);

    let (left, back) = (page_w - MARGIN - 12.0 - NUMBER_W, Hit::Usual(which));
    if value != USUAL {
        let color = if app.hover_hit == Some(back) { p.control_hover } else { p.control };
        c.fill_round(left, cy - 11.5, NUMBER_W, 23.0, 11.5, color);
        add_hit(app, back, left - 2.0, y, NUMBER_W + 14.0, ROW_H);
    }
    c.text(&format!("{value}%"), left, cy - 10.0, NUMBER_W, 20.0, 12.0, 1, p.text, Align::Center);
}

/// Writing by voice: its files first, then its key.
fn voice_row(app: &App) -> (String, Control) {
    let l = app.settings.language;
    let get = Control::Button(Hit::VoiceGet, l.t("Download", "تحميل"), Kind::Usual);
    let size = match l {
        Language::English => format!("Speak and it writes, {} MB", voice::MEGABYTES),
        Language::Arabic => format!("تتحدث وهي تكتب، {} ميجابايت", voice::MEGABYTES),
    };
    match app.talk.files {
        Files::Missing => (size, get),
        Files::Fetching(percent) => {
            let line = match l {
                Language::English => format!("Downloading, {percent}%"),
                Language::Arabic => format!("جارٍ التحميل، {percent}%"),
            };
            (line, Control::Button(Hit::VoiceStop, l.t("Stop", "إيقاف"), Kind::Usual))
        }
        Files::Failed(Trouble::Stopped) => (l.t("It goes on from where it was", "يكمل من حيث توقف").into(), get),
        Files::Failed(Trouble::Offline) => (l.t("No answer from the internet", "لا يوجد رد من الإنترنت").into(), get),
        Files::Failed(Trouble::Broken) => (l.t("Is there room on the disk?", "هل توجد مساحة على القرص؟").into(), get),
        Files::Ready => {
            let line = match app.talk.key_free {
                false => l.t("Another app has this key", "يستخدمه برنامج آخر"),
                true => l.t("Hold it and speak", "اضغط وتحدّث"),
            };
            (line.into(), Control::Pick(Pick::Voice, 190.0))
        }
    }
}

fn spotify_row(app: &App) -> (&'static str, Control) {
    let l = app.settings.language;
    let connect = Control::Button(Hit::SpotifySteps(true), l.t("Connect", "ربط"), Kind::Usual);
    let end = |label| Control::Button(Hit::SpotifyForget, label, Kind::Usual);
    match app.connect.link {
        Link::Off => (l.t("Moves its own volume, with Premium", "التحكم في صوته من داخله، مع Premium"), connect),
        Link::Waiting => (l.t("Agree on the page in your browser", "وافق على الصفحة في المتصفح"), end(l.t("Cancel", "إلغاء"))),
        Link::On => (l.t("Connected with your account", "مربوط بحسابك"), end(l.t("Disconnect", "فصل"))),
        Link::Refused => (l.t("Spotify said no", "رفض Spotify ذلك"), connect),
        Link::Offline => (l.t("No answer from Spotify", "لا يوجد رد من Spotify"), connect),
    }
}

fn draw_settings(app: &mut App, c: &mut Canvas, now: Instant) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();

    let sections =
        [l.t("General", "عام"), l.t("Island", "الجزيرة"), l.t("Alerts", "التنبيهات"), l.t("Features", "المزايا"), l.t("About", "حول")];
    let choices: Vec<_> = sections.into_iter().enumerate().map(|(i, name)| (Hit::Section(i), name)).collect();
    segments(app, c, &choices, Some(app.section), MARGIN, 52.0, inner, 28.0, true);
    if app.linking() {
        return connect::draw(app, c, now);
    }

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
    let last = app.last_program.as_deref().map(program_name);
    let (talk, talk_control) = voice_row(app);
    let (link, link_control) = spotify_row(app);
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
                ("Place", "Below the edge or on it"),
                ("المكان", "تحت الحافة أو ملتصقة بها"),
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
            (
                icon::APP,
                last.as_deref().unwrap_or(l.t("Last app", "آخر برنامج")),
                l.t("Only in this app", "لهذا البرنامج"),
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
                ("Caps Lock", "And Num Lock, when you press them"),
                ("زر Caps Lock", "ومعه Num Lock، عند الضغط عليهما"),
                Flip(Switch::Keys),
            ),
            row(
                icon::HEADPHONES,
                ("Headphones and USB drives", "When you connect or remove them"),
                ("السماعات والفلاشات", "عند توصيلها أو فصلها"),
                Flip(Switch::Devices),
            ),
        ],
        FEATURES => vec![
            row(
                icon::GAMEPAD,
                ("Gaming mode", "FPS, CPU, GPU and RAM in games"),
                ("وضع الألعاب", "أرقام FPS وCPU وGPU وRAM أثناء اللعب"),
                Flip(Switch::Gaming),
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
                icon::APPS,
                ("App names", "Below the icons on the Apps page"),
                ("أسماء البرامج", "تحت الأيقونات في صفحة البرامج"),
                Flip(Switch::Names),
            ),
            (icon::SPEAK, l.t("Voice typing", "الكتابة بالصوت"), &*talk, talk_control),
            (icon::NOTE, "Spotify", link, link_control),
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
                icon::RESET,
                ("All settings", "Back to the start, your look stays"),
                ("كل الإعدادات", "العودة إلى البداية مع بقاء الشكل"),
                Button(Hit::ResetSettings, reset, kind),
            ),
            row(
                icon::CLOSE,
                ("Close the island", "The desktop icon starts it again"),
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
    if app.section == FEATURES && !app.elevated {
        rows.push(row(
            icon::SHIELD,
            ("FPS in games", "Needs administrator rights"),
            ("قياس FPS في الألعاب", "يحتاج صلاحيات المسؤول"),
            Button(Hit::Admin, l.t("Restart", "إعادة تشغيل"), Kind::Usual),
        ));
    }
    if app.section == ISLAND {
        card(c, p, MARGIN, STAGE_TOP, inner, STAGE_H);
        ui::preview(app, c, STAGE_TOP, inner - 16.0, now);
    }
    let top = rows_top(app.section);
    let bottom = top + rows.len() as f32 * ROW_H;
    card(c, p, MARGIN, top, inner, bottom - top);
    if app.section == ABOUT {
        // On the right in both languages. Arabic pages are drawn the other way round.
        let side = if l.rtl() { Align::Left } else { Align::Right };
        let author = l.t(crate::AUTHOR, crate::AUTHOR_ARABIC);
        c.text(author, MARGIN + 12.0, bottom + 8.0, inner - 24.0, 18.0, 11.5, 0, p.text2, side);
    }
    let right = page_w - MARGIN - 12.0;
    for (i, (sign, name, about, control)) in rows.into_iter().enumerate() {
        let y = top + i as f32 * ROW_H;
        let cy = y + ROW_H / 2.0;
        if i > 0 {
            c.fill_rect(MARGIN + 44.0, y, inner - 44.0, 1.0, p.hair);
        }
        c.icon(sign, MARGIN + 23.0, cy, 16.0, p.text2);
        let taken = match control {
            Flip(_) => SWITCH_W,
            Choose(_, w) => w,
            Pull(_) => TRACK_W + 12.0 + NUMBER_W,
            Control::Rule => RULE_W,
            Button(_, label, _) => c.measure(label, 12.0, 1) + 26.0,
            Control::None => 0.0,
        };
        let text_x = MARGIN + 44.0;
        let text_w = right - taken - 8.0 - text_x;
        c.text(name, text_x, y + 5.0, text_w, 20.0, 13.0, 1, p.text, Align::Left);
        c.text(about, text_x, y + 23.0, text_w, 17.0, 11.0, 0, p.text2, Align::Left);
        match control {
            Flip(which) => {
                let on = app.switched_on(which) && !(which == Switch::Notices && blocked);
                switch(app, c, which, on, right - SWITCH_W, cy);
                add_hit(app, Hit::Switch(which), MARGIN, y, inner, ROW_H);
            }
            Choose(which, w) => pick(app, c, which, right, cy, w),
            Pull(which) => pull(app, c, which, y),
            Control::Rule => rule(app, c, right, cy),
            Button(hit, label, kind) => {
                let w = (c.measure(label, 12.0, 1) + 26.0).max(72.0);
                button(app, c, hit, label, kind, right - w, cy - 13.0, w, 26.0);
            }
            Control::None => {}
        }
    }
}
