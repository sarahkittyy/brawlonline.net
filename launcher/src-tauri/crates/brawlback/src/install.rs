//! install.ts. What a Brawlback match needs on disk, under `<netplay>/brawlback`:
//!   client/Dolphin        Brawlback's Dolphin, from its release zip (its debug symbols and its
//!                         other programs left out), with its own User folder as it ships
//!   client/GameConfigs    its Project+ game config and Gecko codes
//!   sd.raw                Project+'s card, unchanged: Brawlback's players all use that exact image
//!   nand/                 an empty Wii NAND folder: every player starts from Dolphin's bundled save
//!   tickets/, replays/    launch tickets and what its Dolphin records
//!   state.json            what is installed (this file's `InstallState`)
//!
//! Errors are `InstallError`s (the crate's remote_zip and card_build throw those); `BrawlbackCancelled`
//! is [`cancelled`] (message "Cancelled"), told apart by [`is_cancelled`].

use crate::card_build::{build_card_from_local, BuildOptions, CardBlocks};
use crate::jsv::{self, get};
use crate::protocol::{parse_game_config, parse_pplus_game_config, CardImage, GameCard, GameConfig, PPlusGameConfig, BRAWLBACK_PPLUS_CARD, BRAWLBACK_PPLUS_LAUNCHER};
use crate::types::BRAWLBACK_REPO;
use crate::BoxFuture;
use ppo_common::js;
use ppo_common::node_error::NodeError;
use ppo_common::node_path::{basename, dirname, is_absolute, join, resolve};
use ppo_dolphin_install::error::{ErrorKind, InstallError, InstallResult};
use ppo_dolphin_install::fetch::{AbortSignal, Fetch, Request, Response};
use ppo_dolphin_install::remote_zip::{
    download_bytes, extract_large_entry, extract_remote_entries, open_remote_zip, ExtractItem, ExtractLargeEntry, ExtractRemoteEntries, LargePhase, OpenRemoteZip, RemoteZip,
};
use ppo_settings::js_json;
use ppo_settings::js_value::{JsObject, JsValue};
use std::sync::Arc;

/// `new BrawlbackCancelled()`: an `Error` whose message is "Cancelled".
pub fn cancelled() -> InstallError {
    InstallError::new("Cancelled").with_code("BrawlbackCancelled")
}

/// `err instanceof BrawlbackCancelled`.
pub fn is_cancelled(err: &InstallError) -> bool {
    err.kind == ErrorKind::Error && err.code.as_deref() == Some("BrawlbackCancelled")
}

/// A Brawlback release's download for this platform.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct BrawlbackRelease {
    pub version: String,
    pub url: String,
    #[serde(with = "ppo_common::js_number")]
    pub size: f64,
}

/// A game config as installed: where its folder is.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledGame {
    pub config: GameConfig,
    pub folder: String,
}

/// `CONFIG_CARD_FILE` (`/\.(raw|img)$/i`): a config's SD card image comes only when a room needs it
/// (vanilla Brawl's is 700 MB).
pub fn is_config_card_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".raw") || lower.ends_with(".img")
}

/// The installed Dolphin: its release, what it takes on disk, and where the release's zip is (a
/// game's large files are fetched from the same one later).
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledDolphin {
    pub version: String,
    pub bytes: f64,
    pub url: Option<String>,
    /// `Compatibility` as state.json has it (passed on whole).
    pub compat: Option<JsValue>,
}

/// state.json. `card`, `discs` and `compat` are passed on as the file has them, as the original does.
#[derive(Debug, Clone, PartialEq)]
pub struct InstallState {
    pub dolphin: Option<InstalledDolphin>,
    /// The card's size and time when its SHA-256 was last checked, and that SHA-256.
    pub card: Option<JsValue>,
    /// Disc images read so far, by path (an object).
    pub discs: JsValue,
    /// What the installed release's own client is set up with, and its version.
    pub settings: Option<(ReleaseSettings, String)>,
}

impl Default for InstallState {
    fn default() -> Self {
        InstallState { dolphin: None, card: None, discs: JsValue::Object(JsObject::new()), settings: None }
    }
}

