// Copy the text in any picture or film on the screen. Alt+T freezes the screen and
// darkens it; the user marks a part of it with the mouse, and the text of Windows
// reads what is inside and puts it on the clipboard.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{BitBlt, GetDC, ReleaseDC, SRCCOPY};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetSystemMetrics, LoadCursorW, SetCursor, SetForegroundWindow, ShowWindow, IDC_CROSS,
    SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WINDOW_EX_STYLE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR,
};

use crate::app::{App, Panel};
use crate::control::{own_window, show_picture};
use crate::gfx::GdiTarget;
use crate::settings::Key;
use crate::system;
use crate::widgets::icon;

/// What the worker thread has read, or why it could not. Taken by the island.
static READ: OnceLock<Mutex<Option<Result<String, String>>>> = OnceLock::new();

fn read() -> &'static Mutex<Option<Result<String, String>>> {
    READ.get_or_init(|| Mutex::new(None))
}

fn taken() -> Option<Result<String, String>> {
    read().lock().ok()?.take()
}

/// The screen as it was when the key was pressed, and what is marked on it.
pub struct Snip {
    pub hwnd: HWND,
    pub size: (i32, i32),
    target: GdiTarget,
    /// The whole screen, with the alpha byte filled in.
    frozen: Vec<u32>,
    start: Option<(i32, i32)>,
    at: Option<(i32, i32)>,
}

impl Snip {
    fn new() -> Option<Box<Snip>> {
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        if w < 8 || h < 8 {
            return None;
        }
        let mut target = GdiTarget::new(w, h)?;
        target.clear(w, h);
        unsafe {
            let screen = GetDC(None);
            let done = BitBlt(target.hdc, 0, 0, w, h, Some(screen), 0, 0, SRCCOPY);
            ReleaseDC(None, screen);
            done.ok()?;
        }
        let bits = unsafe { std::slice::from_raw_parts(target.bits as *const u32, (w * h) as usize) };
        let frozen: Vec<u32> = bits.iter().map(|pixel| pixel | 0xFF00_0000).collect();
        let hwnd = own_window(w!("NimbusSnip"), snip_proc, WINDOW_EX_STYLE(0), (0, 0, w, h))?;
        let mut snip = Box::new(Snip { hwnd, size: (w, h), target, frozen, start: None, at: None });
        snip.paint();
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        let _ = unsafe { SetForegroundWindow(hwnd) };
        Some(snip)
    }

    /// The marked part: left, top, right and bottom, in pixels of the screen.
    fn marked(&self) -> Option<(i32, i32, i32, i32)> {
        let (ax, ay) = self.start?;
        let (bx, by) = self.at?;
        let (l, r) = (ax.min(bx), ax.max(bx));
        let (t, b) = (ay.min(by), ay.max(by));
        (r - l >= 8 && b - t >= 8).then_some((l, t, r, b))
    }

    /// The screen with a dark veil on it, and the marked part bright as it was.
    fn paint(&mut self) {
        let (w, h) = self.size;
        let rect = self.start.zip(self.at).map(|((ax, ay), (bx, by))| (ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)));
        let out = unsafe { std::slice::from_raw_parts_mut(self.target.bits as *mut u32, (w * h) as usize) };
        for (i, pixel) in out.iter_mut().enumerate() {
            let (x, y) = ((i as i32) % w, (i as i32) / w);
            let lit = rect.is_some_and(|(l, t, r, b)| x >= l && x <= r && y >= t && y <= b);
            let edge = rect.is_some_and(|(l, t, r, b)| x >= l - 2 && x <= r + 2 && y >= t - 2 && y <= b + 2 && !lit);
            let source = self.frozen[i];
            *pixel = if edge {
                0xFFFF_FFFF
            } else if lit {
                source
            } else {
                // Solid, or the bright screen below would shine through.
                let dim = |c: u32| c * 4 / 10;
                0xFF00_0000 | dim((source >> 16) & 255) << 16 | dim((source >> 8) & 255) << 8 | dim(source & 255)
            };
        }
        show_picture(self.hwnd, &self.target, w, h, 255);
    }
}

impl App {
    /// Ask Windows for the key, or give it back. A game in front keeps all of its own.
    pub fn update_copy_key(&mut self, game: bool) {
        let key = if game || !self.settings.copy_text { Key::default() } else { Key::COPY };
        if key != self.copy_key {
            (self.copy_key, self.copy_free) = (key, system::listen_for_voice(self.hwnd, system::COPY_TEXT_ID, key));
        }
    }

