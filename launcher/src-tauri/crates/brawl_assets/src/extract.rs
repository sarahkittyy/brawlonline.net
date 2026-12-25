//! First-run extraction of the launcher theme assets from the user's own Brawl disc and Project+ SD card.
//! Writes PNGs, TrueType fonts, glyph sheets, WAV sound effects and a manifest.json into `cache_dir`. Nothing is
//! bundled.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use ppo_common::node_error::{description, NodeError};
use serde_json::{json, Map, Value};

pub use crate::catalog::Origin;
use crate::catalog::{
    font_roles, parse_stock_texture_name, stock_file, stock_texture_name, texture_roles, FontRole, SoundRole,
    TextureCandidate, TextureRole, SOUND_ROLES, STOCK_CHARACTERS,
};
use crate::font::convert::{convert_rfnt, ConvertOptions};
use crate::formats::brres::{decode_tex0, list_brres_textures, parse_brres, BrresTexture};
use crate::formats::container::{find_textures, walk, FoundTexture, NodeKind};
use crate::formats::rfnt::parse_rfnt;
use crate::items::{extract_item_icons, Icons};
use crate::js::{Error, Result};
use crate::node_path;
use crate::png::encode_png;
use crate::sounds::SoundState;
use crate::sources::{
    DiscFolderSource, DiscIsoOptions, DiscIsoSource, FileData, GameFileSource, SdSource, PPLUS_ROOT,
};
use crate::stages::extract_stage_icons;
use crate::wav::encode_wav;

/// What was extracted, as manifest.json holds it. A JSON object with its keys in the order JavaScript keeps them, so
/// that a manifest read from a cache keeps what this version does not know and is written back as it was.
///
/// Role keys (stable):
///  textures: background, backgroundTile, button, buttonSelected, panel, cursor
///  fonts:    menuFont, titleFont, smallFont
///  stocks:   character keys from catalog `STOCK_CHARACTERS` (e.g. "mario", "roy", "knuckles")
///  sounds:   chat-message, invite, match-found, room-joined (sounds/<role>.wav, 16-bit PCM)
///  items:    ITEM SWITCH bits, "0".."52" (items/<bit>.png, P+'s SD only; items.rs)
///  stages:   P+ stage ids (stages/<id>.png, the stage select's icons, P+'s SD only; stages.rs)
/// All paths are relative to the cache directory and use forward slashes.
///
/// The fields:
///  schemaVersion: 1
///  extractedAt: the time, as `Date.prototype.toISOString` writes it
///  sources: { disc, sd? }
///  textures: by role, { file, width, height, origin, archive, entry, texture, format (GX source format, e.g.
///    "IA4"), greyscale (true when every pixel is grey, R=G=B: the game tints these at runtime), slice? }
///  fonts: by role, { file (TrueType file for CSS @font-face), family, sheets (glyph sheet PNGs, white glyphs with
///    alpha), metrics (FontMetrics JSON: cell layout, baseline, per-glyph widths), origin, archive, entry,
///    glyphCount, pixelSize (source pixel height of the em square: render at multiples of this CSS px size for
///    crisp output) }
///  stocks: by character, { file, origin, name, costumes? }
///  sounds: by role, { file (16-bit PCM WAV), origin, durationMs, sound and soundId (BRSAR symbol name and sound
///    id), source (where the audio came from: the BRSAR path, or the P+ .sawnd path) }. Absent in manifests written
///    before sounds were extracted (extract_missing_sounds fills it in).
///  items: ITEM SWITCH icons by bit, { file, name }. Absent in manifests written before they were extracted
///    (extract_missing_sounds fills it in).
///  stages: stage select icons by P+ stage id, { file, name }. Absent likewise (filled in likewise).
///  missing, warnings: lists of strings
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct AssetManifest(pub Map<String, Value>);

static NULL: Value = Value::Null;

impl std::ops::Index<&str> for AssetManifest {
    type Output = Value;

    /// `manifest[key]`: `Value::Null` for a field it does not have.
    fn index(&self, key: &str) -> &Value {
        self.0.get(key).unwrap_or(&NULL)
    }
}

impl AssetManifest {
    /// `JSON.stringify(manifest, null, 2)`: the text of manifest.json.
    pub fn to_json_pretty(&self) -> String {
        let mut out = String::new();
        stringify(&Value::Object(self.0.clone()), 0, &mut out);
        out
    }

