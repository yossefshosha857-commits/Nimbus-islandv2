// What fills the disks: their largest folders and files. It only reads names and sizes.
// Nothing is deleted here; Explorer opens where a file is, and the user decides.
// shortcut: files with several names count each time; ask for their number if it matters.

use std::cmp::Reverse;
use std::hash::{Hash, Hasher};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
};

use crate::app::{App, Hit, Panel, LIST_TOP};
use crate::gfx::{Align, Canvas};
use crate::pages::{list_in_view, row_button, scroll_bar, small_button};
use crate::sensors::bytes;
use crate::system;
use crate::ui::clip_page;
use crate::widgets::{add_hit, empty, icon, segments, MARGIN};

/// Smaller ones are only counted, and so are all after the largest.
const SMALL: u64 = 32 << 20;
const MOST: usize = 100;
/// So many threads read the folders of one folder, on the first floors only.
const HANDS: usize = 3;
const FLOORS: u32 = 2;
/// After this it is looked at anew.
const OLD: Duration = Duration::from_secs(10 * 60);
pub const PITCH: f32 = 42.0;
/// `GetDriveTypeW` says this about a disk that is built in.
const FIXED: u32 = 3;

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Item {
    pub name: String,
    pub size: u64,
    pub folder: bool,
    /// The largest things in it.
    pub within: Vec<Item>,
}

/// What a thread tells about a disk.
#[derive(Debug)]
pub enum Seen {
    /// So much was counted.
    Bytes(u64),
    All(Item),
}

/// A disk with its free space.
struct Drive {
    item: Item,
    free: u64,
    busy: bool,
}

#[derive(Default)]
pub struct Disk {
    drives: Vec<Drive>,
    /// The folder that is open: the disk, and the place in each folder after that.
    way: Vec<usize>,
    /// The largest files of all disks are shown, with their folders.
    files: bool,
    largest: Vec<(PathBuf, u64)>,
    stop: Arc<AtomicBool>,
    /// Tells the threads from those before.
    turn: u32,
    since: Option<Instant>,
    /// Someone has asked for it aloud and waits.
    asked: bool,
    version: u32,
}

/// The disks that are built in, such as "C:\".
pub fn drives() -> Vec<String> {
    let all = unsafe { GetLogicalDrives() };
    let names = (0..26u8).filter(|i| all & (1 << i) != 0).map(|i| format!("{}:\\", (b'A' + i) as char));
    names.filter(|name| unsafe { GetDriveTypeW(&HSTRING::from(name.as_str())) } == FIXED).collect()
}

fn free(drive: &str) -> u64 {
    let mut free = 0;
    let _ = unsafe { GetDiskFreeSpaceExW(PCWSTR(HSTRING::from(drive).as_ptr()), Some(&mut free), None, None) };
    free
}

/// Look at everything in this folder.
pub fn scan(path: &Path, name: String, floor: u32, stop: &AtomicBool, counted: &AtomicU64) -> Item {
    let (mut here, mut folders) = (Item { name, folder: true, ..Item::default() }, Vec::new());
    for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
        if stop.load(Ordering::Relaxed) {
            return here;
        }
        let Ok(about) = entry.metadata() else { continue };
        let name = || entry.file_name().to_string_lossy().into_owned();
        if about.is_symlink() {
            continue; // It is somewhere else, and counted there.
        }
        if about.is_dir() {
            folders.push((entry.path(), name()));
        } else if about.file_attributes() & (FILE_ATTRIBUTE_OFFLINE.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0) == 0 {
            here.size += about.len();
            if about.len() >= SMALL {
                here.within.push(Item { name: name(), size: about.len(), ..Item::default() });
            }
        }
    }
    counted.fetch_add(here.size, Ordering::Relaxed);
    let (next, found) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let work = || {
        while let Some((path, name)) = folders.get(next.fetch_add(1, Ordering::Relaxed)) {
            let item = scan(path, name.clone(), floor + 1, stop, counted);
            found.lock().unwrap().push(item);
        }
    };
    if floor < FLOORS && folders.len() > 1 {
        std::thread::scope(|s| (0..HANDS).for_each(|_| drop(s.spawn(work))));
    } else {
        work();
    }
    for item in found.into_inner().unwrap() {
        here.size += item.size;
        if item.size >= SMALL {
            here.within.push(item);
        }
    }
    here.within.sort_by(|a, b| (Reverse(a.size), &a.name).cmp(&(Reverse(b.size), &b.name)));
    here.within.truncate(MOST);
    here
}

