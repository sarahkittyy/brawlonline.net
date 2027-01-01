//! The pages the window loads from this process: the launcher's own page (app://launcher/), the
//! extracted game assets (game-asset://cache/) and the answers of the bridge's `sendSync`
//! (ppo-sync://, which the page's bridge fetches synchronously).
//!
//! The page's address is app://launcher/index.html and its origin `app://launcher` on every
//! system: the page's localStorage belongs to that origin (legacy_storage.rs), and its asset URLs
//! are game-asset://cache/. On Windows the two are schemes registered with WebView2
//! (webview_windows.rs); Tauri's own way there would be `http://app.localhost/`, which only ppo-sync
//! uses (`http://ppo-sync.localhost/`). WKWebView and WebKitGTK keep the schemes as they are.
//!
//! Answers: a file with the type Chromium gives it by its name (`content_type`) and its
//! `Last-Modified`; the page's document also with `Document-Policy` (JavaScript stacks in crash
//! reports); the assets with `Access-Control-Allow-Origin: *`; no `Cache-Control`, so a changed
//! file is read again. A missing file, or a path that leaves the folder, is a 404 with the body
//! "Not found" (`text/plain;charset=UTF-8`).

use crate::host::Host;
use http::{header, Request, Response, StatusCode};
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::UriSchemeResponder;

type Body = Cow<'static, [u8]>;

/// The page's own scheme and host and the asset cache's (the page builds asset URLs from the same
/// names).
pub const APP_SCHEME: &str = "app";
pub const APP_HOST: &str = "launcher";
pub const GAME_ASSET_SCHEME: &str = "game-asset";
pub const GAME_ASSET_HOST: &str = "cache";

/// The header the page's document is served with, so its JavaScript stack can be read when it
/// freezes.
const JS_CALL_STACKS_POLICY: (&str, &str) = ("Document-Policy", "include-js-call-stacks-in-crash-reports");

