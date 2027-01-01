// "hello" in handwriting, written whenever the computer was switched on and once when a
// new version runs for the first time. It is one line without a break, so it is enough
// to know how much of it is written already.

use crate::gfx::Canvas;
use crate::util::smoothstep;

/// Size of the island while it writes.
pub const WIDTH: f32 = 190.0;
pub const HEIGHT: f32 = 78.0;
/// Seconds after which the word is complete.
pub const WRITTEN: f32 = 2.9;
/// The hand begins almost at once, so the word is there with the island.
const BEGINS: f32 = 0.08;

/// Height of an "l", and how far it leans to the right.
const TALL: f32 = 100.0;
const LEANS: f32 = 0.16;
const PEN: f32 = 7.4;
/// The letters are drawn a little narrower than they are shown.
const WIDE: f32 = 1.2;

type P = (f32, f32);
const START: P = (-10.0, 3.0);
/// Curves from one point to the next one, upwards from the line on which the word stands.
const CURVES: [[P; 3]; 23] = [
    // h
    [(16.0, 16.0), (39.0, 54.0), (39.0, 84.0)],
    [(39.0, 96.0), (34.0, 100.0), (29.0, 100.0)],
    [(19.0, 100.0), (17.0, 84.0), (16.0, 62.0)],
    [(15.0, 42.0), (14.0, 20.0), (13.0, 0.0)],
    [(15.0, 22.0), (24.0, 42.0), (37.0, 42.0)],
    [(49.0, 42.0), (49.0, 30.0), (48.0, 20.0)],
    [(47.0, 8.0), (50.0, 0.0), (60.0, 0.0)],
    // e
    [(77.0, 0.0), (101.0, 15.0), (101.0, 31.0)],
    [(101.0, 38.0), (96.0, 42.0), (90.0, 42.0)],
    [(80.0, 42.0), (73.0, 32.0), (73.0, 21.0)],
    [(73.0, 8.0), (81.0, 0.0), (93.0, 0.0)],
    // l
    [(112.0, 0.0), (136.0, 50.0), (136.0, 84.0)],
    [(136.0, 95.0), (132.0, 100.0), (127.0, 100.0)],
    [(114.0, 100.0), (111.0, 52.0), (111.0, 24.0)],
    [(111.0, 8.0), (116.0, 0.0), (126.0, 0.0)],
    // l
    [(145.0, 0.0), (169.0, 50.0), (169.0, 84.0)],
    [(169.0, 95.0), (165.0, 100.0), (160.0, 100.0)],
    [(147.0, 100.0), (144.0, 52.0), (144.0, 24.0)],
    [(144.0, 8.0), (149.0, 0.0), (158.0, 0.0)],
    // o
    [(172.0, 0.0), (178.0, 42.0), (203.0, 42.0)],
    [(214.0, 42.0), (222.0, 33.0), (222.0, 21.0)],
    [(222.0, 8.0), (213.0, 0.0), (202.0, 0.0)],
    [(182.0, 0.0), (176.0, 40.0), (203.0, 42.0)],
];
/// The last flick begins where the "o" is closed.
const FLICK: [P; 3] = [(212.0, 34.0), (226.0, 32.0), (240.0, 39.0)];
const PIECES: usize = 18;

/// The whole word as short lines, each point with its way from the beginning.
fn line() -> Vec<(P, f32)> {
    let (mut from, mut way) = (START, 0.0);
    let mut points = vec![(from, 0.0)];
    for [a, b, to] in CURVES.into_iter().chain([FLICK]) {
        for i in 1..=PIECES {
            let t = i as f32 / PIECES as f32;
            let u = 1.0 - t;
            let along = |from: f32, a: f32, b: f32, to: f32| u * u * u * from + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * to;
            let p = (along(from.0, a.0, b.0, to.0), along(from.1, a.1, b.1, to.1));
            let last = points[points.len() - 1].0;
            way += (p.0 - last.0).hypot(p.1 - last.1);
            points.push((p, way));
        }
        from = to;
    }
    points
}

/// What is written after `part` of the way.
fn written(part: f32) -> Vec<P> {
    let line = line();
    let way = line[line.len() - 1].1 * part;
    let done = line.partition_point(|(_, at)| *at <= way);
    let mut points: Vec<P> = line[..done].iter().map(|(p, _)| *p).collect();
    if let Some(&(to, at)) = line.get(done) {
        let (from, begun) = line[done - 1];
        let t = (way - begun) / (at - begun);
        points.push((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
    }
    points
}

/// `cx`, `cy` is the middle of the word, `age` how many seconds it is there.
pub fn draw(c: &mut Canvas, color: u32, cx: f32, cy: f32, age: f32) {
    let k = (HEIGHT - 34.0) / TALL;
    let middle = ((START.0 + FLICK[2].0) * WIDE + FLICK[2].1 * LEANS) / 2.0;
    let part = smoothstep((age - BEGINS) / (WRITTEN - BEGINS));
    let points: Vec<P> = written(part).into_iter().map(|(x, y)| (cx + (x * WIDE + y * LEANS - middle) * k, cy + (TALL / 2.0 - y) * k)).collect();
    if part > 0.0 {
        c.stroke_polyline(&points, PEN * k, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_written_from_left_to_right_without_a_jump() {
        assert_eq!(written(0.0).last(), Some(&START));
        assert_eq!(written(1.0).last(), Some(&FLICK[2]));
        let half = written(0.5);
        assert!(half.len() > 50 && half.last().unwrap().0 < 160.0);
        assert!(line().windows(2).all(|two| two[1].1 >= two[0].1 && two[1].1 - two[0].1 < 12.0));
    }
}
