// What the island can look like. There are two kinds: looks (glass and painted
// ones) and plain colours. Every other colour is worked out from these.

use crate::settings::Language;
use crate::util::{argb, fade, rgb};

pub struct Theme {
    pub name: &'static str,
    /// The usual colour behind the text.
    pub bg: u32,
    pub look: Option<&'static Look>,
}

/// A spot of light in a painted look. Places and sizes are parts of the
/// width and height.
pub struct Glow {
    pub at: (f32, f32),
    pub size: (f32, f32),
    pub color: u32,
}

pub enum Body {
    /// Shows what is behind it. The tint is stronger over bright windows, so
    /// the text stays readable. `alone` is its strength without a picture.
    Glass { tint: u32, dark: f32, bright: f32, alone: f32 },
    Paint { top: u32, bottom: u32, glows: &'static [Glow] },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Decor {
    None,
    Snow,
    Trees,
    Cat,
    Stars,
    Petals,
    Scanlines,
    Rain,
    Waves,
    Dunes,
    Weave,
    Grid,
}

pub struct Look {
    pub body: Body,
    pub line: u32,
    pub line_w: f32,
    /// Largest corner radius.
    pub corner: f32,
    pub text: u32,
    pub light: bool,
    /// Letters of equal width.
    pub mono: bool,
    pub decor: Decor,
    /// Colour of what is switched on or chosen.
    pub accent: u32,
}

impl Look {
    pub fn is_glass(&self) -> bool {
        matches!(self.body, Body::Glass { .. })
    }

