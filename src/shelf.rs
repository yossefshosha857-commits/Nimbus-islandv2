// The shelf: files that are pulled onto the island wait there, and are pulled out
// again into another folder. They stay where they are on the disk until then, so
// the shelf only knows their names.
// shortcut: it is empty after a restart; keep the names in a file if someone asks.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::{Duration, Instant};

use windows::core::{implement, Ref, Result, HRESULT, HSTRING};
use windows::Win32::Foundation::{DRAGDROP_S_DROP, HWND, POINTL};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK,
    DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{BHID_DataObject, DragQueryFileW, ILCreateFromPathW, SHCreateShellItemArrayFromIDLists, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::app::{App, Hit, Panel, H_EMPTY, TILES, TILE_H};
use crate::gfx::{Align, Canvas};
use crate::pages::{list_in_view, program_icon, scroll_bar, small_button, EMPTY_Y};
use crate::programs::Program;
use crate::sensors::bytes;
use crate::theme;
use crate::ui::clip_page;
use crate::util::fade;
use crate::widgets::{add_hit, empty, icon, MARGIN};
use crate::workers::PROGRAM_ICON;

/// More would not be found again.
const MOST: usize = 60;
/// Explorer may still be moving a file when the mouse button is already up.
const MOVING: Duration = Duration::from_millis(1500);

#[derive(Default)]
pub struct Shelf {
    pub items: Vec<Program>,
    /// The mouse holds files above the island.
    pub over: bool,
    /// These are pulled out at the moment.
    out: Option<Vec<u64>>,
    /// When to see which files are still there.
    pub look_at: Option<Instant>,
}

fn item(path: &Path) -> Option<Program> {
    Program::new(&path.file_name().unwrap_or(path.as_os_str()).to_string_lossy(), path.to_str()?)
}

impl Shelf {
    fn put(&mut self, paths: &[PathBuf]) {
        for new in paths.iter().filter_map(|path| item(path)) {
            if self.items.len() < MOST && !self.items.iter().any(|i| i.id == new.id) {
                self.items.push(new);
            }
        }
    }

    fn tidy(&mut self) {
        self.items.retain(Program::exists);
    }
}

impl App {
    /// Files come above the island, or go away again.
    fn files_above(&mut self, over: bool) {
        (self.shelf.over, self.next_frame) = (over, Instant::now());
        if over {
            self.show_page(Panel::Shelf);
        }
    }

    pub fn put_on_shelf(&mut self, paths: &[PathBuf]) {
        self.shelf.put(paths);
        self.files_above(false);
    }

    /// Pull out the one under the mouse, or all of them. The message loop does it,
    /// because Windows keeps it busy until the mouse button is up.
    pub fn pull_out(&mut self, hit: Hit) {
        self.shelf.tidy();
        let ids = self.shelf.items.iter().map(|i| i.id).filter(|id| hit == Hit::ShelfAll || hit == Hit::Shelf(*id));
        self.shelf.out = Some(ids.collect());
        (self.hover_hit, self.next_frame) = (None, Instant::now());
    }

    pub fn tidy_shelf(&mut self) {
        self.shelf.look_at = None;
        self.shelf.tidy();
        self.next_frame = Instant::now();
    }
}

// ---------------------------------------------------------------------------
// Files come in
// ---------------------------------------------------------------------------

fn as_files() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

/// The files that another program lets the mouse carry.
fn files_in(data: &IDataObject) -> Vec<PathBuf> {
    unsafe {
        let Ok(mut held) = data.GetData(&as_files()) else { return Vec::new() };
        let drop = HDROP(held.u.hGlobal.0);
        let files = (0..DragQueryFileW(drop, u32::MAX, None).min(MOST as u32)).map(|i| {
            let mut name = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
            let long = DragQueryFileW(drop, i, Some(&mut name)) as usize;
            PathBuf::from(String::from_utf16_lossy(&name[..long]))
        });
        let files = files.collect();
        ReleaseStgMedium(&mut held);
        files
    }
}

/// Windows tells it about everything that is pulled over the island.
#[implement(IDropTarget)]
struct Door(AtomicPtr<App>);

impl Door_Impl {
    fn app(&self) -> *mut App {
        self.0.load(Ordering::Relaxed)
    }

    /// Only copying is offered. The other program would delete its files if it
    /// heard that they were moved.
    unsafe fn answer(&self, effect: *mut DROPEFFECT) {
        let takes = (*self.app()).shelf.over && (*self.app()).hud.is_none();
        *effect = match *effect {
            _ if !takes => DROPEFFECT_NONE,
            offered if offered.contains(DROPEFFECT_COPY) => DROPEFFECT_COPY,
            offered => offered & DROPEFFECT_LINK,
        };
    }
}

impl IDropTarget_Impl for Door_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            let own = (*self.app()).shelf.out.is_some();
            if !own && data.as_ref().is_some_and(|data| data.QueryGetData(&as_files()).is_ok()) {
                (*self.app()).files_above(true);
            }
            self.answer(effect);
        }
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe { self.answer(effect) };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        unsafe { (*self.app()).files_above(false) };
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            self.answer(effect);
            let files = data.as_ref().filter(|_| (*self.app()).shelf.over).map(files_in).unwrap_or_default();
            (*self.app()).put_on_shelf(&files);
        }
        Ok(())
    }
}

