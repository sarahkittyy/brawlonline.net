//! The catalog of built-in games (docs/design/play-anything.md): one JSON file on
//! a web host, read by the launcher at every start, so a game or a release is added without a
//! launcher release. Everything in it is checked here: a catalog is data from the network, and a
//! game it names is files written to the player's disk.

use crate::error::{GamesError, GamesResult};
use crate::types::{
    Art, CardCodeset, CatalogCard, CatalogGame, CatalogHome, CatalogIcon, CatalogTraining, CatalogLauncher, CatalogRelease, CatalogSave,
    CatalogSource, ReleaseCard, ReleaseLauncher, SaveFile, StoreFile, StoreFileSha,
};
use ppo_common::js;
use ppo_settings::js_json;
use ppo_settings::js_value::{JsObject, JsValue};
use std::collections::HashSet;

/// The catalog's shape this launcher reads; a catalog with a newer one is read for what is the same.
pub const CATALOG_FORMAT: u32 = 1;
/// The newest `ahead` block this launcher reads (docs/design/mod-releases.md section 8).
pub const CATALOG_AHEAD_LEVEL: f64 = 3.0;
const MAX_AHEAD: usize = 8;
const MAX_GAMES: usize = 200;
const MAX_CARD_BYTES: f64 = 64.0 * 1024.0 * 1024.0 * 1024.0;
const MAX_LAUNCHER_BYTES: f64 = 64.0 * 1024.0 * 1024.0;
const MAX_PARTS: usize = 256;
const MAX_ICONS: usize = 500;
const MAX_SOURCES: usize = 8;
const MAX_ARCHIVE_BYTES: f64 = 128.0 * 1024.0 * 1024.0 * 1024.0;
const MAX_RELEASES: usize = 64;
const MAX_LIST_BYTES: f64 = 256.0 * 1024.0 * 1024.0;
/// A Wii game's save is at most 16 MiB of NAND; a catalog's is never near these.
const MAX_SAVE_FILES: usize = 64;
const MAX_SAVE_BYTES: f64 = 64.0 * 1024.0 * 1024.0;

/// The names the launcher shows for catalog games whose catalog name is not the one players see.
/// vBrawl is Brawl's own gameplay set up for netplay, so the launcher and the game call it Brawl
/// (board card, 2026-12-09); the catalog, and so older launchers, still say "vBrawl". REX
/// Raturdays TE is R+ since its 2026-12-10 release: an install recorded under the old name, and the
/// catalog's older entry, read R+ too.
const SHOWN_NAMES: [(&str, &str); 2] = [("vbrawl", "Brawl"), ("rex-raturdays-te", "R+")];

/// The name the launcher shows for catalog game `id`, the catalog (or an installed record) calling it `name`.
pub fn catalog_game_name(id: &str, name: &str) -> String {
    SHOWN_NAMES.iter().find(|(known, _)| *known == id).map_or_else(|| name.to_owned(), |(_, shown)| (*shown).to_owned())
}

fn obj(v: Option<&JsValue>) -> Option<&JsObject> {
    match v {
        Some(JsValue::Object(o)) => Some(o),
        _ => None,
    }
}

fn arr(v: Option<&JsValue>) -> Option<&Vec<JsValue>> {
    match v {
        Some(JsValue::Array(a)) => Some(a),
        _ => None,
    }
}

/// `text(v, max)`: a string that is not blank, at most `max` UTF-16 units long, trimmed.
fn text(v: Option<&JsValue>, max: usize) -> Option<String> {
    match v {
        Some(JsValue::String(s)) if !js::trim(s).is_empty() && js::length(s) <= max => Some(js::trim(s).to_owned()),
        _ => None,
    }
}

/// `count(v, max)`: a safe integer from 0 to `max`.
fn count(v: Option<&JsValue>, max: f64) -> Option<u64> {
    match v {
        Some(JsValue::Number(n)) if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 && *n >= 0.0 && *n <= max => Some(*n as u64),
        _ => None,
    }
}

/// `hex(v, digits)`: lowercase hex of exactly `digits`.
fn hex(v: Option<&JsValue>, digits: usize) -> Option<String> {
    match v {
        Some(JsValue::String(s)) if s.len() == digits && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) => Some(s.clone()),
        _ => None,
    }
}

fn get<'a>(o: &'a JsObject, key: &str) -> Option<&'a JsValue> {
    o.get(key)
}

