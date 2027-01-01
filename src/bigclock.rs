// The clock of the resting screen and of the desktop: tall digits of glass. No font has
// them, so each one is a line, and the glass is worked out from the shape of these lines.

use crate::gfx::GdiTarget;
use crate::text::Fonts;
use crate::util::rgb;

type P = (f32, f32);

/// The glass, as it suits what is behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Glass {
    /// Dark glass, because the ground is bright.
    pub dark: bool,
    pub tint: u32,
    /// How clear it is, from 0 to 1. Half of it is the glass that the island chose by itself.
    pub clear: f32,
}

/// The middle of the lines of a digit, how thick they are, and what is between two.
const W: f32 = 54.0;
const H: f32 = 174.0;
const PEN: f32 = 16.0;
const GAP: f32 = 15.0;
/// From the top of a digit to its end.
pub const TALL: f32 = H + PEN;
/// Half the width: the round ends of a digit.
const R: f32 = W / 2.0;
/// Room for the shadow around them.
const AROUND: f32 = 26.0;

/// A part of a circle. Nothing is to the right, 90 is below.
fn bow(line: &mut Vec<P>, x: f32, y: f32, from: f32, to: f32) {
    line.extend((0..=20).map(|i| {
        let (sin, cos) = (from + (to - from) * i as f32 / 20.0).to_radians().sin_cos();
        (x + cos * R, y + sin * R)
    }));
}

fn curve(line: &mut Vec<P>, a: P, b: P, to: P) {
    let from = line[line.len() - 1];
    line.extend((1..=20).map(|i| {
        let t = i as f32 / 20.0;
        let u = 1.0 - t;
        let along = |from: f32, a: f32, b: f32, to: f32| u * u * u * from + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * to;
        (along(from.0, a.0, b.0, to.0), along(from.1, a.1, b.1, to.1))
    }));
}

/// The lines of a digit, and how wide it is.
fn lines_of(digit: char) -> (Vec<Vec<P>>, f32) {
    let ring = |top: f32, bottom: f32| {
        let mut line = Vec::new();
        bow(&mut line, R, top + R, 180.0, 360.0);
        bow(&mut line, R, bottom - R, 0.0, 180.0);
        line.push((0.0, top + R));
        line
    };
    // The end of an open bow goes on for a little.
    const TAIL: f32 = R + 6.0;
    let mut line = Vec::new();
    match digit {
        '0' => line = ring(0.0, H),
        '1' => return (vec![vec![(0.0, 25.0), (25.0, 0.0), (25.0, H)]], 25.0),
        '2' => {
            line.push((0.0, TAIL));
            bow(&mut line, R, R, 180.0, 360.0);
            line.push((W, 46.0));
            curve(&mut line, (W, 92.0), (3.0, 116.0), (0.0, H));
            line.push((W, H));
        }
        '3' => {
            const MIDDLE: f32 = 80.0;
            line.push((0.0, TAIL));
            bow(&mut line, R, R, 180.0, 360.0);
            bow(&mut line, R, MIDDLE - R, 0.0, 90.0);
            line.push((R - 8.0, MIDDLE));
            let mut lower = vec![(R - 8.0, MIDDLE)];
            bow(&mut lower, R, MIDDLE + R, 270.0, 360.0);
            bow(&mut lower, R, H - R, 0.0, 180.0);
            lower.push((0.0, H - TAIL));
            return (vec![line, lower], W);
        }
        '4' => line = vec![(41.0, H), (41.0, 0.0), (0.0, 122.0), (W + 1.0, 122.0)],
        '5' => {
            line = vec![(W - 4.0, 0.0), (4.0, 0.0)];
            bow(&mut line, R, 66.0 + R, 200.0, 360.0);
            bow(&mut line, R, H - R, 0.0, 180.0);
            line.push((0.0, H - TAIL));
        }
        '6' | '9' => {
            line.push((W, TAIL));
            bow(&mut line, R, R, 360.0, 180.0);
            bow(&mut line, R, H - R, 180.0, 0.0);
            bow(&mut line, R, 72.0 + R, 360.0, 180.0);
            if digit == '9' {
                line.iter_mut().for_each(|p| *p = (W - p.0, H - p.1));
            }
        }
        '7' => {
            line = vec![(0.0, 0.0), (W, 0.0)];
            curve(&mut line, (W - 6.0, 58.0), (20.0, 104.0), (16.0, H));
        }
        '8' => return (vec![ring(0.0, 80.0), ring(80.0, H)], W),
        // A line that is nearly nothing is a round dot.
        ':' => return ([0.32, 0.68].map(|y| vec![(0.0, H * y), (0.0, H * y + 0.1)]).into(), 0.0),
        _ => return (Vec::new(), 0.0),
    }
    (vec![line], W)
}