/// # Safety
/// `app` must live as long as the window.
pub unsafe fn open_door(hwnd: HWND, app: *mut App) {
    let door: IDropTarget = Door(AtomicPtr::new(app)).into();
    let _ = RegisterDragDrop(hwnd, &door);
}

// ---------------------------------------------------------------------------
// Files go out
// ---------------------------------------------------------------------------

/// What Explorer itself would let the mouse carry for these files.
fn data(paths: &[&str]) -> Result<IDataObject> {
    unsafe {
        let all: Vec<*mut ITEMIDLIST> = paths.iter().map(|path| ILCreateFromPathW(&HSTRING::from(*path))).filter(|id| !id.is_null()).collect();
        let ids: Vec<*const ITEMIDLIST> = all.iter().map(|id| id.cast_const()).collect();
        let made = SHCreateShellItemArrayFromIDLists(&ids).and_then(|items| items.BindToHandler(None, &BHID_DataObject));
        all.into_iter().for_each(|id| CoTaskMemFree(Some(id as *const _)));
        made
    }
}

// The one in the windows crate does not tell a drop from Esc.
windows_core::link!("shell32.dll" "system" fn SHDoDragDrop(hwnd: HWND, data: *mut core::ffi::c_void, source: *mut core::ffi::c_void, may: DROPEFFECT, done: *mut DROPEFFECT) -> HRESULT);

/// Let the mouse carry the files that the user has begun to pull out. It comes back
/// when the button is up. Until then a timer keeps the island alive.
///
/// # Safety
/// `app` must be the app of this window, and nothing else may use it now.
pub unsafe fn carry(hwnd: HWND, app: *mut App) {
    let Some(ids) = (*app).shelf.out.clone() else { return };
    let paths: Vec<String> = (*app).shelf.items.iter().filter(|i| ids.contains(&i.id)).map(|i| i.target.clone()).collect();
    let _ = ReleaseCapture();
    let (mut done, mut end) = (DROPEFFECT_NONE, HRESULT(0));
    if let Ok(data) = data(&paths.iter().map(String::as_str).collect::<Vec<_>>()) {
        let may = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        SetTimer(Some(hwnd), 1, 15, None);
        end = SHDoDragDrop(hwnd, windows::core::Interface::as_raw(&data), std::ptr::null_mut(), may, &mut done);
        let _ = KillTimer(Some(hwnd), 1);
    }
    let shelf = &mut (*app).shelf;
    shelf.out = None;
    if end == DRAGDROP_S_DROP && done != DROPEFFECT_NONE {
        shelf.items.retain(|i| !ids.contains(&i.id));
    }
    // Explorer does not say it when it has moved them.
    shelf.look_at = Some(Instant::now() + MOVING);
    (*app).next_frame = Instant::now();
}

// ---------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------

/// Height of one download above the files, and of the way to the disks below them.
const LOADING_H: f32 = 34.0;
const DISK_H: f32 = 30.0;

/// Room for what is downloaded now.
pub fn above(app: &App) -> f32 {
    app.loading.len().min(3) as f32 * LOADING_H
}

pub fn height(app: &App) -> f32 {
    let files = if app.shelf.items.is_empty() { H_EMPTY } else { app.list_area().0 - above(app) + app.list_height().min(app.list_area().1) + 10.0 };
    above(app) + files + DISK_H + 2.0
}