/// The largest files in it, with where they are.
fn files_in(item: &Item, path: &Path, all: &mut Vec<(PathBuf, u64)>) {
    for i in &item.within {
        let path = path.join(&i.name);
        if i.folder {
            files_in(i, &path, all);
        } else {
            all.push((path, i.size));
        }
    }
}

impl Disk {
    fn here(&self) -> Option<&Item> {
        let (drive, rest) = self.way.split_first()?;
        rest.iter().try_fold(&self.drives.get(*drive)?.item, |item, i| item.within.get(*i))
    }

    /// Where the open folder is, or what stands in this row.
    fn path(&self, row: Option<usize>) -> Option<PathBuf> {
        if self.files {
            return self.largest.get(row?).map(|(path, _)| path.clone());
        }
        let mut way = self.way.iter().copied().chain(row);
        let mut item = &self.drives.get(way.next()?)?.item;
        let mut path = PathBuf::from(&item.name);
        for i in way {
            item = item.within.get(i)?;
            path.push(&item.name);
        }
        Some(path)
    }

    pub fn len(&self) -> usize {
        match self.here() {
            _ if self.files => self.largest.len(),
            Some(item) => item.within.len(),
            None => self.drives.len(),
        }
    }

    fn busy(&self) -> bool {
        self.drives.iter().any(|d| d.busy)
    }

    pub fn hash(&self, h: &mut impl Hasher) {
        (self.version, &self.way, self.files).hash(h);
    }
}

impl App {
    /// Open the page, because someone has asked what fills the disk.
    pub fn show_disk(&mut self, now: Instant) {
        self.open_page(Panel::Disk);
        self.disk.asked = true;
        if !self.disk.busy() {
            self.tell_disk(now);
        }
    }

    /// The page opens. What was found a while ago is not true any more.
    pub fn open_disk(&mut self) {
        (self.disk.way, self.disk.files) = (Vec::new(), false);
        if !self.disk.busy() && self.disk.since.is_none_or(|at| at.elapsed() > OLD) {
            self.scan_disks();
        }
    }

    pub fn scan_disks(&mut self) {
        self.disk.stop.store(true, Ordering::Relaxed);
        let (turn, stop) = (self.disk.turn + 1, Arc::<AtomicBool>::default());
        let names = drives();
        let drive = |name: &String| Drive { item: Item { name: name.clone(), folder: true, ..Item::default() }, free: free(name), busy: true };
        let (asked, version) = (self.disk.asked, self.disk.version + 1);
        self.disk = Disk { drives: names.iter().map(drive).collect(), stop: stop.clone(), turn, since: Some(Instant::now()), asked, version, ..Disk::default() };
        self.workers.scan(names, turn, stop);
        self.leave_list();
    }

    pub fn on_scanned(&mut self, turn: u32, index: usize, seen: Seen, now: Instant) {
        if turn != self.disk.turn {
            return;
        }
        let Some(drive) = self.disk.drives.get_mut(index) else { return };
        match seen {
            Seen::Bytes(size) => drive.item.size = size,
            Seen::All(item) => {
                (drive.item, drive.busy) = (item, false);
                files_in(&drive.item, Path::new(&drive.item.name), &mut self.disk.largest);
                self.disk.largest.sort_by_key(|(_, size)| Reverse(*size));
                self.disk.largest.truncate(MOST);
                if !self.disk.busy() {
                    self.tell_disk(now);
                }
            }
        }
        self.disk.version += 1;
        self.next_frame = now;
    }

    /// Say what is the largest, if someone waits for it.
    fn tell_disk(&mut self, _: Instant) {
        if !std::mem::take(&mut self.disk.asked) {
            return;
        }
        let drives = self.disk.drives.iter();
        let largest = drives.flat_map(|d| d.item.within.iter().map(move |i| (i, d))).max_by_key(|(i, _)| i.size);
        let Some((item, drive)) = largest else { return };
        let (size, letter) = (bytes(item.size as f64), &drive.item.name[..1]);
        let text = match self.talk.arabic {
            true => format!("أكبر حاجة هي {} على {letter}، {size}", item.name),
            false => format!("The largest is {} on {letter}, {size}", item.name),
        };
        self.say_aloud(text);
    }

