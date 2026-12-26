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
#[derive(Clone, Copy)]
pub struct Glow {
    pub at: (f32, f32),
    pub size: (f32, f32),
    pub color: u32,
}

#[derive(Clone, Copy)]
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
    Pyramids,
    City,
    Peaks,
    Moon,
    Planets,
    Bubbles,
    Leaves,
    Fireflies,
    Lanterns,
    Rainbow,
    Clouds,
    Lattice,
    Comb,
    Dots,
    Horizon,
    Circuit,
    Code,
    Marble,
    Stitch,
    Wood,
    Hearts,
    Confetti,
    Camo,
}

impl Decor {
    /// There is something to move when the user wants that.
    pub fn moves(self) -> bool {
        use Decor::*;
        !matches!(
            self,
            None | Trees | Cat | Scanlines | Dunes | Weave | Grid | Peaks | Rainbow | Lattice | Comb | Dots | Marble | Stitch | Wood | Camo
        )
    }
}

#[derive(Clone, Copy)]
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

// ---- Places

const NIGHT_LINE: u32 = argb(120, 170, 176, 230);

const fn scene(top: u32, bottom: u32, line: u32, decor: Decor, accent: u32) -> Look {
    Look { accent, ..paint(top, bottom, &[], line, decor) }
}

/// A painted look with dark text.
const fn bright(top: u32, bottom: u32, line: u32, decor: Decor, text: u32, accent: u32) -> Look {
    Look { text, light: true, ..scene(top, bottom, line, decor, accent) }
}

const PYRAMIDS: Look = scene(rgb(28, 24, 60), rgb(74, 42, 52), argb(150, 236, 182, 120), Decor::Pyramids, rgb(255, 206, 120));
const CITY: Look = scene(rgb(14, 20, 46), rgb(36, 28, 72), NIGHT_LINE, Decor::City, rgb(255, 214, 120));
const PEAKS: Look = scene(rgb(34, 58, 96), rgb(20, 34, 60), argb(140, 150, 190, 236), Decor::Peaks, rgb(170, 214, 255));
const MOON: Look = scene(rgb(22, 26, 52), rgb(9, 11, 27), NIGHT_LINE, Decor::Moon, rgb(214, 220, 250));
const PLANETS: Look = scene(rgb(20, 16, 48), rgb(8, 7, 24), NIGHT_LINE, Decor::Planets, rgb(255, 176, 120));
const REEF: Look = scene(rgb(6, 74, 92), rgb(4, 38, 60), argb(140, 100, 220, 214), Decor::Bubbles, rgb(120, 240, 220));
const AUTUMN: Look = scene(rgb(76, 34, 18), rgb(42, 20, 12), argb(140, 236, 160, 90), Decor::Leaves, rgb(255, 176, 88));
const FIREFLIES: Look = scene(rgb(14, 40, 34), rgb(6, 20, 18), argb(120, 130, 190, 120), Decor::Fireflies, rgb(214, 244, 120));
const RAMADAN: Look = Look {
    text: rgb(255, 246, 226),
    ..scene(rgb(34, 22, 78), rgb(15, 11, 42), argb(190, 236, 188, 96), Decor::Lanterns, rgb(255, 206, 112))
};
const RAINBOW: Look = bright(rgb(228, 242, 255), rgb(244, 250, 255), argb(235, 255, 255, 255), Decor::Rainbow, rgb(22, 40, 78), DEEP_BLUE);
const CLOUDS: Look = bright(rgb(186, 216, 250), rgb(214, 234, 254), argb(235, 255, 255, 255), Decor::Clouds, rgb(16, 38, 76), rgb(16, 84, 178));
const LAVENDER: Look = bright(rgb(246, 240, 255), rgb(226, 214, 250), argb(230, 196, 170, 240), Decor::Petals, rgb(58, 30, 104), rgb(122, 66, 204));

// ---- Art

