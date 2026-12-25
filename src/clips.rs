// Keeps what was copied: texts, screenshots, pictures and files. All of this
// runs on the clips thread, because another program can make the clipboard slow.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, LocalFree, HANDLE, HGLOBAL, HLOCAL, HWND};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};

use crate::gfx;

/// The oldest entries go when there are more than this many, or when the
/// pictures need more room than this. Pinned ones stay and are not counted.
const MAX_CLIPS: usize = 40;
const MAX_BYTES: u64 = 100 * 1024 * 1024;
/// Longer texts are left alone.
const MAX_TEXT: usize = 2_000_000;
pub const LABEL_CHARS: usize = 120;
/// How much of a text can be searched.
const SEARCH_CHARS: usize = 20_000;
/// Part of the file name of a pinned entry. Versions before 3.2 leave such
/// files alone.
const PINNED: &str = "-pinned";

const CF_BITMAP: u32 = 2;
const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ClipKind {
    Text,
    Files,
    Picture,
    Screenshot,
}

impl ClipKind {
    pub fn is_image(self) -> bool {
        matches!(self, ClipKind::Picture | ClipKind::Screenshot)
    }

    /// End of the file name an entry is stored under.
    fn suffix(self) -> &'static str {
        match self {
            ClipKind::Text => ".text",
            ClipKind::Files => ".files",
            ClipKind::Picture => ".png",
            ClipKind::Screenshot => "-screenshot.png",
        }
    }
}

/// What the page shows about one entry.
#[derive(Clone, PartialEq, Debug)]
pub struct ClipInfo {
    pub id: u64,
    pub kind: ClipKind,
    /// Milliseconds since 1970.
    pub at: u64,
    pub label: String,
    pub detail: String,
    /// The words that a search looks at.
    pub text: Arc<str>,
    /// Kept until it is unpinned.
    pub pinned: bool,
}

/// Pinned entries first, then the newest.
pub fn sort_key(info: &ClipInfo) -> impl Ord {
    std::cmp::Reverse((info.pinned, info.at))
}

pub struct Clip {
    pub kind: ClipKind,
    /// UTF-8 for a text, the CF_HDROP block for files, PNG for an image.
    pub data: Vec<u8>,
}

pub fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn default_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("NimbusIsland")
        .join("clips")
}

// ---------------------------------------------------------------------------
// Storage: one file per entry, named after its time and its content
// ---------------------------------------------------------------------------

struct Entry {
    info: ClipInfo,
    size: u64,
}

pub struct ClipStore {
    dir: PathBuf,
    /// In the order of `sort_key`.
    entries: Vec<Entry>,
}

