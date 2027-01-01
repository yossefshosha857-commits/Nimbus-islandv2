// How warm the computer is and what goes through the network. Everything here is
// read from Windows without a driver and without administrator rights.
//
// The temperature inside the processor is the exception: only a driver can read
// it, and such drivers are a hole that games and Windows itself complain about.
// It is shown when a program that has one is running and shares its numbers.

use std::ffi::c_void;
use std::mem::size_of;

use windows::core::{s, w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HMODULE};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ, MEMORY_BASIC_INFORMATION,
};
use windows::Win32::System::IO::DeviceIoControl;

use crate::system::StatsSampler;

/// What is measured while the folded island shows it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Senses {
    /// Bytes in a second, from the network and to it.
    pub down: f64,
    pub up: f64,
    /// Bytes in both directions since Windows was started.
    pub total: u64,
    /// The computer has a network at all.
    pub network: bool,
    pub heat: Heat,
    /// Load of the processor in percent, for computers that keep its temperature
    /// to themselves.
    pub load: f32,
}

/// Temperatures in degrees. None where nothing tells it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Heat {
    pub cpu: Option<i32>,
    pub gpu: Option<i32>,
    /// Of the drive with Windows on it.
    pub disk: Option<i32>,
}

/// Something colder or hotter than this is a mistake of a sensor.
fn believable(degrees: f32) -> Option<i32> {
    (5.0..=125.0).contains(&degrees).then(|| degrees.round() as i32)
}

// ---------------------------------------------------------------------------
// Network
// ---------------------------------------------------------------------------

/// Bytes that every real network card has received and sent since Windows was
/// started. None without any card.
fn traffic() -> Option<(u64, u64)> {
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 2;
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table).0 != 0 || table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Parts of Windows count the same bytes again.
        let cards = rows.iter().filter(|r| r.InterfaceAndOperStatusFlags._bitfield & (HARDWARE | FILTER) == HARDWARE);
        let all = cards.fold(None, |sum: Option<(u64, u64)>, r| {
            let (down, up) = sum.unwrap_or_default();
            Some((down + r.InOctets, up + r.OutOctets))
        });
        FreeMibTable(table as *const c_void);
        all
    }
}

// ---------------------------------------------------------------------------
// Graphics card
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Adapter {
    handle: u32,
    luid: [u32; 2],
    sources: u32,
    precise: i32,
}

#[repr(C)]
struct Adapters {
    count: u32,
    list: *mut Adapter,
}

#[repr(C)]
struct Question {
    adapter: u32,
    kind: u32,
    data: *mut c_void,
    size: u32,
}

/// What Windows knows about a graphics card at work.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Work {
    physical: u32,
    memory: [u64; 5],
    fan: u32,
    power: u32,
    /// In tenths of a degree.
    heat: u32,
    state: u8,
}

/// Asks Windows for the temperature of every graphics card, whoever made it. The
/// Task Manager does the same.
pub struct Graphics {
    library: HMODULE,
    ask: unsafe extern "system" fn(*const Question) -> i32,
    close: unsafe extern "system" fn(*const u32) -> i32,
    cards: Vec<Adapter>,
}

impl Graphics {
    pub fn open() -> Option<Graphics> {
        type List = unsafe extern "system" fn(*mut Adapters) -> i32;
        unsafe {
            let library = LoadLibraryExW(w!("gdi32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let found = (
                GetProcAddress(library, s!("D3DKMTEnumAdapters2")),
                GetProcAddress(library, s!("D3DKMTQueryAdapterInfo")),
                GetProcAddress(library, s!("D3DKMTCloseAdapter")),
            );
            let (Some(list), Some(ask), Some(close)) = found else {
                let _ = FreeLibrary(library);
                return None;
            };
            let list: List = std::mem::transmute(list);
            let mut graphics =
                Graphics { library, ask: std::mem::transmute(ask), close: std::mem::transmute(close), cards: Vec::new() };
            let mut all = Adapters { count: 0, list: std::ptr::null_mut() };
            if list(&mut all) < 0 || all.count == 0 {
                return None;
            }
            let mut cards = vec![Adapter::default(); all.count as usize];
            all.list = cards.as_mut_ptr();
            if list(&mut all) < 0 {
                return None;
            }
            cards.truncate(all.count as usize);
            graphics.cards = cards;
            Some(graphics)
        }
    }

    /// What every card answers to a question.
    fn answers<T: Copy + Default>(&self, kind: u32) -> impl Iterator<Item = T> + '_ {
        self.cards.iter().filter_map(move |card| {
            let mut answer = T::default();
            let data = &mut answer as *mut T as *mut c_void;
            let question = Question { adapter: card.handle, kind, data, size: size_of::<T>() as u32 };
            (unsafe { (self.ask)(&question) } >= 0).then_some(answer)
        })
    }

