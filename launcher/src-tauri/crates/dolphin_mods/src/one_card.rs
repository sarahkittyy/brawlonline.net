//! One SD card per downloaded game (install/sd_card_in_place.ts). Launchers before it played a mod online on a copy
//! of its card with our plugin (`<netplay>/pponline-sd-<id>/sd.raw`) and never deleted one. Once, at the start of a
//! launcher with one card per game, each copy goes: one made from a downloaded game's card as it is now takes that
//! card's place, the card's own files it has ours in place of kept beside it; every other copy is deleted.
//!
//! The port of `mods/one_card.ts`. The JSON files are read as `JSON.parse` reads them (`JsValue`), and the values the
//! original passes along untyped (a manifest's written files, an installed.json's launcher path) stay `JsValue`s.
//! What the original throws on a damaged file (a TypeError, Node's ERR_INVALID_ARG_TYPE) is an `Err` with its text.

use ppo_common::js::number_to_string;
use ppo_common::js_value::{JsObject, JsValue};
use ppo_common::node_error::NodeError;
use ppo_common::node_path::{basename, dirname, is_absolute, join, relative, resolve};
use ppo_dolphin_install::sd_card::{PATCHED_SD_IMAGE_NAME, PATCHED_SD_MANIFEST_NAME};
use serde_json::{json, Map, Value};

use crate::save_import::blocking;

/// The folder name prefix of a mod's card copy (P+'s own copy is `pponline-sd` alone, not one of these).
pub const MOD_CARD_COPY_PREFIX: &str = "pponline-sd-";

const INSTALLED_NAME: &str = "installed.json";

/// A file of ours a copy has (`{ sdPath, sha256 }`, as the manifest has them: `Undefined` when absent).
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenFile {
    pub sd_path: JsValue,
    pub sha256: JsValue,
}

/// A game whose files were the player's own copy: its folder and the player's launcher file (`null` when none).
#[derive(Debug, Clone, PartialEq)]
pub struct OwnGame {
    pub game_dir: String,
    pub launcher_path: JsValue,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardCopyTakes {
    pub card: String,
    pub original: String,
    pub written: Vec<WrittenFile>,
    pub own: Option<OwnGame>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CardCopy {
    /// The copy's folder.
    pub dir: String,
    /// Its card (`<dir>/sd.raw`).
    pub image: String,
    /// The downloaded game's card it takes the place of; `None`: the copy is deleted (`why`).
    pub takes: Option<CardCopyTakes>,
    pub why: String,
}

fn put(map: &mut Map<String, Value>, key: &str, value: &JsValue) {
    if !value.is_undefined() {
        map.insert(key.to_owned(), value.to_wire());
    }
}

impl CardCopy {
    /// The copy as the original's object, keys in its order, absent values left out.
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("dir".into(), json!(self.dir));
        out.insert("image".into(), json!(self.image));
        if let Some(t) = &self.takes {
            let written: Vec<Value> = t
                .written
                .iter()
                .map(|w| {
                    let mut m = Map::new();
                    put(&mut m, "sdPath", &w.sd_path);
                    put(&mut m, "sha256", &w.sha256);
                    Value::Object(m)
                })
                .collect();
            let mut takes = Map::new();
            takes.insert("card".into(), json!(t.card));
            takes.insert("original".into(), json!(t.original));
            takes.insert("written".into(), Value::Array(written));
            if let Some(own) = &t.own {
                let mut o = Map::new();
                o.insert("gameDir".into(), json!(own.game_dir));
                put(&mut o, "launcherPath", &own.launcher_path);
                takes.insert("own".into(), Value::Object(o));
            }
            out.insert("takes".into(), Value::Object(takes));
        }
        out.insert("why".into(), json!(self.why));
        Value::Object(out)
    }
}

/// `value[key]` (`undefined` for a missing key or a value that is not an object).
fn prop<'a>(value: &'a JsValue, key: &str) -> &'a JsValue {
    const UNDEFINED: &JsValue = &JsValue::Undefined;
    value.get(key).unwrap_or(UNDEFINED)
}