    /// The program that had the key may be gone.
    pub fn retry_copy_key(&mut self) {
        if !self.copy_free {
            self.copy_free = system::listen_for_voice(self.hwnd, system::COPY_TEXT_ID, self.copy_key);
        }
    }

    /// The key was pressed: mark a part of the screen, or let go of it.
    pub fn start_snip(&mut self) {
        if self.snip.is_some() {
            self.cancel_snip();
            return;
        }
        if !self.settings.copy_text {
            return;
        }
        match Snip::new() {
            Some(snip) => self.snip = Some(snip),
            None => {
                let l = self.settings.language;
                self.say_snip(Instant::now(), l.t("Copy text", "نسخ الكلام"), l.t("The screen could not be copied", "لم أستطع نسخ الشاشة"));
            }
        }
    }

    /// Let go of the marking, and nothing is read.
    pub fn cancel_snip(&mut self) {
        if let Some(snip) = self.snip.take() {
            let _ = unsafe { DestroyWindow(snip.hwnd) };
        }
    }

    fn on_snip_mouse(&mut self, msg: u32, x: i32, y: i32) {
        let Some(snip) = self.snip.as_mut() else { return };
        let inside = (x.clamp(0, snip.size.0 - 1), y.clamp(0, snip.size.1 - 1));
        match msg {
            WM_LBUTTONDOWN => {
                (snip.start, snip.at) = (Some(inside), Some(inside));
                snip.paint();
            }
            WM_MOUSEMOVE => {
                if snip.start.is_some() && snip.at != Some(inside) {
                    snip.at = Some(inside);
                    snip.paint();
                }
            }
            WM_LBUTTONUP => {
                snip.at = Some(inside);
                match snip.marked() {
                    Some(rect) => self.read_snip(rect),
                    None => self.cancel_snip(),
                }
            }
            _ => {}
        }
    }

    /// The part was marked. It is cut from the caught screen and read on a thread of
    /// its own, and the marking goes away.
    fn read_snip(&mut self, (l, t, r, b): (i32, i32, i32, i32)) {
        let Some(snip) = self.snip.take() else { return };
        let _ = unsafe { DestroyWindow(snip.hwnd) };
        let (w, _) = snip.size;
        let (sw, sh) = (r - l, b - t);
        let mut bytes = Vec::with_capacity((sw * sh * 4) as usize);
        for row in t..b {
            for col in l..r {
                bytes.extend_from_slice(&snip.frozen[(row * w + col) as usize].to_le_bytes());
            }
        }
        self.snip_waiting = true;
        std::thread::spawn(move || {
            system::com_init();
            let result = system::read_text(&bytes, sw, sh);
            if let Ok(mut guard) = read().lock() {
                *guard = Some(result);
            }
        });
    }

    /// The text is ready, or the reading failed. It goes to the clipboard, and the
    /// island says what happened.
    pub fn watch_snip(&mut self, now: Instant) {
        if !self.snip_waiting {
            return;
        }
        let Some(result) = taken() else { return };
        self.snip_waiting = false;
        let l = self.settings.language;
        match result {
            Ok(text) if !text.trim().is_empty() => {
                let text = text.trim().to_string();
                let clip = crate::clips::Clip { kind: crate::clips::ClipKind::Text, data: text.clone().into_bytes() };
                crate::clips::write_clipboard(self.hwnd, &clip);
                let line = text.lines().next().unwrap_or("").chars().take(70).collect::<String>();
                self.say_snip(now, l.t("Text copied", "تم نسخ النص"), &line);
            }
            Ok(_) => self.say_snip(now, l.t("No text found", "لم أجد نصًا"), l.t("Mark the part with the text again.", "حدد الجزء الذي فيه الكلام مرة أخرى.")),
            Err(why) => self.say_snip(now, l.t("The text could not be read", "لم أستطع قراءة النص"), &why),
        }
    }

    /// A word from the island about the text of the screen.
    fn say_snip(&mut self, now: Instant, title: &str, body: &str) {
        let l = self.settings.language;
        let notice = system::Notice {
            app: l.t("Nimbus Island", "جزيرة نيمبوس").to_string(),
            app_id: String::new(),
            title: title.to_string(),
            body: body.to_string(),
            icon: None,
        };
        self.pop_up(notice, None, icon::TEXT, Panel::Clips, now);
    }
}

