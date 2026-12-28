//! EmissaryRecomp's releases, downloads, files and state (the launch cases are in launch.rs).

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};

use futures::future::BoxFuture;
use ppo_common::fetch_error::JsError;
use ppo_common::node_path::join;
use ppo_emissary::emissary::*;
use ppo_emissary::error::{EmissaryError, EmissaryResult};
use ppo_emissary::fetch::{local_releases_fetch, Fetch, FetchInit, Response};
use ppo_emissary::test_support::Scratch;
use ppo_emissary::types::*;
use serde_json::{json, Value};
use sha2::Digest;

const DL: &str = "https://github.com/kalomaze/EmissaryRecomp/releases/download/";

fn sha256(b: &[u8]) -> String {
    sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A zip of `files` (stored), as yazl's `addBuffer` makes one.
fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let (name, data) = (name.as_bytes(), data.as_bytes());
        let offset = out.len() as u32;
        let crc = crc32(data);
        let fixed = |v: &mut Vec<u8>| {
            v.extend(20u16.to_le_bytes()); // version needed
            v.extend(0x0800u16.to_le_bytes()); // UTF-8 names
            v.extend(0u16.to_le_bytes()); // stored
            v.extend(0u32.to_le_bytes()); // time, date
            v.extend(crc.to_le_bytes());
            v.extend((data.len() as u32).to_le_bytes());
            v.extend((data.len() as u32).to_le_bytes());
            v.extend((name.len() as u16).to_le_bytes());
            v.extend(0u16.to_le_bytes()); // extra
        };
        out.extend(0x0403_4b50u32.to_le_bytes());
        fixed(&mut out);
        out.extend(name);
        out.extend(data);
        central.extend(0x0201_4b50u32.to_le_bytes());
        central.extend(20u16.to_le_bytes()); // made by
        fixed(&mut central);
        central.extend([0u8; 6]); // comment, disk, internal attributes
        central.extend(0u32.to_le_bytes()); // external attributes
        central.extend(offset.to_le_bytes());
        central.extend(name);
    }
    let at = out.len() as u32;
    let size = central.len() as u32;
    out.extend(central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

/// A Windows release laid out as upstream's: BrawlRecompiled/{Brawl Recompiled.exe, engine/...}.
fn release_zip(marker: &str, online: bool) -> Vec<u8> {
    let engine = format!("engine {marker}");
    zip_of(&[
        ("BrawlRecompiled/Brawl Recompiled.exe", "upstream launcher"),
        ("BrawlRecompiled/README.txt", "readme"),
        ("BrawlRecompiled/engine/brawl-engine.exe", &engine),
        ("BrawlRecompiled/engine/engine_usa.dll", if online { "dll BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE" } else { "dll" }),
        ("BrawlRecompiled/engine/portable.txt", "upstream portable"),
        ("BrawlRecompiled/engine/UserData/SD/.keep", ""),
    ])
}

struct Ci {
    core: bool,
    playback: bool,
    split: bool,
    images: bool,
    plus_family: bool,
    multiview: bool,
}

impl Default for Ci {
    fn default() -> Self {
        Ci { core: true, playback: true, split: false, images: false, plus_family: false, multiview: false }
    }
}

/// A release from EmissaryRecomp's CI: WiiCompiled.exe with Brawl Online's core, its DLLs, Sys/,
/// wii_bootstrap/ and a portable.txt + UserData of its own, in one top folder. `split`: a release
/// since the older CPUs' engine has a download of its own (its loader answers --engine).
fn ci_zip(marker: &str, o: Ci) -> Vec<u8> {
    let exe = format!(
        "exe {marker} BRAWL_SD_VOLATILE_WRITES{}{}{}{}{}{}",
        if o.core { " BRAWL_ONLINE_CORE" } else { "" },
        if o.core && o.playback { " BRAWL_ONLINE_REPLAY_COMM" } else { "" },
        if o.core && o.plus_family { " BRAWL_ONLINE_BOOT_FILE" } else { "" },
        if o.split { " --engine" } else { "" },
        if o.images { " --probe-disc" } else { "" },
        if o.core && o.multiview { " Multiview: the window at {},{} {}x{}{}{}" } else { "" },
    );
    let v3 = format!("v3 {marker}");
    let mut files: Vec<(&str, &str)> = vec![("EmissaryRecomp/WiiCompiled.exe", &exe)];
    if o.split {
        files.push(("EmissaryRecomp/engine_usa.dll", &v3));
    }
    files.extend([
        ("EmissaryRecomp/SDL3.dll", "sdl"),
        ("EmissaryRecomp/Sys/files.txt", "sys"),
        ("EmissaryRecomp/wii_bootstrap/shared2/x", "x"),
        ("EmissaryRecomp/portable.txt", "theirs"),
        ("EmissaryRecomp/UserData/Config.toml", "theirs"),
    ]);
    zip_of(&files)
}

fn ci(marker: &str) -> Vec<u8> {
    ci_zip(marker, Ci::default())
}

/// A release's -Windows-OldCPU.zip: engine_usa_v2.dll alone, in the top folder.
fn old_cpu_zip(marker: &str) -> Vec<u8> {
    zip_of(&[("EmissaryRecomp/engine_usa_v2.dll", &format!("v2 {marker}"))])
}

fn github_release(tag: &str, zip: &[u8], digest: bool, manifest: bool, old_cpu: Option<&[u8]>) -> Value {
    let mut assets = Vec::new();
    if manifest {
        assets.push(json!({ "name": "manifest.json", "size": 80, "browser_download_url": format!("{DL}{tag}/manifest.json") }));
    }
    if let Some(old) = old_cpu {
        assets.push(json!({
            "name": format!("BrawlRecompiled-{tag}-Windows-OldCPU.zip"),
            "size": old.len(),
            "browser_download_url": format!("{DL}{tag}/BrawlRecompiled-{tag}-Windows-OldCPU.zip"),
            "digest": format!("sha256:{}", sha256(old)),
        }));
    }
    assets.push(json!({ "name": format!("BrawlRecompiled-{tag}-Linux.tar.gz"), "size": 10, "browser_download_url": format!("{DL}{tag}/l.tar.gz") }));
    let mut win = json!({
        "name": format!("BrawlRecompiled-{tag}-Windows.zip"),
        "size": zip.len(),
        "browser_download_url": format!("{DL}{tag}/BrawlRecompiled-{tag}-Windows.zip"),
    });
    if digest {
        win["digest"] = json!(format!("sha256:{}", sha256(zip)));
    }
    assets.push(win);
    assets.push(json!({ "name": format!("BrawlRecompiled-{tag}-macOS.tar.gz"), "size": 12, "browser_download_url": format!("{DL}{tag}/m.tar.gz") }));
    json!({ "tag_name": tag, "assets": assets })
}

fn parse(v: &Value, platform: &str) -> EmissaryResult<EmissaryRelease> {
    parse_release(v, platform, "x64")
}

fn err_of<T: std::fmt::Debug>(r: EmissaryResult<T>) -> String {
    r.expect_err("an error").message().to_owned()
}

mod parse_release {
    use super::*;

    #[test]
    fn picks_this_platforms_archive() {
        let zip = b"zip";
        let r = parse(&github_release("v0.6.0", zip, true, false, None), "win32").unwrap();
        assert_eq!(r.version, "v0.6.0");
        assert_eq!(r.asset_name, "BrawlRecompiled-v0.6.0-Windows.zip");
        assert_eq!(r.size, 3.0);
        assert_eq!(r.sha256.as_deref(), Some(sha256(zip).as_str()));
        assert_eq!(parse(&github_release("v0.6.0", zip, true, false, None), "linux").unwrap().asset_name, "BrawlRecompiled-v0.6.0-Linux.tar.gz");
    }

    #[test]
    fn takes_the_macos_archive_of_this_macs_architecture() {
        let zip = b"zip";
        let mut r = github_release("v0.7.41", zip, true, false, None);
        // The Intel download first: neither name may match the other's pattern.
        r["assets"].as_array_mut().unwrap().insert(0, json!({ "name": "BrawlRecompiled-v0.7.41-macOS-x64.tar.gz", "size": 12, "browser_download_url": format!("{DL}v0.7.41/x.tar.gz") }));
        assert_eq!(parse_release(&r, "darwin", "arm64").unwrap().asset_name, "BrawlRecompiled-v0.7.41-macOS.tar.gz");
        assert_eq!(parse_release(&r, "darwin", "x64").unwrap().asset_name, "BrawlRecompiled-v0.7.41-macOS-x64.tar.gz");
        // A release from before the Intel download.
        assert_eq!(parse_release(&github_release("v0.6.0", zip, true, false, None), "darwin", "arm64").unwrap().asset_name, "BrawlRecompiled-v0.6.0-macOS.tar.gz");
        assert!(err_of(parse_release(&github_release("v0.6.0", zip, true, false, None), "darwin", "x64")).contains("no download for this computer"));
    }

    #[test]
    fn finds_the_older_cpus_engine_download_on_windows_only() {
        let zip = b"zip";
        let v2 = b"v2 zip";
        let r = github_release("v0.7.6", zip, true, false, Some(v2));
        let got = parse(&r, "win32").unwrap();
        assert_eq!(got.asset_name, "BrawlRecompiled-v0.7.6-Windows.zip");
        let old = got.old_cpu.unwrap();
        assert_eq!(old.asset_name, "BrawlRecompiled-v0.7.6-Windows-OldCPU.zip");
        assert_eq!(old.size, v2.len() as f64);
        assert_eq!(old.sha256.as_deref(), Some(sha256(v2).as_str()));
        assert!(parse(&r, "linux").unwrap().old_cpu.is_none());
        assert!(parse(&github_release("v0.7.5", zip, true, false, None), "win32").unwrap().old_cpu.is_none());
    }

    #[test]
    fn refuses_a_computer_with_no_release_and_downloads_from_elsewhere() {
        let zip = b"zip";
        assert!(err_of(parse(&github_release("v0.6.0", zip, true, false, None), "freebsd")).contains("no release for this computer"));
        let mut r = github_release("v0.6.0", zip, true, false, None);
        r["assets"][1]["browser_download_url"] = json!("https://example.com/evil.zip");
        assert!(err_of(parse(&r, "win32")).contains("no download for this computer"));
    }
}

/// A release's manifest.json as EmissaryRecomp's tools/release.py writes it (v0.7.13's, shortened).
fn ci_manifest(tag: &str, win: &[u8], old_cpu: Option<&[u8]>) -> Value {
    let mut platforms = serde_json::Map::new();
    platforms.insert(
        "windows".into(),
        json!({ "asset": format!("EmissaryRecomp-{tag}-Windows.zip"), "size": win.len(), "sha256": sha256(win), "program": "EmissaryRecomp/WiiCompiled.exe" }),
    );
    if let Some(old) = old_cpu {
        platforms.insert(
            "windows-oldcpu".into(),
            json!({ "asset": format!("EmissaryRecomp-{tag}-Windows-OldCPU.zip"), "size": old.len(), "sha256": sha256(old), "file": "EmissaryRecomp/engine_usa_v2.dll" }),
        );
    }
    platforms.insert("linux".into(), json!({ "asset": format!("EmissaryRecomp-{tag}-Linux.tar.gz"), "size": 70680350, "sha256": "5f".repeat(32) }));
    platforms.insert("macos".into(), json!({ "asset": format!("EmissaryRecomp-{tag}-macOS.tar.gz"), "size": 64500330, "sha256": "3a".repeat(32) }));
    json!({
        "version": tag,
        "commit": "760aeb10da1257aa21de57dec6811f8ccf7de9a1",
        "brawlOnline": "0.2.34",
        "protocol": EMISSARY_PROTOCOL,
        "platforms": platforms,
    })
}

mod release_from_manifest {
    use super::*;

    #[test]
    fn lists_the_downloads_manifest_json_names_as_githubs_api_would() {
        let (zip, v2) = (b"zip".as_slice(), b"v2 zip".as_slice());
        let m = ci_manifest("v0.7.13", zip, Some(v2));
        let r = parse(&release_from_manifest("v0.7.13", &m).unwrap(), "win32").unwrap();
        assert_eq!(r.version, "v0.7.13");
        assert_eq!(r.asset_name, "EmissaryRecomp-v0.7.13-Windows.zip");
        assert_eq!(r.url, format!("{DL}v0.7.13/EmissaryRecomp-v0.7.13-Windows.zip"));
        assert_eq!(r.size, zip.len() as f64);
        assert_eq!(r.sha256.as_deref(), Some(sha256(zip).as_str()));
        let old = r.old_cpu.unwrap();
        assert_eq!(old.asset_name, "EmissaryRecomp-v0.7.13-Windows-OldCPU.zip");
        assert_eq!(old.url, format!("{DL}v0.7.13/EmissaryRecomp-v0.7.13-Windows-OldCPU.zip"));
        assert_eq!(old.size, v2.len() as f64);
        assert_eq!(old.sha256.as_deref(), Some(sha256(v2).as_str()));
        assert_eq!(r.manifest_url.as_deref(), Some(format!("{DL}v0.7.13/manifest.json").as_str()));
        let linux = parse(&release_from_manifest("v0.7.13", &m).unwrap(), "linux").unwrap();
        assert_eq!(linux.asset_name, "EmissaryRecomp-v0.7.13-Linux.tar.gz");
        assert_eq!(linux.size, 70680350.0);
        assert!(linux.old_cpu.is_none());
        assert_eq!(parse_release(&release_from_manifest("v0.7.13", &m).unwrap(), "darwin", "arm64").unwrap().asset_name, "EmissaryRecomp-v0.7.13-macOS.tar.gz");
    }

    #[test]
    fn downloads_only_from_the_release_itself() {
        let mut m = ci_manifest("v0.7.13", b"zip", None);
        m["platforms"]["windows"]["asset"] = json!("../../evil/x-Windows.zip");
        assert!(err_of(parse(&release_from_manifest("v0.7.13", &m).unwrap(), "win32")).contains("no download for this computer"));
        assert!(err_of(release_from_manifest("v0.7.13", &json!({ "version": "v0.7.13" }))).contains("lists no downloads"));
    }
}

mod parse_extract_progress {
    use super::*;

    #[test]
    fn reads_dolphintools_percent() {
        assert_eq!(parse_extract_progress("Extracting: /files/menu2/sc_title.pac | 42%"), Some(42.0));
        assert_eq!(parse_extract_progress("Warning: something"), None);
    }
}

/// The hard link's identity of a file (`stat(file).ino`).
fn file_id(file: &str) -> u64 {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
        let f = std::fs::File::open(file).unwrap();
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        assert!(unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } != 0);
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(file).unwrap().ino()
    }
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

