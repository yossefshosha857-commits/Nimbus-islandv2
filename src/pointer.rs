//! Nimbus owns the renderer's input pipe. EOF also shuts it down if Nimbus crashes.
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE,
    HWND_TOPMOST, WS_EX_TOPMOST,
};

struct State {
    child: Option<Child>,
    packet: [u8; 2],
    retry: Option<Instant>,
}

static RUN: Mutex<State> = Mutex::new(State { child: None, packet: [0, 65], retry: None });
static PID: AtomicU32 = AtomicU32::new(0);

pub const SIZE_MIN: u8 = 35;
pub const SIZE_MAX: u8 = 200;

/// Pack `(material, feel)` and `size_pct` (35..=200) for the cursor helper pipe.
pub fn packet(material: u8, feel: u8, size_pct: u8) -> [u8; 2] {
    [(material.min(4) << 2) | feel.min(2), size_pct.clamp(SIZE_MIN, SIZE_MAX)]
}

pub fn samples(material: u8) -> Option<[crate::gfx::Picture; 2]> {
    macro_rules! pair {
        ($n:literal) => {
            Some([
                crate::gfx::Picture::from_bytes(include_bytes!(concat!("../cursor/assets/", $n, "-0.png")))?,
                crate::gfx::Picture::from_bytes(include_bytes!(concat!("../cursor/assets/", $n, "-1.png")))?,
            ])
        };
    }
    match material {
        1 => pair!("1"),
        2 => pair!("2"),
        3 => pair!("3"),
        4 => pair!("4"),
        _ => pair!("0"),
    }
}

/// Returns the window to pass to `SetWindowPos` so Nimbus stays above all normal
/// and other topmost windows, yet strictly below the active glass cursor overlays.
pub fn topmost_after() -> HWND {
    let pid = PID.load(Ordering::Relaxed);
    if pid == 0 {
        return HWND_TOPMOST;
    }
    let mut lowest: Option<HWND> = None;
    let mut ctx = (pid, &mut lowest);
    unsafe extern "system" fn pick_lowest(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
        let (target, out) = &mut *(lp.0 as *mut (u32, &mut Option<HWND>));
        let mut owner = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        if owner == *target && IsWindowVisible(hwnd).as_bool() {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOPMOST.0 != 0 {
                **out = Some(hwnd);
            }
        }
        windows::core::BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(pick_lowest), LPARAM(&mut ctx as *mut _ as isize));
    }
    lowest.unwrap_or(HWND_TOPMOST)
}

fn finish_child(mut child: Child) {
    drop(child.stdin.take());
    for _ in 0..60 {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Its separate guard restores the Windows scheme even on forced exit.
    let _ = child.kill();
    let _ = child.wait();
}

/// Stops the cursor renderer and waits for it to restore Windows cursors (for exit/panic).
pub fn restore() {
    let Ok(mut state) = RUN.try_lock() else { return };
    PID.store(0, Ordering::Relaxed);
    if let Some(child) = state.child.take() {
        finish_child(child);
    }
}

/// Stops the cursor renderer without blocking the UI thread.
fn stop_async(state: &mut State) {
    PID.store(0, Ordering::Relaxed);
    if let Some(mut child) = state.child.take() {
        drop(child.stdin.take());
        state.retry = Some(Instant::now() + Duration::from_millis(700));
        std::thread::spawn(move || finish_child(child));
    }
}

pub fn sync(enabled: bool, material: u8, feel: u8, size_pct: u8) {
    let Ok(mut state) = RUN.try_lock() else { return };
    if !enabled {
        stop_async(&mut state);
        return;
    }
    let pkt = packet(material, feel, size_pct);
    let previous = state.packet;
    if let Some(child) = &mut state.child {
        if matches!(child.try_wait(), Ok(None)) {
            if previous != pkt && child.stdin.as_mut().is_some_and(|pipe| pipe.write_all(&pkt).is_ok()) {
                state.packet = pkt;
            }
            return;
        }
        state.child = None;
        PID.store(0, Ordering::Relaxed);
        state.retry = Some(Instant::now() + Duration::from_secs(10));
    }
    if state.retry.is_some_and(|t| t > Instant::now()) {
        return;
    }
    state.retry = Some(Instant::now() + Duration::from_secs(10));
    let Ok(exe) = std::env::current_exe() else { return };
    let path = exe.with_file_name("assets").join("bin").join("nimbus-cursor.exe");
    state.child = Command::new(path)
        .arg("--nimbus")
        .arg(pkt[0].to_string())
        .arg(pkt[1].to_string())
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .spawn()
        .ok();
    if let Some(child) = &state.child {
        PID.store(child.id(), Ordering::Relaxed);
        state.packet = pkt;
        state.retry = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_packs_style_and_clamps_size_percent() {
        assert_eq!(packet(0, 1, 65), [1, 65]);
        assert_eq!(packet(9, 9, 250), [(4 << 2) | 2, SIZE_MAX]);
        assert_eq!(packet(3, 2, 10), [(3 << 2) | 2, SIZE_MIN]);
    }
}
