//! Where mods come from (docs/design/skins-library.md §10.1): a link a player pastes, a
//! GameBanana file, or a file on disk. This turns a link into the address of the
//! file itself and fetches it with a size limit.
//!
//! - GameBanana: `gamebanana.com/mods/<id>` (the mod; its files are listed by its apiv11, which
//!   ppo-skins' listing reads) and `gamebanana.com/dl/<file id>` (the file).
//! - MediaFire pages are read for their file's address, Dropbox and Google Drive links asked for the file.
//! - SSBM Nucleus's pages are ppo-skins' (nucleus.rs), by its API.
//! - Any other link to a file (`.zip`, `.rar`, `.7z`, `.pac`, `.pcs`, Melee's `.dat`) is fetched as it is; anything
//!   else is only opened in the browser.

use ppo_common::fetch_error::fetch_error_message;
use ppo_common::node_fetch::{HeadersInit, NodeFetch, Redirect, RequestInit};
use ppo_core::Scope;
use serde::{Deserialize, Serialize};
use std::time::Duration;

const LOG: Scope = Scope::new("mods");

/// The largest file fetched (a costume pack is a few MB; packs with HD portraits tens).
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;
/// The largest page read (a MediaFire page is ~300 KB).
const MAX_PAGE: u64 = 4 * 1024 * 1024;

/// Where a mod is fetched from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SourceRef {
    #[serde(rename_all = "camelCase")]
    Gamebanana {
        mod_id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file_id: Option<u64>,
    },
    Url { url: String },
    /// A file on the machine (client-side only; nothing to fetch again).
    File { name: String },
}

impl SourceRef {
    /// The page a person opens for it (credit and the original download).
    pub fn page(&self) -> Option<String> {
        match self {
            SourceRef::Gamebanana { mod_id, .. } => Some(format!("https://gamebanana.com/mods/{mod_id}")),
            SourceRef::Url { url } => Some(url.clone()),
            SourceRef::File { .. } => None,
        }
    }
}

fn host_and_path(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_lowercase();
    Some((host.strip_prefix("www.").unwrap_or(&host).to_owned(), format!("/{path}")))
}

fn number_after(path: &str, prefix: &str) -> Option<u64> {
    let digits: String = path.strip_prefix(prefix)?.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// What a pasted link (or `gb:<mod id>`) is.
pub fn parse_source(text: &str) -> Option<SourceRef> {
    let text = text.trim();
    if let Some(id) = text.strip_prefix("gb:").and_then(|n| n.parse().ok()) {
        return Some(SourceRef::Gamebanana { mod_id: id, file_id: None });
    }
    let (host, path) = host_and_path(text)?;
    match host.as_str() {
        "gamebanana.com" => {
            // ("/mods/download/<mod id>#FileInfo_<file id>": the mod's list of files, at one of them.)
            if let Some(id) = number_after(&path, "/mods/").or_else(|| number_after(&path, "/mods/download/")) {
                let file_id = path.split_once("#FileInfo_").and_then(|(_, n)| n.parse().ok());
                return Some(SourceRef::Gamebanana { mod_id: id, file_id });
            }
            if let Some(file) = number_after(&path, "/dl/") {
                return Some(SourceRef::Gamebanana { mod_id: 0, file_id: Some(file) });
            }
            None
        }
        _ => Some(SourceRef::Url { url: text.to_owned() }),
    }
}

/// The address of the file itself for a link a mod page gives, or why it can't be fetched here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolve {
    /// Fetch this.
    File(String),
    /// Fetch this page and read the file's address out of it ([`file_in_page`]).
    Page(String),
    /// Only a browser gets it (a host that needs a person, or is gone).
    Browser,
}

/// Whether a link that the player didn't see themselves (in a profile someone shared) may be fetched: from the sites mods
/// are on, over https.
pub fn is_mod_host(url: &str) -> bool {
    const HOSTS: [&str; 7] = ["gamebanana.com", "ssbmnucleus.net", "mediafire.com", "dropbox.com", "dl.dropbox.com", "dl.dropboxusercontent.com", "drive.google.com"];
    // (Our own server's: ppo-skins own_mods.rs.)
    let ours = |host: &str, path: &str| host == "brawlonline.net" && path.starts_with("/v1/mods/");
    url.starts_with("https://") && host_and_path(url).is_some_and(|(host, path)| HOSTS.contains(&host.as_str()) || ours(&host, &path))
}

