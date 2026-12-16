//! A search game's picture (the server's `look.art`, or one the launcher made of a mod's own
//! files) as a file the game can draw as its search screen's banner: a PNG no larger than the
//! banner needs, since the game decodes it on a thread and uploads it to the GPU while the menu
//! runs. Kept beside the hand-off file; the hand-off names it.
//!
//! The picture's decoding, scaling and PNG writing and its download are the host's
//! (`SearchGameArtHost`, `ArtImage`). The file's name holds a hash of the PNG's bytes, so another
//! encoder gives another name for the same picture; the game only needs the name to change when
//! the picture does.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{DolphinError, DolphinResult};
use crate::from_others::file_exists;
use crate::js::math_round;
use crate::node_path;
use futures::future::BoxFuture;
use sha2::{Digest, Sha256};

pub use crate::types::SearchGameLook;

/// The folder in the game's Online folder the search games' pictures are kept in.
pub const SEARCH_GAME_ART_FOLDER: &str = "search-games-art";

const ART_TIMEOUT_MS: u64 = 8000;
/// The banner is about a third of the screen high: a picture this high stays sharp up to 4K.
const ART_MAX_HEIGHT: f64 = 480.0;
const ART_MAX_WIDTH: f64 = 960.0;

/// `net.fetch`'s response: `ok`, `status` and the body.
pub struct ArtResponse {
    pub ok: bool,
    pub status: u16,
    pub body: Vec<u8>,
}

/// A decoded picture, what this file asks of it (empty, size, resize at "best", PNG bytes).
pub trait ArtImage: Send {
    fn is_empty(&self) -> bool;
    /// `getSize()`: width and height.
    fn size(&self) -> (f64, f64);
    /// `resize({ width, height, quality: "best" })`.
    fn resize_best(&self, width: f64, height: f64) -> Box<dyn ArtImage>;
    fn to_png(&self) -> Vec<u8>;
}

pub trait SearchGameArtHost: Send + Sync {
    /// `net.fetch(url, { signal: AbortSignal.timeout(timeout_ms) })`, with its body read.
    fn fetch(&self, url: &str, timeout_ms: u64) -> BoxFuture<'_, DolphinResult<ArtResponse>>;
    /// `nativeImage.createFromBuffer(bytes)`.
    fn create_image(&self, bytes: &[u8]) -> Box<dyn ArtImage>;
}

/// `decodeURIComponent(text)`: every `%XX` escape decoded as UTF-8, or JavaScript's URIError.
fn decode_uri_component(text: &str) -> DolphinResult<String> {
    let malformed = || DolphinError::named("URIError", "URI malformed");
    let bytes = text.as_bytes();
    let hex = |at: usize| -> DolphinResult<u8> {
        if bytes.get(at) != Some(&b'%') {
            return Err(malformed());
        }
        match bytes.get(at + 1..at + 3) {
            Some(d) if d.iter().all(u8::is_ascii_hexdigit) => {
                Ok(u8::from_str_radix(std::str::from_utf8(d).expect("hex digits"), 16).expect("hex digits"))
            }
            _ => Err(malformed()),
        }
    };
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let c = text[i..].chars().next().expect("a character");
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let lead = hex(i)?;
        i += 3;
        if lead < 0x80 {
            out.push(lead as char);
            continue;
        }
        // (The ECMAScript Decode steps: the count of leading ones, 2 to 4, then that many bytes
        // 10xxxxxx; overlong forms, surrogates and code points past U+10FFFF are malformed.)
        let n = lead.leading_ones() as usize;
        if !(2..=4).contains(&n) {
            return Err(malformed());
        }
        let mut octets = vec![lead];
        for _ in 1..n {
            let b = hex(i)?;
            if b & 0xC0 != 0x80 {
                return Err(malformed());
            }
            octets.push(b);
            i += 3;
        }
        let c = std::str::from_utf8(&octets).map_err(|_| malformed())?.chars().next().ok_or_else(malformed)?;
        out.push(c);
    }
    Ok(out)
}