    /// A plain colour with a faint outline.
    pub fn plain(color: u32, line: u32) -> Look {
        paint(color, color, &[], line, Decor::None)
    }
}

const WHITE: u32 = rgb(250, 250, 252);
const BLUE: u32 = rgb(84, 168, 255);
const DEEP_BLUE: u32 = rgb(0, 98, 204);

const fn glass(tint: u32, dark: f32, bright: f32, line: u32, line_w: f32, decor: Decor) -> Look {
    let body = Body::Glass { tint, dark, bright, alone: 0.75 };
    Look { body, line, line_w, corner: 100.0, text: WHITE, light: false, mono: false, decor, accent: BLUE }
}

/// Glass of one colour. The outline and what is switched on share a light tone.
const fn tinted(tint: u32, tone: u32) -> Look {
    let line = (tone & 0x00FF_FFFF) | 0xAA00_0000;
    Look { accent: tone, ..glass(tint, 0.52, 0.74, line, 1.0, Decor::None) }
}

/// Bright glass with dark text.
const fn milky(tint: u32, text: u32, accent: u32) -> Look {
    let body = Body::Glass { tint, dark: 0.74, bright: 0.42, alone: 0.80 };
    let look = glass(tint, 0.0, 0.0, argb(230, 255, 255, 255), 1.0, Decor::None);
    Look { body, text, accent, light: true, ..look }
}

const fn paint(top: u32, bottom: u32, glows: &'static [Glow], line: u32, decor: Decor) -> Look {
    let body = Body::Paint { top, bottom, glows };
    Look { body, line, line_w: 1.0, corner: 100.0, text: WHITE, light: false, mono: false, decor, accent: BLUE }
}

const fn glow(at: (f32, f32), size: (f32, f32), color: u32) -> Glow {
    Glow { at, size, color }
}

// ---- Glass

const GLASS: Look = glass(rgb(14, 14, 20), 0.36, 0.64, argb(150, 255, 255, 255), 1.0, Decor::None);
const FROST: Look = milky(rgb(249, 250, 255), rgb(22, 22, 28), DEEP_BLUE);
const OUTLINE: Look = glass(rgb(10, 10, 16), 0.26, 0.62, argb(235, 255, 255, 255), 1.6, Decor::None);
const SMOKE: Look = Look { accent: rgb(190, 196, 208), ..glass(rgb(34, 35, 40), 0.66, 0.84, argb(90, 255, 255, 255), 1.0, Decor::None) };
const ICE: Look = tinted(rgb(16, 56, 96), rgb(160, 220, 255));
const MINT: Look = tinted(rgb(6, 62, 52), rgb(120, 236, 200));
const ROSE: Look = tinted(rgb(92, 20, 56), rgb(255, 160, 196));
const VIOLET: Look = tinted(rgb(54, 26, 108), rgb(200, 172, 255));
const AMBER: Look = tinted(rgb(92, 46, 4), rgb(255, 204, 110));
const CHERRY: Look = tinted(rgb(100, 10, 24), rgb(255, 148, 148));
const SKY: Look = milky(rgb(226, 242, 255), rgb(12, 36, 66), DEEP_BLUE);
const PEACH: Look = milky(rgb(255, 238, 226), rgb(66, 30, 16), rgb(186, 74, 20));

// ---- Nature

const SNOW: Look = glass(rgb(26, 42, 98), 0.50, 0.70, argb(170, 200, 220, 255), 1.0, Decor::Snow);
const FOREST: Look = Look {
    accent: rgb(124, 214, 142),
    ..paint(rgb(27, 62, 40), rgb(11, 31, 21), &[], argb(130, 104, 176, 124), Decor::Trees)
};
const OCEAN: Look = Look {
    accent: rgb(126, 214, 248),
    ..paint(
        rgb(18, 80, 116),
        rgb(7, 42, 78),
        &[glow((0.50, 1.20), (0.75, 0.55), argb(90, 44, 156, 206))],
        argb(140, 110, 190, 230),
        Decor::Waves,
    )
};
const SUNSET: Look = Look {
    accent: rgb(255, 184, 120),
    ..paint(
        rgb(84, 30, 100),
        rgb(150, 52, 52),
        &[glow((0.80, 1.15), (0.55, 0.90), argb(110, 226, 112, 40))],
        argb(140, 255, 176, 140),
        Decor::None,
    )
};
const SAKURA: Look = Look {
    text: rgb(108, 22, 66),
    light: true,
    accent: rgb(204, 44, 112),
    ..paint(rgb(255, 242, 247), rgb(255, 224, 236), &[], argb(235, 246, 164, 198), Decor::Petals)
};
const AURORA: Look = Look {
    accent: rgb(92, 224, 190),
    ..paint(
        rgb(7, 26, 34),
        rgb(5, 15, 27),
        &[
            glow((0.14, 1.05), (0.40, 0.95), argb(150, 18, 170, 140)),
            glow((0.52, 1.10), (0.34, 0.85), argb(120, 48, 158, 78)),
            glow((0.90, 1.00), (0.38, 1.00), argb(150, 112, 62, 214)),
        ],
        argb(130, 72, 190, 164),
        Decor::None,
    )
};
const GALAXY: Look = Look {
    accent: rgb(186, 162, 255),
    ..paint(
        rgb(23, 14, 50),
        rgb(12, 9, 32),
        &[
            glow((0.18, 0.10), (0.42, 1.05), argb(150, 118, 66, 232)),
            glow((0.92, 1.00), (0.44, 0.95), argb(140, 196, 42, 116)),
        ],
        argb(130, 168, 146, 240),
        Decor::Stars,
    )
};
const LAVA: Look = Look {
    accent: rgb(255, 156, 72),
    ..paint(
        rgb(46, 20, 13),
        rgb(24, 10, 8),
        &[
            glow((0.20, 1.20), (0.40, 0.72), argb(150, 246, 108, 20)),
            glow((0.82, 1.20), (0.40, 0.72), argb(150, 214, 36, 22)),
        ],
        argb(150, 214, 122, 58),
        Decor::None,
    )
};
const DESERT: Look = Look {
    text: rgb(255, 246, 230),
    accent: rgb(255, 208, 128),
    ..paint(
        rgb(92, 46, 32),
        rgb(68, 32, 18),
        &[glow((0.78, 0.0), (0.42, 0.90), argb(90, 226, 132, 58))],
        argb(150, 236, 182, 120),
        Decor::Dunes,
    )
};
const STORM: Look = Look {
    accent: rgb(150, 200, 240),
    ..paint(
        rgb(44, 56, 76),
        rgb(18, 24, 36),
        &[glow((0.30, 0.0), (0.50, 0.80), argb(70, 120, 144, 180))],
        argb(120, 150, 176, 210),
        Decor::Rain,
    )
};
const MEADOW: Look = Look {
    text: rgb(24, 62, 26),
    light: true,
    accent: rgb(38, 122, 48),
    ..paint(
        rgb(246, 253, 236),
        rgb(214, 240, 192),
        &[glow((0.86, 0.0), (0.40, 0.90), argb(150, 255, 246, 170))],
        argb(220, 158, 206, 128),
        Decor::None,
    )
};
const DAWN: Look = Look {
    text: rgb(96, 36, 44),
    light: true,
    accent: rgb(190, 66, 52),
    ..paint(
        rgb(255, 240, 222),
        rgb(255, 214, 206),
        &[glow((0.20, 1.10), (0.60, 0.90), argb(130, 255, 226, 150))],
        argb(225, 250, 176, 150),
        Decor::None,
    )
};

// ---- Style

const MIDNIGHT: Look = paint(rgb(0, 0, 0), rgb(0, 0, 0), &[], argb(44, 255, 255, 255), Decor::None);
const GOLD: Look = Look {
    text: rgb(255, 246, 222),
    accent: rgb(224, 188, 98),
    ..paint(rgb(18, 80, 59), rgb(6, 42, 31), &[], argb(235, 214, 176, 84), Decor::None)
};
const ROYAL: Look = Look {
    text: rgb(255, 246, 226),
    accent: rgb(228, 192, 104),
    ..paint(
        rgb(58, 24, 104),
        rgb(28, 10, 58),
        &[glow((0.50, 0.0), (0.60, 0.80), argb(80, 140, 84, 220))],
        argb(235, 214, 176, 84),
        Decor::None,
    )
};
const CAT: Look = Look {
    accent: rgb(240, 172, 190),
    ..paint(rgb(63, 63, 68), rgb(42, 42, 46), &[], argb(105, 214, 168, 178), Decor::Cat)
};
const NEON: Look = Look {
    line_w: 1.6,
    accent: rgb(255, 92, 214),
    ..paint(
        rgb(14, 8, 30),
        rgb(8, 5, 20),
        &[
            glow((0.0, 0.5), (0.36, 1.10), argb(120, 255, 32, 176)),
            glow((1.0, 0.5), (0.36, 1.10), argb(120, 0, 196, 255)),
        ],
        argb(255, 240, 70, 220),
        Decor::None,
    )
};
const RETRO: Look = Look {
    text: rgb(104, 238, 150),
    line_w: 2.0,
    corner: 6.0,
    mono: true,
    accent: rgb(104, 238, 150),
    ..paint(rgb(8, 18, 11), rgb(5, 12, 8), &[], argb(255, 74, 222, 128), Decor::Scanlines)
};
const CARBON: Look = Look {
    accent: rgb(255, 112, 88),
    ..paint(rgb(38, 39, 43), rgb(20, 21, 24), &[], argb(110, 196, 200, 210), Decor::Weave)
};
const BLUEPRINT: Look = Look {
    accent: rgb(156, 206, 255),
    ..paint(rgb(18, 58, 120), rgb(12, 42, 94), &[], argb(200, 156, 200, 255), Decor::Grid)
};
const COFFEE: Look = Look {
    text: rgb(255, 242, 226),
    accent: rgb(236, 190, 138),
    ..paint(rgb(82, 54, 40), rgb(44, 28, 20), &[], argb(140, 206, 164, 124), Decor::None)
};
const SILVER: Look = Look {
    text: rgb(26, 28, 34),
    light: true,
    accent: rgb(58, 74, 110),
    ..paint(
        rgb(244, 246, 249),
        rgb(200, 204, 212),
        &[glow((0.30, 0.0), (0.50, 0.70), argb(180, 255, 255, 255))],
        argb(255, 255, 255, 255),
        Decor::None,
    )
};
const CANDY: Look = Look {
    text: rgb(80, 28, 100),
    light: true,
    accent: rgb(178, 56, 176),
    ..paint(
        rgb(255, 230, 244),
        rgb(216, 228, 255),
        &[glow((1.0, 0.0), (0.50, 1.0), argb(140, 226, 214, 255))],
        argb(235, 228, 176, 240),
        Decor::None,
    )
};
const PAPER: Look = Look {
    text: rgb(52, 42, 30),
    light: true,
    accent: rgb(150, 84, 24),
    ..paint(rgb(253, 249, 240), rgb(243, 235, 218), &[], argb(230, 206, 190, 160), Decor::None)
};

const fn look(name: &'static str, bg: u32, look: &'static Look) -> Theme {
    Theme { name, bg, look: Some(look) }
}

const fn plain(name: &'static str, bg: u32) -> Theme {
    Theme { name, bg, look: None }
}

/// The groups on the page of looks and where each one starts in `THEMES`.
pub const GROUPS: [(&str, usize); 4] = [("Glass", 0), ("Nature", GROUP), ("Style", 2 * GROUP), ("Colours", LOOKS)];
const GROUPS_ARABIC: [&str; 4] = ["زجاج", "طبيعة", "أنماط", "ألوان"];
/// In the order of `THEMES`.
const NAMES_ARABIC: [[&str; GROUP]; 4] = [
    ["زجاج", "صقيع", "إطار", "دخان", "جليد", "نعناع", "ورد", "بنفسج", "كهرمان", "كرز", "سماء", "خوخ"],
    ["ثلج", "غابة", "محيط", "غروب", "ساكورا", "شفق", "مجرة", "حمم", "صحراء", "عاصفة", "مرج", "فجر"],
    ["منتصف الليل", "ذهب", "ملكي", "قطة", "نيون", "ريترو", "كربون", "مخطط", "قهوة", "فضة", "حلوى", "ورق"],
    ["أسود", "جرافيت", "أبيض", "كحلي", "أزرق", "فيروزي", "أخضر", "زيتوني", "بنفسجي", "وردي", "أحمر", "بني"],
];

pub fn theme_name(theme: usize, language: Language) -> &'static str {
    language.t(THEMES[theme].name, NAMES_ARABIC[theme / GROUP][theme % GROUP])
}

