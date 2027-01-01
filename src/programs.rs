// The apps that the user opens from the island, and everything that is installed
// and can be added to them. Windows starts them. The island only asks for it.

use std::collections::hash_map::DefaultHasher;
use std::ffi::c_void;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use windows::core::{w, Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FileOpenDialog, IEnumShellItems, IFileOpenDialog, IShellItem, IShellItemImageFactory, IShellLinkW,
    SHCreateItemFromParsingName, ShellLink, FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
    FOS_NODEREFERENCELINKS, SIGDN, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_CROPTOSQUARE,
    SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

use crate::gfx::Picture;
use crate::settings::settings_path;
use crate::system;

/// Where Windows keeps everything that is in the start menu.
const START_MENU: &str = "shell:AppsFolder";

#[derive(Clone, PartialEq, Debug)]
pub struct Program {
    pub id: u64,
    pub name: String,
    /// A file, or a place in the start menu.
    pub target: String,
}

impl Program {
    pub fn new(name: &str, target: &str) -> Option<Program> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        // The target stands between quotation marks when Windows is asked to open it.
        let fine = !target.is_empty() && !target.contains('"') && !target.chars().any(char::is_control);
        let mut h = DefaultHasher::new();
        target.to_lowercase().hash(&mut h);
        (fine && !name.is_empty()).then(|| Program { id: h.finish(), name, target: target.to_string() })
    }

    fn from_file(path: &Path) -> Option<Program> {
        Program::new(&path.file_stem()?.to_string_lossy(), path.to_str()?)
    }

    pub fn exists(&self) -> bool {
        if self.target.starts_with(START_MENU) { item(&self.target).is_ok() } else { Path::new(&self.target).exists() }
    }

    /// Its icon, `size` pixels wide and high. A picture on the shelf shows itself.
    pub fn icon(&self, size: f32) -> Option<Picture> {
        let size = size.round().max(1.0) as i32;
        unsafe {
            let maker: IShellItemImageFactory = item(&self.target).ok()?.cast().ok()?;
            let kind = Path::new(&self.target).extension().map(|kind| kind.to_ascii_lowercase());
            let shows = kind.is_some_and(|kind| ["png", "jpg", "jpeg", "gif", "bmp", "webp", "mp4", "mkv"].iter().any(|k| kind == *k));
            let look = if shows { SIIGBF_RESIZETOFIT | SIIGBF_CROPTOSQUARE } else { SIIGBF_ICONONLY };
            let bitmap = maker.GetImage(SIZE { cx: size, cy: size }, look).ok()?;
            let picture = Picture::from_icon(bitmap);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            picture
        }
    }

    /// Open it, or return false if it is not there any more. Explorer does it, so
    /// the program does not get the rights of the island.
    pub fn open(&self) -> bool {
        if !self.exists() {
            return false; // Explorer would open some folder instead.
        }
        // The new window may come to the front, although the click was made here.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let link = self.needs_link().and_then(|folder| {
            let link = links_dir().join(format!("{:016x}.lnk", self.id));
            write_link(&link, &self.target, folder).ok()?;
            Some(link.to_string_lossy().into_owned())
        });
        system::explore(link.as_deref().unwrap_or(&self.target))
    }

    /// Explorer starts the file of a program in a folder of Windows, where many
    /// programs do not find what belongs to them. A shortcut also tells the folder.
    fn needs_link(&self) -> Option<&Path> {
        let path = Path::new(&self.target);
        let kind = path.extension()?.to_str()?.to_ascii_lowercase();
        let runs = ["exe", "com", "bat", "cmd"].contains(&kind.as_str()) && !self.target.starts_with(START_MENU);
        path.parent().filter(|_| runs)
    }
}

fn item(target: &str) -> Result<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(target), None) }
}

fn name_of(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let name: PWSTR = item.GetDisplayName(kind).ok()?;
        let text = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const c_void));
        text
    }
}

