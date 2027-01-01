// What is being downloaded. A browser writes into a file with an ending of its own until
// everything is there, so the folder for downloads tells how much has come and how fast.
// Nothing else of the browser is looked at. What is complete waits on the shelf.
// shortcut: only this folder is watched; add others if someone saves somewhere else.

use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::app::{App, Panel};
use crate::sensors::bytes;
use crate::system::Notice;
use crate::widgets::icon;

/// The endings of files that are not complete, in all browsers.
const ENDS: [&str; 4] = ["crdownload", "part", "partial", "opdownload"];
/// The speed is that of the last seconds.
const RECENT: Duration = Duration::from_secs(4);
/// It has stopped if nothing comes for so long.
const STOPPED: Duration = Duration::from_secs(20);
/// A new file is looked at so many times until it is clear that nobody downloaded it.
const LOOKS: u8 = 4;

#[derive(Clone, PartialEq, Debug)]
pub struct Loading {
    /// Empty as long as the browser has not given it its name.
    pub name: String,
    pub size: u64,
    /// Bytes in a second.
    pub speed: f64,
}

struct Part {
    path: PathBuf,
    /// Its sizes, the last one is that of now.
    sizes: VecDeque<(Instant, u64)>,
    /// When it has grown, since someone looks.
    grew: Option<Instant>,
}

impl Part {
    fn size(&self) -> u64 {
        self.sizes.back().map_or(0, |s| s.1)
    }

    fn look(&mut self, now: Instant) {
        let size = crate::voice::size(&self.path);
        if size > self.size() {
            self.grew = Some(now);
        }
        self.sizes.push_back((now, size));
        while self.sizes.len() > 2 && now - self.sizes[1].0 >= RECENT {
            self.sizes.pop_front();
        }
    }

    fn told(&self, now: Instant) -> Option<Loading> {
        self.grew.filter(|at| now < *at + STOPPED)?;
        let ((from, before), (to, size)) = (*self.sizes.front()?, *self.sizes.back()?);
        let speed = size.saturating_sub(before) as f64 / (to - from).as_secs_f64().max(0.001);
        let name = self.path.file_stem()?.to_string_lossy();
        // "Unconfirmed 53211" and "kR7xQ2" are not its name.
        let name = if name.contains('.') { name.into_owned() } else { String::new() };
        Some(Loading { name, size, speed })
    }
}

pub struct Watch {
    dir: PathBuf,
    changed: Option<SystemTime>,
    /// Files that were there already.
    known: HashSet<OsString>,
    parts: Vec<Part>,
    /// Files that are new, and how often they were looked at.
    fresh: Vec<(PathBuf, u8)>,
}

fn is_part(path: &Path) -> bool {
    path.extension().is_some_and(|end| ENDS.iter().any(|e| end.eq_ignore_ascii_case(e)))
}

/// Windows writes next to a file that it came from the internet.
fn is_from_web(path: &Path) -> bool {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    std::fs::metadata(mark).is_ok()
}

impl Watch {
    pub fn new(dir: PathBuf, now: Instant) -> Watch {
        let mut watch = Watch { dir, changed: None, known: HashSet::new(), parts: Vec::new(), fresh: Vec::new() };
        watch.look(now);
        watch.fresh.clear();
        // Nobody knows whether anything still comes for those that are there.
        watch.parts.iter_mut().for_each(|part| (part.grew, _) = (None, part.sizes.pop_front()));
        watch
    }

    /// Does something happen that has to be looked at more often?
    pub fn is_busy(&self, now: Instant) -> bool {
        !self.fresh.is_empty() || self.parts.iter().any(|p| p.told(now).is_some())
    }

    /// What is on its way, and which files are complete since the last look.
    pub fn look(&mut self, now: Instant) -> (Vec<Loading>, Vec<PathBuf>) {
        let changed = std::fs::metadata(&self.dir).and_then(|m| m.modified()).ok();
        let mut gone: Vec<Part> = Vec::new();
        if changed.is_some() && changed != self.changed {
            self.changed = changed;
            gone = self.list(now);
        }
        self.parts.iter_mut().for_each(|part| part.look(now));
        let mut done = Vec::new();
        self.fresh.retain_mut(|(path, looks)| {
            *looks += 1;
            let size = crate::voice::size(path);
            let was = |part: &Part| part.path.file_stem() == path.file_name() || (part.size() > 0 && part.size() <= size);
            let came = gone.iter().any(was) || is_from_web(path);
            if came {
                done.push(path.clone());
            }
            !came && *looks < LOOKS
        });
        (self.parts.iter().filter_map(|p| p.told(now)).collect(), done)
    }

