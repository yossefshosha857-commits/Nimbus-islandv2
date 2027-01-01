// What stands in the window of a browser. Windows only hears about the film that
// played last. A film that was opened after it and has not played yet is on the
// screen, but nobody tells about it, and the play button would start the old one.
//
// So the island reads the title and the address of the page in front, and presses
// the button of the player in the page itself. It goes through the same door as
// programs that read the screen aloud. Nothing is kept and nothing is sent.

use std::time::{Duration, Instant};

use windows::core::{BOOL, BSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTreeWalker, IUIAutomationValuePattern, PropertyConditionFlags_MatchSubstring, TreeScope_Descendants,
    UIA_ClassNamePropertyId, UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_InvokePatternId,
    UIA_SelectionItemPatternId, UIA_TabItemControlTypeId, UIA_ValuePatternId, UIA_CONTROLTYPE_ID,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowRect, IsIconic, IsWindowVisible, ShowWindow, SW_RESTORE,
};

use crate::{lyrics, preview, system};

/// A window has a few hundred parts outside of its page.
const MOST_PARTS: usize = 2500;
/// So long a page may take to appear after its tab was chosen.
const APPEARS: Duration = Duration::from_millis(2500);
/// Names in the player of YouTube.
const PLAYER: &str = "html5-video-player";
const PLAYS: &str = "playing-mode";
const BUTTON: &str = "ytp-play-button";

#[derive(Default)]
pub struct Pages(Option<IUIAutomation>);

impl Pages {
    fn door(&mut self) -> Option<IUIAutomation> {
        if self.0.is_none() {
            self.0 = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok();
        }
        self.0.clone()
    }

    /// Does this window show the page of one film? Its address tells.
    pub fn is_film(&mut self, window: isize) -> bool {
        let Some(door) = self.door() else { return false };
        unsafe { address_in(&door, HWND(window as *mut _)) }.is_some_and(|(_, address)| is_film_address(&address))
    }

    /// Let the page of this film play it or stop it, and bring the page to the
    /// front. `first` is the window in which it was seen.
    pub fn press(&mut self, film: &str, play: bool, first: isize) -> bool {
        let Some(door) = self.door() else { return false };
        let mut windows = vec![first];
        if !cfg!(test) {
            windows.extend(browsers().into_iter().filter(|w| *w != first));
        }
        windows.into_iter().filter(|w| *w != 0).any(|w| unsafe { press_in(&door, HWND(w as *mut _), film, play) })
    }
}

/// The field with the address of the page in front, and what stands in it.
pub unsafe fn address_in(door: &IUIAutomation, window: HWND) -> Option<(IUIAutomationElement, String)> {
    let mut address = String::new();
    let field = part(door, door.ElementFromHandle(window).ok()?, UIA_EditControlTypeId, &mut |field| {
        let value = field.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId);
        address = value.and_then(|v| v.CurrentValue()).map(|v| String::from_utf16_lossy(&v)).unwrap_or_default();
        !address.is_empty()
    })?;
    Some((field, address))
}

pub fn bounds(window: HWND) -> RECT {
    let mut bounds = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut bounds) };
    bounds
}

/// "youtube.com/watch?v=..." is a film. A list of films or a search is not.
fn is_film_address(address: &str) -> bool {
    let address = address.trim_start_matches("https://").trim_start_matches("www.").trim_start_matches("m.");
    address.strip_prefix("youtube.com/").is_some_and(|page| ["watch?", "shorts/", "live/"].iter().any(|p| page.starts_with(p)))
}