    /// Go into a folder, or show where a file is.
    pub fn open_item(&mut self, row: usize) {
        let folder = match self.disk.here() {
            _ if self.disk.files => false,
            Some(item) => item.within.get(row).is_some_and(|i| i.folder),
            None => self.disk.drives.get(row).is_some_and(|d| !d.busy),
        };
        if folder {
            self.disk.way.push(row);
            self.turn(1.0);
            self.leave_list();
        } else {
            self.show_item(row);
        }
    }

    /// Let Explorer show it.
    pub fn show_item(&mut self, row: usize) {
        if let Some(path) = self.disk.path(Some(row)) {
            system::show_in_folder(&path);
        }
    }

    /// Back to the folder around the open one. Returns false on the first page.
    pub fn leave_folder(&mut self) -> bool {
        let deep = !self.disk.files && self.disk.way.pop().is_some();
        if deep {
            self.turn(-1.0);
            self.leave_list();
        }
        deep
    }

    pub fn show_files(&mut self, files: bool) {
        self.disk.files = files;
        self.leave_list();
    }

    fn leave_list(&mut self) {
        (self.list_y, self.list_to, self.hover_hit) = (0.0, 0.0, None);
        self.hits.clear();
        self.next_frame = Instant::now();
    }
}

// ---------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------

