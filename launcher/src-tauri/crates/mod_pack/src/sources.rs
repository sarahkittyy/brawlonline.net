//! Where mods come from (docs/design/skins-library.md §10.1): a link a player pastes, a
//! Brawl Mart entry, a GameBanana file, or a file on disk. This turns a link into the address of the
//! file itself and fetches it with a size limit.
//!
//! - GameBanana: `gamebanana.com/mods/<id>` (the mod; its files are listed by its apiv11, which
//!   ppo-skins' listing reads) and `gamebanana.com/dl/<file id>` (the file).
//! - Brawl Mart (`brawlm.art`), an archive of the old Brawl Vault: no API; its search and mod pages are
//!   server-rendered, and their React flight data carries each entry's fields
//!   ([`parse_mart_search`], [`parse_mart_mod`]). An entry's download is the link its author
//!   submitted, years ago: MediaFire pages are read for their file's address, Dropbox links asked for
//!   the file, direct links taken as they are; anything else is only opened in the browser.
//! - Any other link to a file (`.zip`, `.rar`, `.7z`, `.pac`, `.pcs`) is fetched as it is.

use ppo_common::node_fetch::NodeFetch;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// The largest file fetched (a costume pack is a few MB; packs with HD portraits tens).
pub const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;
/// The largest page read (a MediaFire page is ~300 KB, a Brawl Mart search ~100 KB).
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
    #[serde(rename_all = "camelCase")]
    BrawlMart { id: String, share: String },
    Url { url: String },
    /// A file on the machine (client-side only; nothing to fetch again).
    File { name: String },
}