/// `typeof value === "number" && Number.isFinite(value)`.
fn finite(value: &JsValue) -> Option<f64> {
    match value {
        JsValue::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

/// `Number(value)` for what JSON holds.
pub fn to_number(value: &JsValue) -> f64 {
    match value {
        JsValue::Number(n) => *n,
        JsValue::String(s) => js::string_to_number(s),
        JsValue::Bool(b) => f64::from(u8::from(*b)),
        JsValue::Null => 0.0,
        JsValue::Array(items) if items.is_empty() => 0.0,
        JsValue::Array(items) if items.len() == 1 => js::string_to_number(&jsv::js_string(&items[0])),
        _ => f64::NAN,
    }
}

impl InstallState {
    /// `state.card` as `{ size, mtimeMs, sha256? }`.
    pub fn card_size(&self) -> Option<f64> {
        self.card.as_ref().and_then(|c| finite(get(c, "size")))
    }

    /// The object `JSON.stringify` writes, in the original's key order.
    pub fn to_js(&self) -> JsValue {
        let mut o = JsObject::new();
        o.set(
            "dolphin",
            match &self.dolphin {
                None => JsValue::Null,
                Some(d) => {
                    let mut x = JsObject::new();
                    x.set("version", jsv::s(&d.version));
                    x.set("bytes", jsv::n(d.bytes));
                    if let Some(url) = &d.url {
                        x.set("url", jsv::s(url));
                    }
                    if let Some(compat) = &d.compat {
                        x.set("compat", compat.clone());
                    }
                    JsValue::Object(x)
                }
            },
        );
        o.set("card", self.card.clone().unwrap_or(JsValue::Null));
        o.set("discs", self.discs.clone());
        if let Some((settings, version)) = &self.settings {
            let JsValue::Object(mut x) = settings.to_js() else { unreachable!() };
            x.set("version", jsv::s(version));
            o.set("settings", JsValue::Object(x));
        }
        JsValue::Object(o)
    }
}

/// What differs per platform: the release's download (its name in v1.0.0, and the platform's word
/// in the names since), and Dolphin's program in it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PlatformPackage {
    pub asset: String,
    /// "windows" | "linux"
    pub platform: String,
    pub executable: String,
}

/// `platformPackage(process.platform, process.arch)`.
pub fn platform_package(platform: &str, arch: &str) -> Option<PlatformPackage> {
    let make = |asset: &str, platform: &str, executable: &str| PlatformPackage { asset: asset.into(), platform: platform.into(), executable: executable.into() };
    match (platform, arch) {
        ("win32", "x64") => Some(make("Brawlback-Windows.zip", "windows", "Dolphin.exe")),
        ("linux", "x64") => Some(make("Brawlback-Linux.zip", "linux", "Dolphin.AppImage")),
        // macOS: its Dolphin.app needs links and file modes a plain file copy does not keep.
        _ => None,
    }
}

/// Whether `name` is the release's download for `pkg`: v1.0.0's Brawlback-Windows.zip, or since
/// v1.0.1 Brawlback-<version>-windows-x86_64-portable.zip (their scripts/updater-release.cjs).
pub fn is_release_asset(pkg: &PlatformPackage, name: &str) -> bool {
    if name == pkg.asset {
        return true;
    }
    let Some(rest) = name.strip_prefix("Brawlback-") else { return false };
    [format!("-{}-x86_64-portable.zip", pkg.platform), format!("-{}-x86_64.zip", pkg.platform)].iter().any(|suffix| {
        rest.strip_suffix(suffix.as_str())
            .is_some_and(|middle| !middle.is_empty() && middle.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-')))
    })
}

/// The download's name in `version` when nothing lists it: as v1.0.1 names it.
pub fn release_asset_name(pkg: &PlatformPackage, version: &str) -> String {
    if version == "1.0.0" || version == "v1.0.0" {
        pkg.asset.clone()
    } else {
        format!("Brawlback-{}-{}-x86_64-portable.zip", version.strip_prefix('v').unwrap_or(version), pkg.platform)
    }
}

/// `SKIPPED`: files of the release's Dolphin folder the launcher has no use for.
fn skipped(relative: &str) -> bool {
    let lower = relative.to_ascii_lowercase();
    if lower.ends_with(".pdb") {
        return true;
    }
    let last = lower.rsplit('/').next().unwrap_or("");
    let stem = last.strip_suffix(".exe").unwrap_or(last);
    ["updater", "dolphintool", "brawlback-dolphin-nogui"].contains(&stem)
}

/// What a Brawlback release's own client is built with, read from its source at the release's tag:
/// its server, its sign-in client id, and the Project+ card it requires. `None` where it could not be
/// read (the launcher's own values stand then).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ReleaseSettings {
    pub server_url: Option<String>,
    pub workos_client_id: Option<String>,
    pub card: Option<CardImage2>,
}

/// `CardImage` with an owned hash (the card a release requires).
#[derive(Debug, Clone, PartialEq)]
pub struct CardImage2 {
    pub bytes: f64,
    pub sha256: String,
}

impl From<CardImage> for CardImage2 {
    fn from(card: CardImage) -> Self {
        CardImage2 { bytes: card.bytes as f64, sha256: card.sha256.to_string() }
    }
}

impl ReleaseSettings {
    pub fn to_js(&self) -> JsValue {
        let text = |v: &Option<String>| v.as_deref().map_or(JsValue::Null, jsv::s);
        let mut o = JsObject::new();
        o.set("serverUrl", text(&self.server_url));
        o.set("workosClientId", text(&self.workos_client_id));
        o.set(
            "card",
            match &self.card {
                None => JsValue::Null,
                Some(card) => jsv::object([("bytes", jsv::n(card.bytes)), ("sha256", jsv::s(&card.sha256))]),
            },
        );
        JsValue::Object(o)
    }
}

/// `/^client_[0-9A-Za-z]{10,64}$/`.
fn is_client_id(id: &str) -> bool {
    id.strip_prefix("client_").is_some_and(|rest| (10..=64).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Settings as read (from the web, or from state.json, as an object): only well-formed values are kept.
pub fn checked_settings(value: &JsValue) -> ReleaseSettings {
    let server = get(value, "serverUrl");
    let server_text = if server.is_nullish() { String::new() } else { jsv::js_string(server) };
    let server_url = url::Url::parse(&server_text).ok().and_then(|url| {
        (url.scheme() == "wss" && url.username().is_empty() && url.password().is_none()).then(|| {
            let text = url.to_string();
            text.strip_suffix('/').map(String::from).unwrap_or(text)
        })
    });
    let id = jsv::as_string(get(value, "workosClientId")).unwrap_or("");
    let card = get(value, "card");
    let card = if card.truthy() {
        match (get(card, "bytes"), jsv::as_string(get(card, "sha256"))) {
            (JsValue::Number(bytes), Some(sha256))
                if js::is_integer(*bytes) && bytes.abs() <= 9007199254740991.0 && *bytes > 0.0 && sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
            {
                Some(CardImage2 { bytes: *bytes, sha256: sha256.into() })
            }
            _ => None,
        }
    } else {
        None
    };
    ReleaseSettings { server_url, workos_client_id: is_client_id(id).then(|| id.to_string()), card }
}

const RAW_SOURCE: &str = "https://raw.githubusercontent.com/Brawlback-Team/brawlback-client";

/// `encodeURIComponent(text)`.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `decodeURIComponent(text)`: `URIError: URI malformed` where the escapes are not UTF-8.
pub fn decode_uri_component(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("URI malformed")?;
            out.push(u8::from_str_radix(hex, 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "URI malformed".to_string())
}

/// `await fetchFn(url)`, its text cut to `limit` UTF-16 units when ok, "" otherwise or on any failure.
async fn fetch_text(fetch: &dyn Fetch, url: &str, limit: i64) -> String {
    match fetch.fetch(Request { url, headers: &[], signal: None }).await {
        Ok(response) if response.ok() => response.text().await.map(|t| js::slice(&t, 0, Some(limit))).unwrap_or_default(),
        _ => String::new(),
    }
}

/// `/serverUrl:[^\n]*?"(wss:\/\/[^"\s]+)"/.exec(model)?.[1]`.
fn find_server_url(model: &str) -> Option<String> {
    let mut from = 0;
    while let Some(at) = model[from..].find("serverUrl:") {
        let start = from + at + "serverUrl:".len();
        let line = &model[start..model[start..].find('\n').map_or(model.len(), |n| start + n)];
        let mut search = 0;
        while let Some(q) = line[search..].find("\"wss://") {
            let body_start = search + q + "\"wss://".len();
            let body: String = line[body_start..].chars().take_while(|c| *c != '"' && !js::is_white_space(*c) && *c != '\n' && *c != '\r' && *c != '\u{2028}' && *c != '\u{2029}').collect();
            if !body.is_empty() && line[body_start + body.len()..].starts_with('"') {
                return Some(format!("wss://{body}"));
            }
            search += q + 1;
        }
        from = from + at + 1;
    }
    None
}

/// `/"(client_[0-9A-Za-z]{10,64})"/.exec(native)?.[1]`.
fn find_client_id(native: &str) -> Option<String> {
    let mut from = 0;
    while let Some(at) = native[from..].find("\"client_") {
        let start = from + at + 1;
        let rest = &native[start + "client_".len()..];
        let run = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
        if (10..=64).contains(&run) && rest[run..].starts_with('"') {
            return Some(native[start..start + "client_".len() + run].to_string());
        }
        from = start;
    }
    None
}

/// Reads `version`'s settings out of Brawlback's client source at that tag: the three files that
/// hold them in v1.0.0. Whatever can't be read or has moved comes back `None`.
pub async fn release_settings(version: &str, fetch: &dyn Fetch) -> ReleaseSettings {
    let url = |file: &str| format!("{RAW_SOURCE}/{}/{file}", encode_uri_component(version));
    let (a, b, c) = (url("src-tauri/resources/project-plus-sd.json"), url("src/app-model.ts"), url("src-tauri/src/lib.rs"));
    let limit = 2 * 1024 * 1024;
    let (card_json, model, native) = tokio::join!(fetch_text(fetch, &a, limit), fetch_text(fetch, &b, limit), fetch_text(fetch, &c, limit));
    let card = match js_json::parse(&card_json) {
        Ok(parsed) if !parsed.is_nullish() => {
            let sha = get(&parsed, "sha256");
            let sha = if sha.is_nullish() { String::new() } else { jsv::js_string(sha) };
            jsv::object([("bytes", jsv::n(to_number(get(&parsed, "size_bytes")))), ("sha256", jsv::s(&sha.to_lowercase()))])
        }
        _ => JsValue::Null,
    };
    let text = |v: Option<String>| v.map_or(JsValue::Null, |t| jsv::s(&t));
    checked_settings(&jsv::object([("serverUrl", text(find_server_url(&model))), ("workosClientId", text(find_client_id(&native))), ("card", card)]))
}

/// What a child process run with `execFile` ended with.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecResult {
    /// `err` of the callback: `None` when the program exited 0; else Node's message
    /// (`Command failed: ...`, `spawn X ENOENT`) and its `code` (the exit code, or Node's error code).
    pub error: Option<(String, ExecCode)>,
    pub stdout: String,
    pub stderr: String,
    /// `child.exitCode`: `None` when it was ended by a signal or never started.
    pub exit_code: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExecCode {
    Exit(i64),
    /// "ENOENT", "ABORT_ERR", ...
    Named(String),
    /// Ended by a signal (or the timeout): no code.
    None,
}

/// `execFile(program, args, { windowsHide: true, timeout, signal, env })`: how this crate starts a
/// program and waits for it (tests hand in a stand-in).
pub trait ExecFile: Send + Sync {
    fn exec_file<'a>(&'a self, program: &'a str, args: &'a [String], env: &'a [(String, String)], timeout_ms: Option<u64>, signal: Option<&'a AbortSignal>) -> BoxFuture<'a, ExecResult>;
}

/// The environment of a Brawlback Dolphin: the launcher's, and on Linux `APPIMAGE_EXTRACT_AND_RUN=1`.
pub fn dolphin_env(platform: &str) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = std::env::vars().collect();
    if platform == "linux" {
        env.retain(|(k, _)| k != "APPIMAGE_EXTRACT_AND_RUN");
        env.push(("APPIMAGE_EXTRACT_AND_RUN".into(), "1".into()));
    }
    env
}

/// `process.platform`.
pub fn this_platform() -> &'static str {
    if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    }
}

