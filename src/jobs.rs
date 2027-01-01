// What the model does with the text that is marked and with what is on the screen: it
// translates, shortens or corrects the one, and explains the other. It runs on this
// computer, so nothing of that leaves it. A picture of the screen is never saved.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;

use crate::app::{App, Panel};
use crate::gfx::Picture;
use crate::mind::Trouble;
use crate::orders::Edit;
use crate::reach::{self, Goal};
use crate::system::{self, Notice};
use crate::talk::Files;
use crate::util::truncate_chars;
use crate::widgets::icon;
use crate::workers::{MindCmd, SpeechCmd};

#[derive(Clone, PartialEq, Debug)]
pub enum Job {
    /// Do this with this text.
    Edit(Edit, String),
    /// Look at the window in front and answer this.
    Look(String),
}

/// Longest text that the model gets at once, and the most of its answer that is shown.
/// All of it is copied.
const MOST: usize = 3000;
const SHOWN: usize = 320;
/// How long the bar for a marked text stays.
const OFFERED: Duration = Duration::from_millis(3500);

fn in_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl App {
    /// Is everything there that this needs? If not, it is said what to do.
    fn has_mind(&mut self, eyes: bool, now: Instant) -> bool {
        let name = match eyes && self.talk.thinks {
            true if self.talk.eyes.files == Files::Ready => return true,
            true => self.t("“Sees the screen” is off", "«ترى الشاشة» غير محمّلة"),
            false if self.talk.thinks => return true,
            false => self.t("“Understands everything” is off", "«يفهم أي كلام» غير مفعّل"),
        };
        self.answer(icon::DOWNLOAD, name, self.t("Settings, Voice", "الإعدادات، الصوت"), false, now);
        false
    }

    /// The mouse was pulled somewhere, perhaps over a text.
    pub fn on_pulled(&mut self) {
        if self.settings.marks && self.talk.thinks && self.is_free() {
            self.workers.reach(Goal::Peek);
        }
    }

    /// A text was marked: a small bar on the island offers what can be done with it.
    pub fn offer_marks(&mut self, now: Instant) {
        if !self.settings.marks || !self.is_free() {
            return;
        }
        self.pop_up(Notice::default(), None, icon::TEXT, Panel::Home, now);
        if let Some(notice) = &mut self.notice {
            (notice.offers, notice.until) = (true, now + OFFERED);
        }
    }

    /// Change the text that is marked in the window in front. It is asked for first.
    pub fn rework(&mut self, edit: Edit, now: Instant) {
        if self.has_mind(false, now) {
            self.wait_for_answer("", now);
            self.workers.reach(Goal::Marked(edit, String::new()));
        }
    }

    /// This was marked.
    pub fn on_marked(&mut self, edit: Edit, text: String, now: Instant) {
        let Some(number) = self.talk.waits_for() else { return }; // It was stopped.
        let (name, state) = match text.chars().count() {
            0 => (self.t("Mark the text first", "حدّد النص أولًا"), ""),
            1..=MOST => return self.workers.mind(MindCmd::Work(number, Job::Edit(edit, text), self.talk.arabic)),
            _ => (self.t("Too long for one time", "طويل على مرة واحدة"), self.t("Mark a part", "حدّد جزءًا")),
        };
        self.end_talk();
        self.answer(icon::TEXT, name, state, false, now);
    }

    /// Explain what is in the window in front.
    pub fn look_at_window(&mut self, question: String, now: Instant) {
        if self.has_mind(true, now) {
            let number = self.wait_for_answer(&question, now);
            // Together with the voice it needs more memory than many graphics cards have.
            self.workers.speech(SpeechCmd::Rest);
            self.workers.mind(MindCmd::Work(number, Job::Look(question), self.talk.arabic));
        }
    }

    pub fn on_worked(&mut self, number: u32, job: Job, done: Result<String, Trouble>, now: Instant) {
        if self.thought_about(number).is_none() {
            return; // It was stopped.
        }
        self.end_talk();
        self.collapse();
        let Ok(text) = done else {
            return self.answer(icon::STAR, self.t("That did not work", "لم تنجح"), self.t("Try again", "جرّب ثانية"), false, now);
        };
        match job {
            Job::Edit(Edit::Correct, before) if before.trim() == text => {
                self.answer(icon::ADDED, self.t("Nothing to correct", "لا يوجد خطأ"), "", true, now);
            }
            Job::Edit(edit, before) => {
                let instead = edit == Edit::Correct;
                if !instead {
                    self.say(truncate_chars(&in_one_line(&text), SHOWN), now);
                }
                // The spaces and lines around it stay as they were.
                let (from, to) = (before.len() - before.trim_start().len(), before.trim_end().len());
                let text = if instead { format!("{}{text}{}", &before[..from], &before[to..]) } else { text };
                self.workers.reach(Goal::Give(text, instead));
            }
            Job::Look(question) => {
                let text = in_one_line(&text);
                self.say(text.clone(), now);
                self.remember((question, text), now);
            }
        }
    }

    /// The corrected text is there instead of the old one, or it can only be copied.
    pub fn on_given(&mut self, text: String, there: bool, now: Instant) {
        if there {
            self.answer(icon::EDIT, self.t("Corrected", "تم التصحيح"), self.t("Ctrl+Z goes back", "Ctrl+Z يرجع"), true, now);
        } else {
            self.say(truncate_chars(&in_one_line(&text), SHOWN), now);
        }
    }
}

/// The window in front as it is on the screen, or the whole screen if there is none.
/// It is a PNG that only stays in memory.
pub fn picture_of_front() -> Option<Vec<u8>> {
    let window = reach::front();
    let real = system::foreground(None).is_some_and(|front| !front.shell);
    unsafe { picture_of(if real { window } else { HWND::default() })?.to_png() }
}

unsafe fn picture_of(window: HWND) -> Option<Picture> {
    let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
    let mut about = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(monitor, &mut about).as_bool() {
        return None;
    }
    let (all, mut area) = (about.rcMonitor, RECT::default());
    if window.is_invalid() || GetWindowRect(window, &mut area).is_err() {
        area = all;
    }
    let (x, y) = (area.left.max(all.left), area.top.max(all.top));
    let (w, h) = (area.right.min(all.right) - x, area.bottom.min(all.bottom) - y);
    if w < 8 || h < 8 {
        return None;
    }
    let screen = GetDC(None);
    let memory = CreateCompatibleDC(Some(screen));
    let bitmap = CreateCompatibleBitmap(screen, w, h);
    let before = SelectObject(memory, HGDIOBJ(bitmap.0));
    let done = BitBlt(memory, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
    SelectObject(memory, before);
    let picture = if done.is_ok() { Picture::from_hbitmap(bitmap) } else { None };
    let _ = DeleteObject(HGDIOBJ(bitmap.0));
    let _ = DeleteDC(memory);
    ReleaseDC(None, screen);
    picture
}
