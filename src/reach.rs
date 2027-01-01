// What is asked for inside of something that is open already: a page of the site in
// front, a chat, whatever has this name on the screen, or a song in Spotify.
//
// The island reads the names in the window in front through the same door as programs
// that read the screen aloud. Nothing is kept and nothing is sent. It chooses links,
// lines and tabs but never presses a button, because that could send or delete
// something. A message is only typed: the user sends it.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use windows::core::BSTR;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL;
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, WindowFromPoint, GetAncestor, GA_ROOT};

use crate::clips::{self, Clip, ClipKind};
use crate::orders::Edit;
use crate::web::{self, escaped};
use crate::{orders, page, player, system, voice};

pub enum Goal {
    /// Open this address: in the tab in front if that shows the same site, or else in
    /// a new one.
    Page(String),
    /// Look for this on the site in front, or else with Google.
    Look(String),
    /// Someone's channel on YouTube.
    Channel(String),
    /// Whatever is called like this in the window in front.
    Named(String),
    /// The chat with someone in WhatsApp, and what to type there.
    Chat(String, String),
    /// A song or a singer, in Spotify.
    Song(String),
    /// Is a text marked in the window in front? Nothing is pressed or copied for that.
    Peek,
    /// The text that is marked in the window in front, for this.
    Marked(Edit, String),
    /// Copy this text, and put it in the place of the one that was marked.
    Give(String, bool),
}

/// How well a name on the screen must fit. It may have three words more.
const SEEN: u32 = 80;
/// So many names are looked at in one window.
const MOST_NAMES: i32 = 6000;
/// A page that was opened may take so long until its address is there.
const ON_ITS_WAY: Duration = Duration::from_secs(6);
/// WhatsApp loads all chats when it is opened.
const CHATS_LOAD: Duration = Duration::from_secs(25);
/// Until a chat was found by looking for it, and until it is there.
const CHAT_FOUND: Duration = Duration::from_secs(6);
const CHAT_OPENS: Duration = Duration::from_secs(5);

const WHATSAPP: &str = "https://web.whatsapp.com/";
/// Where the sites look for something. A dot stands for whatever comes before or after.
const LOOKS: [(&str, &str); 14] = [
    ("youtube.com", "/results?search_query="),
    ("mail.google.com", "/mail/u/0/#search/"),
    ("google.", "/search?q="),
    ("amazon.", "/s?k="),
    (".wikipedia.org", "/w/index.php?search="),
    ("github.com", "/search?q="),
    ("reddit.com", "/search/?q="),
    ("twitch.tv", "/search?term="),
    ("x.com", "/search?q="),
    ("tiktok.com", "/search?q="),
    ("facebook.com", "/search/top/?q="),
    ("instagram.com", "/explore/search/keyword/?q="),
    ("linkedin.com", "/search/results/all/?keywords="),
    ("netflix.com", "/search?q="),
];

/// "www.youtube.com" from "https://www.youtube.com/watch".
fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or("")
}

fn bare(address: &str) -> String {
    let host = host(address).to_lowercase();
    host.strip_prefix("www.").or(host.strip_prefix("m.")).unwrap_or(&host).to_string()
}

/// Where the site at this address looks for a text.
fn looks(address: &str, text: &str) -> Option<String> {
    let site = bare(address);
    let is = |known: &str| {
        site == known || (known.ends_with('.') && site.starts_with(known)) || (known.starts_with('.') && site.ends_with(known))
    };
    let (_, path) = LOOKS.iter().find(|(known, _)| is(known))?;
    Some(format!("https://{}{path}{}", host(address), escaped(text)))
}

pub fn google(text: &str) -> String {
    format!("https://www.google.com/search?q={}", escaped(text))
}

pub fn youtube(text: &str) -> String {
    format!("https://www.youtube.com/results?search_query={}", escaped(text))
}