/// Node's `execFile`: the program started hidden, its output read whole, killed (SIGTERM) after the
/// timeout or on the signal.
pub struct NodeExecFile;

impl ExecFile for NodeExecFile {
    fn exec_file<'a>(&'a self, program: &'a str, args: &'a [String], env: &'a [(String, String)], timeout_ms: Option<u64>, signal: Option<&'a AbortSignal>) -> BoxFuture<'a, ExecResult> {
        Box::pin(async move {
            let command_line = std::iter::once(program.to_string()).chain(args.iter().cloned()).collect::<Vec<_>>().join(" ");
            if signal.is_some_and(|s| s.aborted()) {
                return ExecResult { error: Some(("The operation was aborted".into(), ExecCode::Named("ABORT_ERR".into()))), stdout: String::new(), stderr: String::new(), exit_code: None };
            }
            let mut command = tokio::process::Command::new(program);
            command.args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v))).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
            #[cfg(windows)]
            {
                // windowsHide: CREATE_NO_WINDOW.
                command.creation_flags(0x0800_0000);
            }
            let child = match command.spawn() {
                Ok(child) => child,
                Err(err) => {
                    let code = ppo_common::node_error::code_of(&err).to_string();
                    return ExecResult { error: Some((format!("spawn {program} {code}"), ExecCode::Named(code))), stdout: String::new(), stderr: String::new(), exit_code: None };
                }
            };
            let id = child.id();
            let output = child.wait_with_output();
            let timeout = async {
                match timeout_ms {
                    Some(ms) => tokio::time::sleep(std::time::Duration::from_millis(ms)).await,
                    None => std::future::pending().await,
                }
            };
            let aborted = async {
                match signal {
                    Some(s) => s.cancelled().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                output = output => {
                    let Ok(output) = output else {
                        return ExecResult { error: Some((format!("Command failed: {command_line}\n"), ExecCode::None)), stdout: String::new(), stderr: String::new(), exit_code: None };
                    };
                    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
                    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
                    let exit_code = output.status.code().map(i64::from);
                    let error = match exit_code {
                        Some(0) => None,
                        Some(code) => Some((format!("Command failed: {command_line}\n{stderr}"), ExecCode::Exit(code))),
                        None => Some((format!("Command failed: {command_line}\n{stderr}"), ExecCode::None)),
                    };
                    ExecResult { error, stdout, stderr, exit_code }
                }
                () = timeout => {
                    let _ = id;
                    ExecResult { error: Some((format!("Command failed: {command_line}\n"), ExecCode::None)), stdout: String::new(), stderr: String::new(), exit_code: None }
                }
                () = aborted => ExecResult { error: Some(("The operation was aborted".into(), ExecCode::Named("ABORT_ERR".into()))), stdout: String::new(), stderr: String::new(), exit_code: None },
            }
        })
    }
}

/// `${os.tmpdir()}/<prefix>-${process.pid}-${Date.now()}.json`.
fn temp_file(prefix: &str) -> String {
    join(&[&ppo_common::node_os::tmpdir(), &format!("{prefix}-{}-{}.json", std::process::id(), js::number_to_string(js::date_now()))])
}

/// Asks the installed Dolphin whether it takes `ticket` (`--validate-brawlback-ticket`: it reads
/// the ticket as a match would and exits). False with its own words when it does not.
pub async fn validate_ticket(files: &BrawlbackFiles, ticket: &JsValue, exec: &dyn ExecFile) -> InstallResult<(bool, String)> {
    let file = temp_file("brawlback-ticket-check");
    tokio::fs::write(&file, jsv::stringify(ticket).unwrap_or_default()).await.map_err(|e| InstallError::io(&e, "open", &file))?;
    let args = vec!["--user".to_string(), files.user(), "--validate-brawlback-ticket".into(), file.clone()];
    let result = exec.exec_file(&files.dolphin(), &args, &dolphin_env(this_platform()), Some(60_000), None).await;
    let _ = tokio::fs::remove_file(&file).await;
    Ok(match result.error {
        None => (true, String::new()),
        Some((message, _)) => {
            let said = format!("{}\n{}", result.stderr, result.stdout);
            let first = crate::text::split_lines(js::trim(&said)).into_iter().find(|l| !l.is_empty()).map(String::from);
            (false, js::slice(&first.unwrap_or(message), 0, Some(300)))
        }
    })
}

