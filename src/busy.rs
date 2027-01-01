// Who is slowing the computer: the program that takes the most of the processor.
// The worker looks at every program now and then, and the island tells when one of
// them takes too much for a while. Nobody looks during a game or when it is off.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::app::{App, Panel};
use crate::settings::Language;
use crate::system::Notice;
use crate::widgets::icon;

/// Does the worker look?
static ON: AtomicBool = AtomicBool::new(false);
/// So much of the processor, for so many looks, and the program is slowing it.
const HOT: f32 = 40.0;
const HOT_LOOKS: u32 = 3;
/// Whoever asks hears of a program that takes at least this much.
const SOME: f32 = 5.0;
/// Nobody is told about the same program again before this time.
const AGAIN: Duration = Duration::from_secs(30 * 60);
/// What belongs to the island is its own work, and not something to report.
const OWN: [&str; 4] = ["NimbusIsland", "llama-server", "whisper-server", "audiocpp_server"];

/// All of the processes of one program together.
#[derive(Clone, PartialEq, Debug)]
pub struct Busy {
    pub name: String,
    /// Percent of all the cores of the computer.
    pub cpu: f32,
    /// Bytes of memory in use.
    pub ram: u64,
}

fn ticks(ft: &FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64
}

/// Name of the program, the time it has worked in units of 100 ns, and its memory.
unsafe fn about(process: HANDLE) -> Option<(String, u64, u64)> {
    let (mut created, mut exited) = (FILETIME::default(), FILETIME::default());
    let (mut kernel, mut user) = (FILETIME::default(), FILETIME::default());
    GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user).ok()?;
    let mut buf = [0u16; 1024];
    let mut size = buf.len() as u32;
    QueryFullProcessImageNameW(process, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut size).ok()?;
    let path = String::from_utf16_lossy(&buf[..size as usize]);
    let file = path.rsplit('\\').next()?;
    let name = file.strip_suffix(".exe").unwrap_or(file).to_string();
    let mut memory = PROCESS_MEMORY_COUNTERS { cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
    let size = memory.cb;
    let ram = if K32GetProcessMemoryInfo(process, &mut memory, size).as_bool() { memory.WorkingSetSize as u64 } else { 0 };
    Some((name, ticks(&kernel) + ticks(&user), ram))
}

/// Every program that this user may ask about.
fn programs() -> Option<HashMap<String, (u64, u64)>> {
    let mut seen: HashMap<String, (u64, u64)> = HashMap::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
                if let Some((name, time, ram)) = about(process) {
                    let all = seen.entry(name).or_default();
                    *all = (all.0 + time, all.1 + ram);
                }
                let _ = CloseHandle(process);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    Some(seen)
}

/// What the programs did until the look before.
#[derive(Default)]
pub struct Watch {
    before: HashMap<String, (u64, u64)>,
    at: Option<Instant>,
}

impl Watch {
    /// The program that took the most since the last look. The first look only
    /// remembers, and so does the first one after a pause.
    pub fn next(&mut self) -> Option<Busy> {
        if !ON.load(Ordering::Relaxed) {
            *self = Watch::default();
            return None;
        }
        self.look()
    }

    fn look(&mut self) -> Option<Busy> {
        let seen = programs()?;
        let now = Instant::now();
        let cores = std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64);
        let seconds = self.at.replace(now).map(|at| now.duration_since(at).as_secs_f64().max(0.05));
        let before = std::mem::replace(&mut self.before, seen);
        let seconds = seconds?;
        self.before
            .iter()
            .filter(|(name, _)| !OWN.iter().any(|own| own.eq_ignore_ascii_case(name)))
            .map(|(name, (time, ram))| {
                let old = before.get(name).map_or(*time, |(old, _)| *old);
                let cpu = time.saturating_sub(old) as f64 / 1e7 / seconds / cores * 100.0;
                Busy { name: name.clone(), cpu: cpu.min(100.0) as f32, ram: *ram }
            })
            .max_by(|a, b| a.cpu.total_cmp(&b.cpu))
    }
}

impl App {
    /// The worker only looks while someone wants to know and no game needs the computer.
    pub fn watch_busy(&mut self) {
        let on = self.settings.slow && !self.is_quiet();
        ON.store(on, Ordering::Relaxed);
        if !on {
            (self.busy, self.busy_hot) = (None, 0);
        }
    }

    /// The program that took the most since the last look. If the same one takes too
    /// much for a while, the island says its name.
    pub fn on_busy(&mut self, top: Option<Busy>, now: Instant) {
        let same = self.busy.as_ref().map(|b| &b.name) == top.as_ref().map(|b| &b.name);
        self.busy = top;
        let Some(program) = self.busy.clone().filter(|b| b.cpu >= HOT) else {
            self.busy_hot = 0;
            return;
        };
        self.busy_hot = if same { self.busy_hot + 1 } else { 1 };
        let told = self.busy_told.as_ref().is_some_and(|(name, at)| *name == program.name && now.duration_since(*at) < AGAIN);
        if self.busy_hot < HOT_LOOKS || told || !self.settings.slow || !self.is_free() {
            return;
        }
        self.busy_told = Some((program.name.clone(), now));
        let title = match self.settings.language {
            Language::English => format!("{} slows the PC", program.name),
            Language::Arabic => format!("الجهاز بطيء بسبب {}", program.name),
        };
        let body = self.takes(&program);
        self.tell(Notice { title, body, ..Notice::default() }, icon::SPEED, Panel::Home, now);
    }

    /// "46% of the processor, 1.4 GB".
    fn takes(&self, program: &Busy) -> String {
        let gigabytes = program.ram as f64 / (1u64 << 30) as f64;
        match self.settings.language {
            Language::English => format!("{:.0}% of the processor, {gigabytes:.1} GB", program.cpu),
            Language::Arabic => format!("{:.0}% من المعالج، {gigabytes:.1} جيجا", program.cpu),
        }
    }

    /// Someone asks what slows the computer.
    pub fn answer_busy(&mut self, now: Instant) {
        if !self.settings.slow {
            let state = self.t("Off, see the settings", "مقفولة من الإعدادات");
            return self.answer(icon::SPEED, self.t("Slow programs", "البرامج التقيلة"), state, false, now);
        }
        match self.busy.clone().filter(|b| b.cpu >= SOME) {
            Some(program) => self.answer(icon::SPEED, &program.name, &self.takes(&program), true, now),
            None => self.answer(icon::SPEED, self.t("Nothing slows the PC", "مفيش حاجة مبطّأة الجهاز"), "", true, now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_who_takes_the_most() {
        let mut watch = Watch::default();
        assert_eq!(watch.look(), None, "there is nothing to compare yet");
        let end = Instant::now() + Duration::from_millis(200);
        while Instant::now() < end {}
        let top = watch.look().unwrap();
        assert!(top.cpu > 0.0 && top.cpu <= 100.0 && top.ram > 0, "{top:?}");
        assert!(!OWN.contains(&top.name.as_str()));
        // It is off until the island wants to know, and then it forgets.
        assert_eq!(watch.next(), None);
        assert!(watch.before.is_empty());
    }
}
