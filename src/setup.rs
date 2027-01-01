// The window that installs the island. The setup file starts this program with
// `--setup` and its own path. The user chooses a folder here, and then the setup
// file does the work without a window of its own: `/S /D=folder`.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, VIRTUAL_KEY, VK_ESCAPE, VK_RETURN, VK_SPACE, VK_TAB};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::RectF;
use crate::gfx::{Align, Canvas, GdiTarget, Picture};
use crate::settings::{self, Language, Settings};
use crate::text::Fonts;
use crate::theme::{Body, Decor, Glow, Look, Palette};
use crate::util::{argb, fade, rgb, smoothstep, wide};
use crate::widgets::icon;
use crate::PAD;

const W: f32 = 600.0;
const H: f32 = 430.0;
/// The folder that is made inside of the one that the user chooses.
const NAME: &str = "Nimbus Island";
const EXE: &str = "NimbusIsland.exe";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Must match UNINSTALL_KEY in tools\installer.nsi.
const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\NimbusIsland");
/// The ring turns at least so long, or it would only flash.
const LEAST: Duration = Duration::from_millis(900);
const APPEAR: f32 = 0.35;

const NIGHT: u32 = rgb(16, 17, 30);
const LOOK: Look = Look {
    body: Body::Paint {
        top: rgb(26, 28, 52),
        bottom: rgb(13, 13, 22),
        glows: &[
            Glow { at: (0.5, 0.0), size: (0.75, 0.62), color: argb(150, 72, 120, 255) },
            Glow { at: (0.95, 1.0), size: (0.6, 0.6), color: argb(80, 130, 70, 230) },
        ],
    },
    line: argb(70, 255, 255, 255),
    line_w: 1.0,
    corner: 100.0,
    text: rgb(250, 250, 252),
    light: false,
    mono: false,
    decor: Decor::None,
    accent: rgb(96, 165, 255),
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    Close,
    English,
    Arabic,
    Folder,
    Install,
    Open,
}

enum Step {
    /// Asked before anything else, unless a version is there and its language with it.
    Language,
    Ready,
    Working(Child, Instant),
    Done,
}

#[derive(Clone, Copy, PartialEq)]
enum Trouble {
    NoAccess,
    Failed,
}

struct Setup {
    hwnd: HWND,
    /// The setup file.
    file: PathBuf,
    folder: PathBuf,
    /// The version that is there already.
    old: Option<String>,
    language: Language,
    step: Step,
    trouble: Option<Trouble>,
    hits: Vec<(Act, RectF)>,
    hover: Option<Act>,
    /// Reached with the Tab key.
    focus: Option<Act>,
    /// When what is shown now has come.
    since: Instant,
    scale: f32,
    target: GdiTarget,
    fonts: Fonts,
    picture: Option<Picture>,
    dirty: bool,
}

/// The island gets a folder of its own, wherever the user wants it.
fn folder_in(chosen: &Path) -> PathBuf {
    let own = chosen.file_name().is_some_and(|name| name.eq_ignore_ascii_case(NAME));
    if own { chosen.to_path_buf() } else { chosen.join(NAME) }
}

/// Can the user write there without an administrator?
fn can_write(folder: &Path) -> bool {
    let new = !folder.exists();
    if std::fs::create_dir_all(folder).is_err() {
        return false;
    }
    // Never truncate or remove a file already in the chosen folder.
    let done = (0..16).find_map(|i| {
        let test = folder.join(format!("nimbus-setup-{}-{i}.tmp", std::process::id()));
        match std::fs::File::create_new(&test) {
            Ok(file) => {
                drop(file);
                Some(std::fs::remove_file(test).is_ok())
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => None,
            Err(_) => Some(false),
        }
    }).unwrap_or(false);
    if new {
        // Only an empty folder goes. Nothing is left if the user stops here.
        let _ = std::fs::remove_dir(folder);
    }
    done
}

/// What the installer has written down about the version that is there.
fn installed(name: PCWSTR) -> Option<String> {
    let mut text = [0u16; 1024];
    let mut size = std::mem::size_of_val(&text) as u32;
    let to = Some(text.as_mut_ptr().cast());
    let found = unsafe { RegGetValueW(HKEY_CURRENT_USER, KEY, name, RRF_RT_REG_SZ, None, to, Some(&mut size)) };
    let text = String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1).min(1023)]);
    (found.is_ok() && !text.is_empty()).then_some(text)
}