/// `new URL(raw, base).toString()`, or None where it throws.
pub(crate) fn resolve_url(raw: &str, base: &str) -> Option<String> {
    let base = url::Url::parse(base).ok()?;
    base.join(raw).ok().map(|u| u.to_string())
}

/// A file's address: the catalog's `file` (beside the catalog) or `url`, http(s) only.
fn file_url(entry: &JsObject, base: &str) -> Option<String> {
    let raw = text(get(entry, "url"), 2000).or_else(|| text(get(entry, "file"), 500))?;
    let url = resolve_url(&raw, base)?;
    (url.starts_with("https:") || url.starts_with("http:")).then_some(url)
}

/// A game's official downloads this launcher can read (`sources`).
fn parse_sources(v: Option<&JsValue>) -> Vec<CatalogSource> {
    let Some(list) = arr(v) else {
        return Vec::new();
    };
    let mut sources = Vec::new();
    for entry in list.iter().take(MAX_SOURCES) {
        let Some(entry) = obj(Some(entry)) else {
            continue;
        };
        let kind = match get(entry, "kind") {
            Some(JsValue::String(k)) if k == "zip" || k == "card" => k.clone(),
            _ => continue,
        };
        let mut only_url = JsObject::new();
        if let Some(u) = get(entry, "url") {
            only_url.set("url", u.clone());
        }
        let url = file_url(&only_url, "https://invalid/");
        let bytes = count(get(entry, "bytes"), MAX_ARCHIVE_BYTES);
        if kind == "card" {
            // The card as a plain file: its size is checked against the game's card where the game is read.
            if let (Some(url), Some(bytes)) = (url, bytes.filter(|b| *b != 0)) {
                sources.push(CatalogSource::Card { url, bytes, download_bytes: bytes });
            }
            continue;
        }
        let launcher_entry = text(get(entry, "launcher"), 500);
        let card_entry = text(get(entry, "card"), 500);
        let download_bytes = count(get(entry, "downloadBytes"), MAX_ARCHIVE_BYTES);
        if let (Some(url), Some(bytes), Some(launcher_entry), Some(card_entry), Some(download_bytes)) = (url, bytes, launcher_entry, card_entry, download_bytes) {
            sources.push(CatalogSource::Zip { url, bytes, launcher_entry, card_entry, download_bytes });
        }
    }
    sources
}

/// A save's file name: a file of the title's `data` folder, never a path (`/^[a-z0-9][a-z0-9._-]{0,63}$/`).
fn is_save_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 64
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b[1..].iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'))
}

/// A game's save (`save`), or None when it is out of bounds or has no banner (the game is kept, without it).
fn parse_save(v: &JsValue, base: &str) -> Option<CatalogSave> {
    let v = obj(Some(v))?;
    let list = arr(get(v, "files"))?;
    if list.is_empty() || list.len() > MAX_SAVE_FILES {
        return None;
    }
    let url = file_url(v, base);
    let bytes = count(get(v, "bytes"), MAX_SAVE_BYTES);
    let sha256 = hex(get(v, "sha256"), 64);
    let mut files: Vec<SaveFile> = Vec::new();
    let mut total = 0u64;
    for f in list {
        let f = obj(Some(f));
        let name = f.and_then(|f| text(get(f, "name"), 64));
        let size = f.and_then(|f| count(get(f, "bytes"), MAX_SAVE_BYTES));
        let (Some(name), Some(size)) = (name, size) else {
            return None;
        };
        if !is_save_name(&name) || files.iter().any(|g| g.name == name) {
            return None;
        }
        total += size;
        files.push(SaveFile { name, bytes: size });
    }
    // Brawl takes a save without its banner for a broken one, and deletes it.
    let (Some(url), Some(bytes), Some(sha256)) = (url, bytes.filter(|b| *b != 0), sha256) else {
        return None;
    };
    if total as f64 > MAX_SAVE_BYTES || !files.iter().any(|f| f.name == "banner.bin") {
        return None;
    }
    Some(CatalogSave { url, bytes, sha256, files })
}

/// A card-only game's codes on its card (`cardCodes`: paths in the card), or None.
fn parse_card_codes(v: Option<&JsValue>) -> Option<CardCodeset> {
    let v = obj(v)?;
    let in_card = |p: &Option<String>| p.as_deref().is_some_and(|p| p.starts_with('/') && !p.split('/').any(|part| part == ".."));
    let gct = text(get(v, "gct"), 200);
    let config_given = !matches!(get(v, "config"), None | Some(JsValue::Undefined) | Some(JsValue::Null));
    let config = if config_given { text(get(v, "config"), 200) } else { None };
    if !in_card(&gct) || (config_given && !in_card(&config)) {
        return None;
    }
    Some(CardCodeset { gct: gct.unwrap(), config })
}