/// Node's ERR_INVALID_ARG_TYPE "Received ..." part for a value that is not a string.
fn received(value: &JsValue) -> String {
    match value {
        JsValue::Undefined => "Received undefined".into(),
        JsValue::Null => "Received null".into(),
        JsValue::Bool(b) => format!("Received type boolean ({b})"),
        JsValue::Number(n) => {
            let text = if *n == 0.0 && n.is_sign_negative() { "-0".to_owned() } else { number_to_string(*n) };
            format!("Received type number ({text})")
        }
        JsValue::Array(_) => "Received an instance of Array".into(),
        _ => "Received an instance of Object".into(),
    }
}

fn invalid_arg(name: &str, expected: &str, value: &JsValue) -> NodeError {
    NodeError::with_code("ERR_INVALID_ARG_TYPE", format!("The \"{name}\" argument must be of type {expected}. {}", received(value)))
}

fn inside(root: &str, file: &str) -> bool {
    let rel = relative(&resolve(&[root]), &resolve(&[file]));
    !rel.is_empty() && !rel.starts_with("..") && !is_absolute(&rel)
}

/// `JSON.parse(await readFile(file, "utf8"))`, or `None` when it cannot be read or parsed.
fn read_json(file: &str) -> Option<JsValue> {
    let bytes = std::fs::read(file).ok()?;
    ppo_common::js_json::parse(&String::from_utf8_lossy(&bytes)).ok()
}

/// The names of the folders in `dir` (`readdir` with file types, `isDirectory()`), or `None` when it cannot be read.
fn folder_names(dir: &str) -> Option<Vec<String>> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    // fs.readdir's order (by the names' bytes on macOS and Linux).
    ppo_common::node_fs::sort_as_readdir(&mut names, |name| name);
    Some(names)
}

/// The downloaded game whose files were the player's own copy at `card` (`own.sdPath` in its installed.json).
fn own_game_of(games_dir: &str, card: &str) -> Result<Option<OwnGame>, NodeError> {
    let Some(ids) = folder_names(games_dir) else { return Ok(None) };
    for id in ids {
        let game_dir = join(&[games_dir, &id]);
        let record = read_json(&join(&[&game_dir, INSTALLED_NAME])).unwrap_or(JsValue::Undefined);
        let own = prop(&record, "own");
        let sd_path = prop(own, "sdPath");
        if sd_path.truthy() {
            let JsValue::String(sd) = sd_path else { return Err(invalid_arg("paths[0]", "string", sd_path)) };
            if resolve(&[sd]) == resolve(&[card]) {
                let launcher_path = match prop(own, "launcherPath") {
                    JsValue::Undefined | JsValue::Null => JsValue::Null,
                    other => other.clone(),
                };
                return Ok(Some(OwnGame { game_dir, launcher_path }));
            }
        }
    }
    Ok(None)
}

/// The mod card copies in `netplay_dir` and what becomes of each (only read).
pub async fn plan_card_copies(netplay_dir: &str, games_dir: &str) -> Result<Vec<CardCopy>, NodeError> {
    let (n, g) = (netplay_dir.to_owned(), games_dir.to_owned());
    blocking(move || plan_card_copies_sync(&n, &g)).await
}