/// Each value becomes the mean of those around it, twice in both directions.
pub fn soften(values: &mut Vec<f32>, w: usize, h: usize, far: usize) {
    let mut other = vec![0.0; values.len()];
    for _ in 0..2 {
        for (count, long, step, next) in [(h, w, 1, w), (w, h, w, 1)] {
            for start in (0..count).map(|i| i * next) {
                let at = |i: usize| start + i * step;
                let mut sum: f32 = (0..far.min(long)).map(|i| values[at(i)]).sum();
                for i in 0..long {
                    if i + far < long {
                        sum += values[at(i + far)];
                    }
                    if i > far {
                        sum -= values[at(i - far - 1)];
                    }
                    other[at(i)] = sum / (far * 2 + 1) as f32;
                }
            }
            std::mem::swap(values, &mut other);
        }
    }
}

/// `middle` and `top` are where the digits are, measured before `scale`. What is in
/// the picture already is seen through them. If it is not there but lies behind the
/// window, it comes as `behind`, as large as the picture, and only the glass is drawn.
#[allow(clippy::too_many_arguments)]
pub fn draw(target: &mut GdiTarget, fonts: *mut Fonts, text: &str, middle: f32, top: f32, scale: f32, behind: Option<&[u32]>, glass: Glass) -> Option<()> {
    let digits: Vec<_> = text.chars().map(lines_of).collect();
    let wide = digits.iter().map(|(_, w)| w + PEN + GAP).sum::<f32>() - GAP;
    let left = ((middle - wide / 2.0 - AROUND) * scale) as i32;
    let above = ((top - AROUND) * scale) as i32;
    let (w, h) = (((wide + AROUND * 2.0) * scale) as i32, ((H + PEN + AROUND * 2.0) * scale) as i32);
    if left < 0 || above < 0 || left + w > target.max_w || above + h > target.max_h {
        return None;
    }

    let mut mask = GdiTarget::new(w, h)?;
    mask.clear(w, h);
    mask.set_transform(scale, 0.0, 0.0);
    let mut c = mask.canvas(fonts, 0.0);
    let mut x = AROUND + PEN / 2.0;
    for (lines, w) in &digits {
        for line in lines {
            let line: Vec<P> = line.iter().map(|p| (x + p.0, AROUND + PEN / 2.0 + p.1)).collect();
            c.stroke_polyline(&line, PEN, rgb(255, 255, 255));
        }
        x += w + PEN + GAP;
    }
    drop(c);

    let (w, h) = (w as usize, h as usize);
    let shape: Vec<f32> = unsafe { std::slice::from_raw_parts(mask.bits as *const u32, w * h) }.iter().map(|p| (p >> 24) as f32 / 255.0).collect();
    // How high the glass is: only its edges are lower. And the shadow around it.
    let mut high = shape.clone();
    soften(&mut high, w, h, (PEN * scale * 0.09).max(1.0) as usize);
    let mut shadow = high.clone();
    soften(&mut shadow, w, h, (PEN * scale * 0.3).max(1.0) as usize);

    let row = |y: usize| unsafe { target.bits.cast::<u32>().add((above as usize + y) * target.max_w as usize + left as usize) };
    let back: Vec<u32> = match behind {
        Some(all) => all.chunks(target.max_w as usize).skip(above as usize).take(h).flat_map(|line| &line[left as usize..][..w]).copied().collect(),
        None => (0..h).flat_map(|y| unsafe { std::slice::from_raw_parts(row(y), w) }.to_vec()).collect(),
    };
    let falls = (3.0 * scale) as usize;
    let clear = glass.clear.clamp(0.0, 1.0);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let at = y * w + x;
            let dark = if y > falls { shadow[at - falls * w] * 0.4 } else { 0.0 };
            let part = shape[at];
            if part == 0.0 && dark < 0.004 {
                continue;
            }
            // Which way the glass rises here, 1 at a steep edge.
            let steep = PEN * scale * 0.3;
            let (dx, dy) = ((high[at + 1] - high[at - 1]) * steep, (high[at + w] - high[at - w]) * steep);
            // The edges bend what is behind, as a lens does.
            let bent = |from: usize, by: f32, most: usize| (from as f32 - by * PEN * scale * 0.5).clamp(0.0, (most - 1) as f32) as usize;
            let seen = back[bent(y, dy, h) * w + bent(x, dx, w)];
            // The light comes from above on the left, and some of it from the other side.
            let light = dx * 0.5 + dy * 0.86;
            let shine = if light > 0.0 { light * 0.62 } else { light * -0.3 };
            let low = y as f32 / h as f32;
            // Light glass takes its tint everywhere, and white only where the light falls.
            // The clearer it is, the less of the tint it keeps and the more of what is
            // behind comes through.
            let tinted = if glass.dark { 0.0 } else { ((0.66 - 0.16 * low) + (0.5 - clear) * 1.0).clamp(0.04, 0.97) };
            let white = if glass.dark { (shine * 0.55).clamp(0.0, 0.7) } else { (shine / (1.0 - tinted)).min(0.92) };
            let mix = |shift: u32| {
                let of = |p: u32| (p >> shift & 255) as f32;
                // Dark glass lets its own colour through the most.
                let clear = if glass.dark {
                    (0.37 + 0.21 * of(glass.tint) / 255.0 + 0.14 * low + (clear - 0.5) * 0.8).clamp(0.08, 0.9)
                } else {
                    1.0
                };
                let through = of(seen) * clear;
                let through = through + (of(glass.tint) - through) * tinted;
                let glass = through + (255.0 - through) * white;
                let ground = if behind.is_some() { 0.0 } else { of(back[at]) * (1.0 - dark) };
                ((ground + (glass - ground) * part + 0.5) as u32) << shift
            };
            let solid = if behind.is_some() { part + dark * (1.0 - part) } else { 1.0 };
            unsafe { *row(y).add(x) = ((solid * 255.0 + 0.5) as u32) << 24 | mix(16) | mix(8) | mix(0) };
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_digit_stays_in_its_place() {
        for digit in "0123456789:".chars() {
            let (lines, wide) = lines_of(digit);
            assert!(!lines.is_empty());
            for (x, y) in lines.into_iter().flatten() {
                assert!((-0.1..=wide + 1.1).contains(&x) && (-0.1..=H + 0.1).contains(&y), "{digit} {x} {y}");
            }
        }
        assert!(lines_of('a').0.is_empty());
    }

    #[test]
    fn it_can_be_read_on_every_picture() {
        crate::gfx::start_for_tests();
        let mut fonts = Fonts::new();
        let light = Glass { dark: false, tint: 0xFFFF_FFFF, clear: 0.5 };
        for ground in [0u32, 60, 120, 191] {
            let mut target = GdiTarget::new(700, 300).unwrap();
            let pixels = unsafe { std::slice::from_raw_parts_mut(target.bits as *mut u32, 700 * 300) };
            pixels.fill(0xFF00_0000 | ground * 0x0001_0101);
            assert!(draw(&mut target, &mut fonts, "08:35", 350.0, 50.0, 1.0, None, light).is_some());
            // Only the glass, laid on the same ground, looks the same.
            let behind = vec![0xFF00_0000 | ground * 0x0001_0101; 700 * 300];
            let mut alone = GdiTarget::new(700, 300).unwrap();
            alone.clear(700, 300);
            assert!(draw(&mut alone, &mut fonts, "08:35", 350.0, 50.0, 1.0, Some(&behind), light).is_some());
            let glass = unsafe { std::slice::from_raw_parts(alone.bits as *const u32, 700 * 300) };
            for (whole, glass) in pixels.iter().zip(glass) {
                let laid = (glass & 255) as i32 + (ground * (255 - (glass >> 24)) + 127) as i32 / 255;
                assert!((laid - (whole & 255) as i32).abs() <= 2 && (glass & 255) <= glass >> 24);
            }
            let line = &pixels[150 * 700..151 * 700];
            let (most, least) = (line.iter().map(|p| p & 255).max().unwrap(), line.iter().map(|p| p & 255).min().unwrap());
            assert!(most > ground + 45 && most - least > 60, "{ground}: {least} to {most}");
            assert_eq!((line[0], line[699]), (pixels[0], pixels[0]));
        }
        // On a screen that is too small there is no place for it.
        assert!(draw(&mut GdiTarget::new(200, 100).unwrap(), &mut fonts, "08:35", 100.0, 20.0, 1.0, None, light).is_none());
        // On white it is dark, and blue glass takes most of the red away.
        let mut target = GdiTarget::new(700, 300).unwrap();
        let pixels = unsafe { std::slice::from_raw_parts_mut(target.bits as *mut u32, 700 * 300) };
        pixels.fill(0xFFFF_FFFF);
        assert!(draw(&mut target, &mut fonts, "08:35", 350.0, 50.0, 1.0, None, Glass { dark: true, tint: rgb(0, 136, 255), clear: 0.5 }).is_some());
        assert!(pixels[150 * 700..151 * 700].iter().map(|p| p >> 16 & 255).min().unwrap() < 130);
        assert!(pixels.iter().all(|p| p >> 16 & 255 <= p & 255), "no part runs over into the next");
    }

    #[test]
    fn clearer_glass_shows_more_of_what_is_behind() {
        crate::gfx::start_for_tests();
        let mut fonts = Fonts::new();
        let mut mean = |clear: f32| {
            let mut target = GdiTarget::new(700, 300).unwrap();
            target.clear(700, 300);
            let behind = vec![0xFF80_8080u32; 700 * 300];
            let glass = Glass { dark: false, tint: 0xFFFF_FFFF, clear };
            assert!(draw(&mut target, &mut fonts, "08:35", 350.0, 50.0, 1.0, Some(&behind), glass).is_some());
            let pixels = unsafe { std::slice::from_raw_parts(target.bits as *const u32, 700 * 300) };
            let solid: Vec<u32> = pixels.iter().filter(|p| **p >> 24 > 250).map(|p| p & 255).collect();
            solid.iter().sum::<u32>() as f32 / solid.len().max(1) as f32
        };
        // Thick glass keeps more of its white, so it is brighter on the same grey ground.
        let (thick, thin) = (mean(0.1), mean(0.9));
        assert!(thick > thin + 20.0, "{thick} {thin}");
    }

    #[test]
    fn soften_keeps_the_sum() {
        let mut values = vec![0.0; 400];
        values[210] = 1.0;
        soften(&mut values, 20, 20, 2);
        assert!((values.iter().sum::<f32>() - 1.0).abs() < 0.001 && values[210] > values[209] && (values[209] - values[211]).abs() < 0.0001);
    }
}