struct Listed {
    files: StoreFileSha,
    packs: Option<Vec<StoreFile>>,
    download: Option<u64>,
}

/// A card's list of files (`card.files`) and its packs (`card.packs`), or None when it has none or
/// they are out of bounds. `packs` absent: the store does not serve the pieces.
fn parse_files(card: &JsObject, base: &str) -> Option<Listed> {
    let files = obj(get(card, "files"))?;
    let url = file_url(files, base);
    let bytes = count(get(files, "bytes"), MAX_LIST_BYTES);
    let sha256 = hex(get(files, "sha256"), 64);
    let (Some(url), Some(bytes), Some(sha256)) = (url, bytes.filter(|b| *b != 0), sha256) else {
        return None;
    };
    let files = StoreFileSha { url, bytes, sha256 };
    if matches!(get(card, "packs"), None | Some(JsValue::Undefined)) {
        return Some(Listed { files, packs: None, download: None });
    }
    let list = arr(get(card, "packs"))?;
    if list.len() > MAX_PARTS {
        return None;
    }
    let mut packs = Vec::new();
    for pack in list {
        let pack = obj(Some(pack));
        let pack_url = pack.and_then(|p| file_url(p, base));
        let pack_bytes = pack.and_then(|p| count(get(p, "bytes"), MAX_CARD_BYTES));
        let (Some(url), Some(bytes)) = (pack_url, pack_bytes) else {
            return None;
        };
        packs.push(StoreFile { url, bytes });
    }
    let download = count(get(card, "download"), MAX_CARD_BYTES);
    Some(Listed { files, packs: Some(packs), download })
}