fn write_link(link: &Path, target: &str, folder: &Path) -> Result<()> {
    if let Some(dir) = link.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shortcut.SetPath(&HSTRING::from(target))?;
        shortcut.SetWorkingDirectory(&HSTRING::from(folder))?;
        shortcut.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)
    }
}

// ---------------------------------------------------------------------------
// What is installed
// ---------------------------------------------------------------------------

/// The start menu also has help files, websites and ways to uninstall.
fn is_useful(name: &str, id: &str) -> bool {
    let (name, id) = (name.to_lowercase(), id.to_lowercase());
    let file = [".chm", ".hlp", ".pdf", ".rtf", ".txt", ".htm", ".html", ".url"].iter().any(|end| id.ends_with(end));
    let uninstalls = name.starts_with("uninstall ") || name.starts_with("remove ") || name.starts_with("إلغاء تثبيت");
    !(file || uninstalls || id.contains("://") || id.ends_with("\\nimbusisland.exe"))
}

/// Everything in the start menu that can be opened, in the order of the names.
pub fn installed() -> Vec<Program> {
    let mut found: Vec<Program> = Vec::new();
    let Ok(folder) = item(START_MENU) else { return found };
    let Ok(items) = (unsafe { folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) }) else { return found };
    loop {
        let mut next = [None];
        if unsafe { items.Next(&mut next, None) }.is_err() {
            break;
        }
        let [Some(item)] = next else { break };
        let (name, id) = (name_of(&item, SIGDN_NORMALDISPLAY), name_of(&item, SIGDN_PARENTRELATIVEPARSING));
        let (Some(name), Some(id)) = (name, id) else { continue };
        let program = Program::new(&name, &format!("{START_MENU}\\{id}")).filter(|_| is_useful(&name, &id));
        found.extend(program.filter(|p| !found.iter().any(|f| f.id == p.id)));
    }
    found.sort_by_cached_key(|p| p.name.to_lowercase());
    found
}

/// Let the user look for programs that are not in the start menu. The words are
/// the title of the window and the names of the two kinds of files.
pub fn choose(words: [&str; 3]) -> Vec<Program> {
    let [title, programs, all] = words.map(HSTRING::from);
    let ask = || -> Result<Vec<Program>> {
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let files = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_ALLOWMULTISELECT | FOS_NODEREFERENCELINKS;
            dialog.SetOptions(dialog.GetOptions()? | files)?;
            dialog.SetTitle(&title)?;
            dialog.SetFileTypes(&[
                COMDLG_FILTERSPEC { pszName: PCWSTR(programs.as_ptr()), pszSpec: w!("*.exe;*.lnk;*.url;*.bat;*.cmd") },
                COMDLG_FILTERSPEC { pszName: PCWSTR(all.as_ptr()), pszSpec: w!("*.*") },
            ])?;
            dialog.Show(None)?;
            let chosen = dialog.GetResults()?;
            let paths = (0..chosen.GetCount()?).filter_map(|i| name_of(&chosen.GetItemAt(i).ok()?, SIGDN_FILESYSPATH));
            Ok(paths.filter_map(|path| Program::from_file(Path::new(&path))).collect())
        }
    };
    ask().unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The list of the user
// ---------------------------------------------------------------------------

fn list_path() -> PathBuf {
    settings_path().with_file_name("apps.txt")
}

fn links_dir() -> PathBuf {
    settings_path().with_file_name("apps")
}

/// One app on each line: its name, a tab, and what to open.
fn read(text: &str) -> Vec<Program> {
    let mut list: Vec<Program> = Vec::new();
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let program = line.split_once('\t').and_then(|(name, target)| Program::new(name, target.trim()));
        list.extend(program.filter(|p| !list.iter().any(|l| l.id == p.id)));
    }
    list
}

fn write(list: &[Program]) -> String {
    list.iter().map(|p| format!("{}\t{}\n", p.name, p.target)).collect()
}

pub fn load() -> Vec<Program> {
    read(&std::fs::read_to_string(list_path()).unwrap_or_default())
}

