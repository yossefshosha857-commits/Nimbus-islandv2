// Everything that the program asks other computers goes through here: lyrics, the
// weather, new versions, and for those who want them Spotify and the files for
// writing by voice. Programs on this computer are asked the same way.

use std::ffi::c_void;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// The service could not be reached.
#[derive(Debug)]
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

/// Longest reply that is kept in memory.
const MAX_REPLY: usize = 4 * 1024 * 1024;

/// A question to a service. The agent is the only thing that it learns about us.
#[derive(Clone, Copy)]
pub struct Ask<'a> {
    pub agent: &'a str,
    pub method: &'a str,
    pub host: &'a str,
    /// A program on this computer, at this port. Everything else is asked over HTTPS.
    pub port: Option<u16>,
    pub path: &'a str,
    /// Lines that end with "\r\n".
    pub headers: &'a str,
    pub body: &'a [u8],
    /// How many seconds the answer may take.
    pub patience: i32,
}

impl<'a> Ask<'a> {
    pub fn get(agent: &'a str, host: &'a str, path: &'a str) -> Self {
        Ask { agent, method: "GET", host, port: None, path, headers: "", body: &[], patience: 8 }
    }
}

/// An answer that has begun to arrive.
struct Arriving {
    request: Handle,
    _connection: Handle,
    _session: Handle,
    status: u32,
}

/// Windows handles the encryption, the certificates and a proxy.
fn send(ask: &Ask) -> Result<Arriving, Offline> {
    let failed = |_| Offline;
    let (access, port, flags) = match ask.port {
        Some(port) => (WINHTTP_ACCESS_TYPE_NO_PROXY, port, Default::default()),
        None => (WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, 443, WINHTTP_FLAG_SECURE),
    };
    unsafe {
        let session = handle(WinHttpOpen(&HSTRING::from(ask.agent), access, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 5000, 5000, 5000, ask.patience * 1000).map_err(failed)?;
        let connection = handle(WinHttpConnect(session.0, &HSTRING::from(ask.host), port, 0))?;
        let (method, path) = (HSTRING::from(ask.method), HSTRING::from(ask.path));
        let request =
            handle(WinHttpOpenRequest(connection.0, &method, &path, PCWSTR::null(), PCWSTR::null(), std::ptr::null(), flags))?;
        let headers: Vec<u16> = ask.headers.encode_utf16().collect();
        let headers = Some(headers.as_slice()).filter(|h| !h.is_empty());
        let body = Some(ask.body.as_ptr() as *const c_void).filter(|_| !ask.body.is_empty());
        let size = ask.body.len() as u32;
        WinHttpSendRequest(request.0, headers, body, size, size, 0).map_err(failed)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(failed)?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(failed)?;
        Ok(Arriving { request, _connection: connection, _session: session, status })
    }
}

impl Arriving {
    /// Give `take` the parts as they come, until it returns false.
    fn read(&self, mut take: impl FnMut(&[u8]) -> bool) -> Result<(), Offline> {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            unsafe { WinHttpReadData(self.request.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read) }
                .map_err(|_| Offline)?;
            if read == 0 || !take(&buf[..read as usize]) {
                return Ok(());
            }
        }
    }
}

/// Send a question. Returns the status and the text of the answer.
pub fn ask(ask: &Ask) -> Result<(u32, String), Offline> {
    let answer = send(ask)?;
    let mut body = Vec::new();
    answer.read(|part| {
        body.extend_from_slice(part);
        body.len() <= MAX_REPLY
    })?;
    let body = if body.len() > MAX_REPLY { String::new() } else { String::from_utf8_lossy(&body).into_owned() };
    Ok((answer.status, body))
}

pub enum Reply {
    /// Empty when there is no such page.
    Text(String),
    TooQuick,
}

/// Fetch a page over HTTPS.
pub fn get(agent: &str, host: &str, path: &str) -> Result<Reply, Offline> {
    match ask(&Ask::get(agent, host, path))? {
        (200, body) => Ok(Reply::Text(body)),
        (400 | 404, _) => Ok(Reply::Text(String::new())),
        (429, _) => Ok(Reply::TooQuick),
        _ => Err(Offline),
    }
}

/// Fetch a large file from the byte `from` on. `take` gets its parts, and first
/// whether they start there, or at the beginning of the file after all. It returns
/// false to stop.
pub fn download(agent: &str, host: &str, path: &str, from: u64, mut take: impl FnMut(bool, &[u8]) -> bool) -> Result<(), Offline> {
    let range = if from > 0 { format!("Range: bytes={from}-\r\n") } else { String::new() };
    let answer = send(&Ask { headers: &range, patience: 30, ..Ask::get(agent, host, path) })?;
    match answer.status {
        200 | 206 => answer.read(|part| take(answer.status == 206, part)),
        _ => Err(Offline),
    }
}

/// Text as a part of an address: letters, digits and a few signs stay as they are.
pub fn escaped(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, b| {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A program on this computer that answers one question. Returns its port and
    /// what it was asked.
    pub fn answer_once(answer: &'static [u8]) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_millis(300))).unwrap();
            let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
            while let Ok(n @ 1..) = stream.read(&mut buf) {
                all.extend_from_slice(&buf[..n]);
            }
            stream.write_all(answer).unwrap();
            all
        });
        (port, asked)
    }

    #[test]
    fn a_question_arrives_as_it_was_asked() {
        let (port, asked) = answer_once(b"HTTP/1.1 201 Created\r\nContent-Length: 6\r\nConnection: close\r\n\r\n\xD9\x86\xD8\xB9\xD9\x85");
        let question = Ask {
            method: "POST",
            port: Some(port),
            headers: "X-Kind: test\r\n",
            body: b"one\0two",
            ..Ask::get("someone/1.0", "127.0.0.1", "/here?a=%20b")
        };
        let (status, text) = ask(&question).unwrap();
        assert_eq!((status, text.as_str()), (201, "نعم"));
        let asked = String::from_utf8(asked.join().unwrap()).unwrap();
        assert!(asked.starts_with("POST /here?a=%20b HTTP/1.1\r\n"), "{asked}");
        assert!(asked.contains("X-Kind: test\r\n") && asked.contains("User-Agent: someone/1.0\r\n"), "{asked}");
        assert!(asked.ends_with("\r\n\r\none\0two"), "{asked}");
    }

    /// Services refuse a change without a length, and one with two of them.
    #[test]
    fn a_change_without_a_text_has_one_length() {
        let (port, asked) = answer_once(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        let question = Ask { method: "PUT", port: Some(port), headers: "A: b\r\n", ..Ask::get("x", "127.0.0.1", "/v?p=1") };
        assert_eq!(ask(&question).unwrap(), (204, String::new()));
        let asked = String::from_utf8(asked.join().unwrap()).unwrap();
        assert_eq!(asked.matches("Content-Length: 0\r\n").count(), 1, "{asked}");
    }

    #[test]
    fn addresses_are_escaped() {
        assert_eq!(escaped("a b/ü?&=~-_."), "a%20b%2F%C3%BC%3F%26%3D~-_.");
    }

    #[test]
    fn nobody_answers() {
        let port = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        assert!(ask(&Ask { port: Some(port), ..Ask::get("x", "127.0.0.1", "/") }).is_err());
    }
}
