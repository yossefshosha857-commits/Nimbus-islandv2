// Listens to what the computer plays, for the bars that move with the music, and
// to the microphone, for writing by voice. Nothing that is heard is kept.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

/// Samples in one second. Windows converts to this from whatever the device has.
pub const RATE: u32 = 16_000;
/// Length of the store between Windows and this program, in units of 100 ns.
const STORE: i64 = 4_000_000;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;

#[derive(Clone, Copy, PartialEq)]
pub enum Source {
    /// Everything that the computer plays.
    Speakers,
    Microphone,
}

/// One channel of sound from a device, from -1 to 1.
pub struct Recorder {
    client: IAudioClient,
    capture: IAudioCaptureClient,
}

impl Recorder {
    pub fn open(source: Source) -> windows::core::Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None::<&windows::core::IUnknown>, CLSCTX_ALL)?;
            let (flow, loopback) = match source {
                Source::Speakers => (eRender, AUDCLNT_STREAMFLAGS_LOOPBACK),
                Source::Microphone => (eCapture, 0),
            };
            let client: IAudioClient = devices.GetDefaultAudioEndpoint(flow, eConsole)?.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
                nChannels: 1,
                nSamplesPerSec: RATE,
                nAvgBytesPerSec: RATE * 4,
                nBlockAlign: 4,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            let flags = loopback | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, STORE, 0, &format, None)?;
            let capture = client.GetService::<IAudioCaptureClient>()?;
            client.Start()?;
            Ok(Recorder { client, capture })
        }
    }

    /// Add what has come since the last call. An error means that the device is
    /// gone, or that Windows uses another one now.
    pub fn read(&self, into: &mut Vec<f32>) -> windows::core::Result<()> {
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    into.resize(into.len() + frames as usize, 0.0);
                } else {
                    into.extend_from_slice(std::slice::from_raw_parts(data as *const f32, frames as usize));
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

// ---------------------------------------------------------------------------
// The bars
// ---------------------------------------------------------------------------

pub const BARS: usize = 5;
/// The bars from low to high tones do not look like music. This order does.
const TONES: [f32; BARS] = [900.0, 260.0, 80.0, 2200.0, 5000.0];
/// What the bars look like while they keep still.
pub const STILL: [f32; BARS] = [0.35, 0.75, 1.0, 0.6, 0.4];

/// Lets one part of the tones through.
struct Band {
    b: f32,
    a1: f32,
    a2: f32,
    x: [f32; 2],
    y: [f32; 2],
}

impl Band {
    fn new(tone: f32) -> Band {
        let w = TAU * tone / RATE as f32;
        let alpha = w.sin() / 2.0;
        let a0 = 1.0 + alpha;
        Band { b: alpha / a0, a1: -2.0 * w.cos() / a0, a2: (1.0 - alpha) / a0, x: [0.0; 2], y: [0.0; 2] }
    }

    fn next(&mut self, x: f32) -> f32 {
        let y = self.b * (x - self.x[1]) - self.a1 * self.y[0] - self.a2 * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Turns sound into the heights of the bars, 0 to 1. A quiet song moves them as
/// much as a loud one.
struct Heights {
    bands: [Band; BARS],
    /// The loudest that each band was lately, in decibels.
    most: [f32; BARS],
}

/// Below this many decibels nothing is heard.
const SILENCE: f32 = -72.0;

impl Heights {
    fn new() -> Heights {
        Heights { bands: TONES.map(Band::new), most: [SILENCE; BARS] }
    }

    fn of(&mut self, sound: &[f32]) -> [f32; BARS] {
        let passed = sound.len() as f32 / RATE as f32;
        std::array::from_fn(|i| {
            let sum: f32 = sound.iter().map(|x| self.bands[i].next(*x).powi(2)).sum();
            let loud = 10.0 * (sum / sound.len().max(1) as f32 + 1e-12).log10();
            self.most[i] = loud.max(self.most[i] - 5.0 * passed).max(SILENCE + 24.0);
            (1.0 - (self.most[i] - loud) / 22.0).clamp(0.0, 1.0)
        })
    }
}

/// Shared between the drawing and the thread that listens.
#[derive(Clone)]
pub struct Waves(Arc<(Mutex<bool>, Condvar, [AtomicU32; BARS])>);

impl Waves {
    pub fn new() -> Waves {
        Waves(Arc::new((Mutex::new(false), Condvar::new(), Default::default())))
    }

    /// Listen or rest. While it rests, it takes nothing from the computer.
    pub fn set(&self, on: bool) {
        if let Ok(mut now) = self.0 .0.lock() {
            if *now != on {
                *now = on;
                self.0 .1.notify_all();
            }
        }
    }

    pub fn bars(&self) -> [f32; BARS] {
        std::array::from_fn(|i| f32::from_bits(self.0 .2[i].load(Ordering::Relaxed)))
    }

    fn show(&self, bars: [f32; BARS]) {
        for (place, bar) in self.0 .2.iter().zip(bars) {
            place.store(bar.to_bits(), Ordering::Relaxed);
        }
    }

    fn is_on(&self) -> bool {
        self.0 .0.lock().is_ok_and(|on| *on)
    }

    fn wait_until_on(&self) {
        if let Ok(on) = self.0 .0.lock() {
            let _on = self.0 .1.wait_while(on, |on| !*on);
        }
    }
}

/// Nothing is played for this long: look whether Windows uses another device.
const QUIET: Duration = Duration::from_secs(3);

/// Listen for as long as the program runs, whenever the bars are shown.
pub fn listen(waves: Waves) {
    loop {
        waves.show([0.0; BARS]);
        waves.wait_until_on();
        let Ok(recorder) = Recorder::open(Source::Speakers) else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let mut heights = Heights::new();
        let (mut sound, mut heard) = (Vec::new(), Instant::now());
        while waves.is_on() && heard.elapsed() < QUIET {
            std::thread::sleep(Duration::from_millis(24));
            sound.clear();
            if recorder.read(&mut sound).is_err() {
                break;
            }
            if sound.is_empty() {
                waves.show(waves.bars().map(|b| b * 0.6));
            } else {
                heard = Instant::now();
                waves.show(heights.of(&sound));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, loud: f32, samples: usize) -> Vec<f32> {
        (0..samples).map(|i| (i as f32 * hertz * TAU / RATE as f32).sin() * loud).collect()
    }

    #[test]
    fn every_tone_moves_its_own_bar() {
        for loud in [0.8, 0.02] {
            for (bar, hertz) in TONES.into_iter().enumerate() {
                let mut heights = Heights::new();
                // All of them first, so every bar knows how loud the song is.
                let mix: Vec<f32> = (0..RATE as usize / 4).map(|i| {
                    TONES.iter().map(|t| (i as f32 * t * TAU / RATE as f32).sin() * loud / 5.0).sum()
                }).collect();
                heights.of(&mix);
                let one = tone(hertz, loud / 5.0, RATE as usize / 4);
                heights.of(&one);
                let bars = heights.of(&one);
                assert!(bars[bar] > 0.85, "{hertz} at {loud}: {bars:?}");
                let others = (0..BARS).filter(|i| *i != bar).map(|i| bars[i]).fold(0.0, f32::max);
                assert!(others < 0.72 && others < bars[bar], "{hertz} at {loud}: {bars:?}");
            }
        }
    }

    #[test]
    fn silence_keeps_the_bars_down() {
        let mut heights = Heights::new();
        assert_eq!(heights.of(&[0.0; 400]), [0.0; BARS]);
        heights.of(&tone(80.0, 0.9, 1600));
        heights.of(&[0.0; 1600]);
        assert!(heights.of(&[0.0; 1600]).iter().all(|b| *b < 0.05));
        assert!(heights.of(&[]).iter().all(|b| b.is_finite()));
    }

    #[test]
    fn the_thread_rests_when_nobody_looks() {
        let waves = Waves::new();
        assert!(!waves.is_on());
        waves.set(true);
        waves.wait_until_on();
        waves.show([0.5; BARS]);
        assert_eq!(waves.bars(), [0.5; BARS]);
        waves.set(false);
        assert!(!waves.is_on());
    }

    /// Hears a tone that this test plays very quietly itself.
    #[test]
    #[ignore]
    fn live_speakers() {
        crate::system::com_init();
        let recorder = Recorder::open(Source::Speakers).expect("a device that plays");
        let mut wave = Vec::from(*b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\x80\x3e\0\0\x01\0\x08\0data");
        wave.extend(16_000u32.to_le_bytes());
        wave.extend((0..16_000).map(|i| if i / 9 % 2 == 0 { 127u8 } else { 129 }));
        let size = (wave.len() as u32 - 8).to_le_bytes();
        wave[4..8].copy_from_slice(&size);
        crate::system::play_chime(&wave);
        let mut sound = Vec::new();
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(25));
            recorder.read(&mut sound).unwrap();
        }
        println!("{} samples, loudest {}", sound.len(), sound.iter().fold(0.0f32, |a, b| a.max(b.abs())));
        assert!(sound.len() > 4000);
    }
}
