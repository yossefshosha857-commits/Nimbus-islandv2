// Drawing of the island itself, of everything it shows while it is folded, and
// the way from there to the screen. The pages are in pages.rs. Coordinates are
// logical pixels in island space (origin at the island's top-left).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use crate::app::{App, CompactMode, LyricRow, Overlay, Panel, GAP, H_COMPACT, H_LINE, H_NOTICE, ISLAND, W_LINE};
use crate::clips::unix_ms;
use crate::decor::{self, draw_ears};
use crate::gfx::{Align, Canvas, ART_SMALL};
use crate::glass::Backdrop;
use crate::lyrics::Lyrics;
use crate::pages;
use crate::settings::Corners;
use crate::sound::BARS;
use crate::system::FpsStatus;
use crate::talk::{draw_levels, Stage, LEVELS_W};
use crate::text::Fonts;
use crate::theme::{Decor, Look, Palette};
use crate::util::{ease_out, fade, format_countdown, lerp, smoothstep};
use crate::widgets::{self, icon};
use crate::workers::NOTICE_ICON;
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
    /// How many notifications were missed, after everything else.
    badge: String,
    badge_w: f32,
    content_w: f32,
    /// The words of a song are shown instead of its title.
    sung: bool,
}

/// Room for the bell, with the space before it.
const BADGE_ICON: f32 = 9.0 + 15.0;

/// Width of one value of the gaming HUD and the space between two of them.
const STAT_W: f32 = 62.0;
const STAT_GAP: f32 = 13.0;

/// Length of the bar that shows the volume.
const LEVEL_BAR: f32 = 92.0;
/// Room for the lock next to the name of a key.
const KEY_ICON: f32 = 22.0;

/// What is shown while the island listens, and while it looks for the words.
const VOICE_WORDS: [(&str, &str); 2] = [("Listening…", "جارٍ الاستماع…"), ("Writing…", "جارٍ الكتابة…")];

/// `sung` tells whether the words of a song take the place of its title.
fn compact_layout(app: &mut App, mode: CompactMode, now: Instant, sung: bool) -> CompactLayout {
    let scale = app.scale;
    let badge = match app.unread() {
        n if n > 0 && matches!(mode, CompactMode::Idle | CompactMode::Media | CompactMode::Timer) => n.to_string(),
        _ => String::new(),
    };
    let badge_w = if badge.is_empty() { 0.0 } else { BADGE_ICON + app.fonts.measure(&badge, 11.5, 1, scale) };
    let (main, side, sizes, limit, extra) = match mode {
        CompactMode::Line | CompactMode::Hidden | CompactMode::Notice => {
            (String::new(), String::new(), (12.0, 11.0), 0.0, 0.0)
        }
        CompactMode::Volume => (String::new(), String::new(), (12.0, 11.0), 0.0, 24.0 + 38.0),
        CompactMode::Keys => {
            let (name, state) = app.key_shown.as_ref().map_or(Default::default(), |k| (k.name.clone(), k.state.clone()));
            (name, state, (12.5, 12.0), 230.0, KEY_ICON + 8.0)
        }
        CompactMode::Voice => {
            // Both words get the same room, so the pill keeps still in between.
            let words = VOICE_WORDS.map(|(english, arabic)| app.t(english, arabic));
            let widest = words.into_iter().max_by(|a, b| {
                app.fonts.measure(a, 12.5, 1, scale).total_cmp(&app.fonts.measure(b, 12.5, 1, scale))
            });
            (widest.unwrap_or_default().to_string(), String::new(), (12.5, 11.0), 230.0, KEY_ICON + 10.0 + LEVELS_W)
        }
        CompactMode::Idle => {
            let (time, period) = app.clock_strings();
            (time, period, (13.5, 11.0), 200.0, 4.0)
        }
        CompactMode::Media => {
            let title = app.media.title.trim();
            let title = if title.is_empty() { app.t("Now playing", "يعمل الآن") } else { title };
            (title.to_string(), String::new(), (12.5, 11.0), 136.0, ART_SMALL + 8.0 + 9.0 + EQUALIZER_W)
        }
        CompactMode::Timer => {
            let tag = if app.timer.done {
                app.t("Done", "انتهى")
            } else if app.timer.running {
                app.t("Focus", "تركيز")
            } else {
                app.t("Paused", "متوقف")
            };
            let label = format_countdown(app.timer_remaining_ms(now) as u128);
            (label, tag.to_string(), (13.5, 11.0), 200.0, 16.0 + 7.0 + 6.0)
        }
        CompactMode::Game => {
            // The name of the game first, then only the numbers. Their places
            // are fixed, so the HUD keeps still while they change.
            match app.hud.as_ref().filter(|h| h.intro_until.is_some()) {
                Some(hud) if app.hud_fps_status == FpsStatus::NeedsAdmin => {
                    let hint = app.t("FPS needs admin", "قياس FPS يحتاج صلاحيات المسؤول");
                    (hud.name.clone(), hint.to_string(), (12.5, 11.0), 180.0, 27.0 + 10.0)
                }
                Some(hud) => (hud.name.clone(), String::new(), (12.5, 11.0), 240.0, 27.0),
                None => (String::new(), String::new(), (12.5, 11.0), 0.0, STAT_W * 4.0 + STAT_GAP * 3.0),
            }
        }
    };
    if mode == CompactMode::Media && sung && app.lyric_w > 0.0 {
        // The line that is being sung, or the title while nobody sings.
        let main = app.lyric_text().map_or(main, str::to_string);
        let main_w = app.lyric_w;
        return CompactLayout { content_w: main_w + extra + badge_w, main, main_w, side, side_w: 0.0, badge, badge_w, sung };
    }
    let main_w = match mode {
        CompactMode::Volume => LEVEL_BAR,
        _ => app.fonts.measure(&main, sizes.0, 1, scale).min(limit),
    };
    let side_w = app.fonts.measure(&side, sizes.1, 1, scale);
    CompactLayout { content_w: main_w + side_w + extra + badge_w, main, main_w, side, side_w, badge, badge_w, sung: false }
}

