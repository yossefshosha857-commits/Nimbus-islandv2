// The small things that are painted on a look: stars, waves, trees and so on. They
// are counted from its middle and its top or bottom, so they keep their places
// while the island grows. `t` are the seconds that a look has been moving. It
// stays 0 unless the user wants looks that move.

use std::f32::consts::{PI, TAU};

use crate::app::H_COMPACT;
use crate::gfx::Canvas;
use crate::theme::{Decor, Look, Palette};
use crate::util::{argb, fade};

/// Size of the pattern that is repeated over a large island.
const TILE: (f32, f32) = (444.0, 350.0);

/// Places that look random but stay where they are: two numbers from 0 to 1
/// and one more for the kind.
fn scatter(count: u32) -> impl Iterator<Item = (f32, f32, f32)> {
    (0..count).map(|i| {
        let part = |k: f32| (i as f32 * k + 0.37).fract();
        (part(0.754_877_7), part(0.569_840_3), part(0.381_966))
    })
}

/// The part of the island that is painted.
#[derive(Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    fn middle(&self) -> f32 {
        self.x + self.w / 2.0
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// How much larger things on the ground are than on the pill.
    fn size(&self, most: f32) -> f32 {
        (self.h / H_COMPACT).sqrt().min(most)
    }

    /// `count` things all over the island, as places and kinds. They go `moved`
    /// pixels to the right and down. What is more than `room` outside is left out.
    fn spread(self, count: u32, moved: (f32, f32), room: f32) -> impl Iterator<Item = (f32, f32, f32)> {
        scatter(count).flat_map(move |(fx, fy, kind)| {
            // Nearer ones, which are larger, move faster.
            let speed = 0.7 + kind * 0.6;
            let fx = (fx + moved.0 * speed / TILE.0).rem_euclid(1.0);
            let fy = (fy + moved.1 * speed / TILE.1).rem_euclid(1.0);
            // The largest island is covered: beside this pattern it follows again.
            [(0.0, 0.0), (-1.0, 0.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 1.0), (1.0, 1.0)]
                .map(|(right, down)| (self.middle() + (fx - 0.5 + right) * TILE.0, self.y + (fy + down) * TILE.1, kind))
        })
        .filter(move |(px, py, _)| *px > self.x - room && *px < self.x + self.w + room && *py < self.bottom() + room)
    }

    /// Things that stand in a row, with their number and kind. `step` is the
    /// distance between them.
    fn row(self, step: f32, kinds: u32) -> impl Iterator<Item = (f32, f32)> {
        let kinds: Vec<f32> = scatter(kinds).map(|(_, _, kind)| kind).collect();
        let side = (self.w / 2.0 / step).ceil() as i32 + 1;
        (-side..=side).map(move |i| (self.middle() + i as f32 * step, kinds[i.rem_euclid(kinds.len() as i32) as usize]))
    }
}

/// Goes from 0 to 1 and back, at another moment for each kind.
fn pulse(t: f32, speed: f32, kind: f32) -> f32 {
    0.5 + 0.5 * (t * speed * (0.6 + kind) + kind * 40.0).sin()
}