/// `/[\\/:*?"<>|]/.test(name) || !/\.(elf|dol)$/i.test(name)`: not a launcher file's name.
fn bad_launcher_name(name: &str) -> bool {
    if name.chars().any(|c| matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    !(lower.ends_with(".elf") || lower.ends_with(".dol"))
}

/// A game's older releases (`releases`, newest first): one out of bounds is left out, the others stay.
fn parse_releases(v: Option<&JsValue>, base: &str, current: &str) -> Vec<CatalogRelease> {
    let Some(list) = arr(v) else {
        return Vec::new();
    };
    let mut releases: Vec<CatalogRelease> = Vec::new();
    for entry in list.iter().take(MAX_RELEASES) {
        let Some(entry) = obj(Some(entry)) else {
            continue;
        };
        let Some(card) = obj(get(entry, "card")) else {
            continue;
        };
        let release = text(get(entry, "release"), 60);
        let card_bytes = count(get(card, "bytes"), MAX_CARD_BYTES);
        let listed = parse_files(card, base);
        let root = hex(get(card, "root"), 64);
        let Some(release) = release else { continue };
        if release == current || releases.iter().any(|r| r.release == release) {
            continue;
        }
        let Some(card_bytes) = card_bytes.filter(|b| *b != 0) else { continue };
        let Some(listed) = listed else { continue };
        let Some(packs) = listed.packs else { continue };
        let mut launcher = None;
        let mut card_codes = None;
        if let Some(l) = obj(get(entry, "launcher")) {
            let name = text(get(l, "name"), 120);
            let url = file_url(l, base);
            let bytes = count(get(l, "bytes"), MAX_LAUNCHER_BYTES);
            let sha256 = hex(get(l, "sha256"), 64);
            let (Some(name), Some(url), Some(bytes), Some(sha256)) = (name, url, bytes, sha256) else {
                continue;
            };
            if bad_launcher_name(&name) {
                continue;
            }
            launcher = Some(ReleaseLauncher { name, url, bytes, sha256 });
        } else {
            card_codes = parse_card_codes(get(entry, "cardCodes"));
            if card_codes.is_none() {
                continue;
            }
        }
        let download = listed.download.unwrap_or_else(|| packs.iter().map(|p| p.bytes).sum());
        releases.push(CatalogRelease {
            release,
            launcher,
            card_codes,
            card: ReleaseCard { bytes: card_bytes, root, files: listed.files, packs, download },
        });
    }
    releases
}

/// `/^[a-z0-9][a-z0-9-]*$/`: a game's id, which names a folder on the player's disk.
pub(crate) fn is_game_id(id: &str) -> bool {
    let b = id.as_bytes();
    !b.is_empty() && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit()) && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// One game of the catalog, or None when a part of it is missing or out of bounds (the game is left
/// out). A game without a launcher is a mod that is only an SD card (docs/design/sd-only-mods.md):
/// its codes from its card, our store's pack its only download.
fn parse_game(v: &JsValue, base: &str) -> Option<CatalogGame> {
    let v = obj(Some(v))?;
    let card = obj(get(v, "card"))?;
    obj(get(card, "index"))?;
    if matches!(get(v, "launcher"), None | Some(JsValue::Undefined)) {
        let card_codes = parse_card_codes(get(v, "cardCodes"))?;
        // `{ ...v, launcher: CARD_ONLY, sources: undefined }`
        let mut with = v.clone();
        let mut card_only = JsObject::new();
        card_only.set("name", JsValue::String("card-only.dol".into()));
        card_only.set("bytes", JsValue::Number(0.0));
        card_only.set("sha256", JsValue::String("0".repeat(64)));
        card_only.set("file", JsValue::String("card-only.dol".into()));
        with.set("launcher", JsValue::Object(card_only));
        with.set("sources", JsValue::Undefined);
        let mut game = parse_game(&JsValue::Object(with), base)?;
        if game.card.parts.is_empty() && game.card.packs.as_ref().is_none_or(|p| p.is_empty()) {
            return None;
        }
        game.launcher = None;
        game.card_codes = Some(card_codes);
        return Some(game);
    }
    let launcher = obj(get(v, "launcher"))?;
    let id = text(get(v, "id"), 40);
    let name = text(get(v, "name"), 80);
    let release = text(get(v, "release"), 60);
    let disc = text(get(v, "disc"), 6);
    let launcher_name = text(get(launcher, "name"), 120);
    let is_undefined = |o: &JsObject, key: &str| matches!(get(o, key), None | Some(JsValue::Undefined));
    // Our store's copy: absent when the store does not serve the game.
    let store_named = !(is_undefined(launcher, "file") && is_undefined(launcher, "url"));
    let launcher_url = if store_named { file_url(launcher, base) } else { None };
    let launcher_bytes = count(get(launcher, "bytes"), MAX_LAUNCHER_BYTES);
    let launcher_sha = hex(get(launcher, "sha256"), 64);
    let card_bytes = count(get(card, "bytes"), MAX_CARD_BYTES);
    // A card's own file is that card (its size), and its launcher file is our store's.
    let sources: Vec<CatalogSource> = parse_sources(get(v, "sources"))
        .into_iter()
        .filter(|s| !s.is_card() || (Some(s.bytes()) == card_bytes && launcher_url.is_some()))
        .collect();
    let packed_bytes = if is_undefined(card, "packedBytes") { Some(0) } else { count(get(card, "packedBytes"), MAX_CARD_BYTES) };
    let index = obj(get(card, "index"))?;
    let index_url = file_url(index, base);
    let index_bytes = count(get(index, "bytes"), 64.0 * 1024.0 * 1024.0);
    let index_sha = hex(get(index, "sha256"), 64);
    let undefined_parts = JsValue::Array(Vec::new());
    let store_parts = if is_undefined(card, "parts") { &undefined_parts } else { get(card, "parts")? };
    let id = id.filter(|id| is_game_id(id))?;
    let name = name?;
    let release = release?;
    let disc = disc.filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))?;
    let launcher_name = launcher_name.filter(|n| !bad_launcher_name(n))?;
    if launcher_url.is_none() && store_named {
        return None;
    }
    let launcher_bytes = launcher_bytes?;
    let launcher_sha = launcher_sha?;
    let card_bytes = card_bytes.filter(|b| *b != 0)?;
    let packed_bytes = packed_bytes?;
    let index_url = index_url?;
    let index_bytes = index_bytes?;
    let index_sha = index_sha?;
    let JsValue::Array(store_parts) = store_parts else {
        return None;
    };
    if store_parts.len() > MAX_PARTS {
        return None;
    }
    let mut parts: Vec<StoreFile> = Vec::new();
    for part in store_parts {
        let part = obj(Some(part));
        let url = part.and_then(|p| file_url(p, base));
        let bytes = part.and_then(|p| count(get(p, "bytes"), MAX_CARD_BYTES));
        let (Some(url), Some(bytes)) = (url, bytes) else {
            return None;
        };
        parts.push(StoreFile { url, bytes });
    }
    if parts.iter().map(|p| p.bytes as f64).sum::<f64>() != packed_bytes as f64 {
        return None;
    }
    // Its card as its files: a list that is not right is left out (the game is got from its pack, as before).
    let listed = parse_files(card, base);
    let packs_len = listed.as_ref().and_then(|l| l.packs.as_ref()).map_or(0, |p| p.len());
    // Somewhere to get it from: its makers' download, or our store's launcher file and pack (both, or
    // it is half there; our launcher file alone goes with its makers' card file).
    let stored = launcher_url.is_some() && (!parts.is_empty() || packs_len > 0);
    let launcher_only = launcher_url.is_some() && parts.is_empty() && packs_len == 0;
    if (!parts.is_empty() && launcher_url.is_none()) || (launcher_only && !sources.iter().any(|s| s.is_card())) || (!stored && sources.is_empty()) {
        return None;
    }
    let art_url = obj(get(v, "art")).and_then(|a| file_url(a, base));
    let tagline = text(get(v, "tagline"), 60);
    let root = hex(get(card, "root"), 64);
    let save = if is_undefined(v, "save") { None } else { parse_save(get(v, "save").unwrap(), base) };
    let releases = parse_releases(get(v, "releases"), base, &release);
    let art = art_url.map(|url| Art { url, cover: matches!(obj(get(v, "art")).and_then(|a| get(a, "cover")), Some(JsValue::Bool(true))) });
    let (files, packs, download) = match listed {
        Some(Listed { files, packs: Some(packs), download }) => {
            let download = download.unwrap_or_else(|| packs.iter().map(|p| p.bytes).sum());
            (Some(files), Some(packs), Some(download))
        }
        Some(Listed { files, packs: None, .. }) => (Some(files), None, None),
        None => (None, None, None),
    };
    Some(CatalogGame {
        id,
        name,
        release,
        disc,
        tagline,
        art,
        launcher: Some(CatalogLauncher { name: launcher_name, bytes: launcher_bytes, sha256: launcher_sha, url: launcher_url }),
        card: CatalogCard {
            bytes: card_bytes,
            root,
            packed_bytes,
            index: StoreFileSha { url: index_url, bytes: index_bytes, sha256: index_sha },
            parts,
            files,
            packs,
            download,
        },
        sources: (!sources.is_empty()).then_some(sources),
        save,
        releases: (!releases.is_empty()).then_some(releases),
        card_codes: None,
    })
}

