// Hears when the island is called by its name. Windows has a program for spoken
// commands that does this on this computer, and takes next to nothing for it. It is
// only asked about one name, and voice.rs listens again before anything is done.

use std::time::Duration;

use windows::core::{w, Interface, GUID, HSTRING, PCWSTR};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::Audio::{WAVEFORMATEX, WAVE_FORMAT_PCM};
use windows::Win32::Media::Speech::{
    ISpObjectTokenCategory, ISpRecoContext, ISpRecoGrammar, ISpRecoResult, ISpRecognizer, ISpStream, SpInprocRecognizer,
    SpObjectTokenCategory, SpStream, SPCAT_RECOGNIZERS, SPEI_END_SR_STREAM, SPEI_FALSE_RECOGNITION, SPEI_RECOGNITION,
    SPEI_RESERVED1, SPEI_RESERVED2, SPET_LPARAM_IS_OBJECT, SPEVENT, SPRAF_Active, SPRAF_TopLevel, SPRST_ACTIVE,
    SPRST_INACTIVE, SPRS_ACTIVE, SPSTATEHANDLE, SPWT_LEXICAL,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::sound::RATE;
use crate::voice::loud;

/// The name, as people say it. Letters stand for sounds here.
const NAMES: [PCWSTR; 5] = [w!("nimbus"), w!("nimbis"), w!("nembes"), w!("neembus"), w!("nimboos")];
const GREETINGS: [PCWSTR; 7] = [w!("hey"), w!("hi"), w!("ya"), w!("hello"), w!("ahlan"), w!("izzayak"), w!("ezayak ya")];
/// Sound is looked at in pieces of 20 ms.
const PIECE: usize = RATE as usize / 50;
/// A sentence is over after so many quiet pieces, and longer ones are cut.
const PAUSE: usize = 35;
const MOST: usize = 15 * 50;
/// What is kept from before a sentence, as it begins with quiet sounds.
const BEFORE: usize = 15;
/// The names of both rules.
const CALLED: PCWSTR = w!("called");
const OTHERS: PCWSTR = w!("others");
/// Usual words, some that sound a little like the name, and Arabic ones as Windows
/// would read them.
const OTHER_WORDS: &str = "a the and to of in it is you that he was for on are with as his they at be this have from \
    or had by but some what there we can out were all your when up use how said an each she which do their time if will \
    way about many then them would write like so these her long make thing see him two has look more day could go come \
    did my sound no most number who over know water than call first people may down side been now find us bus business \
    numb members numbers nemo nina nancy nimble campus minutes listen name need any must miss months nothing never \
    lemon boss moms mums hey hi hello yes okay yani tayeb mashy aywa enta ana el fe men ala lessa dah keda bass habibi \
    nas nems inta leh eh mesh kol haga ya gamal ahmed omar naim nabil naeem nabeel hat eftah wala bos ba3d eih awy law \
    sama7t le ma3 shwaya";
/// How sure Windows is, from 0 to 1. From the second one on it is hardly ever wrong.
const SURE: f32 = 0.5;
pub const CERTAIN: f32 = 0.9;
/// SPDFID_WaveFormatEx, which the crate does not have.
const WAVE: GUID = GUID::from_u128(0xc31adbae_527f_4ff5_a230_f62bb61ff70c);
/// Any other words.
const WILDCARD: SPSTATEHANDLE = SPSTATEHANDLE(-2isize as *mut _);

pub struct Ear {
    recognizer: ISpRecognizer,
    context: ISpRecoContext,
    _grammar: ISpRecoGrammar,
}

/// Cuts what the microphone hears into sentences.
#[derive(Default)]
pub struct Sentences {
    sound: Vec<f32>,
    /// How many pieces were looked at, how many in a row are loud, and quiet.
    seen: usize,
    loud: usize,
    quiet: usize,
    speaks: bool,
    /// How loud the room is.
    room: f32,
}

impl Sentences {
    /// More sound is here. Returns a sentence that has just ended.
    pub fn hear(&mut self, new: &[f32]) -> Option<Vec<f32>> {
        self.sound.extend_from_slice(new);
        while let Some(piece) = self.sound.get(self.seen * PIECE..(self.seen + 1) * PIECE) {
            let level = loud(piece);
            // The room gets louder slowly, and quieter at once.
            self.room = if self.room == 0.0 { level } else { (self.room * 1.005).min(level) }.max(1e-6);
            let speaks = level > (self.room * 3.0).max(0.0015);
            (self.loud, self.quiet) = if speaks { (self.loud + 1, 0) } else { (0, self.quiet + 1) };
            self.seen += 1;
            // A click is shorter than this.
            self.speaks |= self.loud >= 5;
            if self.speaks && (self.quiet >= PAUSE || self.seen >= MOST) {
                let rest = self.sound.split_off(self.seen * PIECE);
                let sentence = std::mem::replace(&mut self.sound, rest);
                (self.seen, self.speaks) = (0, false);
                return Some(sentence);
            }
            if !self.speaks && self.seen > BEFORE + self.loud {
                self.sound.drain(..PIECE);
                self.seen -= 1;
            }
        }
        None
    }

    /// Does someone speak at the moment?
    pub fn is_speaking(&self) -> bool {
        self.speaks
    }
}

impl Ear {
    /// Fails where Windows does not have it for English.
    pub fn new() -> windows::core::Result<Ear> {
        unsafe {
            let kinds: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
            kinds.SetId(SPCAT_RECOGNIZERS, false)?;
            let mut english = None;
            kinds.EnumTokens(w!("Language=409"), None)?.Next(1, &mut english, None)?;
            let recognizer: ISpRecognizer = CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_ALL)?;
            recognizer.SetRecognizer(&english.ok_or(E_FAIL)?)?;
            // It learns nothing from what it hears, so nothing of it is kept.
            recognizer.SetPropertyNum(w!("AdaptationOn"), 0)?;
            recognizer.SetPropertyNum(w!("PersistedBackgroundAdaptation"), 0)?;
            let context = recognizer.CreateRecoContext()?;
            context.SetNotifyWin32Event()?;
            let events = [SPEI_RECOGNITION, SPEI_FALSE_RECOGNITION, SPEI_END_SR_STREAM, SPEI_RESERVED1, SPEI_RESERVED2];
            let events = events.into_iter().fold(0, |all, event| all | 1u64 << event.0);
            context.SetInterest(events, events)?;

            // A greeting, the name, and after that whatever is wanted.
            let grammar = context.CreateGrammar(1)?;
            let (mut start, mut greeted, mut named) = Default::default();
            grammar.GetRule(CALLED, 0, (SPRAF_TopLevel.0 | SPRAF_Active.0) as u32, true, &mut start)?;
            grammar.CreateNewState(start, &mut greeted)?;
            grammar.CreateNewState(start, &mut named)?;
            let space = w!(" ");
            for word in GREETINGS {
                grammar.AddWordTransition(start, greeted, word, space, SPWT_LEXICAL, 1.0, std::ptr::null())?;
            }
            for word in NAMES {
                grammar.AddWordTransition(greeted, named, word, space, SPWT_LEXICAL, 1.0, std::ptr::null())?;
            }
            let end = SPSTATEHANDLE::default();
            grammar.AddWordTransition(named, end, None, None, SPWT_LEXICAL, 1.0, std::ptr::null())?;
            grammar.AddRuleTransition(named, end, WILDCARD, 1.0, std::ptr::null())?;

            // Everything else that is said. Without it the name is heard in any words
            // that are only a little like it.
            let (mut start, mut more) = <(SPSTATEHANDLE, SPSTATEHANDLE)>::default();
            grammar.GetRule(OTHERS, 0, (SPRAF_TopLevel.0 | SPRAF_Active.0) as u32, true, &mut start)?;
            grammar.CreateNewState(start, &mut more)?;
            for word in OTHER_WORDS.split_whitespace() {
                let word = HSTRING::from(word);
                grammar.AddWordTransition(start, more, &word, space, SPWT_LEXICAL, 1.0, std::ptr::null())?;
                grammar.AddWordTransition(more, more, &word, space, SPWT_LEXICAL, 1.0, std::ptr::null())?;
            }
            grammar.AddWordTransition(more, end, None, None, SPWT_LEXICAL, 1.0, std::ptr::null())?;
            grammar.Commit(0)?;
            grammar.SetRuleState(None, std::ptr::null_mut(), SPRS_ACTIVE)?;
            Ok(Ear { recognizer, context, _grammar: grammar })
        }
    }

    /// How sure it is that the island was called in this sound, if it was.
    pub fn hears_its_name(&self, sound: &[f32]) -> Option<f32> {
        self.listen(sound).ok().filter(|sure| *sure >= SURE)
    }

    fn listen(&self, sound: &[f32]) -> windows::core::Result<f32> {
        let bytes: Vec<u8> = sound.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 1,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 2,
            nBlockAlign: 2,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        unsafe {
            let stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL)?;
            stream.SetBaseStream(&SHCreateMemStream(Some(&bytes)).ok_or(E_FAIL)?, &WAVE, &format)?;
            self.recognizer.SetRecoState(SPRST_INACTIVE)?;
            self.recognizer.SetInput(&stream, true)?;
            self.recognizer.SetRecoState(SPRST_ACTIVE)?;
            let mut sure = 0.0f32;
            // It is much faster than this. The limit is there so that it cannot hang.
            for _ in 0..20 {
                let _ = self.context.WaitForNotifyEvent(Duration::from_millis(100).as_millis() as u32);
                while let Some(event) = self.next_event() {
                    let kind = event._bitfield & 0xFFFF;
                    // What comes with an event belongs to whoever takes it.
                    let result = (event._bitfield >> 16 == SPET_LPARAM_IS_OBJECT.0 && event.lParam.0 != 0)
                        .then(|| ISpRecoResult::from_raw(event.lParam.0 as *mut _));
                    if let Some(result) = result.filter(|_| kind == SPEI_RECOGNITION.0) {
                        let phrase = result.GetPhrase()?;
                        let rule = &(*phrase).Base.Rule;
                        if !rule.pszName.is_null() && rule.pszName.as_wide() == CALLED.as_wide() {
                            sure = sure.max(rule.SREngineConfidence);
                        }
                        CoTaskMemFree(Some(phrase as *const _));
                    }
                    if kind == SPEI_END_SR_STREAM.0 {
                        return Ok(sure);
                    }
                }
            }
            Err(E_FAIL.into())
        }
    }

    fn next_event(&self) -> Option<SPEVENT> {
        let (mut event, mut got) = (SPEVENT::default(), 0);
        unsafe { self.context.GetEvents(1, &mut event, &mut got) }.ok()?;
        (got == 1).then_some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Files whose names end in "yes" or "no" say whether the island is called there.
    #[test]
    #[ignore = "needs sound files, and the recognizer of Windows"]
    fn live_name() {
        crate::system::com_init();
        let start = Instant::now();
        let ear = Ear::new().unwrap();
        println!("ready after {:?}", start.elapsed());
        let folder = std::env::var_os("VOICE_SOUNDS").unwrap();
        let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().map(|f| f.path()).collect();
        files.sort();
        let mut seed = 1u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 32768.0 - 1.0
        };
        let (mut took, mut looked, mut seconds) = (Duration::ZERO, 0, 0.0);
        for (way, loud, noisy) in [("plain", 1.0, 0.0), ("again", 1.0, 0.0), ("quiet", 0.06, 0.0), ("noisy", 0.5, 0.01)] {
            let (mut found, mut missed, mut wrong, mut right) = (0, Vec::new(), Vec::new(), 0);
            for file in &files {
                let name = file.file_stem().unwrap().to_string_lossy().into_owned();
                let bytes = std::fs::read(file).unwrap();
                let data = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
                let mut sound: Vec<f32> = bytes[data..].chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0 * loud).collect();
                sound.resize(sound.len() + RATE as usize, 0.0);
                sound.iter_mut().for_each(|s| *s += noise() * noisy);
                seconds += sound.len() as f32 / RATE as f32;
                // The sound comes little by little, as from a microphone.
                let (mut best, mut sentences) = (0.0f32, Sentences::default());
                for part in sound.chunks(RATE as usize / 10) {
                    if let Some(sentence) = sentences.hear(part) {
                        let start = Instant::now();
                        best = best.max(ear.listen(&sentence).unwrap());
                        (took, looked) = (took + start.elapsed(), looked + 1);
                    }
                }
                match (name.ends_with("yes"), best >= SURE) {
                    (true, true) => found += 1,
                    (true, false) => missed.push(format!("{name} {best:.2}")),
                    (false, true) => wrong.push(format!("{name} {best:.2}")),
                    (false, false) => right += 1,
                }
            }
            println!("{way}: called and heard {found}, missed {missed:?}, wrong {wrong:?}, right to be silent {right}");
        }
        println!("{looked} looks, {:.1} ms each, {seconds:.0} s of sound", took.as_secs_f32() * 1000.0 / looked as f32);
    }
}