pub fn group_name(group: usize, language: Language) -> &'static str {
    language.t(GROUPS[group].0, GROUPS_ARABIC[group])
}
/// Number of looks in a group.
pub const GROUP: usize = 12;
/// The looks come first in `THEMES`, the plain colours follow.
pub const LOOKS: usize = 3 * GROUP;

pub fn group_of(theme: usize) -> usize {
    (theme / GROUP).min(GROUPS.len() - 1)
}

/// The first one is used until another is chosen. The settings file stores the
/// name, so the order can change.
pub static THEMES: [Theme; 4 * GROUP] = [
    look("Glass", rgb(22, 22, 28), &GLASS),
    look("Frost", rgb(236, 238, 244), &FROST),
    look("Outline", rgb(18, 18, 24), &OUTLINE),
    look("Smoke", rgb(38, 39, 44), &SMOKE),
    look("Ice", rgb(20, 56, 90), &ICE),
    look("Mint", rgb(10, 58, 50), &MINT),
    look("Rose", rgb(84, 24, 54), &ROSE),
    look("Violet", rgb(50, 28, 98), &VIOLET),
    look("Amber", rgb(82, 44, 10), &AMBER),
    look("Cherry", rgb(88, 14, 26), &CHERRY),
    look("Sky", rgb(222, 236, 248), &SKY),
    look("Peach", rgb(250, 234, 224), &PEACH),
    look("Snow", rgb(26, 40, 88), &SNOW),
    look("Forest", rgb(19, 46, 30), &FOREST),
    look("Ocean", rgb(12, 60, 96), &OCEAN),
    look("Sunset", rgb(104, 38, 78), &SUNSET),
    look("Sakura", rgb(255, 234, 242), &SAKURA),
    look("Aurora", rgb(7, 24, 34), &AURORA),
    look("Galaxy", rgb(24, 14, 52), &GALAXY),
    look("Lava", rgb(38, 16, 11), &LAVA),
    look("Desert", rgb(80, 39, 25), &DESERT),
    look("Storm", rgb(32, 40, 56), &STORM),
    look("Meadow", rgb(234, 248, 218), &MEADOW),
    look("Dawn", rgb(255, 230, 216), &DAWN),
    look("Midnight", rgb(0, 0, 0), &MIDNIGHT),
    look("Gold", rgb(12, 60, 45), &GOLD),
    look("Royal", rgb(44, 18, 82), &ROYAL),
    look("Cat", rgb(52, 52, 57), &CAT),
    look("Neon", rgb(14, 8, 30), &NEON),
    look("Retro", rgb(7, 15, 10), &RETRO),
    look("Carbon", rgb(28, 29, 33), &CARBON),
    look("Blueprint", rgb(15, 50, 107), &BLUEPRINT),
    look("Coffee", rgb(64, 42, 31), &COFFEE),
    look("Silver", rgb(226, 229, 235), &SILVER),
    look("Candy", rgb(238, 228, 250), &CANDY),
    look("Paper", rgb(248, 242, 230), &PAPER),
    plain("Black", rgb(0, 0, 0)),
    plain("Graphite", rgb(42, 43, 48)),
    plain("White", rgb(245, 245, 247)),
    plain("Navy", rgb(10, 18, 46)),
    plain("Blue", rgb(12, 38, 96)),
    plain("Teal", rgb(4, 62, 70)),
    plain("Green", rgb(8, 60, 36)),
    plain("Olive", rgb(56, 60, 18)),
    plain("Purple", rgb(54, 24, 108)),
    plain("Pink", rgb(110, 20, 72)),
    plain("Red", rgb(104, 14, 26)),
    plain("Brown", rgb(94, 41, 3)),
];