/// The channel that YouTube names first, or else all that fit.
fn channel(name: &str) -> String {
    const MOST: usize = 4 << 20;
    let all = format!("{}&sp=EgIQAg%253D%253D", youtube(name));
    let mut told = Vec::new();
    let path = all.trim_start_matches("https://www.youtube.com");
    let _ = web::download("channel-finder/1.0", "www.youtube.com", path, 0, |_, part| {
        told.extend_from_slice(part);
        told.len() < MOST
    });
    first_channel(&String::from_utf8_lossy(&told)).map_or(all, |id| format!("https://www.youtube.com/channel/{id}"))
}

fn first_channel(page: &str) -> Option<&str> {
    let (_, rest) = page.split_once(r#""channelRenderer":{"channelId":""#)?;
    let id = rest.split('"').next()?;
    let fine = id.len() == 24 && id.starts_with("UC") && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    fine.then_some(id)
}

/// The window in front. The island has the keyboard for a moment after it was used.
pub fn front() -> HWND {
    let until = Instant::now() + Duration::from_millis(700);
    loop {
        let window = unsafe { GetForegroundWindow() };
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        if (!window.is_invalid() && process != unsafe { GetCurrentProcessId() }) || Instant::now() > until {
            return window;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// Try this again and again for so long.
fn wait<T>(patience: Duration, mut there: impl FnMut() -> Option<T>) -> Option<T> {
    let until = Instant::now() + patience;
    loop {
        if let Some(found) = there() {
            return Some(found);
        }
        if Instant::now() >= until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The tab in front of a browser.
struct Tab {
    window: HWND,
    field: IUIAutomationElement,
    address: String,
}

/// Something with a name on the screen.
struct Part {
    element: IUIAutomationElement,
    name: String,
    place: RECT,
    seen: bool,
}

/// The list of chats: its left and right side, and where it begins under the field that
/// looks for one.
#[derive(Clone, Copy)]
struct Column {
    left: i32,
    right: i32,
    top: i32,
}

fn beside(place: &RECT, column: Column) -> bool {
    !(column.left..=column.right).contains(&((place.left + place.right) / 2))
}

#[derive(Default)]
pub struct Reach {
    door: Option<IUIAutomation>,
    /// The site that was opened last.
    opened: Option<(String, Instant)>,
    /// The window of the island, which owns what it copies.
    owner: isize,
    /// The window in which a text is marked that can be changed.
    marked: Option<isize>,
    /// The marked text that was found last. It is not offered again at once.
    peeked: Option<(u64, Instant)>,
}

/// So long the same marked text is not offered again, and how long a program needs
/// until it tells of a new one.
const PEEK_AGAIN: Duration = Duration::from_secs(20);
const PEEK_AFTER: Duration = Duration::from_millis(150);
/// A shorter text is hardly worth it.
const LEAST_MARKED: usize = 3;

/// Until a program has copied what is marked in it.
const COPIES: Duration = Duration::from_millis(700);
/// Longer texts are cut here, which is still too long for the model.
const MOST_MARKED: i32 = 4000;
/// Ctrl+C would end what runs in these windows.
const CONSOLES: [&str; 4] = ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS", "mintty", "PuTTY"];

impl Reach {
    pub fn new(owner: isize) -> Reach {
        Reach { owner, ..Reach::default() }
    }

    /// The text that is marked in the window in front. Whoever does not tell it is
    /// asked to copy it.
    pub fn read_marked(&mut self) -> String {
        let window = front();
        let told = self.door().and_then(|door| unsafe { marked_in(&door, door.GetFocusedElement().ok()?) });
        let (mut text, fixed) = told.unwrap_or_default();
        if text.trim().is_empty() && !system::foreground(None).is_some_and(|f| CONSOLES.contains(&f.class_name.as_str())) {
            text = self.copy().unwrap_or_default();
        }
        self.marked = (!fixed).then_some(window.0 as isize);
        if text.trim().is_empty() { String::new() } else { text.replace("\r\n", "\n").replace('\r', "\n") }
    }

    /// Only the programs that tell what is marked are asked, and only its hash is kept.
    fn peek(&mut self) -> bool {
        std::thread::sleep(PEEK_AFTER);
        let told = self.door().and_then(|door| unsafe { marked_in(&door, door.GetFocusedElement().ok()?) });
        let Some((text, _)) = told.filter(|(text, _)| text.trim().chars().count() >= LEAST_MARKED) else { return false };
        let mut hash = DefaultHasher::new();
        text.hash(&mut hash);
        let hash = hash.finish();
        let same = self.peeked.is_some_and(|(before, at)| before == hash && at.elapsed() < PEEK_AGAIN);
        self.peeked = Some((hash, Instant::now()));
        !same
    }

    fn copy(&self) -> Option<String> {
        let version = || unsafe { GetClipboardSequenceNumber() };
        let before = version();
        voice::press_keys(&[VK_CONTROL.0, b'C' as u16]);
        wait(COPIES, || (version() != before).then_some(()))?;
        let clip = clips::read_clipboard(HWND(self.owner as *mut _)).ok().flatten()?;
        (clip.kind == ClipKind::Text).then(|| String::from_utf8(clip.data).ok())?
    }

    /// Copy a text. It is also pasted over the marked one, if that is still in front.
    fn give(&mut self, text: &str, instead: bool) -> bool {
        let clip = Clip { kind: ClipKind::Text, data: text.replace('\n', "\r\n").into_bytes() };
        let copied = clips::write_clipboard(HWND(self.owner as *mut _), &clip);
        let there = self.marked.take().is_some_and(|window| window == front().0 as isize);
        if copied && instead && there {
            voice::press_keys(&[VK_CONTROL.0, b'V' as u16]);
        }
        copied && (there || !instead)
    }

    fn door(&mut self) -> Option<IUIAutomation> {
        if self.door.is_none() {
            self.door = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok();
        }
        self.door.clone()
    }

    /// Returns false if there is nothing like that.
    pub fn go(&mut self, goal: &Goal) -> bool {
        self.door();
        match goal {
            Goal::Peek => self.peek(),
            Goal::Marked(_, text) => !text.is_empty(),
            Goal::Give(text, instead) => self.give(text, *instead),
            Goal::Page(address) => self.open(address),
            Goal::Look(text) => {
                let here = self.tab().and_then(|tab| looks(&tab.address, text));
                self.open(&here.unwrap_or_else(|| google(text)))
            }
            Goal::Channel(name) => self.open(&channel(name)),
            Goal::Named(name) => {
                let window = front();
                let found = self.door.clone().and_then(|door| unsafe { called(&door, window, name, None).filter(|part| press(&door, window, part)) });
                let here = || self.tab().and_then(|tab| looks(&tab.address, name));
                found.is_some() || here().is_some_and(|address| self.open(&address))
            }
            Goal::Chat(name, text) => self.chat(name, text),
            Goal::Song(name) => player::find_song(name),
        }
    }

    fn tab(&self) -> Option<Tab> {
        let window = front();
        if !page::browsers().contains(&(window.0 as isize)) {
            return None;
        }
        let (field, address) = unsafe { page::address_in(self.door.as_ref()?, window) }?;
        Some(Tab { window, field, address })
    }

    fn open(&mut self, address: &str) -> bool {
        let site = bare(address);
        let new = self.opened.take().is_some_and(|(opened, at)| opened == site && at.elapsed() < 2 * ON_ITS_WAY);
        let patience = if new { ON_ITS_WAY } else { Duration::ZERO };
        let tab = wait(patience, || self.tab().filter(|tab| bare(&tab.address) == site));
        if tab.is_some_and(|tab| unsafe { visit(&tab, address) }) {
            return true;
        }
        self.opened = Some((site, Instant::now()));
        system::open_web_page(address)
    }

    /// Open the chat with someone by its name in the list, and type this there.
    fn chat(&mut self, name: &str, text: &str) -> bool {
        let Some(door) = self.door.clone() else { return false };
        let is_chats = |title: &str| {
            let title = title.trim_start_matches(|c: char| c == '(' || c == ')' || c.is_ascii_digit() || c.is_whitespace());
            title.starts_with("WhatsApp")
        };
        let shown = page::browsers().into_iter().map(|w| HWND(w as *mut _)).find(|window| unsafe {
            page::show(&door, *window, &is_chats) && page::address_in(&door, *window).is_some_and(|(_, at)| bare(&at) == bare(WHATSAPP))
        });
        let window = shown.or_else(|| {
            system::open_web_page(WHATSAPP);
            wait(CHATS_LOAD, || self.tab().filter(|tab| bare(&tab.address) == bare(WHATSAPP)).map(|tab| tab.window))
        });
        window.is_some_and(|window| unsafe { chat_in(&door, window, name, text) })
    }
}

/// What is marked in this part of a window or around it, and whether it cannot be
/// changed. None if this program does not tell.
unsafe fn marked_in(door: &IUIAutomation, mut part: IUIAutomationElement) -> Option<(String, bool)> {
    let walker = door.ControlViewWalker().ok()?;
    for _ in 0..8 {
        if let Ok(text) = part.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
            let all = text.GetSelection().ok()?;
            let (mut said, mut fixed) = (String::new(), false);
            for i in 0..all.Length().ok()? {
                let range = all.GetElement(i).ok()?;
                said.push_str(&String::from_utf16_lossy(&range.GetText(MOST_MARKED).ok()?));
                fixed |= range.GetAttributeValue(UIA_IsReadOnlyAttributeId).is_ok_and(|v| bool::try_from(&v).unwrap_or(false));
            }
            return Some((said, fixed));
        }
        part = walker.GetParentElement(&part).ok()?;
    }
    None
}

/// Open an address in this tab, as the user would: it is written into the field, and
/// Enter goes there. Nothing is pressed if the keyboard is somewhere else.
unsafe fn visit(tab: &Tab, address: &str) -> bool {
    let value = tab.field.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId);
    let written = tab.field.SetFocus().is_ok() && value.is_ok_and(|value| value.SetValue(&BSTR::from(address)).is_ok());
    if !written || !has_keyboard(tab.window, &tab.field) {
        return false;
    }
    voice::press_keys(&[0x0D]);
    true
}

/// Does what is typed go there?
unsafe fn has_keyboard(window: HWND, field: &IUIAutomationElement) -> bool {
    let there = || (GetForegroundWindow() == window && field.CurrentHasKeyboardFocus().is_ok_and(|on| on.as_bool())).then_some(());
    wait(Duration::from_millis(600), there).is_some()
}

/// Everything of these kinds in a window. They are asked for at once, because a page
/// has thousands of them.
unsafe fn parts(door: &IUIAutomation, window: HWND, kinds: &[UIA_CONTROLTYPE_ID]) -> Option<Vec<Part>> {
    let kind = |kind: &UIA_CONTROLTYPE_ID| door.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0)).ok();
    let mut wanted = kind(kinds.first()?)?;
    for other in &kinds[1..] {
        wanted = door.CreateOrCondition(&wanted, &kind(other)?).ok()?;
    }
    let told = door.CreateCacheRequest().ok()?;
    for what in [UIA_NamePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId] {
        told.AddProperty(what).ok()?;
    }
    let all = door.ElementFromHandle(window).ok()?.FindAllBuildCache(TreeScope_Descendants, &wanted, &told).ok()?;
    let part = |i| {
        let element = all.GetElement(i).ok()?;
        let name = element.CachedName().map(|name| String::from_utf16_lossy(&name)).unwrap_or_default();
        let place = element.CachedBoundingRectangle().ok()?;
        let seen = !element.CachedIsOffscreen().ok()?.as_bool() && place.right > place.left && place.bottom > place.top;
        Some(Part { element, name, place, seen })
    };
    Some((0..all.Length().ok()?.min(MOST_NAMES)).filter_map(part).collect())
}

/// What is called like this in a window, or only between the sides of a column.
unsafe fn called(door: &IUIAutomation, window: HWND, said: &str, column: Option<Column>) -> Option<Part> {
    const KINDS: [UIA_CONTROLTYPE_ID; 6] = [
        UIA_HyperlinkControlTypeId,
        UIA_ListItemControlTypeId,
        UIA_DataItemControlTypeId,
        UIA_TreeItemControlTypeId,
        UIA_TabItemControlTypeId,
        UIA_TextControlTypeId,
    ];
    let mut best: Option<((u32, bool), Part)> = None;
    for part in parts(door, window, &KINDS)? {
        if part.name.trim().is_empty() || part.name.len() > 300 || column.is_some_and(|c| !part.seen || beside(&part.place, c) || part.place.top < c.top) {
            continue;
        }
        // The first one counts if several fit as well.
        let fit = (orders::fits(said, &part.name), part.seen);
        if fit.0 >= SEEN && best.as_ref().is_none_or(|(most, _)| fit > *most) {
            best = Some((fit, part));
        }
    }
    best.map(|(_, part)| part)
}

/// Choose it, or the line it stands in.
unsafe fn press(door: &IUIAutomation, window: HWND, part: &Part) -> bool {
    const NEVER: [UIA_CONTROLTYPE_ID; 6] = [
        UIA_ButtonControlTypeId,
        UIA_SplitButtonControlTypeId,
        UIA_MenuItemControlTypeId,
        UIA_CheckBoxControlTypeId,
        UIA_RadioButtonControlTypeId,
        UIA_EditControlTypeId,
    ];
    const ENDS: [UIA_CONTROLTYPE_ID; 8] = [
        UIA_DocumentControlTypeId,
        UIA_ListControlTypeId,
        UIA_DataGridControlTypeId,
        UIA_TableControlTypeId,
        UIA_TreeControlTypeId,
        UIA_TabControlTypeId,
        UIA_WindowControlTypeId,
        UIA_PaneControlTypeId,
    ];
    let Ok(walker) = door.ControlViewWalker() else { return false };
    let mut next = Some(part.element.clone());
    let mut way = 0;
    while let Some(at) = next.take_if(|_| way < 8) {
        let kind = at.CurrentControlType().unwrap_or_default();
        if NEVER.contains(&kind) {
            return false;
        }
        if ENDS.contains(&kind) {
            break;
        }
        if let Ok(link) = at.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            return link.Invoke().is_ok();
        }
        if let Ok(line) = at.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            return line.Select().is_ok();
        }
        next = walker.GetParentElement(&at).ok();
        way += 1;
    }
    let middle = POINT { x: (part.place.left + part.place.right) / 2, y: (part.place.top + part.place.bottom) / 2 };
    // Another window may cover it.
    let there = part.seen && GetForegroundWindow() == window && GetAncestor(WindowFromPoint(middle), GA_ROOT) == window;
    if there {
        voice::click_at(middle);
    }
    there
}