const ARABESQUE: Look = Look {
    text: rgb(255, 246, 224),
    ..scene(rgb(10, 54, 80), rgb(6, 30, 50), argb(210, 224, 184, 98), Decor::Lattice, rgb(236, 198, 112))
};
const HONEYCOMB: Look = scene(rgb(84, 54, 10), rgb(44, 28, 6), argb(170, 250, 196, 84), Decor::Comb, rgb(255, 206, 84));
const COMIC: Look = bright(rgb(255, 238, 134), rgb(255, 218, 92), argb(255, 40, 26, 12), Decor::Dots, rgb(38, 22, 10), rgb(186, 26, 42));
const VAPORWAVE: Look = scene(rgb(60, 20, 98), rgb(28, 10, 62), argb(200, 255, 120, 214), Decor::Horizon, rgb(255, 134, 218));
const CIRCUIT: Look = scene(rgb(8, 48, 42), rgb(4, 26, 26), argb(140, 84, 210, 164), Decor::Circuit, rgb(104, 240, 186));
const MATRIX: Look = Look {
    text: rgb(124, 250, 150),
    mono: true,
    corner: 14.0,
    ..scene(rgb(4, 15, 9), rgb(1, 7, 4), argb(170, 60, 200, 100), Decor::Code, rgb(124, 250, 150))
};
const MARBLE: Look = bright(rgb(250, 250, 252), rgb(232, 232, 238), argb(255, 206, 184, 130), Decor::Marble, rgb(28, 28, 36), rgb(128, 92, 26));
const DENIM: Look = scene(rgb(40, 64, 108), rgb(26, 44, 80), argb(120, 150, 180, 226), Decor::Stitch, rgb(246, 190, 104));
const WOOD: Look = Look {
    text: rgb(255, 244, 228),
    ..scene(rgb(94, 56, 30), rgb(60, 34, 18), argb(150, 206, 150, 96), Decor::Wood, rgb(252, 204, 140))
};
const HEARTS: Look = bright(rgb(255, 238, 242), rgb(255, 218, 228), argb(235, 246, 160, 186), Decor::Hearts, rgb(104, 14, 46), rgb(200, 26, 80));
const PARTY: Look = scene(rgb(34, 28, 74), rgb(18, 14, 44), argb(130, 200, 180, 255), Decor::Confetti, rgb(255, 204, 92));
const CAMO: Look = scene(rgb(60, 66, 44), rgb(46, 52, 34), argb(120, 170, 178, 120), Decor::Camo, rgb(214, 224, 146));

const fn look(name: &'static str, bg: u32, look: &'static Look) -> Theme {
    Theme { name, bg, look: Some(look) }
}

const fn plain(name: &'static str, bg: u32) -> Theme {
    Theme { name, bg, look: None }
}

/// The groups on the page of looks and where each one starts in `THEMES`.
pub const GROUPS: [(&str, usize); 6] =
    [("Glass", 0), ("Nature", GROUP), ("Style", 2 * GROUP), ("Places", 3 * GROUP), ("Art", 4 * GROUP), ("Colours", LOOKS)];