fn invalid_file_url_path(what: &str) -> DolphinError {
    // (Node's errors print as `TypeError [CODE]: message`.)
    DolphinError {
        message: format!("File URL path {what}"),
        code: Some("ERR_INVALID_FILE_URL_PATH"),
        name: Some("TypeError [ERR_INVALID_FILE_URL_PATH]"),
    }
}

/// A file URL's `pathname` as the WHATWG URL Standard (Node's Ada) has it, where the url crate
/// reads it otherwise: a first segment `C|` is the drive `C:`, and a path after four or more
/// slashes keeps its empty segments before a drive letter (`file:////C:/x` is `//C:/x`; the url
/// crate drops them).
fn whatwg_file_pathname(input: &str, path: &str) -> String {
    let b = path.as_bytes();
    let drive_first = b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && (b.len() == 3 || b[3] == b'/');
    let mut path = path.to_owned();
    if drive_first && b[2] == b'|' {
        path.replace_range(2..3, ":");
    }
    if drive_first {
        // (The URL parser first drops ASCII tabs and newlines, and C0 controls and spaces at both ends.)
        let cleaned: String = input.trim_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect();
        let rest = cleaned.get(5..).unwrap_or("");
        let slashes = rest.chars().take_while(|c| matches!(c, '/' | '\\')).count();
        if slashes >= 4 {
            path.insert_str(0, &"/".repeat(slashes - 3));
        }
    }
    path
}

/// Node's `fileURLToPath(url)` (url.js, Node 20): the WHATWG reading of
/// the URL (`new URL`), then Windows' `getPathFromURLWin32` or POSIX's `getPathFromURLPosix`.
pub fn file_url_to_path(url: &str) -> DolphinResult<String> {
    let parsed = url::Url::parse(url).map_err(|_| DolphinError { message: "Invalid URL".into(), code: Some("ERR_INVALID_URL"), name: Some("TypeError") })?;
    if parsed.scheme() != "file" {
        return Err(DolphinError {
            message: "The URL must be of scheme file".into(),
            code: Some("ERR_INVALID_URL_SCHEME"),
            name: Some("TypeError [ERR_INVALID_URL_SCHEME]"),
        });
    }
    let hostname = match parsed.host() {
        // (domainToUnicode: an IDN's `xn--` labels decoded; addresses as they are.)
        Some(url::Host::Domain(domain)) => url::quirks::domain_to_unicode(domain),
        Some(host) => host.to_string(),
        None => String::new(),
    };
    let pathname = whatwg_file_pathname(url, parsed.path());
    let pathname = pathname.as_str();
    if cfg!(windows) {
        let b = pathname.as_bytes();
        for n in 0..b.len() {
            if b[n] == b'%' {
                let third = b.get(n + 2).map_or(0, |c| c | 0x20);
                let second = b.get(n + 1).copied();
                if (second == Some(b'2') && third == b'f') || (second == Some(b'5') && third == b'c') {
                    return Err(invalid_file_url_path("must not include encoded \\ or / characters"));
                }
            }
        }
        let pathname = decode_uri_component(&pathname.replace('/', "\\"))?;
        if !hostname.is_empty() {
            // A UNC path.
            return Ok(format!("\\\\{hostname}{pathname}"));
        }
        let mut units = pathname.encode_utf16();
        let _slash = units.next();
        let letter = units.next().map_or(0, |u| u | 0x20);
        let sep = units.next();
        if !(u16::from(b'a')..=u16::from(b'z')).contains(&letter) || sep != Some(u16::from(b':')) {
            return Err(invalid_file_url_path("must be absolute"));
        }
        Ok(pathname[1..].to_owned())
    } else {
        if !hostname.is_empty() {
            return Err(DolphinError {
                message: format!("File URL host must be \"localhost\" or empty on {}", std::env::consts::OS),
                code: Some("ERR_INVALID_FILE_URL_HOST"),
                name: Some("TypeError [ERR_INVALID_FILE_URL_HOST]"),
            });
        }
        let b = pathname.as_bytes();
        for n in 0..b.len() {
            if b[n] == b'%' && b.get(n + 1) == Some(&b'2') && b.get(n + 2).map(|c| c | 0x20) == Some(b'f') {
                return Err(invalid_file_url_path("must not include encoded / characters"));
            }
        }
        decode_uri_component(pathname)
    }
}

