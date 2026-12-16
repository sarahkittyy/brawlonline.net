//! tests/golden/protocol.json: the game-asset://cache/ answers recorded on Windows from Chromium 132
//! (its file loader, its type lists and its sniffer) over a made-up cache folder of 287 files: 610
//! addresses asked from a page of the scheme and from the launcher's own fetch, 1223 answers (status,
//! status text, every header, the body's length and SHA-256) and 8 that never reached the handler; 11
//! files whose whole path is 254 to 264 characters; 1982 `resolveSchemePath` cases over 10 ways of
//! naming the folder. The folder is made again here, every address is given to the handler, and the
//! answers are compared.
//!
//! Windows only: the golden file is of a Windows cache folder (drive letters, backslashes, what
//! Win32 does with a name's last dots and spaces).
#![cfg(windows)]

use std::collections::BTreeMap;
use std::time::{Duration, UNIX_EPOCH};

use ppo_game_assets::net_fetch::platform_mime_type;
use ppo_game_assets::protocol::{handle_game_asset_protocol_with, resolve_scheme_path, Answer, ERR_UNEXPECTED};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::common::{golden, join, Scratch};

/// The script's `noise(n, seed)`.
fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect()
}

fn unhex(hex: &str) -> Vec<u8> {
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn write(file: &str, bytes: &[u8], mtime_ms: Option<u64>) {
    std::fs::create_dir_all(ppo_brawl_assets::node_path::dirname(file)).unwrap();
    std::fs::write(file, bytes).unwrap_or_else(|err| panic!("{file}: {err}"));
    if let Some(ms) = mtime_ms {
        let opened = std::fs::File::options().write(true).open(file).unwrap();
        opened.set_modified(UNIX_EPOCH + Duration::from_millis(ms)).unwrap();
    }
}

/// The scratch folder of this run, in the ways the golden file's addresses write the script's.
struct World {
    _scratch: Scratch,
    cache_dir: String,
    /// The golden file's names and what each stands for here, in the script's order.
    forms: Vec<(&'static str, String)>,
    /// "C:".
    drive: String,
    cwd_drive: String,
    /// Whether the folder's path is written in an address as it is (no character a browser escapes).
    plain: bool,
}

impl World {
    fn new(golden: &Value) -> Self {
        let scratch = Scratch::new("ppo-assets-golden-");
        let tmp = scratch.dir();
        let slashed = tmp.replace('\\', "/");
        let cwd = ppo_common::node_path::process_cwd();
        let forms = vec![
            ("<tmp>", tmp.clone()),
            ("<tmp/>", slashed.clone()),
            ("<TMP>", tmp.to_uppercase()),
            ("<TMP/>", slashed.to_uppercase()),
            ("<tmp%2f>", slashed.replace('/', "%2f").replacen(':', "%3a", 1)),
            ("<tmp%5c>", slashed.replace('/', "%5c")),
            ("<cwd>", cwd.clone()),
            ("<drive>", tmp[..2].to_string()),
        ];
        let plain = tmp.len() > 3
            && tmp[3..].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '\\' | '-' | '_' | '.'))
            && tmp != tmp.to_uppercase();
        let cache_dir = join(&[&tmp, "cache root", "theme"]);
        for file in golden["files"].as_array().unwrap() {
            let mut bytes = unhex(file["hex"].as_str().unwrap());
            if let Some(tail) = file["noise"].as_array() {
                bytes.extend(noise(tail[0].as_u64().unwrap() as usize, tail[1].as_u64().unwrap() as u32));
            }
            let mut parts = vec![cache_dir.as_str()];
            parts.extend(file["rel"].as_str().unwrap().split('/'));
            write(&join(&parts), &bytes, file["mtimeMs"].as_u64());
        }
        std::fs::create_dir_all(join(&[&cache_dir, "empty folder"])).unwrap();
        let world = Self { _scratch: scratch, cache_dir, drive: tmp[..2].to_uppercase(), cwd_drive: cwd[..2].to_uppercase(), forms, plain };
        for file in golden["outside"].as_array().unwrap() {
            write(&world.fill(file["file"].as_str().unwrap()), file["words"].as_str().unwrap().as_bytes(), None);
        }
        // A file whose whole path is longer than Windows' 260.
        let long = join(&[&world.cache_dir, "long", &"x".repeat(120), &"y".repeat(120), "z.png"]);
        write(&long, b"\x89PNG\r\n\x1a\n", None);
        world
    }

    /// An address or a path of the golden file with this run's paths in it.
    fn fill(&self, written: &str) -> String {
        self.forms.iter().fold(written.to_string(), |text, (name, real)| text.replace(name, real))
    }
}

