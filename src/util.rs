// Small helpers shared by the native Nimbus Island modules.



/// Console messages for development builds. Writing to a console or a file can
/// take many milliseconds, so release builds never do it on the UI thread.
#[macro_export]
macro_rules! debug_log {
    ($($arg:tt)*) => {
        if cfg!(debug_assertions) {
            eprintln!($($arg)*);
        }
    };
}

pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    argb(255, r, g, b)
}

/// Multiply the alpha channel of a colour by `f` (0..=1).
pub fn fade(color: u32, f: f32) -> u32 {
    let a = (color >> 24) as f32 * f.clamp(0.0, 1.0);
    ((a.round() as u32) << 24) | (color & 0x00FF_FFFF)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Smooth exponential approach that is independent of frame timing.
pub fn approach(current: f32, target: f32, dt: f32, speed: f32) -> f32 {
    let k = 1.0 - (-dt * speed).exp();
    current + (target - current) * k
}

/// One step of a damped spring: returns the new position and speed. It is
/// solved exactly, so it stays stable at any frame time. `damping` below 1
/// overshoots a little, 1 does not.
pub fn spring(x: f32, v: f32, target: f32, dt: f32, freq: f32, damping: f32) -> (f32, f32) {
    let d = x - target;
    if damping >= 1.0 {
        let j = v + freq * d;
        let e = (-freq * dt).exp();
        return (target + (d + j * dt) * e, (v - freq * j * dt) * e);
    }
    let w = freq * (1.0 - damping * damping).sqrt();
    let a = damping * freq;
    let b = (v + a * d) / w;
    let e = (-a * dt).exp();
    let (sin, cos) = (w * dt).sin_cos();
    (target + (d * cos + b * sin) * e, (v * cos - (a * b + d * w) * sin) * e)
}

pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

pub fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, s)
    } else {
        format!("{}:{:02}", m, s)
    }
}

pub fn format_countdown(ms: u128) -> String {
    let total = ((ms + 999) / 1000).max(0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// A text without its last letter or its last word.
pub fn shortened(text: &str, word: bool) -> String {
    if word {
        let end = text.trim_end().rfind(' ').map_or(0, |space| space + 1);
        return text[..end].to_string();
    }
    let mut text = text.to_string();
    text.pop();
    text
}

pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}


// ---------------------------------------------------------------------------
// Calendar helpers (civil date, Sunday = 0)
// ---------------------------------------------------------------------------

pub fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Weekday for a Gregorian date, Sunday = 0 (Sakamoto's algorithm).
pub fn weekday(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut yy = y;
    if m < 3 {
        yy -= 1;
    }
    let w = (yy + yy / 4 - yy / 100 + yy / 400 + T[(m.max(1) - 1) as usize] + d as i32).rem_euclid(7);
    w as u32
}

pub fn add_days(y: i32, m: u32, d: u32, delta: i32) -> (i32, u32, u32) {
    // Convert to a day count using a simple loop-free civil algorithm.
    let (mut yy, mut mm, mut dd) = (y, m as i32, d as i32 + delta);
    loop {
        let dim = days_in_month(yy, mm as u32) as i32;
        if dd > dim {
            dd -= dim;
            mm += 1;
            if mm > 12 {
                mm = 1;
                yy += 1;
            }
        } else if dd < 1 {
            mm -= 1;
            if mm < 1 {
                mm = 12;
                yy -= 1;
            }
            dd += days_in_month(yy, mm as u32) as i32;
        } else {
            break;
        }
    }
    (yy, mm as u32, dd as u32)
}

pub fn shift_month(y: i32, m: u32, delta: i32) -> (i32, u32) {
    let idx = (m as i32 - 1) + delta;
    let ny = y + idx.div_euclid(12);
    let nm = idx.rem_euclid(12) as u32 + 1;
    (ny, nm)
}

pub fn iso_week_number(y: i32, m: u32, d: u32) -> u32 {
    // ISO 8601 week number: the week of the Thursday of this week.
    let wd = weekday(y, m, d); // Sunday = 0
    let iso_wd = if wd == 0 { 7 } else { wd as i32 }; // Monday = 1 .. Sunday = 7
    let (ty, tm, td) = add_days(y, m, d, 4 - iso_wd);
    // Day of year for the Thursday.
    let mut doy: i32 = td as i32;
    for mm in 1..tm {
        doy += days_in_month(ty, mm) as i32;
    }
    ((doy - 1) / 7 + 1) as u32
}

pub fn month_name(m: u32) -> &'static str {
    match m {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    }
}

pub fn weekday_name(wd: u32) -> &'static str {
    match wd {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        _ => "Saturday",
    }
}

/// The first three letters.
pub fn short(name: &str) -> &str {
    &name[..3]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a spring from 0 to 100 and returns the peak and the time to settle.
    fn run(dt: f32, freq: f32, damping: f32) -> (f32, f32) {
        let (mut x, mut v, mut peak, mut t) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        while (x - 100.0).abs() > 0.2 || v.abs() > 8.0 {
            (x, v) = spring(x, v, 100.0, dt, freq, damping);
            peak = peak.max(x);
            t += dt;
            assert!(t < 3.0, "does not settle");
        }
        (peak, t)
    }

    #[test]
    fn springs_settle_the_same_at_any_frame_rate() {
        for (freq, damping) in [(20.0, 0.86), (32.0, 1.0), (44.0, 0.86), (62.0, 1.0)] {
            let (peak, fast) = run(1.0 / 240.0, freq, damping);
            let (_, slow) = run(1.0 / 30.0, freq, damping);
            assert!(peak < 102.0 && (fast - slow).abs() < 0.05, "{peak} {fast} {slow}");
            assert!(fast < 0.45);
        }
        assert!(run(0.008, 32.0, 1.0).0 <= 100.001, "folding must not overshoot");
    }
}