/// Where the install's files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrawlbackFiles {
    pub root: String,
    executable: String,
}

impl BrawlbackFiles {
    pub fn new(root: impl Into<String>, executable: impl Into<String>) -> Self {
        BrawlbackFiles { root: root.into(), executable: executable.into() }
    }
    pub fn client(&self) -> String {
        join(&[&self.root, "client"])
    }
    pub fn dolphin_folder(&self) -> String {
        join(&[&self.client(), "Dolphin"])
    }
    pub fn dolphin(&self) -> String {
        join(&[&self.dolphin_folder(), &self.executable])
    }
    pub fn user(&self) -> String {
        join(&[&self.dolphin_folder(), "User"])
    }
    pub fn launcher(&self) -> String {
        join(&[&self.user(), "Launcher", BRAWLBACK_PPLUS_LAUNCHER])
    }
    pub fn game_config(&self) -> String {
        join(&[&self.client(), "GameConfigs", "project-plus", "game.json"])
    }
    pub fn card(&self) -> String {
        join(&[&self.root, "sd.raw"])
    }
    pub fn nand(&self) -> String {
        join(&[&self.root, "nand"])
    }
    pub fn tickets(&self) -> String {
        join(&[&self.root, "tickets"])
    }
    pub fn replays(&self) -> String {
        join(&[&self.root, "replays"])
    }
    pub fn state_file(&self) -> String {
        join(&[&self.root, "state.json"])
    }
    /// The folder of launcher DOLs Brawlback's Dolphin ships.
    pub fn launchers(&self) -> String {
        join(&[&self.user(), "Launcher"])
    }

    pub async fn read_state(&self) -> InstallState {
        let Ok(text) = tokio::fs::read(&self.state_file()).await else { return InstallState::default() };
        let Ok(value) = js_json::parse(&String::from_utf8_lossy(&text)) else { return InstallState::default() };
        // `value.dolphin` of a value that is null throws: the empty state.
        if value.is_nullish() {
            return InstallState::default();
        }
        let d = get(&value, "dolphin");
        let dolphin = match (d.truthy(), jsv::as_string(get(d, "version"))) {
            (true, Some(version)) => {
                let bytes = to_number(get(d, "bytes"));
                let compat = get(d, "compat");
                Some(InstalledDolphin {
                    version: version.into(),
                    bytes: if bytes.is_nan() || bytes == 0.0 { 0.0 } else { bytes },
                    url: jsv::as_string(get(d, "url")).map(String::from),
                    compat: (compat.truthy() && matches!(get(compat, "ok"), JsValue::Bool(_))).then(|| compat.clone()),
                })
            }
            _ => None,
        };
        let c = get(&value, "card");
        let discs = get(&value, "discs");
        let s = get(&value, "settings");
        InstallState {
            dolphin,
            card: (c.truthy() && finite(get(c, "size")).is_some()).then(|| c.clone()),
            discs: if discs.truthy() && discs.is_object() { discs.clone() } else { JsValue::Object(JsObject::new()) },
            settings: match (s.truthy(), jsv::as_string(get(s, "version"))) {
                (true, Some(version)) => Some((checked_settings(s), version.into())),
                _ => None,
            },
        }
    }

    pub async fn write_state(&self, state: &InstallState) -> InstallResult<()> {
        tokio::fs::create_dir_all(&self.root).await.map_err(|e| InstallError::io(&e, "mkdir", &self.root))?;
        let partial = format!("{}.tmp", self.state_file());
        let text = js_json::stringify_pretty(&state.to_js(), 2).unwrap_or_default();
        tokio::fs::write(&partial, text).await.map_err(|e| InstallError::io(&e, "open", &partial))?;
        tokio::fs::rename(&partial, self.state_file()).await.map_err(|e| InstallError::from(NodeError::from_io_dest(&e, "rename", &partial, self.state_file())))?;
        Ok(())
    }

    pub async fn update(&self, change: impl FnOnce(&mut InstallState)) -> InstallResult<InstallState> {
        let mut state = self.read_state().await;
        change(&mut state);
        self.write_state(&state).await?;
        Ok(state)
    }

    /// The Project+ game config of the installed release.
    pub async fn read_game_config(&self) -> InstallResult<(PPlusGameConfig, String)> {
        let file = self.game_config();
        let text = tokio::fs::read(&file).await.map_err(|e| InstallError::from(NodeError::from_io_read_file(&e, &file)))?;
        let config = parse_pplus_game_config(&String::from_utf8_lossy(&text)).map_err(InstallError::new)?;
        if config.gecko_codes.is_empty() || is_absolute(&config.gecko_codes) || config.gecko_codes.contains("..") {
            return Err(InstallError::new("Brawlback's Project+ game config names no Gecko codes of its own"));
        }
        let codes = join(&[&dirname(&file), &config.gecko_codes]);
        Ok((config, codes))
    }

    /// A NAND folder of a game's own, empty: every player then starts from Dolphin's bundled save.
    pub fn game_nand(&self, key: &str) -> String {
        if key == "project-plus" {
            return self.nand();
        }
        let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') { c.to_string() } else { "_".repeat(c.len_utf16()) }).collect();
        join(&[&self.root, "nands", &safe])
    }

    /// The installed game configs the launcher can start, by matchmaking key (in folder order).
    pub async fn read_games(&self) -> Vec<(String, InstalledGame)> {
        let mut games: Vec<(String, InstalledGame)> = Vec::new();
        let root = join(&[&self.client(), "GameConfigs"]);
        let Ok(mut entries) = tokio::fs::read_dir(&root).await else { return games };
        let mut folders = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            if entry.file_type().await.is_ok_and(|t| t.is_dir()) {
                folders.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        for name in folders {
            let folder = join(&[&root, &name]);
            let Ok(text) = tokio::fs::read(join(&[&folder, "game.json"])).await else { continue };
            // A disc's config, an example, or one this launcher does not start: not a game of ours.
            let Ok(config) = parse_game_config(&String::from_utf8_lossy(&text)) else { continue };
            if !games.iter().any(|(key, _)| *key == config.key) {
                games.push((config.key.clone(), InstalledGame { config, folder }));
            }
        }
        games
    }

    /// Dolphin's program, the launcher DOL and the game config are all there.
    pub async fn dolphin_complete(&self) -> bool {
        let exists = |file: String| async move { tokio::fs::metadata(file).await.is_ok_and(|m| m.is_file()) };
        exists(self.dolphin()).await && exists(self.launcher()).await && exists(self.game_config()).await
    }
}

/// `fetch(url, { redirect: "manual" })` of GitHub's release page: the answer itself, not where it
/// sends to. (ppo-dolphin-install's `Fetch` always follows.)
pub trait PageFetch: Send + Sync {
    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>>;
}

/// The page fetch of the launcher: reqwest without redirects.
pub struct NodePageFetch;

impl PageFetch for NodePageFetch {
    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().map_err(|e| InstallError::of(ErrorKind::Type, e.to_string()))?;
            let response = client
                .get(url)
                .header("accept", "*/*")
                .header("accept-language", "*")
                .header("sec-fetch-mode", "cors")
                .header("user-agent", "node")
                .send()
                .await
                .map_err(|_| InstallError::of(ErrorKind::Type, "fetch failed"))?;
            Ok(Response {
                status: response.status().as_u16(),
                status_text: response.status().canonical_reason().unwrap_or("").into(),
                url: url.into(),
                headers: response.headers().iter().map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string())).collect(),
                body: None,
            })
        })
    }
}

