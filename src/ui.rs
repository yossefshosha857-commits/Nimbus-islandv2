// Native drawing for every island view. Coordinates are logical pixels in
// island space (origin at the island's top-left, flush with the screen top).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use crate::app::{
    App, CompactMode, Hit, LyricRow, LyricsState, Overlay, Panel, RectF, CLIP_ROWS, H_COMPACT,
    H_LINE, H_NOTICE, LYRICS_VIEW, W_CAL, W_CLIPS, W_COLORS, W_FOCUS, W_HOME, W_LINE, W_LYRICS,
};
use crate::clips::{ago, unix_ms, ClipKind};
use crate::gfx::{Align, Canvas, ART_LARGE, ART_SMALL};
use crate::lyrics::Lyrics;
use crate::system::{BatteryInfo, FpsStatus};
use crate::text::Fonts;
use crate::theme::{Palette, THEMES};
use crate::util::{
    add_days, argb, fade, format_countdown, format_time, iso_week_number, month_name, smoothstep, weekday, weekday_name, weekday_short,
};
use crate::workers::{ClipCmd, CLIP_THUMB, NOTICE_ICON};
use crate::PAD;

// ---------------------------------------------------------------------------
// Folded sizes
// ---------------------------------------------------------------------------

/// Texts of the folded pill and the room they need.
struct CompactLayout {
    main: String,
    main_w: f32,
    side: String,
    side_w: f32,
    content_w: f32,
}

/// Width of one value of the gaming HUD and the space between two of them.
const STAT_W: f32 = 62.0;
const STAT_GAP: f32 = 13.0;

fn compact_layout(app: &mut App, mode: CompactMode, now: Instant) -> CompactLayout {
    let scale = app.scale;
    let (main, side, sizes, limit, extra) = match mode {
        CompactMode::Line | CompactMode::Notice => (String::new(), String::new(), (12.0, 11.0), 0.0, 0.0),
        CompactMode::Idle => {
            let (time, period) = app.clock_strings();
            (time, period, (13.5, 11.0), 200.0, 4.0)
        }
        CompactMode::Media => {
            let title = app.media.title.trim();
            let title = if title.is_empty() { "Now playing" } else { title };
            (title.to_string(), String::new(), (12.5, 11.0), 136.0, ART_SMALL + 8.0 + 9.0 + 11.0)
        }
        CompactMode::Timer => {
            let tag = if app.timer.done {
                "Done"
            } else if app.timer.running {
                "Focus"
            } else {
                "Paused"
            };
            let label = format_countdown(app.timer_remaining_ms(now) as u128);
            (label, tag.to_string(), (13.5, 11.0), 200.0, 16.0 + 7.0 + 6.0)
        }
        CompactMode::Game => {
            // The name of the game first, then only the numbers. Their places
            // are fixed, so the HUD keeps still while they change.
            match app.hud.as_ref().filter(|h| h.intro_until.is_some()) {
                Some(hud) if app.hud_fps_status == FpsStatus::NeedsAdmin => {
                    (hud.name.clone(), "FPS needs admin".to_string(), (12.5, 11.0), 180.0, 27.0 + 10.0)
                }
                Some(hud) => (hud.name.clone(), String::new(), (12.5, 11.0), 240.0, 27.0),
                None => (String::new(), String::new(), (12.5, 11.0), 0.0, STAT_W * 4.0 + STAT_GAP * 3.0),
            }
        }
    };
    if mode == CompactMode::Media && app.lyric_w > 0.0 {
        // The line that is being sung, or the title while nobody sings.
        let main = app.lyric_text().map_or(main, str::to_string);
        let main_w = app.lyric_w;
        return CompactLayout { content_w: main_w + extra, main, main_w, side, side_w: 0.0 };
    }
    let main_w = app.fonts.measure(&main, sizes.0, 1, scale).min(limit);
    let side_w = app.fonts.measure(&side, sizes.1, 1, scale);
    CompactLayout { content_w: main_w + side_w + extra, main, main_w, side, side_w }
}

pub fn compact_target_width(app: &mut App, mode: CompactMode) -> f32 {
    if mode == CompactMode::Line {
        return W_LINE;
    }
    if mode == CompactMode::Notice {
        return notice_width(app);
    }
    let content = compact_layout(app, mode, Instant::now()).content_w;
    // Whole, even pixels keep the folded pill centred and sharp.
    ((content + 28.0).max(88.0) / 2.0).ceil() * 2.0
}

/// Longest line of a song on the folded pill.
const LYRIC_LIMIT: f32 = 316.0;
/// Font sizes there: the usual one, and one for lines that need more room.
const LYRIC_SIZES: (f32, f32) = (12.5, 11.0);
/// Height of a row on the lyrics page, the space after a line, the font size
/// and the room for the text.
pub const LYRIC_ROW: f32 = 21.0;
const LYRIC_GAP: f32 = 8.0;
const LYRIC_SIZE: f32 = 14.5;
const LYRIC_PAGE_W: f32 = W_LYRICS - 48.0;

/// Room that the lines of a song need on the folded pill.
pub fn lyric_width(fonts: &mut Fonts, scale: f32, lyrics: &Lyrics, title: &str) -> f32 {
    let title = fonts.measure(title, LYRIC_SIZES.0, 1, scale).min(200.0);
    let texts = lyrics.lines.iter().map(|l| fonts.measure(&l.text, LYRIC_SIZES.0, 1, scale));
    texts.fold(title, f32::max).clamp(80.0, LYRIC_LIMIT)
}

/// Break the lines so that they fit on the page. Returns their total height too.
pub fn lyric_rows(fonts: &mut Fonts, scale: f32, lyrics: &Lyrics) -> (Vec<LyricRow>, f32) {
    let mut rows = Vec::new();
    let mut y = 0.0;
    for (line, l) in lyrics.lines.iter().enumerate() {
        if l.text.is_empty() {
            if lyrics.timed {
                rows.push(LyricRow { line, text: "♪".to_string(), y });
                y += LYRIC_ROW + LYRIC_GAP;
            } else {
                y += LYRIC_GAP * 1.5; // The space between two verses.
            }
            continue;
        }
        let mut row = String::new();
        for word in l.text.split(' ') {
            let longer = if row.is_empty() { word.to_string() } else { format!("{row} {word}") };
            if !row.is_empty() && fonts.measure(&longer, LYRIC_SIZE, 1, scale) > LYRIC_PAGE_W {
                rows.push(LyricRow { line, text: std::mem::replace(&mut row, word.to_string()), y });
                y += LYRIC_ROW;
            } else {
                row = longer;
            }
        }
        rows.push(LyricRow { line, text: row, y });
        y += LYRIC_ROW + LYRIC_GAP;
    }
    (rows, (y - LYRIC_GAP).max(0.0))
}

/// Left edge and right margin of the texts of a notification.
const NOTICE_TEXT_X: f32 = 12.0 + NOTICE_ICON + 10.0;
const NOTICE_MARGIN: f32 = 20.0;

/// Room for the program's name, or 0 when the title already tells it.
fn notice_app_width(app: &mut App) -> f32 {
    let Some(n) = app.notice.as_ref().map(|n| &n.notice) else { return 0.0 };
    if n.app.is_empty() || n.app == n.title {
        return 0.0;
    }
    app.fonts.measure(&n.app, 11.0, 0, app.scale).min(110.0)
}

fn notice_width(app: &mut App) -> f32 {
    let app_w = notice_app_width(app);
    let Some(n) = app.notice.as_ref().map(|n| &n.notice) else { return W_LINE };
    let title = app.fonts.measure(&n.title, 13.0, 1, app.scale) + if app_w > 0.0 { app_w + 12.0 } else { 0.0 };
    let body = app.fonts.measure(&n.body, 12.0, 0, app.scale);
    let width = NOTICE_TEXT_X + title.max(body) + 2.0 + NOTICE_MARGIN;
    (width.clamp(200.0, 344.0) / 2.0).ceil() * 2.0
}

// ---------------------------------------------------------------------------
// Shell
// ---------------------------------------------------------------------------