pub fn draw(app: &mut App, c: &mut Canvas) {
    let (p, l) = (app.palette, app.settings.language);
    let (page_w, inner) = app.widths();
    for (i, loading) in app.loading.clone().iter().take(3).enumerate() {
        let y = 52.0 + i as f32 * LOADING_H;
        c.fill_round(MARGIN, y, inner, LOADING_H - 4.0, 12.0, p.card);
        c.icon(icon::DOWNLOAD, MARGIN + 17.0, y + 15.0, 13.0, p.accent);
        let state = format!("{}  ·  {}/s", bytes(loading.size as f64), bytes(loading.speed));
        let state_w = c.measure(&state, 12.0, 1) + 2.0;
        let name = if loading.name.is_empty() { l.t("Download", "تحميل") } else { &loading.name };
        c.text(name, MARGIN + 34.0, y + 5.0, inner - 34.0 - state_w - 22.0, 20.0, 12.5, 1, p.text, Align::Left);
        c.text(&state, page_w - MARGIN - 12.0 - state_w, y + 5.0, state_w, 20.0, 12.0, 1, p.text2, Align::Right);
    }
    let (above, end) = (above(app), app.page_height());
    let y = end - DISK_H - 8.0;
    let on = app.hover_hit == Some(Hit::Tab(Panel::Disk));
    c.fill_round(MARGIN, y, inner, DISK_H, 12.0, if on { p.control } else { p.card });
    c.icon(icon::DISK, MARGIN + 17.0, y + DISK_H / 2.0, 13.0, p.text2);
    c.text(l.t("What fills the disks?", "ما الذي يملأ الأقراص؟"), MARGIN + 34.0, y + 5.0, inner - 70.0, 20.0, 12.5, 1, p.text, Align::Left);
    c.icon(icon::RIGHT, page_w - MARGIN - 16.0, y + DISK_H / 2.0, 10.0, p.text2);
    add_hit(app, Hit::Tab(Panel::Disk), MARGIN, y, inner, DISK_H);
    let end = y - 6.0;
    if app.shelf.over {
        let y = 52.0 + above;
        c.fill_round(MARGIN, y, inner, end - y, 16.0, fade(p.accent, 0.12));
        c.stroke_round(MARGIN + 0.7, y + 0.7, inner - 1.4, end - y - 1.4, 15.3, 1.4, p.accent);
    }
    if app.shelf.items.is_empty() {
        let hint = l.t("Then pull them out into any folder", "ثم اسحبها إلى أي مجلد");
        return empty(app, c, icon::BOX, l.t("Drop files here", "أفلت الملفات هنا"), hint, EMPTY_Y + above);
    }

    // All of them at once, and the way to empty the shelf.
    let all = app.shelf.items.len();
    let w = inner - 34.0;
    let on = app.hover_hit == Some(Hit::ShelfAll);
    c.fill_round(MARGIN, 52.0 + above, w, 28.0, 14.0, if on { p.control_hover } else { p.control });
    let line = format!("{}  ·  {}", l.files(all), l.t("Pull them out together", "اسحبها كلها معًا"));
    c.text(if all == 1 { l.t("Pull it into a folder", "اسحبه إلى مجلد") } else { &line }, MARGIN + 10.0, 56.0 + above, w - 20.0, 20.0, 12.0, 1, p.text, Align::Center);
    add_hit(app, Hit::ShelfAll, MARGIN, 52.0 + above, w, 28.0);
    small_button(app, c, Hit::ShelfClear, icon::TRASH, page_w - MARGIN - 14.0, 66.0 + above, p.text);

    let (range, (top, view), tile_w) = (list_in_view(app), app.list_area(), inner / TILES as f32);
    c.clip_view(MARGIN, top, inner, view.min(app.island_h - top));
    for i in range.start * TILES..(range.end * TILES).min(all) {
        let (x, y) = (MARGIN + (i % TILES) as f32 * tile_w, top + (i / TILES) as f32 * TILE_H - app.list_y);
        let (from, to) = (y.max(top), (y + TILE_H).min(top + view));
        if to - from < 1.0 {
            continue;
        }
        let file = app.shelf.items[i].clone();
        let (hit, remove) = (Hit::Shelf(file.id), Hit::ShelfRemove(file.id));
        let hovered = app.hover_hit == Some(hit) || app.hover_hit == Some(remove);
        if hovered {
            c.fill_round(x + 2.0, y, tile_w - 4.0, TILE_H - 4.0, 14.0, p.control);
        }
        add_hit(app, hit, x, from, tile_w, to - from);
        program_icon(app, c, &file, true, x + (tile_w - PROGRAM_ICON.1) / 2.0, y + 7.0);
        c.text(&file.name, x + 5.0, y + 51.0, tile_w - 10.0, 17.0, 11.0, 0, p.text, Align::Center);
        if hovered {
            let (cx, cy, on) = (x + tile_w - 13.0, y + 11.0, app.hover_hit == Some(remove));
            c.fill_circle(cx, cy, 8.5, if on { p.red } else { p.control_hover });
            c.icon(icon::CLOSE, cx, cy, 7.5, if on { theme::on(p.red) } else { p.text });
            let (from, to) = ((y - 1.0).max(top), (y + 23.0).min(top + view));
            if to > from {
                add_hit(app, remove, x + tile_w - 26.0, from, 25.0, to - from);
            }
        }
    }
    clip_page(app, c);
    scroll_bar(app, c);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Ole::OleInitialize;

    #[test]
    fn files_go_in_and_out_as_explorer_does_it() {
        let _ = unsafe { OleInitialize(None) };
        let folder = std::env::temp_dir().join(format!("nimbus-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let files = ["one.txt", "صورة 2.png"].map(|name| folder.join(name));
        files.iter().for_each(|file| std::fs::write(file, "x").unwrap());

        let names = files.each_ref().map(|file| file.to_str().unwrap());
        let carried = data(&names).unwrap();
        // Windows writes the short names of folders in full.
        let came = files_in(&carried);
        assert!(came.iter().map(|f| f.file_name()).eq(files.iter().map(|f| f.file_name())) && came.iter().all(|f| f.exists()));

        let mut shelf = Shelf::default();
        shelf.put(&files);
        shelf.put(&files[..1]);
        assert_eq!(shelf.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["one.txt", "صورة 2.png"], "each only once");
        // Someone has moved one of them.
        std::fs::remove_file(&files[0]).unwrap();
        shelf.tidy();
        assert_eq!(shelf.items.len(), 1);
        std::fs::remove_dir_all(&folder).unwrap();
        shelf.tidy();
    }
}