/// `TypeError: Cannot read properties of <null|undefined> (reading '<key>')`.
fn cannot_read(value: &JsValue, key: &str) -> InstallError {
    let what = if matches!(value, JsValue::Null) { "null" } else { "undefined" };
    InstallError::of(ErrorKind::Type, format!("Cannot read properties of {what} (reading '{key}')"))
}

/// GitHub's latest Brawlback release for this platform.
pub async fn latest_release(pkg: &PlatformPackage, fetch: &dyn Fetch, page_fetch: &dyn PageFetch) -> InstallResult<BrawlbackRelease> {
    let api = format!("https://api.github.com/repos/{BRAWLBACK_REPO}/releases/latest");
    let headers = [("accept", "application/vnd.github+json".to_string())];
    let response = fetch.fetch(Request { url: &api, headers: &headers, signal: None }).await?;
    if !response.ok() {
        let status = response.status;
        drop(response);
        // GitHub's API answers only so many times an hour per address; its release page has no such limit.
        let page = page_fetch.fetch_manual(&format!("https://github.com/{BRAWLBACK_REPO}/releases/latest")).await?;
        let location = page.header("location").unwrap_or_default();
        drop(page);
        let tag = location
            .rfind("/releases/tag/")
            .map(|at| &location[at + "/releases/tag/".len()..])
            .filter(|t| !t.is_empty() && !t.contains(['/', '?', '#']));
        let Some(tag) = tag else {
            return Err(InstallError::new(format!("Could not look up Brawlback's latest release: HTTP {status}")));
        };
        let version = decode_uri_component(tag).map_err(|m| InstallError::new(m).with_code("URIError"))?;
        let download = format!("https://github.com/{BRAWLBACK_REPO}/releases/download/{}", encode_uri_component(&version));
        // The release's SHA256SUMS lists its downloads (since v1.0.1); without it, the name is guessed.
        let sums_url = format!("{download}/SHA256SUMS");
        let listed = match fetch.fetch(Request { url: &sums_url, headers: &[], signal: None }).await {
            Ok(sums) => {
                let text = if sums.ok() { sums.text().await.map(|t| js::slice(&t, 0, Some(64 * 1024))).ok() } else { Some(String::new()) };
                text.and_then(|text| crate::text::split_lines(&text).into_iter().map(sums_name).find(|name| is_release_asset(pkg, name)))
            }
            Err(_) => None,
        };
        let name = listed.unwrap_or_else(|| release_asset_name(pkg, &version));
        return Ok(BrawlbackRelease { version, url: format!("{download}/{}", encode_uri_component(&name)), size: 0.0 });
    }
    let text = response.text().await?;
    let release = js_json::parse(&text).map_err(|m| InstallError::new(m).with_code("SyntaxError"))?;
    if release.is_nullish() {
        return Err(cannot_read(&release, "assets"));
    }
    let assets = get(&release, "assets");
    let list: &[JsValue] = match assets {
        JsValue::Array(items) => items,
        JsValue::Null | JsValue::Undefined => &[],
        _ => return Err(InstallError::of(ErrorKind::Type, "(release.assets ?? []).find is not a function")),
    };
    let mut found = None;
    for candidate in list {
        if candidate.is_nullish() {
            return Err(cannot_read(candidate, "name"));
        }
        if jsv::as_string(get(candidate, "name")).is_some_and(|name| is_release_asset(pkg, name)) {
            found = Some(candidate);
            break;
        }
    }
    let tag = jsv::as_string(get(&release, "tag_name"));
    let download = found.and_then(|f| jsv::as_string(get(f, "browser_download_url")));
    let size = found.and_then(|f| match get(f, "size") {
        JsValue::Number(n) => Some(*n),
        _ => None,
    });
    match (tag, download, size) {
        (Some(tag), Some(url), Some(size)) if url.starts_with("https://github.com/") => Ok(BrawlbackRelease { version: tag.into(), url: url.into(), size }),
        _ => Err(InstallError::new("Brawlback's latest release has no download for this computer")),
    }
}

/// `/^[0-9a-fA-F]{64}\s+\*?(\S+)\s*$/.exec(line)?.[1] ?? ""`.
fn sums_name(line: &str) -> String {
    let hex = line.chars().take_while(|c| c.is_ascii_hexdigit()).count();
    if hex < 64 {
        return String::new();
    }
    let rest = &line[64..];
    let gap = rest.chars().take_while(|c| is_space(*c)).map(char::len_utf8).sum::<usize>();
    if gap == 0 {
        return String::new();
    }
    let rest = &rest[gap..];
    let rest = rest.strip_prefix('*').unwrap_or(rest);
    let name: String = rest.chars().take_while(|c| !is_space(*c)).collect();
    if name.is_empty() || !rest[name.len()..].chars().all(is_space) {
        // `\*?` may also match nothing, with the star in the name.
        return String::new();
    }
    name
}

/// JavaScript's `\s`.
fn is_space(c: char) -> bool {
    js::is_white_space(c) || matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// What of a release zip is installed, and where: its Dolphin folder (see SKIPPED) and its Project+
/// game config. The zip holds one top folder ("Brawlback Client"), found by where Dolphin's program is.
pub fn install_items(zip: &RemoteZip, files: &BrawlbackFiles, executable: &str) -> InstallResult<Vec<ExtractItem>> {
    let marker = format!("/Dolphin/{executable}");
    let program = zip
        .entries
        .iter()
        .find(|e| e.name.ends_with(&marker) || e.name == marker[1..])
        .ok_or_else(|| InstallError::new("Brawlback's release has no Dolphin for this computer"))?;
    // `program.name.slice(0, length - marker.length + 1)` (for the name that is `marker` less its slash, "" ).
    let top = if program.name.len() + 1 >= marker.len() { &program.name[..program.name.len() + 1 - marker.len()] } else { "" };
    let mut items = Vec::new();
    for entry in &zip.entries {
        if !entry.name.starts_with(top) || entry.name.ends_with('/') {
            continue;
        }
        let relative = &entry.name[top.len()..];
        // Every game config comes along, without its SD card image: Project+'s card is the player's
        // own, the others' (vanilla Brawl) come when a room plays them.
        let wanted = (relative.starts_with("Dolphin/") && !skipped(relative)) || (relative.starts_with("GameConfigs/") && !is_config_card_file(relative));
        // Names come from the archive: none may leave the install folder.
        let parts: Vec<&str> = relative.split('/').collect();
        if !wanted || parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains('\\')) {
            continue;
        }
        let client = files.client();
        let mut all = vec![client.as_str()];
        all.extend(parts.iter().copied());
        items.push(ExtractItem { entry: entry.clone(), file: join(&all) });
    }
    Ok(items)
}