    /// The hottest card.
    pub fn heat(&self) -> Option<i32> {
        const WORK: u32 = 62;
        self.answers::<Work>(WORK).filter_map(|work| believable(work.heat as f32 / 10.0)).max()
    }

    /// How much memory the largest card has, in bytes.
    pub fn memory(&self) -> Option<f64> {
        const SIZES: u32 = 3;
        // Its own, and what it may take from the computer in two ways.
        self.answers::<[u64; 3]>(SIZES).map(|sizes| sizes[0]).max().filter(|own| *own > 0).map(|own| own as f64)
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe {
            for card in &self.cards {
                (self.close)(&card.handle);
            }
            let _ = FreeLibrary(self.library);
        }
    }
}

// ---------------------------------------------------------------------------
// Drive
// ---------------------------------------------------------------------------

/// Temperature of the drive with Windows on it.
fn disk_heat() -> Option<i32> {
    const QUERY: u32 = 0x002D_1400;
    const TEMPERATURE: u32 = 52;
    /// Where the number of sensors is in the answer, and the first of them.
    const COUNT: usize = 12;
    const FIRST: usize = 26;
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let path: Vec<u16> = format!("\\\\.\\{drive}").encode_utf16().chain([0]).collect();
    let mut answer = [0u8; 512];
    let question = [TEMPERATURE, 0, 0];
    let mut size = 0;
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        // Without any rights: the temperature is no secret.
        let disk =
            CreateFileW(PCWSTR(path.as_ptr()), 0, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let done = DeviceIoControl(
            disk,
            QUERY,
            Some(question.as_ptr().cast()),
            size_of_val(&question) as u32,
            Some(answer.as_mut_ptr().cast()),
            answer.len() as u32,
            Some(&mut size),
            None,
        );
        let _ = CloseHandle(disk);
        done.ok()?;
    }
    let number = |at: usize| i16::from_le_bytes([answer[at], answer[at + 1]]);
    (size as usize >= FIRST + 2 && number(COUNT) > 0).then(|| believable(number(FIRST) as f32)).flatten()
}

// ---------------------------------------------------------------------------
// Processor
// ---------------------------------------------------------------------------