fn stars(c: &mut Canvas, a: Area, count: u32, t: f32) {
    for (px, py, kind) in a.spread(count, (0.0, 0.0), 4.0) {
        let light = 70.0 + kind * 130.0;
        let light = if t > 0.0 { light * (0.45 + 0.75 * pulse(t, 1.6, kind)) } else { light };
        c.fill_circle(px, py + 2.0, 0.5 + kind * 0.6, argb(light.min(255.0) as u8, 255, 255, 255));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(c: &mut Canvas, look: &Look, p: Palette, x: f32, y: f32, w: f32, h: f32, t: f32) {
    let a = Area { x, y, w, h };
    let (middle, bottom) = (a.middle(), a.bottom());
    match look.decor {
        Decor::None => {}
        Decor::Stars => stars(c, a, 150, t),
        Decor::Snow => {
            // Continuous snowfall inside the island. Each flake keeps its lane and
            // wraps from the bottom to the top, larger ones falling faster.
            let small = h < 80.0;
            let count = if small { 28 } else if w > 120.0 { 90 } else { 46 };
            for i in 0..count {
                let part = |k: f32| (i as f32 * k + 0.37).fract();
                let (fx, fy, kind) = (part(0.754_877_7), part(0.569_840_3), part(0.381_966));
                let path = h + 26.0;
                let fall_y = (fy * path + t * (24.0 + kind * 42.0)) % path - 13.0;
                let sway = (t * (0.7 + kind * 0.8) + kind * 21.0).sin() * (1.4 + kind * 2.2);
                let px = x + fx * w + sway;
                let r = if small { 0.55 + kind * 0.65 } else { 0.7 + kind * 1.1 };
                c.fill_circle(px, y + fall_y, r, argb((80.0 + kind * 165.0) as u8, 255, 255, 255));
            }
            // Snow lies at the bottom. In the folded pill it stays shallow so the
            // clock and the words stay clear.
            let depth = if small { 2.4 } else { (h * 0.09).clamp(2.4, 7.0) };
            let white = argb(255, 230, 240, 254);
            let shade = argb(180, 168, 202, 248);
            let hump = (h / 110.0).clamp(0.22, 1.3);
            for (px, kind) in a.row(31.0, 14) {
                let r = (6.0 + kind * 7.0) * hump;
                c.fill_circle(px, bottom - depth + 1.0, r, white);
            }
            c.fill_rect(x, bottom - depth, w, depth + 1.0, white);
            c.fill_rect(x, bottom - depth + 0.8, w, 0.7, shade);
        }
        Decor::Trees => {
            let size = a.size(2.2);
            for (px, kind) in a.row(27.0, 16) {
                let px = px + 13.5 + kind * 12.0;
                let (tall, wide) = ((9.0 + kind * 9.0) * size, (5.0 + kind * 3.5) * size);
                let color = argb(70 + (kind * 40.0) as u8, 74, 142, 92);
                for part in 0..3 {
                    let up = part as f32 * tall * 0.27;
                    let half = wide * (1.0 - part as f32 * 0.24);
                    c.fill_triangle([(px - half, bottom - up), (px + half, bottom - up), (px, bottom - up - tall * 0.46)], color);
                }
            }
        }
        Decor::Petals => {
            for (px, py, kind) in a.spread(46, (9.0 * t, 14.0 * t), 5.0) {
                petal(c, px, py, 2.2 + kind * 2.2, kind * 6.3 + t * (0.4 + kind * 0.5), argb(70 + (kind * 60.0) as u8, 240, 130, 176));
            }
        }
        Decor::Cat => {
            for (px, py, kind) in a.spread(26, (0.0, 0.0), 4.0) {
                paw(c, px, py, 5.0 + kind * 2.5, argb(26, 255, 190, 205));
            }
        }
        Decor::Scanlines => {
            let mut row = y + 1.5;
            while row < bottom {
                c.fill_rect(x, row, w, 1.0, fade(p.text, 0.045));
                row += 3.0;
            }
        }
        Decor::Rain => {
            for (px, py, kind) in a.spread(110, (-60.0 * t, 250.0 * t), 4.0) {
                let long = 7.0 + kind * 6.0;
                c.line(px, py, px - long * 0.24, py + long, 0.9, argb(34 + (kind * 40.0) as u8, 176, 206, 240), true);
            }
        }
        Decor::Waves => {
            let layers = [(12.0, 46.0, 0.4, argb(46, 116, 208, 244)), (8.5, 38.0, 2.6, argb(54, 116, 208, 244)), (5.0, 32.0, 4.4, argb(64, 150, 224, 250))];
            hills(c, a, &layers, 0.18, t * 0.8);
        }
        Decor::Dunes => {
            let layers = [(15.0, 120.0, 0.7, argb(70, 214, 142, 82)), (10.0, 92.0, 3.0, argb(80, 196, 120, 66)), (5.5, 74.0, 5.2, argb(90, 168, 96, 50))];
            hills(c, a, &layers, 0.34, 0.0);
        }
        Decor::Weave => lines(c, a, 6.0, 3.0, argb(11, 255, 255, 255)),
        Decor::Grid => lines(c, a, 12.0, 0.7, argb(30, 176, 214, 255)),
        Decor::Pyramids => {
            stars(c, a, 60, t);
            let size = a.size(2.6);
            let ground = 2.0 * size;
            for (at, tall) in [(-66.0, 13.0), (52.0, 11.0), (-8.0, 18.0)] {
                let (px, tall) = (middle + at * size.sqrt(), tall * size);
                let (half, top, base) = (tall * 0.98, (px, bottom - ground - tall), bottom - ground);
                let edge = (px + half * 0.28, base);
                c.fill_triangle([(px - half, base), edge, top], argb(120, 206, 148, 92));
                c.fill_triangle([edge, (px + half, base), top], argb(120, 134, 86, 66));
            }
            c.fill_rect(x, bottom - ground, w, ground + 1.0, argb(120, 150, 98, 70));
        }
        Decor::City => {
            stars(c, a, 40, t);
            let size = a.size(2.4);
            for (i, (px, kind)) in a.row(15.0 * size, 14).enumerate() {
                let (wide, tall) = ((10.0 + kind * 5.0) * size, (7.0 + kind * 14.0) * size);
                let left = px - wide / 2.0;
                c.fill_rect(left, bottom - tall, wide, tall + 1.0, argb(150, 70, 74, 132));
                let (across, down) = (wide / 3.6, 3.6 * size);
                for n in 0..((tall / down) as i32 * 3) {
                    // Someone is still awake behind some of the windows.
                    if (n * 7 + i as i32 * 5) % 4 > 1 {
                        continue;
                    }
                    let (wx, wy) = (left + (0.5 + (n % 3) as f32) * across, bottom - tall + (0.6 + (n / 3) as f32) * down);
                    c.fill_rect(wx, wy, 1.5 * size, 1.6 * size, argb(130, 255, 210, 120));
                }
            }
        }
        Decor::Peaks => {
            let size = a.size(2.6);
            let layers = [(46.0, 15.0, 0.0, argb(110, 116, 150, 196)), (34.0, 9.5, 17.0, argb(150, 70, 100, 146))];
            for (step, tall, shift, color) in layers {
                for (px, kind) in a.row(step * size, 9) {
                    let (px, tall) = (px + shift * size, tall * (0.75 + kind * 0.5) * size);
                    let half = tall * 1.5;
                    c.fill_triangle([(px - half, bottom + 1.0), (px + half, bottom + 1.0), (px, bottom - tall)], color);
                    if shift == 0.0 {
                        let cap = 0.3;
                        c.fill_triangle([(px - half * cap, bottom - tall * (1.0 - cap)), (px + half * cap, bottom - tall * (1.0 - cap)), (px, bottom - tall)], argb(170, 236, 244, 255));
                    }
                }
            }
        }
        Decor::Moon => {
            stars(c, a, 110, t);
            // On a page it stands beside the tabs, where nothing is written.
            let r = (h * 0.27).clamp(7.0, 11.0);
            let (px, py) = (x + w - r * 1.9 - 4.0, y + (h * 0.5).min(28.0));
            c.fill_circle(px, py, r * 1.5, argb(16, 226, 230, 250));
            crescent(c, px, py, r, argb(92, 236, 236, 246));
        }
        Decor::Planets => {
            stars(c, a, 100, t);
            let size = a.size(2.5);
            let (px, py, r) = (x + w - 23.5, y + (h * 0.5).min(28.0), (h * 0.24).clamp(7.5, 9.5));
            c.fill_circle(px, py, r, argb(120, 226, 138, 90));
            c.fill_circle(px - r * 0.18, py - r * 0.2, r * 0.76, argb(70, 255, 190, 140));
            let lean = 0.32;
            c.line(px - r * 1.75, py + r * lean, px + r * 1.75, py - r * lean, r * 0.15, argb(130, 250, 214, 170), true);
            let around = t * 0.25;
            let (px, py, r) = (x + 17.0 * size + 3.0 * around.sin(), bottom - 9.0 * size + 2.0 * around.cos(), 4.0 * size);
            c.fill_circle(px, py, r, argb(120, 96, 150, 236));
            c.fill_circle(px - r * 0.2, py - r * 0.24, r * 0.7, argb(80, 160, 204, 255));
        }
        Decor::Bubbles => {
            for (px, py, kind) in a.spread(54, (0.0, -16.0 * t), 8.0) {
                let (px, r) = (px + (t * 0.8 + kind * 30.0).sin() * 2.0 * t.min(1.0), 1.6 + kind * 4.0);
                c.stroke_circle(px, py, r, 0.9, argb(46 + (kind * 50.0) as u8, 170, 240, 240));
                c.fill_circle(px - r * 0.35, py - r * 0.35, r * 0.2, argb(120, 230, 255, 255));
            }
            let size = a.size(2.2);
            for (px, kind) in a.row(19.0, 11) {
                let tall = (5.0 + kind * 8.0) * size;
                let sway = |up: f32| ((up * 5.0 + kind * 20.0 + t * 1.1).sin() * 2.0) * size * up;
                let weed: Vec<_> = (0..6).map(|i| i as f32 / 5.0).map(|up| (px + kind * 9.0 + sway(up), bottom + 1.0 - up * tall)).collect();
                c.stroke_polyline(&weed, 1.7 * size, argb(80, 60, 190, 150));
            }
        }
        Decor::Leaves => {
            let colors = [(232, 128, 44), (206, 72, 40), (238, 178, 70)];
            for (px, py, kind) in a.spread(40, (11.0 * t, 17.0 * t), 8.0) {
                let (r, g, b) = colors[(kind * 30.0) as usize % 3];
                let turn = kind * 6.3 + (t * 0.9 + kind * 12.0).sin() * 0.7 * t.min(1.0);
                leaf(c, px, py, 3.4 + kind * 3.0, turn, argb(110, r, g, b));
            }
        }
        Decor::Fireflies => {
            let size = a.size(2.2);
            for (px, kind) in a.row(5.0, 23) {
                let tall = (4.0 + kind * 7.0) * size;
                let lean = (kind - 0.5) * 5.0 * size;
                c.line(px, bottom + 1.0, px + lean, bottom - tall, 1.2 * size, argb(90, 60, 130, 70), true);
            }
            for (px, py, kind) in a.spread(44, ((t * 0.3).sin() * 10.0, (t * 0.23).sin() * 12.0), 5.0) {
                let on = if t > 0.0 { pulse(t, 1.4, kind) } else { 0.35 + kind * 0.65 };
                c.fill_circle(px, py, 3.4, argb((44.0 * on) as u8, 214, 244, 120));
                c.fill_circle(px, py, 1.1, argb((60.0 + 170.0 * on) as u8, 236, 255, 170));
            }
        }
        Decor::Lanterns => {
            stars(c, a, 70, t);
            let size = a.size(1.4);
            let gold = |alpha: u8| argb(alpha, 246, 192, 92);
            // On a page they hang beside the tabs, not behind them.
            let places: Vec<(f32, f32)> = if h > 60.0 {
                [(15.0, 0.9), (36.0, 0.25)].into_iter().flat_map(|(at, kind)| [(x + at, kind), (x + w - at, kind + 0.07)]).collect()
            } else {
                a.row(46.0 * size, 7).map(|(px, kind)| (px + 23.0 * size, kind)).collect()
            };
            for (px, kind) in places {
                let long = (1.0 + kind * 7.0) * size;
                let lean = (t * 0.9 + kind * 9.0).sin() * 0.10 * t.min(1.0);
                // Everything hangs on one thread that swings a little.
                let at = |side: f32, down: f32| (px + side * size + lean * (long + down * size), y + long + down * size);
                let (top, _) = (at(0.0, 0.0), ());
                c.line(px, y, top.0, top.1, 0.7, gold(110), false);
                c.fill_polygon(&[at(-1.6, 0.0), at(1.6, 0.0), at(3.0, 2.6), at(-3.0, 2.6)], gold(150));
                c.fill_polygon(&[at(-3.4, 2.6), at(3.4, 2.6), at(2.4, 9.4), at(-2.4, 9.4)], gold(88));
                c.fill_polygon(&[at(-3.0, 9.4), at(3.0, 9.4), at(1.6, 11.0), at(-1.6, 11.0)], gold(150));
                let light = at(0.0, 6.0);
                let glow = if t > 0.0 { 0.7 + 0.3 * pulse(t, 2.4, kind) } else { 1.0 };
                c.fill_circle(light.0, light.1, 6.5 * size, gold((26.0 * glow) as u8));
                c.fill_circle(light.0, light.1, 1.6 * size, argb((200.0 * glow) as u8, 255, 236, 180));
            }
        }
        Decor::Rainbow => {
            let rise = (h * 0.78).min(120.0);
            let r = (w * 0.42).max(rise * 1.05);
            let colors = [(240, 92, 92), (246, 160, 70), (246, 214, 80), (110, 200, 110), (90, 160, 240), (160, 120, 230)];
            let thick = rise * 0.085;
            for (i, (red, green, blue)) in colors.into_iter().enumerate() {
                c.arc(middle, bottom + r - rise, r - i as f32 * thick, thick + 0.4, 180.0, 180.0, argb(74, red, green, blue));
            }
            let size = a.size(2.4);
            for side in [-1.0, 1.0] {
                cloud(c, middle + side * (r * 0.86).min(w / 2.0 - 8.0 * size), bottom - 3.0 * size, 0.62 * size, argb(255, 250, 253, 255));
            }
        }
        Decor::Clouds => {
            for (px, py, kind) in a.spread(17, (7.0 * t, 0.0), 50.0) {
                cloud(c, px, py, 0.6 + kind * 1.3, argb(255, 246, 250, 255));
            }
        }
        Decor::Lattice => {
            let (step, r) = (40.0, 11.5);
            let gold = argb(62, 236, 198, 112);
            for (i, (px, _)) in a.row(step / 2.0, 2).enumerate() {
                let first = y + if i % 2 == 0 { 16.0 } else { 16.0 - step / 2.0 };
                for down in 0..((h + step) / step) as i32 + 1 {
                    let py = first + down as f32 * step;
                    // Two squares, one of them turned.
                    for turn in [0.0, PI / 4.0] {
                        let corners: Vec<_> = (0..=4).map(|k| (turn + k as f32 * PI / 2.0).sin_cos()).map(|(sin, cos)| (px + cos * r, py + sin * r)).collect();
                        c.stroke_polyline(&corners, 0.8, gold);
                    }
                }
            }
        }
        Decor::Comb => {
            let r = 13.0;
            let (across, down) = (r * 1.5, r * 3f32.sqrt());
            for (i, (px, kind)) in a.row(across, 13).enumerate() {
                let first = y + if i % 2 == 0 { 0.0 } else { down / 2.0 };
                for n in 0..(h / down) as i32 + 2 {
                    let py = first + n as f32 * down;
                    let corner = |k: i32, r: f32| {
                        let (sin, cos) = (k as f32 * PI / 3.0).sin_cos();
                        (px + cos * r, py + sin * r)
                    };
                    // Three sides each, the neighbours draw the others.
                    c.stroke_polyline(&[corner(0, r), corner(1, r), corner(2, r), corner(3, r)], 1.0, argb(58, 255, 206, 84));
                    if (kind * 100.0) as i32 % 4 == n % 4 {
                        c.fill_polygon(&[0, 1, 2, 3, 4, 5].map(|k| corner(k, r - 2.2)), argb(34, 255, 190, 60));
                    }
                }
            }
        }
        Decor::Dots => {
            let step = 6.5 * a.size(2.3);
            for row in 0..5 {
                let r = step * (0.46 - row as f32 * 0.085);
                let shift = if row % 2 == 0 { 0.0 } else { step / 2.0 };
                for (px, _) in a.row(step, 1) {
                    c.fill_circle(px + shift, bottom - step * (0.2 + row as f32 * 0.86), r, argb(74, 238, 120, 30));
                }
            }
        }
        Decor::Horizon => {
            let rise = (h * 0.42).min(120.0);
            let horizon = bottom - rise;
            let r = (rise * 0.95).min(w * 0.3);
            c.fill_circle(middle, horizon, r, argb(84, 255, 120, 150));
            for i in 0..4 {
                let up = r * (0.12 + i as f32 * 0.2);
                c.fill_rect(middle - r, horizon - up, r * 2.0, r * (0.05 - i as f32 * 0.008), argb(150, 44, 16, 86));
            }
            c.fill_rect(x, horizon, w, rise + 1.0, argb(255, 30, 10, 66));
            let pink = argb(120, 255, 96, 214);
            c.fill_rect(x, horizon, w, 1.0, pink);
            // Lines on the ground come nearer and lie further apart.
            for i in 0..6 {
                let near = ((i as f32 + (t * 0.6).fract()) / 6.0).powi(2);
                c.fill_rect(x, horizon + near * rise, w, 0.6 + near * 0.6, fade(pink, 0.35 + 0.5 * near));
            }
            for i in -9..=9 {
                let i = i as f32;
                c.line(middle + i * w * 0.055, horizon, middle + i * w * 0.22, bottom + 1.0, 0.8, fade(pink, 0.55), false);
            }
        }
        Decor::Circuit => {
            for (px, py, kind) in a.spread(30, (0.0, 0.0), 60.0) {
                let color = argb(38 + (kind * 40.0) as u8, 104, 240, 186);
                let (long, side) = (14.0 + kind * 26.0, if (kind * 50.0) as i32 % 2 == 0 { 1.0 } else { -1.0 });
                let bend = 7.0 * side;
                let points = [(px, py), (px + long, py), (px + long + 7.0, py + bend), (px + long + 22.0, py + bend)];
                c.stroke_polyline(&points, 1.1, color);
                c.fill_circle(px, py, 1.9, color);
                c.stroke_circle(px + long + 24.0, py + bend, 2.0, 1.0, color);
                if t > 0.0 {
                    // A signal runs along the first part.
                    let at = (t * (0.3 + kind * 0.4) + kind * 7.0).fract();
                    c.fill_circle(px + long * at, py, 1.4, argb(200, 190, 255, 226));
                }
            }
        }
        Decor::Code => {
            for (i, (px, kind)) in a.row(13.0, 29).enumerate() {
                let far = TILE.1 / 2.0;
                let head = (kind * 977.0 + i as f32 * 61.0 + t * (26.0 + kind * 40.0)) % far;
                for (streak, mark) in (0..(h / far) as i32 + 2).flat_map(|s| (0..8).map(move |m| (s, m))) {
                    let py = y + head + (streak - 1) as f32 * far + 60.0 - mark as f32 * 7.0;
                    if py > y - 6.0 && py < bottom {
                        let wide = 2.0 + ((mark * 5 + i as i32 * 3) % 4) as f32;
                        c.fill_rect(px, py, wide, 4.0, fade(p.text, 0.26 - mark as f32 * 0.03));
                    }
                }
            }
        }
        Decor::Marble => {
            for (i, (_, fy, kind)) in scatter(9).enumerate() {
                let start = y + fy * TILE.1 * 1.3 - 40.0;
                let vein: Vec<_> = (0..=14)
                    .map(|k| k as f32 / 14.0)
                    .map(|k| {
                        let bend = (k * 7.0 + kind * 20.0).sin() * 9.0 + (k * 17.0 + i as f32).sin() * 3.5;
                        (middle + (k - 0.5) * TILE.0 * 1.25, start + k * 70.0 * (kind + 0.2) + bend)
                    })
                    .collect();
                c.stroke_polyline(&vein, 0.7 + kind * 1.5, argb(30 + (kind * 34.0) as u8, 110, 106, 122));
            }
        }
        Decor::Stitch => {
            let slant = h.min(TILE.1 * 1.4);
            for (px, _) in a.row(7.0, 1).chain(std::iter::once((x + w, 0.0))) {
                c.line(px, y, px - slant * 0.6, y + slant, 1.6, argb(13, 255, 255, 255), false);
                c.line(px + slant * 0.6, y, px, y + slant, 1.6, argb(13, 255, 255, 255), false);
            }
            for up in [3.2, 6.4] {
                for (px, _) in a.row(8.0, 1) {
                    c.fill_round(px, bottom - up - 0.7, 5.0, 1.3, 0.6, argb(150, 240, 182, 96));
                }
            }
        }
        Decor::Wood => {
            for n in 0..(h / 8.0) as i32 + 1 {
                let kind = (n as f32 * 0.381_966 + 0.37).fract();
                let grain: Vec<_> = (0..=(w / 26.0) as i32 + 1)
                    .map(|k| x + k as f32 * 26.0)
                    .map(|px| {
                        let away = px - middle;
                        (px, y + 4.0 + n as f32 * 8.0 + (away / 58.0 + kind * 9.0).sin() * 2.4 + (away / 21.0 + kind * 30.0).sin())
                    })
                    .collect();
                c.stroke_polyline(&grain, 0.8 + kind * 1.3, argb(34 + (kind * 34.0) as u8, 34, 16, 6));
            }
        }
        Decor::Hearts => {
            for (px, py, kind) in a.spread(32, (0.0, -13.0 * t), 9.0) {
                heart(c, px, py, 3.0 + kind * 4.0, (kind - 0.5) * 0.9, argb(48 + (kind * 60.0) as u8, 238, 76, 122));
            }
        }
        Decor::Confetti => {
            let colors = [(255, 204, 92), (255, 110, 130), (104, 214, 255), (140, 236, 150), (206, 146, 255)];
            for (px, py, kind) in a.spread(76, (5.0 * t, 24.0 * t), 6.0) {
                let (r, g, b) = colors[(kind * 55.0) as usize % 5];
                let (sin, cos) = (kind * 6.3 + t * (1.0 + kind)).sin_cos();
                let points = [(-2.6, -1.2), (2.6, -1.2), (2.6, 1.2), (-2.6, 1.2)].map(|(u, v)| (px + u * cos - v * sin, py + u * sin + v * cos));
                c.fill_polygon(&points, argb(140, r, g, b));
            }
        }
        Decor::Camo => {
            let colors = [(38, 44, 28), (96, 98, 58), (74, 60, 40)];
            for (i, (px, py, kind)) in a.spread(44, (0.0, 0.0), 34.0).enumerate() {
                let (r, g, b) = colors[(kind * 30.0) as usize % 3];
                let size = 11.0 + kind * 15.0;
                let edge = |k: i32| size * (0.72 + 0.28 * ((k as f32 * 2.3 + kind * 40.0).sin() * (k as f32 * 1.1 + i as f32 * 0.0).cos()));
                let blob: Vec<_> = (0..12).map(|k| (k, (k as f32 / 12.0 * TAU).sin_cos())).map(|(k, (sin, cos))| (px + cos * edge(k) * 1.5, py + sin * edge(k) * 0.8)).collect();
                c.fill_polygon(&blob, argb(150, r, g, b));
            }
        }
    }
}

/// Waves along the bottom: height, length, shift and colour of each.
fn hills(c: &mut Canvas, a: Area, layers: &[(f32, f32, f32, u32)], swing: f32, t: f32) {
    // Higher on a page than on the pill, but never much of it.
    let size = a.size(2.6);
    for (up, long, shift, color) in layers {
        let mut points = vec![(a.x - 2.0, a.bottom() + 1.0)];
        let mut px = a.x - 2.0;
        while px < a.x + a.w + 6.0 {
            let wave = ((px - a.middle()) / long * TAU / size.max(1.0) + shift + t * (20.0 / long)).sin();
            points.push((px, a.bottom() - (up + wave * up * swing) * size * 0.7));
            px += 4.0;
        }
        points.push((a.x + a.w + 6.0, a.bottom() + 1.0));
        c.fill_polygon(&points, *color);
    }
}

/// Lines at the same distances from the middle on every size.
fn lines(c: &mut Canvas, a: Area, step: f32, thick: f32, color: u32) {
    let mut px = a.middle() - ((a.w / 2.0 / step).floor()) * step;
    while px < a.x + a.w {
        c.fill_rect(px, a.y, thick, a.h, color);
        px += step;
    }
    let mut py = a.y + step / 2.0;
    while py < a.bottom() {
        c.fill_rect(a.x, py, a.w, thick, color);
        py += step;
    }
}

fn turned(points: &[(f32, f32)], x: f32, y: f32, s: f32, turn: f32) -> Vec<(f32, f32)> {
    let (sin, cos) = turn.sin_cos();
    points.iter().map(|(a, b)| (x + (a * cos - b * sin) * s, y + (a * sin + b * cos) * s)).collect()
}

fn petal(c: &mut Canvas, x: f32, y: f32, s: f32, turn: f32, color: u32) {
    let points = [(-1.0, 0.0), (-0.55, 0.5), (0.1, 0.62), (0.75, 0.38), (1.0, 0.0), (0.75, -0.38), (0.1, -0.62), (-0.55, -0.5)];
    c.fill_polygon(&turned(&points, x, y, s, turn), color);
}

fn leaf(c: &mut Canvas, x: f32, y: f32, s: f32, turn: f32, color: u32) {
    let points = [(-1.0, 0.0), (-0.5, 0.42), (0.1, 0.5), (0.6, 0.28), (1.0, 0.0), (0.6, -0.28), (0.1, -0.5), (-0.5, -0.42)];
    c.fill_polygon(&turned(&points, x, y, s, turn), color);
    c.stroke_polyline(&turned(&[(-1.5, 0.0), (0.7, 0.0)], x, y, s, turn), 0.6, color);
}

fn heart(c: &mut Canvas, x: f32, y: f32, s: f32, turn: f32, color: u32) {
    let points: Vec<_> = (0..16)
        .map(|i| i as f32 / 16.0 * TAU)
        .map(|a| (a.sin().powi(3), -(13.0 * a.cos() - 5.0 * (2.0 * a).cos() - 2.0 * (3.0 * a).cos() - (4.0 * a).cos()) / 16.0))
        .collect();
    c.fill_polygon(&turned(&points, x, y, s, turn), color);
}

fn paw(c: &mut Canvas, x: f32, y: f32, s: f32, color: u32) {
    c.fill_round(x - s * 0.42, y, s * 0.84, s * 0.62, s * 0.30, color);
    for (dx, dy) in [(-0.52, -0.02), (-0.19, -0.26), (0.19, -0.26), (0.52, -0.02)] {
        c.fill_circle(x + s * dx, y + s * dy, s * 0.17, color);
    }
}

/// A cloud with its middle here, 28 wide at `k` 1. Its parts cover each other, so
/// the colour has to be solid.
pub fn cloud(c: &mut Canvas, x: f32, y: f32, k: f32, color: u32) {
    c.fill_circle(x - 7.5 * k, y + 1.5 * k, 6.0 * k, color);
    c.fill_circle(x - 0.5 * k, y - 3.5 * k, 8.0 * k, color);
    c.fill_circle(x + 8.0 * k, y + 1.0 * k, 6.5 * k, color);
    c.fill_round(x - 13.5 * k, y - 0.5 * k, 28.0 * k, 8.0 * k, 4.0 * k, color);
}

/// The moon: a circle without the part that a smaller one covers.
pub fn crescent(c: &mut Canvas, x: f32, y: f32, r: f32, color: u32) {
    const STEPS: i32 = 18;
    let (dx, dy, small) = (0.44 * r, -0.30 * r, 0.80 * r);
    let away = (dx * dx + dy * dy).sqrt();
    let to = dy.atan2(dx);
    // Seen from both middles, the circles meet this far from the line between them.
    let outer = ((away * away + r * r - small * small) / (2.0 * away * r)).acos();
    let inner = ((away * away + small * small - r * r) / (2.0 * away * small)).acos();
    let mut points = Vec::with_capacity(2 * STEPS as usize + 2);
    for i in 0..=STEPS {
        let (sin, cos) = (to + outer + (TAU - 2.0 * outer) * i as f32 / STEPS as f32).sin_cos();
        points.push((x + cos * r, y + sin * r));
    }
    for i in 0..=STEPS {
        let (sin, cos) = (to + PI + inner - 2.0 * inner * i as f32 / STEPS as f32).sin_cos();
        points.push((x + dx + cos * small, y + dy + sin * small));
    }
    c.fill_polygon(&points, color);
}

/// The ears of the cat stand on the top edge.
pub fn draw_ears(c: &mut Canvas, look: &Look, x: f32, y: f32, w: f32, size: f32) {
    if look.decor != Decor::Cat || w < 40.0 * size {
        return;
    }
    let inset = (w * 0.13).clamp(14.0 * size, 34.0 * size);
    for (at, lean) in [(x + inset, -1.2 * size), (x + w - inset, 1.2 * size)] {
        let ear = |s: f32, drop: f32| {
            [(at - 7.5 * size * s, y + 1.0 * size), (at + lean, y - (7.6 - drop) * size), (at + 7.5 * size * s, y + 1.0 * size)]
        };
        c.fill_triangle(ear(1.0, 0.0), argb(255, 63, 63, 68));
        c.fill_triangle(ear(0.5, 2.6), argb(255, 232, 150, 170));
    }
}