async fn art_bytes(host: &dyn SearchGameArtHost, url: &str) -> DolphinResult<Vec<u8>> {
    if url.starts_with("file:") {
        let file = file_url_to_path(url)?;
        // (`readFile`: Node's error text.)
        return tokio::fs::read(&file).await.map_err(|err| {
            let node = ppo_common::node_error::NodeError::from_io_read_file(&err, &file);
            DolphinError { message: node.message, code: Some(crate::node_errors::node_error_code(&err)), name: None }
        });
    }
    let response = host.fetch(url, ART_TIMEOUT_MS).await?;
    if !response.ok {
        return Err(DolphinError::new(format!("HTTP {}", response.status)));
    }
    Ok(response.body)
}

/// `^(.*)-[0-9a-f]{12}\.png$`: what is before the hash.
fn art_name(file: &str) -> Option<&str> {
    if file.len() < 17 || !file.is_char_boundary(file.len() - 17) {
        return None;
    }
    let (rest, tail) = file.split_at(file.len() - 17);
    let tail = tail.as_bytes();
    let hex = tail[1..13].iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && &tail[13..] == b".png";
    // (`.` is any character but a line's end.)
    let one_line = !rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    (tail[0] == b'-' && hex && one_line).then_some(rest)
}

/// The picture at `url` as a PNG the game reads (core's SearchGames `art`), in `dir`: `<id>-<hash>.png`, so a new
/// picture is a new file (the game keeps the pictures it has drawn by file). The game's older ones are removed. `None`
/// when it can't be read.
pub async fn keep_search_game_art(host: &dyn SearchGameArtHost, url: &str, dir: &str, id: &str) -> DolphinResult<Option<String>> {
    let mut image = host.create_image(&art_bytes(host, url).await?);
    if image.is_empty() {
        return Ok(None);
    }
    let (width, height) = image.size();
    let scale = 1f64.min(ART_MAX_HEIGHT / height).min(ART_MAX_WIDTH / width);
    if scale < 1.0 {
        image = image.resize_best(1f64.max(math_round(width * scale)), 1f64.max(math_round(height * scale)));
    }
    let png = image.to_png();
    // (Each UTF-16 unit that is not one of these is a "_": two for a character past U+FFFF.)
    let name: String = id.encode_utf16().map(|u| char::from_u32(u as u32).filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).unwrap_or('_')).collect();
    let hash: String = Sha256::digest(&png).iter().map(|b| format!("{b:02x}")).collect();
    let file = node_path::join(&[dir, &format!("{name}-{}.png", &hash[..12])]);
    if !file_exists(&file).await {
        let tmp = format!("{file}.tmp");
        tokio::fs::write(&tmp, &png).await.map_err(|e| DolphinError::fs(&e, "open", &tmp))?;
        ppo_common::node_fs::rename(&tmp, &file).await.map_err(DolphinError::from)?;
    }
    let mut others: Vec<String> = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            others.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    for other in others {
        if art_name(&other) == Some(name.as_str()) && node_path::join(&[dir, &other]) != file {
            let _ = ppo_common::node_fs::rm(node_path::join(&[dir, &other]), ppo_common::node_fs::RmOptions { force: true, ..Default::default() }).await;
        }
    }
    Ok(Some(file))
}
