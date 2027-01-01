// "Start with Windows". Whatever stands in the startup list of Windows waits until the
// desktop is there and then for its turn, which took five seconds. A task that begins
// when the user signs in waits for nothing. Where Windows does not allow the task, the
// startup list is used as before.

use std::path::Path;

use windows::core::{Result, BSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::{
    IRegisteredTask, ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE, TASK_LOGON_INTERACTIVE_TOKEN,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::Variant::VARIANT;

use crate::system;

/// Every user of this computer has a task of their own.
fn name() -> BSTR {
    BSTR::from(format!("Nimbus Island ({})", std::env::var("USERNAME").unwrap_or_default()))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Without these settings Windows would run it at a low priority, not on battery, and
/// end it after three days.
fn task_text(exe: &str, user: &str) -> String {
    let (exe, user) = (escaped(exe), escaped(user));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>Starts Nimbus Island when you sign in. Settings > Basics > Start with Windows makes and removes this.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>"#
    )
}

/// The program that a task starts.
fn command_in(xml: &str) -> Option<String> {
    let (_, rest) = xml.split_once("<Command>")?;
    let (command, _) = rest.split_once("</Command>")?;
    Some(command.trim().trim_matches('"').replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

/// The number by which Windows knows this user.
fn user() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let mut data = [0u64; 32];
        let mut size = 0;
        let known = GetTokenInformation(token, TokenUser, Some(data.as_mut_ptr().cast()), size_of_val(&data) as u32, &mut size);
        let _ = CloseHandle(token);
        known.ok()?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text).ok()?;
        let user = text.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        user
    }
}

fn folder() -> Result<ITaskFolder> {
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

fn task(name: &BSTR) -> Option<IRegisteredTask> {
    unsafe { folder().ok()?.GetTask(name).ok() }
}

fn command_of(name: &BSTR) -> Option<String> {
    unsafe { command_in(&String::from_utf16_lossy(&task(name)?.Xml().ok()?)) }
}

fn register(name: &BSTR, exe: &str) -> bool {
    let Some(user) = user() else { return false };
    // Also an island without administrator rights may remove what one with them made.
    let rights = VARIANT::from(BSTR::from(format!("D:(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{user})")));
    let (text, none) = (BSTR::from(task_text(exe, &user)), VARIANT::default());
    folder().is_ok_and(|folder| unsafe {
        folder.RegisterTask(name, &text, TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &rights).is_ok()
    })
}

fn remove(name: &BSTR) -> bool {
    task(name).is_none() || folder().is_ok_and(|folder| unsafe { folder.DeleteTask(name, 0).is_ok() })
}

fn this_exe() -> Option<String> {
    Some(std::env::current_exe().ok()?.display().to_string())
}

fn same(a: &str, b: &str) -> bool {
    Path::new(&a.to_lowercase()) == Path::new(&b.to_lowercase())
}

pub fn is_on() -> bool {
    system::auto_launch_enabled() || task(&name()).is_some_and(|task| unsafe { task.Enabled() }.is_ok_and(|on| on.as_bool()))
}

pub fn set(on: bool) -> bool {
    if !on {
        // Both, whatever one of them says.
        return system::set_auto_launch(false) & remove(&name());
    }
    match this_exe() {
        // With both, the second copy would open the island after every start.
        Some(exe) if register(&name(), &exe) => system::set_auto_launch(false),
        _ => system::set_auto_launch(true),
    }
}

/// Versions before 4.7 stand in the startup list. This one goes to the task.
pub fn improve() {
    if system::is_in_startup_list() {
        set(true);
    }
}

/// The installer has put the island into another folder.
pub fn moved_from(old: &str) {
    if command_of(&name()).is_some_and(|command| same(&command, old)) {
        set(true);
    }
}

/// The island is uninstalled. The task of a copy somewhere else stays.
pub fn forget() {
    let ours = this_exe().zip(command_of(&name())).is_some_and(|(exe, command)| same(&exe, &command));
    if ours {
        remove(&name());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_made_changed_and_removed() {
        system::com_init();
        // A name of its own, so the real one is not touched. It starts nothing that exists.
        let name = BSTR::from(format!("Nimbus Island self test {}", std::process::id()));
        assert!(task(&name).is_none() && remove(&name));
        if !register(&name, "C:\\None & <such>\\island.exe") {
            return eprintln!("Windows does not allow a task here, so the startup list is used");
        }
        let first = command_of(&name);
        assert!(register(&name, "D:\\None\\island.exe"));
        let (second, xml) = (command_of(&name), String::from_utf16_lossy(&unsafe { task(&name).unwrap().Xml() }.unwrap()));
        assert!(remove(&name) && task(&name).is_none());
        assert_eq!(first.as_deref(), Some("C:\\None & <such>\\island.exe"));
        assert_eq!(second.as_deref(), Some("D:\\None\\island.exe"));
        for kept in ["<Priority>4<", "<ExecutionTimeLimit>PT0S<", "<DisallowStartIfOnBatteries>false<", "<StopIfGoingOnBatteries>false<", "<LogonTrigger>"] {
            assert!(xml.contains(kept), "{kept}\n{xml}");
        }
    }

    #[test]
    fn paths_are_compared_like_windows_does() {
        assert!(same("C:\\Apps\\Nimbus.exe", "c:\\apps\\nimbus.EXE") && !same("C:\\a.exe", "D:\\a.exe"));
    }
}