/// Whole, even pixels keep the folded pill centred and sharp.
fn even(width: f32) -> f32 {
    (width / 2.0).ceil() * 2.0
}

/// Width of the folded pill and what stands on it. The width that the user has
/// chosen gives a title more room or less; nothing else is ever cut.
fn fold(app: &mut App, mode: CompactMode, now: Instant, sung: bool) -> (f32, CompactLayout) {
    let mut l = compact_layout(app, mode, now, sung);
    let usual = (l.content_w + 28.0).max(88.0);
    let stretch = app.settings.stretch();
    // The numbers of a game only take the room that they need.
    if mode == CompactMode::Game || stretch == 1.0 {
        return (even(usual), l);
    }
    let ends = 28.0 * stretch.clamp(0.65, 1.0);
    // Opening it never makes it narrower.
    let wanted = (usual * stretch).min((app.page_w() - 18.0).max(usual));
    if matches!(mode, CompactMode::Media | CompactMode::Volume) {
        let room = (wanted - ends - (l.content_w - l.main_w)).max(l.main_w.min(44.0));
        l.content_w += room - l.main_w;
        l.main_w = room;
    }
    (even(wanted.max(l.content_w + ends)), l)
}

pub fn compact_target_width(app: &mut App, mode: CompactMode) -> f32 {
    match mode {
        CompactMode::Line | CompactMode::Hidden => even(W_LINE * app.settings.stretch()),
        CompactMode::Notice => notice_width(app),
        _ => fold(app, mode, Instant::now(), true).0,
    }
}

/// Longest line of a song on the folded pill.
const LYRIC_LIMIT: f32 = 316.0;
/// Font sizes there: the usual one, and one for lines that need more room.
const LYRIC_SIZES: (f32, f32) = (12.5, 11.0);
/// Height of a row on the lyrics page, the space after a line, the font size
/// and the room for the text.
pub const LYRIC_ROW: f32 = 21.0;
const LYRIC_GAP: f32 = 8.0;
pub const LYRIC_SIZE: f32 = 14.5;

/// Room that the lines of a song need on the folded pill, before it is stretched.
pub fn lyric_width(fonts: &mut Fonts, scale: f32, lyrics: &Lyrics, title: &str) -> f32 {
    let title = fonts.measure(title, LYRIC_SIZES.0, 1, scale).min(200.0);
    let texts = lyrics.lines.iter().map(|l| fonts.measure(&l.text, LYRIC_SIZES.0, 1, scale));
    texts.fold(title, f32::max).clamp(80.0, LYRIC_LIMIT)
}

