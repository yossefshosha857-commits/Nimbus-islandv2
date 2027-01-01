// What Windows offers to keep things private and to check that a file is the right
// one.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{
    BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData, CryptProtectData, CryptUnprotectData,
    BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

/// Encrypt something so that only this user of Windows can read it.
pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
    crypt(data, |input, output| unsafe {
        CryptProtectData(input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output).is_ok()
    })
}

pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
    crypt(data, |input, output| unsafe {
        CryptUnprotectData(input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, output).is_ok()
    })
}

fn crypt(
    data: &[u8],
    call: impl Fn(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> bool,
) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    if !call(&input, &mut output) || output.pbData.is_null() {
        return None;
    }
    unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut _)));
        Some(bytes)
    }
}

/// The SHA-256 of what is added part by part.
pub struct Sum(BCRYPT_HASH_HANDLE);

impl Sum {
    pub fn new() -> Option<Sum> {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0) }.is_ok().then_some(Sum(hash))
    }

    pub fn add(&mut self, part: &[u8]) -> bool {
        unsafe { BCryptHashData(self.0, part, 0) }.is_ok()
    }

    pub fn finish(self) -> Option<[u8; 32]> {
        let mut sum = [0u8; 32];
        unsafe { BCryptFinishHash(self.0, &mut sum, 0) }.is_ok().then_some(sum)
    }
}

impl Drop for Sum {
    fn drop(&mut self) {
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

#[cfg(test)]
pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    let mut sum = Sum::new()?;
    sum.add(data).then(|| sum.finish())?
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_are_right() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(hex(&sha256(b"abc").unwrap()), abc);
        let mut sum = Sum::new().unwrap();
        assert!(sum.add(b"a") && sum.add(b"bc"));
        assert_eq!(hex(&sum.finish().unwrap()), abc);
    }

    #[test]
    fn only_the_user_can_read_it() {
        let secret = "سر صغير".as_bytes();
        let kept = protect(secret).unwrap();
        assert!(!kept.windows(secret.len()).any(|w| w == secret));
        assert_eq!(unprotect(&kept).unwrap(), secret);
    }
}