pub fn theme_index(name: &str) -> Option<usize> {
    THEMES.iter().position(|t| t.name.eq_ignore_ascii_case(name))
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: u32,
    /// Thin outline that separates the island from windows of the same colour.
    pub edge: u32,
    pub card: u32,
    pub control: u32,
    pub control_hover: u32,
    /// Lies under the chosen one of several choices.
    pub marker: u32,
    pub track: u32,
    /// Also the fill of the main buttons, with `bg` as their text colour.
    pub text: u32,
    pub primary_hover: u32,
    pub text2: u32,
    pub text3: u32,
    /// Fine lines between and around the parts of a page.
    pub hair: u32,
    /// What is switched on or chosen, and what is written on that colour.
    pub accent: u32,
    pub on_accent: u32,
    pub orange: u32,
    pub green: u32,
    pub blue: u32,
    pub purple: u32,
    pub yellow: u32,
    pub red: u32,
}

pub fn channels(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 0xFF) as f32)
}

/// `a` moved towards `b` by `t` (0..=1).
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let (a, b) = (channels(a), channels(b));
    let [r, g, b] = [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * t).round() as u8);
    rgb(r, g, b)
}

/// Black or white, whichever is easier to read on this colour.
pub fn on(color: u32) -> u32 {
    let [r, g, b] = channels(color);
    if 0.30 * r + 0.59 * g + 0.11 * b > 128.0 {
        rgb(10, 10, 14)
    } else {
        WHITE
    }
}