    /// Read the folder again. Returns the unfinished files that are not there any more.
    fn list(&mut self, now: Instant) -> Vec<Part> {
        let (mut parts, mut known) = (Vec::new(), HashSet::new());
        for file in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let path = file.path();
            if !file.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            if is_part(&path) {
                parts.push(path);
            } else if crate::voice::size(&path) > 0 {
                // Some browsers keep the place with an empty file.
                if !self.known.contains(&file.file_name()) {
                    self.fresh.push((path, 0));
                }
                known.insert(file.file_name());
            }
        }
        self.known = known;
        let (here, mut gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.parts).into_iter().partition(|p| parts.contains(&p.path));
        self.parts = here;
        for path in parts {
            if self.parts.iter().any(|p| p.path == path) {
                continue;
            }
            // It got its name, or it has just begun.
            let size = crate::voice::size(&path);
            let same = gone.iter().position(|p| p.size() <= size && p.path.file_stem().is_some_and(|n| !n.to_string_lossy().contains('.')));
            self.parts.push(match same {
                Some(index) => Part { path, ..gone.swap_remove(index) },
                None => Part { path, sizes: VecDeque::from([(now, 0)]), grew: None },
            });
        }
        gone
    }
}

impl App {
    pub fn on_loading(&mut self, loading: Vec<Loading>, now: Instant) {
        if self.loading.is_empty() && !loading.is_empty() {
            self.face_until = now; // It is shown at once.
        }
        self.loading = loading;
        self.next_frame = now;
    }

    /// This was downloaded. It waits on the shelf, to be pulled out into any folder.
    pub fn on_loaded(&mut self, path: PathBuf, now: Instant) {
        if !self.settings.downloads {
            return; // It came just before this was switched off.
        }
        let size = bytes(crate::voice::size(&path) as f64);
        let title = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.put_on_shelf(std::slice::from_ref(&path));
        let body = format!("{size}  ·  {}", self.t("Click, then pull it out", "انقر ثم اسحبه"));
        self.tell(Notice { title, body, ..Notice::default() }, icon::DOWNLOAD, Panel::Shelf, now);
    }

    /// All downloads together: how much has come, and how fast.
    pub fn loading_sum(&self) -> (f64, f64) {
        self.loading.iter().fold((0.0, 0.0), |(size, speed), l| (size + l.size as f64, speed + l.speed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_download_is_seen_from_its_first_byte_to_the_last() {
        let dir = std::env::temp_dir().join(format!("nimbus-downloads-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let start = Instant::now();
        let at = |seconds: f32| start + Duration::from_secs_f32(seconds);
        let grow = |name: &str, by: usize| {
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(name)).unwrap();
            file.write_all(&vec![1; by]).unwrap();
            drop(file);
            // The time of a folder has steps.
            std::thread::sleep(Duration::from_millis(20));
        };
        grow("old.txt", 5);
        grow("left.zip.crdownload", 700);
        let mut watch = Watch::new(dir.clone(), at(0.0));
        assert!(!watch.is_busy(at(0.0)));
        assert_eq!(watch.look(at(1.0)), (vec![], vec![]), "nothing comes for the one that was left");

        grow("Unconfirmed 53211.crdownload", 1000);
        let (loading, done) = watch.look(at(2.0));
        assert_eq!((loading.len(), loading[0].name.as_str(), loading[0].size, done.len()), (1, "", 1000, 0));
        std::fs::rename(dir.join("Unconfirmed 53211.crdownload"), dir.join("فيلم.mp4.crdownload")).unwrap();
        grow("فيلم.mp4.crdownload", 3000);
        let (loading, _) = watch.look(at(4.0));
        assert_eq!((loading.len(), loading[0].name.as_str(), loading[0].size), (1, "فيلم.mp4", 4000));
        assert!((loading[0].speed - 2000.0).abs() < 1.0, "{loading:?}");
        assert!(watch.is_busy(at(4.0)));

        std::fs::rename(dir.join("فيلم.mp4.crdownload"), dir.join("فيلم.mp4")).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(watch.look(at(5.0)), (vec![], vec![dir.join("فيلم.mp4")]));
        assert_eq!(watch.look(at(6.0)), (vec![], vec![]), "only once");

        // Someone saves a file there. Nobody has downloaded it.
        grow("notes.txt", 40);
        for second in 7..12 {
            assert_eq!(watch.look(at(second as f32)), (vec![], vec![]));
        }
        assert!(!watch.is_busy(at(12.0)));
        // A small one that was complete before anyone looked.
        grow("small.pdf", 9);
        std::fs::write(dir.join("small.pdf:Zone.Identifier"), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert_eq!(watch.look(at(13.0)).1, [dir.join("small.pdf")]);
        // The one that was left goes on, and stops again.
        grow("left.zip.crdownload", 300);
        assert_eq!(watch.look(at(14.0)).0[0].size, 1000);
        assert_eq!(watch.look(at(40.0)).0, []);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