    /// The strings of `missing` (or of `warnings`).
    pub fn strings(&self, key: &str) -> Vec<&str> {
        self[key].as_array().map(|list| list.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
    }

    pub fn missing(&self) -> Vec<&str> {
        self.strings("missing")
    }

    pub fn warnings(&self) -> Vec<&str> {
        self.strings("warnings")
    }

    /// `manifest.missing.push(value)` (or `warnings`), failing as JavaScript does when there is no such list.
    fn push(&mut self, key: &str, value: String) -> Result<()> {
        match self.0.get_mut(key) {
            Some(Value::Array(list)) => {
                list.push(Value::String(value));
                Ok(())
            }
            None | Some(Value::Null) => {
                let what = if self.0.contains_key(key) { "null" } else { "undefined" };
                Err(Error::new(format!("Cannot read properties of {what} (reading 'push')")))
            }
            Some(_) => Err(Error::new(format!("manifest.{key}.push is not a function"))),
        }
    }

    /// `manifest.missing.push(...values)` (or `warnings`): the list is looked at even for no values.
    fn push_all(&mut self, key: &str, values: Vec<String>) -> Result<()> {
        match self.0.get_mut(key) {
            Some(Value::Array(list)) => {
                list.extend(values.into_iter().map(Value::String));
                Ok(())
            }
            None | Some(Value::Null) => {
                let what = if self.0.contains_key(key) { "null" } else { "undefined" };
                Err(Error::new(format!("Cannot read properties of {what} (reading 'push')")))
            }
            Some(_) => Err(Error::new(format!("manifest.{key}.push is not a function"))),
        }
    }

    /// `manifest[key] ??= {}`.
    fn or_object(&mut self, key: &str) {
        if !matches!(self.0.get(key), Some(v) if !v.is_null()) {
            self.0.insert(key.to_string(), Value::Object(Map::new()));
        }
    }

    /// `(manifest[key] ??= {})[role] = entry`. A manifest read from a file may have something that is no object
    /// there: JavaScript (strict) refuses a property on a number, a string or a boolean, and sets one on a list
    /// where `JSON.stringify` does not show it.
    fn set(&mut self, key: &str, role: &str, entry: Map<String, Value>) -> Result<()> {
        self.or_object(key);
        match self.0.get_mut(key) {
            Some(Value::Object(map)) => {
                map.insert(role.to_string(), Value::Object(entry));
                // (A role named like a number would go ahead of the others; no role is.)
                Ok(())
            }
            Some(Value::Array(_)) => Ok(()),
            Some(Value::Number(n)) => {
                let n = n.as_f64().map(ppo_common::js::number_to_string).unwrap_or_default();
                Err(Error::new(format!("Cannot create property '{role}' on number '{n}'")))
            }
            Some(Value::String(s)) => Err(Error::new(format!("Cannot create property '{role}' on string '{s}'"))),
            Some(Value::Bool(b)) => Err(Error::new(format!("Cannot create property '{role}' on boolean '{b}'"))),
            Some(Value::Null) | None => unreachable!("an object was just put there"),
        }
    }
}

/// JavaScript's "truthy".
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

/// A key JavaScript keeps in number order ahead of the others: a whole number below 2^32 - 1, written plainly.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || key.len() > 10 || (key.len() > 1 && key.starts_with('0')) || !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse::<u64>().ok().filter(|&n| n < u32::MAX as u64).map(|n| n as u32)
}

/// The value with every object's keys in the order a JavaScript object has them: number-like keys first, rising,
/// then the others as they came.
fn js_order(v: Value) -> Value {
    match v {
        Value::Array(list) => Value::Array(list.into_iter().map(js_order).collect()),
        Value::Object(map) => {
            let mut numbered: Vec<(u32, String, Value)> = Vec::new();
            let mut named: Vec<(String, Value)> = Vec::new();
            for (k, v) in map {
                match array_index(&k) {
                    Some(n) => numbered.push((n, k, js_order(v))),
                    None => named.push((k, js_order(v))),
                }
            }
            numbered.sort_by_key(|e| e.0);
            let mut out = Map::new();
            for (_, k, v) in numbered {
                out.insert(k, v);
            }
            for (k, v) in named {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        other => other,
    }
}

/// `JSON.stringify(value, null, 2)`.
fn stringify(v: &Value, level: usize, out: &mut String) {
    let indent = |n: usize, out: &mut String| out.push_str(&"  ".repeat(n));
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.is_finite() => out.push_str(&ppo_common::js::number_to_string(f)),
            _ => out.push_str("null"),
        },
        Value::String(s) => out.push_str(&ppo_common::js::json_string(s)),
        Value::Array(list) => {
            if list.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, item) in list.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                indent(level + 1, out);
                stringify(item, level + 1, out);
            }
            out.push('\n');
            indent(level, out);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push_str("{\n");
            for (i, (k, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                indent(level + 1, out);
                out.push_str(&ppo_common::js::json_string(k));
                out.push_str(": ");
                stringify(item, level + 1, out);
            }
            out.push('\n');
            indent(level, out);
            out.push('}');
        }
    }
}

/// A JavaScript number as JSON (Infinity and NaN are `null` there).
fn js_number(v: f64) -> Value {
    if v.is_finite() && v.fract() == 0.0 && v.abs() < 9.0e15 {
        json!(v as i64)
    } else {
        serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
    }
}

fn icons_json(icons: &Icons) -> Value {
    let mut out = Map::new();
    for (number, icon) in icons {
        out.insert(number.to_string(), json!({ "file": icon.file, "name": icon.name }));
    }
    Value::Object(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscInput {
    /// `{ kind: "folder", path }`.
    Folder { path: String },
    /// `{ kind: "iso", path, dolphinToolPath }`.
    Iso { path: String, dolphin_tool_path: String },
}

/// `onProgress(done, total, label)`.
pub type OnProgress<'a> = dyn FnMut(u32, u32, &str) + 'a;

#[derive(Default)]
pub struct ExtractOptions<'a> {
    pub disc: Option<DiscInput>,
    pub sd_raw_path: Option<String>,
    pub cache_dir: String,
    pub on_progress: Option<&'a mut OnProgress<'a>>,
    /// Also export every costume's stock icon (stocks/<key>/<n>.png). Default false.
    pub all_costumes: bool,
    /// Scratch directory for ISO extraction (defaults to a new OS temp dir).
    pub tmp_dir: Option<String>,
}

impl<'a> ExtractOptions<'a> {
    /// `{ disc, cacheDir }`.
    pub fn new(disc: DiscInput, cache_dir: &str) -> Self {
        ExtractOptions { disc: Some(disc), cache_dir: cache_dir.to_string(), ..Default::default() }
    }

    fn disc(&self) -> Result<&DiscInput> {
        // (Extraction options without a disc are an error.)
        self.disc.as_ref().ok_or_else(|| Error::new("Cannot read properties of undefined (reading 'kind')"))
    }
}

/// `runExtraction`'s options: `{ cacheDir, onProgress?, allCostumes? }`.
#[derive(Default)]
pub struct RunOptions<'a> {
    pub cache_dir: String,
    pub on_progress: Option<&'a mut OnProgress<'a>>,
    pub all_costumes: bool,
}