/// Break the lines so that they fit on the page. Returns their total height too.
pub fn lyric_rows(fonts: &mut Fonts, scale: f32, lyrics: &Lyrics, page_w: f32) -> (Vec<LyricRow>, f32) {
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
            if !row.is_empty() && fonts.measure(&longer, LYRIC_SIZE, 1, scale) > page_w - 56.0 {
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
    let most = (344.0 * app.settings.stretch()).clamp(260.0, app.page_w() - 56.0);
    even(width.clamp(200.0, most))
}

// ---------------------------------------------------------------------------
// Shell
// ---------------------------------------------------------------------------

fn draw_shell(app: &App, c: &mut Canvas) {
    let p = app.palette;
    let (w, h, hang) = (app.island_w, app.island_h, !app.settings.gap);
    let plain = Look::plain(p.bg, p.edge);
    let look = app.look().unwrap_or(&plain);
    let solid = smoothstep((h - H_LINE) / (H_COMPACT - H_LINE));
    // While the gap closes, the island already reaches up to the edge.
    let up = if hang { app.island_gap.max(0.0) } else { 0.0 };
    c.alpha = 1.0;
    (c.ox, c.oy) = (PAD, 0.0);
    c.panel(look, backdrop(app), 0.0, -up, w, h + up, app.island_r, 0.35 + 0.65 * solid, solid, hang);
    if solid > 0.02 && look.decor != Decor::None {
        c.alpha = solid;
        c.clip_shell(0.0, 0.0, w, h, app.island_r.min(look.corner));
        decor::draw(c, look, p, 0.0, 0.0, w, h, app.phase);
        c.clip_reset();
        if !hang {
            draw_ears(c, look, 0.0, 0.0, w, 1.0);
        }
        c.alpha = 1.0;
    }
}

/// A small island with this look, which may hang on the edge above it. Returns
/// its corner radius.
#[allow(clippy::too_many_arguments)]
pub fn sample(app: &App, c: &mut Canvas, look: &Look, own: Palette, x: f32, y: f32, w: f32, h: f32, hang: bool) -> f32 {
    let r = (h / 2.0 * app.settings.corners.inner()).min(look.corner);
    let round_top = std::mem::replace(&mut c.round_top, !hang);
    c.panel(look, backdrop(app), x, y, w, h, r, 0.0, 1.0, hang);
    if look.decor != Decor::None {
        c.clip_shell(x, y, w, h, r);
        decor::draw(c, look, own, x, y, w, h, app.phase);
        clip_page(app, c);
        if !hang {
            draw_ears(c, look, x, y, w, 0.8);
        }
    }
    c.round_top = round_top;
    r
}

/// The folded island as it is now, in the middle of a page. It hangs on the edge
/// at `top` or floats below it.
pub fn preview(app: &mut App, c: &mut Canvas, top: f32, room: f32, now: Instant) {
    let mode = app.resting_mode();
    let (w, l) = fold(app, mode, now, false);
    let (w, hang, own) = (w.min(room), !app.settings.gap, app.palette);
    let (x, y) = ((app.page_w() - w) / 2.0, if hang { top } else { top + GAP });
    let plain = Look::plain(own.bg, own.edge);
    let look = app.look().unwrap_or(&plain);
    sample(app, c, look, own, x, y, w, H_COMPACT, hang);
    let (alpha, cy) = (c.alpha, y + H_COMPACT / 2.0);
    if let Some(bars) = draw_folded(app, c, mode, &l, x + (w - l.content_w) / 2.0, cy, alpha, now) {
        draw_equalizer(c, own.accent, c.place(bars, EQUALIZER_W), cy, app.bars);
    }
    c.alpha = alpha;
}

/// The screen behind the island and where the window is on it.
fn backdrop(app: &App) -> Option<(&Backdrop, i32, i32)> {
    app.backdrop.as_ref().map(|b| (b, app.win_x, app.win_y))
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
    app.talk.stage.hash(&mut h);
    [app.scale, app.island_w, app.island_h, app.island_r, app.open_t, app.panel_t]
        .map(f32::to_bits)
        .hash(&mut h);
    (app.settings, app.backdrop_version, app.island_gap.to_bits()).hash(&mut h);
    (mode, app.panel, app.work.left, app.work.top, app.work.right).hash(&mut h);
    app.slide.map(|s| s.t.to_bits()).hash(&mut h);

    let compact = app.open_t < FOLDED_UNTIL;
    let open = app.open_t > PAGE_FROM;
    let home = open && app.panel == Panel::Home;
    let focus = open && app.panel == Panel::Focus;
    let clock = (app.local.wHour, app.local.wMinute, app.local_today());
    if app.settings.motion {
        app.phase.to_bits().hash(&mut h);
    }
    if app.settings.dye {
        (app.palette.bg, app.palette.accent).hash(&mut h);
    }
    // The settings show a small folded island.
    let preview = (open && app.panel == Panel::Settings && app.section == ISLAND).then(|| app.resting_mode());

    (app.unread(), app.stay).hash(&mut h);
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
                (app.timer_fraction(now) * app.island_w * app.scale).round().to_bits().hash(&mut h);
                app.level_until.map(|_| (app.audio.muted, app.audio.volume.to_bits())).hash(&mut h);
            }
            CompactMode::Volume => {
                (app.audio.muted, app.audio.volume.to_bits(), app.hud_t.to_bits()).hash(&mut h);
            }
            CompactMode::Keys => {
                app.key_shown.as_ref().map(|k| (k.sign, &k.name, &k.state, k.on)).hash(&mut h);
                app.hud_t.to_bits().hash(&mut h);
            }
            CompactMode::Voice => {
                app.talk.hash(now, &mut h);
                app.hud_t.to_bits().hash(&mut h);
            }
            CompactMode::Notice => {
                // Every notification ends at another time.
                app.notice.as_ref().map(|n| n.until).hash(&mut h);
                app.hud_t.to_bits().hash(&mut h);
            }
            CompactMode::Timer | CompactMode::Game | CompactMode::Hidden => {}
        }
    }
    if (compact && mode == CompactMode::Timer) || focus || preview == Some(CompactMode::Timer) {
        let t = &app.timer;
        (t.minutes, t.total_ms, t.running, t.done, app.timer_paused(now)).hash(&mut h);
        format_countdown(app.timer_remaining_ms(now) as u128).hash(&mut h);
    }
    if open {
        (app.hover_hit, app.armed.map(|(hit, _)| hit), app.elevated, app.update, app.update_seen).hash(&mut h);
    }
    if home {
        let m = &app.media;
        clock.hash(&mut h);
        (m.ok, m.has_session, m.playing, m.can_next, m.can_prev, app.art_version).hash(&mut h);
        (&m.title, &m.artist, &m.album, &m.source_label).hash(&mut h);
        (app.audio.ok, app.audio.muted, app.audio.volume.to_bits(), app.music.map(f32::to_bits)).hash(&mut h);
        (app.mic.map(|(volume, muted)| (volume.to_bits(), muted)), app.light.map(f32::to_bits)).hash(&mut h);
        app.battery.as_ref().map(|b| (b.percent, b.charging)).hash(&mut h);
    }
    if home || (open && app.panel == Panel::Lyrics) {
        let (pos, dur) = app.media_position();
        let filled = pages::progress(app).unwrap_or(0.0) * app.page_w() * app.scale;
        (pos as u64, dur as u64, filled as i32, app.media.can_seek, app.drag.is_some()).hash(&mut h);
    }
    if open && app.panel == Panel::Looks {
        (app.group, clock).hash(&mut h);
    }
    if open && app.panel == Panel::Settings {
        (app.section, app.auto_start, app.notices_blocked, app.shortcut_free).hash(&mut h);
        (preview, app.drag.is_some(), &app.last_program, app.rule()).hash(&mut h);
        (app.mic.is_some(), app.battery.is_some(), app.today.place.is_some()).hash(&mut h);
        preview.map(|_| (clock, &app.media.title, app.art_version)).hash(&mut h);
        crate::talk::hash_files(&app.talk, &mut h);
        crate::connect::hash(app, now, &mut h);
    }
    if open && app.panel == Panel::Today {
        clock.hash(&mut h);
        crate::day::hash(app, now, &mut h);
    }
    if open && app.panel == Panel::Calendar {
        let c = &app.calendar;
        app.local_today().hash(&mut h);
        (c.view_year, c.view_month, c.selected_y, c.selected_m, c.selected_d).hash(&mut h);
    }
    if open && app.panel == Panel::Clips {
        (app.clips_version, app.list_y.to_bits(), app.clips_filter, app.drag.is_some()).hash(&mut h);
        app.clip_copied.map(|c| c.0).hash(&mut h);
        (app.searching, app.focused, pages::caret(app, now), app.selected).hash(&mut h);
        let (now, view) = (unix_ms(), pages::list_in_view(app));
        for clip in app.shown_clips().skip(view.start).take(view.len()) {
            app.settings.language.ago(now, clip.at).hash(&mut h);
        }
    }
    if open && app.panel == Panel::Programs {
        (app.programs_version, app.list_y.to_bits(), app.adding, app.selected).hash(&mut h);
        (app.focused, pages::caret(app, now)).hash(&mut h);
        app.drag.map(|_| (app.drag_at.0.to_bits(), app.drag_at.1.to_bits())).hash(&mut h);
    }
    if open && app.panel == Panel::Notices {
        (app.notices_version, app.list_y.to_bits(), app.missed_only, app.drag.is_some(), app.notices_blocked).hash(&mut h);
        let (now, view) = (unix_ms(), pages::list_in_view(app));
        for n in app.shown_notices().skip(view.start).take(view.len()) {
            app.settings.language.ago(now, n.at).hash(&mut h);
        }
    }
    if open && app.panel == Panel::Lyrics {
        (app.lyrics_version, app.lyric_line, app.lyric_y.to_bits()).hash(&mut h);
        (&app.media.title, app.media.has_session, app.media.playing).hash(&mut h);
        (app.media.ok, app.media.can_next, app.media.can_prev).hash(&mut h);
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
    let scale = app.scale;
    let work_w = app.work.right - app.work.left;
    let mut win_w = ((app.island_w + 2.0 * PAD) * scale - 0.01).ceil() as i32;
    // Same parity as the screen, so the island does not shake by half a pixel
    // while its width changes.
    win_w += (work_w - win_w).rem_euclid(2);
    let win_w = win_w.clamp(1, app.target.max_w);
    // Whole pixels keep the text sharp.
    app.gap_px = (app.island_gap.max(0.0) * scale).round();
    let win_h = (((app.island_h + PAD) * scale + app.gap_px).ceil() as i32).clamp(1, app.target.max_h);
    app.win_x = app.work.left + (work_w - win_w) / 2;
    app.win_y = app.work.top; // flush with the top edge of the monitor
    app.win_w = win_w;
    app.win_h = win_h;
    // Left edge of the island inside the window. Drawing code adds PAD itself.
    app.origin_px = (win_w as f32 - app.island_w * scale) / 2.0;
    let dx = app.origin_px - PAD * scale;

    if scene_changed {
        app.scene.clear(win_w, win_h);
        app.scene.set_transform(scale, dx, app.gap_px);
        let mut c = app.scene.canvas(&mut app.fonts, PAD);
        c.round_top = app.settings.gap;
        c.cut = app.settings.corners == Corners::Cut;
        // The parts of a look with sharp corners have sharp corners too.
        let sharp = app.look().is_some_and(|l| l.corner < 20.0);
        c.soft = if sharp { 0.3 } else { app.settings.corners.inner() };
        draw_scene(app, &mut c, now);
    }

    app.target.copy_from(&app.scene, win_w, win_h);
    if let Some((x, cy, alpha)) = app.overlay.equalizer {
        app.target.set_transform(scale, dx, app.gap_px);
        let mut c = app.target.canvas(&mut app.fonts, PAD);
        c.alpha = alpha;
        draw_equalizer(&mut c, app.palette.accent, x, cy, app.bars);
    }

    // Hand the premultiplied BGRA pixels to the layered window.
    unsafe {
        let dst = POINT { x: app.win_x, y: app.win_y };
        let size = SIZE { cx: win_w, cy: win_h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            // It fades away over a program from which it hides.
            SourceConstantAlpha: (255.0 * (1.0 - smoothstep(app.hide_t))).round() as u8,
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
        // The numbers of a game are the same in every language.
        let numbers = app.hud.as_ref().is_some_and(|h| h.intro_until.is_none());
        c.mirror = (app.settings.language.rtl() && !numbers).then_some(app.island_w);
        draw_compact(app, c, 1.0 - open / FOLDED_UNTIL, now);
        c.mirror = None;
    }
    if open > PAGE_FROM {
        let alpha = smoothstep((open - PAGE_FROM) / (1.0 - PAGE_FROM));
        // Pages stay centred while the island is wider or narrower.
        let left = PAD + (app.island_w - app.page_w()) / 2.0;
        c.ox = left;
        clip_page(app, c);
        let language = app.settings.language;
        widgets::mirror(app, c, language.rtl());
        c.alpha = alpha;
        widgets::tabs(app, c);
        // A new page comes in from the side where its tab is.
        let turn = ease_out(app.panel_t);
        c.alpha = alpha * lerp(0.2, 1.0, turn);
        let side = if language.rtl() { -app.page_side } else { app.page_side };
        c.ox = left + (1.0 - turn) * 16.0 * side;
        pages::draw(app, c, now);
        widgets::mirror(app, c, false);
        c.ox = PAD;
        c.alpha = 1.0;
        c.clip_reset();
    }
}

/// Keep a page inside the island.
pub fn clip_page(app: &App, c: &mut Canvas) {
    let (ox, oy) = (c.ox, c.oy);
    (c.ox, c.oy) = (PAD, 0.0);
    let round_top = std::mem::replace(&mut c.round_top, app.settings.gap);
    let mirror = c.mirror.take();
    c.clip_shell(0.0, 0.0, app.island_w, app.island_h, corner(app));
    (c.round_top, c.mirror) = (round_top, mirror);
    (c.ox, c.oy) = (ox, oy);
}

/// Corner radius of the island as it is drawn.
fn corner(app: &App) -> f32 {
    app.look().map_or(app.island_r, |l| app.island_r.min(l.corner))
}

/// The bars beside a song, and the space between them.
const EQUALIZER_W: f32 = (BARS - 1) as f32 * BAR_PITCH + BAR_W;
const BAR_PITCH: f32 = 4.0;
const BAR_W: f32 = 2.6;

/// `x` is the left edge in every language. `bars` are heights from 0 to 1.
fn draw_equalizer(c: &mut Canvas, color: u32, x: f32, cy: f32, bars: [f32; BARS]) {
    let mirror = c.mirror.take();
    for (i, bar) in bars.into_iter().enumerate() {
        let height = 3.0 + 13.0 * bar.clamp(0.0, 1.0);
        c.fill_round(x + i as f32 * BAR_PITCH, cy - height / 2.0, BAR_W, height, BAR_W / 2.0, color);
    }
    c.mirror = mirror;
}

// ---------------------------------------------------------------------------
// Folded island
// ---------------------------------------------------------------------------

fn draw_compact(app: &mut App, c: &mut Canvas, alpha: f32, now: Instant) {
    let mode = app.compact_mode();
    let (w, h) = (app.island_w, app.island_h);
    if mode == CompactMode::Hidden {
        return;
    }
    if mode == CompactMode::Line {
        // Fades in once the shell has become thin.
        c.alpha = alpha * (1.0 - (h - H_LINE) / 12.0).clamp(0.0, 1.0);
        draw_line(app, c, now);
        c.alpha = 1.0;
        return;
    }
    let mut alpha = alpha * smoothstep((h - 14.0) / (H_COMPACT - 14.0));
    if !matches!(mode, CompactMode::Idle | CompactMode::Media | CompactMode::Timer) {
        alpha *= smoothstep(app.hud_t);
    }
    if alpha < 0.01 {
        return;
    }
    if mode == CompactMode::Notice {
        c.alpha = alpha;
        c.clip_shell(0.0, 0.0, w, h, corner(app));
        draw_notice(app, c);
        c.clip_reset();
        c.alpha = 1.0;
        return;
    }
    let (_, l) = fold(app, mode, now, true);
    let (x, cy) = ((w - l.content_w) / 2.0, h / 2.0);
    c.alpha = alpha;
    c.clip_shell(0.0, 0.0, w, h, corner(app));
    let bars = draw_folded(app, c, mode, &l, x, cy, alpha, now);
    app.overlay.equalizer = bars.map(|x| (c.place(x, EQUALIZER_W), cy, alpha));
    c.clip_reset();
    c.alpha = 1.0;
}

/// What stands on the folded pill, from `x` on. Returns the place for the moving
/// bars of a song.
#[allow(clippy::too_many_arguments)]
fn draw_folded(app: &App, c: &mut Canvas, mode: CompactMode, l: &CompactLayout, x: f32, cy: f32, alpha: f32, now: Instant) -> Option<f32> {
    let p = app.palette;
    let mut bars = None;
    if !l.badge.is_empty() {
        let at = x + l.content_w - l.badge_w + BADGE_ICON;
        c.icon(icon::BELL, at - 8.5, cy, 13.0, p.accent);
        c.text(&l.badge, at, cy - 10.0, l.badge_w, 20.0, 11.5, 1, p.text, Align::Left);
    }
    match mode {
        CompactMode::Line | CompactMode::Hidden | CompactMode::Notice => {}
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
                c.icon(icon::NOTE, x + 10.0, cy, 11.0, p.text2);
            }
            let text_x = x + ART_SMALL + 8.0;
            if l.sung {
                let (usual, small) = LYRIC_SIZES;
                let size = if c.measure(&l.main, usual, 1) > l.main_w { small } else { usual };
                c.alpha = alpha * smoothstep(app.lyric_t);
                c.text(&l.main, text_x, cy - 10.0, l.main_w + 2.0, 20.0, size, 1, p.text, Align::Center);
                c.alpha = alpha;
            } else {
                c.text(&l.main, text_x, cy - 10.0, l.main_w + 2.0, 20.0, 12.5, 1, p.text, Align::Left);
            }
            bars = Some(text_x + l.main_w + 9.0);
        }
        CompactMode::Timer => {
            let color = if app.timer.done { p.green } else { p.accent };
            c.stroke_circle(x + 8.0, cy, 6.8, 2.4, p.track);
            c.arc(x + 8.0, cy, 6.8, 2.4, -90.0, 360.0 * app.timer_fraction(now), color);
            let text_x = x + 23.0;
            c.text(&l.main, text_x, cy - 10.0, l.main_w + 4.0, 20.0, 13.5, 1, p.text, Align::Left);
            let side_x = text_x + l.main_w + 6.0;
            c.text(&l.side, side_x, cy - 9.0, l.side_w + 4.0, 20.0, 11.0, 1, color, Align::Left);
        }
        CompactMode::Volume => {
            let (volume, muted) = (app.audio.volume, app.audio.muted);
            c.icon(icon::volume(volume, muted), x + 8.0, cy, 15.0, p.text);
            widgets::slider(c, p, x + 24.0, cy, l.main_w, volume, false, if muted { p.text3 } else { p.accent });
            let label = format!("{}%", (volume * 100.0).round() as i32);
            c.text(&label, x + 24.0 + l.main_w, cy - 10.0, 38.0, 20.0, 12.0, 1, p.text, Align::Right);
        }
        CompactMode::Keys => {
            let (sign, on) = app.key_shown.as_ref().map_or((icon::UNLOCKED, false), |k| (k.sign, k.on));
            let color = if on { p.accent } else { p.text2 };
            c.icon(sign, x + 7.0, cy, 14.0, color);
            c.text(&l.main, x + KEY_ICON, cy - 10.0, l.main_w + 4.0, 20.0, 12.5, 1, p.text, Align::Left);
            let side_x = x + KEY_ICON + l.main_w + 8.0;
            c.text(&l.side, side_x, cy - 10.0, l.side_w + 4.0, 20.0, 12.0, 1, color, Align::Left);
        }
        CompactMode::Voice => {
            let writing = app.talk.stage == Some(Stage::Writing);
            let (english, arabic) = VOICE_WORDS[writing as usize];
            c.icon(icon::MIC, x + 7.0, cy, 14.0, if writing { p.text2 } else { p.accent });
            c.text(app.t(english, arabic), x + KEY_ICON, cy - 10.0, l.main_w + 4.0, 20.0, 12.5, 1, p.text, Align::Left);
            draw_levels(app, c, x + KEY_ICON + l.main_w + 10.0, cy, now);
        }
        CompactMode::Game if !l.main.is_empty() => {
            c.icon(icon::GAMEPAD, x + 9.5, cy, 16.0, p.text2);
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
    bars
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
            c.icon(shown.sign, x + 12.0 + NOTICE_ICON / 2.0, icon_y + NOTICE_ICON / 2.0, 17.0, p.text);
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
    if app.level_until.is_some() {
        let volume = if app.audio.muted { 0.0 } else { app.audio.volume };
        c.fill_round(inset, y, w, 2.0, 1.0, p.track);
        c.fill_round(inset, y, (w * volume).max(2.0), 2.0, 1.0, p.text);
    } else if active {
        let color = if app.timer.done { p.green } else { p.accent };
        c.fill_round(inset, y, w, 2.0, 1.0, p.track);
        c.fill_round(inset, y, (w * app.timer_fraction(now)).max(2.0), 2.0, 1.0, color);
    } else {
        let playing = app.media.has_session && app.media.playing;
        c.fill_round(inset, y, w, 2.0, 1.0, if playing { fade(p.accent, 0.85) } else { fade(p.text, 0.43) });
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