pub fn save(list: &[Program]) {
    let path = list_path();
    if crate::util::save_file(&path, write(list)).is_err() {
        return;
    }
    // A shortcut of an app that was removed is of no use.
    for file in std::fs::read_dir(links_dir()).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let id = name.strip_suffix(".lnk").and_then(|id| u64::from_str_radix(id, 16).ok());
        if id.is_some_and(|id| !list.iter().any(|p| p.id == id)) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_survives_a_round_trip() {
        let list = [
            Program::new("Notepad", "shell:AppsFolder\\{1AC14E77}\\notepad.exe").unwrap(),
            Program::new("لعبتي", "C:\\Games\\my game\\لعبة.exe").unwrap(),
            Program::from_file(Path::new("D:\\Shortcuts\\Some Game.url")).unwrap(),
        ];
        assert_eq!(list[2].name, "Some Game");
        assert_eq!(read(&write(&list)), list);
        assert_eq!(read(&format!("\u{FEFF}{}", write(&list).replace('\n', "\r\n"))), list, "saved by an editor");
        assert_eq!(read(&(write(&list) + &write(&list).to_uppercase())), list, "each one once");
        for broken in ["", "\n\n", "Name only", "\tC:\\x.exe", "Name\t", "Name\tC:\\x.exe\" /delete"] {
            assert!(read(broken).is_empty(), "{broken}");
        }
    }

    #[test]
    fn only_things_to_open_are_offered() {
        for (name, id) in [
            ("Notepad", "{1AC14E77}\\notepad.exe"),
            ("Revo Uninstaller", "{6D809377}\\VS Revo Group\\RevoUnin.exe"),
            ("Discord", "com.squirrel.Discord.Discord"),
            ("Teams", "MSTeams_8wekyb3d8bbwe!MSTeams"),
        ] {
            assert!(is_useful(name, id), "{name}");
        }
        for (name, id) in [
            ("Uninstall Revo Uninstaller", "{6D809377}\\unins000.exe"),
            ("7-Zip Help", "{6D809377}\\7-Zip\\7-zip.chm"),
            ("Steam Support Center", "http://support.example.com/"),
            ("Nimbus Island", "C:\\Programs\\Nimbus Island\\NimbusIsland.exe"),
        ] {
            assert!(!is_useful(name, id), "{name}");
        }
    }

    #[test]
    fn programs_start_in_their_own_folder() {
        let folder = |target: &str| Program::new("x", target).unwrap().needs_link().map(|p| p.display().to_string());
        assert_eq!(folder("C:\\Games\\my game\\Game.EXE").as_deref(), Some("C:\\Games\\my game"));
        for other in ["C:\\Games\\Game.lnk", "C:\\Games\\Game.url", "shell:AppsFolder\\{1AC14E77}\\notepad.exe", "C:\\folder"] {
            assert_eq!(folder(other), None, "{other}");
        }

        system::com_init();
        let dir = std::env::temp_dir().join(format!("nimbus-link-{}", std::process::id()));
        let link = dir.join("new").join("x.lnk");
        write_link(&link, "C:\\Windows\\System32\\cmd.exe", Path::new("C:\\Windows\\Fonts")).ok().unwrap();
        let bytes = std::fs::read(&link).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let has = |text: &str| {
            let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            bytes.windows(wide.len()).any(|part| part.eq_ignore_ascii_case(&wide))
        };
        assert!(has("C:\\Windows\\Fonts"), "the folder is in the shortcut");
    }

    #[test]
    fn windows_lists_its_programs_and_their_icons() {
        system::com_init();
        crate::gfx::start_for_tests();
        let all = installed();
        assert!(all.len() > 3, "{}", all.len());
        assert!(all.iter().all(|p| p.exists()), "all of them are there");
        assert!(all[0].icon(40.0).is_some_and(|icon| icon.size() == (40, 40)));
        let gone = Program::new("gone", "shell:AppsFolder\\Nobody.Has.This!App").unwrap();
        assert!(!gone.exists() && gone.icon(40.0).is_none() && !gone.open());
        assert!(!Program::new("gone", "C:\\nobody has this\\x.exe").unwrap().open());
    }
}