pub fn draw(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();
    small_button(app, c, Hit::DiskBack, icon::LEFT, MARGIN + 14.0, 66.0, p.text);
    let right = page_w - MARGIN;
    match app.disk.here() {
        Some(item) if !app.disk.files => {
            let (size, path) = (bytes(item.size as f64), app.disk.path(None).unwrap_or_default());
            // The end of a long way says more than its start.
            let path = path.to_string_lossy().trim_end_matches('\\').replace('\\', " › ");
            let size_w = c.measure(&size, 13.0, 1) + 2.0;
            let (x, w) = (MARGIN + 38.0, inner - 38.0 - size_w - 12.0);
            let mut shown = path.as_str();
            while c.measure(shown, 14.0, 1) > w {
                let Some((_, rest)) = shown.split_once(" › ") else { break };
                shown = rest;
            }
            c.text(shown, x, 55.0, w, 22.0, 14.0, 1, p.text, Align::Left);
            c.text(&size, right - size_w, 55.5, size_w, 21.0, 13.0, 1, p.text2, Align::Right);
        }
        _ => {
            let choices = [(Hit::DiskFiles(false), l.t("Folders", "المجلدات")), (Hit::DiskFiles(true), l.t("Largest files", "أكبر الملفات"))];
            segments(app, c, &choices, Some(app.disk.files as usize), MARGIN + 36.0, 52.0, inner - 72.0, 28.0, true);
            small_button(app, c, Hit::DiskAgain, icon::RESET, right - 14.0, 66.0, if app.disk.busy() { p.text2 } else { p.text });
        }
    }

    let (top, view) = app.list_area();
    if app.disk.len() == 0 {
        let line = if app.disk.busy() { l.t("Looking…", "جارٍ الفحص…") } else { l.t("Nothing large here", "لا يوجد شيء كبير هنا") };
        return empty(app, c, icon::DISK, line, "", LIST_TOP + 20.0);
    }
    c.clip_view(MARGIN, top, inner, view.min(app.island_h - top));
    let range = list_in_view(app);
    for i in range.start..range.end.min(app.disk.len()) {
        let y = top + i as f32 * PITCH - app.list_y;
        let (from, to) = (y.max(top), (y + PITCH - 4.0).min(top + view));
        if to - from < 1.0 {
            continue;
        }
        let (sign, name, about, size) = match app.disk.here() {
            _ if app.disk.files => {
                let (path, size) = &app.disk.largest[i];
                let folder = path.parent().map(|f| f.to_string_lossy().trim_end_matches('\\').replace('\\', " › ")).unwrap_or_default();
                (icon::FILE, path.file_name().unwrap_or_default().to_string_lossy().into_owned(), folder, *size)
            }
            Some(item) => {
                let item = &item.within[i];
                (if item.folder { icon::FOLDER } else { icon::FILE }, item.name.clone(), String::new(), item.size)
            }
            None => {
                let drive = &app.disk.drives[i];
                let about = if drive.busy { l.t("Looking…", "جارٍ الفحص…").to_string() } else { format!("{} {}", bytes(drive.free as f64), l.t("free", "فارغة")) };
                (icon::DISK, drive.item.name[..2].to_string(), about, drive.item.size)
            }
        };
        let (hit, show, h, cy) = (Hit::DiskItem(i), Hit::DiskShow(i), PITCH - 4.0, y + (PITCH - 4.0) / 2.0);
        let on = app.hover_hit == Some(hit) || app.hover_hit == Some(show);
        c.fill_round(MARGIN, y, inner, h, 12.0, if on { p.control } else { p.card });
        c.icon(sign, MARGIN + 21.0, cy, 15.0, p.text2);
        let size = bytes(size as f64);
        let size_w = c.measure(&size, 13.0, 1) + 2.0;
        let more = if on { 30.0 } else { 0.0 };
        let (x, w) = (MARGIN + 42.0, inner - 42.0 - 14.0 - size_w - 8.0 - more);
        let name_y = if about.is_empty() { cy - 10.0 } else { y + 1.5 };
        c.text(&name, x, name_y, w, 20.0, 13.0, 1, p.text, Align::Left);
        c.text(&about, x, y + 18.5, w, 16.0, 11.0, 0, p.text2, Align::Left);
        c.text(&size, right - 14.0 - more - size_w, cy - 10.5, size_w, 21.0, 13.0, 1, p.text, Align::Right);
        add_hit(app, hit, MARGIN, from, inner, to - from);
        if on {
            row_button(app, c, show, icon::SHOW, p.text2, right - 20.0, cy, from, to);
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, size: u64, within: Vec<Item>) -> Item {
        Item { name: name.into(), size, folder: !within.is_empty(), within }
    }

    #[test]
    fn everything_is_counted_and_only_what_is_large_is_named() {
        let dir = std::env::temp_dir().join(format!("nimbus-disk-{}", std::process::id()));
        let deep = dir.join("العاب").join("one").join("two").join("three");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(dir.join("small")).unwrap();
        // They are not written, so they need no room.
        let make = |path: PathBuf, size: u64| std::fs::File::create(path).unwrap().set_len(size).unwrap();
        make(deep.join("game.pak"), 3 * SMALL);
        make(dir.join("film.mp4"), 2 * SMALL);
        make(dir.join("small").join("note.txt"), 1000);
        let counted = AtomicU64::new(0);
        let all = scan(&dir, "D:\\".into(), 0, &AtomicBool::new(false), &counted);
        assert_eq!((all.size, counted.load(Ordering::Relaxed)), (5 * SMALL + 1000, 5 * SMALL + 1000));
        assert_eq!(all.within.iter().map(|i| (i.name.as_str(), i.folder)).collect::<Vec<_>>(), [("العاب", true), ("film.mp4", false)]);
        let mut files = Vec::new();
        files_in(&all, Path::new("D:\\"), &mut files);
        assert_eq!(files, [(PathBuf::from("D:\\العاب\\one\\two\\three\\game.pak"), 3 * SMALL), (PathBuf::from("D:\\film.mp4"), 2 * SMALL)]);
        assert_eq!(scan(&dir, String::new(), 0, &AtomicBool::new(true), &counted).size, 0, "it was stopped");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_way_to_a_folder_is_kept() {
        let games = item("Games", 90, vec![item("One", 60, vec![item("a.pak", 60, vec![])]), item("b.iso", 30, vec![])]);
        let drive = |name: &str, item: Item| Drive { item: Item { name: name.into(), ..item }, free: 1, busy: false };
        let mut disk = Disk { drives: vec![drive("C:\\", Item::default()), drive("D:\\", item("", 90, vec![games]))], ..Disk::default() };
        assert_eq!((disk.len(), disk.path(None), disk.path(Some(1))), (2, None, Some("D:\\".into())));
        disk.way = vec![1, 0];
        assert_eq!((disk.len(), disk.here().unwrap().name.as_str()), (2, "Games"));
        assert_eq!((disk.path(None), disk.path(Some(1)), disk.path(Some(7))), (Some("D:\\Games".into()), Some("D:\\Games\\b.iso".into()), None));
    }

    #[test]
    #[ignore = "reads all disks of this computer"]
    fn real_disks() {
        for name in drives() {
            let start = Instant::now();
            let all = scan(Path::new(&name), name.clone(), 0, &AtomicBool::new(false), &AtomicU64::new(0));
            println!("{name} {} counted, {} free, {} folders and files, {:?}", bytes(all.size as f64), bytes(free(&name) as f64), all.within.len(), start.elapsed());
            assert!(all.size > 0);
        }
    }
}
