//! The pages the window loads from this process: the launcher's own page (app://, main/app_scheme.ts
//! in the Electron launcher), the extracted game assets (game-asset://cache/, game_assets/protocol.ts)
//! and the answers of `ipcRenderer.sendSync` (ppo-sync://, which the page's bridge fetches synchronously).
//!
//! On Windows WebView2 has no custom schemes: `app://localhost/x` is `http://app.localhost/x` there.

use crate::host::Host;
use http::{header, Request, Response, StatusCode};
use percent_encoding::percent_decode_str;
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use tauri::UriSchemeResponder;

type Body = Cow<'static, [u8]>;

fn status(code: StatusCode, text: &'static str) -> Response<Body> {
    Response::builder()
        .status(code)
        .header(header::CONTENT_TYPE, "text/plain")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Cow::Borrowed(text.as_bytes()))
        .unwrap()
}

/// `<scheme>://<host>/<rel>` inside `root`, or None for another host or a path that leaves `root`
/// (game_assets/protocol.ts `resolveSchemePath`).
pub fn resolve_scheme_path(root: &Path, uri: &http::Uri, host: &str) -> Option<PathBuf> {
    if uri.host() != Some(host) {
        return None;
    }
    let rel = percent_decode_str(uri.path()).decode_utf8().ok()?;
    let rel = rel.trim_start_matches('/');
    let mut full = root.to_path_buf();
    for component in Path::new(rel).components() {
        match component {
            Component::Normal(part) => full.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(full)
}

async fn serve_file(file: Option<PathBuf>) -> Response<Body> {
    let Some(file) = file else { return status(StatusCode::NOT_FOUND, "Not found") };
    match tokio::fs::read(&file).await {
        Ok(bytes) => {
            let mime = mime_guess::from_path(&file).first_or_octet_stream();
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime.as_ref())
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(Cow::Owned(bytes))
                .unwrap()
        }
        Err(_) => status(StatusCode::NOT_FOUND, "Not found"),
    }
}

/// app://localhost/<file>: dist/renderer.
pub fn app(host: &Arc<Host>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let file = resolve_scheme_path(&host.env.renderer_dir, request.uri(), "localhost");
    tauri::async_runtime::spawn(async move { responder.respond(serve_file(file).await) });
}

/// game-asset://cache/<rel>: the extracted asset cache.
pub fn game_asset(host: &Arc<Host>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    let file = resolve_scheme_path(&host.env.asset_cache_root.join("theme"), request.uri(), "cache");
    tauri::async_runtime::spawn(async move { responder.respond(serve_file(file).await) });
}

/// ppo-sync://localhost/<channel>, body: the arguments as a JSON array. Answers with the listener's
/// `event.returnValue`.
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
    let channel = percent_decode_str(request.uri().path().trim_start_matches('/')).decode_utf8_lossy().into_owned();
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
        let at = |uri: &str| resolve_scheme_path(root, &uri.parse().unwrap(), "localhost");
        assert_eq!(at("app://localhost/index.html"), Some(root.join("index.html")));
        assert_eq!(at("app://localhost/i18n/en%20US.json"), Some(root.join("i18n").join("en US.json")));
        assert_eq!(at("app://localhost/a/../../secret"), None);
        assert_eq!(at("app://localhost/%2e%2e/secret"), None);
        assert_eq!(at("app://elsewhere/index.html"), None);
    }
}