impl<'a> RunOptions<'a> {
    /// `{ cacheDir }`.
    pub fn new(cache_dir: &str) -> Self {
        RunOptions { cache_dir: cache_dir.to_string(), ..Default::default() }
    }
}

fn posix(parts: &[&str]) -> String {
    parts.join("/")
}

/// The files read so far, per (origin, file). Each answer is kept, an error too.
struct Files<'a> {
    disc: &'a mut dyn GameFileSource,
    sd: Option<&'a mut dyn GameFileSource>,
    files: HashMap<String, Result<Option<FileData>>>,
}

impl Files<'_> {
    fn has(&self, origin: Origin) -> bool {
        origin == Origin::Disc || self.sd.is_some()
    }

    fn read(&mut self, origin: Origin, file: &str) -> Result<Option<FileData>> {
        let src: &mut dyn GameFileSource = match origin {
            Origin::Sd => match &mut self.sd {
                Some(sd) => &mut **sd,
                None => return Ok(None),
            },
            Origin::Disc => &mut *self.disc,
        };
        let key = format!("{origin}:{file}");
        if let Some(known) = self.files.get(&key) {
            return known.clone();
        }
        let result = src.read(file);
        self.files.insert(key, result.clone());
        result
    }
}

/// Caches parsed archives per (origin, file).
struct ArchiveCache<'a> {
    files: Files<'a>,
    textures: HashMap<String, Rc<Vec<FoundTexture>>>,
    sounds: SoundState,
}

impl<'a> ArchiveCache<'a> {
    fn new(disc: &'a mut dyn GameFileSource, sd: Option<&'a mut dyn GameFileSource>) -> Self {
        ArchiveCache {
            files: Files { disc, sd, files: HashMap::new() },
            textures: HashMap::new(),
            sounds: SoundState::default(),
        }
    }

    fn texture_list(&mut self, origin: Origin, file: &str) -> Result<Option<Rc<Vec<FoundTexture>>>> {
        let key = format!("{origin}:{file}");
        if let Some(cached) = self.textures.get(&key) {
            return Ok(Some(Rc::clone(cached)));
        }
        let Some(buf) = self.files.read(origin, file)? else {
            return Ok(None);
        };
        let list = Rc::new(find_textures(&buf)?);
        self.textures.insert(key, Rc::clone(&list));
        Ok(Some(list))
    }
}

fn matches(t: &FoundTexture, c: &TextureCandidate, check_entry: bool) -> bool {
    t.tex.name == c.texture
        && (!check_entry || t.brres_path == c.entry)
        && c.width.is_none_or(|w| t.tex.width == w)
        && c.height.is_none_or(|h| t.tex.height == h)
}

fn find_candidate(cache: &mut ArchiveCache, c: &TextureCandidate) -> Result<Option<FoundTexture>> {
    let Some(list) = cache.texture_list(c.origin, c.file)? else {
        return Ok(None);
    };
    // Exact entry first; then the same texture anywhere in the archive (P+ sometimes reorders archives).
    Ok(list.iter().find(|t| matches(t, c, true)).or_else(|| list.iter().find(|t| matches(t, c, false))).cloned())
}

fn is_greyscale(rgba: &[u8]) -> bool {
    rgba.chunks(4).all(|p| p.len() < 4 || p[3] == 0 || (p[0] == p[1] && p[1] == p[2]))
}

/// `fs.promises.mkdir(dir, { recursive: true })`, with Node's error when something is in the way.
fn mkdir_recursive(dir: &str) -> Result<()> {
    let Err(e) = ppo_common::fs_stat::create_dir_all(dir) else {
        return Ok(());
    };
    // Node names what is in the way: the path itself when that is a file, or the file above it.
    let mut at = std::path::Path::new(dir);
    loop {
        if let Ok(meta) = ppo_common::fs_stat::metadata(at) {
            if meta.is_file() {
                let code = if at == std::path::Path::new(dir) { "EEXIST" } else { "ENOTDIR" };
                let message = format!("{code}: {}, mkdir '{}'", description(code), at.to_string_lossy());
                return Err(Error::node(NodeError::with_code(code, message)));
            }
            break;
        }
        match at.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => at = parent,
            _ => break,
        }
    }
    Err(Error::io_path(&e, "mkdir", dir))
}

/// `fs.promises.writeFile(full, data)`.
fn write_whole(full: &str, data: &[u8]) -> Result<()> {
    std::fs::write(full, data).map_err(|e| {
        if cfg!(windows) && ppo_common::fs_stat::metadata(full).is_ok_and(|m| m.is_dir()) {
            let message = format!("EISDIR: {}, open '{full}'", description("EISDIR"));
            return Error::node(NodeError::with_code("EISDIR", message));
        }
        Error::io_path(&e, "open", full)
    })
}

fn write_file(root: &str, rel: &str, data: &[u8]) -> Result<()> {
    let mut parts = vec![root];
    parts.extend(rel.split('/'));
    let full = node_path::join(&parts);
    mkdir_recursive(&node_path::dirname(&full))?;
    write_whole(&full, data)
}

fn decode_texture(t: &BrresTexture) -> Result<crate::formats::brres::DecodedImage> {
    decode_tex0(&t.tex, t.palette.as_ref())
}