unsafe extern "system" fn snip_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = crate::the_app();
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
    match msg {
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => (*app).on_snip_mouse(msg, x, y),
        WM_RBUTTONDOWN | WM_RBUTTONUP => (*app).cancel_snip(),
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => (*app).cancel_snip(),
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(None, IDC_CROSS).ok());
            return LRESULT(1);
        }
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_of_a_picture_is_read() {
        crate::gfx::start_for_tests();
        system::com_init();
        let mut fonts = crate::text::Fonts::new();
        let (w, h) = (520i32, 120i32);
        let Some(mut target) = GdiTarget::new(w, h) else { return };
        target.clear(w, h);
        let mut c = target.canvas(&mut fonts, 0.0);
        c.fill_rect(0.0, 0.0, w as f32, h as f32, crate::util::rgb(255, 255, 255));
        let ink = crate::util::rgb(0, 0, 0);
        c.text("Nimbus 2026", 20.0, 32.0, 480.0, 60.0, 42.0, 1, ink, crate::gfx::Align::Center);
        drop(c);
        let bytes = unsafe { std::slice::from_raw_parts(target.bits as *const u8, (w * h * 4) as usize) };
        let text = system::read_text(bytes, w, h).expect("the OCR of Windows");
        let small = text.to_lowercase();
        assert!(small.contains("nimbus") && small.contains("2026"), "{text:?}");
    }

    #[test]
    fn the_veil_is_dark_and_the_marked_part_is_not() {
        let Some(target) = GdiTarget::new(40, 40) else { return };
        let mut snip = Snip { hwnd: HWND::default(), size: (40, 40), target, frozen: vec![0xFFC8_6432; 1600], start: Some((10, 10)), at: Some((30, 30)) };
        snip.paint();
        let pixel = |x: usize, y: usize| unsafe { *(snip.target.bits as *const u32).add(y * 40 + x) };
        assert_eq!([pixel(2, 2), pixel(20, 20), pixel(9, 20)], [0xFF50_2814, 0xFFC8_6432, 0xFFFF_FFFF]);
    }

    /// The words come in the order in which they are read, line by line.
    #[test]
    fn every_language_of_windows_is_read() {
        use crate::gfx::Align;
        crate::gfx::start_for_tests();
        system::com_init();
        let mut fonts = crate::text::Fonts::new();
        let (w, h) = (900i32, 160i32);
        let mut read = |lines: [&str; 2], size: f32| {
            let mut target = GdiTarget::new(w, h).unwrap();
            target.clear(w, h);
            let mut c = target.canvas(&mut fonts, 0.0);
            c.fill_rect(0.0, 0.0, w as f32, h as f32, crate::util::rgb(255, 255, 255));
            for (i, line) in lines.into_iter().enumerate() {
                c.text(line, 20.0, 10.0 + i as f32 * 70.0, 860.0, 60.0, size, 0, crate::util::rgb(20, 20, 20), Align::Center);
            }
            drop(c);
            let bytes = unsafe { std::slice::from_raw_parts(target.bits as *const u8, (w * h * 4) as usize) };
            system::read_text(bytes, w, h).expect("the OCR of Windows")
        };
        assert_eq!(read(["The quick brown fox jumps", "over the lazy dog today"], 24.0), "The quick brown fox jumps\nover the lazy dog today");
        let arabic = read(["الكلام ده مكتوب بالعربي", "وعايز أنسخه من الصورة"], 24.0);
        // Not every computer has Arabic.
        if arabic.contains('ا') {
            assert_eq!(arabic, "الكلام ده مكتوب بالعربي\nوعايز أنسخه من الصورة");
        }
    }

    #[test]
    fn only_a_part_of_some_size_is_marked() {
        let Some(target) = GdiTarget::new(40, 40) else { return };
        let mut snip = Snip { hwnd: HWND::default(), size: (40, 40), target, frozen: vec![0; 1600], start: Some((30, 30)), at: Some((10, 20)) };
        assert_eq!(snip.marked(), Some((10, 20, 30, 30)));
        snip.at = Some((12, 26));
        assert_eq!(snip.marked(), None, "too small to hold a word");
        snip.start = None;
        assert_eq!(snip.marked(), None);
    }
}