impl Palette {
    pub fn new(theme: usize) -> Self {
        let theme = &THEMES[theme.min(THEMES.len() - 1)];
        let plain = Self::plain(theme.bg);
        let Some(look) = theme.look else { return plain };
        // Cards and buttons let the body of the island shine through.
        let text = look.text;
        let veil = |strength| fade(if look.light { text } else { rgb(255, 255, 255) }, strength);
        let palette = Palette {
            edge: look.line,
            card: veil(if look.light { 0.06 } else { 0.09 }),
            control: veil(if look.light { 0.10 } else { 0.15 }),
            control_hover: veil(if look.light { 0.18 } else { 0.26 }),
            marker: if look.light { fade(WHITE, 0.92) } else { fade(WHITE, 0.24) },
            track: veil(0.22),
            text,
            primary_hover: mix(text, theme.bg, 0.16),
            text2: fade(text, 0.74),
            text3: fade(text, 0.42),
            hair: veil(if look.light { 0.10 } else { 0.08 }),
            accent: look.accent,
            on_accent: on(look.accent),
            ..plain
        };
        if !look.mono {
            return palette;
        }
        // An old screen has one colour.
        Palette {
            card: fade(text, 0.09),
            hair: fade(text, 0.12),
            control: fade(text, 0.16),
            control_hover: fade(text, 0.28),
            marker: fade(text, 0.34),
            orange: text,
            green: text,
            blue: text,
            purple: text,
            yellow: text,
            red: text,
            ..palette
        }
    }