impl SourceRef {
    /// The page a person opens for it (credit and the original download).
    pub fn page(&self) -> Option<String> {
        match self {
            SourceRef::Gamebanana { mod_id, .. } => Some(format!("https://gamebanana.com/mods/{mod_id}")),
            SourceRef::BrawlMart { id, share } => Some(format!("https://brawlm.art/mod/{id}/{share}")),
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
            if let Some(id) = number_after(&path, "/mods/") {
                return Some(SourceRef::Gamebanana { mod_id: id, file_id: None });
            }
            if let Some(file) = number_after(&path, "/dl/") {
                return Some(SourceRef::Gamebanana { mod_id: 0, file_id: Some(file) });
            }
            None
        }
        "brawlm.art" => {
            let mut parts = path.trim_start_matches("/mod/").split(['/', '?', '#']);
            let id = parts.next().filter(|s| !s.is_empty() && !path.starts_with("/search"))?.to_owned();
            let share = parts.next().unwrap_or_default().to_owned();
            path.starts_with("/mod/").then_some(SourceRef::BrawlMart { id, share })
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

const FILE_ENDS: [&str; 5] = [".zip", ".rar", ".7z", ".pac", ".pcs"];

pub fn resolve(url: &str) -> Resolve {
    let Some((host, path)) = host_and_path(url) else {
        return Resolve::Browser;
    };
    let low = path.to_lowercase();
    let file_like = FILE_ENDS.iter().any(|e| low.split(['?', '#']).next().unwrap_or_default().ends_with(e));
    match host.as_str() {
        "gamebanana.com" if path.starts_with("/dl/") => Resolve::File(url.to_owned()),
        "mediafire.com" => Resolve::Page(url.to_owned()),
        h if h == "dropbox.com" || h == "dl.dropboxusercontent.com" => {
            let base = url.split('#').next().unwrap_or(url);
            let file = if base.contains("dl=0") {
                base.replace("dl=0", "dl=1")
            } else if base.contains("dl=1") || h != "dropbox.com" {
                base.to_owned()
            } else if base.contains('?') {
                format!("{base}&dl=1")
            } else {
                format!("{base}?dl=1")
            };
            Resolve::File(file)
        }
        "drive.google.com" => {
            let id = path.strip_prefix("/file/d/").and_then(|r| r.split('/').next()).map(str::to_owned).or_else(|| {
                url.split(['?', '&']).find_map(|p| p.strip_prefix("id=")).map(|s| s.split('#').next().unwrap_or(s).to_owned())
            });
            id.map_or(Resolve::Browser, |id| Resolve::File(format!("https://drive.google.com/uc?export=download&id={id}")))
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

/// Told how a download goes: the bytes here, and of how many (0: the host doesn't say).
pub type OnBytes = std::sync::Arc<dyn Fn(u64, u64) + Send + Sync>;

/// GET `url` (redirects followed), at most `max` bytes.
pub async fn get(url: &str, max: u64) -> Result<Fetched, String> {
    get_within(url, max, STALL, None).await
}

/// [`get`], telling `on_bytes` how it goes.
pub async fn get_telling(url: &str, max: u64, on_bytes: Option<&OnBytes>) -> Result<Fetched, String> {
    get_within(url, max, STALL, on_bytes).await
}

async fn get_within(url: &str, max: u64, stall: Duration, on_bytes: Option<&OnBytes>) -> Result<Fetched, String> {
    let headers = vec![("user-agent".to_owned(), "Mozilla/5.0 (compatible; BrawlOnline)".to_owned())];
    let host = host_and_path(url).map(|(h, _)| h).unwrap_or_default();
    let stalled = |_| format!("{host} stopped answering");
    let answer = tokio::time::timeout(stall, NodeFetch.get_with(url, headers)).await.map_err(stalled)?.map_err(|e| format!("{e:?}"))?;
    if !answer.ok() {
        return Err(format!("{host} answered {}", answer.status));
    }
    let total = answer.header("content-length").and_then(|l| l.parse::<u64>().ok()).unwrap_or(0);
    if total > max {
        return Err("The file is too large.".into());
    }
    let name = name_of(answer.header("content-disposition").as_deref(), if answer.url.is_empty() { url } else { &answer.url });
    let mut bytes = Vec::new();
    if let Some(mut body) = answer.body {
        while let Some(chunk) = tokio::time::timeout(stall, body.chunk()).await.map_err(stalled)?.map_err(|e| format!("{e:?}"))? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() as u64 > max {
                return Err("The file is too large.".into());
            }
            if let Some(tell) = on_bytes {
                tell(bytes.len() as u64, total);
            }
        }
    }
    Ok(Fetched { bytes, name })
}

/// Fetches the file a download link stands for (a MediaFire page read for its file first).
pub async fn fetch_link(url: &str) -> Result<Fetched, String> {
    fetch_link_telling(url, None).await
}

/// [`fetch_link`], telling `on_bytes` how the file's download goes.
pub async fn fetch_link_telling(url: &str, on_bytes: Option<&OnBytes>) -> Result<Fetched, String> {
    match resolve(url) {
        Resolve::File(file) => get_telling(&file, MAX_DOWNLOAD, on_bytes).await,
        Resolve::Page(page) => {
            let html = get(&page, MAX_PAGE).await?;
            let file = file_in_page(&String::from_utf8_lossy(&html.bytes)).ok_or("The file is gone from its host.")?;
            get_telling(&file, MAX_DOWNLOAD, on_bytes).await
        }
        Resolve::Browser => Err("This link only opens in a browser.".into()),
    }
}

/// A Brawl Mart entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MartItem {
    pub id: String,
    pub share: String,
    pub title: String,
    pub author: String,
    pub downloads: u64,
    /// The link its author submitted (may be dead).
    pub download_link: String,
    /// The entry's preview pictures (old image hosts; many are gone).
    pub previews: Vec<String>,
    /// "Character › Texture › Mario".
    pub types: Vec<String>,
}

/// The search address for a fighter's costumes: Brawl Mart's "Character" entries of kind Texture
/// (recolours and new textures) or Vertex (model edits), `tier3` its names of the fighter (Wario has
/// two: "Wario (Classic)", "Wario (Ware)"; none: every fighter), with `search` in them (empty: all).
pub fn mart_search_url(fighter_names: &[&str], search: &str, page: u32, newest: bool) -> String {
    let sort = if newest { "date-desc" } else { "downloads-desc" };
    let names: Vec<String> = fighter_names.iter().map(|n| url_part(n)).collect();
    let tier3 = if names.is_empty() { String::new() } else { format!("&tier3={}", names.join("%2C")) };
    let named = if search.is_empty() { String::new() } else { format!("&q={}", url_part(search)) };
    format!("https://brawlm.art/search?categories=Character&tier2=Texture%2CVertex{tier3}{named}&sort={sort}&page={page}")
}

/// `s` as one value of an address's query.
pub fn url_part(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The React flight data of a page: the JSON strings Next.js pushes (`self.__next_f.push([1,"..."])`),
/// unescaped and joined.
fn flight(html: &str) -> String {
    let mut out = String::new();
    let mut from = 0;
    while let Some(at) = html[from..].find("self.__next_f.push([1,") {
        let start = from + at + "self.__next_f.push([1,".len();
        let end = html[start..].find("])</script>").map_or(html.len(), |e| start + e);
        if let Ok(Value::String(s)) = serde_json::from_str::<Value>(&html[start..end]) {
            out.push_str(&s);
        }
        from = end;
    }
    out
}

fn item_of(r: &Value) -> Option<MartItem> {
    let share_url = r.get("shareUrl").and_then(Value::as_str)?;
    let mut parts = share_url.trim_start_matches("/mod/").split('/');
    let id = parts.next()?.to_owned();
    let share = parts.next().unwrap_or_default().to_owned();
    let strs = |k: &str| -> Vec<String> {
        r.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
    };
    Some(MartItem {
        id,
        share,
        title: r.get("title").and_then(Value::as_str).unwrap_or_default().trim().to_owned(),
        author: strs("submitterName").join(", "),
        downloads: r.get("downloads").and_then(Value::as_u64).unwrap_or(0),
        download_link: r.get("downloadLink").and_then(Value::as_str).unwrap_or_default().to_owned(),
        previews: strs("hackPreviews"),
        types: r
            .get("typeLines")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|t| ["tier1", "tier2", "tier3"].iter().filter_map(|k| t.get(*k).and_then(Value::as_str)).collect::<Vec<_>>().join(" › "))
            .collect(),
    })
}

/// A search page's entries and the number of results.
pub fn parse_mart_search(html: &str) -> (Vec<MartItem>, u64) {
    let data = flight(html);
    let Some(at) = data.find("{\"results\":[") else {
        return (Vec::new(), 0);
    };
    let mut stream = serde_json::Deserializer::from_str(&data[at..]).into_iter::<Value>();
    let items = match stream.next() {
        Some(Ok(v)) => v.get("results").and_then(Value::as_array).into_iter().flatten().filter_map(item_of).collect(),
        _ => Vec::new(),
    };
    let total = data
        .find("\"Showing \",")
        .and_then(|i| data[i + 11..].split(',').next())
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0);
    (items, total)
}

/// The download link of a mod page (its "Download" heading's first link) and its title.
pub fn parse_mart_mod(html: &str) -> Option<(String, String)> {
    let at = html.find(">Download</h3>")?;
    let href = html[at..].find("href=\"").map(|h| at + h + 6)?;
    let end = html[href..].find('"').map(|e| href + e)?;
    let link = html[href..end].replace("&amp;", "&");
    let title = html
        .find("<title>")
        .and_then(|t| html[t + 7..].find("</title>").map(|e| &html[t + 7..t + 7 + e]))
        .map(|t| t.rsplit_once(" — Brawl Mart").or_else(|| t.rsplit_once(" - Brawl Mart")).map_or(t, |(a, _)| a).trim().to_owned())
        .unwrap_or_default();
    Some((link, title))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let got = get_within(&url, 1000, Duration::from_millis(300), Some(&on_bytes)).await;
        assert!(got.as_ref().err().is_some_and(|e| e.ends_with("stopped answering")), "{:?}", got.err());
        assert_eq!(*told.lock().unwrap(), [(4, 100)]);
        host.abort();
    }

    #[test]
    fn reads_pasted_links() {
        assert_eq!(parse_source("https://gamebanana.com/mods/247084"), Some(SourceRef::Gamebanana { mod_id: 247084, file_id: None }));
        assert_eq!(parse_source("gb:12"), Some(SourceRef::Gamebanana { mod_id: 12, file_id: None }));
        assert_eq!(parse_source("https://gamebanana.com/dl/489230"), Some(SourceRef::Gamebanana { mod_id: 0, file_id: Some(489230) }));
        assert_eq!(
            parse_source("https://brawlm.art/mod/821/tG13gskPmlu-OJUc"),
            Some(SourceRef::BrawlMart { id: "821".into(), share: "tG13gskPmlu-OJUc".into() })
        );
        assert_eq!(parse_source("https://brawlm.art/search?q=x"), None);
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
            Resolve::File("https://drive.google.com/uc?export=download&id=AbC_1".into())
        );
        assert_eq!(resolve("https://archive.org/download/x/Mario.rar"), Resolve::File("https://archive.org/download/x/Mario.rar".into()));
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

    /// A search page as brawlm.art serves it, cut down to one result.
    const SEARCH: &str = r#"<html><script>self.__next_f.push([1,"17:[\"$\",\"div\",null,{\"children\":[[\"$\",\"p\",null,{\"children\":[\"Showing \",1379,\" results\"]}],[\"$\",\"$L18\",null,{\"results\":[{\"title\":\"Mario Mafio\",\"typeLines\":[{\"tier1\":\"Character\",\"tier2\":\"Texture\",\"tier3\":\"Mario\"}],\"submitterName\":[\"someone\"],\"id\":\"900\",\"downloads\":14340,\"downloadLink\":\"http://www.mediafire.com/?2012b4ura1ov9bq\",\"hackPreviews\":[\"http://i.imgur.com/x.jpg\"],\"categories\":[\"Character\"],\"shareUrl\":\"/mod/900/AbCd\"}]}]]}]\n"])</script></html>"#;

    #[test]
    fn reads_a_brawl_mart_search() {
        let (items, total) = parse_mart_search(SEARCH);
        assert_eq!(total, 1379);
        assert_eq!(
            items,
            vec![MartItem {
                id: "900".into(),
                share: "AbCd".into(),
                title: "Mario Mafio".into(),
                author: "someone".into(),
                downloads: 14340,
                download_link: "http://www.mediafire.com/?2012b4ura1ov9bq".into(),
                previews: vec!["http://i.imgur.com/x.jpg".into()],
                types: vec!["Character › Texture › Mario".into()],
            }]
        );
        assert_eq!(parse_mart_search("<html></html>").0, vec![]);
        assert!(mart_search_url(&["Donkey Kong"], "", 2, false).ends_with("tier3=Donkey%20Kong&sort=downloads-desc&page=2"));
        assert!(mart_search_url(&["Wario (Classic)", "Wario (Ware)"], "", 1, true).contains("tier3=Wario%20%28Classic%29%2CWario%20%28Ware%29&sort=date-desc"));
        assert!(mart_search_url(&[], "a&b", 1, true).ends_with("tier2=Texture%2CVertex&q=a%26b&sort=date-desc&page=1"));
    }

    #[test]
    fn reads_a_brawl_mart_mod_page() {
        let page = r#"<title>Striker Mario — Brawl Mart</title><h3 class="x">Download</h3><div><a href="http://www.mediafire.com/download/g06/Mario+Strikers.zip" target="_blank" title="Original download link">"#;
        assert_eq!(
            parse_mart_mod(page),
            Some(("http://www.mediafire.com/download/g06/Mario+Strikers.zip".into(), "Striker Mario".into()))
        );
    }
}