fn has_placeholder(written: &str) -> bool {
    ["<tmp", "<TMP", "<cwd>", "<drive>"].iter().any(|name| written.contains(name))
}

/// What the handler answered, written as the golden file writes an answer.
fn describe(answer: &Answer, with_body: bool) -> String {
    match answer {
        Answer::Failed(error) => format!("failed {error}"),
        Answer::Response(r) => {
            let headers: Vec<String> = r.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect();
            let body = if with_body { format!(" {} {}", r.body.len(), sha256(&r.body)) } else { String::new() };
            format!("{} [{}] {{{}}}{body}", r.status, r.status_text, headers.join("; "))
        }
    }
}

fn describe_golden(want: &Value, with_body: bool) -> String {
    if want.get("failed").is_some() {
        // (The page's fetch says "TypeError: Failed to fetch", the launcher's own "Error: net::ERR_UNEXPECTED".)
        return format!("failed {ERR_UNEXPECTED}");
    }
    let headers: Vec<String> = want["headers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| format!("{}: {}", h[0].as_str().unwrap(), h[1].as_str().unwrap()))
        .collect();
    let body = if with_body { format!(" {} {}", want["size"], want["sha256"].as_str().unwrap()) } else { String::new() };
    format!("{} [{}] {{{}}}{body}", want["status"], want["statusText"].as_str().unwrap(), headers.join("; "))
}

#[test]
fn every_address_gets_the_recorded_answer() {
    let golden = golden("protocol");
    assert_eq!(golden["platform"], "win32");
    let world = World::new(&golden);
    let types: BTreeMap<String, String> =
        golden["platformTypes"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect();
    let platform = |ext: &str| types.get(&ext.to_ascii_lowercase()).cloned();

    let mut wrong = Vec::new();
    let (mut asked, mut not_asked, mut skipped) = (0, 0, 0);
    for request in golden["requests"].as_array().unwrap() {
        let head = request.get("init").and_then(|init| init.get("method")).and_then(Value::as_str) == Some("HEAD");
        // The page's fetch, then the launcher's own fetch: what the handler saw of each, and what came back.
        for (seen, answer) in [("pageSeen", "page"), ("seen", "main")] {
            let seen = request[seen].as_array().unwrap();
            // (An address the browser refused before the handler: nothing of the module's.)
            let [seen] = seen.as_slice() else {
                assert!(seen.is_empty(), "{request}");
                not_asked += 1;
                continue;
            };
            let written = seen["url"].as_str().unwrap();
            if has_placeholder(written) && !world.plain {
                skipped += 1;
                continue;
            }
            asked += 1;
            // (The launcher's own fetch has no body for a HEAD; the page's has the whole file.)
            let with_body = !(head && answer == "main");
            let got = handle_game_asset_protocol_with(&world.cache_dir, &world.fill(written), &platform);
            let (got, want) = (describe(&got, with_body), describe_golden(&request[answer], with_body));
            if got != want {
                wrong.push(format!("{written} ({answer})\n   got:  {got}\n   want: {want}"));
            }
        }
    }

    // Windows' limit on a path's length: files whose whole path is just under, at and over it.
    let folder = join(&[&world.cache_dir, "edge"]);
    for edge in golden["edges"].as_array().unwrap() {
        let total = edge["total"].as_u64().unwrap() as usize;
        let name = format!("{}.png", "e".repeat(total - folder.len() - 1 - 4));
        write(&join(&[&folder, &name]), b"\x89PNG\r\n\x1a\n", None);
        asked += 1;
        let got = match handle_game_asset_protocol_with(&world.cache_dir, &format!("game-asset://cache/edge/{name}"), &platform) {
            Answer::Response(r) => r.status as u64,
            Answer::Failed(_) => 0,
        };
        if Some(got) != edge["status"].as_u64() {
            wrong.push(format!("a path of {total} characters: got {got}, want {}", edge["status"]));
        }
    }

    println!("{asked} answers compared, {not_asked} addresses never reached the handler, {skipped} skipped (this run's folder is not written plainly in an address)");
    assert!(wrong.is_empty(), "{} of {asked} answers differ:\n{}", wrong.len(), wrong[..wrong.len().min(40)].join("\n"));
    assert!(asked > 1000, "{asked}");
}

/// Whether a case's answer depends on which drives the folders are on, in a way that differs
/// between the script's run (scratch folder on one drive, current folder on another, neither on
/// C:) and this one: an address whose path names a drive and no folder on it ("C:x", "<drive>x")
/// resolves inside the root when that is on the same drive.
fn drives_differ(world: &World, root: &str, url: &str) -> bool {
    let literal_c = {
        let mut plain = url.to_lowercase();
        for name in ["<tmp>", "<tmp/>", "<tmp%2f>", "<tmp%5c>", "<cwd>", "<drive>"] {
            plain = plain.replace(name, "");
        }
        plain.contains("c:") || plain.contains("c%3a")
    };
    let via_drive = url.contains("<drive>");
    let bytes = root.as_bytes();
    if root.starts_with("<tmp") || root.starts_with("<TMP") {
        literal_c && world.drive == "C:"
    } else if bytes.len() >= 2 && bytes[1] == b':' {
        let of_root = root[..2].to_uppercase();
        (via_drive && world.drive != of_root)
            || (literal_c && of_root == "C:")
            // A root that is a drive and nothing else is that drive's current folder.
            || (root.len() == 2 && (world.cwd_drive == of_root || std::env::var(format!("={of_root}")).is_ok()))
    } else {
        (via_drive && world.cwd_drive == world.drive) || (literal_c && world.cwd_drive == "C:")
    }
}

#[test]
fn every_address_resolves_as_resolve_scheme_path_does() {
    let golden = golden("protocol");
    let world = World::new(&golden);
    let mut wrong = Vec::new();
    let (mut compared, mut skipped) = (0, 0);
    for case in golden["resolve"].as_array().unwrap() {
        let (root, url, host) = (case["root"].as_str().unwrap(), case["url"].as_str().unwrap(), case["host"].as_str().unwrap());
        let want = match (case.get("thrown"), case.get("file")) {
            (Some(thrown), _) => format!("throws {}", thrown.as_str().unwrap()),
            (None, Some(Value::String(file))) => format!("file {}", world.fill(file)),
            (None, _) => "null".to_string(),
        };
        let got = match resolve_scheme_path(&world.fill(root), &world.fill(url), host) {
            Ok(Some(file)) => format!("file {file}"),
            Ok(None) => "null".to_string(),
            Err(err) => format!("throws {}: {}", err.name, err.message),
        };
        if got == want {
            compared += 1;
        } else if drives_differ(&world, root, url) {
            skipped += 1;
        } else {
            wrong.push(format!("{root} | {url} | {host}\n   got:  {got}\n   want: {want}"));
        }
    }
    println!("{compared} cases the same, {skipped} skipped (they depend on the drives the folders are on)");
    assert!(wrong.is_empty(), "{} cases differ:\n{}", wrong.len(), wrong[..wrong.len().min(40)].join("\n"));
    assert!(compared > 1900, "{compared}");
}

/// The types Windows has for file endings, as read here and as recorded (`reg query`). They are a
/// PC's own: run it on the PC the golden file was recorded on (`-- --ignored`).
#[test]
#[ignore]
fn the_systems_types_are_read_as_the_script_read_them() {
    let golden = golden("protocol");
    let types = golden["platformTypes"].as_object().unwrap();
    for (ending, mime) in types {
        assert_eq!(platform_mime_type(ending).as_deref(), mime.as_str(), "{ending}");
        assert_eq!(platform_mime_type(&ending.to_uppercase()).as_deref(), mime.as_str(), "{ending}");
    }
    // Every ending of the folder's files was asked for: the others have no type here.
    for file in golden["files"].as_array().unwrap() {
        let name = file["rel"].as_str().unwrap().rsplit('/').next().unwrap();
        if let Some((_, ending)) = name.rsplit_once('.') {
            if !types.contains_key(&ending.to_lowercase()) && !ending.is_empty() {
                assert_eq!(platform_mime_type(ending), None, "{ending}");
            }
        }
    }
    assert_eq!(platform_mime_type(""), None);
    assert_eq!(platform_mime_type("png::$DATA"), None);
    assert_eq!(platform_mime_type("no\\such ending"), None);
}