    fn plain(bg: u32) -> Self {
        let [r, g, b] = channels(bg);
        if 0.30 * r + 0.59 * g + 0.11 * b > 140.0 {
            let ink = rgb(20, 20, 23);
            let step = |t| mix(bg, ink, t);
            return Palette {
                bg,
                edge: argb(46, 0, 0, 0),
                card: step(0.06),
                control: step(0.11),
                control_hover: step(0.19),
                marker: rgb(255, 255, 255),
                track: step(0.19),
                text: ink,
                primary_hover: step(0.80),
                text2: step(0.66),
                text3: step(0.38),
                hair: fade(ink, 0.10),
                accent: DEEP_BLUE,
                on_accent: on(DEEP_BLUE),
                orange: rgb(190, 90, 0),
                green: rgb(20, 130, 52),
                blue: rgb(0, 98, 204),
                purple: rgb(137, 68, 204),
                yellow: rgb(150, 100, 0),
                red: rgb(200, 36, 30),
            };
        }
        let step = |t| mix(bg, rgb(255, 255, 255), t);
        // A light tone of the same colour, or blue if it has none.
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let accent = if most - least > 12.0 {
            let [r, g, b] = [r, g, b].map(|v| (v * 255.0 / most) as u8);
            mix(rgb(r, g, b), rgb(255, 255, 255), 0.48)
        } else {
            BLUE
        };
        Palette {
            bg,
            edge: argb(38, 255, 255, 255),
            card: step(0.095),
            control: step(0.16),
            control_hover: step(0.25),
            marker: step(0.34),
            track: step(0.22),
            text: rgb(245, 245, 247),
            primary_hover: rgb(214, 214, 219),
            text2: step(0.67),
            text3: step(0.38),
            hair: fade(WHITE, 0.08),
            accent,
            on_accent: on(accent),
            orange: rgb(255, 159, 10),
            green: rgb(48, 209, 88),
            blue: rgb(84, 168, 255),
            purple: rgb(200, 138, 255),
            yellow: rgb(255, 214, 10),
            red: rgb(255, 105, 97),
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn contrast(a: [f32; 3], b: [f32; 3]) -> f32 {
        let light = |color: [f32; 3]| {
            let [r, g, b] = color.map(|v| (v / 255.0).powf(2.2));
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    /// `color` with its opacity on top of `back`.
    pub fn over(back: [f32; 3], color: u32) -> [f32; 3] {
        let (c, a) = (channels(color), (color >> 24) as f32 / 255.0);
        [0, 1, 2].map(|i| back[i] + (c[i] - back[i]) * a)
    }

    #[test]
    fn text_is_readable_in_every_colour() {
        for (i, theme) in THEMES.iter().enumerate() {
            let p = Palette::new(i);
            let bg = channels(p.bg);
            for back in [bg, over(bg, p.card)] {
                assert!(contrast(over(back, p.text), back) > 7.0, "{} text", theme.name);
                assert!(contrast(over(back, p.text2), back) > 4.0, "{} second text", theme.name);
                for accent in [p.orange, p.green, p.blue, p.purple, p.yellow, p.red] {
                    let c = contrast(channels(accent), back);
                    assert!(c > 3.0, "{} accent {accent:x} {c}", theme.name);
                }
            }
            let accent = channels(p.accent);
            assert!(contrast(channels(p.on_accent), accent) > 4.5, "{} text on its accent", theme.name);
            assert!(contrast(accent, bg) > 3.5, "{} own accent", theme.name);
            assert_eq!(theme_index(&theme.name.to_lowercase()), Some(i));
            assert_eq!(theme.look.is_some(), i < LOOKS);
            assert_eq!(GROUPS[group_of(i)].1, i / GROUP * GROUP);
        }
        assert_eq!(theme_index("nothing"), None);
        let mut names: Vec<_> = (0..THEMES.len()).map(|i| theme_name(i, Language::Arabic)).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), THEMES.len(), "every look has its own Arabic name");
    }
}