fn read(p: &str) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn names(dir: &str) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    out.sort();
    out
}

/// Waits (at most 10 s) until `done`.
async fn until<F: std::future::Future<Output = bool>>(mut done: impl FnMut() -> F) {
    for _ in 0..200 {
        if done().await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn exe_of(p: &PlayPrepared) -> (&str, &str) {
    match p {
        PlayPrepared::Exe { exe, version } => (exe, version),
        PlayPrepared::Fallback { fallback } => panic!("Dolphin plays: {fallback:?}"),
    }
}

fn version_of(p: &PlayPrepared) -> &str {
    exe_of(p).1
}

fn fallback_of(p: PlayPrepared) -> EmissaryFallback {
    match p {
        PlayPrepared::Fallback { fallback } => fallback,
        PlayPrepared::Exe { exe, .. } => panic!("plays {exe}"),
    }
}

fn prepared_version(p: &Prepared) -> &str {
    match p {
        Prepared::Exe { version, .. } => version,
        Prepared::Why { why } => panic!("{why}"),
    }
}

fn why(text: &str) -> Prepared {
    Prepared::Why { why: text.into() }
}

#[derive(Clone)]
struct Published {
    tag: String,
    zip: Vec<u8>,
    manifest: Option<Value>,
    old_cpu: Option<Vec<u8>>,
}

fn published(tag: &str, zip: Vec<u8>) -> Published {
    Published { tag: tag.into(), zip, manifest: None, old_cpu: None }
}

/// The world each `EmissaryRecomp` case starts from.
struct Env {
    dir: Scratch,
    iso: Mutex<String>,
    latest: Mutex<Published>,
    /// Releases before the latest, by tag (`/releases/tags/<tag>`).
    older: Mutex<HashMap<String, Published>>,
    downloads: AtomicUsize,
    fail_downloads: AtomicBool,
    /// The loader's answer to --engine (ask_engine's double), and how often it was asked.
    engine_answer: Mutex<Option<String>>,
    asked: AtomicUsize,
    engine_downloads: AtomicUsize,
    fail_engine_downloads: AtomicBool,
    damage_engine_downloads: AtomicBool,
    extracts: AtomicUsize,
    iso_valid: AtomicBool,
    /// --probe-disc's double: its exit code, and the images it was asked about.
    probe_code: AtomicI32,
    probed: Mutex<Vec<String>>,
    /// GitHub's API answers 403 (its hourly limit for the address), its pages still answer.
    rate_limited: AtomicBool,
    page_reads: AtomicUsize,
}

fn env() -> Arc<Env> {
    let dir = Scratch::new("em");
    let iso = join(&[&dir.s(), "brawl.iso"]);
    std::fs::write(&iso, "disc").unwrap();
    Arc::new(Env {
        dir,
        iso: Mutex::new(iso),
        latest: Mutex::new(published("v0.6.0", release_zip("0.6.0", true))),
        older: Mutex::new(HashMap::new()),
        downloads: AtomicUsize::new(0),
        fail_downloads: AtomicBool::new(false),
        engine_answer: Mutex::new(Some("engine_usa.dll".into())),
        asked: AtomicUsize::new(0),
        engine_downloads: AtomicUsize::new(0),
        fail_engine_downloads: AtomicBool::new(false),
        damage_engine_downloads: AtomicBool::new(false),
        extracts: AtomicUsize::new(0),
        iso_valid: AtomicBool::new(true),
        probe_code: AtomicI32::new(0),
        probed: Mutex::new(Vec::new()),
        rate_limited: AtomicBool::new(false),
        page_reads: AtomicUsize::new(0),
    })
}

impl Env {
    fn d(&self) -> String {
        self.dir.s()
    }

    fn iso(&self) -> String {
        self.iso.lock().unwrap().clone()
    }

    fn set_iso(&self, name: &str, data: &str) {
        let iso = join(&[&self.d(), name]);
        std::fs::write(&iso, data).unwrap();
        *self.iso.lock().unwrap() = iso;
    }

    fn set_latest(&self, p: Published) {
        *self.latest.lock().unwrap() = p;
    }

    fn latest(&self) -> Published {
        self.latest.lock().unwrap().clone()
    }

    fn published(&self, tag: &str) -> Option<Published> {
        let latest = self.latest();
        if latest.tag == tag {
            return Some(latest);
        }
        self.older.lock().unwrap().get(tag).cloned()
    }

    fn probed(&self) -> Vec<String> {
        self.probed.lock().unwrap().clone()
    }

    fn root(&self) -> String {
        join(&[&self.d(), "emissary-recomp"])
    }

    fn answer(&self, url: &str, init: &FetchInit) -> Response {
        let latest = self.latest();
        if url.starts_with(EMISSARY_API) && self.rate_limited.load(SeqCst) {
            return Response::new(403, r#"{"message":"API rate limit exceeded"}"#);
        }
        if url == EMISSARY_LATEST_PAGE {
            self.page_reads.fetch_add(1, SeqCst);
            assert_eq!(init.method, Some("HEAD"));
            assert!(init.redirect_manual);
            return Response {
                status: 302,
                url: String::new(),
                headers: vec![("location".into(), format!("https://github.com/kalomaze/EmissaryRecomp/releases/tag/{}", latest.tag))],
                body: None,
            };
        }
        let tag_of = |url: &str| url[DL.len()..].split('/').next().unwrap_or("").to_owned();
        if self.rate_limited.load(SeqCst) && url.ends_with("/manifest.json") {
            return match self.published(&tag_of(url)) {
                Some(r) => Response::new(200, ci_manifest(&r.tag, &r.zip, r.old_cpu.as_deref()).to_string()),
                None => Response::new(404, "Not Found"),
            };
        }
        if url == format!("{EMISSARY_API}/latest") {
            return Response::new(200, github_release(&latest.tag, &latest.zip, true, latest.manifest.is_some(), latest.old_cpu.as_deref()).to_string());
        }
        if let Some(tag) = url.strip_prefix(&format!("{EMISSARY_API}/tags/")) {
            return match self.published(&decode_uri_component(tag).unwrap()) {
                Some(r) => Response::new(200, github_release(&r.tag, &r.zip, true, r.manifest.is_some(), r.old_cpu.as_deref()).to_string()),
                None => Response::new(404, ""),
            };
        }
        if url.ends_with("-Windows-OldCPU.zip") {
            self.engine_downloads.fetch_add(1, SeqCst);
            let data = self.published(&tag_of(url)).and_then(|p| p.old_cpu);
            let Some(mut body) = data.filter(|_| !self.fail_engine_downloads.load(SeqCst)) else {
                return Response::new(503, "");
            };
            if self.damage_engine_downloads.load(SeqCst) {
                *body.last_mut().unwrap() ^= 0xff;
            }
            return Response::new(200, body);
        }
        if url.ends_with("/manifest.json") {
            if let Some(m) = &latest.manifest {
                return Response::new(200, m.to_string());
            }
        }
        if url.ends_with("-Windows.zip") {
            self.downloads.fetch_add(1, SeqCst);
            if self.fail_downloads.load(SeqCst) {
                return Response::new(503, "");
            }
            return Response::new(200, latest.zip.clone());
        }
        Response::new(404, "")
    }
}

/// `fetchImpl`.
struct EnvFetch(Arc<Env>);

impl Fetch for EnvFetch {
    fn fetch(&self, url: String, init: FetchInit) -> BoxFuture<'static, Result<Response, JsError>> {
        let answer = self.0.answer(&url, &init);
        Box::pin(async move { Ok(answer) })
    }
}

/// A fetch of a closure.
struct FnFetch<F>(F);

impl<F> Fetch for FnFetch<F>
where
    F: Fn(String, FetchInit) -> BoxFuture<'static, Result<Response, JsError>> + Send + Sync,
{
    fn fetch(&self, url: String, init: FetchInit) -> BoxFuture<'static, Result<Response, JsError>> {
        (self.0)(url, init)
    }
}

/// The options every EmissaryRecomp of these tests has.
fn base_options(e: &Arc<Env>, platform: &str) -> EmissaryOptions {
    let (a, b) = (e.clone(), e.clone());
    let mut o = EmissaryOptions::new(e.root(), Arc::new(move || Some(a.iso())), Arc::new(move || b.iso_valid.load(SeqCst)), Arc::new(|| "x".to_owned()));
    o.platform = Some(platform.into());
    o.arch = Some("x64".into());
    o.fetch = Some(Arc::new(EnvFetch(e.clone())));
    o
}

/// The double of `extract`: the game partition's main.dol.
fn fake_extract(e: &Arc<Env>) -> ExtractFn {
    let e = e.clone();
    Arc::new(move |_tool, _iso, out, on_percent, _signal| {
        e.extracts.fetch_add(1, SeqCst);
        Box::pin(async move {
            let sys = join(&[&out, "DATA", "sys"]);
            tokio::fs::create_dir_all(&sys).await.unwrap();
            tokio::fs::write(join(&[&sys, "main.dol"]), "dol").await.unwrap();
            on_percent(100.0);
            Ok(())
        })
    })
}

fn make(e: &Arc<Env>) -> EmissaryRecomp {
    let mut o = base_options(e, "win32");
    o.dolphin_tool = Arc::new(|| "DolphinTool.exe".to_owned());
    let asked = e.clone();
    o.ask_engine = Some(Arc::new(move |_exe| {
        asked.asked.fetch_add(1, SeqCst);
        let answer = asked.engine_answer.lock().unwrap().clone();
        Box::pin(async move { answer })
    }));
    o.extract = Some(fake_extract(e));
    let probing = e.clone();
    o.probe = Some(Arc::new(move |_program, image, _signal| {
        probing.probed.lock().unwrap().push(image);
        let code = probing.probe_code.load(SeqCst);
        Box::pin(async move { Probed { code: Some(code), line: if code == 0 { "disc-probe: ok format=iso id=RSBE01 revision=1".into() } else { String::new() } } })
    }));
    EmissaryRecomp::new(o)
}

fn version_dir(em: &EmissaryRecomp, tag: &str) -> String {
    join(&[em.root(), "versions", tag])
}

mod emissary_recomp {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn needs_the_disc_then_installs_the_program_and_the_game_files() {
        let e = env();
        e.iso_valid.store(false, SeqCst);
        let em = make(&e);
        assert_eq!(em.state(true).await.status, EmissaryStatus::NeedsDisc);
        e.iso_valid.store(true, SeqCst);
        let before = em.state(true).await;
        assert_eq!(before.status, EmissaryStatus::NotInstalled);
        assert_eq!(before.download_bytes, e.latest().zip.len() as f64);

        let after = em.install().await.unwrap();
        assert_eq!(after.status, EmissaryStatus::Ready);
        assert_eq!(after.installed.unwrap().version, "v0.6.0");
        assert_eq!(e.extracts.load(SeqCst), 1);

        let exe = em.engine_for_play().await.unwrap();
        assert_eq!(exe, join(&[em.root(), "versions", "v0.6.0", &engine_relative_path("win32")]));
        // Only the game: no upstream launcher, its portable.txt and UserData are ours, one level up.
        let version = version_dir(&em, "v0.6.0");
        assert!(!exists(&join(&[&version, "Brawl Recompiled.exe"])));
        assert!(!exists(&join(&[&version, "engine", "portable.txt"])));
        assert!(!exists(&join(&[&version, "engine", "UserData"])));
        assert!(exists(&join(&[em.root(), "portable.txt"])));
        assert!(exists(&join(&[&em.game_folder(), "sys", "main.dol"])));
    }

    async fn wait_for_switch(em: &EmissaryRecomp, old: &str) {
        until(|| async { em.staged_version().await.is_none() && !exists(old) }).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn updates_in_place_when_closed_stages_the_update_while_the_game_runs() {
        let e = env();
        let em = make(&e);
        em.install().await.unwrap();
        e.set_latest(published("v0.6.1", release_zip("0.6.1", true)));
        assert_eq!(em.state(true).await.status, EmissaryStatus::UpdateAvailable);

        em.set_running(true);
        let staged = em.install().await.unwrap();
        assert_eq!(staged.staged.as_deref(), Some("v0.6.1"));
        assert_eq!(staged.installed.unwrap().version, "v0.6.0");
        assert_eq!(e.extracts.load(SeqCst), 1);

        em.set_running(false);
        // The switch runs in the background: wait for it (a busy disk makes it slow).
        wait_for_switch(&em, &version_dir(&em, "v0.6.0")).await;
        let after = em.state(false).await;
        assert_eq!(after.installed.unwrap().version, "v0.6.1");
        assert_eq!(after.staged, None);
        assert_eq!(after.status, EmissaryStatus::Ready);
        assert!(!exists(&version_dir(&em, "v0.6.0")));
    }

    // Windows refuses to rename onto a file that is open; elsewhere the rename never fails.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn switches_to_the_staged_version_once_current_json_is_no_longer_held_open_bug_report_540() {
        use std::os::windows::fs::OpenOptionsExt;
        let e = env();
        let em = make(&e);
        em.install().await.unwrap();
        e.set_latest(published("v0.6.1", release_zip("0.6.1", true)));
        em.set_running(true);
        assert_eq!(em.install().await.unwrap().staged.as_deref(), Some("v0.6.1"));

        // An antivirus (or a read of it) has current.json open as the game closes. (Without sharing
        // its deletion: Rust's rename replaces a file opened with it, as Node's MoveFileEx does not.)
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(join(&[em.root(), "current.json"])).unwrap();
        em.set_running(false);
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(em.state(false).await.installed.unwrap().version, "v0.6.0");
        drop(held);

        until(|| async { em.staged_version().await.is_none() }).await;
        let after = em.state(false).await;
        assert_eq!(after.installed.unwrap().version, "v0.6.1");
        assert_eq!(after.staged, None);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn extracts_the_game_files_again_for_another_disc_image() {
        let e = env();
        let em = make(&e);
        em.install().await.unwrap();
        e.set_iso("other.iso", "another disc");
        assert_eq!(em.state(false).await.status, EmissaryStatus::NeedsFiles);
        em.install().await.unwrap();
        assert_eq!(e.extracts.load(SeqCst), 2);
        assert_eq!(em.state(false).await.status, EmissaryStatus::Ready);
    }

    mod the_disc_image_read_in_place_probe_disc {
        use super::*;

        fn extracted(em: &EmissaryRecomp) -> bool {
            exists(&join(&[em.root(), "game"]))
        }

        fn images(marker: &str) -> Vec<u8> {
            ci_zip(marker, Ci { images: true, ..Ci::default() })
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn plays_the_settings_disc_itself_nothing_extracted_no_room_asked_for_it() {
            let e = env();
            e.set_latest(published("v0.7.8", images("0.7.8")));
            let em = make(&e);
            let s = em.install().await.unwrap();
            assert_eq!(s.status, EmissaryStatus::Ready);
            assert_eq!(e.extracts.load(SeqCst), 0);
            assert_eq!(e.probed(), vec![e.iso()]);
            assert_eq!(em.game_root().await, e.iso());
            assert!(!extracted(&em));
            assert_eq!(s.disk_bytes, 0.0);
            assert_eq!(s.game_files, Some(EmissaryGameFiles { bytes: 0.0 }));
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.8");
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn extracts_an_image_the_program_cant_read_in_place_nkit_lzma() {
            let e = env();
            e.set_latest(published("v0.7.8", images("0.7.8")));
            e.probe_code.store(2, SeqCst);
            let em = make(&e);
            assert_eq!(em.install().await.unwrap().status, EmissaryStatus::Ready);
            assert_eq!(e.extracts.load(SeqCst), 1);
            assert_eq!(em.game_root().await, em.game_folder());
            // Not asked again about the same image (the launcher tidies the game files every so often).
            assert!(!em.use_image_for_game().await.unwrap());
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.8");
            assert_eq!(e.probed(), vec![e.iso()]);
            assert_eq!(em.game_root().await, em.game_folder());
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn asks_again_after_a_probe_that_got_no_answer_the_program_didnt_start_in_time() {
            let e = env();
            e.set_latest(published("v0.7.8", images("0.7.8")));
            e.probe_code.store(-1, SeqCst);
            let em = make(&e);
            let probing = e.clone();
            em.test_set_probe(Arc::new(move |_program, image, _signal| {
                probing.probed.lock().unwrap().push(image);
                let code = probing.probe_code.load(SeqCst);
                Box::pin(async move { if code < 0 { Probed { code: None, line: String::new() } } else { Probed { code: Some(0), line: "disc-probe: ok".into() } } })
            }));
            em.install().await.unwrap();
            assert_eq!(e.extracts.load(SeqCst), 1);
            e.probe_code.store(0, SeqCst);
            assert!(em.use_image_for_game().await.unwrap());
            assert_eq!(e.probed(), vec![e.iso(), e.iso()]);
            assert_eq!(em.game_root().await, e.iso());
            assert!(!extracted(&em));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn removes_the_extracted_copy_when_the_launcher_tidies_up_not_while_the_game_plays_from_it() {
            let e = env();
            e.set_latest(published("v0.7.7", ci("0.7.7")));
            let em = make(&e);
            em.install().await.unwrap();
            // The new release came while the launcher was closed (its auto-update installs it).
            e.set_latest(published("v0.7.8", images("0.7.8")));
            em.set_running(true);
            em.install().await.unwrap();
            em.test_set_running_flag(false);
            em.test_apply_staged().await.unwrap();
            em.set_playback_running(true);
            assert!(em.use_image_for_game().await.unwrap());
            assert_eq!(em.game_root().await, e.iso());
            assert!(extracted(&em));
            em.set_playback_running(false);
            assert!(em.use_image_for_game().await.unwrap());
            assert!(!extracted(&em));
            assert_eq!(e.probed(), vec![e.iso()]);
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn removes_the_files_an_earlier_release_extracted_once_the_new_one_reads_the_image() {
            let e = env();
            e.set_latest(published("v0.7.7", ci("0.7.7")));
            let em = make(&e);
            em.install().await.unwrap();
            assert_eq!(e.extracts.load(SeqCst), 1);
            assert!(e.probed().is_empty());
            assert_eq!(em.game_root().await, em.game_folder());

            e.set_latest(published("v0.7.8", images("0.7.8")));
            em.install().await.unwrap();
            assert_eq!(e.extracts.load(SeqCst), 1);
            assert_eq!(em.game_root().await, e.iso());
            assert!(!extracted(&em));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn keeps_the_extracted_files_while_the_game_plays_from_them_and_removes_them_at_the_next_play() {
            let e = env();
            e.set_latest(published("v0.7.7", ci("0.7.7")));
            let em = make(&e);
            em.install().await.unwrap();
            e.set_latest(published("v0.7.8", images("0.7.8")));
            em.set_running(true);
            em.install().await.unwrap();
            assert_eq!(em.staged_version().await.as_deref(), Some("v0.7.8"));
            assert!(extracted(&em));
            // Closed without setRunning(false) having switched yet: Play switches, then plays the image.
            em.test_set_running_flag(false);
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.8");
            assert_eq!(em.game_root().await, e.iso());
            assert!(!extracted(&em));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn plays_another_disc_image_chosen_in_settings_without_extracting_it() {
            let e = env();
            e.set_latest(published("v0.7.8", images("0.7.8")));
            let em = make(&e);
            em.install().await.unwrap();
            e.set_iso("rev2.rvz", "another disc");
            assert_eq!(em.state(false).await.status, EmissaryStatus::NeedsFiles);
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.8");
            assert_eq!(em.game_root().await, e.iso());
            assert_eq!(e.extracts.load(SeqCst), 0);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn refuses_a_damaged_download_and_leaves_nothing_installed() {
        let e = env();
        let em = make(&e);
        let real = e.clone();
        let mut o = base_options(&e, "win32");
        o.root = em.root().to_owned();
        o.fetch = Some(Arc::new(FnFetch(move |url: String, init: FetchInit| {
            let mut res = real.answer(&url, &init);
            Box::pin(async move {
                if url.ends_with(".zip") {
                    let mut b = res.bytes().await?;
                    *b.last_mut().unwrap() ^= 0xff;
                    return Ok(Response::new(200, b));
                }
                Ok(res)
            }) as BoxFuture<'static, _>
        })));
        let broken = EmissaryRecomp::new(o);
        assert!(err_of(broken.install().await).contains("damaged"));
        let s = broken.state(false).await;
        assert!(s.installed.is_none());
        assert!(s.error.unwrap().contains("damaged"));
        assert!(!exists(&join(&[em.root(), "download"])));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancels_the_game_files_and_removes_everything() {
        let e = env();
        let cell: Arc<OnceLock<EmissaryRecomp>> = Arc::new(OnceLock::new());
        let mut o = base_options(&e, "win32");
        let held = cell.clone();
        o.extract = Some(Arc::new(move |_t, _i, _o, _p, signal| {
            held.get().unwrap().cancel();
            Box::pin(async move { if signal.aborted() { Err(EmissaryError::cancelled()) } else { Ok(()) } })
        }));
        let em = EmissaryRecomp::new(o);
        let _ = cell.set(em.clone());
        assert!(em.install().await.expect_err("cancelled").is_cancelled());
        let s = em.state(false).await;
        assert_eq!(s.status, EmissaryStatus::NeedsFiles);
        assert_eq!(s.error, None);

        em.remove().await.unwrap();
        assert!(!exists(em.root()));
        assert_eq!(em.state(false).await.status, EmissaryStatus::NotInstalled);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn doesnt_play_a_release_without_online_play_v0_6_0() {
        let e = env();
        e.set_latest(published("v0.6.0", release_zip("0.6.0", false)));
        let em = make(&e);
        let s = em.install().await.unwrap();
        assert_eq!(s.status, EmissaryStatus::Ready);
        assert!(!s.installed.unwrap().plays_online);
        assert!(err_of(em.engine_for_play().await).contains("can't play online yet"));

        e.set_latest(published("v0.7.0", release_zip("0.7.0", true)));
        assert!(em.install().await.unwrap().installed.unwrap().plays_online);
        assert!(em.engine_for_play().await.unwrap().contains("v0.7.0"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn installs_a_ci_release_wiicompiled_with_the_core_its_manifest_and_plays_it() {
        let e = env();
        let manifest = json!({ "version": "v0.7.0", "brawlOnline": "0.2.6", "protocol": EMISSARY_PROTOCOL });
        e.set_latest(Published { manifest: Some(manifest), ..published("v0.7.0", ci("0.7.0")) });
        let em = make(&e);
        let s = em.install().await.unwrap();
        let installed = s.installed.unwrap();
        assert_eq!(installed.version, "v0.7.0");
        assert!(installed.plays_online);
        assert_eq!(installed.brawl_online.as_deref(), Some("0.2.6"));
        assert!(!installed.switches_games);
        let version = version_dir(&em, "v0.7.0");
        assert_eq!(em.engine_for_play().await.unwrap(), join(&[&version, "WiiCompiled.exe"]));
        assert!(exists(&join(&[&version, "Sys", "files.txt"])));
        assert!(exists(&join(&[&version, "wii_bootstrap", "shared2", "x"])));
        // The release's own portable root would hide ours: only <emissary-recomp>/portable.txt stays.
        assert!(!exists(&join(&[&version, "portable.txt"])));
        assert!(!exists(&join(&[&version, "UserData"])));
        assert!(exists(&join(&[em.root(), "portable.txt"])));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn doesnt_play_a_release_without_the_core_or_one_for_another_launcher_protocol() {
        let e = env();
        e.set_latest(published("v0.7.0", ci_zip("0.7.0", Ci { core: false, ..Ci::default() })));
        let em = make(&e);
        assert!(!em.install().await.unwrap().installed.unwrap().plays_online);
        assert_eq!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::NoOnline);

        let other = json!({ "version": "v0.8.0", "brawlOnline": "0.3.0", "protocol": EMISSARY_PROTOCOL + 1.0 });
        e.set_latest(Published { manifest: Some(other), ..published("v0.8.0", ci("0.8.0")) });
        em.remove().await.unwrap();
        let s = em.install().await.unwrap();
        let installed = s.installed.unwrap();
        assert_eq!(installed.version, "v0.8.0");
        assert!(!installed.plays_online);
        assert!(err_of(em.engine_for_play().await).contains("can't play online yet"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plays_a_mod_of_project_plus_only_on_a_release_whose_core_names_its_build() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let em = make(&e);
        em.install().await.unwrap();
        assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.0");
        assert_eq!(fallback_of(em.prepare_for_play(None, true).await.unwrap()), EmissaryFallback::NoMods);

        e.set_latest(published("v0.7.1", ci_zip("0.7.1", Ci { plus_family: true, ..Ci::default() })));
        em.remove().await.unwrap();
        em.install().await.unwrap();
        assert_eq!(version_of(&em.prepare_for_play(None, true).await.unwrap()), "v0.7.1");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn keeps_the_release_that_plays_when_the_latest_is_for_another_launcher_protocol() {
        let e = env();
        let fits = json!({ "version": "v0.7.0", "brawlOnline": "x", "protocol": EMISSARY_PROTOCOL });
        e.set_latest(Published { manifest: Some(fits), ..published("v0.7.0", ci("0.7.0")) });
        let em = make(&e);
        em.install().await.unwrap();
        let other = json!({ "version": "v0.8.0", "brawlOnline": "y", "protocol": 99 });
        e.set_latest(Published { manifest: Some(other), ..published("v0.8.0", ci("0.8.0")) });
        let s = em.state(true).await;
        assert!(s.up_to_date);
        assert_eq!(s.status, EmissaryStatus::Ready);
        assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.0");
        assert_eq!(e.downloads.load(SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn downloads_a_newer_release_before_play_starts_the_game_with_its_progress() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let em = make(&e);
        em.install().await.unwrap();
        e.set_latest(published("v0.7.1", ci("0.7.1")));
        let jobs: Arc<Mutex<Vec<EmissaryJob>>> = Arc::default();
        // The last answer is older than a minute: Play asks again and finds v0.7.1.
        em.test_set_release_at(0.0);
        let pushed = jobs.clone();
        let played = em.prepare_for_play(Some(Arc::new(move |job: &EmissaryJob| pushed.lock().unwrap().push(job.clone()))), false).await.unwrap();
        assert_eq!(version_of(&played), "v0.7.1");
        assert_eq!(exe_of(&played).0, join(&[em.root(), "program", "WiiCompiled.exe"]));
        assert!(jobs.lock().unwrap().iter().any(|j| j.kind == JobKind::Update && j.phase == JobPhase::Download));
        assert!(!exists(&version_dir(&em, "v0.7.0")));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn falls_back_to_dolphin_when_the_update_cant_be_downloaded() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let em = make(&e);
        em.install().await.unwrap();
        e.set_latest(published("v0.7.1", ci("0.7.1")));
        e.fail_downloads.store(true, SeqCst);
        em.test_set_release_at(0.0);
        match fallback_of(em.prepare_for_play(None, false).await.unwrap()) {
            EmissaryFallback::UpdateFailed { message } => assert!(message.contains("HTTP 503"), "{message}"),
            other => panic!("{other:?}"),
        }
        // Nothing half-installed: the old one is still there.
        assert_eq!(em.state(false).await.installed.unwrap().version, "v0.7.0");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plays_the_installed_release_when_github_cant_be_reached() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let offline = Arc::new(AtomicBool::new(false));
        let mut o = base_options(&e, "win32");
        let (real, off) = (e.clone(), offline.clone());
        o.fetch = Some(Arc::new(FnFetch(move |url: String, init: FetchInit| {
            let answer = if off.load(SeqCst) { Err(JsError::error("offline")) } else { Ok(real.answer(&url, &init)) };
            Box::pin(async move { answer }) as BoxFuture<'static, _>
        })));
        o.extract = Some(fake_extract(&e));
        let em = EmissaryRecomp::new(o);
        em.install().await.unwrap();
        offline.store(true, SeqCst);
        em.test_set_release_at(0.0);
        assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.0");
    }

    fn split(tag: &str) -> Published {
        Published { tag: tag.into(), zip: ci_zip(tag, Ci { split: true, ..Ci::default() }), manifest: None, old_cpu: Some(old_cpu_zip(tag)) }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn updates_from_the_releases_manifest_json_when_githubs_api_refuses_bug_report_500() {
        let e = env();
        *e.engine_answer.lock().unwrap() = Some("engine_usa_v2.dll".into());
        e.set_latest(split("v0.7.12"));
        let em = make(&e);
        em.install().await.unwrap();
        e.rate_limited.store(true, SeqCst);
        e.set_latest(split("v0.7.13"));
        em.test_set_release_at(0.0);
        assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.13");
        assert!(e.page_reads.load(SeqCst) > 0);
        let s = em.state(false).await;
        let installed = s.installed.unwrap();
        assert_eq!(installed.version, "v0.7.13");
        assert_eq!(installed.brawl_online.as_deref(), Some("0.2.34"));
        assert_eq!(s.latest_error, None);
        assert_eq!(read(&join(&[&version_dir(&em, "v0.7.13"), "engine_usa_v2.dll"])), "v2 v0.7.13");

        // A damaged download is still refused: the manifest's sha256 is checked as the API's digest.
        e.set_latest(split("v0.7.14"));
        e.damage_engine_downloads.store(true, SeqCst);
        em.test_set_release_at(0.0);
        assert!(matches!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::UpdateFailed { .. }));
        assert_eq!(em.state(false).await.installed.unwrap().version, "v0.7.13");
    }

    /// fetch()'s error when api.github.com never connects (bug report #823's every try).
    fn api_timeout() -> JsError {
        JsError::fetch_failed(
            JsError::error("Connect Timeout Error (attempted address: api.github.com:443, timeout: 10000ms)").with_code("UND_ERR_CONNECT_TIMEOUT"),
        )
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
    async fn installs_from_the_releases_manifest_json_when_githubs_api_cant_be_reached_bug_report_823() {
        let e = env();
        *e.engine_answer.lock().unwrap() = Some("engine_usa_v2.dll".into());
        e.set_latest(split("v0.7.28"));
        // The pages answer as when the API refuses; the API itself never answers.
        e.rate_limited.store(true, SeqCst);
        let api_tries = Arc::new(AtomicUsize::new(0));
        let mut o = base_options(&e, "win32");
        let (real, tries) = (e.clone(), api_tries.clone());
        o.fetch = Some(Arc::new(FnFetch(move |url: String, init: FetchInit| {
            let answer = if url.starts_with(EMISSARY_API) {
                tries.fetch_add(1, SeqCst);
                Err(api_timeout())
            } else {
                Ok(real.answer(&url, &init))
            };
            Box::pin(async move { answer }) as BoxFuture<'static, _>
        })));
        o.extract = Some(fake_extract(&e));
        let em = EmissaryRecomp::new(o);
        em.install().await.unwrap();
        let s = em.state(false).await;
        assert_eq!(s.installed.unwrap().version, "v0.7.28");
        assert_eq!(s.latest_error, None);
        assert_eq!(api_tries.load(SeqCst), 3, "the API is still asked three times");
        assert!(e.page_reads.load(SeqCst) > 0);
        assert_eq!(read(&join(&[&version_dir(&em, "v0.7.28"), "engine_usa_v2.dll"])), "v2 v0.7.28");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
    async fn says_why_when_neither_githubs_api_nor_its_pages_can_be_reached() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("v0.7.0")));
        let page_tries = Arc::new(AtomicUsize::new(0));
        let mut o = base_options(&e, "win32");
        let tries = page_tries.clone();
        o.fetch = Some(Arc::new(FnFetch(move |url: String, _init: FetchInit| {
            let err = if url.starts_with(EMISSARY_API) {
                api_timeout()
            } else {
                tries.fetch_add(1, SeqCst);
                JsError::fetch_failed(JsError::error("Connect Timeout Error (attempted address: github.com:443, timeout: 10000ms)").with_code("UND_ERR_CONNECT_TIMEOUT"))
            };
            Box::pin(async move { Err(err) }) as BoxFuture<'static, _>
        })));
        let em = EmissaryRecomp::new(o);
        let err = em.install().await.unwrap_err();
        assert_eq!(
            err.message(),
            "Could not reach GitHub to download Emissary (fetch failed: Connect Timeout Error (attempted address: api.github.com:443, timeout: 10000ms) (UND_ERR_CONNECT_TIMEOUT); \
             the release page: fetch failed: Connect Timeout Error (attempted address: github.com:443, timeout: 10000ms) (UND_ERR_CONNECT_TIMEOUT))."
        );
        // The page is asked once: the API's three tries already waited for an answer.
        assert_eq!(page_tries.load(SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn says_why_both_refused_when_githubs_pages_dont_answer_either() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("v0.7.0")));
        e.rate_limited.store(true, SeqCst);
        let em = make(&e);
        let real = em.test_fetch();
        em.test_set_fetch(Arc::new(FnFetch(move |url: String, init: FetchInit| {
            if url == EMISSARY_LATEST_PAGE {
                return Box::pin(async { Ok(Response::new(429, "")) }) as BoxFuture<'static, _>;
            }
            real.fetch(url, init)
        })));
        let s = em.state(true).await;
        assert!(s.latest.is_none());
        assert_eq!(s.latest_error.as_deref(), Some("GitHub answered HTTP 403; the release page: HTTP 429, to no release"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn says_why_dolphin_plays_when_it_is_not_ready() {
        let e = env();
        let em = make(&e);
        assert_eq!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::Status { status: EmissaryStatus::NotInstalled });
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        em.install().await.unwrap();
        e.set_iso("other.iso", "another disc");
        assert_eq!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::Status { status: EmissaryStatus::NeedsFiles });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn waits_for_the_disc_check_instead_of_falling_back_when_the_disc_wasnt_checked_yet() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        make(&e).install().await.unwrap();
        // Another disc image chosen: its files aren't extracted, and its check hasn't come back yet.
        e.set_iso("other.iso", "another disc");
        e.iso_valid.store(false, SeqCst);
        let checks = Arc::new(AtomicUsize::new(0));
        let mut o = base_options(&e, "win32");
        let (counted, valid) = (checks.clone(), e.clone());
        o.check_disc = Some(Arc::new(move || {
            counted.fetch_add(1, SeqCst);
            valid.iso_valid.store(true, SeqCst);
            Box::pin(async {})
        }));
        let em = EmissaryRecomp::new(o);
        assert_eq!(em.state(false).await.status, EmissaryStatus::NeedsDisc);
        // Checked: the disc is fine, its files are another disc's, which Play doesn't extract.
        assert_eq!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::Status { status: EmissaryStatus::NeedsFiles });
        assert_eq!(checks.load(SeqCst), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plays_a_release_staged_while_the_game_ran() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let em = make(&e);
        em.install().await.unwrap();
        e.set_latest(published("v0.7.1", ci("0.7.1")));
        em.set_running(true);
        em.install().await.unwrap();
        assert_eq!(em.staged_version().await.as_deref(), Some("v0.7.1"));
        // Closed without setRunning(false) having switched yet: Play switches.
        em.test_set_running_flag(false);
        assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.1");
        assert_eq!(em.staged_version().await, None);
        assert_eq!(e.downloads.load(SeqCst), 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn plays_replays_from_a_program_of_its_own_hard_links_its_own_portable_root() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let em = make(&e);
        em.install().await.unwrap();
        let got = em.prepare_for_playback(false).await.unwrap();
        let linked = join(&[em.root(), "playback", "program"]);
        assert_eq!(got, Prepared::Exe { exe: join(&[&linked, "WiiCompiled.exe"]), version: "v0.7.0".into() });
        let play = version_dir(&em, "v0.7.0");
        for file in ["WiiCompiled.exe", "SDL3.dll", &join(&["Sys", "files.txt"])] {
            assert_eq!(file_id(&join(&[&linked, file])), file_id(&join(&[&play, file])));
        }
        assert!(exists(&join(&[em.root(), "playback", "portable.txt"])));
        assert_eq!(em.playback_user_data(), join(&[em.root(), "playback", "UserData"]));
        assert!(exists(&em.playback_user_data()));
        // Again: the same links (nothing linked twice), and a version's own folder of before goes.
        std::fs::create_dir_all(join(&[em.root(), "playback", "versions", "v0.6.9"])).unwrap();
        assert_eq!(em.prepare_for_playback(false).await.unwrap(), got);
        assert_eq!(names(&join(&[em.root(), "playback", "versions"])), Vec::<String>::new());
        // Not removed while a replay plays in it.
        em.set_playback_running(true);
        assert!(err_of(em.remove().await).contains("Close Emissary"));
        em.set_playback_running(false);
        em.remove().await.unwrap();
        assert!(!exists(em.root()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn starts_the_game_from_the_same_folder_whatever_its_version_windows_keeps_its_volume_by_the_path() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let em = make(&e);
        em.install().await.unwrap();
        let program = join(&[em.root(), "program"]);
        let exe = join(&[&program, "WiiCompiled.exe"]);
        assert_eq!(em.prepare_for_play(None, false).await.unwrap(), PlayPrepared::Exe { exe: exe.clone(), version: "v0.7.0".into() });
        assert_eq!(file_id(&exe), file_id(&join(&[&version_dir(&em, "v0.7.0"), "WiiCompiled.exe"])));
        assert_eq!(read(&join(&[&program, "Sys", "files.txt"])), read(&join(&[&version_dir(&em, "v0.7.0"), "Sys", "files.txt"])));

        // Updated: the same path, the new version's files, no folder left over.
        e.set_latest(published("v0.7.1", ci("0.7.1")));
        em.test_set_release_at(0.0);
        assert_eq!(em.prepare_for_play(None, false).await.unwrap(), PlayPrepared::Exe { exe: exe.clone(), version: "v0.7.1".into() });
        assert_eq!(file_id(&exe), file_id(&join(&[&version_dir(&em, "v0.7.1"), "WiiCompiled.exe"])));
        assert_eq!(names(em.root()).into_iter().filter(|n| n.starts_with("program")).collect::<Vec<_>>(), vec!["program".to_owned()]);

        // A replay of v0.7.1 plays from playback/program/ while v0.7.2 comes: the next replay plays
        // from v0.7.2's own folder, and program/ is v0.7.2 again once no replay plays.
        assert_eq!(prepared_version(&em.prepare_for_playback(false).await.unwrap()), "v0.7.1");
        em.set_playback_running(true);
        e.set_latest(published("v0.7.2", ci("0.7.2")));
        em.install().await.unwrap();
        let during = em.prepare_for_playback(false).await.unwrap();
        assert_eq!(during, Prepared::Exe { exe: join(&[&em.playback_root(), "versions", "v0.7.2", "WiiCompiled.exe"]), version: "v0.7.2".into() });
        em.set_playback_running(false);
        assert_eq!(
            em.prepare_for_playback(false).await.unwrap(),
            Prepared::Exe { exe: join(&[&em.playback_root(), "program", "WiiCompiled.exe"]), version: "v0.7.2".into() }
        );
        assert_eq!(names(&join(&[&em.playback_root(), "versions"])), Vec::<String>::new());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn leaves_replays_to_dolphin_when_it_cant_play_them() {
        let e = env();
        let em = make(&e);
        assert_eq!(em.prepare_for_playback(false).await.unwrap(), why("it isn't installed"));
        e.set_latest(published("v0.7.0", ci_zip("0.7.0", Ci { playback: false, ..Ci::default() })));
        em.install().await.unwrap();
        assert_eq!(em.prepare_for_playback(false).await.unwrap(), why("v0.7.0 can't play replays"));
        e.set_latest(published("v0.7.1", ci_zip("0.7.1", Ci { core: false, ..Ci::default() })));
        em.install().await.unwrap();
        assert_eq!(em.prepare_for_playback(false).await.unwrap(), why("v0.7.1 can't play online"));
        e.set_latest(published("v0.7.2", ci("0.7.2")));
        em.install().await.unwrap();
        assert_eq!(em.prepare_for_playback(true).await.unwrap(), why("v0.7.2 can't play mods of Project+"));
        e.set_latest(published("v0.7.3", ci_zip("0.7.3", Ci { plus_family: true, ..Ci::default() })));
        em.install().await.unwrap();
        assert_eq!(prepared_version(&em.prepare_for_playback(true).await.unwrap()), "v0.7.3");
        // A Multiview cell: only a release that places itself in its cell (its log line, EmissaryRecomp v0.7.25);
        // an older one opened a framed window there, so Dolphin plays the cell. Its replays still play in it.
        assert_eq!(
            em.prepare_for_playback_in(false, "multiview-1").await.unwrap(),
            why("v0.7.3 can't play a Multiview cell (it opens a framed window there)")
        );
        assert_eq!(prepared_version(&em.prepare_for_playback(false).await.unwrap()), "v0.7.3");
        e.set_latest(published("v0.7.4", ci_zip("0.7.4", Ci { multiview: true, ..Ci::default() })));
        em.install().await.unwrap();
        let cell = em.prepare_for_playback_in(false, "multiview-1").await.unwrap();
        assert_eq!(cell, Prepared::Exe { exe: join(&[em.root(), "multiview-1", "program", "WiiCompiled.exe"]), version: "v0.7.4".into() });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn reads_whether_a_release_plays_replays_when_its_record_is_from_before() {
        let e = env();
        e.set_latest(published("v0.7.0", ci("0.7.0")));
        let em = make(&e);
        em.install().await.unwrap();
        let file = join(&[em.root(), "current.json"]);
        let mut record: Value = serde_json::from_str(&read(&file)).unwrap();
        record["features"].as_object_mut().unwrap().shift_remove("playback");
        std::fs::write(&file, record.to_string()).unwrap();
        assert_eq!(prepared_version(&em.prepare_for_playback(false).await.unwrap()), "v0.7.0");
    }

    mod the_older_cpus_engine_windows_oldcpu_zip {
        use super::*;

        fn v2_of(em: &EmissaryRecomp, tag: &str) -> String {
            join(&[&version_dir(em, tag), "engine_usa_v2.dll"])
        }

        fn v2(e: &Env) {
            *e.engine_answer.lock().unwrap() = Some("engine_usa_v2.dll".into());
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn isnt_downloaded_for_a_processor_that_doesnt_need_it() {
            let e = env();
            e.set_latest(split("v0.7.6"));
            let em = make(&e);
            assert_eq!(em.install().await.unwrap().status, EmissaryStatus::Ready);
            assert_eq!(e.engine_downloads.load(SeqCst), 0);
            assert!(!exists(&v2_of(&em, "v0.7.6")));
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.6");
            assert_eq!(e.engine_downloads.load(SeqCst), 0);
            // Asked once while the launcher runs.
            assert_eq!(e.asked.load(SeqCst), 1);
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn comes_with_the_install_on_a_processor_without_avx2() {
            let e = env();
            v2(&e);
            e.set_latest(split("v0.7.6"));
            let em = make(&e);
            assert_eq!(em.install().await.unwrap().status, EmissaryStatus::Ready);
            assert_eq!(e.engine_downloads.load(SeqCst), 1);
            assert_eq!(read(&v2_of(&em, "v0.7.6")), "v2 v0.7.6");
            assert!(!exists(&join(&[em.root(), "download"])));
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.6");
            assert_eq!(e.engine_downloads.load(SeqCst), 1);
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn is_downloaded_before_play_when_the_install_moved_to_a_processor_that_needs_it() {
            let e = env();
            e.set_latest(split("v0.7.6"));
            make(&e).install().await.unwrap();
            // Another computer: another launcher session, whose loader names the older CPUs' engine.
            v2(&e);
            let jobs: Arc<Mutex<Vec<EmissaryJob>>> = Arc::default();
            let em = make(&e);
            let pushed = jobs.clone();
            let played = em.prepare_for_play(Some(Arc::new(move |j: &EmissaryJob| pushed.lock().unwrap().push(j.clone()))), false).await.unwrap();
            assert_eq!(version_of(&played), "v0.7.6");
            assert_eq!(e.engine_downloads.load(SeqCst), 1);
            assert_eq!(read(&v2_of(&em, "v0.7.6")), "v2 v0.7.6");
            let total = e.latest().old_cpu.unwrap().len() as f64;
            assert!(jobs.lock().unwrap().iter().any(|j| j.phase == JobPhase::Download && j.total == total));
            assert!(em.state(false).await.job.is_none());
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn leaves_play_to_dolphin_when_it_cant_be_downloaded_and_is_tried_again_at_the_next_play() {
            let e = env();
            e.set_latest(split("v0.7.6"));
            make(&e).install().await.unwrap();
            v2(&e);
            e.fail_engine_downloads.store(true, SeqCst);
            let em = make(&e);
            assert!(matches!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::UpdateFailed { .. }));
            assert!(!exists(&v2_of(&em, "v0.7.6")));
            e.fail_engine_downloads.store(false, SeqCst);
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.6");
            assert!(exists(&v2_of(&em, "v0.7.6")));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn is_downloaded_when_the_loader_gives_no_answer() {
            let e = env();
            *e.engine_answer.lock().unwrap() = None;
            e.set_latest(split("v0.7.6"));
            let em = make(&e);
            em.install().await.unwrap();
            assert_eq!(e.engine_downloads.load(SeqCst), 1);
            assert!(exists(&v2_of(&em, "v0.7.6")));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn isnt_asked_of_a_loader_that_doesnt_answer_engine_its_release_has_both_engines() {
            let e = env();
            e.set_latest(published("v0.7.5", ci("0.7.5")));
            let em = make(&e);
            em.install().await.unwrap();
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.5");
            assert!(matches!(em.prepare_for_playback(false).await.unwrap(), Prepared::Exe { .. }));
            assert_eq!(e.asked.load(SeqCst), 0);
            assert_eq!(e.engine_downloads.load(SeqCst), 0);
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn comes_from_the_installed_versions_own_release_when_the_latest_is_another() {
            let e = env();
            e.set_latest(split("v0.7.6"));
            make(&e).install().await.unwrap();
            e.older.lock().unwrap().insert("v0.7.6".into(), e.latest());
            // The latest is for another launcher protocol: v0.7.6 stays the one that plays.
            e.set_latest(Published { manifest: Some(json!({ "version": "v0.8.0", "brawlOnline": "0.9.0", "protocol": EMISSARY_PROTOCOL + 1.0 })), ..split("v0.8.0") });
            v2(&e);
            let em = make(&e);
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.6");
            assert_eq!(read(&v2_of(&em, "v0.7.6")), "v2 v0.7.6");
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn isnt_waited_for_by_a_replay_dolphin_plays_it_the_engine_comes_meanwhile_and_is_linked_in_next_time() {
            let e = env();
            e.set_latest(split("v0.7.6"));
            let first = make(&e);
            first.install().await.unwrap();
            assert!(matches!(first.prepare_for_playback(false).await.unwrap(), Prepared::Exe { .. }));
            v2(&e);
            let em = make(&e);
            assert!(matches!(em.prepare_for_playback(false).await.unwrap(), Prepared::Why { .. }));
            until(|| async { exists(&v2_of(&em, "v0.7.6")) && em.state(false).await.job.is_none() }).await;
            assert_eq!(e.engine_downloads.load(SeqCst), 1);
            let played = em.prepare_for_playback(false).await.unwrap();
            assert!(matches!(played, Prepared::Exe { .. }));
            assert!(exists(&join(&[&em.playback_root(), "program", "engine_usa_v2.dll"])));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn installs_the_version_again_when_its_main_engine_is_gone() {
            let e = env();
            e.set_latest(split("v0.7.6"));
            let em = make(&e);
            em.install().await.unwrap();
            std::fs::remove_file(join(&[&version_dir(&em, "v0.7.6"), "engine_usa.dll"])).unwrap();
            let before = e.downloads.load(SeqCst);
            assert_eq!(version_of(&em.prepare_for_play(None, false).await.unwrap()), "v0.7.6");
            assert_eq!(e.downloads.load(SeqCst), before + 1);
            assert!(exists(&join(&[&version_dir(&em, "v0.7.6"), "engine_usa.dll"])));
        }

        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn refuses_a_damaged_download_of_it_and_installs_nothing() {
            let e = env();
            v2(&e);
            e.damage_engine_downloads.store(true, SeqCst);
            e.set_latest(split("v0.7.6"));
            let em = make(&e);
            assert!(err_of(em.install().await).contains("damaged"));
            assert!(!exists(&version_dir(&em, "v0.7.6")));
            assert!(em.state(false).await.installed.is_none());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cant_be_removed_while_the_game_runs() {
        let e = env();
        let em = make(&e);
        em.install().await.unwrap();
        em.set_running(true);
        assert!(err_of(em.remove().await).contains("Close Emissary"));
        assert_eq!(em.state(false).await.status, EmissaryStatus::Running);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn is_unavailable_on_a_platform_without_releases() {
        let e = env();
        let em = EmissaryRecomp::new(base_options(&e, "freebsd"));
        let s = em.state(true).await;
        assert_eq!(s.status, EmissaryStatus::Unavailable);
        assert!(!s.supported);
        assert!(err_of(em.install().await).contains("no release for this computer"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn needs_a_newer_processor_on_linux_without_avx2_play_and_replays_use_dolphin_bug_report_489() {
        let e = env();
        let mut o = base_options(&e, "linux");
        o.missing_cpu = vec!["FMA".into(), "AVX".into(), "AVX2".into()];
        let em = EmissaryRecomp::new(o);
        let s = em.state(true).await;
        assert_eq!(s.status, EmissaryStatus::NeedsNewerCpu);
        assert!(!s.supported);
        assert!(s.latest.is_none());
        assert_eq!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::Status { status: EmissaryStatus::NeedsNewerCpu });
        assert_eq!(em.prepare_for_playback(false).await.unwrap(), why("this computer's processor lacks FMA, AVX, AVX2"));
        assert!(err_of(em.install().await).contains("processor (it lacks FMA, AVX, AVX2)"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn needs_a_newer_processor_on_an_intel_mac_without_avx2() {
        let e = env();
        let mut o = base_options(&e, "darwin");
        o.arch = Some("x64".into());
        o.missing_cpu = vec!["FMA".into(), "AVX2".into()];
        let em = EmissaryRecomp::new(o);
        let s = em.state(true).await;
        assert_eq!(s.status, EmissaryStatus::NeedsNewerCpu);
        assert!(!s.supported);
        assert_eq!(fallback_of(em.prepare_for_play(None, false).await.unwrap()), EmissaryFallback::Status { status: EmissaryStatus::NeedsNewerCpu });
        assert!(err_of(em.install().await).contains("processor (it lacks FMA, AVX2)"));
    }
}

mod the_program_in_a_release {
    use super::*;

    #[tokio::test]
    async fn is_emissary_apps_on_macos_or_a_plain_wiicompiled() {
        let dir = Scratch::new("program");
        let top = join(&[&dir.s(), "EmissaryRecomp"]);
        let bundled = join(&[&top, "Emissary.app", "Contents", "MacOS"]);
        std::fs::create_dir_all(&bundled).unwrap();
        std::fs::write(join(&[&bundled, "Emissary"]), "").unwrap();
        std::fs::write(join(&[&top, "WiiCompiled"]), "").unwrap();
        assert_eq!(find_program_root(&dir.s(), "darwin").await.unwrap(), Some((top.clone(), join(&["Emissary.app", "Contents", "MacOS", "Emissary"]))));
        assert_eq!(find_program_root(&dir.s(), "linux").await.unwrap(), Some((top.clone(), "WiiCompiled".into())));
        std::fs::remove_dir_all(join(&[&top, "Emissary.app"])).unwrap();
        assert_eq!(find_program_root(&dir.s(), "darwin").await.unwrap(), Some((top, "WiiCompiled".into())));
    }
}

mod release_manifest_and_features {
    use super::*;

    #[test]
    fn reads_manifest_json() {
        assert_eq!(
            parse_manifest(&json!({ "version": "v0.7.0", "brawlOnline": "0.2.6", "protocol": 1 })),
            Some(EmissaryManifest { version: "v0.7.0".into(), brawl_online: "0.2.6".into(), protocol: 1.0 })
        );
        ppo_common::assert_json_eq!(serde_json::to_value(parse_manifest(&json!({ "version": "v0.7.0", "brawlOnline": "0.2.6", "protocol": 1 }))).unwrap(), json!({ "version": "v0.7.0", "brawlOnline": "0.2.6", "protocol": 1 }));
        assert_eq!(parse_manifest(&json!({ "version": "v0.7.0", "protocol": 1 })), None);
        assert_eq!(parse_manifest(&json!({ "version": "v0.7.0", "brawlOnline": "x", "protocol": "1" })), None);
        assert_eq!(parse_manifest(&Value::Null), None);
    }

    #[test]
    fn finds_the_manifest_asset() {
        let r = parse(&github_release("v0.7.0", b"z", true, true, None), "win32").unwrap();
        assert_eq!(r.manifest_url.as_deref(), Some(format!("{DL}v0.7.0/manifest.json").as_str()));
        assert_eq!(parse(&github_release("v0.6.0", b"z", true, false, None), "win32").unwrap().manifest_url, None);
    }

    fn features(on: &[&str]) -> EmissaryFeatures {
        let mut v = EmissaryFeatures::default().to_value();
        for key in on {
            v[*key] = json!(true);
        }
        let f = EmissaryFeatures {
            read_only_card: v["readOnlyCard"] == true,
            core: v["core"] == true,
            playback: v["playback"] == true,
            disc_images: v["discImages"] == true,
            plus_family: v["plusFamily"] == true,
            game_switch: v["gameSwitch"] == true,
            snapshot_maker: v["snapshotMaker"] == true,
            save_content: v["saveContent"] == true,
            switch_snapshots: v["switchSnapshots"] == true,
            multiview: v["multiview"] == true,
            keeps_card_writes: v["keepsCardWrites"] == true,
        };
        ppo_common::assert_json_eq!(f.to_value(), v);
        f
    }

    #[tokio::test]
    async fn finds_the_switches_across_read_chunks() {
        let dir = Scratch::new("f");
        let d = dir.s();
        let mut big = vec![0x41u8; 4 * 1024 * 1024 - 5];
        big.extend(b"BRAWL_ONLINE_CORE..BRAWL_SD_VOLATILE_WRITES");
        std::fs::write(join(&[&d, "WiiCompiled.exe"]), big).unwrap();
        assert_eq!(release_features(&d).await, features(&["readOnlyCard", "core"]));
        std::fs::write(join(&[&d, "WiiCompiled.exe"]), "BRAWL_ONLINE_IPC BRAWL_SD_VOLATILE_WRITES").unwrap();
        assert_eq!(release_features(&d).await, features(&["readOnlyCard"]));
        // The switch may be in a DLL (CI's engine_usa.dll has the core).
        std::fs::write(join(&[&d, "engine_usa.dll"]), "BRAWL_ONLINE_CORE BRAWL_ONLINE_REPLAY_COMM --probe-disc").unwrap();
        assert_eq!(release_features(&d).await, features(&["readOnlyCard", "core", "playback", "discImages"]));
        // A core that names a mod's build (BRAWL_ONLINE_BOOT_FILE) plays mods of Project+.
        std::fs::write(join(&[&d, "engine_usa.dll"]), "BRAWL_ONLINE_CORE BRAWL_ONLINE_BOOT_FILE").unwrap();
        assert_eq!(release_features(&d).await, features(&["readOnlyCard", "core", "plusFamily"]));
        // A recomp whose engine keeps game switch snapshots (its log line) plays a search of several games itself.
        std::fs::write(join(&[&d, "engine_usa.dll"]), "BRAWL_ONLINE_CORE game switch: kept a snapshot of {} at its menus ({})").unwrap();
        assert!(release_features(&d).await.game_switch);
        // One whose window can be kept hidden (AURORA_HIDDEN_WINDOW) makes the snapshots unseen, ahead.
        std::fs::write(join(&[&d, "WiiCompiled.exe"]), "BRAWL_SD_VOLATILE_WRITES AURORA_HIDDEN_WINDOW").unwrap();
        assert!(release_features(&d).await.snapshot_maker);
        // One whose core reckons the Brawl save by its bytes (GameSwitchKept SaveStamp's format).
        std::fs::write(join(&[&d, "engine_usa.dll"]), "BRAWL_ONLINE_CORE save content {:016x}").unwrap();
        assert!(release_features(&d).await.save_content);
        // One that keeps game switch snapshots on its own platform (off Windows, makers run only with it).
        std::fs::write(join(&[&d, "WiiCompiled"]), "BRAWL_ONLINE_CORE BRAWL_ONLINE_SWITCH_SNAPSHOTS").unwrap();
        assert!(release_features(&d).await.switch_snapshots);
        // One that places a Multiview cell's window (its log line, EmissaryRecomp v0.7.25).
        std::fs::write(join(&[&d, "WiiCompiled"]), "BRAWL_ONLINE_CORE Multiview: the window at {},{} {}x{}{}{}").unwrap();
        assert!(release_features(&d).await.multiview);
        // One that keeps what the game writes on a card with skins.
        assert!(!release_features(&d).await.keeps_card_writes);
        std::fs::write(join(&[&d, "WiiCompiled"]), "BRAWL_ONLINE_CORE BRAWL_SD_KEEP_WRITES").unwrap();
        assert!(release_features(&d).await.keeps_card_writes);
        // macOS: Emissary.app/Contents/MacOS/Emissary.
        let macos = join(&[&d, "MacOS"]);
        std::fs::create_dir(&macos).unwrap();
        std::fs::write(join(&[&macos, "Emissary"]), "BRAWL_ONLINE_CORE BRAWL_SD_VOLATILE_WRITES").unwrap();
        assert_eq!(release_features(&macos).await, features(&["readOnlyCard", "core"]));
    }

    #[test]
    fn orders_tags_by_their_numbers() {
        let mut tags = vec!["v0.7.10".to_owned(), "v0.7.9".into(), "v0.6.0".into()];
        ppo_common::js::sort_by_number(&mut tags, |a, b| compare_tags(a, b));
        assert_eq!(tags, ["v0.6.0", "v0.7.9", "v0.7.10"]);
    }
}

mod local_releases_ppo_emissary_releases {
    use super::*;

    #[tokio::test]
    async fn serves_the_highest_tags_assets_as_github_would() {
        let dir = Scratch::new("l");
        let d = dir.s();
        for tag in ["v0.7.0", "v0.7.10"] {
            std::fs::create_dir(join(&[&d, tag])).unwrap();
            std::fs::write(join(&[&d, tag, &format!("EmissaryRecomp-{tag}-Windows.zip")]), format!("zip {tag}")).unwrap();
            std::fs::write(join(&[&d, tag, "manifest.json"]), json!({ "version": tag, "brawlOnline": "dev", "protocol": 1 }).to_string()).unwrap();
        }
        let f = local_releases_fetch(&d);
        let get = |url: String| f.fetch(url, FetchInit::default());
        let json_of = |text: String| -> Value { serde_json::from_str(&text).unwrap() };
        let release = parse(&json_of(get(format!("{EMISSARY_API}/latest")).await.unwrap().text().await.unwrap()), "win32").unwrap();
        assert_eq!(release.version, "v0.7.10");
        assert_eq!(release.size, "zip v0.7.10".len() as f64);
        assert_eq!(get(release.url.clone()).await.unwrap().text().await.unwrap(), "zip v0.7.10");
        assert_eq!(json_of(get(release.manifest_url.clone().unwrap()).await.unwrap().text().await.unwrap())["version"], "v0.7.10");
        assert_eq!(parse(&json_of(get(format!("{EMISSARY_API}/tags/v0.7.0")).await.unwrap().text().await.unwrap()), "win32").unwrap().version, "v0.7.0");
        assert_eq!(get(format!("{EMISSARY_API}/tags/v9")).await.unwrap().status, 404);
    }
}

mod a_linux_release {
    use super::*;

    /// EmissaryRecomp `tag` for Linux, its WiiCompiled holding `program`, installed (unpacked by the system's tar).
    async fn install_linux(dir: &Scratch, tag: &str, program: &str) -> (EmissaryRecomp, EmissaryState) {
        let d = dir.s();
        std::fs::write(join(&[&d, "brawl.iso"]), "disc").unwrap();
        let top = join(&[&d, "src", "EmissaryRecomp"]);
        let files = [
            ("WiiCompiled", program),
            ("cacert.pem", "roots"),
            ("dsp_coef.bin", "dsp"),
            ("Sys/Rollback/gp-v1.json", "{}"),
            ("Sys/Resources/OSD_Font.ttf", "font"),
            ("wii_bootstrap/shared2/x", "x"),
            ("release.json", "{}"),
        ];
        for (name, data) in files {
            let file = join(&[&top, name]);
            std::fs::create_dir_all(ppo_common::node_path::dirname(&file)).unwrap();
            std::fs::write(&file, data).unwrap();
        }
        let releases = join(&[&d, "releases", tag]);
        std::fs::create_dir_all(&releases).unwrap();
        let archive = join(&[&releases, &format!("EmissaryRecomp-{tag}-Linux.tar.gz")]);
        let made = std::process::Command::new(system_tar()).args(["-czf", &archive, "-C", &join(&[&d, "src"]), "EmissaryRecomp"]).status().unwrap();
        assert!(made.success());
        std::fs::write(join(&[&releases, "manifest.json"]), json!({ "version": tag, "brawlOnline": "0.2.8", "protocol": EMISSARY_PROTOCOL }).to_string()).unwrap();
        let iso = join(&[&d, "brawl.iso"]);
        let mut o = EmissaryOptions::new(join(&[&d, "emissary-recomp"]), Arc::new(move || Some(iso.clone())), Arc::new(|| true), Arc::new(|| "dolphin-tool".to_owned()));
        o.platform = Some("linux".into());
        o.arch = Some("x64".into());
        o.fetch = Some(local_releases_fetch(&join(&[&d, "releases"])));
        o.extract = Some(Arc::new(|_tool, _iso, out, on_percent, _signal| {
            Box::pin(async move {
                let sys = join(&[&out, "DATA", "sys"]);
                tokio::fs::create_dir_all(&sys).await.unwrap();
                tokio::fs::write(join(&[&sys, "main.dol"]), "dol").await.unwrap();
                on_percent(100.0);
                Ok(())
            })
        }));
        let em = EmissaryRecomp::new(o);
        let s = em.install().await.unwrap();
        (em, s)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn installs_and_plays_emissaryrecomp_wiicompiled() {
        let dir = Scratch::new("linux");
        let tag = "v0.7.0";
        let (em, s) = install_linux(&dir, tag, "elf BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE").await;
        let installed = s.installed.unwrap();
        assert_eq!(installed.version, tag);
        assert!(installed.plays_online);
        assert_eq!(installed.brawl_online.as_deref(), Some("0.2.8"));
        let version = version_dir(&em, tag);
        let exe = join(&[&version, "WiiCompiled"]);
        assert_eq!(em.engine_for_play().await.unwrap(), exe);
        assert!(exists(&join(&[&version, "Sys", "Rollback", "gp-v1.json"])));
        assert!(exists(&join(&[&version, "wii_bootstrap", "shared2", "x"])));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o111, 0o111);
        }
        // The program's portable root (portable.txt up to 4 folders above it) is ours.
        assert!(exists(&join(&[em.root(), "portable.txt"])));
    }

    // Off Windows a snapshot maker runs only where the program keeps game switch snapshots on its platform: before,
    // one booted the game hidden, kept nothing and was ended 2 minutes later, every hour (a Dock icon on macOS).
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn makes_no_game_switch_snapshots_unless_the_program_keeps_them_on_its_platform() {
        let dir = Scratch::new("linux");
        let (em, _) = install_linux(&dir, "v0.7.18", "elf BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE AURORA_HIDDEN_WINDOW").await;
        assert_eq!(em.prepare_for_snapshot_maker().await.unwrap(), why("v0.7.18 keeps no game switch snapshots on this computer"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn makes_game_switch_snapshots_with_a_program_that_keeps_them_on_its_platform() {
        let dir = Scratch::new("linux");
        let program = "elf BRAWL_SD_VOLATILE_WRITES BRAWL_ONLINE_CORE AURORA_HIDDEN_WINDOW BRAWL_ONLINE_SWITCH_SNAPSHOTS";
        let (em, _) = install_linux(&dir, "v0.7.19", program).await;
        match em.prepare_for_snapshot_maker().await.unwrap() {
            Prepared::Exe { exe, version } => {
                assert_eq!(version, "v0.7.19");
                assert_eq!(ppo_common::node_path::basename(&exe), "WiiCompiled");
            }
            Prepared::Why { why } => panic!("{why}"),
        }
    }
}

mod the_snapshot_makers_app_on_macos {
    use super::*;

    const PLIST: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key><string>Emissary</string>\n</dict>\n</plist>\n";

    #[tokio::test]
    async fn declares_itself_a_background_app_in_its_own_info_plist_never_the_installed_apps() {
        let dir = Scratch::new("bg");
        let d = dir.s();
        let installed = join(&[&d, "versions", "v0.7.19", "Emissary.app", "Contents"]);
        let maker = join(&[&d, "snapshot-maker", "program", "Emissary.app", "Contents"]);
        for c in [&installed, &maker] {
            std::fs::create_dir_all(join(&[c, "MacOS"])).unwrap();
        }
        std::fs::write(join(&[&installed, "Info.plist"]), PLIST).unwrap();
        std::fs::write(join(&[&installed, "MacOS", "Emissary"]), "program").unwrap();
        // The maker's copy is links (linkProgram).
        std::fs::hard_link(join(&[&installed, "Info.plist"]), join(&[&maker, "Info.plist"])).unwrap();
        std::fs::hard_link(join(&[&installed, "MacOS", "Emissary"]), join(&[&maker, "MacOS", "Emissary"])).unwrap();

        background_app(&join(&[&maker, "MacOS", "Emissary"])).await.unwrap();
        let made = read(&join(&[&maker, "Info.plist"]));
        assert!(made.contains("<dict>\n  <key>LSUIElement</key><true/>\n  <key>CFBundleExecutable</key>"));
        assert_eq!(read(&join(&[&installed, "Info.plist"])), PLIST);
        // Again (the next maker): unchanged.
        background_app(&join(&[&maker, "MacOS", "Emissary"])).await.unwrap();
        assert_eq!(read(&join(&[&maker, "Info.plist"])), made);
        // A bare program has no app to change.
        background_app(&join(&[&d, "snapshot-maker", "program", "WiiCompiled"])).await.unwrap();
    }
}