pub fn plan_card_copies_sync(netplay_dir: &str, games_dir: &str) -> Result<Vec<CardCopy>, NodeError> {
    let Ok(entries) = std::fs::read_dir(netplay_dir) else { return Ok(Vec::new()) };
    let mut entries: Vec<(String, std::fs::DirEntry)> =
        entries.filter_map(Result::ok).map(|e| (e.file_name().to_string_lossy().into_owned(), e)).collect();
    // fs.readdir's order (by the names' bytes on macOS and Linux).
    ppo_common::node_fs::sort_as_readdir(&mut entries, |(name, _)| name);
    let mut out = Vec::new();
    for (name, entry) in entries {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) || !name.starts_with(MOD_CARD_COPY_PREFIX) {
            continue;
        }
        let dir = join(&[netplay_dir, &name]);
        let image = join(&[&dir, PATCHED_SD_IMAGE_NAME]);
        let gone = |why: String| CardCopy { dir: dir.clone(), image: image.clone(), takes: None, why };
        let manifest = read_json(&join(&[&dir, PATCHED_SD_MANIFEST_NAME])).unwrap_or(JsValue::Null);
        let source = prop(&manifest, "source");
        let plugin = prop(&manifest, "plugin");
        let source_path = match prop(source, "path") {
            JsValue::String(p) if manifest.truthy() && matches!(prop(&manifest, "version"), JsValue::Number(v) if *v == 1.0) && plugin.truthy() => p.clone(),
            _ => {
                out.push(gone("no finished copy".into()));
                continue;
            }
        };
        let src = std::fs::metadata(&source_path).ok();
        let copy = std::fs::metadata(&image).ok();
        let Some(src) = src else {
            out.push(gone(format!("its card {source_path} is gone")));
            continue;
        };
        let same_number = |v: &JsValue, n: f64| matches!(v, JsValue::Number(x) if *x == n);
        let src_size = src.len() as f64;
        if !same_number(prop(source, "size"), src_size)
            || !same_number(prop(source, "mtimeMs"), ppo_common::node_fs::mtime_ms(&src))
            || prop(&manifest, "variant").truthy()
        {
            out.push(gone(format!("its card {source_path} changed since (another release)")));
            continue;
        }
        if copy.is_none_or(|c| c.len() as f64 != src_size) {
            out.push(gone("the copy is not whole".into()));
            continue;
        }
        let mut written = vec![WrittenFile { sd_path: prop(plugin, "sdPath").clone(), sha256: prop(plugin, "sha256").clone() }];
        match prop(&manifest, "files") {
            JsValue::Undefined | JsValue::Null => {}
            JsValue::Array(files) => {
                for f in files {
                    if f.is_nullish() {
                        let what = if matches!(f, JsValue::Null) { "null" } else { "undefined" };
                        return Err(NodeError::plain(format!("Cannot read properties of {what} (reading 'sdPath')")));
                    }
                    written.push(WrittenFile { sd_path: prop(f, "sdPath").clone(), sha256: prop(f, "sha256").clone() });
                }
            }
            _ => return Err(NodeError::plain(NOT_A_FUNCTION)),
        }
        if inside(games_dir, &source_path) {
            out.push(CardCopy {
                dir: dir.clone(),
                image: image.clone(),
                takes: Some(CardCopyTakes { card: source_path.clone(), original: source_path.clone(), written, own: None }),
                why: format!("it is {source_path} with the online files"),
            });
            continue;
        }
        if let Some(own) = own_game_of(games_dir, &source_path)? {
            out.push(CardCopy {
                dir: dir.clone(),
                image: image.clone(),
                takes: Some(CardCopyTakes {
                    card: join(&[&own.game_dir, PATCHED_SD_IMAGE_NAME]),
                    original: source_path.clone(),
                    written,
                    own: Some(own),
                }),
                why: format!("it is the player's own {source_path} with the online files, now the downloaded game's card"),
            });
            continue;
        }
        out.push(gone(format!("its card {source_path} is one the player added, not a downloaded game")));
    }
    Ok(out)
}

/// The TypeError of `...(manifest.files ?? []).map(...)` on a `files` that is no array, as the original (run by ts-node)
/// words it.
const NOT_A_FUNCTION: &str = "(manifest.files ?? []).map is not a function or its return value is not iterable";

/// `${value}` (`String(value)`).
fn template(value: &JsValue) -> String {
    match value {
        JsValue::Undefined => "undefined".into(),
        JsValue::Null => "null".into(),
        JsValue::Bool(b) => b.to_string(),
        JsValue::Number(n) => number_to_string(*n),
        JsValue::String(s) => s.clone(),
        JsValue::Array(items) => items.iter().map(|i| if i.is_nullish() { String::new() } else { template(i) }).collect::<Vec<_>>().join(","),
        _ => "[object Object]".into(),
    }
}

/// Stands for half of a UTF-16 pair (a noncharacter no JSON file of the launcher's has).
const LONE_UNIT: char = '\u{10FFFE}';