impl ClipStore {
    pub fn open(dir: PathBuf) -> Self {
        let mut entries = Vec::new();
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let Some((at, id, pinned, kind)) = parse_name(&name) else { continue };
            let size = file.metadata().map_or(0, |m| m.len());
            // A file that cannot be read now is skipped, not deleted.
            if let Some((label, detail, text)) = describe_file(&file.path(), kind) {
                entries.push(Entry { info: ClipInfo { id, kind, at, label, detail, text, pinned }, size });
            }
        }
        let mut store = ClipStore { dir, entries };
        store.tidy();
        store
    }

    pub fn list(&self) -> Vec<ClipInfo> {
        self.entries.iter().map(|e| e.info.clone()).collect()
    }

    fn path(&self, info: &ClipInfo) -> PathBuf {
        let pin = if info.pinned { PINNED } else { "" };
        self.dir.join(format!("{:013}-{:016x}{pin}{}", info.at, info.id, info.kind.suffix()))
    }

    /// Change what the file name tells about an entry.
    fn change(&mut self, id: u64, change: impl FnOnce(&mut ClipInfo)) -> Option<u64> {
        let i = self.entries.iter().position(|e| e.info.id == id)?;
        let old = self.path(&self.entries[i].info);
        change(&mut self.entries[i].info);
        let _ = std::fs::rename(old, self.path(&self.entries[i].info));
        self.tidy();
        Some(id)
    }

    pub fn pin(&mut self, id: u64, pinned: bool) {
        self.change(id, |info| info.pinned = pinned);
    }

    /// Store an entry as the newest one. The same content is kept only once.
    pub fn add(&mut self, clip: &Clip, at: u64) -> Option<u64> {
        let mut h = DefaultHasher::new();
        (clip.kind.is_image(), &clip.data).hash(&mut h);
        let id = h.finish();
        if self.change(id, |info| info.at = at).is_some() {
            return Some(id);
        }
        let (label, detail, text) = describe(clip)?;
        let info = ClipInfo { id, kind: clip.kind, at, label, detail, text, pinned: false };
        let _ = std::fs::create_dir_all(&self.dir);
        let size = if clip.kind.is_image() {
            std::fs::write(self.path(&info), &clip.data).ok()?;
            clip.data.len()
        } else {
            let hidden = protect(&clip.data)?;
            std::fs::write(self.path(&info), &hidden).ok()?;
            hidden.len()
        };
        self.entries.push(Entry { info, size: size as u64 });
        self.tidy();
        Some(id)
    }

    pub fn load(&self, id: u64) -> Option<Clip> {
        let info = &self.entries.iter().find(|e| e.info.id == id)?.info;
        let data = read_file(&self.path(info), info.kind)?;
        Some(Clip { kind: info.kind, data })
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.entries.iter().position(|e| e.info.id == id) {
            let entry = self.entries.remove(i);
            let _ = std::fs::remove_file(self.path(&entry.info));
        }
    }

    /// Delete everything that is not pinned, also entries that could not be read.
    pub fn clear(&mut self) {
        self.entries.retain(|e| e.info.pinned);
        for file in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if parse_name(&file.file_name().to_string_lossy()).is_some_and(|(_, _, pinned, _)| !pinned) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }

    /// Put the entries in order and delete those that are too many.
    fn tidy(&mut self) {
        self.entries.sort_by_key(|e| sort_key(&e.info));
        let pinned = self.entries.iter().take_while(|e| e.info.pinned).count();
        let mut total = 0;
        let keep = self.entries[pinned..]
            .iter()
            .take(MAX_CLIPS)
            .take_while(|e| {
                total += e.size;
                total <= MAX_BYTES
            })
            .count()
            // One huge screenshot is still kept.
            .max(1);
        for entry in self.entries.split_off((pinned + keep).min(self.entries.len())) {
            let _ = std::fs::remove_file(self.path(&entry.info));
        }
    }
}

/// Time, number, whether it is pinned, and kind.
fn parse_name(name: &str) -> Option<(u64, u64, bool, ClipKind)> {
    let (at, rest) = name.split_once('-')?;
    let (id, rest) = rest.split_at_checked(16)?;
    let (pinned, suffix) = rest.strip_prefix(PINNED).map_or((false, rest), |suffix| (true, suffix));
    let kind = [ClipKind::Text, ClipKind::Files, ClipKind::Picture, ClipKind::Screenshot]
        .into_iter()
        .find(|k| k.suffix() == suffix)?;
    Some((at.parse().ok()?, u64::from_str_radix(id, 16).ok()?, pinned, kind))
}

fn read_file(path: &Path, kind: ClipKind) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    if kind.is_image() {
        Some(bytes)
    } else {
        unprotect(&bytes)
    }
}

fn describe_file(path: &Path, kind: ClipKind) -> Option<(String, String, Arc<str>)> {
    let data = if kind.is_image() {
        // The size of a PNG is in its first bytes; the rest is not needed yet.
        use std::io::Read;
        let mut head = vec![0u8; 24];
        std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
        head
    } else {
        read_file(path, kind)?
    };
    describe(&Clip { kind, data })
}