fn extract_texture_role(
    role: &TextureRole,
    cache: &mut ArchiveCache,
    cache_dir: &str,
    manifest: &mut AssetManifest,
) -> Result<bool> {
    for c in &role.candidates {
        if !cache.files.has(c.origin) {
            continue;
        }
        let Some(found) = find_candidate(cache, c)? else {
            continue;
        };
        let img = decode_tex0(&found.tex, found.palette.as_ref())?;
        let file = posix(&["textures", &format!("{}.png", role.role)]);
        write_file(cache_dir, &file, &encode_png(img.width, img.height, &img.rgba)?)?;
        let mut entry = Map::new();
        entry.insert("file".into(), json!(file));
        entry.insert("width".into(), json!(img.width));
        entry.insert("height".into(), json!(img.height));
        entry.insert("origin".into(), json!(c.origin.as_str()));
        entry.insert("archive".into(), json!(c.file));
        entry.insert("entry".into(), json!(found.brres_path));
        entry.insert("texture".into(), json!(found.tex.name));
        entry.insert("format".into(), json!(found.tex.format_name));
        entry.insert("greyscale".into(), json!(is_greyscale(&img.rgba)));
        if let Some(s) = role.slice {
            let mut slice = Map::new();
            slice.insert("top".into(), json!(s.top));
            slice.insert("right".into(), json!(s.right));
            slice.insert("bottom".into(), json!(s.bottom));
            slice.insert("left".into(), json!(s.left));
            entry.insert("slice".into(), Value::Object(slice));
        }
        manifest.set("textures", role.role, entry)?;
        return Ok(true);
    }
    Ok(false)
}

fn extract_font_role(
    role: &FontRole,
    cache: &mut ArchiveCache,
    cache_dir: &str,
    manifest: &mut AssetManifest,
) -> Result<bool> {
    for c in &role.candidates {
        let Some(buf) = cache.files.read(c.origin, c.file)? else {
            continue;
        };
        let mut data: Option<Vec<u8>> = None;
        for node in walk(&buf) {
            let node = node?;
            if node.kind == NodeKind::Rfnt && node.path == c.entry {
                data = Some(node.data);
                break;
            }
        }
        let Some(data) = data else {
            continue;
        };
        let font = parse_rfnt(&data)?;
        let dir = posix(&["fonts", role.role]);
        let sheet_file_name = |i: usize| posix(&[&dir, &format!("sheet_{i}.png")]);
        let converted = convert_rfnt(
            &font,
            &ConvertOptions {
                family: role.family.to_string(),
                threshold: None,
                weight_class: role.weight_class,
                sheet_file_name: Some(&sheet_file_name),
            },
        )?;
        let ttf_file = posix(&["fonts", &format!("{}.ttf", role.role)]);
        let metrics_file = posix(&["fonts", &format!("{}.metrics.json", role.role)]);
        write_file(cache_dir, &ttf_file, &converted.ttf)?;
        for (i, sheet) in converted.sheets.iter().enumerate() {
            write_file(cache_dir, &converted.metrics.sheet_files[i], sheet)?;
        }
        write_file(cache_dir, &metrics_file, converted.metrics.to_json().as_bytes())?;
        let mut entry = Map::new();
        entry.insert("file".into(), json!(ttf_file));
        entry.insert("family".into(), json!(role.family));
        entry.insert("sheets".into(), json!(converted.metrics.sheet_files));
        entry.insert("metrics".into(), json!(metrics_file));
        entry.insert("origin".into(), json!(c.origin.as_str()));
        entry.insert("archive".into(), json!(c.file));
        entry.insert("entry".into(), json!(c.entry));
        entry.insert("glyphCount".into(), json!(converted.glyph_count));
        entry.insert("pixelSize".into(), json!(converted.metrics.height));
        manifest.set("fonts", role.role, entry)?;
        return Ok(true);
    }
    Ok(false)
}

/// Writes sounds/<role>.wav from the first candidate found. Errors of one candidate become warnings.
fn extract_sound_role(
    role: &SoundRole,
    cache: &mut ArchiveCache,
    cache_dir: &str,
    manifest: &mut AssetManifest,
) -> Result<bool> {
    for c in &role.candidates {
        if !cache.files.has(c.origin) {
            continue;
        }
        let files = &mut cache.files;
        let loaded = match cache.sounds.load(&mut |origin, file| files.read(origin, file), c) {
            Ok(loaded) => loaded,
            Err(err) => {
                manifest.push("warnings", format!("sound {} ({}:{}): {}", role.role, c.origin, c.sound, err.message))?;
                continue;
            }
        };
        let Some(loaded) = loaded.filter(|l| !l.decoded.channels.iter().all(Vec::is_empty)) else {
            continue;
        };
        let file = posix(&["sounds", &format!("{}.wav", role.role)]);
        write_file(cache_dir, &file, &encode_wav(loaded.decoded.sample_rate, &loaded.decoded.channels)?)?;
        let mut entry = Map::new();
        entry.insert("file".into(), json!(file));
        entry.insert("origin".into(), json!(c.origin.as_str()));
        entry.insert("durationMs".into(), js_number(loaded.duration_ms));
        entry.insert("sound".into(), json!(loaded.sound.name));
        entry.insert("soundId".into(), json!(loaded.sound.id));
        entry.insert("source".into(), json!(loaded.source));
        manifest.set("sounds", role.role, entry)?;
        return Ok(true);
    }
    Ok(false)
}

