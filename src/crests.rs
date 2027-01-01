// The crests of the teams. Each one is fetched once, when it is seen for the first
// time, and then it stays on this computer.

use std::path::{Path, PathBuf};

use crate::clips;
use crate::gfx::Picture;
use crate::web::{Files, Offline};

const AGENT: &str = "island-scores/1.0";
const HOST: &str = "imagecache.365scores.com";

/// A team, the version of its crest, and whether it is the large one of a match that
/// is open.
pub type Crest = (u32, u32, bool);

/// Edge of a crest in the lists, and of the large one.
pub const SIZES: (f32, f32) = (20.0, 40.0);

/// Most crests that stay. That is less than 3 MB.
const MOST: usize = 800;

/// A crest that is darker than this is hard to see on a dark page.
const DARK: f32 = 0.2;

/// Beside the copies of the user.
fn dir() -> PathBuf {
    clips::default_dir().with_file_name("crests")
}

fn file(dir: &Path, (id, version, _): Crest) -> PathBuf {
    dir.join(format!("{id}-{version}.png"))
}

fn path((id, version, _): Crest) -> String {
    format!("/image/upload/f_png,w_48,h_48,c_limit,q_auto:eco,dpr_2/v{version}/Competitors/{id}")
}

/// Ready to be drawn. Dark crests get a light edge, or they are lost on a dark page.
fn bake(png: &[u8], (_, _, large): Crest, scale: f32) -> Option<Picture> {
    let picture = Picture::from_bytes(png)?;
    let dark = picture.fitted(16.0, false)?.brightness().is_some_and(|b| b < DARK);
    picture.fitted(if large { SIZES.1 } else { SIZES.0 } * scale, dark)
}

/// A crest that is here already.
pub fn kept(crest: Crest, scale: f32) -> Option<Picture> {
    bake(&std::fs::read(file(&dir(), crest)).ok()?, crest, scale)
}

/// The service where the crests are.
pub fn service() -> Result<Files<'static>, Offline> {
    Files::open(AGENT, HOST, false)
}

/// None when the team has no crest, or when there is no answer.
pub fn fetch(service: &Files, crest: Crest, scale: f32) -> Option<Picture> {
    let png = service.get(&path(crest)).ok()??;
    let picture = bake(&png, crest, scale)?;
    let dir = dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(file(&dir, crest), &png);
    Some(picture)
}

/// The oldest ones go when there are too many.
pub fn tidy() {
    tidy_in(&dir(), MOST);
}

fn tidy_in(dir: &Path, most: usize) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    let ours = files.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "png"));
    let mut all: Vec<_> = ours.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path()))).collect();
    all.sort();
    let more = all.len().saturating_sub(most);
    for (_, path) in &all[..more] {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_version_is_another_file() {
        assert_eq!(path((131, 7, false)), "/image/upload/f_png,w_48,h_48,c_limit,q_auto:eco,dpr_2/v7/Competitors/131");
        let dir = Path::new("x");
        assert_eq!(file(dir, (131, 7, false)), file(dir, (131, 7, true)), "both sizes come from the same file");
        assert_ne!(file(dir, (131, 7, false)), file(dir, (131, 8, false)));
    }

    #[test]
    fn only_so_many_stay() {
        let dir = std::env::temp_dir().join(format!("nimbus-crests-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..5 {
            std::fs::write(dir.join(format!("{i}-1.png")), "x").unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        std::fs::write(dir.join("other.txt"), "x").unwrap();
        tidy_in(&dir, 3);
        let mut left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|f| f.file_name().into_string().unwrap()).collect();
        left.sort();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, ["2-1.png", "3-1.png", "4-1.png", "other.txt"]);
        tidy_in(&dir, 3); // There is nothing at all.
    }

    #[test]
    #[ignore = "asks the real service"]
    fn real_crests() {
        use windows::Win32::Graphics::GdiPlus::{GdiplusStartup, GdiplusStartupInput};
        let (mut token, input) = (0, GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() });
        unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        let service = service().unwrap();
        for id in [131, 108] {
            let png = service.get(&path((id, 1, false))).unwrap().expect("a crest");
            assert!((500..60_000).contains(&png.len()), "{} bytes", png.len());
            assert_eq!(bake(&png, (id, 1, true), 1.5).unwrap().size(), (60, 60));
        }
        assert!(service.get(&path((99_999_999, 1, false))).unwrap().is_none());
    }
}
