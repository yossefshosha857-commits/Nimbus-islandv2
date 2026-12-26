// Finds out whether a newer version of the island was published on GitHub.
// Nothing is downloaded or installed here. A click opens the page of the
// release, and the user decides.

use std::fmt;

use windows::core::HSTRING;
use windows::Data::Json::JsonObject;

use crate::web::{self, Offline, Reply};

/// Where the releases are: "owner/name" on GitHub. The island never asks while
/// this is empty.
const REPOSITORY: &str = "yossefshosha857-commits/Nimbus-islandv2";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash, Default)]
pub struct Version(u32, u32, u32);

impl Version {
    /// The version that is running.
    pub fn ours() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_default()
    }

    /// Reads "3.2.0", and also "v3.2" or "Nimbus Island 3.2". A number without a
    /// point is not a version, because releases are also counted: 1, 2, 3.
    pub fn parse(text: &str) -> Option<Version> {
        let mut numbers = text.split(|c: char| !c.is_ascii_digit() && c != '.').map(|n| n.trim_matches('.'));
        let mut parts = numbers.find(|n| n.contains('.'))?.split('.').map(|p| p.parse::<u32>().ok());
        let mut part = || parts.next().unwrap_or(Some(0));
        Some(Version(part()?, part()?, part()?))
    }
}

/// "3.2", or "3.2.1" when there is a third number.
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}", self.0, self.1)?;
        if self.2 > 0 { write!(f, ".{}", self.2) } else { Ok(()) }
    }
}

/// Does this build know where to ask?
pub fn available() -> bool {
    !REPOSITORY.is_empty()
}

/// Where the newest version can be downloaded.
pub fn page() -> String {
    format!("https://github.com/{REPOSITORY}/releases/latest")
}

/// Ask GitHub for the newest version.
pub fn newest() -> Result<Option<Version>, Offline> {
    newest_of(REPOSITORY)
}

fn newest_of(repository: &str) -> Result<Option<Version>, Offline> {
    let path = format!("/repos/{repository}/releases/latest");
    match web::get("update-check/1.0", "api.github.com", &path)? {
        Reply::Text(text) => Ok(published(&text)),
        Reply::TooQuick => Err(Offline),
    }
}

/// The version of a release, once it has a program to download.
fn published(reply: &str) -> Option<Version> {
    let string = |o: &JsonObject, name: &str| {
        o.GetNamedString(&HSTRING::from(name)).map(|v| v.to_string_lossy()).unwrap_or_default()
    };
    let release = JsonObject::Parse(&HSTRING::from(reply)).ok()?;
    let files = release.GetNamedArray(&HSTRING::from("assets")).ok()?;
    let mut files = (0..files.Size().ok()?).filter_map(|i| files.GetObjectAt(i).ok());
    if !files.any(|f| string(&f, "name").to_lowercase().ends_with(".exe")) {
        return None;
    }
    ["tag_name", "name"].iter().find_map(|name| Version::parse(&string(&release, name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_and_compared() {
        let v = |text: &str| Version::parse(text).unwrap();
        for same in ["3.2.0", "v3.2", "V3.2.0", "Nimbus Island 3.2", "release-3.2.0-final", "3.2.", "3.2.0.7", "Island v2, 3.2"] {
            assert_eq!(v(same), Version(3, 2, 0), "{same}");
        }
        assert!(v("3.10") > v("3.9.4") && v("4.0") > v("3.99") && v("3.2.1") > v("3.2"));
        for none in ["", "latest", "v", "3", "v4", ".", "1..2", "99999999999.1"] {
            assert_eq!(Version::parse(none), None, "{none}");
        }
        assert_eq!((v("3.2.0").to_string(), v("3.2.1").to_string()), ("3.2".into(), "3.2.1".into()));
        assert!(Version::ours() > Version::default());
        for text in ["3.3", "3.3.1"] {
            assert_eq!(v(&v(text).to_string()), v(text), "is written to the settings");
        }
    }

    #[test]
    fn a_release_counts_when_it_has_a_program() {
        crate::system::com_init();
        let release = |tag: &str, name: &str, files: &str| {
            published(&format!(r#"{{"tag_name":"{tag}","name":"{name}","assets":[{files}],"body":"9.9.9"}}"#))
        };
        let setup = r#"{"name":"NimbusIsland-Setup.exe","size":1}"#;
        assert_eq!(release("v3.3.0", "", setup), Some(Version(3, 3, 0)));
        assert_eq!(release("latest", "Nimbus Island 3.4", setup), Some(Version(3, 4, 0)));
        assert_eq!(release("v3.3.0", "", &format!(r#"{{"name":"notes.txt"}},{setup}"#)), Some(Version(3, 3, 0)));
        assert_eq!(release("4", "Nimbus Island v3.3.0", setup), Some(Version(3, 3, 0)), "counted releases");
        assert_eq!(release("4", "Nimbus Island", setup), None);
        assert_eq!(release("v3.3.0", "", ""), None, "the file is not there yet");
        assert_eq!(release("v3.3.0", "", r#"{"name":"notes.txt"}"#), None);
        assert_eq!(release("latest", "Newest", setup), None);
        for broken in ["", "<html>", "[]", "{}", r#"{"message":"Not Found"}"#, r#"{"tag_name":null,"assets":null}"#] {
            assert_eq!(published(broken), None, "{broken}");
        }
    }

    #[test]
    fn the_address_is_one_of_github() {
        let part = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        let whole = REPOSITORY.split_once('/').is_some_and(|(owner, name)| part(owner) && part(name));
        assert!(whole || !available(), "write it as owner/name: {REPOSITORY}");
    }

    /// Asks the real service about this program and those of others.
    #[test]
    #[ignore]
    fn live_releases() {
        crate::system::com_init();
        for repository in [REPOSITORY, "GameTechDev/PresentMon", "nobody-has-this-name-91827/nothing"] {
            let answer = newest_of(repository).unwrap_or_else(|_| panic!("offline"));
            println!("{repository}: {answer:?}");
        }
    }
}