fn write_json(file: &str, value: &JsValue) -> Result<(), NodeError> {
    let mut text = ppo_common::js_json::stringify_pretty(value, 2).unwrap_or_default();
    while let Some(at) = text.find(LONE_UNIT) {
        let digits = at + LONE_UNIT.len_utf8();
        text = format!("{}\\u{}{}", &text[..at], &text[digits..digits + 4], &text[digits + 4..]);
    }
    std::fs::write(file, text).map_err(|e| NodeError::from_io(&e, "open", file))
}

/// The downloaded games whose files were the player's own copy, none of whose copies took their place: each is
/// marked not whole, so its next download makes the launcher's own card.
pub async fn release_own_games(games_dir: &str, log: impl Fn(&str) + Send + 'static) -> Result<(), NodeError> {
    let g = games_dir.to_owned();
    blocking(move || release_own_games_sync(&g, &log)).await
}

pub fn release_own_games_sync(games_dir: &str, log: &dyn Fn(&str)) -> Result<(), NodeError> {
    let Some(ids) = folder_names(games_dir) else { return Ok(()) };
    for id in ids {
        let file = join(&[games_dir, &id, INSTALLED_NAME]);
        let record = read_json(&file).unwrap_or(JsValue::Undefined);
        if !prop(&record, "own").truthy() || !prop(&record, "complete").truthy() {
            continue;
        }
        // `{ ...record, complete: false }` (record is an object: it has `own`).
        let mut next = record.as_object().cloned().unwrap_or_default();
        next.set("complete", JsValue::Bool(false));
        write_json(&file, &JsValue::Object(next))?;
        log(&format!(
            "{id} was the player's own copy at {}: the launcher makes its own card at its next download",
            template(prop(prop(&record, "own"), "sdPath"))
        ));
    }
    Ok(())
}

/// `const { own, ...rest } = record`.
fn without_own(record: &JsValue) -> JsObject {
    let mut rest = JsObject::new();
    match record {
        JsValue::Object(o) => {
            for (k, v) in o.iter() {
                if k != "own" {
                    rest.set(k, v.clone());
                }
            }
        }
        JsValue::Array(items) => {
            for (i, v) in items.iter().enumerate() {
                rest.set(&i.to_string(), v.clone());
            }
        }
        JsValue::String(s) => {
            // Each UTF-16 unit an index. Half of a pair cannot be held in a string here: it is held as
            // LONE_UNIT and its hex digits, which `write_json` writes as JSON.stringify's `\udXXX`.
            for (i, c) in s.encode_utf16().collect::<Vec<_>>().iter().enumerate() {
                let unit = match String::from_utf16(&[*c]) {
                    Ok(text) => text,
                    Err(_) => format!("{LONE_UNIT}{c:04x}"),
                };
                rest.set(&i.to_string(), JsValue::String(unit));
            }
        }
        _ => {}
    }
    rest
}

/// After a copy took the place of a game that was the player's own copy: the player's launcher file copied in, and
/// the game is the launcher's (no `own` in installed.json).
pub async fn adopt_own_game(own: OwnGame, log: impl Fn(&str) + Send + 'static) -> Result<(), NodeError> {
    blocking(move || adopt_own_game_sync(&own, &log)).await
}

pub fn adopt_own_game_sync(own: &OwnGame, log: &dyn Fn(&str)) -> Result<(), NodeError> {
    let file = join(&[&own.game_dir, INSTALLED_NAME]);
    let Some(record) = read_json(&file).filter(JsValue::truthy) else { return Ok(()) };
    let launcher_name = prop(&record, "launcherName");
    if own.launcher_path.truthy() && launcher_name.truthy() {
        let JsValue::String(name) = launcher_name else { return Err(invalid_arg("path", "string", launcher_name)) };
        let target = join(&[&own.game_dir, "launcher", name]);
        crate::save_import::mkdir_p(&dirname(&target))?;
        let JsValue::String(src) = &own.launcher_path else {
            return Err(invalid_arg("src", "string or an instance of Buffer or URL", &own.launcher_path));
        };
        ppo_common::node_fs::copy_file_sync(std::path::Path::new(src), std::path::Path::new(&target), 0)?;
    }
    write_json(&file, &JsValue::Object(without_own(&record)))?;
    log(&format!("{}: its card is the launcher's now (it was the player's own copy)", basename(&own.game_dir)));
    Ok(())
}