fn usual_folder() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
    local.join("Programs").join(NAME)
}

fn ask_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
        dialog.SetTitle(&HSTRING::from(title)).ok()?;
        dialog.Show(Some(owner)).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const _));
        path.map(PathBuf::from)
    }
}

/// The start and the end of a path that is too long for its place.
fn shortened(path: &str, fits: &mut dyn FnMut(&str) -> bool) -> String {
    if fits(path) {
        return path.into();
    }
    let parts: Vec<&str> = path.split('\\').collect();
    for from in 2..parts.len() {
        let short = format!("{}\\…\\{}", parts[0], parts[from..].join("\\"));
        if fits(&short) {
            return short;
        }
    }
    format!("…\\{}", parts.last().unwrap_or(&""))
}

impl Setup {
    fn new(hwnd: HWND, file: PathBuf, folder: PathBuf, old: Option<String>, language: Language, scale: f32) -> Option<Setup> {
        let step = if old.is_none() { Step::Language } else { Step::Ready };
        Some(Setup {
            hwnd,
            file,
            folder,
            old,
            language,
            step,
            trouble: None,
            hits: Vec::new(),
            hover: None,
            focus: None,
            since: Instant::now(),
            scale,
            target: GdiTarget::new(8, 8)?,
            fonts: Fonts::new(),
            picture: Picture::from_bytes(include_bytes!("../assets/icon.png")),
            dirty: true,
        })
    }

