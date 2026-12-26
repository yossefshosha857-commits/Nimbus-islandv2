// The volume inside Spotify itself, through its web service, for those who connect
// their account. Everyone does that with an app of their own at Spotify, so the
// island never sees a password, and nobody else is in between. Without this the
// volume mixer of Windows is used, as for every other player.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::core::HSTRING;
use windows::Data::Json::JsonObject;

use crate::player::Player;
use crate::secure::{base64url, protect, random, sha256, unprotect};
use crate::settings::settings_path;
use crate::web::{self, escaped, Ask, Offline};

const AGENT: &str = "volume-control/1.0";
const PORT: u16 = 43879;
/// Where Spotify sends the browser when the user has agreed. It is on this
/// computer, and has to be entered at Spotify exactly like this.
pub const REDIRECT: &str = "http://127.0.0.1:43879/callback";
/// Where the user makes the app.
pub const DASHBOARD: &str = "https://developer.spotify.com/dashboard";
/// The first page that the browser opens. It leads to Spotify.
const START: &str = "http://127.0.0.1:43879/";
/// The number of an app has so many letters and digits.
pub const CLIENT_CHARS: usize = 32;
/// See what is playing and change it. Nothing about the user is asked for.
const SCOPE: &str = "user-read-playback-state user-modify-playback-state";
/// How long the page of Spotify may stay open.
const PATIENCE: Duration = Duration::from_secs(300);

/// What the settings tell about the connection.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Link {
    Off,
    /// The page of Spotify is open in the browser.
    Waiting,
    On,
    /// The user or Spotify said no.
    Refused,
    Offline,
}

pub struct Account {
    client: String,
    /// Gets a new `token` when the old one is too old.
    refresh: String,
    token: String,
    until: Instant,
}

fn path() -> PathBuf {
    settings_path().with_file_name("spotify.dat")
}

/// The number of the user's app, and the account if it is connected.
pub fn load() -> (String, Option<Account>) {
    let kept = std::fs::read(path()).ok().and_then(|all| unprotect(&all)).and_then(|all| String::from_utf8(all).ok());
    let kept = kept.unwrap_or_default();
    let (client, refresh) = kept.split_once('\n').unwrap_or((&kept, ""));
    let account = (!refresh.is_empty()).then(|| Account::new(client, refresh));
    (client.to_string(), account)
}

fn save(client: &str, refresh: &str) {
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Some(all) = protect(format!("{client}\n{refresh}").as_bytes()) {
        let _ = std::fs::write(path, all);
    }
}

pub fn is_client(text: &str) -> bool {
    text.len() == CLIENT_CHARS && text.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Is this the program of Spotify itself?
pub fn plays(player: &Player) -> bool {
    let app = player.app.to_lowercase();
    app == "spotify" || app == "spotify.exe" || app.starts_with("spotifyab.spotifymusic")
}

/// Why something was not done.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    Offline,
    /// The user has taken the permission back.
    Refused,
    /// Nothing is playing, or this account may not do it.
    NotNow,
}

impl From<Offline> for Trouble {
    fn from(_: Offline) -> Self {
        Trouble::Offline
    }
}

fn text_of(o: &JsonObject, name: &str) -> String {
    o.GetNamedString(&HSTRING::from(name)).map_or(String::new(), |s| s.to_string_lossy())
}

impl Account {
    fn new(client: &str, refresh: &str) -> Account {
        Account { client: client.to_string(), refresh: refresh.to_string(), token: String::new(), until: Instant::now() }
    }

    /// Forget it. The number of the app stays, so it is not needed again.
    pub fn end(self) {
        save(&self.client, "");
    }