fn extract_sounds(
    cache: &mut ArchiveCache,
    cache_dir: &str,
    manifest: &mut AssetManifest,
    step: &mut dyn FnMut(&str),
) -> Result<()> {
    manifest.or_object("sounds");
    for role in &SOUND_ROLES {
        match extract_sound_role(role, cache, cache_dir, manifest) {
            Ok(true) => {}
            Ok(false) => manifest.push("missing", format!("sound:{}", role.role))?,
            Err(err) => {
                manifest.push("missing", format!("sound:{}", role.role))?;
                manifest.push("warnings", format!("sound {}: {}", role.role, err.message))?;
            }
        }
        step(&format!("sound {}", role.role));
    }
    Ok(())
}

fn extract_stocks(
    cache: &mut ArchiveCache,
    cache_dir: &str,
    manifest: &mut AssetManifest,
    all_costumes: bool,
    progress: &mut dyn FnMut(&str),
) -> Result<()> {
    let mut by_origin: IndexMap<Origin, IndexMap<String, BrresTexture>> = IndexMap::new();
    for origin in [Origin::Sd, Origin::Disc] {
        let spec = stock_file(origin);
        let Some(buf) = cache.files.read(origin, spec.file)? else {
            continue;
        };
        let mut m: IndexMap<String, BrresTexture> = IndexMap::new();
        match parse_brres(&buf).and_then(|brres| list_brres_textures(&brres)) {
            Ok(list) => {
                for t in list {
                    m.insert(t.tex.name.clone(), t);
                }
            }
            Err(err) => {
                manifest.push("warnings", format!("stocks: cannot parse {origin}:{}: {}", spec.file, err.message))?;
                continue;
            }
        }
        by_origin.insert(origin, m);
    }
    if by_origin.is_empty() {
        manifest.push("missing", "stocks".to_string())?;
        return Ok(());
    }
    let usable = |t: &BrresTexture| t.tex.width >= 16 && t.tex.height >= 16;
    // With a P+ SD card the roster is P+'s (no Pokemon Trainer); without one, P+-only characters are not expected.
    let has_sd = cache.files.has(Origin::Sd);
    for ch in &STOCK_CHARACTERS {
        progress(&format!("stock {}", ch.key));
        if (ch.pplus_only && !has_sd) || (ch.disc_only && has_sd) {
            continue;
        }
        let origins: &[Origin] = if ch.pplus_only {
            &[Origin::Sd]
        } else if ch.disc_only {
            &[Origin::Disc]
        } else {
            &[Origin::Sd, Origin::Disc]
        };
        // The first costume's icon, the card's before the disc's; else another costume's. A card's own icon file may
        // have a texture that can't be read: only that one is passed over.
        let mut icons: Vec<(Origin, &BrresTexture)> = Vec::new();
        for &origin in origins {
            icons.extend(by_origin.get(&origin).and_then(|m| m.get(&stock_texture_name(origin, ch.id, 1))).map(|t| (origin, t)));
        }
        for &origin in origins {
            let Some(textures) = by_origin.get(&origin) else {
                continue;
            };
            let mut others: Vec<(u32, &BrresTexture)> = textures
                .values()
                .filter_map(|t| match parse_stock_texture_name(origin, &t.tex.name) {
                    Some((id, costume)) if id == ch.id && costume > 1 => Some((costume, t)),
                    _ => None,
                })
                .collect();
            others.sort_by_key(|o| o.0);
            icons.extend(others.into_iter().map(|(_, t)| (origin, t)));
        }
        let mut done = false;
        let mut unread: Option<String> = None;
        for (origin, t) in icons {
            if !usable(t) {
                continue;
            }
            let img = match decode_texture(t) {
                Ok(img) => img,
                Err(err) => {
                    unread.get_or_insert_with(|| format!("stock {}: {origin}:{}: {}", ch.key, t.tex.name, err.message));
                    continue;
                }
            };
            let textures = &by_origin[&origin];
            let file = posix(&["stocks", &format!("{}.png", ch.key)]);
            write_file(cache_dir, &file, &encode_png(img.width, img.height, &img.rgba)?)?;
            let mut entry = Map::new();
            entry.insert("file".into(), json!(file));
            entry.insert("origin".into(), json!(origin.as_str()));
            entry.insert("name".into(), json!(ch.name));
            if all_costumes {
                let mut files: Vec<Value> = Vec::new();
                let mut costumes: Vec<(&BrresTexture, u32)> = textures
                    .values()
                    .filter_map(|x| match parse_stock_texture_name(origin, &x.tex.name) {
                        Some((id, costume)) if id == ch.id && usable(x) => Some((x, costume)),
                        _ => None,
                    })
                    .collect();
                costumes.sort_by_key(|c| c.1);
                for (x, costume) in costumes {
                    let Ok(ci) = decode_texture(x) else {
                        continue;
                    };
                    let cf = posix(&["stocks", ch.key, &format!("{costume}.png")]);
                    write_file(cache_dir, &cf, &encode_png(ci.width, ci.height, &ci.rgba)?)?;
                    files.push(json!(cf));
                }
                entry.insert("costumes".into(), Value::Array(files));
            }
            manifest.set("stocks", ch.key, entry)?;
            done = true;
            break;
        }
        if let Some(unread) = unread {
            manifest.push("warnings", unread)?;
        }
        if !done {
            manifest.push("missing", format!("stock:{}", ch.key))?;
        }
    }
    Ok(())
}