    fn t(&self, english: &'static str, arabic: &'static str) -> &'static str {
        self.language.t(english, arabic)
    }

    fn show(&mut self, step: Step) {
        (self.step, self.since, self.focus, self.dirty) = (step, Instant::now(), None, true);
    }

    fn act(&mut self, act: Act) {
        self.dirty = true;
        match act {
            Act::Close => unsafe { PostQuitMessage(0) },
            Act::English => self.speak(Language::English),
            Act::Arabic => self.speak(Language::Arabic),
            Act::Folder => {
                let title = self.t("Where should Nimbus Island go?", "أين تريد Nimbus Island؟");
                if let Some(chosen) = ask_folder(self.hwnd, title) {
                    (self.folder, self.trouble) = (folder_in(&chosen), None);
                }
            }
            Act::Install => self.install(),
            Act::Open => {
                let _ = Command::new(self.folder.join(EXE)).current_dir(&self.folder).spawn();
                unsafe { PostQuitMessage(0) };
            }
        }
    }

    /// The island speaks the language of this window. Until it is installed nothing is
    /// written, because the old one may still run and save its own.
    fn speak(&mut self, language: Language) {
        self.language = language;
        match self.step {
            Step::Language => self.show(Step::Ready),
            Step::Done => settings::keep_language(language),
            _ => {}
        }
    }

    fn install(&mut self) {
        if !can_write(&self.folder) {
            self.trouble = Some(Trouble::NoAccess);
            return;
        }
        // NSIS wants the folder last and without quotes, also with spaces in it.
        let folder = format!("/D={}", self.folder.display());
        match Command::new(&self.file).raw_arg("/S").raw_arg(folder).spawn() {
            Ok(child) => {
                self.trouble = None;
                self.show(Step::Working(child, Instant::now()));
            }
            Err(_) => self.trouble = Some(Trouble::Failed),
        }
    }

    /// Is the setup file ready?
    fn look(&mut self) {
        let Step::Working(child, begun) = &mut self.step else { return };
        if begun.elapsed() < LEAST {
            return;
        }
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(code)) if code.success() && self.folder.join(EXE).is_file() => {
                self.show(Step::Done);
                self.speak(self.language);
            }
            _ => {
                self.trouble = Some(Trouble::Failed);
                self.show(Step::Ready);
            }
        }
    }

    fn moves(&self) -> bool {
        matches!(self.step, Step::Working(..)) || self.since.elapsed().as_secs_f32() < APPEAR
    }

    fn act_at(&self, x: f32, y: f32) -> Option<Act> {
        self.hits.iter().rev().find(|(_, r)| r.contains(x, y)).map(|(act, _)| *act)
    }

    fn on_key(&mut self, key: VIRTUAL_KEY) {
        match key {
            VK_ESCAPE if !matches!(self.step, Step::Working(..)) => self.act(Act::Close),
            VK_RETURN | VK_SPACE => {
                let main = match self.step {
                    Step::Language => Some(if self.language.rtl() { Act::Arabic } else { Act::English }),
                    Step::Ready => Some(Act::Install),
                    Step::Done => Some(Act::Open),
                    Step::Working(..) => None,
                };
                if let Some(act) = self.focus.or(main) {
                    self.act(act);
                }
            }
            VK_TAB if !self.hits.is_empty() => {
                let at = self.focus.and_then(|f| self.hits.iter().position(|(act, _)| *act == f));
                self.focus = Some(self.hits[at.map_or(0, |i| (i + 1) % self.hits.len())].0);
                self.dirty = true;
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------

    fn hit(&mut self, c: &mut Canvas, act: Act, x: f32, y: f32, w: f32, h: f32) {
        if self.focus == Some(act) {
            c.stroke_round(x - 3.0, y - 3.0, w + 6.0, h + 6.0, h / 2.0 + 3.0, 1.5, argb(200, 255, 255, 255));
        }
        self.hits.push((act, RectF::new(c.place(x, w), y, w, h)));
    }

    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, c: &mut Canvas, p: Palette, act: Act, label: &str, main: bool, x: f32, y: f32, w: f32, h: f32) {
        let hovered = self.hover == Some(act);
        let (fill, text) = match main {
            true => (if hovered { fade(p.accent, 0.86) } else { p.accent }, p.on_accent),
            false => (if hovered { p.control_hover } else { p.control }, p.text),
        };
        c.fill_round(x, y, w, h, h / 2.0, fill);
        c.text(label, x, y + (h - 24.0) / 2.0, w, 24.0, if h > 38.0 { 15.0 } else { 12.5 }, 1, text, Align::Center);
        self.hit(c, act, x, y, w, h);
    }

    fn draw(&mut self, c: &mut Canvas) {
        let p = Palette::of(NIGHT, &LOOK);
        let coming = smoothstep(self.since.elapsed().as_secs_f32() / APPEAR);
        self.hits.clear();
        c.round_top = true;
        c.ox = PAD;
        c.oy = PAD;
        c.panel(&LOOK, None, 0.0, 0.0, W, H, 30.0, 1.0, 1.0, false);
        // While it asks for the language, the window looks the same in both.
        let asks = matches!(self.step, Step::Language);
        c.mirror = (self.language.rtl() && !asks).then_some(W);

        // The language on one side, and the way out on the other.
        let (x, y, w, h) = (20.0, 20.0, 150.0, 28.0);
        let languages = [(Act::English, "English", Language::English), (Act::Arabic, "العربية", Language::Arabic)];
        if !asks {
            c.fill_round(x, y, w, h, h / 2.0, p.control);
        }
        for (i, (act, name, own)) in languages.into_iter().enumerate().filter(|_| !asks) {
            let (left, cell) = (x + 2.0 + i as f32 * (w - 4.0) / 2.0, (w - 4.0) / 2.0);
            if self.language == own {
                c.fill_round(left, y + 2.0, cell, h - 4.0, (h - 4.0) / 2.0, p.marker);
            }
            let color = if self.language == own || self.hover == Some(act) { p.text } else { p.text2 };
            c.text(name, left, y + 4.0, cell, 20.0, 12.0, 1, color, Align::Center);
            self.hit(c, act, left, y, cell, h);
        }
        if !matches!(self.step, Step::Working(..)) {
            if self.hover == Some(Act::Close) {
                c.fill_circle(W - 34.0, 34.0, 14.0, p.control_hover);
            }
            c.icon(icon::CLOSE, W - 34.0, 34.0, 11.0, p.text);
            self.hit(c, Act::Close, W - 48.0, 20.0, 28.0, 28.0);
        }

        if let Some(picture) = &self.picture {
            c.draw_picture(picture, (W - 84.0) / 2.0, 62.0, 84.0, 84.0);
        }
        // What belongs to this step comes from a little below.
        c.alpha = coming;
        c.oy = PAD + 10.0 * (1.0 - coming);
        let (title, below) = match (&self.step, &self.old) {
            (Step::Language, _) => (NAME.into(), "Choose your language".to_string()),
            (Step::Done, _) => (self.t("Ready", "جاهز").to_string(), self.t("It is at the top of your screen", "ستجده أعلى الشاشة").to_string()),
            (Step::Working(..), _) => (NAME.into(), self.t("Just a moment", "لحظة واحدة").to_string()),
            (Step::Ready, Some(old)) if old == VERSION => (NAME.into(), self.t("Installs this version again. Your settings stay.", "يعيد تثبيت هذا الإصدار، وتبقى إعداداتك.").to_string()),
            (Step::Ready, Some(old)) => (NAME.into(), match self.language {
                Language::English => format!("Takes the place of version {old}. Your settings stay."),
                Language::Arabic => format!("يحل محل الإصدار {old}، وتبقى إعداداتك."),
            }),
            (Step::Ready, None) => (NAME.into(), self.t("A small island at the top of your screen", "جزيرة صغيرة أعلى الشاشة").to_string()),
        };
        c.text(&title, 20.0, 158.0, W - 40.0, 36.0, 26.0, 1, p.text, Align::Center);
        c.text(&below, 20.0, 196.0, W - 40.0, 22.0, 13.5, 0, p.text2, Align::Center);

        match &self.step {
            Step::Language => {
                c.text("اختر لغتك", 20.0, 219.0, W - 40.0, 22.0, 13.5, 0, p.text2, Align::Center);
                for (i, (act, name, own)) in languages.into_iter().enumerate() {
                    // The one of Windows has the colour, and Enter takes it.
                    self.button(c, p, act, name, self.language == own, W / 2.0 - 220.0 + i as f32 * 228.0, 272.0, 212.0, 60.0);
                }
            }
            Step::Ready => self.draw_ready(c, p),
            Step::Working(_, begun) => {
                let turn = begun.elapsed().as_secs_f32() * 300.0;
                c.stroke_circle(W / 2.0, 292.0, 24.0, 3.5, p.track);
                c.arc(W / 2.0, 292.0, 24.0, 3.5, turn % 360.0 - 90.0, 100.0, p.accent);
            }
            Step::Done => {
                c.fill_circle(W / 2.0, 268.0, 23.0, p.accent);
                c.icon(icon::ADDED, W / 2.0, 268.0, 19.0, p.on_accent);
                let (open, close) = (self.t("Open", "فتح"), self.t("Close", "إغلاق"));
                self.button(c, p, Act::Open, open, true, W / 2.0 - 176.0, 326.0, 212.0, 46.0);
                self.button(c, p, Act::Close, close, false, W / 2.0 + 48.0, 326.0, 128.0, 46.0);
            }
        }
        (c.alpha, c.oy) = (1.0, PAD);
        let by = self.t(crate::AUTHOR, crate::AUTHOR_ARABIC);
        c.text(&format!("{VERSION}  ·  {by}"), 20.0, H - 36.0, W - 40.0, 18.0, 11.0, 0, p.text3, Align::Center);
        c.mirror = None;
    }

    fn draw_ready(&mut self, c: &mut Canvas, p: Palette) {
        let (x, y, w, h) = (44.0, 238.0, W - 88.0, 56.0);
        c.fill_round(x, y, w, h, 18.0, p.card);
        c.stroke_round(x + 0.5, y + 0.5, w - 1.0, h - 1.0, 17.5, 1.0, p.hair);
        c.icon(icon::FOLDER, x + 28.0, y + h / 2.0, 17.0, p.accent);
        let (text_x, text_w) = (x + 52.0, w - 52.0 - 106.0);
        c.text(self.t("Folder", "المجلد"), text_x, y + 9.0, text_w, 18.0, 11.5, 0, p.text2, Align::Left);
        let path = shortened(&self.folder.display().to_string(), &mut |s| c.measure(s, 13.0, 1) <= text_w);
        c.text(&path, text_x, y + 27.0, text_w, 20.0, 13.0, 1, p.text, Align::Left);
        let change = self.t("Change", "تغيير");
        self.button(c, p, Act::Folder, change, false, x + w - 96.0, y + 13.0, 84.0, 30.0);
        let label = match (&self.old, self.trouble) {
            (_, Some(Trouble::Failed)) => self.t("Try again", "حاول مرة أخرى"),
            (Some(old), _) if old != VERSION => self.t("Update", "تحديث"),
            _ => self.t("Install", "تثبيت"),
        };
        self.button(c, p, Act::Install, label, true, W / 2.0 - 110.0, 326.0, 220.0, 46.0);
        if let Some(trouble) = self.trouble {
            let line = match trouble {
                Trouble::NoAccess => self.t("Windows does not let you write there. Choose another folder.", "لا يسمح ويندوز بالكتابة هنا. اختر مجلدًا آخر."),
                Trouble::Failed => self.t("It did not work. Close Nimbus Island and try again.", "لم ينجح التثبيت. أغلق Nimbus Island وحاول مرة أخرى."),
            };
            c.text(line, 20.0, 299.0, W - 40.0, 20.0, 12.5, 1, p.red, Align::Center);
        }
    }

    fn paint(&mut self) {
        let size = |logical: f32| ((logical + PAD * 2.0) * self.scale).ceil() as i32;
        let (w, h) = (size(W), size(H));
        if self.target.max_w != w || self.target.max_h != h {
            match GdiTarget::new(w, h) {
                Some(target) => self.target = target,
                None => return,
            }
        }
        self.target.clear(w, h);
        self.target.set_transform(self.scale, 0.0, 0.0);
        let fonts: *mut Fonts = &mut self.fonts;
        let mut c = self.target.canvas(fonts, 0.0);
        self.draw(&mut c);
        self.dirty = false;
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (size, from) = (SIZE { cx: w, cy: h }, POINT::default());
        unsafe {
            let _ = UpdateLayeredWindow(self.hwnd, None, None, Some(&size), Some(self.target.hdc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let setup = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Setup;
    if setup.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let scale = (*setup).scale;
    let place = |v: isize| v as i16 as f32 / scale - PAD;
    let (x, y) = (place(lparam.0), place(lparam.0 >> 16));
    match msg {
        WM_MOUSEMOVE => {
            let hover = (*setup).act_at(x, y);
            if hover != (*setup).hover {
                ((*setup).hover, (*setup).dirty) = (hover, true);
            }
        }
        WM_LBUTTONDOWN if (*setup).act_at(x, y).is_none() => {
            // Everything that is no button moves the window.
            let _ = ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
        }
        WM_LBUTTONUP => {
            if let Some(act) = (*setup).act_at(x, y) {
                (*setup).act(act);
            }
        }
        WM_KEYDOWN => (*setup).on_key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_DPICHANGED => {
            ((*setup).scale, (*setup).dirty) = ((wparam.0 & 0xFFFF) as f32 / 96.0, true);
            let to = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, to.left, to.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        // Closing it now would leave half an island behind.
        WM_CLOSE if matches!((*setup).step, Step::Working(..)) => {}
        WM_CLOSE => PostQuitMessage(0),
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    LRESULT(0)
}

/// `file` is the setup file that has started this program.
pub fn run(file: PathBuf) -> Option<()> {
    const CLASS: PCWSTR = w!("NimbusIslandSetup");
    let old = installed(w!("DisplayVersion"));
    let folder = installed(w!("InstallLocation")).map_or_else(usual_folder, PathBuf::from);
    unsafe {
        let module = HINSTANCE(GetModuleHandleW(None).ok()?.0);
        // The icon in app.rc.
        let icon = LoadIconW(Some(module), PCWSTR(1 as *const u16)).unwrap_or_default();
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: module,
            hIcon: icon,
            hIconSm: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let title = wide("Nimbus Island Setup");
        let style = WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX;
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_APPWINDOW, CLASS, PCWSTR(title.as_ptr()), style, 0, 0, 10, 10, None, None, Some(module), None).ok()?;
        let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
        // The one of the island that is there, or else the one of Windows.
        let language = Settings::load().language;
        let mut setup = Box::new(Setup::new(hwnd, file, folder, old, language, scale)?);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut *setup as *mut Setup as isize);
        let screen = crate::primary_work_area();
        let middle = |from: i32, to: i32, size: f32| (from + to - ((size + PAD * 2.0) * scale) as i32) / 2;
        let (left, top) = (middle(screen.left, screen.right, W), middle(screen.top, screen.bottom, H));
        let _ = SetWindowPos(hwnd, None, left, top, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
        setup.paint();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);

        // Messages are handled through the pointer in the window, so this is one too.
        let setup: *mut Setup = &mut *setup;
        let mut msg = MSG::default();
        'open: loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    break 'open;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            (*setup).look();
            if (*setup).dirty || (*setup).moves() {
                (*setup).paint();
            }
            let wait = if (*setup).moves() { 12 } else { u32::MAX };
            MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = DestroyWindow(hwnd);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_island_gets_its_own_folder() {
        assert_eq!(folder_in(Path::new("D:\\")), Path::new("D:\\Nimbus Island"));
        assert_eq!(folder_in(Path::new("D:\\Apps")), Path::new("D:\\Apps\\Nimbus Island"));
        assert_eq!(folder_in(Path::new("D:\\nimbus island")), Path::new("D:\\nimbus island"));
    }

    #[test]
    fn a_folder_is_tried_and_left_as_it_was() {
        let base = std::env::temp_dir().join(format!("nimbus-setup-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let new = base.join(NAME);
        assert!(can_write(&new) && !new.exists());
        std::fs::create_dir(&new).unwrap();
        std::fs::write(new.join("mine.txt"), "x").unwrap();
        assert!(can_write(&new) && new.join("mine.txt").exists() && std::fs::read_dir(&new).unwrap().count() == 1);
        let old = new.join("nimbus-setup.tmp");
        let collision = new.join(format!("nimbus-setup-{}-0.tmp", std::process::id()));
        std::fs::write(&old, "old").unwrap();
        std::fs::write(&collision, "mine").unwrap();
        assert!(can_write(&new));
        assert_eq!(std::fs::read(old).unwrap(), b"old");
        assert_eq!(std::fs::read(collision).unwrap(), b"mine");
        // A file stands where the folder should be.
        assert!(!can_write(&new.join("mine.txt")));
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_long_path_keeps_its_ends() {
        let path = "C:\\Users\\Somebody\\AppData\\Local\\Programs\\Nimbus Island";
        assert_eq!(shortened(path, &mut |s| s.len() < 99), path);
        assert_eq!(shortened(path, &mut |s| s.chars().count() <= 27), "C:\\…\\Programs\\Nimbus Island");
        assert_eq!(shortened(path, &mut |_| false), "…\\Nimbus Island");
    }

    #[test]
    fn a_new_user_chooses_the_language_first() {
        crate::gfx::start_for_tests();
        let begin = |old: Option<&str>| Setup::new(HWND::default(), PathBuf::new(), PathBuf::new(), old.map(Into::into), Language::English, 1.0).unwrap();
        assert!(matches!(begin(Some("5.4.0")).step, Step::Ready), "an update knows it already");
        let mut setup = begin(None);
        setup.paint();
        let acts: Vec<Act> = setup.hits.iter().map(|(act, _)| *act).collect();
        assert_eq!(acts, [Act::Close, Act::English, Act::Arabic]);
        setup.act(Act::Arabic);
        assert!(matches!(setup.step, Step::Ready) && setup.language == Language::Arabic);
        let mut setup = begin(None);
        setup.on_key(VK_RETURN);
        assert!(matches!(setup.step, Step::Ready) && setup.language == Language::English);
    }

    /// The language reaches the settings once the setup file is ready, and not before.
    /// It writes them, so give it an `APPDATA` of its own.
    #[test]
    #[ignore]
    fn live_language() {
        crate::gfx::start_for_tests();
        let folder = PathBuf::from(std::env::var("APPDATA").unwrap());
        assert!(!settings::settings_path().exists(), "these are the settings of someone");
        std::fs::write(folder.join(EXE), "").unwrap();
        let mut setup = Setup::new(HWND::default(), PathBuf::new(), folder, None, Language::English, 1.0).unwrap();
        setup.act(Act::Arabic);
        let run = |code| Step::Working(Command::new("cmd").args(["/c", "exit", code]).spawn().unwrap(), Instant::now() - LEAST);
        for (code, written) in [("1", false), ("0", true)] {
            setup.step = run(code);
            while matches!(setup.step, Step::Working(..)) {
                std::thread::sleep(Duration::from_millis(20));
                setup.look();
            }
            assert_eq!(settings::settings_path().exists(), written);
        }
        assert_eq!(Settings::load(), Settings { language: Language::Arabic, ..Settings::parse("") });
        setup.act(Act::English);
        assert_eq!(Settings::load().language, Language::English, "changed on the last page");
        setup.act(Act::Arabic);
    }

    /// Presses "Install" for the setup file `SETUP_FILE` and the folder `SETUP_FOLDER`.
    /// It writes the language into the settings, so give it an `APPDATA` of its own.
    #[test]
    #[ignore]
    fn live_install() {
        crate::gfx::start_for_tests();
        let [file, folder] = ["SETUP_FILE", "SETUP_FOLDER"].map(|name| PathBuf::from(std::env::var(name).unwrap()));
        let mut setup = Setup::new(HWND::default(), file, folder.clone(), None, Language::Arabic, 1.0).unwrap();
        setup.act(Act::Install);
        while matches!(setup.step, Step::Working(..)) {
            std::thread::sleep(Duration::from_millis(20));
            setup.look();
        }
        assert!(matches!(setup.step, Step::Done) && setup.trouble.is_none() && folder.join(EXE).is_file());
        assert_eq!(Settings::load().language, Language::Arabic);
    }

    /// Draws every step into the folder `SETUP_SHOTS`.
    #[test]
    #[ignore]
    fn draw_setup() {
        crate::gfx::start_for_tests();
        let dir = PathBuf::from(std::env::var("SETUP_SHOTS").unwrap());
        for language in [Language::English, Language::Arabic] {
            for name in ["language", "first", "update", "trouble", "working", "done"] {
                let child = || Command::new("cmd").args(["/c", "exit"]).spawn().unwrap();
                let folder = PathBuf::from("C:\\Users\\Name\\AppData\\Local\\Programs\\Nimbus Island");
                let old = (name != "first").then(|| "4.5.0".into());
                let mut setup = Setup::new(HWND::default(), PathBuf::new(), folder, old, language, 1.5).unwrap();
                setup.since = Instant::now() - Duration::from_secs(2);
                setup.trouble = (name == "trouble").then_some(Trouble::NoAccess);
                setup.step = match name {
                    "language" => Step::Language,
                    "working" => Step::Working(child(), Instant::now() - Duration::from_millis(400)),
                    "done" => Step::Done,
                    _ => Step::Ready,
                };
                setup.paint();
                for (i, (act, a)) in setup.hits.iter().enumerate() {
                    assert!(a.x >= 0.0 && a.y >= 0.0 && a.x + a.w <= W && a.y + a.h <= H, "{act:?}");
                    let apart = |b: &RectF| a.x + a.w <= b.x + 0.1 || b.x + b.w <= a.x + 0.1 || a.y + a.h <= b.y || b.y + b.h <= a.y;
                    assert!(setup.hits[i + 1..].iter().all(|(_, b)| apart(b)), "{act:?} covers another");
                }
                let (w, h) = (setup.target.max_w, setup.target.max_h);
                let pixels = unsafe { std::slice::from_raw_parts(setup.target.bits, (w * h * 4) as usize) };
                let mut file = b"BM".to_vec();
                file.extend((54 + pixels.len() as u32).to_le_bytes());
                file.extend([0; 4]);
                for n in [54u32, 40, w as u32, -h as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
                    file.extend(n.to_le_bytes());
                }
                // On a light desktop, as it is on the screen.
                file.extend(pixels.chunks(4).flat_map(|p| [0, 1, 2, 3].map(|i| if i == 3 { 255 } else { (p[i] as u32 + 225 * (255 - p[3] as u32) / 255).min(255) as u8 })));
                let tag = if language.rtl() { "ar" } else { "en" };
                std::fs::write(dir.join(format!("{tag}-{name}.bmp")), file).unwrap();
            }
        }
    }
}