const GROUPS_ARABIC: [&str; 6] = ["زجاج", "طبيعة", "أنماط", "أماكن", "فنون", "ألوان"];
/// In the order of `THEMES`.
const NAMES_ARABIC: [[&str; GROUP]; 6] = [
    ["زجاج", "صقيع", "إطار", "دخان", "جليد", "نعناع", "ورد", "بنفسج", "كهرمان", "كرز", "سماء", "خوخ"],
    ["ثلج", "غابة", "محيط", "غروب", "ساكورا", "شفق", "مجرة", "حمم", "صحراء", "عاصفة", "مرج", "فجر"],
    ["منتصف الليل", "ذهب", "ملكي", "قطة", "نيون", "ريترو", "كربون", "مخطط", "قهوة", "فضة", "حلوى", "ورق"],
    ["أهرامات", "مدينة", "جبال", "قمر", "كواكب", "شعاب", "خريف", "يراعات", "رمضان", "قوس قزح", "غيوم", "لافندر"],
    ["زخرفة", "خلية نحل", "كوميكس", "فيبورويف", "إلكترونيات", "ماتريكس", "رخام", "جينز", "خشب", "قلوب", "احتفال", "تمويه"],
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
pub const LOOKS: usize = 5 * GROUP;

pub fn group_of(theme: usize) -> usize {
    (theme / GROUP).min(GROUPS.len() - 1)
}

/// The first one is used until another is chosen. The settings file stores the
/// name, so the order can change.
pub static THEMES: [Theme; 6 * GROUP] = [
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
    look("Pyramids", rgb(50, 33, 56), &PYRAMIDS),
    look("City", rgb(25, 24, 59), &CITY),
    look("Mountains", rgb(27, 46, 78), &PEAKS),
    look("Moon", rgb(16, 19, 40), &MOON),
    look("Planets", rgb(14, 12, 36), &PLANETS),
    look("Reef", rgb(5, 56, 76), &REEF),
    look("Autumn", rgb(59, 27, 15), &AUTUMN),
    look("Fireflies", rgb(10, 30, 26), &FIREFLIES),
    look("Ramadan", rgb(25, 17, 60), &RAMADAN),
    look("Rainbow", rgb(236, 246, 255), &RAINBOW),
    look("Clouds", rgb(200, 225, 252), &CLOUDS),
    look("Lavender", rgb(236, 227, 252), &LAVENDER),
    look("Arabesque", rgb(8, 42, 65), &ARABESQUE),
    look("Honeycomb", rgb(64, 41, 8), &HONEYCOMB),
    look("Comic", rgb(255, 228, 113), &COMIC),
    look("Vaporwave", rgb(44, 15, 80), &VAPORWAVE),
    look("Circuit", rgb(6, 37, 34), &CIRCUIT),
    look("Matrix", rgb(3, 11, 6), &MATRIX),
    look("Marble", rgb(241, 241, 245), &MARBLE),
    look("Denim", rgb(33, 54, 94), &DENIM),
    look("Wood", rgb(77, 45, 24), &WOOD),
    look("Hearts", rgb(255, 228, 235), &HEARTS),
    look("Party", rgb(26, 21, 59), &PARTY),
    look("Camo", rgb(53, 59, 39), &CAMO),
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
    pub green: u32,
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

/// How bright a colour is for the eye, from 0 to 1.
fn brightness(color: u32) -> f32 {
    let [r, g, b] = channels(color).map(|v| (v / 255.0).powf(2.2));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// This look in the colour of a cover, and the usual colour behind the text.
pub fn dyed(theme: usize, tone: u32) -> (Look, u32) {
    let theme = &THEMES[theme.min(THEMES.len() - 1)];
    let look = theme.look.copied().unwrap_or(Look::plain(theme.bg, argb(60, 255, 255, 255)));
    if look.mono {
        return (look, theme.bg); // An old screen has one colour.
    }
    // The strongest form of this colour, and darker ones until the eye agrees.
    let most = channels(tone).into_iter().fold(1.0, f32::max);
    let strong = |part: f32| {
        let [r, g, b] = channels(tone).map(|v| (v * 255.0 / most * part) as u8);
        rgb(r, g, b)
    };
    let darker_than = |limit: f32| (1..=20).rev().map(|i| strong(i as f32 / 20.0)).find(|c| brightness(*c) < limit).unwrap_or(strong(0.05));
    let light = look.light || (theme.look.is_none() && on(theme.bg) != WHITE);
    let (bg, accent) = if light {
        (mix(WHITE, strong(1.0), 0.16), darker_than(0.10))
    } else {
        // Blue looks darker than it is, so it needs more white.
        let light = (0..=10).map(|i| mix(strong(1.0), WHITE, 0.46 + i as f32 * 0.05)).find(|c| brightness(*c) > 0.30);
        (darker_than(0.036), light.unwrap_or(WHITE))
    };
    let body = match look.body {
        Body::Glass { dark, bright, alone, .. } => Body::Glass { tint: bg, dark: dark.max(0.52), bright: bright.max(if light { 0.42 } else { 0.74 }), alone },
        Body::Paint { .. } => Body::Paint { top: mix(bg, strong(1.0), 0.07), bottom: mix(bg, if light { WHITE } else { rgb(0, 0, 0) }, 0.35), glows: &[] },
    };
    let text = if light { mix(rgb(14, 14, 18), strong(1.0), 0.10) } else { WHITE };
    let line = (accent & 0x00FF_FFFF) | 0x9600_0000;
    (Look { body, text, light, accent, line, ..look }, bg)
}

impl Palette {
    pub fn new(theme: usize) -> Self {
        let theme = &THEMES[theme.min(THEMES.len() - 1)];
        theme.look.map_or_else(|| Self::plain(theme.bg), |look| Self::of(theme.bg, look))
    }

    /// The colours of a look with this usual colour behind the text.
    pub fn of(bg: u32, look: &Look) -> Self {
        let plain = Self::plain(bg);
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
            primary_hover: mix(text, bg, 0.16),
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
            green: text,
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
                green: rgb(20, 130, 52),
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
            green: rgb(48, 209, 88),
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
                for accent in [p.green, p.yellow, p.red] {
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

    #[test]
    fn text_is_readable_in_the_colour_of_every_cover() {
        for (theme, tone) in (0..THEMES.len()).flat_map(|theme| (0..216).map(move |i| (theme, i))) {
            let tone = rgb((tone % 6 * 51) as u8, (tone / 6 % 6 * 51) as u8, (tone / 36 * 51) as u8);
            let (look, bg) = dyed(theme, tone);
            let (p, name) = (Palette::of(bg, &look), THEMES[theme].name);
            let bg = channels(bg);
            for back in [bg, over(bg, p.card)] {
                assert!(contrast(over(back, p.text), back) > 7.0, "{name} {tone:x} text");
                assert!(contrast(over(back, p.text2), back) > 4.0, "{name} {tone:x} second text");
            }
            assert!(contrast(channels(p.accent), bg) > 3.5, "{name} {tone:x} accent");
            assert!(contrast(channels(p.on_accent), channels(p.accent)) > 4.0, "{name} {tone:x} text on its accent");
            assert_eq!(look.is_glass(), THEMES[theme].look.is_some_and(|l| l.is_glass()));
        }
    }
}
