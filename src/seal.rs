// Tells whether this file is still as it was built. make-installer.ps1 writes a
// sum of the whole program at its end. Whoever changes the name of the author,
// the icon or anything else in the file breaks the sum, and the island does not
// start any more.
//
// This is a seal and not a lock: it shows that something was changed. Nothing can
// keep an expert from taking a program apart that runs on their own computer.

use crate::secure::Sum;

/// Only known while the installer is built. Without it there is nothing to check,
/// so that `cargo run` works.
const SECRET: Option<&str> = option_env!("NIMBUS_SEAL");

pub fn is_whole() -> bool {
    let Some(secret) = SECRET else { return true };
    // A file that cannot be read says nothing about changes.
    let file = std::env::current_exe().and_then(std::fs::read);
    file.map_or(true, |file| fits(&file, secret.as_bytes()))
}

/// The last 32 bytes are the SHA-256 of all before them and of the secret.
fn fits(file: &[u8], secret: &[u8]) -> bool {
    let Some((program, sum)) = file.split_last_chunk::<32>() else { return false };
    let Some(mut ours) = Sum::new() else { return true };
    ours.add(program) && ours.add(secret) && ours.finish().as_ref() == Some(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_breaks_the_seal() {
        let mut file = b"the program by its author".to_vec();
        let sum = crate::secure::sha256(&[&file[..], b"secret"].concat()).unwrap();
        file.extend(sum);
        assert!(fits(&file, b"secret") && !fits(&file, b"another"));
        for i in [0, 12, file.len() - 1] {
            let mut changed = file.clone();
            changed[i] ^= 1;
            assert!(!fits(&changed, b"secret"), "{i}");
        }
        assert!(!fits(&file[..file.len() - 1], b"secret") && !fits(b"short", b"secret"));
        assert!(is_whole(), "a build without a secret always starts");
    }
}