const FILE_ENDS: [&str; 6] = [".zip", ".rar", ".7z", ".pac", ".pcs", ".dat"];

pub fn resolve(url: &str) -> Resolve {
    let Some((host, path)) = host_and_path(url) else {
        return Resolve::Browser;
    };
    let low = path.to_lowercase();
    let file_like = FILE_ENDS.iter().any(|e| low.split(['?', '#']).next().unwrap_or_default().ends_with(e));
    match host.as_str() {
        "gamebanana.com" if path.starts_with("/dl/") => Resolve::File(url.to_owned()),
        "mediafire.com" => Resolve::Page(url.to_owned()),
        "dropbox.com" | "dl.dropbox.com" | "dl.dropboxusercontent.com" => {
            let base = url.split('#').next().unwrap_or(url);
            let file = if base.contains("dl=0") {
                base.replace("dl=0", "dl=1")
            } else if base.contains("dl=1") || host != "dropbox.com" {
                base.to_owned()
            } else if base.contains('?') {
                format!("{base}&dl=1")
            } else {
                format!("{base}?dl=1")
            };
            Resolve::File(file)
        }
        "drive.google.com" if !path.starts_with("/folderview") => {
            let id = path.strip_prefix("/file/d/").and_then(|r| r.split('/').next()).map(str::to_owned).or_else(|| {
                url.split(['?', '&']).find_map(|p| p.strip_prefix("id=")).map(|s| s.split('#').next().unwrap_or(s).to_owned())
            });
            id.map_or(Resolve::Browser, |id| Resolve::File(format!("https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t")))
        }
        _ if file_like => Resolve::File(url.to_owned()),
        _ => Resolve::Browser,
    }
}

/// The file's address in a host's download page (MediaFire's button: `https://download<N>.mediafire.com/...`).
pub fn file_in_page(page: &str) -> Option<String> {
    for scheme in ["https://download", "http://download"] {
        let mut from = 0;
        while let Some(at) = page[from..].find(scheme) {
            let start = from + at;
            let end = page[start..].find(['"', '\'', ' ', '<', '>']).map_or(page.len(), |e| start + e);
            let url = &page[start..end];
            if host_and_path(url).is_some_and(|(h, _)| h.ends_with(".mediafire.com") && h.starts_with("download")) {
                return Some(url.replace("http://", "https://"));
            }
            from = end;
        }
    }
    None
}

/// What a fetch got.
pub struct Fetched {
    pub status: u16,
    pub bytes: Vec<u8>,
    /// The file's name: the answer's `content-disposition`, else the last part of the final address.
    pub name: String,
}