/// What a request to app:// or game-asset:// is answered with: the file's type and time, else a
/// plain 404, the headers in the order a page's `fetch` lists them.
pub struct Served {
    pub status: u16,
    pub reason: &'static str,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

fn not_found() -> Served {
    // A plain 404, as a page's `new Response("Not found", { status: 404 })` would be.
    Served {
        status: 404,
        reason: "Not Found",
        headers: vec![("Content-Type", "text/plain;charset=UTF-8".to_string())],
        body: b"Not found".to_vec(),
    }
}

/// `<scheme>://<host>/<rel>` inside `root`, or None for another host or a path that leaves `root`
/// (the resolved path must stay under `root`).
pub fn resolve_scheme_path(root: &Path, request_host: Option<&str>, request_path: &str, host: &str) -> Option<PathBuf> {
    if request_host != Some(host) {
        return None;
    }
    let rel = percent_decode_str(request_path).decode_utf8().ok()?;
    let mut parts: Vec<&str> = Vec::new();
    for part in rel.split(|c| c == '/' || (cfg!(windows) && c == '\\')) {
        match part {
            "" | "." => {}
            ".." => {
                // Above the folder: refused even if a later part came back into it.
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    let mut full = root.to_path_buf();
    for part in parts {
        // "C:" or a name with a stream in it is no file under the folder.
        if cfg!(windows) && part.contains(':') {
            return None;
        }
        full.push(part);
    }
    Some(full)
}

/// An HTTP date ("Mon, 14 Dec 2026 03:09:18 GMT") for a file's time.
fn http_date(time: std::time::SystemTime) -> String {
    let secs = time.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let of_day = secs.rem_euclid(86_400);
    // Days since 1970-01-01 to a date (Howard Hinnant's civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        day,
        MONTHS[(month - 1) as usize],
        year,
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

/// The type Chromium gives a file it loads from disk: by the name's ending where Chromium knows it
/// (net/base/mime_util.cc), else by a look at the bytes. So a .ttf of the asset cache is
/// "application/octet-stream", as the launcher has always served it. Only endings the page and the
/// asset cache have, and their near relations, are listed.
fn content_type(file: &Path, body: &[u8]) -> &'static str {
    let ending = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ending.as_str() {
        "html" | "htm" => "text/html",
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "png" => "image/png",
        "svg" | "svgz" => "image/svg+xml",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "m4a" => "audio/x-m4a",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "woff" => "application/font-woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "xml" => "text/xml",
        "csv" => "text/csv",
        "txt" | "text" => "text/plain",
        "pdf" => "application/pdf",
        // No type by name: text unless the start has bytes text never has (net/base/mime_sniffer.cc).
        _ if body.iter().take(512).any(|b| matches!(b, 0x00..=0x08 | 0x0B | 0x0E..=0x1A | 0x1C..=0x1F)) => {
            "application/octet-stream"
        }
        _ => "text/plain",
    }
}

/// The file as a fetch of its file:// URL answers it, or the 404 its failure becomes.
fn serve_file(file: Option<PathBuf>, document: bool) -> Served {
    let Some(file) = file else { return not_found() };
    // A folder fails to read, as it fails to fetch.
    let (body, meta) = match (std::fs::read(&file), ppo_common::fs_stat::metadata(&file)) {
        (Ok(body), Ok(meta)) => (body, meta),
        (Err(err), _) | (_, Err(err)) => {
            // One of the page's own files, which are all installed with it. (An asset not extracted yet is no fault.)
            if document {
                ppo_core::Scope::new("app_scheme").error(format!("The page's file {} could not be read: {err}", file.display()));
            }
            return not_found();
        }
    };
    let mut headers = vec![("Content-Type", content_type(&file, &body).to_string())];
    if document && file.extension().is_some_and(|e| e.eq_ignore_ascii_case("html")) {
        // The page's JavaScript stack can then be read when it freezes (ppo_main::hang_watch).
        headers.push((JS_CALL_STACKS_POLICY.0, JS_CALL_STACKS_POLICY.1.to_string()));
    }
    if let Ok(modified) = meta.modified() {
        headers.push(("Last-Modified", http_date(modified)));
    }
    Served { status: 200, reason: "OK", headers, body }
}

/// app://launcher/<file>: the page's file in `renderer_dir`.
pub fn serve_page_file(renderer_dir: &Path, request_host: Option<&str>, request_path: &str) -> Served {
    serve_file(resolve_scheme_path(renderer_dir, request_host, request_path, APP_HOST), true)
}

/// The answer to a request for `scheme://host/path` (`url`: the whole address as the web view
/// gives it), for the two schemes the page loads files from; None for any other scheme, and for a
/// request that fails as a network error. (Blocking: a local file read.)
pub fn serve(host: &Host, url: &str, scheme: &str, request_host: Option<&str>, request_path: &str) -> Option<Served> {
    // game-asset:// once the modules are installed: the game assets module's own handler, with its
    // cache folder.
    if let (GAME_ASSET_SCHEME, Some(modules)) = (scheme, host.modules()) {
        return match modules.game_assets.handle_game_asset_protocol(url) {
            ppo_game_assets::protocol::Answer::Response(r) => {
                let mut headers = r.headers;
                // The page reads the assets cross-origin (below).
                headers.push(("access-control-allow-origin", "*".to_string()));
                Some(Served { status: r.status, reason: r.status_text, headers, body: r.body })
            }
            // The handler threw: no answer, so that the request fails.
            ppo_game_assets::protocol::Answer::Failed(_) => None,
        };
    }
    match scheme {
        // app://launcher/<file>: dist/renderer.
        APP_SCHEME => Some(serve_page_file(&host.env.renderer_dir, request_host, request_path)),
        // game-asset://cache/<rel>: the extracted asset cache.
        GAME_ASSET_SCHEME => {
            let mut served = serve_file(
                resolve_scheme_path(&host.env.asset_cache_root.join("theme"), request_host, request_path, GAME_ASSET_HOST),
                false,
            );
            // The page at app://launcher/ reads these (fetch, fonts, pictures drawn to a canvas): a
            // web view wants the header for that. A page script cannot see it: it is not among the
            // headers a cross-origin answer shows.
            served.headers.push(("Access-Control-Allow-Origin", "*".to_string()));
            Some(served)
        }
        _ => None,
    }
}

fn respond_served(scheme: &'static str, host: &Arc<Host>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let host = host.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let uri = request.uri();
        let served = serve(&host, &uri.to_string(), scheme, uri.host(), uri.path()).unwrap_or_else(not_found);
        let mut response = Response::builder().status(served.status);
        for (name, value) in &served.headers {
            response = response.header(*name, value);
        }
        responder.respond(response.body(Cow::Owned(served.body)).unwrap());
    });
}

/// app://launcher/<file> where the web view has schemes of its own (macOS, Linux). On Windows the
/// page's requests are answered in webview_windows.rs, which registers the schemes with WebView2.
pub fn app(host: &Arc<Host>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    respond_served(APP_SCHEME, host, request, responder);
}

/// game-asset://cache/<rel>: see `app`.
pub fn game_asset(host: &Arc<Host>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    respond_served(GAME_ASSET_SCHEME, host, request, responder);
}

/// The key in the address the bridge's `sendSync` asks at, new each start. The scheme answers whoever asks (a
/// web view does not always say which page that is), and the page may hold a frame of another site (the P+
/// Dojo): only the launcher's own page is given the key (window.rs `initialization_script`). It is not Tauri's
/// invoke key, which on Windows Tauri's own scripts carry in every frame.
pub fn sync_key() -> &'static str {
    static KEY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    KEY.get_or_init(|| {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("the system's random bytes");
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    })
}

/// The channel a ppo-sync:// address asks, or None without this start's key.
fn sync_channel(path: &str) -> Option<String> {
    let channel = path.strip_prefix('/')?.strip_prefix(sync_key())?.strip_prefix('/')?;
    Some(percent_decode_str(channel).decode_utf8_lossy().into_owned())
}

/// ppo-sync://localhost/<key>/<channel>, body: the arguments as a JSON array. Answers with the listener's
/// `event.returnValue`; 403 without the key (`sync_key`).
pub fn sync(host: &Arc<Host>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    if request.method() == http::Method::OPTIONS {
        let response = Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header(header::ACCESS_CONTROL_ALLOW_METHODS, "POST")
            .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "*")
            .body(Cow::Borrowed(&[][..]))
            .unwrap();
        responder.respond(response);
        return;
    }
    let Some(channel) = sync_channel(request.uri().path()) else {
        responder.respond(Response::builder().status(StatusCode::FORBIDDEN).body(Cow::Borrowed(&[][..])).unwrap());
        return;
    };
    let args = serde_json::from_slice::<Vec<serde_json::Value>>(request.body()).unwrap_or_default();
    let host = host.clone();
    tauri::async_runtime::spawn(async move {
        let response = match host.send_sync(&channel, args).await {
            Ok(value) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(Cow::Owned(value.to_string().into_bytes()))
                .unwrap(),
            Err(err) => Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .header(header::CONTENT_TYPE, "text/plain")
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(Cow::Owned(err.into_bytes()))
                .unwrap(),
        };
        responder.respond(response);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_stays_inside_its_folder() {
        let root = Path::new("/srv/page");
        let at = |path: &str| resolve_scheme_path(root, Some("launcher"), path, "launcher");
        assert_eq!(at("/index.html"), Some(root.join("index.html")));
        assert_eq!(at("/i18n/en%20US.json"), Some(root.join("i18n").join("en US.json")));
        assert_eq!(at("/a/../b.js"), Some(root.join("b.js")));
        assert_eq!(at("/a/../../secret"), None);
        assert_eq!(at("/%2e%2e/secret"), None);
        assert_eq!(at("/..%2f..%2fpackage.json"), None);
        assert_eq!(at("/"), Some(root.to_path_buf()));
        assert_eq!(resolve_scheme_path(root, Some("elsewhere"), "/index.html", "launcher"), None);
        assert_eq!(resolve_scheme_path(root, None, "/index.html", "launcher"), None);
    }

    #[test]
    fn a_sync_call_needs_this_start_s_key() {
        let key = sync_key();
        assert_eq!(key.len(), 32);
        assert_eq!(sync_channel(&format!("/{key}/getAppSettingsSync")).as_deref(), Some("getAppSettingsSync"));
        assert_eq!(sync_channel(&format!("/{key}/ppo%3AwindowRect")).as_deref(), Some("ppo:windowRect"));
        assert_eq!(sync_channel("/getAppSettingsSync"), None);
        assert_eq!(sync_channel("//getAppSettingsSync"), None);
        assert_eq!(sync_channel(&format!("/{}/getAppSettingsSync", "0".repeat(32))), None);
        assert_eq!(sync_channel(&format!("/{key}")), None);
    }

    #[test]
    fn a_file_has_the_type_chromium_gives_it() {
        let of = |name: &str, body: &[u8]| content_type(Path::new(name), body);
        // The types the page has always been served (recorded reference).
        assert_eq!(of("index.html", b"<!doctype html>"), "text/html");
        assert_eq!(of("renderer.js", b"(()=>{})()"), "text/javascript");
        assert_eq!(of("style.css", b"a{}"), "text/css");
        assert_eq!(of("i18n/en.json", b"{}"), "application/json");
        assert_eq!(of("a.PNG", b"\x89PNG"), "image/png");
        assert_eq!(of("a.svg", b"<svg/>"), "image/svg+xml");
        assert_eq!(of("tone.wav", b"RIFF"), "audio/wav");
        assert_eq!(of("face.ttf", b"\x00\x01\x00\x00"), "application/octet-stream");
        assert_eq!(of("data.bin", b"\x00\x01\x02"), "application/octet-stream");
        assert_eq!(of("notes", b"plain words"), "text/plain");
    }

    #[test]
    fn a_file_time_is_an_http_date() {
        let at = |secs: u64| http_date(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs));
        assert_eq!(at(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(at(1_797_217_758), "Mon, 14 Dec 2026 03:09:18 GMT");
        assert_eq!(at(951_782_400), "Tue, 29 Feb 2000 00:00:00 GMT");
    }
}