/// Look at the numbers that another program shares under this name.
fn shared<T>(name: PCWSTR, read: impl FnOnce(&[u8]) -> Option<T>) -> Option<T> {
    unsafe {
        let mapping = OpenFileMappingW(FILE_MAP_READ.0, false, name).ok()?;
        let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
        let mut found = None;
        if !view.Value.is_null() {
            let mut about = MEMORY_BASIC_INFORMATION::default();
            if VirtualQuery(Some(view.Value), &mut about, size_of::<MEMORY_BASIC_INFORMATION>()) > 0 {
                found = read(std::slice::from_raw_parts(view.Value as *const u8, about.RegionSize));
            }
            let _ = UnmapViewOfFile(view);
        }
        let _ = CloseHandle(mapping);
        found
    }
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn float(bytes: &[u8], at: usize) -> Option<f32> {
    word(bytes, at).map(f32::from_bits)
}

/// MSI Afterburner: a head, and then one entry for each number.
fn afterburner(bytes: &[u8]) -> Option<i32> {
    const SIGN: u32 = u32::from_be_bytes(*b"MAHM");
    const NAME: usize = 260;
    if word(bytes, 0)? != SIGN {
        return None;
    }
    let (head, count, size) = (word(bytes, 8)? as usize, word(bytes, 12)? as usize, word(bytes, 16)? as usize);
    if size < 5 * NAME + 4 {
        return None;
    }
    let entries = (0..count.min(512)).filter_map(|i| bytes.get(head + i * size..head + (i + 1) * size));
    let mut heats = entries.filter(|e| e[..NAME].starts_with(b"CPU temperature\0")).filter_map(|e| float(e, 5 * NAME));
    heats.next().and_then(believable)
}

/// Core Temp: tables with room for 128 processors of 256 cores.
fn core_temp(bytes: &[u8]) -> Option<i32> {
    const HIGHEST: usize = 256 * 4;
    const CORES: usize = HIGHEST + 128 * 4;
    const HEAT: usize = CORES + 8;
    const FAHRENHEIT: usize = HEAT + 256 * 4 + 4 * 4 + 100;
    let cores = word(bytes, CORES)? as usize;
    let below = *bytes.get(FAHRENHEIT + 1)? != 0;
    let heats = (0..cores.min(256)).filter_map(|i| float(bytes, HEAT + i * 4));
    let hottest = heats.map(|h| if below { word(bytes, HIGHEST).unwrap_or(0) as f32 - h } else { h }).fold(f32::MIN, f32::max);
    let celsius = if bytes[FAHRENHEIT] != 0 && !below { (hottest - 32.0) / 1.8 } else { hottest };
    believable(celsius)
}

fn cpu_heat() -> Option<i32> {
    shared(w!("MAHMSharedMemory"), afterburner).or_else(|| shared(w!("CoreTempMappingObject"), core_temp))
}

// ---------------------------------------------------------------------------

/// How many looks at the rest go by before the drive is asked again. It hardly
/// changes, and it takes longer to answer than everything else.
const DISK_EVERY: u32 = 8;

/// Measures again and again, once a second.
pub struct Meter {
    before: Option<(std::time::Instant, (u64, u64))>,
    graphics: Option<Graphics>,
    cpu: StatsSampler,
    disk: Option<i32>,
    looks: u32,
}

impl Meter {
    pub fn new() -> Meter {
        let mut cpu = StatsSampler::new();
        cpu.sample_cpu();
        let before = traffic().map(|t| (std::time::Instant::now(), t));
        Meter { before, graphics: Graphics::open(), cpu, disk: None, looks: 0 }
    }

    pub fn look(&mut self) -> Senses {
        if self.looks.is_multiple_of(DISK_EVERY) {
            self.disk = disk_heat();
        }
        self.looks += 1;
        let (now, bytes) = (std::time::Instant::now(), traffic());
        let (mut down, mut up) = (0.0, 0.0);
        if let (Some((then, old)), Some(new)) = (self.before, bytes) {
            let time = now.duration_since(then).as_secs_f64().max(0.05);
            // A card that was taken out takes its numbers with it.
            down = new.0.saturating_sub(old.0) as f64 / time;
            up = new.1.saturating_sub(old.1) as f64 / time;
        }
        self.before = bytes.map(|b| (now, b));
        Senses {
            down,
            up,
            total: bytes.map_or(0, |(down, up)| down + up),
            network: bytes.is_some(),
            heat: Heat { cpu: cpu_heat(), gpu: self.graphics.as_ref().and_then(Graphics::heat), disk: self.disk },
            load: self.cpu.sample_cpu(),
        }
    }
}

/// A number of bytes as people write it: "820 KB", "2.4 MB", "13 GB".
pub fn bytes(n: f64) -> String {
    let (value, unit) = match n {
        n if n < 1000.0 * 1024.0 => (n / 1024.0, "KB"),
        n if n < 1000.0 * 1024.0 * 1024.0 => (n / 1024.0 / 1024.0, "MB"),
        n => (n / 1024.0 / 1024.0 / 1024.0, "GB"),
    };
    if value < 9.95 && unit != "KB" { format!("{value:.1} {unit}") } else { format!("{value:.0} {unit}") }
}

/// So much of so much memory: "10.2" and "/16 GB". It is sold in whole numbers, and
/// a card tells a little less.
pub fn part_of(used: f64, all: f64) -> (String, String) {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let rest = match all / GB {
        all if all <= 0.0 || used > all * GB => " GB".to_string(),
        all if all < 1.5 => format!("/{all:.1} GB"),
        all => format!("/{} GB", all.round()),
    };
    (format!("{:.1}", used / GB), rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_a_part_of_what_is_there() {
        let gb = 1024.0 * 1024.0 * 1024.0;
        let part = |used: f64, all: f64| {
            let (used, rest) = part_of(used * gb, all * gb);
            used + &rest
        };
        let all = [(10.2, 16.0, "10.2/16 GB"), (5.12, 7.96, "5.1/8 GB"), (0.31, 0.5, "0.3/0.5 GB"), (24.96, 31.9, "25.0/32 GB")];
        for (used, of, text) in all.into_iter().chain([(9.0, 0.0, "9.0 GB"), (9.0, 8.0, "9.0 GB")]) {
            assert_eq!(part(used, of), text);
        }
    }

    #[test]
    #[ignore = "asks the graphics card and the memory of this computer"]
    fn live_memory() {
        let (used, all) = crate::system::sample_ram();
        println!("memory: {:?}, exactly {used} of {all}", part_of(used, all));
        assert!(used > 0.0 && used < all);
        let sampler = crate::system::GpuSampler::open().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (used, all) = (sampler.sample().1, Graphics::open().and_then(|g| g.memory()));
        println!("graphics: {:?} of {all:?}, {:?}", used, part_of(used.unwrap_or(0.0), all.unwrap_or(0.0)));
        assert!(used.unwrap() < all.unwrap());
    }

    #[test]
    fn bytes_are_short() {
        let mb = 1024.0 * 1024.0;
        let all = [(0.0, "0 KB"), (900.0, "1 KB"), (820.0 * 1024.0, "820 KB"), (999.9 * 1024.0, "1000 KB"), (2.44 * mb, "2.4 MB")];
        for (n, text) in all.into_iter().chain([(44.0 * mb, "44 MB"), (1500.0 * mb, "1.5 GB"), (13.2 * 1024.0 * mb, "13 GB")]) {
            assert_eq!(bytes(n), text);
        }
    }

    #[test]
    fn strange_temperatures_are_not_shown() {
        assert_eq!((believable(0.0), believable(-40.0), believable(255.0), believable(f32::MAX)), (None, None, None, None));
        assert_eq!((believable(41.4), believable(f32::NAN)), (Some(41), None));
    }

    /// The way MSI Afterburner writes its numbers down.
    #[test]
    fn afterburner_tells_the_heat_of_the_processor() {
        let (head, size) = (32usize, 1324usize);
        let mut m = vec![0u8; head + 3 * size];
        for (at, n) in [(0, u32::from_be_bytes(*b"MAHM")), (4, 0x20000), (8, head as u32), (12, 3), (16, size as u32)] {
            m[at..at + 4].copy_from_slice(&n.to_le_bytes());
        }
        for (i, (name, value)) in [("GPU temperature", 70.0f32), ("CPU1 temperature", 50.0), ("CPU temperature", 52.4)].iter().enumerate() {
            let at = head + i * size;
            m[at..at + name.len()].copy_from_slice(name.as_bytes());
            m[at + 1300..at + 1304].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(afterburner(&m), Some(52));
        assert_eq!(afterburner(&m[..head + size]), None, "cut off");
        m[0] = b'x';
        assert_eq!((afterburner(&m), afterburner(&[])), (None, None));
    }

    #[test]
    fn core_temp_tells_the_heat_of_the_processor() {
        let mut m = vec![0u8; 2700];
        m[1024..1028].copy_from_slice(&100u32.to_le_bytes());
        m[1536..1540].copy_from_slice(&3u32.to_le_bytes());
        for (i, heat) in [41.0f32, 57.0, 44.0, 99.0].iter().enumerate() {
            m[1544 + i * 4..1548 + i * 4].copy_from_slice(&heat.to_le_bytes());
        }
        assert_eq!(core_temp(&m), Some(57), "the hottest of three");
        m[2685] = 1;
        assert_eq!(core_temp(&m), Some(59), "they are told as the distance to the limit");
        assert_eq!(core_temp(&m[..1000]), None);
    }

    /// Shows the numbers of this computer.
    #[test]
    #[ignore]
    fn live_senses() {
        let mut meter = Meter::new();
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            let start = std::time::Instant::now();
            let s = meter.look();
            println!("{s:?} in {:?}, total {}", start.elapsed(), bytes(s.total as f64));
        }
        assert!(meter.look().network);
    }
}