/// What `install_dolphin` would download for `release`, in bytes.
pub async fn dolphin_download_bytes(release: &BrawlbackRelease, files: &BrawlbackFiles, executable: &str, fetch: Option<&dyn Fetch>) -> InstallResult<u64> {
    let zip = open_remote_zip(&release.url, OpenRemoteZip { fetch, signal: None }).await?;
    Ok(download_bytes(&install_items(&zip, files, executable)?))
}

/// Downloads `release`'s Dolphin and Project+ config into `files.client`. Files already there and
/// whole are kept, so a failed or cancelled run continues, and an update only fetches what changed.
/// The player's own files in Dolphin's User folder are never touched.
pub async fn install_dolphin<'a>(
    release: &BrawlbackRelease,
    files: &BrawlbackFiles,
    executable: &str,
    fetch: Option<&'a dyn Fetch>,
    signal: Option<&'a AbortSignal>,
    on_progress: Option<&'a mut (dyn FnMut(u64, u64) + Send)>,
) -> InstallResult<InstallState> {
    let zip = open_remote_zip(&release.url, OpenRemoteZip { fetch, signal }).await?;
    let items = install_items(&zip, files, executable)?;
    files.update(|state| state.dolphin = None).await?;
    extract_remote_entries(&zip, &items, ExtractRemoteEntries { fetch, signal, on_progress, ..Default::default() }).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dolphin = files.dolphin();
        tokio::fs::set_permissions(&dolphin, std::fs::Permissions::from_mode(0o755)).await.map_err(|e| InstallError::io(&e, "chmod", &dolphin))?;
    }
    if !files.dolphin_complete().await {
        return Err(InstallError::new("Brawlback's release is missing files this launcher needs"));
    }
    // The config must be one this launcher can read, or nothing is installed.
    files.read_game_config().await?;
    let bytes: f64 = items.iter().map(|i| i.entry.size as f64).sum();
    let url = release.url.clone();
    let version = release.version.clone();
    files.update(move |state| state.dolphin = Some(InstalledDolphin { version, bytes, url: Some(url), compat: None })).await
}

/// Earlier release zips a config's SD card is also looked for in: v1.0.1's zips carry no SD card (its
/// scripts/updater-release.cjs leaves every config's out, vBrawl_V4.raw included), v1.0.0's has
/// vanilla Brawl's. Its Windows zip serves every system: the card is the same file.
pub const EARLIER_RELEASE_ZIPS: [&str; 1] = ["https://github.com/Brawlback-Team/brawlback-client/releases/download/v1.0.0/Brawlback-Windows.zip"];

/// A config's SD card that did not come with the install: fetched out of the installed release's zip
/// (or the latest earlier one that has it) into the config's folder, continued where a broken download
/// stopped, checked against the archive's CRC. A card already there whole is kept when no release has
/// it any more.
pub async fn ensure_game_card<'a>(
    files: &BrawlbackFiles,
    game: &InstalledGame,
    fetch: Option<&'a dyn Fetch>,
    signal: Option<&'a AbortSignal>,
    mut on_progress: Option<&'a mut (dyn FnMut(LargePhase, u64, u64) + Send)>,
    earlier_zips: Option<&[String]>,
) -> InstallResult<()> {
    let Some(GameCard::File { file: card_file }) = &game.config.card else { return Ok(()) };
    let file = join(&[&game.folder, card_file]);
    let Some(url) = files.read_state().await.dolphin.and_then(|d| d.url) else {
        return Err(InstallError::new("Brawlback's Dolphin is not installed"));
    };
    let wanted = format!("/GameConfigs/{}/{}", basename(&game.folder), card_file.replace('\\', "/"));
    let have = tokio::fs::metadata(&file).await.ok();
    // An unpacked card is renamed into place only once whole (extractLargeEntry).
    let whole = have.as_ref().is_some_and(|m| m.is_file());
    let mut failure: Option<InstallError> = None;
    let earlier: Vec<String> = earlier_zips.map(<[String]>::to_vec).unwrap_or_else(|| EARLIER_RELEASE_ZIPS.iter().map(|s| s.to_string()).collect());
    let mut sources = vec![url.clone()];
    sources.extend(earlier.into_iter().filter(|e| *e != url));
    for source in sources {
        let zip = match open_remote_zip(&source, OpenRemoteZip { fetch, signal }).await {
            Ok(zip) => zip,
            Err(err) => {
                ppo_dolphin_install::fetch::throw_if_aborted(signal)?;
                failure.get_or_insert(err);
                continue;
            }
        };
        let Some(entry) = zip.entries.iter().find(|c| c.name.ends_with(&wanted)) else { continue };
        if have.as_ref().is_some_and(|m| m.is_file() && m.len() == entry.size) {
            return Ok(());
        }
        let packed = format!("{file}.packed");
        let progress = on_progress.take();
        extract_large_entry(&zip, entry, &file, &packed, ExtractLargeEntry { fetch, signal, on_progress: progress, verify_crc: true, ..Default::default() }).await?;
        return Ok(());
    }
    if whole {
        return Ok(());
    }
    Err(failure.unwrap_or_else(|| InstallError::new(format!("Brawlback's release has no {card_file} for {}", game.config.name))))
}

/// The card's size and time (`{ size, mtimeMs }`) when it is a file.
async fn card_stamp(file: &str) -> Option<(f64, f64)> {
    let meta = tokio::fs::metadata(file).await.ok()?;
    meta.is_file().then(|| (meta.len() as f64, ppo_common::node_fs::mtime_ms(&meta)))
}

/// The card is in place and unchanged since its SHA-256 was checked.
pub async fn card_ready(files: &BrawlbackFiles, state: &InstallState, card: Option<&CardImage2>) -> bool {
    let default = CardImage2::from(BRAWLBACK_PPLUS_CARD);
    let card = card.unwrap_or(&default);
    let Some((size, mtime)) = card_stamp(&files.card()).await else { return false };
    let Some(state_card) = &state.card else { return false };
    let sha = get(state_card, "sha256");
    size == card.bytes
        && finite(get(state_card, "size")) == Some(size)
        && get(state_card, "mtimeMs").strict_equals(&jsv::n(mtime))
        // A card checked against another image (Brawlback moved to another Project+ release) is not this one.
        && (sha.is_undefined() || sha.strict_equals(&jsv::s(&card.sha256)))
}

/// Project+'s current card by itself, as Brawlback's own FAQ points players to it.
pub const PPLUS_LATEST_CARD_URL: &str = "https://github.com/Project-Plus-Development-Team/PPlusReleases/releases/latest/download/sd.raw";