fn open_disc(disc: &DiscInput, tmp_dir: Option<&str>) -> Result<Box<dyn GameFileSource>> {
    match disc {
        DiscInput::Folder { path } => Ok(Box::new(DiscFolderSource::open(path)?)),
        DiscInput::Iso { path, dolphin_tool_path } => Ok(Box::new(DiscIsoSource::open(DiscIsoOptions {
            iso_path: path.clone(),
            dolphin_tool_path: dolphin_tool_path.clone(),
            tmp_dir: tmp_dir.map(str::to_string),
            exec: None,
        })?)),
    }
}

/// The `finally` of the functions that open a disc and a card: both closed, an error of that taking the place of
/// what the body gave.
fn closing<T>(sd: Option<&mut SdSource>, disc: &mut dyn GameFileSource, body: Result<T>) -> Result<T> {
    if let Some(sd) = sd {
        sd.close()?;
    }
    disc.close()?;
    body
}

pub fn extract_brawl_assets(opts: ExtractOptions) -> Result<AssetManifest> {
    let mut disc = open_disc(opts.disc()?, opts.tmp_dir.as_deref())?;
    let mut sd: Option<SdSource> = None;
    let body = (|| {
        if let Some(path) = opts.sd_raw_path.as_deref().filter(|p| !p.is_empty()) {
            sd = Some(SdSource::open(path)?);
        }
        let run = RunOptions { cache_dir: opts.cache_dir, on_progress: opts.on_progress, all_costumes: opts.all_costumes };
        run_extraction(&mut *disc, sd.as_mut().map(|s| s as &mut dyn GameFileSource), run)
    })();
    closing(sd.as_mut(), &mut *disc, body)
}

/// Runs the extraction against already-open sources (exported for tests and tooling).
pub fn run_extraction(
    disc: &mut dyn GameFileSource,
    mut sd: Option<&mut dyn GameFileSource>,
    opts: RunOptions,
) -> Result<AssetManifest> {
    let mut manifest = AssetManifest(Map::new());
    let mut sources = Map::new();
    sources.insert("disc".into(), json!(disc.label()));
    if let Some(sd) = &sd {
        sources.insert("sd".into(), json!(sd.label()));
    }
    manifest.0.insert("schemaVersion".into(), json!(1));
    // `new Date().toISOString()`
    manifest.0.insert("extractedAt".into(), json!(chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()));
    manifest.0.insert("sources".into(), Value::Object(sources));
    for key in ["textures", "fonts", "stocks", "sounds", "items", "stages"] {
        manifest.0.insert(key.into(), json!({}));
    }
    manifest.0.insert("missing".into(), json!([]));
    manifest.0.insert("warnings".into(), json!([]));
    let cache_dir = opts.cache_dir.as_str();
    mkdir_recursive(cache_dir)?;
    let total = (texture_roles().len() + font_roles().len() + STOCK_CHARACTERS.len() + SOUND_ROLES.len() + 1) as u32;
    let done = std::cell::Cell::new(0u32);
    let on_progress = std::cell::RefCell::new(opts.on_progress);
    let report = |done: u32, label: &str| {
        if let Some(f) = on_progress.borrow_mut().as_mut() {
            f(done, total, label);
        }
    };
    let mut step = |label: &str| {
        done.set(done.get() + 1);
        report(done.get(), label);
    };
    report(0, "starting");
    {
        let mut cache = ArchiveCache::new(&mut *disc, match &mut sd {
            Some(sd) => Some(&mut **sd),
            None => None,
        });
        for role in texture_roles() {
            match extract_texture_role(role, &mut cache, cache_dir, &mut manifest) {
                Ok(true) => {}
                Ok(false) => manifest.push("missing", format!("texture:{}", role.role))?,
                Err(err) => {
                    manifest.push("missing", format!("texture:{}", role.role))?;
                    manifest.push("warnings", format!("texture {}: {}", role.role, err.message))?;
                }
            }
            step(&format!("texture {}", role.role));
        }
        for role in font_roles() {
            match extract_font_role(role, &mut cache, cache_dir, &mut manifest) {
                Ok(true) => {}
                Ok(false) => manifest.push("missing", format!("font:{}", role.role))?,
                Err(err) => {
                    manifest.push("missing", format!("font:{}", role.role))?;
                    manifest.push("warnings", format!("font {}: {}", role.role, err.message))?;
                }
            }
            step(&format!("font {}", role.role));
        }
        if let Err(err) = extract_stocks(&mut cache, cache_dir, &mut manifest, opts.all_costumes, &mut step) {
            manifest.push("missing", "stocks".to_string())?;
            manifest.push("warnings", format!("stocks: {}", err.message))?;
        }
        extract_sounds(&mut cache, cache_dir, &mut manifest, &mut step)?;
    }
    extract_items(reborrow(&mut sd), cache_dir, &mut manifest)?;
    extract_stages(reborrow(&mut sd), cache_dir, &mut manifest)?;
    done.set(total - 1);
    write_file(cache_dir, "manifest.json", manifest.to_json_pretty().as_bytes())?;
    step("done");
    Ok(manifest)
}

fn reborrow<'a>(sd: &'a mut Option<&mut dyn GameFileSource>) -> Option<&'a mut dyn GameFileSource> {
    match sd {
        Some(sd) => Some(&mut **sd),
        None => None,
    }
}

/// Reads a previously written manifest (`None` when absent or from another schema version).
pub fn read_manifest(cache_dir: &str) -> Option<AssetManifest> {
    let bytes = std::fs::read(node_path::join(&[cache_dir, "manifest.json"])).ok()?;
    let parsed: Value = serde_json::from_str(&String::from_utf8_lossy(&bytes)).ok()?;
    match js_order(parsed) {
        Value::Object(m) if m.get("schemaVersion").and_then(Value::as_f64) == Some(1.0) => Some(AssetManifest(m)),
        _ => None,
    }
}

