// Fetches pages for the lyrics and for the question about new versions. Nothing
// else in the program uses the internet.

use std::ffi::c_void;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// The service could not be reached.
pub struct Offline;

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn handle(raw: *mut c_void) -> Result<Handle, Offline> {
    if raw.is_null() {
        Err(Offline)
    } else {
        Ok(Handle(raw))
    }
}

/// Longest reply that is read.
const MAX_REPLY: usize = 4 * 1024 * 1024;

pub enum Reply {
    /// Empty when there is no such page.
    Text(String),
    TooQuick,
}

/// Fetch a page over HTTPS. Windows handles the encryption, the certificates
/// and a proxy. gent is the only thing that the service learns about us.
pub fn get(agent: &str, host: &str, path: &str) -> Result<Reply, Offline> {
    let failed = |_| Offline;
    unsafe {
        let session = handle(WinHttpOpen(
            &HSTRING::from(agent),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, 8000).map_err(failed)?;
        let connection = handle(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let request = handle(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(failed)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failed)?;
        let mut status = 0u32;
        let mut size = 4u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(failed)?;
        match status {
            200 => {}
            400 | 404 => return Ok(Reply::Text(String::new())),
            429 => return Ok(Reply::TooQuick),
            _ => return Err(Offline),
        }
        let mut body = Vec::new();
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read)
                .map_err(failed)?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() > MAX_REPLY {
                return Ok(Reply::Text(String::new()));
            }
        }
        Ok(Reply::Text(String::from_utf8_lossy(&body).into_owned()))
    }
}