/// Downloads `url` to `file`, continuing what an earlier try left there.
async fn download_resumable(url: &str, file: &str, fetch: &dyn Fetch, signal: Option<&AbortSignal>, on_progress: &(dyn Fn(u64, u64) + Send + Sync)) -> InstallResult<()> {
    use tokio::io::AsyncWriteExt;
    let mut have = tokio::fs::metadata(file).await.map(|m| m.len()).unwrap_or(0);
    let range = [("Range", format!("bytes={have}-"))];
    let headers: &[(&str, String)] = if have > 0 { &range } else { &[] };
    let response = fetch.fetch(Request { url, headers, signal }).await?;
    if response.status == 416 {
        return Ok(());
    }
    if !response.ok() || response.body.is_none() {
        return Err(InstallError::new(format!("Could not download {url}: HTTP {}", response.status)));
    }
    if response.status != 206 {
        have = 0;
    }
    let length = response.header("content-length").map_or(0.0, |v| js::string_to_number(&v));
    let total = have as f64 + length;
    let mut out = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(have > 0)
        .truncate(have == 0)
        .open(file)
        .await
        .map_err(|e| InstallError::io(&e, "open", file))?;
    let mut body = response.body.unwrap();
    let result: InstallResult<()> = async {
        while let Some(piece) = body.chunk().await? {
            ppo_dolphin_install::fetch::throw_if_aborted(signal)?;
            out.write_all(&piece).await.map_err(|e| InstallError::io_call(&e, "write"))?;
            have += piece.len() as u64;
            on_progress(have, (total.max(have as f64)) as u64);
        }
        Ok(())
    }
    .await;
    let _ = out.flush().await;
    result
}

/// The phases of `ensure_card`'s progress: "verify" | "copy" | "download" | "unpack".
pub type CardProgress = Arc<dyn Fn(&str, u64, u64) + Send + Sync>;

/// `ensureCard`'s options.
#[derive(Clone, Default)]
pub struct EnsureCardOptions {
    pub fetch: Option<Arc<dyn Fetch>>,
    pub signal: Option<AbortSignal>,
    pub on_progress: Option<CardProgress>,
    pub pplus_zip_url: Option<String>,
    /// Project+'s current card by itself (PPLUS_LATEST_CARD_URL).
    pub latest_card_url: Option<String>,
    pub card: Option<CardImage2>,
    /// The card's block list, to build it from `local_card` (card_build.rs); `Some(None)`: never built;
    /// `None`: Project+'s.
    pub blocks: Option<Option<CardBlocks>>,
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

/// Puts Project+'s unchanged card at `files.card`: the one already there when its SHA-256 is right,
/// else a copy of `local_card` (the netplay User folder's) when that one is byte for byte the
/// release's, else its entry out of Project+'s release zip. Verified by SHA-256 whichever way.
pub async fn ensure_card(files: &BrawlbackFiles, local_card: Option<&str>, opts: EnsureCardOptions) -> InstallResult<InstallState> {
    let card = opts.card.clone().unwrap_or_else(|| BRAWLBACK_PPLUS_CARD.into());
    let node_fetch = ppo_dolphin_install::fetch::NodeFetch;
    let fetch: &dyn Fetch = opts.fetch.as_deref().unwrap_or(&node_fetch);
    let signal = opts.signal.as_ref();
    let report = |phase: &'static str| {
        let on = opts.on_progress.clone();
        move |current: u64, total: u64| {
            if let Some(on) = &on {
                on(phase, current, total);
            }
        }
    };
    let log = |message: &str| {
        if let Some(log) = &opts.log {
            log(message);
        }
    };
    let is_release = |file: String| {
        let card = card.clone();
        let verify = report("verify");
        let signal = opts.signal.clone();
        async move {
            if card_stamp(&file).await.map(|s| s.0) != Some(card.bytes) {
                return Ok::<bool, InstallError>(false);
            }
            let progress: Box<ppo_common::copy_file::ByteProgress<'_, InstallError>> = Box::new(move |current, total| {
                if signal.as_ref().is_some_and(|s| s.aborted()) {
                    return Err(cancelled());
                }
                verify(current, total);
                Ok(())
            });
            let sha256 = ppo_common::copy_file::hash_file_with_progress::<InstallError>(&file, "sha256", Some(progress), ppo_common::copy_file::HASH_CHUNK_SIZE).await?;
            Ok(sha256 == card.sha256)
        }
    };
    let accept = || async {
        let stamp = card_stamp(&files.card()).await;
        let sha = card.sha256.clone();
        files
            .update(move |state| {
                state.card = stamp.map(|(size, mtime)| jsv::object([("size", jsv::n(size)), ("mtimeMs", jsv::n(mtime)), ("sha256", jsv::s(&sha))]));
            })
            .await
    };
    tokio::fs::create_dir_all(&files.root).await.map_err(|e| InstallError::io(&e, "mkdir", &files.root))?;
    if is_release(files.card()).await? {
        return accept().await;
    }
    let partial = format!("{}.copy", files.card());
    let local = local_card.filter(|l| resolve(&[l]) != resolve(&[&files.card()]));
    let blocks = match &opts.blocks {
        None => Some(crate::pplus_card_blocks::pplus_card_blocks()),
        Some(b) => b.clone(),
    };
    if let (Some(local), Some(blocks)) = (local, blocks.as_ref().filter(|b| b.sha256 == card.sha256 && b.bytes as f64 == card.bytes)) {
        // Built here: the player's own card, with the blocks it has differently fetched (none, for a
        // card that was never played on).
        let progress = |phase: &'static str, current: u64, total: u64| {
            if let Some(on) = &opts.on_progress {
                on(phase, current, total);
            }
        };
        let built = async {
            let fetched = build_card_from_local(std::path::Path::new(local), std::path::Path::new(&partial), blocks, fetch, BuildOptions { signal, on_progress: Some(&progress), log: opts.log.as_deref().map(|l| l as &(dyn Fn(&str) + Send + Sync)), ..Default::default() }).await?;
            if signal.is_some_and(|s| s.aborted()) {
                return Err(cancelled());
            }
            if let Some(fetched) = fetched {
                if is_release(partial.clone()).await? {
                    tokio::fs::rename(&partial, files.card()).await.map_err(|e| InstallError::from(NodeError::from_io_dest(&e, "rename", &partial, files.card())))?;
                    log(&format!("Brawlback's SD card was built from the one here: {} MB fetched", js::number_to_string(js::math_round(fetched as f64 / 1e6))));
                    return Ok(true);
                }
            }
            Ok(false)
        }
        .await;
        let _ = tokio::fs::remove_file(&partial).await;
        match built {
            Ok(true) => return accept().await,
            Ok(false) => {}
            Err(err) => {
                if signal.is_some_and(|s| s.aborted()) || is_cancelled(&err) {
                    return Err(err);
                }
                // The whole download is still there to try.
                log(&format!("Brawlback's SD card could not be built from the one here: {}", err.message));
            }
        }
    } else if let Some(local) = local {
        if is_release(local.to_string()).await? {
            let copy = report("copy");
            let signal_c = opts.signal.clone();
            let copied: InstallResult<bool> = async {
                let options = ppo_common::copy_file::CopyOptions::<InstallError> {
                    on_progress: Some(Box::new(move |current, total| {
                        if signal_c.as_ref().is_some_and(|s| s.aborted()) {
                            return Err(cancelled());
                        }
                        copy(current, total);
                        Ok(())
                    })),
                    ..Default::default()
                };
                ppo_common::copy_file::copy_file_with_progress(local, &partial, options).await?;
                // The copy is checked too: the source may have changed under it.
                if is_release(partial.clone()).await? {
                    tokio::fs::rename(&partial, files.card()).await.map_err(|e| InstallError::from(NodeError::from_io_dest(&e, "rename", &partial, files.card())))?;
                    return Ok(true);
                }
                Ok(false)
            }
            .await;
            let _ = tokio::fs::remove_file(&partial).await;
            if copied? {
                return accept().await;
            }
        }
    }
    // The Project+ release this launcher installs from: its zip holds the card Brawlback wants today.
    let zip_url = opts.pplus_zip_url.clone().unwrap_or_else(|| ppo_dolphin_install::pplus_release::pplus_release().url.to_string());
    let zip = match open_remote_zip(&zip_url, OpenRemoteZip { fetch: Some(fetch), signal }).await {
        Ok(zip) => Some(zip),
        Err(_) => {
            ppo_dolphin_install::fetch::throw_if_aborted(signal)?;
            None
        }
    };
    if let Some(zip) = &zip {
        if let Some(entry) = zip.entries.iter().find(|c| c.name == ppo_dolphin_install::pplus_release::PPLUS_SD_CARD_ENTRY && c.size as f64 == card.bytes) {
            let on = opts.on_progress.clone();
            let mut progress = move |phase: LargePhase, current: u64, total: u64| {
                if let Some(on) = &on {
                    on(phase.as_str(), current, total);
                }
            };
            let packed = format!("{}.packed", files.card());
            extract_large_entry(zip, entry, &files.card(), &packed, ExtractLargeEntry { fetch: Some(fetch), signal, on_progress: Some(&mut progress), ..Default::default() }).await?;
            if is_release(files.card()).await? {
                return accept().await;
            }
            let _ = tokio::fs::remove_file(files.card()).await;
        }
    }
    // Brawlback has moved to a Project+ release this launcher does not install from yet: Project+'s
    // current card by itself, where Brawlback's own FAQ sends its players.
    let whole = format!("{}.download", files.card());
    let download = report("download");
    download_resumable(opts.latest_card_url.as_deref().unwrap_or(PPLUS_LATEST_CARD_URL), &whole, fetch, signal, &download).await?;
    if !is_release(whole.clone()).await? {
        let _ = tokio::fs::remove_file(&whole).await;
        return Err(InstallError::new("Project+'s SD card download is not the one Brawlback's players use"));
    }
    tokio::fs::rename(&whole, files.card()).await.map_err(|e| InstallError::from(NodeError::from_io_dest(&e, "rename", &whole, files.card())))?;
    accept().await
}