    /// Take the answer to a question for a token.
    fn take(&mut self, status: u32, answer: &str) -> Result<(), Trouble> {
        if (400..500).contains(&status) && status != 429 {
            return Err(Trouble::Refused);
        }
        let o = JsonObject::Parse(&HSTRING::from(answer)).map_err(|_| Trouble::Offline)?;
        let token = text_of(&o, "access_token");
        if status != 200 || token.is_empty() {
            return Err(Trouble::Offline);
        }
        let seconds = o.GetNamedNumber(&HSTRING::from("expires_in")).unwrap_or(3600.0).clamp(60.0, 86_400.0);
        // It is renewed a little before its time.
        (self.token, self.until) = (token, Instant::now() + Duration::from_secs(seconds as u64 - 30));
        let refresh = text_of(&o, "refresh_token");
        if !refresh.is_empty() && refresh != self.refresh {
            self.refresh = refresh;
            save(&self.client, &self.refresh);
        }
        Ok(())
    }

    fn ask_token(&mut self, form: &str) -> Result<(), Trouble> {
        let ask = Ask {
            method: "POST",
            headers: "Content-Type: application/x-www-form-urlencoded\r\n",
            body: form.as_bytes(),
            ..Ask::get(AGENT, "accounts.spotify.com", "/api/token")
        };
        let (status, answer) = web::ask(&ask)?;
        self.take(status, &answer)
    }

    fn ask(&mut self, method: &str, path: &str) -> Result<(u32, String), Trouble> {
        if Instant::now() >= self.until {
            let form = format!("grant_type=refresh_token&refresh_token={}&client_id={}", escaped(&self.refresh), escaped(&self.client));
            self.ask_token(&form)?;
        }
        let headers = format!("Authorization: Bearer {}\r\n", self.token);
        let answer = web::ask(&Ask { method, headers: &headers, ..Ask::get(AGENT, "api.spotify.com", path) })?;
        match answer.0 {
            200..=299 => Ok(answer),
            401 => {
                self.until = Instant::now(); // The next question gets a new token first.
                Err(Trouble::NotNow)
            }
            500.. => Err(Trouble::Offline),
            _ => Err(Trouble::NotNow),
        }
    }

    pub fn volume(&mut self) -> Result<f32, Trouble> {
        let (_, answer) = self.ask("GET", "/v1/me/player")?;
        volume_in(&answer).ok_or(Trouble::NotNow)
    }

    pub fn set_volume(&mut self, volume: f32) -> Result<(), Trouble> {
        let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as u32;
        self.ask("PUT", &format!("/v1/me/player/volume?volume_percent={percent}")).map(|_| ())
    }
}

/// The volume in the answer to the question what is playing. It is empty when
/// nothing is, and some devices keep their volume to themselves.
fn volume_in(answer: &str) -> Option<f32> {
    let all = JsonObject::Parse(&HSTRING::from(answer)).ok()?;
    let device = all.GetNamedObject(&HSTRING::from("device")).ok()?;
    let percent = device.GetNamedNumber(&HSTRING::from("volume_percent")).ok()?;
    let changes = device.GetNamedBoolean(&HSTRING::from("supports_volume")).unwrap_or(true);
    (changes && (0.0..=100.0).contains(&percent)).then_some(percent as f32 / 100.0)
}

// ---------------------------------------------------------------------------
// Connecting
// ---------------------------------------------------------------------------

/// Let the user agree in the browser. `open` shows a page there, and `wanted` tells
/// whether the answer is still waited for.
pub fn connect(client: &str, open: impl Fn(&str) -> bool, wanted: impl Fn() -> bool) -> Result<Account, Link> {
    let secret = random::<48>().map(|r| base64url(&r)).ok_or(Link::Refused)?;
    let state = random::<18>().map(|r| base64url(&r)).ok_or(Link::Refused)?;
    let proof = sha256(secret.as_bytes()).map(|s| base64url(&s)).ok_or(Link::Refused)?;
    let listener = listen(&wanted).ok_or(Link::Refused)?;
    // A short address opens in every browser, and from there it goes to the long one.
    if !open(START) {
        return Err(Link::Refused);
    }
    let code = wait_for_code(&listener, &state, &address(client, &state, &proof), &wanted)?;
    let mut account = Account::new(client, "");
    let form = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={secret}",
        escaped(&code), escaped(REDIRECT), escaped(client)
    );
    match account.ask_token(&form) {
        Ok(()) if !account.refresh.is_empty() => Ok(account),
        Err(Trouble::Offline) => Err(Link::Offline),
        _ => Err(Link::Refused),
    }
}

