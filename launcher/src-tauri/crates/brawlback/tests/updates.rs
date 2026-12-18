//! Brawlback's updates (install.rs' release_settings, checked_settings, is_release_asset,
//! latest_release, platform_package).

use ppo_brawlback::install::*;
use ppo_brawlback::jsv;
use ppo_common::fetch_error::JsError;
use ppo_dolphin_install::error::InstallResult;
use ppo_dolphin_install::fetch::{Body, Fetch, Request, Response};
use ppo_dolphin_install::BoxFuture;
use ppo_settings::js_value::JsValue;
use std::collections::HashMap;

struct Bytes(Option<Vec<u8>>);

impl Body for Bytes {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { Ok(self.0.take()) })
    }
}

/// `new Response(text, { status, headers })` (a body of `None` is `new Response(null, ...)`).
pub fn response(status: u16, text: Option<&str>, headers: &[(&str, &str)]) -> Response {
    Response {
        status,
        status_text: String::new(),
        url: String::new(),
        headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        body: text.map(|t| Box::new(Bytes(Some(t.as_bytes().to_vec()))) as Box<dyn Body>),
    }
}

/// A fetch answering from a function of the URL and the request's headers.
pub struct FnFetch<F: Fn(&str, &[(&'static str, String)]) -> Response + Send + Sync>(pub F);

impl<F: Fn(&str, &[(&'static str, String)]) -> Response + Send + Sync> Fetch for FnFetch<F> {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move { Ok((self.0)(request.url, request.headers)) })
    }

    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move { Ok((self.0)(url, &[("redirect", "manual".to_string())])) })
    }
}

fn source() -> HashMap<&'static str, String> {
    HashMap::from([
        (
            "src-tauri/resources/project-plus-sd.json",
            r#"{"name":"the supported Project+ SD card","size_bytes":2097152000,"sha256":"C0BB317AC40E50AB5FB30B0AF42CFA292226088C7C8C016B330417DCF5C7043A"}"#.to_string(),
        ),
        (
            "src/app-model.ts",
            "export const defaultSettings: ClientSettings = {\n  serverUrl: import.meta.env?.VITE_BRAWLBACK_SERVER_URL?.trim() || \"wss://play.brawlback.gg\",\n  settingsDefaultsVersion: 3,\n".to_string(),
        ),
        (
            "src-tauri/src/lib.rs",
            "const WORKOS_CLIENT_ID: &str = match option_env!(\"BRAWLBACK_WORKOS_CLIENT_ID\") {\n    Some(value) => value,\n    None => \"client_01NEWCLIENT00000000000000\",\n};".to_string(),
        ),
    ])
}

fn fetch_of(files: HashMap<&'static str, String>) -> impl Fetch {
    FnFetch(move |url: &str, _: &[(&'static str, String)]| {
        assert!(url.starts_with("https://raw.githubusercontent.com/Brawlback-Team/brawlback-client/v1.2.0/"));
        match files.get(url.split("/v1.2.0/").nth(1).unwrap()) {
            None => response(404, Some(""), &[]),
            Some(text) => response(200, Some(text), &[]),
        }
    })
}

#[tokio::test]
async fn is_read_from_its_source_at_the_releases_tag_the_server_the_sign_in_client_and_the_card() {
    assert_eq!(
        release_settings("v1.2.0", &fetch_of(source())).await,
        ReleaseSettings {
            server_url: Some("wss://play.brawlback.gg".into()),
            workos_client_id: Some("client_01NEWCLIENT00000000000000".into()),
            card: Some(CardImage2 { bytes: 2097152000.0, sha256: "c0bb317ac40e50ab5fb30b0af42cfa292226088c7c8c016b330417dcf5c7043a".into() }),
        }
    );
}

#[tokio::test]
async fn leaves_out_what_it_cant_read_and_what_is_not_a_secure_address_a_client_id_or_a_card() {
    let none = ReleaseSettings { server_url: None, workos_client_id: None, card: None };
    assert_eq!(release_settings("v1.2.0", &fetch_of(HashMap::new())).await, none);
    let bad = HashMap::from([
        ("src/app-model.ts", r#"serverUrl: "wss://user:pw@evil.example""#.to_string()),
        ("src-tauri/resources/project-plus-sd.json", r#"{"size_bytes": -1, "sha256": "zz"}"#.to_string()),
        ("src-tauri/src/lib.rs", "nothing here".to_string()),
    ]);
    assert_eq!(release_settings("v1.2.0", &fetch_of(bad)).await, none);
    let settings = jsv::object([("serverUrl", jsv::s("ws://15.204.91.26")), ("workosClientId", jsv::s("client_x")), ("card", JsValue::Null)]);
    assert_eq!(checked_settings(&settings), none);
    assert_eq!(checked_settings(&jsv::object([("serverUrl", jsv::s("wss://15.204.91.26/"))])).server_url.as_deref(), Some("wss://15.204.91.26"));
}

const DOWNLOAD: &str = "https://github.com/Brawlback-Team/brawlback-client/releases/download";

#[test]
fn knows_each_releases_download_by_its_name_v1_0_0s_and_v1_0_1s_on() {
    let windows = platform_package("win32", "x64").unwrap();
    let linux = platform_package("linux", "x64").unwrap();
    assert!(is_release_asset(&windows, "Brawlback-Windows.zip"));
    assert!(is_release_asset(&windows, "Brawlback-1.0.1-windows-x86_64-portable.zip"));
    assert!(!is_release_asset(&windows, "Brawlback-1.0.1-linux-x86_64-portable.zip"));
    assert!(!is_release_asset(&windows, "Brawlback-1.0.1-macos-x86_64-portable.zip"));
    assert!(!is_release_asset(&windows, "SHA256SUMS"));
    assert!(is_release_asset(&linux, "Brawlback-Linux.zip"));
    assert!(is_release_asset(&linux, "Brawlback-1.0.1-linux-x86_64-portable.zip"));
}

#[tokio::test]
async fn is_v1_0_1s_download_for_this_computer_as_git_hubs_api_lists_it() {
    let linux = platform_package("linux", "x64").unwrap();
    let assets: Vec<String> = ["windows", "linux", "macos"]
        .iter()
        .enumerate()
        .map(|(index, platform)| {
            format!(
                r#"{{"name":"Brawlback-1.0.1-{platform}-x86_64-portable.zip","size":{},"browser_download_url":"{DOWNLOAD}/v1.0.1/Brawlback-1.0.1-{platform}-x86_64-portable.zip"}}"#,
                100 + index
            )
        })
        .collect();
    let body = format!(r#"{{"tag_name":"v1.0.1","assets":[{},{{"name":"SHA256SUMS","size":326}}]}}"#, assets.join(","));
    let fetch = FnFetch(move |_: &str, _: &[(&'static str, String)]| response(200, Some(&body), &[]));
    assert_eq!(
        latest_release(&linux, &fetch).await.unwrap(),
        BrawlbackRelease { version: "v1.0.1".into(), url: format!("{DOWNLOAD}/v1.0.1/Brawlback-1.0.1-linux-x86_64-portable.zip"), size: 101.0 }
    );
}

/// GitHub with its API refusing: the release page says the tag, `sums` is the release's SHA256SUMS.
fn rate_limited(tag: &'static str, sums: Option<String>) -> impl Fetch {
    FnFetch(move |url: &str, headers: &[(&'static str, String)]| {
        if url.starts_with("https://api.github.com/") {
            return response(403, Some("rate limited"), &[]);
        }
        if url == format!("{DOWNLOAD}/{tag}/SHA256SUMS") {
            return match &sums {
                None => response(404, Some("Not Found"), &[]),
                Some(text) => response(200, Some(text), &[]),
            };
        }
        assert!(headers.iter().any(|(k, v)| *k == "redirect" && v == "manual"));
        response(302, None, &[("location", &format!("https://github.com/Brawlback-Team/brawlback-client/releases/tag/{tag}"))])
    })
}

#[tokio::test]
async fn is_found_on_its_release_page_and_in_its_sha256sums_when_git_hubs_api_has_answered_too_often() {
    let windows = platform_package("win32", "x64").unwrap();
    let sums = [
        "967ac2aefb77031a6ad8cfdd42a57ba2103e687b11da6686f19270d1733b8724  Brawlback-1.0.2-windows-x86_64-portable.zip",
        "c7725b9a919efc648b5c5a0fab9625f514b6985ed4d0eaff3b2cb51ffb7940d4  Brawlback-1.0.2-linux-x86_64-portable.zip",
        "",
    ]
    .join("\n");
    let fetch = rate_limited("v1.0.2", Some(sums));
    assert_eq!(
        latest_release(&windows, &fetch).await.unwrap(),
        BrawlbackRelease { version: "v1.0.2".into(), url: format!("{DOWNLOAD}/v1.0.2/Brawlback-1.0.2-windows-x86_64-portable.zip"), size: 0.0 }
    );
}

#[tokio::test]
async fn has_its_downloads_name_guessed_when_the_release_has_no_sha256sums() {
    let windows = platform_package("win32", "x64").unwrap();
    let fetch = rate_limited("v1.0.1", None);
    assert_eq!(latest_release(&windows, &fetch).await.unwrap().url, format!("{DOWNLOAD}/v1.0.1/Brawlback-1.0.1-windows-x86_64-portable.zip"));
    let fetch = rate_limited("v1.0.0", None);
    assert_eq!(latest_release(&windows, &fetch).await.unwrap().url, format!("{DOWNLOAD}/v1.0.0/Brawlback-Windows.zip"));
}

/// GitHub with api.github.com never connecting (bug report #823); `pages` says whether github.com answers.
struct ApiUnreachable {
    pages: bool,
}

impl ApiUnreachable {
    fn no_answer(host: &str) -> ppo_dolphin_install::error::InstallError {
        let timeout = JsError::error(format!("Connect Timeout Error (attempted address: {host}:443, timeout: 10000ms)")).with_code("UND_ERR_CONNECT_TIMEOUT");
        JsError::fetch_failed(timeout).into()
    }
}

impl Fetch for ApiUnreachable {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            if request.url.starts_with("https://api.github.com/") {
                return Err(Self::no_answer("api.github.com"));
            }
            if !self.pages {
                return Err(Self::no_answer("github.com"));
            }
            assert_eq!(request.url, format!("{DOWNLOAD}/v1.0.2/SHA256SUMS"));
            Ok(response(200, Some("967ac2aefb77031a6ad8cfdd42a57ba2103e687b11da6686f19270d1733b8724  Brawlback-1.0.2-windows-x86_64-portable.zip\n"), &[]))
        })
    }

    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            assert_eq!(url, "https://github.com/Brawlback-Team/brawlback-client/releases/latest");
            if !self.pages {
                return Err(Self::no_answer("github.com"));
            }
            Ok(response(302, None, &[("location", "https://github.com/Brawlback-Team/brawlback-client/releases/tag/v1.0.2")]))
        })
    }
}

#[tokio::test]
async fn is_found_on_its_release_page_when_git_hubs_api_cant_be_reached_bug_report_823() {
    let windows = platform_package("win32", "x64").unwrap();
    assert_eq!(
        latest_release(&windows, &ApiUnreachable { pages: true }).await.unwrap(),
        BrawlbackRelease { version: "v1.0.2".into(), url: format!("{DOWNLOAD}/v1.0.2/Brawlback-1.0.2-windows-x86_64-portable.zip"), size: 0.0 }
    );
    // Neither answering: the API's own error, as before.
    let err = latest_release(&windows, &ApiUnreachable { pages: false }).await.unwrap_err();
    assert_eq!(err.message, "fetch failed");
}