/// The first part of this kind that fits. Pages are not looked into, because then
/// the browser would have to describe all of them.
unsafe fn part(
    door: &IUIAutomation,
    root: IUIAutomationElement,
    kind: UIA_CONTROLTYPE_ID,
    fits: &mut dyn FnMut(&IUIAutomationElement) -> bool,
) -> Option<IUIAutomationElement> {
    let walker: IUIAutomationTreeWalker = door.ControlViewWalker().ok()?;
    let (mut open, mut left) = (vec![root], MOST_PARTS);
    while let Some(parent) = open.pop() {
        let mut next = walker.GetFirstChildElement(&parent).ok();
        while let Some(child) = next {
            left = left.checked_sub(1)?;
            let is = child.CurrentControlType().unwrap_or_default();
            if is == kind && fits(&child) {
                return Some(child);
            }
            next = walker.GetNextSiblingElement(&child).ok();
            if is != UIA_DocumentControlTypeId {
                open.push(child);
            }
        }
    }
    None
}

/// Bring the tab with such a title to the front. Returns false if there is none.
pub unsafe fn show(door: &IUIAutomation, window: HWND, fits: &dyn Fn(&str) -> bool) -> bool {
    if !fits(&preview::title(window)) {
        let Ok(root) = door.ElementFromHandle(window) else { return false };
        let tab = part(door, root, UIA_TabItemControlTypeId, &mut |tab| {
            tab.CurrentName().is_ok_and(|name| fits(&String::from_utf16_lossy(&name)))
        });
        let chosen = tab.and_then(|t| t.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).ok());
        if !chosen.is_some_and(|tab| tab.Select().is_ok()) {
            return false;
        }
    }
    if !cfg!(test) {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        system::take_focus(window);
    }
    true
}

unsafe fn press_in(door: &IUIAutomation, window: HWND, film: &str, play: bool) -> bool {
    let shows = || preview::names(&preview::title(window), film);
    if !show(door, window, &|title| preview::names(title, film)) {
        return false;
    }
    let until = Instant::now() + APPEARS;
    while Instant::now() < until {
        if shows() {
            if let Some(button) = named(door, window, BUTTON) {
                // Some pages begin by themselves as soon as they are seen.
                let player = named(door, window, PLAYER).and_then(|p| p.CurrentClassName().ok());
                let plays = player.map(|class| String::from_utf16_lossy(&class).contains(PLAYS));
                if plays == Some(play) {
                    return true;
                }
                let press = button.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId);
                return press.is_ok_and(|button| button.Invoke().is_ok());
            }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    false
}

/// The part of the page with this class.
unsafe fn named(door: &IUIAutomation, window: HWND, class: &str) -> Option<IUIAutomationElement> {
    let class = VARIANT::from(BSTR::from(class));
    let wanted =
        door.CreatePropertyConditionEx(UIA_ClassNamePropertyId, &class, PropertyConditionFlags_MatchSubstring).ok()?;
    door.ElementFromHandle(window).ok()?.FindFirst(TreeScope_Descendants, &wanted).ok()
}

/// The windows of browsers that have the parts of Chromium, from front to back.
pub fn browsers() -> Vec<isize> {
    unsafe extern "system" fn add(window: HWND, all: LPARAM) -> BOOL {
        let mut class = [0u16; 64];
        let length = GetClassNameW(window, &mut class).max(0) as usize;
        if IsWindowVisible(window).as_bool() && String::from_utf16_lossy(&class[..length]) == "Chrome_WidgetWin_1" {
            (*(all.0 as *mut Vec<isize>)).push(window.0 as isize);
        }
        BOOL(1)
    }
    let mut all: Vec<isize> = Vec::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&mut all as *mut _ as isize)) };
    all.retain(|w| lyrics::is_browser(&system::program_of(HWND(*w as *mut _))));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_tells_what_a_film_is() {
        for film in ["youtube.com/watch?v=abc", "https://www.youtube.com/watch?v=abc&t=3s", "m.youtube.com/shorts/abc", "youtube.com/live/abc"] {
            assert!(is_film_address(film), "{film}");
        }
        for other in ["", "youtube.com", "youtube.com/results?search_query=watch", "youtube.com/@someone", "music.youtube.com/watch?v=abc", "example.com/youtube.com/watch?v=abc"] {
            assert!(!is_film_address(other), "{other}");
        }
    }
}