fn write_cache_file<'a>(cache_dir: &'a str) -> impl FnMut(&str, &[u8]) -> Result<()> + 'a {
    move |rel, data| write_file(cache_dir, rel, data)
}

fn extract_items(sd: Option<&mut dyn GameFileSource>, cache_dir: &str, manifest: &mut AssetManifest) -> Result<()> {
    const KEY: &str = "items";
    match extract_item_icons(sd, &mut write_cache_file(cache_dir)) {
        Ok(r) => {
            manifest.0.insert("items".into(), icons_json(&r.items));
            if manifest.push_all("missing", r.missing).is_err() {
                // (Recording the failure fails the same way.)
                manifest.0.insert(KEY.into(), json!({}));
                manifest.push("missing", KEY.to_string())?;
            }
        }
        Err(err) => {
            manifest.0.insert("items".into(), json!({}));
            manifest.push("missing", "items".to_string())?;
            manifest.push("warnings", format!("items: {}", err.message))?;
        }
    }
    Ok(())
}

fn extract_stages(sd: Option<&mut dyn GameFileSource>, cache_dir: &str, manifest: &mut AssetManifest) -> Result<()> {
    const KEY: &str = "stages";
    match extract_stage_icons(sd, &mut write_cache_file(cache_dir)) {
        Ok(r) => {
            manifest.0.insert("stages".into(), icons_json(&r.stages));
            if manifest.push_all("missing", r.missing).is_err() {
                // (Recording the failure fails the same way.)
                manifest.0.insert(KEY.into(), json!({}));
                manifest.push("missing", KEY.to_string())?;
            }
        }
        Err(err) => {
            manifest.0.insert("stages".into(), json!({}));
            manifest.push("missing", "stages".to_string())?;
            manifest.push("warnings", format!("stages: {}", err.message))?;
        }
    }
    Ok(())
}

/// `(manifest.missing ?? []).includes(value)`, of whatever a manifest file has there.
fn missing_includes(missing: Option<&Value>, value: &str) -> Result<bool> {
    match missing {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Array(list)) => Ok(list.iter().any(|m| m.as_str() == Some(value))),
        Some(Value::String(s)) => Ok(s.contains(value)),
        Some(_) => Err(Error::new("(manifest.missing ?? []).includes is not a function")),
    }
}

/// True when the manifest's sounds do not match the catalog: none extracted yet, a role neither extracted nor
/// recorded missing (added since), or a role taken under a sound the catalog no longer lists for it (changed since).
/// The manifest is any JSON object with `sounds` and `missing`.
pub fn sounds_outdated(manifest: &Map<String, Value>) -> Result<bool> {
    let sounds = manifest.get("sounds");
    if !truthy(sounds) {
        return Ok(true);
    }
    for role in &SOUND_ROLES {
        let s = sounds.and_then(|sounds| sounds.as_object()).and_then(|sounds| sounds.get(role.role));
        let outdated = if truthy(s) {
            let sound = s.and_then(|s| s.get("sound")).and_then(Value::as_str);
            !role.candidates.iter().any(|c| Some(c.sound) == sound)
        } else {
            !missing_includes(manifest.get("missing"), &format!("sound:{}", role.role))?
        };
        if outdated {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `(manifest[key] ?? []).filter((x) => !x.startsWith(prefix))`.
fn without_prefix(list: Option<&Value>, prefix: &str, key: &str, name: &str) -> Result<Value> {
    match list {
        None | Some(Value::Null) => Ok(json!([])),
        Some(Value::Array(list)) => {
            let mut kept = Vec::new();
            for item in list {
                match item.as_str() {
                    Some(s) if s.starts_with(prefix) => {}
                    Some(_) => kept.push(item.clone()),
                    None if item.is_null() => {
                        return Err(Error::new("Cannot read properties of null (reading 'startsWith')"));
                    }
                    None => return Err(Error::new(format!("{name}.startsWith is not a function"))),
                }
            }
            Ok(Value::Array(kept))
        }
        Some(_) => Err(Error::new(format!("(manifest.{key} ?? []).filter is not a function"))),
    }
}

/// `extractMissingSounds`'s options: `{ disc, sdRawPath?, cacheDir, tmpDir? }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingSoundsOptions {
    pub disc: DiscInput,
    pub sd_raw_path: Option<String>,
    pub cache_dir: String,
    pub tmp_dir: Option<String>,
}

/// Brings the sound effects of a cache in line with the catalog (see sounds_outdated) and adds the ITEM SWITCH and
/// stage select icons to a cache extracted before them (no `items` / `stages`): a cache extracted before the launcher
/// had them, or with a sound the catalog has replaced since, without extracting everything again. Returns the updated
/// manifest, the unchanged one when its sounds are current and it has the icons, or `None` when there is no readable
/// manifest in `cache_dir`.
pub fn extract_missing_sounds(opts: &MissingSoundsOptions) -> Result<Option<AssetManifest>> {
    let Some(mut manifest) = read_manifest(&opts.cache_dir) else {
        return Ok(None);
    };
    if !sounds_outdated(&manifest.0)? && truthy(manifest.0.get("items")) && truthy(manifest.0.get("stages")) {
        return Ok(Some(manifest));
    }
    if sounds_outdated(&manifest.0)? {
        manifest.0.shift_remove("sounds");
        let warnings = without_prefix(manifest.0.get("warnings"), "sound ", "warnings", "w")?;
        manifest.0.insert("warnings".into(), warnings);
        let missing = without_prefix(manifest.0.get("missing"), "sound:", "missing", "m")?;
        manifest.0.insert("missing".into(), missing);
    }
    let mut disc = open_disc(&opts.disc, opts.tmp_dir.as_deref())?;
    let mut sd: Option<SdSource> = None;
    let body = (|| {
        if let Some(path) = opts.sd_raw_path.as_deref().filter(|p| !p.is_empty()) {
            sd = Some(SdSource::open(path)?);
        }
        let mut sd_dyn: Option<&mut dyn GameFileSource> = sd.as_mut().map(|s| s as &mut dyn GameFileSource);
        if !truthy(manifest.0.get("sounds")) {
            let mut cache = ArchiveCache::new(&mut *disc, reborrow(&mut sd_dyn));
            extract_sounds(&mut cache, &opts.cache_dir, &mut manifest, &mut |_| {})?;
        }
        if !truthy(manifest.0.get("items")) {
            extract_items(reborrow(&mut sd_dyn), &opts.cache_dir, &mut manifest)?;
        }
        if !truthy(manifest.0.get("stages")) {
            extract_stages(reborrow(&mut sd_dyn), &opts.cache_dir, &mut manifest)?;
        }
        Ok(())
    })();
    closing(sd.as_mut(), &mut *disc, body)?;
    write_file(&opts.cache_dir, "manifest.json", manifest.to_json_pretty().as_bytes())?;
    Ok(Some(manifest))
}

/// A disc with no files: the SD card's own reads when no disc is set (keep_sd_files).
struct NoDisc;

impl GameFileSource for NoDisc {
    fn kind(&self) -> Origin {
        Origin::Disc
    }
    fn label(&self) -> String {
        "(no disc)".to_string()
    }
    fn read(&mut self, _rel_path: &str) -> Result<Option<FileData>> {
        Ok(None)
    }
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

/// The card, with every file read from it written down.
struct Recorder<'a> {
    card: &'a mut SdSource,
    kept: &'a mut IndexMap<String, FileData>,
}

impl GameFileSource for Recorder<'_> {
    fn kind(&self) -> Origin {
        Origin::Sd
    }
    fn label(&self) -> String {
        self.card.label()
    }
    fn read(&mut self, rel_path: &str) -> Result<Option<FileData>> {
        let data = self.card.read(rel_path)?;
        if let Some(data) = &data {
            self.kept.insert(rel_path.replace('\\', "/").trim_start_matches('/').to_string(), data.clone());
        }
        Ok(data)
    }
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

/// `keepSdFiles`'s options: `{ disc?, sdRawPath, destDir, tmpDir? }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeepSdFilesOptions {
    pub disc: Option<DiscInput>,
    pub sd_raw_path: String,
    pub dest_dir: String,
    pub tmp_dir: Option<String>,
}

/// What `keepSdFiles` kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptFiles {
    pub files: usize,
    pub bytes: u64,
}