/// What the card still takes on disk: nothing once it is there, else the image.
pub async fn card_needs_bytes(files: &BrawlbackFiles, card: Option<&CardImage2>) -> f64 {
    let default = CardImage2::from(BRAWLBACK_PPLUS_CARD);
    let card = card.unwrap_or(&default);
    if card_stamp(&files.card()).await.map(|s| s.0) == Some(card.bytes) {
        0.0
    } else {
        card.bytes
    }
}

/// `runDolphin`: the exit code, `cancelled()` when the signal aborted it, the error when it did not start.
async fn run_dolphin(exec: &dyn ExecFile, program: &str, args: &[String], signal: Option<&AbortSignal>) -> InstallResult<Option<i64>> {
    let result = exec.exec_file(program, args, &dolphin_env(this_platform()), None, signal).await;
    match result.error {
        Some((_, ExecCode::Named(code))) if code == "ABORT_ERR" => Err(cancelled()),
        Some((message, ExecCode::Named(code))) => Err(InstallError::new(message).with_code(code)),
        _ => Ok(result.exit_code),
    }
}

/// The disc image's MD5 as Brawlback computes it: by its Dolphin (`--brawlback-disc-hash`), which
/// hashes the disc its reader reconstructs, so an ISO and an RVZ of one dump give the same value.
/// Cached by path, size and time (a dual-layer image takes about half a minute to read).
pub async fn disc_md5(files: &BrawlbackFiles, disc: &str, signal: Option<&AbortSignal>, exec: &dyn ExecFile) -> InstallResult<String> {
    let meta = tokio::fs::metadata(disc).await.map_err(|e| InstallError::io(&e, "stat", disc))?;
    let (size, mtime) = (meta.len() as f64, ppo_common::node_fs::mtime_ms(&meta));
    let is_md5 = |v: &str| v.len() == 32 && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let state = files.read_state().await;
    let cached = get(&state.discs, disc);
    if cached.truthy() && finite(get(cached, "size")) == Some(size) && get(cached, "mtimeMs").strict_equals(&jsv::n(mtime)) {
        if let Some(md5) = jsv::as_string(get(cached, "md5")).filter(|m| is_md5(m)) {
            return Ok(md5.into());
        }
    }
    let output = temp_file("brawlback-disc-hash");
    let args = vec!["--user".into(), files.user(), "--brawlback-disc-hash".into(), disc.into(), "--brawlback-disc-hash-output".into(), output.clone()];
    let result = async {
        let exit_code = run_dolphin(exec, &files.dolphin(), &args, signal).await?;
        let read = tokio::fs::read(&output).await.ok().and_then(|b| js_json::parse(&String::from_utf8_lossy(&b)).ok()).filter(|v| !v.is_nullish());
        if let (Some(0), Some(md5)) = (exit_code, read.as_ref().and_then(|r| jsv::as_string(get(r, "md5"))).filter(|m| is_md5(m))) {
            let md5 = md5.to_string();
            let entry = jsv::object([("size", jsv::n(size)), ("mtimeMs", jsv::n(mtime)), ("md5", jsv::s(&md5))]);
            let key = disc.to_string();
            files
                .update(move |state| {
                    let mut discs = JsObject::new();
                    discs.set(&key, entry);
                    state.discs = JsValue::Object(discs);
                })
                .await?;
            return Ok(md5);
        }
        Err(InstallError::new(match read.as_ref().and_then(|r| jsv::as_string(get(r, "error"))) {
            Some(error) => format!("Could not read {disc}: {error}"),
            None => format!("Brawlback's Dolphin could not read {disc} (exit code {})", exit_code.map_or("unknown".to_string(), |c| c.to_string())),
        }))
    }
    .await;
    let _ = tokio::fs::remove_file(&output).await;
    result
}

/// Deletes everything under the root.
pub async fn remove_all(files: &BrawlbackFiles) -> InstallResult<()> {
    ppo_common::remove_tree::remove_tree(&files.root).await.map_err(InstallError::from)
}
