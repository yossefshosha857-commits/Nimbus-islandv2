// The brightness of the screen that shows the island. A monitor on a cable is
// asked over that cable (DDC/CI), the screen of a laptop through Windows. Both
// take their time, so this runs in a thread of its own.

use std::ffi::c_void;
use std::mem::size_of;

use windows::core::w;
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

const QUERY_BRIGHTNESS: u32 = 0x0023_0498;
const SET_BRIGHTNESS: u32 = 0x0023_049C;

/// Both sources of power: 1 is the socket, 2 the battery.
const BOTH: u8 = 3;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PanelBrightness {
    policy: u8,
    socket: u8,
    battery: u8,
}

pub enum Screen {
    Monitor { all: Vec<PHYSICAL_MONITOR>, which: usize, least: u32, most: u32 },
    Panel(HANDLE),
}

impl Drop for Screen {
    fn drop(&mut self) {
        unsafe {
            let _ = match self {
                Screen::Monitor { all, .. } => DestroyPhysicalMonitors(all),
                Screen::Panel(panel) => CloseHandle(*panel),
            };
        }
    }
}

/// The least, the present and the largest brightness of a monitor.
unsafe fn ask(monitor: HANDLE) -> Option<(u32, u32, u32)> {
    let (mut least, mut now, mut most) = (0, 0, 0);
    // The cable is slow and drops an answer now and then.
    for _ in 0..3 {
        if GetMonitorBrightness(monitor, &mut least, &mut now, &mut most) != 0 && most > least {
            return Some((least, now.clamp(least, most), most));
        }
    }
    None
}

impl Screen {
    /// None if the screen cannot be made darker by a program.
    pub fn open() -> Option<Screen> {
        unsafe { Self::monitor().or_else(|| Self::panel()) }
    }

    unsafe fn monitor() -> Option<Screen> {
        let on = MonitorFromWindow(GetDesktopWindow(), MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(on, &mut count).ok()?;
        let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(on, &mut all).ok()?;
        let found = all.iter().map(|m| m.hPhysicalMonitor).enumerate().find_map(|(i, m)| Some((i, ask(m)?)));
        match found {
            Some((which, (least, _, most))) => Some(Screen::Monitor { all, which, least, most }),
            None => {
                let _ = DestroyPhysicalMonitors(&all);
                None
            }
        }
    }

    unsafe fn panel() -> Option<Screen> {
        let access = GENERIC_READ.0 | GENERIC_WRITE.0;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let panel = CreateFileW(w!("\\\\.\\LCD"), access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None);
        let screen = Screen::Panel(panel.ok()?);
        screen.get().is_some().then_some(screen)
    }

    /// From 0 to 1.
    pub fn get(&self) -> Option<f32> {
        unsafe {
            match self {
                Screen::Monitor { all, which, .. } => {
                    let (least, now, most) = ask(all[*which].hPhysicalMonitor)?;
                    Some((now - least) as f32 / (most - least) as f32)
                }
                Screen::Panel(panel) => {
                    let (mut told, mut size) = (PanelBrightness::default(), 0);
                    let room = size_of::<PanelBrightness>() as u32;
                    let out = &mut told as *mut _ as *mut c_void;
                    DeviceIoControl(*panel, QUERY_BRIGHTNESS, None, 0, Some(out), room, Some(&mut size), None).ok()?;
                    let now = if told.policy == 2 { told.battery } else { told.socket };
                    (size > 0).then_some(now.min(100) as f32 / 100.0)
                }
            }
        }
    }

    pub fn set(&self, value: f32) -> bool {
        let value = value.clamp(0.0, 1.0);
        unsafe {
            match self {
                Screen::Monitor { all, which, least, most } => {
                    let wanted = least + ((most - least) as f32 * value).round() as u32;
                    SetMonitorBrightness(all[*which].hPhysicalMonitor, wanted) != 0
                }
                Screen::Panel(panel) => {
                    let percent = (value * 100.0).round() as u8;
                    let wanted = PanelBrightness { policy: BOTH, socket: percent, battery: percent };
                    let (from, room) = (&wanted as *const _ as *const c_void, size_of::<PanelBrightness>() as u32);
                    DeviceIoControl(*panel, SET_BRIGHTNESS, Some(from), room, None, 0, None, None).is_ok()
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only reads. The screen stays as it is.
    #[test]
    #[ignore]
    fn live_brightness() {
        let start = std::time::Instant::now();
        let screen = Screen::open();
        let open = start.elapsed();
        let value = screen.as_ref().and_then(Screen::get);
        println!("found {}, brightness {value:?}, opened in {open:?}, read in {:?}", screen.is_some(), start.elapsed() - open);
    }
}