/// Copies the files of a Project+ SD card that the launcher's look is extracted from (every file run_extraction reads
/// from it) into `dest_dir` as a card folder (`<dest_dir>/Project+/pf/...`), which SdSource opens as it opens the
/// card: the look stays the same once the card is gone. With the disc, the sound effects' files too (their groups are
/// found through the disc's sound archive); without it, the rest. `dest_dir` is replaced whole. Returns what was kept.
pub fn keep_sd_files(opts: &KeepSdFilesOptions) -> Result<KeptFiles> {
    let mut disc: Box<dyn GameFileSource> = match &opts.disc {
        Some(disc) => open_disc(disc, opts.tmp_dir.as_deref())?,
        None => Box::new(NoDisc),
    };
    let mut kept: IndexMap<String, FileData> = IndexMap::new();
    let mut sd: Option<SdSource> = None;
    let tmp = opts.tmp_dir.clone().unwrap_or_else(node_path::os_tmpdir);
    let scratch = node_path::mkdtemp(&node_path::join(&[&tmp, "pplus-look-"]))?;
    let body = (|| {
        let card = sd.insert(SdSource::open(&opts.sd_raw_path)?);
        let mut recorder = Recorder { card, kept: &mut kept };
        run_extraction(&mut *disc, Some(&mut recorder), RunOptions::new(&scratch))?;
        Ok(())
    })();
    // Always done: an error of one of these leaves the ones after it undone and is what is returned.
    if let Some(sd) = sd.as_mut() {
        sd.close()?;
    }
    disc.close()?;
    // (`fs.promises.rm(p, { recursive: true, force: true })`: libuv's calls, ppo-common's `node_fs::rm_blocking`)
    let rm = |p: &str| {
        let options = ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() };
        ppo_common::node_fs::rm_blocking(std::path::Path::new(p), options).map_err(Error::node)
    };
    rm(&scratch)?;
    body?;
    let partial = format!("{}.partial", opts.dest_dir);
    rm(&partial)?;
    let mut bytes: u64 = 0;
    for (rel, data) in &kept {
        let mut parts = vec![partial.as_str()];
        parts.extend(PPLUS_ROOT.split('/').filter(|s| !s.is_empty()));
        parts.extend(rel.split('/'));
        let file = node_path::join(&parts);
        mkdir_recursive(&node_path::dirname(&file))?;
        write_whole(&file, data)?;
        bytes += data.len() as u64;
    }
    mkdir_recursive(&partial)?;
    rm(&opts.dest_dir)?;
    ppo_common::node_fs::rename_sync(std::path::Path::new(&partial), std::path::Path::new(&opts.dest_dir)).map_err(Error::node)?;
    Ok(KeptFiles { files: kept.len(), bytes })
}