fn name_of(disposition: Option<&str>, url: &str) -> String {
    if let Some(d) = disposition {
        for part in d.split(';').map(str::trim) {
            if let Some(v) = part.strip_prefix("filename*=UTF-8''").or_else(|| part.strip_prefix("filename=")) {
                let v = v.trim_matches('"');
                if !v.is_empty() {
                    return percent_decode(v);
                }
            }
        }
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    percent_decode(path.rsplit('/').next().unwrap_or("download")).replace('+', " ")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How long a host may send nothing. (A download of GameBanana's that stopped halfway waited for ever.)
const STALL: Duration = Duration::from_secs(30);

/// How long a mod's file may send nothing before it is asked for again from where it stopped, and how often it is asked
/// for in all. GameBanana's downloads go silent for good while a new one of the same file comes at once (bug report
/// #1152); the first byte of a file nobody fetched lately has taken 12 s.
const FILE_STALL: Duration = Duration::from_secs(15);
const FILE_ASKS: u32 = 4;

const GONE: &str = "The file is gone from its host.";

/// Told how a download goes: the bytes here, and of how many (0: the host doesn't say).
pub type OnBytes = std::sync::Arc<dyn Fn(u64, u64) + Send + Sync>;

/// The header that says who asks.
fn who() -> (String, String) {
    ("user-agent".to_owned(), "Mozilla/5.0 (compatible; BrawlOnline)".to_owned())
}

/// Asks for `url` and nothing more: where it leads isn't followed, what it sends isn't read. For a host that counts.
pub async fn ask(url: &str) -> Result<(), String> {
    let init = RequestInit { headers: HeadersInit::List(vec![who()]), redirect: Redirect::Manual, ..RequestInit::default() };
    match tokio::time::timeout(STALL, NodeFetch.request(url, init)).await {
        Ok(Ok(answer)) if answer.status < 400 => Ok(()),
        Ok(Ok(answer)) => Err(format!("answered {}", answer.status)),
        Ok(Err(e)) => Err(fetch_error_message(&e)),
        Err(_) => Err(format!("nothing for {} s", STALL.as_secs())),
    }
}

/// GET `url` (redirects followed), at most `max` bytes.
pub async fn get(url: &str, max: u64) -> Result<Fetched, String> {
    get_within(url, max, STALL, 1, None).await
}

/// [`get`] of a mod's file, telling `on_bytes` how it goes. A host that answers with a page has no such file (any more):
/// GameBanana sends one who asks for a file its author replaced on to the mod's page, Dropbox and Google Drive say so.
pub async fn get_file(url: &str, max: u64, on_bytes: Option<&OnBytes>) -> Result<Fetched, String> {
    let got = get_within(url, max, FILE_STALL, FILE_ASKS, on_bytes).await?;
    if is_page(&got.bytes) {
        LOG.warn(format!("{url}: a page in place of the file"));
        return Err(GONE.into());
    }
    if got.bytes.is_empty() {
        LOG.warn(format!("{url}: {} with nothing in it", got.status));
        return Err(format!("{} stopped answering", host_and_path(url).map(|(h, _)| h).unwrap_or_default()));
    }
    Ok(got)
}

/// GET `url`, asked for `asks` times at most: again, from the byte it stopped at, when nothing comes for `stall` or the
/// download breaks off. (A host that can't be reached at all isn't asked again.)
async fn get_within(url: &str, max: u64, stall: Duration, asks: u32, on_bytes: Option<&OnBytes>) -> Result<Fetched, String> {
    let host = host_and_path(url).map(|(h, _)| h).unwrap_or_default();
    // (The page says only that; the log says why.)
    let gone_quiet = |here: usize, why: String| {
        LOG.warn(format!("{host}: {why} ({here} bytes here)"));
        format!("{host} stopped answering")
    };
    let silence = || format!("nothing for {} s", stall.as_secs());
    let mut got = Fetched { status: 0, bytes: Vec::new(), name: String::new() };
    let mut total = 0;
    let mut quiet = String::new();
    for _ in 0..asks {
        let here = got.bytes.len();
        let mut headers = vec![who()];
        if here > 0 {
            headers.push(("range".to_owned(), format!("bytes={here}-")));
        }
        let answer = match tokio::time::timeout(stall, NodeFetch.get_with(url, headers)).await {
            Ok(answer) => answer.map_err(|e| gone_quiet(here, fetch_error_message(&e)))?,
            Err(_) => {
                quiet = gone_quiet(here, silence());
                continue;
            }
        };
        if matches!(answer.status, 404 | 410) {
            return Err(GONE.into());
        }
        if !answer.ok() {
            return Err(format!("{host} answered {}", answer.status));
        }
        // The rest of the same file, else all of it again.
        let range = answer.header("content-range").unwrap_or_default();
        let goes_on = here > 0 && answer.status == 206 && range.starts_with(&format!("bytes {here}-")) && range.ends_with(&format!("/{total}"));
        if !goes_on {
            got.bytes.clear();
            if answer.status == 206 {
                quiet = gone_quiet(here, format!("another part than asked for: {range}"));
                continue;
            }
            total = answer.header("content-length").and_then(|l| l.parse::<u64>().ok()).unwrap_or(0);
            if total > max {
                return Err("The file is too large.".into());
            }
            got.status = answer.status;
            got.name = name_of(answer.header("content-disposition").as_deref(), if answer.url.is_empty() { url } else { &answer.url });
        }
        let Some(mut body) = answer.body else { return Ok(got) };
        quiet = loop {
            let why = match tokio::time::timeout(stall, body.chunk()).await {
                Ok(Ok(Some(chunk))) => {
                    got.bytes.extend_from_slice(&chunk);
                    if got.bytes.len() as u64 > max {
                        return Err("The file is too large.".into());
                    }
                    if let Some(tell) = on_bytes {
                        tell(got.bytes.len() as u64, total);
                    }
                    continue;
                }
                Ok(Ok(None)) => return Ok(got),
                Ok(Err(e)) => fetch_error_message(&e),
                Err(_) => silence(),
            };
            break gone_quiet(got.bytes.len(), why);
        };
    }
    Err(quiet)
}

/// The waits before [`get_json`] asks again.
const AGAIN: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

/// [`get`] of an API's answer. One that is no JSON is asked for again: GameBanana has answered requests that succeeded
/// with nothing in them for half a minute (bug report #1147).
pub async fn get_json(url: &str, max: u64) -> Result<serde_json::Value, String> {
    get_json_within(url, max, &AGAIN).await
}

async fn get_json_within(url: &str, max: u64, again: &[Duration]) -> Result<serde_json::Value, String> {
    let host = host_and_path(url).map(|(h, _)| h).unwrap_or_default();
    let mut waits = again.iter();
    loop {
        let got = get(url, max).await?;
        let err = match serde_json::from_slice(&got.bytes) {
            Ok(json) => return Ok(json),
            Err(err) => err,
        };
        let start: String = String::from_utf8_lossy(&got.bytes[..got.bytes.len().min(80)]).escape_debug().collect();
        LOG.warn(format!("{host}: {} with {} bytes that are no JSON ({err}): {start}", got.status, got.bytes.len()));
        let Some(wait) = waits.next() else { return Err(format!("{host} stopped answering")) };
        tokio::time::sleep(*wait).await;
    }
}

/// Fetches the file a download link stands for (a MediaFire page read for its file first).
pub async fn fetch_link(url: &str) -> Result<Fetched, String> {
    let file = match resolve(url) {
        Resolve::File(file) => file,
        Resolve::Page(page) => {
            let html = get(&page, MAX_PAGE).await?;
            file_in_page(&String::from_utf8_lossy(&html.bytes)).ok_or(GONE)?
        }
        Resolve::Browser => return Err("This link only opens in a browser.".into()),
    };
    get_file(&file, MAX_DOWNLOAD, None).await
}

/// `bytes` are a web page, not a file.
fn is_page(bytes: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).trim_start_matches('\u{feff}').trim_start().to_lowercase();
    start.starts_with("<!doctype html") || start.starts_with("<html")
}

/// `s` as one value of an address's query.
pub fn url_part(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_profile_may_name_our_own_servers_mods() {
        assert!(is_mod_host("https://brawlonline.net/v1/mods/12/mario.zip"));
        assert!(is_mod_host("https://ssbmnucleus.net/post/16250"));
        assert!(!is_mod_host("http://brawlonline.net/v1/mods/12/mario.zip"));
        assert!(!is_mod_host("https://brawlonline.net/v1/admin/mods"));
        assert!(!is_mod_host("https://brawlonline.net.example.com/v1/mods/12/mario.zip"));
    }

    #[tokio::test]
    async fn a_download_that_stops_is_given_up() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/a.zip", server.local_addr().unwrap());
        let host = tokio::spawn(async move {
            let (mut c, _) = server.accept().await.unwrap();
            let _ = c.read(&mut [0; 2048]).await;
            c.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\nhalf").await.unwrap();
            std::future::pending::<()>().await
        });
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let t = told.clone();
        let on_bytes: OnBytes = std::sync::Arc::new(move |here, of| t.lock().unwrap().push((here, of)));
        let got = get_within(&url, 1000, Duration::from_millis(300), 1, Some(&on_bytes)).await;
        assert!(got.as_ref().err().is_some_and(|e| e.ends_with("stopped answering")), "{:?}", got.err());
        assert_eq!(*told.lock().unwrap(), [(4, 100)]);
        host.abort();
    }

    /// A host whose address sends one on to the file, which stops after four bytes unless a part is asked for. `rest`: its
    /// answer to that. Tells what was asked for.
    async fn host_that_stops(rest: &'static str) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/dl/5", server.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = asked.clone();
        tokio::spawn(async move {
            let mut open = Vec::new();
            while let Ok((mut c, _)) = server.accept().await {
                let mut b = [0; 2048];
                let n = c.read(&mut b).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&b[..n]).to_lowercase();
                let range = request.lines().find_map(|l| l.strip_prefix("range: ")).unwrap_or("all").to_owned();
                let answer = if request.starts_with("get /dl/") {
                    "HTTP/1.1 302 Found\r\nconnection: close\r\nlocation: /mario.zip\r\ncontent-length: 0\r\n\r\n"
                } else {
                    let first = range == "all" && log.lock().unwrap().is_empty();
                    log.lock().unwrap().push(range);
                    if first { "HTTP/1.1 200 OK\r\ncontent-length: 8\r\n\r\nPK12" } else { rest }
                };
                c.write_all(answer.as_bytes()).await.unwrap();
                open.push(c);
            }
        });
        (url, asked)
    }

    #[tokio::test]
    async fn a_file_that_stops_goes_on_from_there() {
        let stall = Duration::from_millis(300);
        let part = "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes 4-7/8\r\ncontent-length: 4\r\n\r\n3456";
        let (url, asked) = host_that_stops(part).await;
        let got = get_within(&url, 1000, stall, 2, None).await.unwrap();
        assert_eq!((got.status, got.bytes.as_slice(), got.name.as_str()), (200, &b"PK123456"[..], "mario.zip"));
        assert_eq!(*asked.lock().unwrap(), ["all", "bytes=4-"]);

        // A host that knows no parts sends all of it.
        let (url, _) = host_that_stops("HTTP/1.1 200 OK\r\ncontent-length: 8\r\n\r\nPK123456").await;
        assert_eq!(get_within(&url, 1000, stall, 2, None).await.unwrap().bytes, b"PK123456");

        // Another file by now: from the start.
        let (url, asked) = host_that_stops("HTTP/1.1 206 Partial Content\r\ncontent-range: bytes 4-8/9\r\ncontent-length: 5\r\n\r\nother").await;
        assert!(get_within(&url, 1000, stall, 3, None).await.is_err());
        assert_eq!(*asked.lock().unwrap(), ["all", "bytes=4-", "all"]);
    }

    /// A host that gives each of `answers` once, in turn.
    async fn host_of(answers: Vec<Vec<u8>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        tokio::spawn(async move {
            for a in answers {
                let (mut c, _) = server.accept().await.unwrap();
                let _ = c.read(&mut [0; 2048]).await;
                let head = format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n", a.len());
                c.write_all(head.as_bytes()).await.unwrap();
                c.write_all(&a).await.unwrap();
            }
        });
        at
    }

    #[tokio::test]
    async fn a_page_in_place_of_the_file_is_no_file() {
        let page = b"\n<!DOCTYPE html><html>Gone</html>".to_vec();
        let link = format!("{}/a.zip", host_of(vec![page.clone(), page, b"PK file".to_vec()]).await);
        assert_eq!(get_file(&link, 1000, None).await.err().as_deref(), Some(GONE));
        assert_eq!(fetch_link(&link).await.err().as_deref(), Some(GONE));
        assert_eq!(fetch_link(&link).await.unwrap().bytes, b"PK file");
    }

    #[tokio::test]
    async fn an_empty_answer_is_no_file() {
        let link = format!("{}/a.zip", host_of(vec![vec![]]).await);
        assert!(get_file(&link, 1000, None).await.err().is_some_and(|e| e.ends_with("stopped answering")));
    }

    #[tokio::test]
    async fn an_answer_with_nothing_in_it_is_asked_for_again() {
        let again = [Duration::from_millis(1); 2];
        let url = format!("{}/Mod/1", host_of(vec![vec![], b"<html>".to_vec(), b"{\"_idRow\":1}".to_vec()]).await);
        assert_eq!(get_json_within(&url, 1000, &again).await, Ok(serde_json::json!({ "_idRow": 1 })));
        let url = format!("{}/Mod/1", host_of(vec![vec![]; 3]).await);
        assert!(get_json_within(&url, 1000, &again).await.is_err_and(|e| e.ends_with("stopped answering")));
    }

    #[test]
    fn reads_pasted_links() {
        assert_eq!(parse_source("https://gamebanana.com/mods/247084"), Some(SourceRef::Gamebanana { mod_id: 247084, file_id: None }));
        assert_eq!(
            parse_source("https://gamebanana.com/mods/download/742771#FileInfo_1895786"),
            Some(SourceRef::Gamebanana { mod_id: 742771, file_id: Some(1895786) })
        );
        assert_eq!(parse_source("gb:12"), Some(SourceRef::Gamebanana { mod_id: 12, file_id: None }));
        assert_eq!(parse_source("https://gamebanana.com/dl/489230"), Some(SourceRef::Gamebanana { mod_id: 0, file_id: Some(489230) }));
        assert_eq!(parse_source("https://x.org/a.zip"), Some(SourceRef::Url { url: "https://x.org/a.zip".into() }));
        assert_eq!(parse_source("not a link"), None);
        let s = SourceRef::Gamebanana { mod_id: 1, file_id: Some(2) };
        assert_eq!(serde_json::to_value(&s).unwrap(), serde_json::json!({ "kind": "gamebanana", "modId": 1, "fileId": 2 }));
    }

    #[test]
    fn resolves_hosts() {
        assert_eq!(resolve("https://gamebanana.com/dl/5"), Resolve::File("https://gamebanana.com/dl/5".into()));
        assert_eq!(resolve("http://www.mediafire.com/?2012b4ura1ov9bq"), Resolve::Page("http://www.mediafire.com/?2012b4ura1ov9bq".into()));
        assert_eq!(
            resolve("https://www.dropbox.com/s/5wf/Smash%203%20Mario.zip?dl=0"),
            Resolve::File("https://www.dropbox.com/s/5wf/Smash%203%20Mario.zip?dl=1".into())
        );
        assert_eq!(resolve("https://www.dropbox.com/s/83j/cosmicmario.zip"), Resolve::File("https://www.dropbox.com/s/83j/cosmicmario.zip?dl=1".into()));
        assert_eq!(
            resolve("https://drive.google.com/file/d/AbC_1/view?usp=sharing"),
            Resolve::File("https://drive.usercontent.google.com/download?id=AbC_1&export=download&confirm=t".into())
        );
        assert_eq!(resolve("https://archive.org/download/x/Mario.rar"), Resolve::File("https://archive.org/download/x/Mario.rar".into()));
        assert_eq!(resolve("https://drive.google.com/folderview?id=AbC_1"), Resolve::Browser);
        assert_eq!(resolve("https://dl.dropbox.com/s/k8y/Over 9000?dl=0"), Resolve::File("https://dl.dropbox.com/s/k8y/Over 9000?dl=1".into()));
        assert_eq!(resolve("http://www.box.net/shared/xedlge1x34"), Resolve::Browser);
        assert_eq!(resolve("http://forums.kc-mm.com/index.php?topic=1"), Resolve::Browser);
    }

    #[test]
    fn finds_mediafires_file() {
        let page = r#"<a class="input popsok" aria-label="Download file" href="http://download1334.mediafire.com/abc/2012b/Mario+Mafio.rar" id="downloadButton">"#;
        assert_eq!(file_in_page(page).as_deref(), Some("https://download1334.mediafire.com/abc/2012b/Mario+Mafio.rar"));
        assert_eq!(file_in_page(r#"<a href="https://www.mediafire.com/upgrade">"#), None);
        assert_eq!(name_of(None, "https://download1334.mediafire.com/abc/2012b/Mario+Mafio.rar"), "Mario Mafio.rar");
        assert_eq!(name_of(Some("attachment; filename=\"fox.7z\""), "https://x/y"), "fox.7z");
    }
}