/// An earlier try may need a moment to give up its place.
fn listen(wanted: &impl Fn() -> bool) -> Option<TcpListener> {
    for _ in 0..20 {
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", PORT)) {
            listener.set_nonblocking(true).ok()?;
            return Some(listener);
        }
        if !wanted() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// The page where the user agrees.
fn address(client: &str, state: &str, proof: &str) -> String {
    format!(
        "https://accounts.spotify.com/authorize?response_type=code&client_id={}&scope={}&redirect_uri={}\
         &state={state}&code_challenge_method=S256&code_challenge={proof}",
        escaped(client), escaped(SCOPE), escaped(REDIRECT)
    )
}

fn wait_for_code(listener: &TcpListener, state: &str, page: &str, wanted: &impl Fn() -> bool) -> Result<String, Link> {
    let until = Instant::now() + PATIENCE;
    while wanted() && Instant::now() < until {
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(60));
            continue;
        };
        let line = first_line(&mut stream).unwrap_or_default();
        if line.starts_with("GET / ") {
            let head = format!("HTTP/1.1 302 Found\r\nLocation: {page}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            continue;
        }
        let answer = answer_in(&line, state);
        reply(&mut stream, answer.as_ref().map(Result::is_ok));
        // Browsers also ask for a small picture, which there is not.
        if let Some(answer) = answer {
            return answer.map_err(|_| Link::Refused);
        }
    }
    Err(Link::Off)
}

/// "GET /callback?code=... HTTP/1.1"
fn first_line(stream: &mut TcpStream) -> Option<String> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let (mut all, mut buf) = (Vec::new(), [0u8; 2048]);
    while !all.windows(4).any(|w| w == b"\r\n\r\n") && all.len() < 16 * 1024 {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => all.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    Some(String::from_utf8_lossy(&all).lines().next()?.to_string())
}

/// The code in the address that the browser was sent to, or an error if the user
/// said no. None: this was something else.
fn answer_in(line: &str, state: &str) -> Option<Result<String, ()>> {
    let address = line.strip_prefix("GET ")?.split(' ').next()?;
    let words = address.strip_prefix("/callback?")?;
    let value = |name: &str| words.split('&').find_map(|w| w.split_once('=').filter(|(n, _)| *n == name)).map(|(_, v)| v);
    // Somebody else's answer does not have the right state.
    if value("state") != Some(state) {
        return None;
    }
    Some(value("code").filter(|c| !c.is_empty()).map(str::to_string).ok_or(()))
}

