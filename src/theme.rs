// The colours the user can choose from. A theme is one background colour; every
// other colour is worked out from it.

use crate::util::{argb, rgb};

pub struct Theme {
    pub name: &'static str,
    pub bg: u32,
}

/// The first one is used until another is chosen. The settings file stores the
/// name, so the order can change.
pub const THEMES: [Theme; 10] = [
    Theme { name: "Black", bg: rgb(0, 0, 0) },
    Theme { name: "Graphite", bg: rgb(42, 43, 48) },
    Theme { name: "White", bg: rgb(245, 245, 247) },
    Theme { name: "Blue", bg: rgb(12, 38, 96) },
    Theme { name: "Teal", bg: rgb(4, 62, 70) },
    Theme { name: "Green", bg: rgb(8, 60, 36) },
    Theme { name: "Purple", bg: rgb(54, 24, 108) },
    Theme { name: "Pink", bg: rgb(110, 20, 72) },
    Theme { name: "Red", bg: rgb(104, 14, 26) },
    Theme { name: "Brown", bg: rgb(94, 41, 3) },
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
    pub track: u32,
    /// Also the fill of the main buttons, with `bg` as their text colour.
    pub text: u32,
    pub primary_hover: u32,
    pub text2: u32,
    pub text3: u32,
    /// Text on a control filled with an accent colour.
    pub on_accent: u32,
    pub orange: u32,
    pub green: u32,
    pub blue: u32,
    pub purple: u32,
    pub yellow: u32,
    pub red: u32,
}

fn channels(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| ((color >> shift) & 0xFF) as f32)
}

/// `a` moved towards `b` by `t` (0..=1).
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let (a, b) = (channels(a), channels(b));
    let [r, g, b] = [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * t).round() as u8);
    rgb(r, g, b)
}

impl Palette {
    pub fn new(theme: usize) -> Self {
        let bg = THEMES[theme.min(THEMES.len() - 1)].bg;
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
                track: step(0.19),
                text: ink,
                primary_hover: step(0.80),
                text2: step(0.66),
                text3: step(0.38),
                on_accent: rgb(255, 255, 255),
                orange: rgb(190, 90, 0),
                green: rgb(20, 130, 52),
                blue: rgb(0, 98, 204),
                purple: rgb(137, 68, 204),
                yellow: rgb(150, 100, 0),
                red: rgb(200, 36, 30),
            };
        }
        let step = |t| mix(bg, rgb(255, 255, 255), t);
        Palette {
            bg,
            edge: argb(38, 255, 255, 255),
            card: step(0.095),
            control: step(0.16),
            control_hover: step(0.25),
            track: step(0.22),
            text: rgb(245, 245, 247),
            primary_hover: rgb(214, 214, 219),
            text2: step(0.67),
            text3: step(0.38),
            on_accent: rgb(0, 0, 0),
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
mod tests {
    use super::*;

    fn contrast(a: u32, b: u32) -> f32 {
        let light = |color| {
            let [r, g, b] = channels(color).map(|v| (v / 255.0).powf(2.2));
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_is_readable_in_every_colour() {
        for (i, theme) in THEMES.iter().enumerate() {
            let p = Palette::new(i);
            for back in [p.bg, p.card] {
                assert!(contrast(p.text, back) > 7.0, "{} text", theme.name);
                assert!(contrast(p.text2, back) > 4.0, "{} second text", theme.name);
                for accent in [p.orange, p.green, p.blue, p.purple, p.yellow, p.red] {
                    let c = contrast(accent, back);
                    assert!(c > 3.0, "{} accent {accent:x} {c}", theme.name);
                }
            }
            assert!(contrast(p.on_accent, p.orange) > 4.0 && contrast(p.on_accent, p.blue) > 4.0);
            assert_eq!(theme_index(&theme.name.to_lowercase()), Some(i));
        }
        assert_eq!(theme_index("nothing"), None);
    }
}