/// The catalog's pictures for mods players add themselves (`icons`). None from a catalog without
/// them, or one that cannot be read: pictures are never worth an error.
pub fn parse_catalog_icons(json: &str, base: &str) -> Vec<CatalogIcon> {
    let Ok(value) = js_json::parse(json) else {
        return Vec::new();
    };
    let Some(list) = obj(Some(&value)).and_then(|v| arr(get(v, "icons"))) else {
        return Vec::new();
    };
    let mut icons = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for entry in list.iter().take(MAX_ICONS) {
        let Some(entry) = obj(Some(entry)) else {
            continue;
        };
        let card = hex(get(entry, "card"), 64);
        let launcher = hex(get(entry, "launcher"), 64);
        let url = file_url(entry, base);
        let key = match (&card, &launcher) {
            (Some(card), _) => Some(format!("card:{card}")),
            (None, Some(launcher)) => Some(format!("launcher:{launcher}")),
            _ => None,
        };
        if let (Some(key), Some(url)) = (key, url) {
            if seen.insert(key) {
                let cover = matches!(get(entry, "cover"), Some(JsValue::Bool(true)));
                let (card, launcher) = if card.is_some() { (card, None) } else { (None, launcher) };
                icons.push(CatalogIcon { card, launcher, art: Art { url, cover } });
            }
        }
    }
    icons
}

const MAX_HOME: usize = 64;

/// A catalog game's id as the catalog writes it (and "pplus", Project+, in `home`):
/// `/^[a-z0-9][a-z0-9._-]{0,63}$/`.
fn is_home_id(id: &str) -> bool {
    is_save_name(id)
}