fn reply(stream: &mut TcpStream, done: Option<bool>) {
    let (status, sign, english, arabic) = match done {
        None => ("404 Not Found", "", "", ""),
        Some(true) => ("200 OK", "&#10003;", "Connected. You can close this page.", "تم الربط. يمكنك إغلاق هذه الصفحة."),
        Some(false) => ("200 OK", "&#10005;", "Not connected. You can close this page.", "لم يتم الربط. يمكنك إغلاق هذه الصفحة."),
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Nimbus Island</title><body style=\"margin:0;height:100vh;\
         display:grid;place-content:center;text-align:center;background:#101014;color:#fff;font:18px Segoe UI\">\
         <div style=\"font-size:56px;color:#4da3ff\">{sign}</div><p>{english}<p dir=rtl>{arabic}"
    );
    let page = if status.starts_with("404") { String::new() } else { page };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        page.len()
    );
    let _ = stream.write_all((head + &page).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_of_the_browser_is_read() {
        let line = "GET /callback?code=AQB_x-1&state=abc HTTP/1.1";
        assert_eq!(answer_in(line, "abc"), Some(Ok("AQB_x-1".into())));
        assert_eq!(answer_in(line, "other"), None);
        assert_eq!(answer_in("GET /callback?error=access_denied&state=abc HTTP/1.1", "abc"), Some(Err(())));
        assert_eq!(answer_in("GET /favicon.ico HTTP/1.1", "abc"), None);
        assert_eq!(answer_in("POST /callback?code=a&state=abc HTTP/1.1", "abc"), None);
        assert_eq!(answer_in("", "abc"), None);
    }

    #[test]
    fn the_page_to_agree_is_complete() {
        let page = address("0123456789abcdef0123456789ABCDEF", "st", "pr");
        for part in [
            "https://accounts.spotify.com/authorize?response_type=code&",
            "&client_id=0123456789abcdef0123456789ABCDEF&",
            "&redirect_uri=http%3A%2F%2F127.0.0.1%3A43879%2Fcallback&",
            "&scope=user-read-playback-state%20user-modify-playback-state&",
            "&state=st&code_challenge_method=S256&code_challenge=pr",
        ] {
            assert!(page.contains(part), "{part} in {page}");
        }
        assert!(REDIRECT.starts_with(START) && START.contains(&PORT.to_string()));
    }

    #[test]
    fn answers_of_spotify_are_understood() {
        let playing = r#"{"device":{"id":"x","is_active":true,"supports_volume":true,"volume_percent":59},"is_playing":true}"#;
        assert_eq!(volume_in(playing), Some(0.59));
        assert_eq!(volume_in(&playing.replace("true,\"volume_percent", "false,\"volume_percent")), None);
        assert_eq!(volume_in(&playing.replace("59", "null")), None);
        assert_eq!(volume_in(""), None);

        let mut account = Account::new("client", "old");
        assert_eq!(account.take(400, r#"{"error":"invalid_grant"}"#), Err(Trouble::Refused));
        assert_eq!(account.take(503, "busy"), Err(Trouble::Offline));
        assert_eq!(account.take(200, r#"{"access_token":"t","refresh_token":"old","expires_in":3600}"#), Ok(()));
        assert_eq!((account.token.as_str(), account.refresh.as_str()), ("t", "old"));
        let left = account.until - Instant::now();
        assert!(left > Duration::from_secs(3500) && left < Duration::from_secs(3600));
    }

    #[test]
    fn only_spotify_itself_is_meant() {
        let player = |app: &str| Player { app: app.into(), playing: true };
        for app in ["Spotify.exe", "spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"] {
            assert!(plays(&player(app)), "{app}");
        }
        for app in ["spotifast.exe", "Brave", "", "Spotify Helper"] {
            assert!(!plays(&player(app)), "{app}");
        }
        assert!(is_client("0123456789abcdef0123456789abcdef"));
        assert!(!is_client("0123456789abcdef") && !is_client("0123456789abcdef0123456789abcde/"));
    }

    /// Plays the browser: the right answer is taken, others are not.
    #[test]
    fn the_island_waits_for_the_browser() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let browser = std::thread::spawn(move || {
            ["/", "/favicon.ico", "/callback?code=bad&state=other", "/callback?code=good&state=mine"].map(|path| {
                let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
                write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
                let mut page = String::new();
                stream.read_to_string(&mut page).unwrap();
                page
            })
        });
        assert_eq!(wait_for_code(&listener, "mine", "https://there/?a=b", &|| true), Ok("good".to_string()));
        let pages = browser.join().unwrap();
        assert!(pages[0].starts_with("HTTP/1.1 302") && pages[0].contains("\r\nLocation: https://there/?a=b\r\n"));
        assert!(pages[1].starts_with("HTTP/1.1 404") && pages[2].starts_with("HTTP/1.1 404"));
        assert!(pages[3].starts_with("HTTP/1.1 200") && pages[3].contains("Connected."));
        assert_eq!(wait_for_code(&listener, "mine", "", &|| false), Err(Link::Off));
    }
}