fn draw_shell(app: &App, c: &mut Canvas) {
    let p = app.palette;
    let w = app.island_w;
    let h = app.island_h;
    let r = app.island_r.clamp(0.0, w / 2.0).min(h);
    // The top corners curve outwards, so the island grows out of the screen edge.
    let flare = (h * 0.28).min(8.0);
    let depth = (h / H_COMPACT).min(1.0);

    c.alpha = 1.0;
    c.ox = PAD;
    c.oy = 0.0;

    // Soft shadow to the sides and below. The shell is opaque, so the area
    // under it is skipped.
    c.clip_exclude(1.0, 0.0, w - 2.0, h - r);
    for (off, alpha) in [(6.0f32, 12u8), (3.4, 20), (1.4, 34)] {
        let off = off * depth;
        c.fill_shell(-off, 0.0, w + off * 2.0, h + off * 1.3, r + off, argb(alpha, 0, 0, 0));
    }
    c.clip_reset();

    c.fill_notch(0.0, w, h, r, flare, p.bg);
    // A faint edge separates it from windows of the same colour.
    let edge = smoothstep((h - H_LINE) / (H_COMPACT - H_LINE));
    if edge > 0.02 {
        c.stroke_notch(0.5, w - 1.0, h - 0.5, r - 0.5, flare, 1.0, fade(p.edge, edge));
    }
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

fn icon_play(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.fill_triangle(
        [
            (cx - s * 0.30, cy - s * 0.46),
            (cx - s * 0.30, cy + s * 0.46),
            (cx + s * 0.48, cy),
        ],
        color,
    );
}

fn icon_pause(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.fill_round(cx - s * 0.38, cy - s * 0.44, s * 0.27, s * 0.88, s * 0.10, color);
    c.fill_round(cx + s * 0.11, cy - s * 0.44, s * 0.27, s * 0.88, s * 0.10, color);
}

fn icon_prev(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.line(cx - s * 0.40, cy - s * 0.48, cx - s * 0.40, cy + s * 0.48, s * 0.16, color, true);
    c.fill_triangle(
        [
            (cx + s * 0.42, cy - s * 0.48),
            (cx + s * 0.42, cy + s * 0.48),
            (cx - s * 0.30, cy),
        ],
        color,
    );
}

fn icon_next(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.line(cx + s * 0.40, cy - s * 0.48, cx + s * 0.40, cy + s * 0.48, s * 0.16, color, true);
    c.fill_triangle(
        [
            (cx - s * 0.42, cy - s * 0.48),
            (cx - s * 0.42, cy + s * 0.48),
            (cx + s * 0.30, cy),
        ],
        color,
    );
}

fn icon_speaker(c: &mut Canvas, cx: f32, cy: f32, s: f32, level: i32, muted: bool, color: u32) {
    // Speaker body.
    c.fill_round(cx - s * 0.62, cy - s * 0.20, s * 0.34, s * 0.40, s * 0.10, color);
    c.fill_triangle(
        [
            (cx - s * 0.34, cy - s * 0.20),
            (cx - s * 0.34, cy + s * 0.20),
            (cx - s * 0.02, cy + s * 0.48),
        ],
        color,
    );
    c.fill_triangle(
        [
            (cx - s * 0.34, cy - s * 0.20),
            (cx - s * 0.02, cy - s * 0.48),
            (cx - s * 0.02, cy + s * 0.48),
        ],
        color,
    );
    c.fill_round(cx - s * 0.06, cy - s * 0.48, s * 0.16, s * 0.96, s * 0.05, color);
    if muted {
        c.line(cx + s * 0.12, cy - s * 0.26, cx + s * 0.62, cy + s * 0.26, s * 0.12, color, true);
        c.line(cx + s * 0.62, cy - s * 0.26, cx + s * 0.12, cy + s * 0.26, s * 0.12, color, true);
    } else {
        let r1 = s * 0.46;
        c.arc(cx + s * 0.10, cy, r1, s * 0.11, -48.0, 96.0, color);
        if level >= 2 {
            let r2 = s * 0.78;
            c.arc(cx + s * 0.10, cy, r2, s * 0.11, -46.0, 92.0, color);
        }
    }
}

fn icon_note(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.fill_circle(cx - s * 0.30, cy + s * 0.34, s * 0.20, color);
    c.fill_circle(cx + s * 0.36, cy + s * 0.22, s * 0.20, color);
    c.line(cx - s * 0.12, cy + s * 0.30, cx - s * 0.12, cy - s * 0.52, s * 0.13, color, true);
    c.line(cx + s * 0.54, cy + s * 0.18, cx + s * 0.54, cy - s * 0.64, s * 0.13, color, true);
    c.line(cx - s * 0.12, cy - s * 0.52, cx + s * 0.54, cy - s * 0.64, s * 0.15, color, false);
}

fn icon_stopwatch(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.stroke_circle(cx, cy + s * 0.10, s * 0.50, s * 0.115, color);
    c.line(cx, cy - s * 0.60, cx, cy - s * 0.42, s * 0.13, color, true);
    c.line(cx - s * 0.18, cy - s * 0.60, cx + s * 0.18, cy - s * 0.60, s * 0.13, color, true);
    c.line(cx, cy + s * 0.10, cx, cy - s * 0.20, s * 0.11, color, true);
    c.line(cx, cy + s * 0.10, cx + s * 0.22, cy + s * 0.26, s * 0.11, color, true);
}

fn icon_calendar(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.stroke_round(cx - s * 0.52, cy - s * 0.40, s * 1.04, s * 0.96, s * 0.22, s * 0.11, color);
    c.line(cx - s * 0.50, cy - s * 0.12, cx + s * 0.50, cy - s * 0.12, s * 0.10, color, true);
    c.line(cx - s * 0.26, cy - s * 0.62, cx - s * 0.26, cy - s * 0.32, s * 0.12, color, true);
    c.line(cx + s * 0.26, cy - s * 0.62, cx + s * 0.26, cy - s * 0.32, s * 0.12, color, true);
}

fn icon_gamepad(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.stroke_round(cx - s * 0.58, cy - s * 0.30, s * 1.16, s * 0.62, s * 0.30, s * 0.11, color);
    c.line(cx - s * 0.34, cy + s * 0.01, cx - s * 0.12, cy + s * 0.01, s * 0.10, color, true);
    c.line(cx - s * 0.23, cy - s * 0.12, cx - s * 0.23, cy + s * 0.14, s * 0.10, color, true);
    c.fill_circle(cx + s * 0.24, cy - s * 0.07, s * 0.065, color);
    c.fill_circle(cx + s * 0.40, cy + s * 0.08, s * 0.065, color);
}

fn icon_chevron(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32, left: bool) {
    let dir = if left { -1.0 } else { 1.0 };
    c.stroke_polyline(
        &[
            (cx - dir * s * 0.24, cy - s * 0.44),
            (cx + dir * s * 0.26, cy),
            (cx - dir * s * 0.24, cy + s * 0.44),
        ],
        s * 0.16,
        color,
    );
}

fn icon_reset(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.arc(cx, cy, s * 0.48, s * 0.12, -40.0, 290.0, color);
    // Arrow head at the open end.
    c.fill_triangle(
        [
            (cx + s * 0.26, cy - s * 0.50),
            (cx + s * 0.56, cy - s * 0.24),
            (cx + s * 0.16, cy - s * 0.20),
        ],
        color,
    );
}

/// Three dots of paint.
fn icon_colors(c: &mut Canvas, p: Palette, cx: f32, cy: f32) {
    c.fill_circle(cx, cy - 4.4, 3.7, p.red);
    c.fill_circle(cx - 4.9, cy + 3.7, 3.7, p.green);
    c.fill_circle(cx + 4.9, cy + 3.7, 3.7, p.blue);
}

fn icon_check(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let points = [
        (cx - s * 0.46, cy + s * 0.02),
        (cx - s * 0.12, cy + s * 0.36),
        (cx + s * 0.48, cy - s * 0.34),
    ];
    c.stroke_polyline(&points, s * 0.17, color);
}

fn icon_clipboard(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.stroke_round(cx - s * 0.42, cy - s * 0.44, s * 0.84, s * 1.0, s * 0.20, s * 0.11, color);
    c.fill_round(cx - s * 0.21, cy - s * 0.60, s * 0.42, s * 0.28, s * 0.10, color);
    c.line(cx - s * 0.18, cy + s * 0.04, cx + s * 0.18, cy + s * 0.04, s * 0.10, color, true);
    c.line(cx - s * 0.18, cy + s * 0.27, cx + s * 0.06, cy + s * 0.27, s * 0.10, color, true);
}

fn icon_mic(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.fill_round(cx - s * 0.20, cy - s * 0.60, s * 0.40, s * 0.70, s * 0.20, color);
    c.arc(cx, cy - s * 0.10, s * 0.40, s * 0.11, 5.0, 170.0, color);
    c.line(cx, cy + s * 0.30, cx, cy + s * 0.54, s * 0.11, color, true);
    c.line(cx - s * 0.20, cy + s * 0.56, cx + s * 0.20, cy + s * 0.56, s * 0.11, color, true);
}

fn icon_text(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    for (y, right) in [(-0.34, 0.46), (0.0, 0.46), (0.34, 0.10)] {
        c.line(cx - s * 0.46, cy + s * y, cx + s * right, cy + s * y, s * 0.12, color, true);
    }
}

fn icon_file(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.stroke_round(cx - s * 0.36, cy - s * 0.50, s * 0.72, s * 1.0, s * 0.16, s * 0.11, color);
    c.line(cx - s * 0.12, cy + s * 0.02, cx + s * 0.12, cy + s * 0.02, s * 0.10, color, true);
    c.line(cx - s * 0.12, cy + s * 0.24, cx + s * 0.12, cy + s * 0.24, s * 0.10, color, true);
}

fn icon_picture(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    c.stroke_round(cx - s * 0.54, cy - s * 0.42, s * 1.08, s * 0.84, s * 0.18, s * 0.11, color);
    c.fill_circle(cx - s * 0.22, cy - s * 0.12, s * 0.10, color);
    let hill = [(cx - s * 0.36, cy + s * 0.24), (cx + s * 0.08, cy - s * 0.08), (cx + s * 0.38, cy + s * 0.24)];
    c.stroke_polyline(&hill, s * 0.11, color);
}

fn icon_bell(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let w = s * 0.12;
    c.arc(cx, cy - s * 0.10, s * 0.32, w, 180.0, 180.0, color);
    c.line(cx - s * 0.32, cy - s * 0.10, cx - s * 0.32, cy + s * 0.18, w, color, true);
    c.line(cx + s * 0.32, cy - s * 0.10, cx + s * 0.32, cy + s * 0.18, w, color, true);
    c.line(cx - s * 0.48, cy + s * 0.24, cx + s * 0.48, cy + s * 0.24, w, color, true);
    c.fill_circle(cx, cy + s * 0.44, s * 0.10, color);
}

fn icon_close(c: &mut Canvas, cx: f32, cy: f32, s: f32, color: u32) {
    let d = s * 0.5;
    c.line(cx - d, cy - d, cx + d, cy + d, s * 0.18, color, true);
    c.line(cx - d, cy + d, cx + d, cy - d, s * 0.18, color, true);
}

/// Round button with a hover state.
fn round_button(c: &mut Canvas, p: Palette, cx: f32, cy: f32, r: f32, hovered: bool) {
    c.fill_circle(cx, cy, r, if hovered { p.control_hover } else { p.control });
}

fn bar(c: &mut Canvas, p: Palette, x: f32, y: f32, w: f32, value: f32, color: u32) {
    c.fill_round(x, y, w, 4.0, 2.0, p.track);
    if value > 0.001 {
        c.fill_round(x, y, (w * value).max(4.0), 4.0, 2.0, color);
    }
}

// ---------------------------------------------------------------------------
// Public paint entry point
// ---------------------------------------------------------------------------

/// The folded content is gone before the page appears, so they never overlap.
const FOLDED_UNTIL: f32 = 0.4;
const PAGE_FROM: f32 = 0.3;

/// Everything the cached scene shows, folded into one number. The scene is only
/// drawn again when this changes; the equalizer is drawn on top of it.
pub fn scene_key(app: &App, now: Instant) -> u64 {
    let mut h = DefaultHasher::new();
    let mode = app.compact_mode();
    [app.scale, app.island_w, app.island_h, app.island_r, app.open_t, app.panel_t]
        .map(f32::to_bits)
        .hash(&mut h);
    app.theme.hash(&mut h);
    (mode, app.panel, app.work.left, app.work.top, app.work.right).hash(&mut h);

    let compact = app.open_t < FOLDED_UNTIL;
    let open = app.open_t > PAGE_FROM;
    let home = open && app.panel == Panel::Home;
    let focus = open && app.panel == Panel::Focus;
    let clock = (app.local.wHour, app.local.wMinute, app.local_today());

    if compact {
        match mode {
            CompactMode::Idle => clock.hash(&mut h),
            CompactMode::Media => {
                (&app.media.title, app.art_version, app.lyrics_version).hash(&mut h);
                if app.lyric_w > 0.0 {
                    (app.lyric_line, app.lyric_t.to_bits()).hash(&mut h);
                }
            }
            CompactMode::Line => {
                (app.media.playing, app.timer.running, app.timer.done).hash(&mut h);
                (app.timer_fraction(now) * W_LINE * app.scale).round().to_bits().hash(&mut h);
            }
            CompactMode::Notice => {
                // Every notification ends at another time.
                app.notice.as_ref().map(|n| n.until).hash(&mut h);
                app.hud_t.to_bits().hash(&mut h);
            }
            CompactMode::Timer | CompactMode::Game => {}
        }
    }
    if (compact && mode == CompactMode::Timer) || focus {
        let t = &app.timer;
        (t.minutes, t.total_ms, t.running, t.done, app.timer_paused(now)).hash(&mut h);
        format_countdown(app.timer_remaining_ms(now) as u128).hash(&mut h);
    }
    if open {
        app.hover_hit.hash(&mut h);
    }
    if home {
        let m = &app.media;
        clock.hash(&mut h);
        (m.ok, m.has_session, m.playing, m.can_next, m.can_prev, app.art_version).hash(&mut h);
        (&m.title, &m.artist, &m.album, &m.source_label).hash(&mut h);
        let (pos, dur) = app.media_position();
        let knob = if dur > 0.0 { pos / dur * PROGRESS_W as f64 } else { 0.0 };
        (pos as u64, dur as u64, (knob * app.scale as f64) as i32).hash(&mut h);
        (app.audio.ok, app.audio.muted, app.dragging_volume).hash(&mut h);
        app.audio.volume.to_bits().hash(&mut h);
        app.battery.as_ref().map(|b| (b.percent, b.charging)).hash(&mut h);
    }
    if open && app.panel == Panel::Calendar {
        let c = &app.calendar;
        app.local_today().hash(&mut h);
        (c.view_year, c.view_month, c.selected_y, c.selected_m, c.selected_d).hash(&mut h);
    }
    if open && app.panel == Panel::Clips {
        (app.clips_version, app.clips_scroll, app.clips_enabled).hash(&mut h);
        (app.clip_copied.map(|c| c.0), app.clear_armed.is_some()).hash(&mut h);
        let now = unix_ms();
        for clip in app.clips.iter().skip(app.clips_scroll).take(CLIP_ROWS) {
            ago(now, clip.at).hash(&mut h);
        }
    }
    if open && app.panel == Panel::Lyrics {
        (app.lyrics_version, app.lyric_line, app.lyric_y.to_bits()).hash(&mut h);
        (&app.media.title, app.media.has_session, app.media.playing).hash(&mut h);
    }
    if let Some(hud) = app.hud.as_ref().filter(|_| compact) {
        (&hud.name, hud.intro_until.is_some(), app.hud_t.to_bits()).hash(&mut h);
        (app.hud_fps, app.hud_fps_status, app.hud_ram_percent).hash(&mut h);
        (app.hud_cpu.round() as i32, app.gpu_percent.map(|v| v.round() as i32)).hash(&mut h);
    }
    h.finish()
}

/// Show one frame. `scene_changed` redraws the cached scene first.
pub fn paint(app: &mut App, now: Instant, scene_changed: bool) {
    let t = now.duration_since(app.started).as_secs_f32();
    let scale = app.scale;
    let work_w = app.work.right - app.work.left;
    let mut win_w = ((app.island_w + 2.0 * PAD) * scale - 0.01).ceil() as i32;
    // Same parity as the screen, so the island does not shake by half a pixel
    // while its width changes.
    win_w += (work_w - win_w).rem_euclid(2);
    let win_w = win_w.clamp(1, app.target.max_w);
    let win_h = (((app.island_h + PAD) * scale).ceil() as i32).clamp(1, app.target.max_h);
    app.win_x = app.work.left + (work_w - win_w) / 2;
    app.win_y = app.work.top; // flush with the top edge of the monitor
    app.win_w = win_w;
    app.win_h = win_h;
    // Left edge of the island inside the window. Drawing code adds PAD itself.
    app.origin_px = (win_w as f32 - app.island_w * scale) / 2.0;
    let dx = app.origin_px - PAD * scale;

    if scene_changed {
        app.scene.clear(win_w, win_h);
        app.scene.set_transform(scale, dx, 0.0);
        let mut c = app.scene.canvas(&mut app.fonts, PAD);
        draw_scene(app, &mut c, now);
    }

    app.target.copy_from(&app.scene, win_w, win_h);
    if let Some((x, cy, alpha)) = app.overlay.equalizer {
        app.target.set_transform(scale, dx, 0.0);
        let mut c = app.target.canvas(&mut app.fonts, PAD);
        c.alpha = alpha;
        draw_equalizer(&mut c, app.palette.green, x, cy, t);
    }

    // Hand the premultiplied BGRA pixels to the layered window.
    unsafe {
        let dst = POINT { x: app.win_x, y: app.win_y };
        let size = SIZE { cx: win_w, cy: win_h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let _ = UpdateLayeredWindow(
            app.hwnd,
            None,
            Some(&dst),
            Some(&size),
            Some(app.target.hdc),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
    }
}

fn draw_scene(app: &mut App, c: &mut Canvas, now: Instant) {
    app.hits.clear();
    app.overlay = Overlay::default();
    draw_shell(app, c);

    let open = app.open_t.clamp(0.0, 1.0);
    if open < FOLDED_UNTIL {
        draw_compact(app, c, 1.0 - open / FOLDED_UNTIL, now);
    }
    if open > PAGE_FROM {
        let alpha = smoothstep((open - PAGE_FROM) / (1.0 - PAGE_FROM)) * smoothstep(app.panel_t);
        let slide = (1.0 - crate::util::ease_out(app.panel_t)) * 6.0;
        if alpha > 0.01 {
            // Clip page content to the current island bounds while it resizes.
            c.alpha = 1.0;
            c.ox = PAD;
            c.oy = 0.0;
            c.clip_shell(0.0, 0.0, app.island_w, app.island_h, app.island_r);
            c.alpha = alpha;
            c.oy = slide;
            // Pages stay centred while the island is wider or narrower.
            let page_w = match app.panel {
                Panel::Home => W_HOME,
                Panel::Focus => W_FOCUS,
                Panel::Calendar => W_CAL,
                Panel::Colors => W_COLORS,
                Panel::Clips => W_CLIPS,
                Panel::Lyrics => W_LYRICS,
            };
            c.ox = PAD + (app.island_w - page_w) / 2.0;
            match app.panel {
                Panel::Home => draw_home(app, c),
                Panel::Focus => draw_focus(app, c, now),
                Panel::Calendar => draw_calendar(app, c),
                Panel::Colors => draw_colors(app, c),
                Panel::Clips => draw_clips(app, c),
                Panel::Lyrics => draw_lyrics(app, c),
            }
            c.oy = 0.0;
            c.ox = PAD;
            c.alpha = 1.0;
            c.clip_reset();
        }
    }
}

fn draw_equalizer(c: &mut Canvas, color: u32, x: f32, cy: f32, t: f32) {
    for i in 0..3 {
        let height = 3.5 + 7.5 * (t * 6.4 + i as f32 * 1.7).sin().abs();
        c.fill_round(x + i as f32 * 4.0, cy - height / 2.0, 2.6, height, 1.3, color);
    }
}

fn add_hit(app: &mut App, hit: Hit, x: f32, y: f32, w: f32, h: f32) {
    app.hits.push((hit, RectF::new(x, y, w, h)));
}

// ---------------------------------------------------------------------------
// Folded island
// ---------------------------------------------------------------------------

fn draw_compact(app: &mut App, c: &mut Canvas, alpha: f32, now: Instant) {
    let p = app.palette;
    let mode = app.compact_mode();
    let (w, h) = (app.island_w, app.island_h);
    if mode == CompactMode::Line {
        // Fades in once the shell has become thin.
        c.alpha = alpha * (1.0 - (h - H_LINE) / 12.0).clamp(0.0, 1.0);
        draw_line(app, c, now);
        c.alpha = 1.0;
        return;
    }
    let mut alpha = alpha * smoothstep((h - 14.0) / (H_COMPACT - 14.0));
    if matches!(mode, CompactMode::Game | CompactMode::Notice) {
        alpha *= smoothstep(app.hud_t);
    }
    if alpha < 0.01 {
        return;
    }
    if mode == CompactMode::Notice {
        c.alpha = alpha;
        c.clip_shell(0.0, 0.0, w, h, app.island_r);
        draw_notice(app, c);
        c.clip_reset();
        c.alpha = 1.0;
        return;
    }
    let l = compact_layout(app, mode, now);
    let x = (w - l.content_w) / 2.0;
    let cy = h / 2.0;
    c.alpha = alpha;
    c.clip_shell(0.0, 0.0, w, h, app.island_r);
    match mode {
        CompactMode::Line | CompactMode::Notice => {}
        CompactMode::Idle => {
            c.text(&l.main, x, cy - 10.0, l.main_w + 4.0, 20.0, 13.5, 1, p.text, Align::Left);
            c.text(&l.side, x + l.main_w + 4.0, cy - 9.0, l.side_w + 4.0, 20.0, 11.0, 1, p.text2, Align::Left);
        }
        CompactMode::Media => {
            let art_y = cy - ART_SMALL / 2.0;
            if let Some(art) = &app.art {
                c.draw_art(art, x, art_y, ART_SMALL);
            } else {
                c.fill_round(x, art_y, ART_SMALL, ART_SMALL, 6.0, p.control);
                icon_note(c, x + 10.0, cy, 11.0, p.text2);
            }
            let text_x = x + ART_SMALL + 8.0;
            if app.lyric_w > 0.0 {
                let (usual, small) = LYRIC_SIZES;
                let size = if c.measure(&l.main, usual, 1) > l.main_w { small } else { usual };
                c.alpha = alpha * smoothstep(app.lyric_t);
                c.text(&l.main, text_x, cy - 10.0, l.main_w + 2.0, 20.0, size, 1, p.text, Align::Center);
                c.alpha = alpha;
            } else {
                c.text(&l.main, text_x, cy - 10.0, l.main_w + 2.0, 20.0, 12.5, 1, p.text, Align::Left);
            }
            app.overlay.equalizer = Some((text_x + l.main_w + 9.0, cy, alpha));
        }
        CompactMode::Timer => {
            let color = if app.timer.done { p.green } else { p.orange };
            c.stroke_circle(x + 8.0, cy, 6.8, 2.4, p.track);
            c.arc(x + 8.0, cy, 6.8, 2.4, -90.0, 360.0 * app.timer_fraction(now), color);
            let text_x = x + 23.0;
            c.text(&l.main, text_x, cy - 10.0, l.main_w + 4.0, 20.0, 13.5, 1, p.text, Align::Left);
            let side_x = text_x + l.main_w + 6.0;
            c.text(&l.side, side_x, cy - 9.0, l.side_w + 4.0, 20.0, 11.0, 1, color, Align::Left);
        }
        CompactMode::Game if !l.main.is_empty() => {
            icon_gamepad(c, x + 9.5, cy, 16.0, p.green);
            c.text(&l.main, x + 27.0, cy - 10.0, l.main_w + 2.0, 20.0, 12.5, 1, p.text, Align::Left);
            let side_x = x + 27.0 + l.main_w + 10.0;
            c.text(&l.side, side_x, cy - 9.0, l.side_w + 4.0, 20.0, 11.0, 1, p.yellow, Align::Left);
        }
        CompactMode::Game => {
            // Plain numbers in one colour. Nothing here grows or blinks.
            for (i, (name, value)) in game_stats(app).iter().enumerate() {
                let sx = x + (STAT_W + STAT_GAP) * i as f32;
                c.text(name, sx, cy - 9.0, 30.0, 19.0, 10.5, 1, p.text2, Align::Left);
                c.text(value, sx + 27.0, cy - 10.0, 42.0, 20.0, 14.0, 1, p.text, Align::Left);
            }
        }
    }
    c.clip_reset();
    c.alpha = 1.0;
}

/// A notification: icon, title, name of the program and one line of text.
fn draw_notice(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let width = notice_width(app);
    let app_w = notice_app_width(app);
    let Some(shown) = &app.notice else { return };
    let n = &shown.notice;
    // Centred while the island is still growing.
    let x = (app.island_w - width) / 2.0;
    let y = (app.island_h - H_NOTICE) / 2.0;
    let icon_y = y + (H_NOTICE - NOTICE_ICON) / 2.0;
    match &shown.icon {
        Some(icon) => c.draw_picture(icon, x + 12.0, icon_y, NOTICE_ICON, NOTICE_ICON),
        None => {
            c.fill_round(x + 12.0, icon_y, NOTICE_ICON, NOTICE_ICON, 9.0, p.control);
            icon_bell(c, x + 12.0 + NOTICE_ICON / 2.0, icon_y + NOTICE_ICON / 2.0, 17.0, p.orange);
        }
    }
    let text_x = x + NOTICE_TEXT_X;
    let text_w = width - NOTICE_TEXT_X - NOTICE_MARGIN + 2.0;
    let title_y = if n.body.is_empty() { y + 18.0 } else { y + 9.0 };
    let title_w = if app_w > 0.0 { text_w - app_w - 10.0 } else { text_w };
    c.text(&n.title, text_x, title_y, title_w, 20.0, 13.0, 1, p.text, Align::Left);
    if app_w > 0.0 {
        c.text(&n.app, text_x + text_w - app_w - 2.0, title_y, app_w + 2.0, 20.0, 11.0, 0, p.text2, Align::Right);
    }
    c.text(&n.body, text_x, y + 28.0, text_w, 18.0, 12.0, 0, p.text2, Align::Left);
}

/// The thin line shown while a browser is in front. It has no moving parts; its
/// colour tells what is going on.
fn draw_line(app: &App, c: &mut Canvas, now: Instant) {
    let p = app.palette;
    let inset = 8.0;
    let (w, y) = (app.island_w - inset * 2.0, 1.4);
    let active = app.timer.running || app.timer.done || app.timer_paused(now);
    if active {
        let color = if app.timer.done { p.green } else { p.orange };
        c.fill_round(inset, y, w, 2.0, 1.0, p.track);
        c.fill_round(inset, y, (w * app.timer_fraction(now)).max(2.0), 2.0, 1.0, color);
    } else {
        let playing = app.media.has_session && app.media.playing;
        c.fill_round(inset, y, w, 2.0, 1.0, if playing { fade(p.green, 0.8) } else { fade(p.text, 0.43) });
    }
}

/// Names and values of the gaming HUD.
fn game_stats(app: &App) -> [(&'static str, String); 4] {
    let percent = |v: Option<f32>| v.map_or("--".to_string(), |v| format!("{}%", v.round() as i32));
    [
        ("FPS", app.hud_fps.map_or("--".to_string(), |v| v.to_string())),
        ("CPU", percent(Some(app.hud_cpu))),
        ("GPU", percent(app.gpu_percent)),
        ("RAM", percent(Some(app.hud_ram_percent as f32))),
    ]
}

// ---------------------------------------------------------------------------
// Home
// ---------------------------------------------------------------------------

fn media_texts(app: &App) -> (String, String, bool) {
    let m = &app.media;
    if !m.ok {
        return (
            "Media unavailable".to_string(),
            "Reconnecting to Windows media…".to_string(),
            false,
        );
    }
    if m.has_session {
        let title = if m.title.trim().is_empty() {
            "Unknown title".to_string()
        } else {
            m.title.clone()
        };
        let mut pieces: Vec<String> = Vec::new();
        let by = if !m.artist.trim().is_empty() {
            Some(m.artist.trim().to_string())
        } else if !m.album.trim().is_empty() {
            Some(m.album.trim().to_string())
        } else {
            None
        };
        if let Some(b) = by {
            pieces.push(b);
        }
        let lower_label = m.source_label.to_ascii_lowercase();
        if !m.source_label.is_empty()
            && !pieces
                .iter()
                .any(|p| p.to_ascii_lowercase() == lower_label)
        {
            pieces.push(m.source_label.clone());
        }
        let sub = if pieces.is_empty() {
            "Now playing".to_string()
        } else {
            pieces.join(" · ")
        };
        (title, sub, true)
    } else {
        (
            "Nothing playing".to_string(),
            "Play something in any app".to_string(),
            false,
        )
    }
}

/// Small battery symbol with its level, `x` is the left edge.
fn draw_battery(c: &mut Canvas, p: Palette, b: &BatteryInfo, x: f32, cy: f32) {
    let color = if b.charging {
        p.green
    } else if b.percent <= 20 {
        p.red
    } else {
        p.text2
    };
    c.stroke_round(x, cy - 5.0, 19.0, 10.0, 3.0, 1.2, fade(color, 0.7));
    c.fill_round(x + 20.2, cy - 2.0, 1.8, 4.0, 0.9, fade(color, 0.7));
    let level = (b.percent as f32 / 100.0).clamp(0.0, 1.0);
    c.fill_round(x + 2.0, cy - 3.0, (15.0 * level).max(2.0), 6.0, 1.6, color);
    c.text(&format!("{}%", b.percent), x + 26.0, cy - 9.0, 40.0, 18.0, 12.0, 1, color, Align::Left);
}

/// Track and position of the volume slider and the song progress bar.
const VOLUME_X: f32 = 56.0;
const VOLUME_W: f32 = W_HOME - 56.0 - 62.0;
const PROGRESS_X: f32 = 68.0;
const PROGRESS_W: f32 = W_HOME - 2.0 * PROGRESS_X;

fn draw_home(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let hover = app.hover_hit;

    // ---- Name ----
    let name_w = c.measure("Nimbus Island", 11.5, 1);
    c.text("Nimbus Island", 21.0, 8.0, name_w + 4.0, 16.0, 11.5, 1, p.text, Align::Left);
    c.text(crate::AUTHOR, 21.0 + name_w + 5.0, 8.0, 160.0, 16.0, 11.5, 0, p.text2, Align::Left);

    // ---- Clock and shortcuts ----
    let (time, period) = app.clock_strings();
    let time_w = c.measure(&time, 36.0, 1);
    c.text(&time, 20.0, 22.0, time_w + 8.0, 44.0, 36.0, 1, p.text, Align::Left);
    c.text(&period, 20.0 + time_w + 6.0, 42.0, 34.0, 20.0, 14.0, 1, p.text2, Align::Left);
    let date = app.date_line();
    let date_w = c.measure(&date, 12.5, 0);
    c.text(&date, 21.0, 64.0, date_w + 4.0, 18.0, 12.5, 0, p.text2, Align::Left);
    if let Some(b) = &app.battery {
        draw_battery(c, p, b, 21.0 + date_w + 14.0, 73.0);
    }
    let (colors_x, focus_x, cal_x, top_y) = (W_HOME - 116.0, W_HOME - 76.0, W_HOME - 36.0, 44.0);
    let (clips_x, lyrics_x) = (W_HOME - 156.0, W_HOME - 196.0);
    round_button(c, p, lyrics_x, top_y, 16.0, hover == Some(Hit::LyricsLaunch));
    icon_mic(c, lyrics_x, top_y, 15.5, p.green);
    add_hit(app, Hit::LyricsLaunch, lyrics_x - 19.0, top_y - 19.0, 38.0, 38.0);
    round_button(c, p, clips_x, top_y, 16.0, hover == Some(Hit::ClipsLaunch));
    icon_clipboard(c, clips_x, top_y + 0.5, 15.5, p.purple);
    add_hit(app, Hit::ClipsLaunch, clips_x - 19.0, top_y - 19.0, 38.0, 38.0);
    round_button(c, p, colors_x, top_y, 16.0, hover == Some(Hit::ColorsLaunch));
    icon_colors(c, p, colors_x, top_y);
    add_hit(app, Hit::ColorsLaunch, colors_x - 19.0, top_y - 19.0, 38.0, 38.0);
    round_button(c, p, focus_x, top_y, 16.0, hover == Some(Hit::FocusLaunch));
    icon_stopwatch(c, focus_x, top_y + 0.5, 16.0, p.orange);
    add_hit(app, Hit::FocusLaunch, focus_x - 19.0, top_y - 19.0, 38.0, 38.0);
    round_button(c, p, cal_x, top_y, 16.0, hover == Some(Hit::CalendarLaunch));
    icon_calendar(c, cal_x, top_y - 0.5, 14.5, p.blue);
    add_hit(app, Hit::CalendarLaunch, cal_x - 19.0, top_y - 19.0, 38.0, 38.0);

    // ---- Media card ----
    let (title, sub, has_track) = media_texts(app);
    let card_y = 92.0;
    c.fill_round(12.0, card_y, W_HOME - 24.0, 88.0, 18.0, p.card);
    if let Some(art) = &app.art {
        c.draw_art(art, 24.0, card_y + 11.0, ART_LARGE);
    } else {
        c.fill_round(24.0, card_y + 11.0, ART_LARGE, ART_LARGE, 12.0, p.control);
        icon_note(c, 47.0, card_y + 35.0, 20.0, p.text2);
    }
    let text_w = W_HOME - 128.0 - 84.0;
    c.text(&title, 84.0, card_y + 13.0, text_w, 22.0, 14.0, 1, p.text, Align::Left);
    c.text(&sub, 84.0, card_y + 34.0, text_w, 18.0, 12.0, 0, p.text2, Align::Left);

    let cy = card_y + 35.0;
    let (prev_x, play_x, next_x) = (W_HOME - 108.0, W_HOME - 70.0, W_HOME - 32.0);
    for (hit, x, enabled) in [
        (Hit::Prev, prev_x, has_track && app.media.can_prev),
        (Hit::Next, next_x, has_track && app.media.can_next),
    ] {
        if hover == Some(hit) && enabled {
            c.fill_circle(x, cy, 14.0, p.control_hover);
        }
        let color = if enabled { p.text } else { p.text3 };
        if hit == Hit::Prev {
            icon_prev(c, x, cy, 13.0, color);
        } else {
            icon_next(c, x, cy, 13.0, color);
        }
        add_hit(app, hit, x - 16.0, cy - 18.0, 32.0, 36.0);
    }
    let play_fill = if !has_track {
        p.control
    } else if hover == Some(Hit::Play) {
        p.primary_hover
    } else {
        p.text
    };
    c.fill_circle(play_x, cy, 15.5, play_fill);
    let play_icon = if has_track { p.bg } else { p.text3 };
    if has_track && app.media.playing {
        icon_pause(c, play_x, cy, 14.0, play_icon);
    } else {
        icon_play(c, play_x, cy, 14.0, play_icon);
    }
    add_hit(app, Hit::Play, play_x - 18.0, cy - 18.0, 36.0, 36.0);

    let (pos, dur) = app.media_position();
    let timed = has_track && dur > 0.0;
    let elapsed = if has_track { format_time(pos) } else { "0:00".to_string() };
    let total = if timed {
        format_time(dur)
    } else if has_track {
        "--:--".to_string()
    } else {
        "0:00".to_string()
    };
    let bar_y = card_y + 70.0;
    c.text(&elapsed, PROGRESS_X - 52.0, bar_y - 7.0, 44.0, 18.0, 11.0, 1, p.text2, Align::Right);
    let value = if timed { (pos / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
    bar(c, p, PROGRESS_X, bar_y, PROGRESS_W, value, p.text);
    c.text(&total, PROGRESS_X + PROGRESS_W + 8.0, bar_y - 7.0, 46.0, 18.0, 11.0, 1, p.text2, Align::Left);

    // ---- Volume ----
    let vy = 203.0;
    let a_ok = app.audio.ok;
    let vol = if a_ok { app.audio.volume.clamp(0.0, 1.0) } else { 0.0 };
    let muted = app.audio.muted || vol <= 0.001;
    if hover == Some(Hit::Mute) && a_ok {
        c.fill_circle(33.0, vy, 14.0, p.control_hover);
    }
    icon_speaker(c, 33.0, vy, 14.0, if vol < 0.5 { 1 } else { 2 }, muted, if a_ok { p.text } else { p.text3 });
    add_hit(app, Hit::Mute, 17.0, vy - 16.0, 32.0, 32.0);

    let active = hover == Some(Hit::VolumeTrack) || app.dragging_volume;
    bar(c, p, VOLUME_X, vy - 2.0, VOLUME_W, vol, if muted { p.text3 } else { p.text });
    if a_ok {
        c.fill_circle(VOLUME_X + VOLUME_W * vol, vy, if active { 7.0 } else { 5.0 }, p.text);
    }
    app.slider_rect = RectF::new(VOLUME_X, vy - 14.0, VOLUME_W, 28.0);
    add_hit(app, Hit::VolumeTrack, VOLUME_X - 4.0, vy - 14.0, VOLUME_W + 8.0, 28.0);
    let label = if a_ok { format!("{}%", (vol * 100.0).round() as i32) } else { "--".to_string() };
    c.text(&label, W_HOME - 60.0, vy - 9.0, 40.0, 18.0, 12.0, 1, p.text2, Align::Right);
}

// ---------------------------------------------------------------------------
// Focus
// ---------------------------------------------------------------------------

fn draw_header(app: &mut App, c: &mut Canvas, label: &str, color: u32, title: &str, title_w: f32) {
    let p = app.palette;
    round_button(c, p, 32.0, 33.0, 13.0, app.hover_hit == Some(Hit::Back));
    icon_chevron(c, 31.0, 33.0, 12.0, p.text, true);
    add_hit(app, Hit::Back, 14.0, 15.0, 36.0, 36.0);
    c.text(label, 55.0, 15.0, 120.0, 14.0, 10.5, 2, color, Align::Left);
    c.text(title, 55.0, 29.0, title_w, 20.0, 15.0, 1, p.text, Align::Left);
}

fn draw_focus(app: &mut App, c: &mut Canvas, now: Instant) {
    let p = app.palette;
    let hover = app.hover_hit;
    draw_header(app, c, "FOCUS", p.orange, "Deep work", 160.0);

    let remaining = app.timer_remaining_ms(now);
    let paused = app.timer_paused(now);
    let done = app.timer.done;
    let running = app.timer.running;
    let color = if done { p.green } else { p.orange };
    let (status, status_color) = if done {
        ("Complete", p.green)
    } else if running {
        ("Focusing", p.orange)
    } else if paused {
        ("Paused", p.yellow)
    } else {
        ("Ready", p.text2)
    };
    let pill_w = c.measure(status, 11.5, 1) + 22.0;
    let pill_x = W_FOCUS - 20.0 - pill_w;
    c.fill_round(pill_x, 22.0, pill_w, 22.0, 11.0, fade(status_color, 0.18));
    c.text(status, pill_x, 24.0, pill_w, 18.0, 11.5, 1, status_color, Align::Center);

    // Ring.
    let (cx, cy, r) = (86.0, 128.0, 46.0);
    c.stroke_circle(cx, cy, r, 8.0, p.control);
    c.arc(cx, cy, r, 8.0, -90.0, 360.0 * app.timer_fraction(now), color);
    c.text(&format_countdown(remaining as u128), cx - 40.0, cy - 20.0, 80.0, 30.0, 23.0, 2, p.text, Align::Center);
    let sub = format!("of {} min", app.timer.minutes);
    c.text(&sub, cx - 38.0, cy + 8.0, 76.0, 16.0, 11.0, 0, p.text2, Align::Center);

    // Length of the session.
    let (left, chip_w, chip_h) = (160.0, 46.0, 28.0);
    for (i, minutes) in [15u32, 25, 45, 60].into_iter().enumerate() {
        let (x, y) = (left + i as f32 * 52.0, 72.0);
        let selected = app.timer.minutes == minutes;
        let fill = if selected {
            if running { fade(p.orange, 0.55) } else { p.orange }
        } else if hover == Some(Hit::Chip(minutes)) && !running {
            p.control_hover
        } else {
            p.control
        };
        let text = if selected {
            p.on_accent
        } else if running {
            p.text3
        } else {
            p.text
        };
        c.fill_round(x, y, chip_w, chip_h, chip_h / 2.0, fill);
        c.text(&format!("{}m", minutes), x, y + 4.0, chip_w, 20.0, 12.5, 1, text, Align::Center);
        add_hit(app, Hit::Chip(minutes), x, y, chip_w, chip_h);
    }

    // Primary action.
    let label = if done {
        "Start again"
    } else if running {
        "Pause"
    } else if paused {
        "Resume"
    } else {
        "Start focus"
    };
    let (by, bw, bh) = (110.0, 156.0, 36.0);
    let hovered = hover == Some(Hit::FocusStart);
    let (fill, text) = if running {
        (if hovered { p.control_hover } else { p.control }, p.text)
    } else {
        (if hovered { p.primary_hover } else { p.text }, p.bg)
    };
    c.fill_round(left, by, bw, bh, bh / 2.0, fill);
    c.text(label, left, by + 8.0, bw, 20.0, 13.5, 1, text, Align::Center);
    add_hit(app, Hit::FocusStart, left, by, bw, bh);

    let can_reset = running || done || remaining < app.timer.total_ms;
    let (rx, ry) = (left + bw + 6.0 + 20.0, by + bh / 2.0);
    round_button(c, p, rx, ry, 18.0, hover == Some(Hit::FocusReset) && can_reset);
    icon_reset(c, rx, ry, 16.0, if can_reset { p.text } else { p.text3 });
    add_hit(app, Hit::FocusReset, rx - 19.0, ry - 19.0, 38.0, 38.0);

    let hint = if done {
        "Nice work. Take a short break."
    } else if paused {
        "Resume when you are ready, or reset to start over."
    } else {
        "The timer keeps running when the island folds."
    };
    c.text_wrap(hint, left, 153.0, W_FOCUS - left - 18.0, 34.0, 11.5, 0, p.text2);
}

// ---------------------------------------------------------------------------
// Calendar
// ---------------------------------------------------------------------------

fn long_date(y: i32, m: u32, d: u32) -> String {
    format!(
        "{}, {} {}, {}",
        weekday_name(weekday(y, m, d)),
        month_name(m),
        d,
        y
    )
}

fn draw_calendar(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let hover = app.hover_hit;
    let (vy, vm) = (app.calendar.view_year, app.calendar.view_month);
    let selected = (app.calendar.selected_y, app.calendar.selected_m, app.calendar.selected_d);
    let today = app.local_today();
    let title = format!("{} {}", month_name(vm), vy);
    draw_header(app, c, "CALENDAR", p.blue, &title, 144.0);

    // Previous month, Today, next month.
    let (prev_x, next_x) = (W_CAL - 118.0, W_CAL - 32.0);
    for (hit, x) in [(Hit::CalPrev, prev_x), (Hit::CalNext, next_x)] {
        round_button(c, p, x, 33.0, 13.0, hover == Some(hit));
        icon_chevron(c, x, 33.0, 12.0, p.text, hit == Hit::CalPrev);
        add_hit(app, hit, x - 16.0, 17.0, 32.0, 32.0);
    }
    let today_view = (vy, vm) == (today.0, today.1) && selected == today;
    let (tx, tw) = (prev_x + 18.0, next_x - prev_x - 36.0);
    c.fill_round(tx, 21.0, tw, 24.0, 12.0, if hover == Some(Hit::CalToday) && !today_view { p.control_hover } else { p.control });
    c.text("Today", tx, 24.0, tw, 18.0, 12.0, 1, if today_view { p.text3 } else { p.text }, Align::Center);
    add_hit(app, Hit::CalToday, tx, 21.0, tw, 24.0);

    let x0 = 14.0;
    let col_w = (W_CAL - 2.0 * x0) / 7.0;
    for col in 0..7 {
        let x = x0 + col as f32 * col_w;
        c.text(weekday_short(col as u32), x, 55.0, col_w, 16.0, 10.5, 1, p.text2, Align::Center);
    }

    let (grid_y, row_h) = (72.0, 33.0);
    let (gy, gm, gd) = add_days(vy, vm, 1, -(weekday(vy, vm, 1) as i32));
    for i in 0..42 {
        let day = add_days(gy, gm, gd, i);
        let x = x0 + (i % 7) as f32 * col_w;
        let y = grid_y + (i / 7) as f32 * row_h;
        let (cx, cy) = (x + col_w / 2.0, y + row_h / 2.0);
        let hit = Hit::CalDay(day.0, day.1, day.2);
        let mut weight = 1;
        let color = if day == selected {
            c.fill_circle(cx, cy, 14.5, p.blue);
            p.on_accent
        } else if day == today {
            c.stroke_circle(cx, cy, 14.0, 1.3, p.blue);
            p.blue
        } else {
            if hover == Some(hit) {
                c.fill_circle(cx, cy, 14.5, p.control);
            }
            weight = 0;
            if day.1 == vm { p.text } else { p.text3 }
        };
        c.text(&day.2.to_string(), cx - 16.0, cy - 10.0, 32.0, 20.0, 13.0, weight, color, Align::Center);
        add_hit(app, hit, x, y, col_w, row_h);
    }

    // Footer.
    let (sy, sm, sd) = selected;
    let week = format!("Week {}", iso_week_number(sy, sm, sd));
    let week_w = c.measure(&week, 11.5, 1);
    let week_x = W_CAL - 20.0 - week_w;
    c.text(&week, week_x, 278.0, week_w + 4.0, 18.0, 11.5, 1, p.blue, Align::Left);
    let date = long_date(sy, sm, sd);
    c.text(&date, 21.0, 278.0, week_x - 30.0, 18.0, 12.0, 1, p.text2, Align::Left);
}

// ---------------------------------------------------------------------------
// Colours
// ---------------------------------------------------------------------------

fn draw_colors(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let hover = app.hover_hit;
    draw_header(app, c, "COLOUR", p.text2, THEMES[app.theme].name, 200.0);

    let columns = 5;
    let (left, top) = (14.0, 62.0);
    let (cell_w, cell_h) = ((W_COLORS - 2.0 * left) / columns as f32, 62.0);
    for (i, theme) in THEMES.iter().enumerate() {
        let x = left + (i % columns) as f32 * cell_w;
        let y = top + (i / columns) as f32 * cell_h;
        let (cx, cy) = (x + cell_w / 2.0, y + 20.0);
        let selected = i == app.theme;
        c.fill_circle(cx, cy, 16.0, theme.bg);
        if selected {
            c.stroke_circle(cx, cy, 18.0, 2.0, p.text);
            icon_check(c, cx, cy, 14.0, p.text);
        } else {
            let hovered = hover == Some(Hit::Color(i));
            c.stroke_circle(cx, cy, 16.0, 1.4, if hovered { p.text } else { p.text3 });
        }
        let (weight, color) = if selected { (1, p.text) } else { (0, p.text2) };
        c.text(theme.name, x, y + 41.0, cell_w, 16.0, 11.5, weight, color, Align::Center);
        add_hit(app, Hit::Color(i), x, y, cell_w, cell_h - 2.0);
    }
}

// ---------------------------------------------------------------------------
// Copied texts, screenshots and files
// ---------------------------------------------------------------------------

fn draw_clips(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let hover = app.hover_hit;
    let count = app.clips.len();
    let title = if count == 0 { "Empty".to_string() } else { format!("{count} saved") };
    draw_header(app, c, "COPIES", p.purple, &title, 110.0);

    if count == 0 {
        let (line, hint) = if app.clips_enabled {
            ("Nothing here yet", "Copy something or take a screenshot, and it is kept here.")
        } else {
            ("Saving is switched off", "Right-click the island to switch it on again.")
        };
        icon_clipboard(c, W_CLIPS / 2.0, 88.0, 28.0, p.text3);
        c.text(line, 20.0, 114.0, W_CLIPS - 40.0, 22.0, 14.0, 1, p.text, Align::Center);
        c.text(hint, 20.0, 136.0, W_CLIPS - 40.0, 18.0, 12.0, 0, p.text2, Align::Center);
        return;
    }

    // Delete everything, asked twice.
    let armed = app.clear_armed.is_some();
    let (clear, color) = if armed { ("Delete all?", p.red) } else { ("Clear", p.text) };
    let clear_w = c.measure(clear, 12.0, 1) + 24.0;
    let clear_x = W_CLIPS - 18.0 - clear_w;
    let fill = if hover == Some(Hit::ClipsClear) { p.control_hover } else { p.control };
    c.fill_round(clear_x, 21.0, clear_w, 24.0, 12.0, fill);
    c.text(clear, clear_x, 24.0, clear_w, 18.0, 12.0, 1, color, Align::Center);
    add_hit(app, Hit::ClipsClear, clear_x, 19.0, clear_w, 28.0);

    let (top, pitch, row_h) = (62.0, 47.0, 44.0);
    let first = app.clips_scroll;
    if count > CLIP_ROWS {
        let last = count - CLIP_ROWS;
        for (hit, x, on) in [
            (Hit::ClipsNewer, clear_x - 56.0, first > 0),
            (Hit::ClipsOlder, clear_x - 24.0, first < last),
        ] {
            round_button(c, p, x, 33.0, 13.0, hover == Some(hit) && on);
            icon_chevron(c, x, 33.0, 12.0, if on { p.text } else { p.text3 }, hit == Hit::ClipsNewer);
            add_hit(app, hit, x - 16.0, 17.0, 32.0, 32.0);
        }
        let track = pitch * CLIP_ROWS as f32 - (pitch - row_h);
        let size = (track * CLIP_ROWS as f32 / count as f32).max(24.0);
        let y = top + (track - size) * first as f32 / last as f32;
        c.fill_round(W_CLIPS - 8.0, y, 3.0, size, 1.5, p.track);
    }

    let now = unix_ms();
    let rows: Vec<_> = app.clips.iter().skip(first).take(CLIP_ROWS).cloned().collect();
    for (i, clip) in rows.iter().enumerate() {
        let y = top + i as f32 * pitch;
        let (open, delete) = (Hit::Clip(clip.id), Hit::ClipDelete(clip.id));
        let hovered = hover == Some(open) || hover == Some(delete);
        c.fill_round(13.0, y, W_CLIPS - 26.0, row_h, 12.0, if hovered { p.control } else { p.card });

        let (tw, th) = CLIP_THUMB;
        let (tx, ty) = (19.0, y + (row_h - th) / 2.0);
        if clip.kind.is_image() && !app.clip_thumbs.contains_key(&clip.id) {
            app.clip_thumbs.insert(clip.id, None);
            app.workers.clips(ClipCmd::Thumb(clip.id));
        }
        if let Some(Some(thumb)) = app.clip_thumbs.get(&clip.id) {
            c.draw_picture(thumb, tx, ty, tw, th);
        } else {
            c.fill_round(tx, ty, tw, th, 7.0, if hovered { p.control_hover } else { p.control });
            let (cx, cy) = (tx + tw / 2.0, ty + th / 2.0);
            match clip.kind {
                ClipKind::Text => icon_text(c, cx, cy, 15.0, p.text2),
                ClipKind::Files => icon_file(c, cx, cy, 17.0, p.text2),
                _ => icon_picture(c, cx, cy, 17.0, p.text2),
            }
        }

        let text_x = tx + tw + 10.0;
        let text_w = W_CLIPS - text_x - 50.0;
        c.text(&clip.label, text_x, y + 4.0, text_w, 19.0, 13.0, 1, p.text, Align::Left);
        if app.clip_copied.is_some_and(|(id, _)| id == clip.id) {
            c.text("Copied, now paste it", text_x, y + 22.0, text_w, 17.0, 11.5, 1, p.green, Align::Left);
        } else {
            let detail = format!("{} · {}", clip.detail, ago(now, clip.at));
            c.text(&detail, text_x, y + 22.0, text_w, 17.0, 11.5, 0, p.text2, Align::Left);
        }

        let (dx, dy) = (W_CLIPS - 33.0, y + row_h / 2.0);
        if hover == Some(delete) {
            c.fill_circle(dx, dy, 12.0, p.control_hover);
        }
        icon_close(c, dx, dy, 9.0, if hover == Some(delete) { p.text } else { p.text3 });
        add_hit(app, open, 13.0, y, W_CLIPS - 26.0, row_h);
        add_hit(app, delete, dx - 17.0, y, 37.0, row_h);
    }
}

// ---------------------------------------------------------------------------
// Lyrics
// ---------------------------------------------------------------------------

fn draw_lyrics(app: &mut App, c: &mut Canvas) {
    let p = app.palette;
    let song = if app.media.has_session { app.media.title.trim().to_string() } else { String::new() };
    let title = if song.is_empty() { "Nothing playing".to_string() } else { song.clone() };
    draw_header(app, c, "LYRICS", p.green, &title, W_LYRICS - 55.0 - 62.0);
    if app.media.has_session {
        let x = W_LYRICS - 34.0;
        round_button(c, p, x, 33.0, 15.0, app.hover_hit == Some(Hit::Play));
        if app.media.playing {
            icon_pause(c, x, 33.0, 13.0, p.text);
        } else {
            icon_play(c, x, 33.0, 13.0, p.text);
        }
        add_hit(app, Hit::Play, x - 18.0, 15.0, 36.0, 36.0);
    }

    let LyricsState::Found(lyrics) = &app.lyrics else {
        let (line, hint) = match app.lyrics {
            _ if !app.lyrics_enabled => ("Lyrics are switched off", "Right-click the island to switch them on again."),
            LyricsState::Searching => ("Looking for the lyrics…", "This takes a few seconds."),
            LyricsState::Missing => ("No lyrics for this song", "lrclib.net does not have them yet."),
            LyricsState::Offline => ("No answer from lrclib.net", "The island tries again by itself."),
            _ if song.is_empty() => ("Nothing is playing", "Play a song and its lyrics appear here."),
            _ => ("This does not look like a song", "Lyrics are only looked up for music."),
        };
        icon_mic(c, W_LYRICS / 2.0, 88.0, 28.0, p.text3);
        c.text(line, 20.0, 114.0, W_LYRICS - 40.0, 22.0, 14.0, 1, p.text, Align::Center);
        c.text(hint, 20.0, 136.0, W_LYRICS - 40.0, 18.0, 12.0, 0, p.text2, Align::Center);
        return;
    };
    if !lyrics.timed {
        let x = 55.0 + c.measure("LYRICS", 10.5, 2) + 8.0;
        c.text("without times, scroll to read", x, 14.0, 200.0, 15.0, 11.0, 0, p.text2, Align::Left);
    }

    let (top, bottom) = (58.0, 58.0 + LYRICS_VIEW);
    let shift = (top + bottom) / 2.0 - app.lyric_y;
    let alpha = c.alpha;
    for row in &app.lyric_rows {
        let y = row.y + shift;
        // Rows fade out near the edges of the view.
        let edge = (y - top).min(bottom - y - LYRIC_ROW);
        let visible = smoothstep((edge + 14.0) / 18.0);
        if visible < 0.02 {
            continue;
        }
        c.alpha = alpha * visible;
        let color = if !lyrics.timed || Some(row.line) == app.lyric_line { p.text } else { p.text3 };
        c.text(&row.text, 20.0, y, W_LYRICS - 40.0, LYRIC_ROW, LYRIC_SIZE, 1, color, Align::Center);
    }
    c.alpha = alpha;
}