/// Home's chips (`home`), or None when the catalog has none or it can't be read: the launcher's
/// own list then. An id twice, or not an id, is left out; one in both lists is featured.
pub fn parse_catalog_home(json: &str) -> Option<CatalogHome> {
    let value = js_json::parse(json).ok()?;
    let home = obj(obj(Some(&value)).and_then(|v| get(v, "home")))?;
    let featured = arr(get(home, "featured"))?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut ids = |v: Option<&Vec<JsValue>>| -> Vec<String> {
        let mut out = Vec::new();
        for id in v.map(|v| v.iter().take(MAX_HOME).collect::<Vec<_>>()).unwrap_or_default() {
            if let JsValue::String(id) = id {
                if is_home_id(id) && seen.insert(id.clone()) {
                    out.push(id.clone());
                }
            }
        }
        out
    };
    let featured = ids(Some(featured));
    let more = ids(arr(get(home, "more")));
    Some(CatalogHome { featured, more })
}

const MAX_TRAINING_BYTES: f64 = 64.0 * 1024.0 * 1024.0;

/// The training pack's pinned build (`training`: `version`, `file` or `url`, `size`, `sha256`), or None
/// when the catalog has none or it can't be read: the launcher's own pin then. http or https, as the games'
/// files (the download must match its sha256); a local store (staging, tests) is http.
pub fn parse_catalog_training(json: &str, base: &str) -> Option<CatalogTraining> {
    let value = js_json::parse(json).ok()?;
    let t = obj(obj(Some(&value)).and_then(|v| get(v, "training")))?;
    let version = text(get(t, "version"), 40).filter(|v| v.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b)))?;
    let url = file_url(t, base)?;
    let size = count(get(t, "size"), MAX_TRAINING_BYTES).filter(|s| *s > 0)?;
    let sha256 = hex(get(t, "sha256"), 64)?;
    Some(CatalogTraining { version, url, size, sha256 })
}

/// The games of a catalog file read from `base` (its own address). Throws when it is no catalog at all.
pub fn parse_catalog(json: &str, base: &str) -> GamesResult<Vec<CatalogGame>> {
    parse_catalog_at(json, base, CATALOG_AHEAD_LEVEL)
}

/// [`parse_catalog`] as a launcher reading the `ahead` blocks up to `ahead_level` reads it (the golden test's
/// recorded answers are a level 2 launcher's).
pub fn parse_catalog_at(json: &str, base: &str, ahead_level: f64) -> GamesResult<Vec<CatalogGame>> {
    let unreadable = || GamesError::error("The list of games could not be read.");
    let value = js_json::parse(json).map_err(|_| unreadable())?;
    let Some(value) = obj(Some(&value)) else {
        return Err(unreadable());
    };
    if !matches!(get(value, "format"), Some(JsValue::Number(_))) {
        return Err(unreadable());
    }
    let Some(games) = arr(get(value, "games")) else {
        return Err(unreadable());
    };
    // The `ahead` blocks of this launcher's level and below, the highest first, then `games`: a
    // game's first entry that can be read is its entry. It keeps the place of the game's entry in
    // `games` (the list's order is `games`'); a game only `ahead` has comes after them.
    let mut blocks: Vec<(u64, &Vec<JsValue>)> = Vec::new();
    if let Some(ahead) = arr(get(value, "ahead")) {
        for block in ahead.iter().take(MAX_AHEAD) {
            let Some(block) = obj(Some(block)) else { continue };
            let level = count(get(block, "level"), 1_000_000.0);
            if let (Some(level), Some(list)) = (level, arr(get(block, "games"))) {
                if level as f64 <= ahead_level {
                    blocks.push((level, list));
                }
            }
        }
    }
    // (stable, highest level first)
    blocks.sort_by(|a, b| b.0.cmp(&a.0));
    let mut first: Vec<CatalogGame> = Vec::new();
    let entries = blocks.iter().flat_map(|(_, list)| list.iter()).chain(games.iter()).take(MAX_GAMES);
    for entry in entries {
        if let Some(game) = parse_game(entry, base) {
            if !first.iter().any(|g| g.id == game.id) {
                let name = catalog_game_name(&game.id, &game.name);
                first.push(CatalogGame { name, ..game });
            }
        }
    }
    let mut order: Vec<String> = Vec::new();
    for entry in games {
        if let Some(JsValue::String(id)) = obj(Some(entry)).and_then(|e| get(e, "id")) {
            if !order.contains(id) {
                order.push(id.clone());
            }
        }
    }
    for game in &first {
        if !order.contains(&game.id) {
            order.push(game.id.clone());
        }
    }
    Ok(order.iter().filter_map(|id| first.iter().find(|g| &g.id == id).cloned()).collect())
}