/// The field above the list of chats, which looks for one of them.
unsafe fn chat_field(door: &IUIAutomation, window: HWND) -> Option<Part> {
    // The first field of a browser is the one for the address.
    let (first, _) = page::address_in(door, window).unzip();
    let own = |part: &Part| !first.as_ref().is_some_and(|f| door.CompareElements(f, &part.element).is_ok_and(|same| same.as_bool()));
    parts(door, window, &[UIA_EditControlTypeId])?.into_iter().filter(|part| part.seen && own(part)).min_by_key(|part| part.place.top)
}

unsafe fn chat_in(door: &IUIAutomation, window: HWND, name: &str, text: &str) -> bool {
    let Some(field) = wait(CHATS_LOAD, || chat_field(door, window)) else { return false };
    let margin = (field.place.right - field.place.left) / 4;
    let column = Column { left: field.place.left - margin, right: field.place.right + margin, top: field.place.bottom };
    let in_list = || called(door, window, name, Some(column));
    // Chats from a while ago are not in the list until they are looked for.
    if wait(Duration::from_millis(1500), in_list).is_none() {
        if field.element.SetFocus().is_err() || !has_keyboard(window, &field.element) {
            return false;
        }
        // What was looked for before is replaced.
        voice::press_keys(&[0x11, 0x41]);
        voice::write(name);
        if wait(CHAT_FOUND, in_list).is_none() {
            return false;
        }
    }

    // It is only typed if the chat beside the list has this name. Otherwise it could
    // land in the chat that was open before.
    let bounds = page::bounds(window);
    let top = bounds.top + (bounds.bottom - bounds.top) / 3;
    let opened = |chat: &Part| {
        let all = parts(door, window, &[UIA_TextControlTypeId, UIA_ButtonControlTypeId, UIA_EditControlTypeId, UIA_GroupControlTypeId])?;
        let right = |part: &&Part| part.seen && beside(&part.place, column) && part.place.top < top && part.name.contains(chat.name.trim());
        all.iter().find(right)?;
        let fields = parts(door, window, &[UIA_EditControlTypeId])?;
        fields.into_iter().filter(|part| part.seen && beside(&part.place, column) && part.place.top > top).max_by_key(|part| part.place.top)
    };
    // The list is drawn anew while it looks for someone, so a line can be gone at the
    // moment it is chosen.
    let written = wait(CHAT_OPENS, || {
        let chat = in_list().filter(|chat| press(door, window, chat))?;
        wait(CHAT_OPENS / 3, || opened(&chat))
    });
    let Some(written) = written else { return false };
    if text.is_empty() {
        return true;
    }
    if written.element.SetFocus().is_err() || !has_keyboard(window, &written.element) {
        return false;
    }
    // A new line would send it.
    voice::write(&text.split_whitespace().collect::<Vec<_>>().join(" "));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The field belongs to this test. Nobody sees it, and it takes no keyboard. The
    /// simplest kind of field (EDIT) tells nothing, so there it has to be copied.
    #[test]
    fn a_marked_text_is_read_from_its_field() {
        use windows::core::w;
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::*;
        const MULTILINE: WINDOW_STYLE = WINDOW_STYLE(4);
        const READ_ONLY: WINDOW_STYLE = WINDOW_STYLE(0x800);
        const SELECT: u32 = 0xB1;
        for (more, fixed) in [(WINDOW_STYLE(0), false), (READ_ONLY, true)] {
            let (tell, told) = std::sync::mpsc::channel();
            let window = std::thread::spawn(move || unsafe {
                windows::Win32::System::LibraryLoader::LoadLibraryW(w!("Msftedit.dll")).unwrap();
                let quiet = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
                let field = CreateWindowExW(quiet, w!("RICHEDIT50W"), w!("The boat\r\nis blue."), WS_POPUP | WS_VISIBLE | MULTILINE | more, -4000, -4000, 300, 80, None, None, None, None).unwrap();
                SendMessageW(field, SELECT, Some(WPARAM(4)), Some(LPARAM(11)));
                tell.send(field.0 as isize).unwrap();
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    DispatchMessageW(&msg);
                }
            });
            let field = HWND(told.recv().unwrap() as *mut _);
            system::com_init();
            let door: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.unwrap();
            // The native edit can exist before its accessibility provider is
            // ready. Only retry that lookup, never the selection assertion.
            let mut element = unsafe { door.ElementFromHandle(field) };
            for _ in 0..10 {
                if element.is_ok() { break; }
                std::thread::sleep(std::time::Duration::from_millis(30));
                element = unsafe { door.ElementFromHandle(field) };
            }
            let found = element.map(|element| unsafe { marked_in(&door, element) });
            unsafe { PostMessageW(Some(field), WM_QUIT, WPARAM(0), LPARAM(0)) }.unwrap();
            window.join().unwrap();
            let (text, only_read) = found.unwrap().unwrap();
            assert_eq!((text.replace("\r\n", "\n").replace('\r', "\n").as_str(), only_read), ("boat\nis", fixed));
        }
    }

    #[test]
    fn a_site_looks_in_itself() {
        for (address, found) in [
            ("youtube.com/watch?v=abc", Some("https://youtube.com/results?search_query=red%20boat")),
            ("https://www.youtube.com/", Some("https://www.youtube.com/results?search_query=red%20boat")),
            ("google.com.eg/search?q=x", Some("https://google.com.eg/search?q=red%20boat")),
            ("mail.google.com/mail/u/0/#inbox", Some("https://mail.google.com/mail/u/0/#search/red%20boat")),
            ("ar.wikipedia.org/wiki/X", Some("https://ar.wikipedia.org/w/index.php?search=red%20boat")),
            ("amazon.eg", Some("https://amazon.eg/s?k=red%20boat")),
            ("docs.google.com/document", None),
            ("example.com/youtube.com", None),
            ("youtube.com.example.com", None),
            ("", None),
        ] {
            assert_eq!(looks(address, "red boat").as_deref(), found, "{address}");
        }
        assert_eq!(bare("https://www.YouTube.com/@someone"), bare("m.youtube.com"));
        assert_ne!(bare("music.youtube.com"), bare("youtube.com"));
    }

    #[test]
    fn the_first_channel_is_taken() {
        let page = r#"..."channelRenderer":{"channelId":"UCpVm7bg6pXKo1Pr6k5kxG9A","title"..."channelRenderer":{"channelId":"UCxxxxxxxxxxxxxxxxxxxxxx""#;
        assert_eq!(first_channel(page), Some("UCpVm7bg6pXKo1Pr6k5kxG9A"));
        assert_eq!(first_channel(r#""channelRenderer":{"channelId":"UC/../../other/page/abc""#), None);
        assert_eq!(first_channel("nothing"), None);
    }

    #[test]
    #[ignore] // Asks YouTube.
    fn live_channel() {
        assert_eq!(channel("National Geographic"), "https://www.youtube.com/channel/UCpVm7bg6pXKo1Pr6k5kxG9A");
    }

    /// A page that is built like a list of chats, in a browser with a profile of its
    /// own. `REACH_WINDOW` is that window.
    #[test]
    #[ignore]
    fn live_chat() {
        system::com_init();
        let window = HWND(std::env::var("REACH_WINDOW").unwrap().parse::<isize>().unwrap() as *mut _);
        let door: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let _ = system::take_focus(window);
        let clock = Instant::now();
        let say = |what: &str, done: bool| println!("{what}: {done} after {:?}", clock.elapsed());
        unsafe {
            let chat = |what: &str, name: &str, text: &str| {
                let done = chat_in(&door, window, name, text);
                say(what, done);
                if !done {
                    for part in parts(&door, window, &[UIA_EditControlTypeId, UIA_TextControlTypeId, UIA_DataItemControlTypeId]).unwrap_or_default() {
                        println!("{} {} {} seen {} [{}]", part.place.left, part.place.top, part.place.bottom, part.seen, part.name.trim());
                    }
                }
            };
            chat("a chat in the list", "بابا", "أنا جاي");
            chat("a chat that is looked for", "سارة", "hello");
            say("nobody", chat_in(&door, window, "زنزانة", "never"));
            say("a chat that does not open", chat_in(&door, window, "Broken", "never"));
            say("a link", called(&door, window, "عمرو شريف", None).is_some_and(|part| press(&door, window, &part)));
            say("no button", called(&door, window, "Delete all", None).is_some_and(|part| press(&door, window, &part)));
            std::thread::sleep(Duration::from_millis(500));
            for part in parts(&door, window, &[UIA_TextControlTypeId]).unwrap().iter().filter(|part| part.name.starts_with("LOG")) {
                println!("{}", part.name);
            }
            let (field, address) = page::address_in(&door, window).unwrap();
            println!("at {}", address.rsplit('/').next().unwrap());
            let tab = Tab { window, field, address };
            say("the same tab", visit(&tab, &std::env::var("REACH_NEXT").unwrap()));
            std::thread::sleep(Duration::from_millis(1200));
            println!("at {}", page::address_in(&door, window).unwrap().1.rsplit('/').next().unwrap());
        }
    }
}
