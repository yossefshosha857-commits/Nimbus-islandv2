// A copy of the settings in a file of its own, to keep or to bring back later.
// The windows belong to Windows, so nothing here draws anything.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_OVERWRITEPROMPT, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
};
use crate::settings::Settings;

/// The name that the window for saving suggests.
pub const NAME: &str = "NimbusIsland-settings.txt";

fn path_of(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let name: PWSTR = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as *const c_void));
        text.map(PathBuf::from)
    }
}

/// Let the user choose where the file goes. `words` are the title of the window
/// and the name of the kind of file. None if the window was closed.
pub fn ask_to_save(words: [&'static str; 2]) -> Option<PathBuf> {
    let [title, kind] = words.map(HSTRING::from);
    let ask = || -> Option<PathBuf> {
        unsafe {
            let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let options = FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_PATHMUSTEXIST;
            dialog.SetOptions(dialog.GetOptions().ok()? | options).ok()?;
            dialog.SetTitle(&title).ok()?;
            dialog.SetFileName(&HSTRING::from(NAME)).ok()?;
            dialog.SetDefaultExtension(w!("txt")).ok()?;
            dialog
                .SetFileTypes(&[COMDLG_FILTERSPEC { pszName: windows::core::PCWSTR(kind.as_ptr()), pszSpec: w!("*.txt") }])
                .ok()?;
            dialog.Show(None).ok()?;
            path_of(&dialog.GetResult().ok()?)
        }
    };
    ask()
}

/// Let the user choose a file that was saved before. `words` are the title of the
/// window and the name of the kind of file. None if the window was closed.
pub fn ask_to_open(words: [&'static str; 2]) -> Option<PathBuf> {
    let [title, kind] = words.map(HSTRING::from);
    let ask = || -> Option<PathBuf> {
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let options = FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST;
            dialog.SetOptions(dialog.GetOptions().ok()? | options).ok()?;
            dialog.SetTitle(&title).ok()?;
            dialog
                .SetFileTypes(&[COMDLG_FILTERSPEC { pszName: windows::core::PCWSTR(kind.as_ptr()), pszSpec: w!("*.txt") }])
                .ok()?;
            dialog.Show(None).ok()?;
            path_of(&dialog.GetResult().ok()?)
        }
    };
    ask()
}

/// Write the settings into this file.
pub fn save(settings: &Settings, path: &Path) -> bool {
    std::fs::write(path, settings.backup()).is_ok()
}

/// The settings that this file keeps, or None if it is not one of ours.
pub fn load(path: &Path) -> Option<Settings> {
    let text = std::fs::read_to_string(path).ok()?;
    Settings::restored(&text)
}