/// The two lines shown for an entry, and the words that can be searched.
fn describe(clip: &Clip) -> Option<(String, String, Arc<str>)> {
    let label = |text: &str| crate::util::truncate_chars(text, LABEL_CHARS);
    match clip.kind {
        ClipKind::Text => {
            let all = std::str::from_utf8(&clip.data).ok()?;
            let mut text = String::new();
            let mut letters = 0;
            for word in all.split_whitespace() {
                if !text.is_empty() {
                    text.push(' ');
                }
                // One word can be as long as the whole text.
                text.extend(word.chars().take(SEARCH_CHARS));
                letters += word.len();
                if letters > SEARCH_CHARS {
                    break;
                }
            }
            (!text.is_empty()).then(|| (label(&text), "Text".to_string(), text.into()))
        }
        ClipKind::Files => {
            let names: Vec<String> = file_list(&clip.data)
                .iter()
                .map(|p| Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into_owned()))
                .collect();
            let detail = match names.len() {
                0 => return None,
                1 => "File".to_string(),
                n => format!("{n} files"),
            };
            let names = names.join(", ");
            Some((label(&names), detail, names.into()))
        }
        ClipKind::Picture | ClipKind::Screenshot => {
            let side = |at: usize| Some(u32::from_be_bytes(clip.data.get(at..at + 4)?.try_into().ok()?));
            let (w, h) = (side(16)?, side(20)?);
            if !clip.data.starts_with(b"\x89PNG") {
                return None;
            }
            // Found by its name in both languages. A screenshot is a picture too.
            let (label, words) = match clip.kind {
                ClipKind::Screenshot => ("Screenshot", "Screenshot Picture لقطة شاشة صورة"),
                _ => ("Picture", "Picture صورة"),
            };
            Some((label.to_string(), format!("{w} × {h}"), words.into()))
        }
    }
}

