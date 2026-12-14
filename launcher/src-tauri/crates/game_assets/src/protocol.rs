//! protocol.ts: which file of the asset cache a `game-asset://cache/<rel>` address stands for, and
//! what the page gets for it.
//!
//! The original registered the answer with Electron (`protocol.handle`); here it is a plain
//! function of the address, [`handle_game_asset_protocol`], for the app's own handler to call. The
//! scheme's privileges (`GAME_ASSET_SCHEME_PRIVILEGES`: standard, secure, fetch, CORS, streams) are
//! the web view's to give and are not ported.

use ppo_common::node_path;
use ppo_ipc::{IpcError, IpcResult};

use crate::net_fetch::{self, PlatformMimeType};

/// `new URL(requestUrl)`: what the function reads of it, or the `TypeError` of an address that is none.
fn parse(request_url: &str) -> IpcResult<url::Url> {
    url::Url::parse(request_url).map_err(|_| IpcError::named("TypeError", "Invalid URL"))
}

/// `decodeURIComponent(text)`: every `%XX` is a byte of UTF-8; the `URIError` of a `%` that is no
/// escape and of bytes that are no UTF-8.
pub fn decode_uri_component(text: &str) -> IpcResult<String> {
    let malformed = || IpcError::named("URIError", "URI malformed");
    let bytes = text.as_bytes();
    let escape = |at: usize| -> IpcResult<u8> {
        let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16)).ok_or_else(malformed);
        if bytes.get(at) != Some(&b'%') {
            return Err(malformed());
        }
        Ok((hex(bytes.get(at + 1))? * 16 + hex(bytes.get(at + 2))?) as u8)
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut copied = 0;
    while at < bytes.len() {
        if bytes[at] != b'%' {
            at += 1;
            continue;
        }
        out.push_str(&text[copied..at]);
        let first = escape(at)?;
        at += 3;
        if first < 0x80 {
            out.push(first as char);
        } else {
            let length = match first {
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                0xF0..=0xF7 => 4,
                _ => return Err(malformed()),
            };
            let mut octets = vec![first];
            for _ in 1..length {
                octets.push(escape(at)?);
                at += 3;
            }
            // (No overlong forms, no surrogates, nothing past U+10FFFF: UTF-8 as Rust checks it.)
            out.push_str(std::str::from_utf8(&octets).map_err(|_| malformed())?);
        }
        copied = at;
    }
    out.push_str(&text[copied..]);
    Ok(out)
}

/// Resolves `<scheme>://<host>/<rel>` inside `root`, refusing anything outside it or another host
/// (`None`, the original's null). What the original threw is the error: the `TypeError` of an
/// address that is none and the `URIError` of a path that does not decode.
pub fn resolve_scheme_path(root: &str, request_url: &str, host: &str) -> IpcResult<Option<String>> {
    let url = parse(request_url)?;
    if url.host_str().unwrap_or("") != host {
        return Ok(None);
    }
    let decoded = decode_uri_component(url.path())?;
    let rel = decoded.trim_start_matches('/');
    let base = node_path::resolve(&[root]);
    let full = node_path::resolve(&[&base, rel]);
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let inside = full.strip_prefix(base.as_str()).is_some_and(|rest| rest.starts_with(sep));
    if full != base && !inside {
        return Ok(None);
    }
    Ok(Some(full))
}

/// Resolves `game-asset://cache/<rel>` inside `cacheDir`, refusing anything outside it.
pub fn resolve_asset_path(cache_dir: &str, request_url: &str) -> IpcResult<Option<String>> {
    resolve_scheme_path(cache_dir, request_url, "cache")
}

/// What the page gets for an address of the scheme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Response(Response),
    /// The request fails with this network error (the original's handler threw): a `fetch` of the
    /// page rejects with "TypeError: Failed to fetch", a picture or sound does not load.
    Failed(&'static str),
}

/// A response as a page's `fetch` sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub status_text: &'static str,
    /// Every header, the names in small letters and in the order of the alphabet (as
    /// `response.headers` lists them).
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

/// What a handler that threw fails the request with.
pub const ERR_UNEXPECTED: &str = "net::ERR_UNEXPECTED";

/// `new Response("Not found", { status: 404 })`.
fn not_found() -> Answer {
    Answer::Response(Response {
        status: 404,
        status_text: "Not Found",
        headers: vec![("content-type", "text/plain;charset=UTF-8".to_string())],
        body: b"Not found".to_vec(),
    })
}

/// Serves the extracted asset cache to the page: the answer of the handler
/// `handleGameAssetProtocol(getCacheDir)` registered, for the address the web view asks for
/// (`request.url`). The request's method and headers change nothing: a HEAD, a POST and a request
/// for a range all get the whole file with 200.
///
/// `platform` is the system's type of a file ending ([`net_fetch::platform_mime_type`] in the
/// launcher).
pub fn handle_game_asset_protocol_with(cache_dir: &str, request_url: &str, platform: PlatformMimeType) -> Answer {
    let file = match resolve_asset_path(cache_dir, request_url) {
        Ok(Some(file)) => file,
        Ok(None) => return not_found(),
        Err(_) => return Answer::Failed(ERR_UNEXPECTED),
    };
    // `if (!file)`: no path resolves to the empty text.
    match net_fetch::fetch_file(&file, platform) {
        Some(fetched) => Answer::Response(Response {
            status: 200,
            status_text: "OK",
            headers: vec![("content-type", fetched.content_type), ("last-modified", fetched.last_modified)],
            body: fetched.body,
        }),
        None => not_found(),
    }
}

/// [`handle_game_asset_protocol_with`] with this system's types of file endings.
pub fn handle_game_asset_protocol(cache_dir: &str, request_url: &str) -> Answer {
    handle_game_asset_protocol_with(cache_dir, request_url, &net_fetch::platform_mime_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_decodes_as_decode_uri_component_does() {
        let ok = |text: &str| decode_uri_component(text).unwrap();
        assert_eq!(ok("/a%20b/%E3%83%9D%e3%82%b1.png"), "/a b/ポケ.png");
        assert_eq!(ok("%2f%2E%2e%5C%00"), "/..\\\0");
        assert_eq!(ok("%F0%9F%8E%AE"), "\u{1F3AE}");
        assert_eq!(ok("plain ポケ"), "plain ポケ");
        for bad in ["%", "100%.png", "%2", "%zz", "%u002e", "%c0%ae", "%ff", "%E3%83", "%E3%83x", "%ed%a0%80", "%80", "%f8%80%80%80%80", "%E3%83%9"] {
            let err = decode_uri_component(bad).unwrap_err();
            assert_eq!((err.name.as_str(), err.message.as_str()), ("URIError", "URI malformed"), "{bad}");
        }
    }
}