/// The paths in a CF_HDROP block: a header of 20 bytes, then the names.
fn file_list(block: &[u8]) -> Vec<String> {
    let number = |at: usize| block.get(at..at + 4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let start = number(0) as usize;
    if number(16) == 0 || start < 20 || start > block.len() {
        return Vec::new();
    }
    let units: Vec<u16> = block[start..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
    units
        .split(|u| *u == 0)
        .take_while(|name| !name.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

// Copied texts can be private, so Windows encrypts them for this user.

fn protect(data: &[u8]) -> Option<Vec<u8>> {
    crypt(data, |input, output| unsafe {
        CryptProtectData(input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output).is_ok()
    })
}

fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    crypt(data, |input, output| unsafe {
        CryptUnprotectData(input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output).is_ok()
    })
}

fn crypt(
    data: &[u8],
    call: impl Fn(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> bool,
) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    if !call(&input, &mut output) || output.pbData.is_null() {
        return None;
    }
    unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Some(bytes)
    }
}

// ---------------------------------------------------------------------------
// The clipboard
// ---------------------------------------------------------------------------

/// The clipboard, closed again when this is dropped.
struct OpenedClipboard;

impl OpenedClipboard {
    fn new(owner: HWND) -> Option<Self> {
        for _ in 0..10 {
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Some(OpenedClipboard);
            }
            // Another program is using it.
            std::thread::sleep(Duration::from_millis(20));
        }
        None
    }
}

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn has(format: u32) -> bool {
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

fn named(name: PCWSTR) -> u32 {
    unsafe { RegisterClipboardFormatW(name) }
}

fn block(format: u32) -> Option<Vec<u8>> {
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(memory);
        let p = GlobalLock(memory) as *const u8;
        if p.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(p, size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(bytes)
    }
}

/// Password managers mark what they copy, so that no program keeps it.
fn is_private() -> bool {
    has(named(w!("ExcludeClipboardContentFromMonitorProcessing")))
        || has(named(w!("Clipboard Viewer Ignore")))
        || {
            let history = named(w!("CanIncludeInClipboardHistory"));
            has(history) && block(history).is_some_and(|b| b.iter().take(4).all(|v| *v == 0))
        }
}

/// The clipboard could not be read now. Another program is using it, or the one
/// that copied has not delivered its content yet.
#[derive(Debug)]
pub struct Busy;

/// What was copied last, or `None` when there is nothing to keep.
pub fn read_clipboard(owner: HWND) -> Result<Option<Clip>, Busy> {
    let opened = OpenedClipboard::new(owner).ok_or(Busy)?;
    if is_private() {
        return Ok(None);
    }
    // Spreadsheets also offer a picture of a copied text, so text goes first.
    if has(CF_UNICODETEXT) {
        let bytes = block(CF_UNICODETEXT).ok_or(Busy)?;
        drop(opened);
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .take_while(|u| *u != 0)
            .collect();
        let text = String::from_utf16_lossy(&units);
        let wanted = units.len() <= MAX_TEXT && !text.trim().is_empty();
        return Ok(wanted.then(|| Clip { kind: ClipKind::Text, data: text.into_bytes() }));
    }
    // Before files: some screenshot tools offer the saved file as well.
    if has(CF_BITMAP) {
        // Browsers add the web address of a picture, screenshot tools do not.
        let from_web = has(named(w!("HTML Format")));
        let image = unsafe {
            let handle = GetClipboardData(CF_BITMAP).map_err(|_| Busy)?;
            gfx::Picture::from_hbitmap(HBITMAP(handle.0)).ok_or(Busy)?
        };
        drop(opened);
        let kind = if from_web { ClipKind::Picture } else { ClipKind::Screenshot };
        return Ok(image.to_png().map(|data| Clip { kind, data }));
    }
    if has(CF_HDROP) {
        let data = block(CF_HDROP).ok_or(Busy)?;
        return Ok(Some(Clip { kind: ClipKind::Files, data }));
    }
    Ok(None)
}

/// Put an entry back on the clipboard, ready to be pasted.
pub fn write_clipboard(owner: HWND, clip: &Clip) -> bool {
    // Prepare everything first, so the clipboard is open only briefly.
    let blocks: Vec<(u32, Vec<u8>)> = match clip.kind {
        ClipKind::Text => {
            let text = String::from_utf8_lossy(&clip.data);
            vec![(CF_UNICODETEXT, crate::util::wide(&text).iter().flat_map(|u| u.to_le_bytes()).collect())]
        }
        ClipKind::Files => vec![(CF_HDROP, clip.data.clone())],
        ClipKind::Picture | ClipKind::Screenshot => {
            let Some(dib) = gfx::Picture::from_bytes(&clip.data).and_then(|p| p.to_dib()) else {
                return false;
            };
            vec![(CF_DIB, dib), (named(w!("PNG")), clip.data.clone())]
        }
    };
    let Some(_opened) = OpenedClipboard::new(owner) else {
        return false;
    };
    if unsafe { EmptyClipboard() }.is_err() {
        return false;
    }
    blocks.iter().fold(true, |ok, (format, bytes)| put(*format, bytes) && ok)
}

fn put(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
            return false;
        };
        let p = GlobalLock(memory) as *mut u8;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(memory);
            // Windows owns the memory from here on.
            if SetClipboardData(format, Some(HANDLE(memory.0))).is_ok() {
                return true;
            }
        }
        let _ = GlobalFree(Some(memory));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Clip {
        Clip { kind: ClipKind::Text, data: s.as_bytes().to_vec() }
    }

    fn files(names: &[&str]) -> Clip {
        let mut data = vec![0u8; 20];
        data[0] = 20;
        data[16] = 1;
        let list: String = names.iter().map(|n| format!("{n}\0")).collect::<String>() + "\0";
        data.extend(list.encode_utf16().flat_map(|u| u.to_le_bytes()));
        Clip { kind: ClipKind::Files, data }
    }

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("nimbus-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Folder(dir)
        }
        fn names(&self) -> Vec<String> {
            std::fs::read_dir(&self.0).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().into()).collect()
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn entries_survive_a_restart_and_texts_are_encrypted() {
        let folder = Folder::new("restart");
        let mut store = ClipStore::open(folder.0.clone());
        store.add(&text("  my secret\n\tأهلا  "), 1000).unwrap();
        store.add(&files(&["C:\\a\\one.txt", "C:\\a\\صورة.png"]), 2000).unwrap();
        let list = store.list();
        assert_eq!((list[0].label.as_str(), list[0].detail.as_str()), ("one.txt, صورة.png", "2 files"));
        assert_eq!((list[1].label.as_str(), list[1].detail.as_str()), ("my secret أهلا", "Text"));
        for name in folder.names() {
            let raw = std::fs::read(folder.0.join(name)).unwrap();
            assert!(!raw.windows(6).any(|w| w == b"secret"));
        }
        let again = ClipStore::open(folder.0.clone());
        assert_eq!(again.list(), list);
        assert_eq!(again.load(list[1].id).unwrap().data, text("  my secret\n\tأهلا  ").data, "kept exactly");
    }

    #[test]
    fn the_same_text_is_kept_once_and_old_entries_go() {
        let folder = Folder::new("limit");
        let mut store = ClipStore::open(folder.0.clone());
        let first = store.add(&text("again"), 1).unwrap();
        for i in 0..5 {
            store.add(&text(&format!("n{i}")), 10 + i).unwrap();
        }
        assert_eq!(store.add(&text("again"), 50), Some(first));
        assert_eq!((store.list().len(), store.list()[0].id, store.list()[0].at), (6, first, 50));
        for i in 0..60 {
            store.add(&text(&format!("m{i}")), 100 + i).unwrap();
        }
        assert_eq!((store.list().len(), folder.names().len()), (MAX_CLIPS, MAX_CLIPS));
        assert_eq!(store.list()[0].label, "m59");
        let id = store.list()[3].id;
        store.remove(id);
        assert!(store.load(id).is_none() && folder.names().len() == MAX_CLIPS - 1);
        store.clear();
        assert!(store.list().is_empty() && folder.names().is_empty());
    }

    #[test]
    fn pinned_entries_stay_first_and_are_never_deleted_by_themselves() {
        let folder = Folder::new("pinned");
        let mut store = ClipStore::open(folder.0.clone());
        let keep = store.add(&text("my address"), 1).unwrap();
        let shot = Clip { kind: ClipKind::Files, data: files(&["C:\\a\\plan.pdf"]).data };
        let plan = store.add(&shot, 2).unwrap();
        store.pin(keep, true);
        store.pin(plan, true);
        for i in 0..60 {
            store.add(&text(&format!("m{i}")), 100 + i).unwrap();
        }
        let list = store.list();
        assert_eq!((list.len(), folder.names().len()), (MAX_CLIPS + 2, MAX_CLIPS + 2), "they are not counted");
        assert_eq!([list[0].id, list[1].id], [plan, keep]);
        assert_eq!(list[2].label, "m59");
        assert_eq!(store.add(&text("my address"), 900), Some(keep));
        assert!(store.list()[0].id == keep && store.list()[0].pinned, "copied again, still pinned");

        let mut again = ClipStore::open(folder.0.clone());
        assert_eq!(again.list(), store.list(), "also after a restart");
        assert_eq!(again.load(keep).unwrap().data, b"my address");
        again.clear();
        assert_eq!(again.list().iter().map(|c| c.id).collect::<Vec<_>>(), [keep, plan]);
        assert_eq!(folder.names().len(), 2);
        again.pin(plan, false);
        again.clear();
        assert_eq!((again.list().len(), folder.names().len()), (1, 1));
        again.remove(keep);
        assert!(folder.names().is_empty());
    }

    #[test]
    fn the_whole_text_can_be_searched() {
        let long = "word ".repeat(300) + "needle";
        let (label, _, words) = describe(&text(&long)).unwrap();
        assert!(!label.contains("needle") && crate::search::find(&words, "NEEDLE").is_some());
        let (_, _, words) = describe(&text(&"س".repeat(100_000))).unwrap();
        assert_eq!(words.chars().count(), SEARCH_CHARS);
    }

    #[test]
    fn damaged_and_foreign_files_are_handled() {
        let folder = Folder::new("damaged");
        std::fs::create_dir_all(&folder.0).unwrap();
        std::fs::write(folder.0.join("0000000001000-00000000000000ff.text"), b"not encrypted").unwrap();
        std::fs::write(folder.0.join("0000000001000-00000000000000fe.png"), b"short").unwrap();
        std::fs::write(folder.0.join("notes.txt"), b"someone else's file").unwrap();
        let mut store = ClipStore::open(folder.0.clone());
        assert!(store.list().is_empty() && folder.names().len() == 3);
        store.clear();
        assert_eq!(folder.names(), ["notes.txt"]);
        assert!(file_list(&[1, 2, 3]).is_empty());
        assert!(store_rejects_blank());
    }

    fn store_rejects_blank() -> bool {
        describe(&text(" \n ")).is_none() && describe(&files(&[])).is_none()
    }


    /// Runs on a hidden desktop of its own, which has its own clipboard, so the
    /// clipboard of the person at the computer is not touched.
    #[test]
    fn texts_files_and_pictures_go_through_the_clipboard() {
        use windows::Win32::Graphics::GdiPlus::{GdiplusStartup, GdiplusStartupInput};
        use windows::Win32::System::StationsAndDesktops::{
            CreateDesktopW, CreateWindowStationW, SetProcessWindowStation, SetThreadDesktop, DESKTOP_CONTROL_FLAGS,
        };
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WINDOW_STYLE};
        const ALL: u32 = 0x1000_0000;
        let owner = unsafe {
            let station = CreateWindowStationW(PCWSTR::null(), 0, ALL, None).unwrap();
            SetProcessWindowStation(station).unwrap();
            let desktop = CreateDesktopW(w!("test"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), ALL, None).unwrap();
            SetThreadDesktop(desktop).unwrap();
            let mut token = 0;
            let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
            GdiplusStartup(&mut token, &input, std::ptr::null_mut());
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 1, 1, None, None, None, None).unwrap()
        };
        let read = || read_clipboard(owner).unwrap();
        assert!(read().is_none(), "a new clipboard is empty");

        for clip in [text("Hello\r\nأهلا 👋"), files(&["C:\\a\\one.txt"])] {
            assert!(write_clipboard(owner, &clip));
            let back = read().unwrap();
            assert_eq!((back.kind, &back.data), (clip.kind, &clip.data));
        }

        let png = gfx::Picture::sample(7, 5).to_png().unwrap();
        let shot = Clip { kind: ClipKind::Screenshot, data: png };
        assert_eq!(describe(&shot).unwrap().1, "7 × 5");
        assert!(write_clipboard(owner, &shot));
        let back = read().unwrap();
        assert_eq!(back.kind, ClipKind::Screenshot);
        let pixels = |clip: &Clip| gfx::Picture::from_bytes(&clip.data).unwrap().to_dib().unwrap();
        assert_eq!(pixels(&back), pixels(&shot), "same pixels");

        let secret = |name| {
            let _open = OpenedClipboard::new(owner).unwrap();
            unsafe { EmptyClipboard() }.unwrap();
            assert!(put(CF_UNICODETEXT, &[65, 0, 0, 0]) && put(named(name), &[0; 4]));
        };
        for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory")] {
            secret(name);
            assert!(read().is_none(), "passwords are not kept");
        }
    }
}
