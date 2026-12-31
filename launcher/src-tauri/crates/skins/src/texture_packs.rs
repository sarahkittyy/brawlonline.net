//! The player's packs of custom textures (docs/design/skins.md §4). A pack is a folder in a build's own
//! texture folder, `<netplay User>/Load/Textures/RSBE01-<build>/<name>` (card_list.rs), which the
//! netplay Dolphin, replays, renders and EmissaryRecomp (`texture_folders`) all read. A pack that is off is
//! moved to `<netplay User>/Load/TexturesOff/<the same>`, where nothing reads it, so each has a switch
//! of its own under Dolphin's one setting (`HiresTextures`).
//!
//! What a player put in Dolphin's `Load/Textures/RSBE01` by hand (every Brawl build shows it) is listed
//! as one pack. It has the switch, and is never deleted here.

use crate::card_list::{texture_folder, BuildCard};
use crate::hd_textures::PPLUS_HD_PACK;
use ppo_dolphin_install::remote_zip::{parse_central_directory, readable_method, ZipEntry};
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Written in a pack the launcher made: it may delete it.
pub const PACK_FILE: &str = "brawlonline-pack.json";
/// The folder every Brawl build shows, as Dolphin names it.
pub const SHARED: &str = "RSBE01";
/// The largest texture (an 8K one with its mips is 85 MB).
const MAX_TEXTURE: u64 = 256 << 20;
/// A RAR or 7z is read in memory, and a zip of archives (another zip isn't).
const MEMORY: ppo_mod_pack::archive::Limits =
    ppo_mod_pack::archive::Limits { max_archive: 512 << 20, max_entry: MAX_TEXTURE, max_total: 1 << 30, max_entries: 100_000 };

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TexturePack {
    /// Its folder in `Load/Textures` (`RSBE01-pplus`, or [`SHARED`]).
    pub folder: String,
    /// The game it shows in; empty for every Brawl build.
    pub build: String,
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub enabled: bool,
    /// The launcher made it, and may delete it.
    pub own: bool,
    /// Where it is now.
    pub path: String,
}

fn on_dir(user: &str) -> PathBuf {
    Path::new(user).join("Load").join("Textures")
}

fn off_dir(user: &str) -> PathBuf {
    Path::new(user).join("Load").join("TexturesOff")
}

/// `folder` (or `folder/name`) where it is read, and where it is kept while off. The parts come from the
/// page: one plain name each.
fn places(user: &str, folder: &str, name: &str) -> Result<(PathBuf, PathBuf), String> {
    let plain = |s: &str| !s.is_empty() && s != "." && s != ".." && !s.contains(['/', '\\', ':']);
    if folder == SHARED {
        return Ok((on_dir(user).join(SHARED), off_dir(user).join(SHARED)));
    }
    if !folder.starts_with("RSBE01-") || !plain(folder) || !plain(name) {
        return Err("No such texture pack".into());
    }
    Ok((on_dir(user).join(folder).join(name), off_dir(user).join(folder).join(name)))
}

fn is_dir(p: &Path) -> bool {
    ppo_common::fs_stat::metadata(p).is_ok_and(|m| m.is_dir())
}

/// Files and bytes under `dir`.
pub fn measure(dir: &Path) -> (u64, u64) {
    let (mut files, mut size) = (0, 0);
    let Ok(entries) = std::fs::read_dir(dir) else { return (0, 0) };
    for e in entries.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            let (f, s) = measure(&e.path());
            files += f;
            size += s;
        } else if let Ok(meta) = e.metadata() {
            if e.file_name() != PACK_FILE {
                files += 1;
                size += meta.len();
            }
        }
    }
    (files, size)
}

/// Every pack, on or off, but Project+'s own (hd_textures.rs). `showing`: Dolphin's custom textures are on.
pub fn list(user: &str, showing: bool) -> Vec<TexturePack> {
    let mut out: Vec<TexturePack> = Vec::new();
    for (dir, on) in [(on_dir(user), true), (off_dir(user), false)] {
        for folder in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let folder_name = folder.file_name().to_string_lossy().into_owned();
            let mut add = |build: &str, name: &str, path: PathBuf| {
                let (files, size) = measure(&path);
                if files > 0 && !out.iter().any(|p| p.folder == folder_name && p.name == name) {
                    let own = ppo_common::fs_stat::is_file(path.join(PACK_FILE));
                    out.push(TexturePack { folder: folder_name.clone(), build: build.into(), name: name.into(), size, files, enabled: on && showing, own, path: path.to_string_lossy().into_owned() });
                }
            };
            if folder_name == SHARED {
                add("", SHARED, folder.path());
            } else if let Some(build) = folder_name.strip_prefix("RSBE01-") {
                for pack in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                    let name = pack.file_name().to_string_lossy().into_owned();
                    // (A pack being copied in, and the skins' own pictures: texture_skins.rs.)
                    if name.starts_with('.') || !is_dir(&pack.path()) || (build == crate::library::PPLUS && name == PPLUS_HD_PACK.folder) {
                        continue;
                    }
                    add(build, &name, pack.path());
                }
            }
        }
    }
    out.sort_by(|a, b| (&a.build, a.name.to_lowercase()).cmp(&(&b.build, b.name.to_lowercase())));
    out
}

/// Moves a pack in or out of what the game reads.
pub fn move_pack(user: &str, folder: &str, name: &str, on: bool) -> Result<(), String> {
    let (there, off) = places(user, folder, name)?;
    let (from, to) = if on { (off, there) } else { (there, off) };
    if !is_dir(&from) {
        return if is_dir(&to) { Ok(()) } else { Err("No such texture pack".into()) };
    }
    if folder == SHARED && is_dir(&to) {
        // Another tool (or the player) put textures there after it was moved: both are one again.
        return merge(&from, &to);
    }
    if ppo_common::fs_stat::exists(&to) {
        return Err(format!("{} is there already.", to.display()));
    }
    ppo_common::fs_stat::create_dir_all(to.parent().unwrap_or(&to)).map_err(|e| e.to_string())?;
    std::fs::rename(&from, &to).map_err(|e| format!("{}: {e}", from.display()))
}

/// Moves what is in `from` into `to`. A file both have stays in each, and is an error.
fn merge(from: &Path, to: &Path) -> Result<(), String> {
    let mut left = None;
    for e in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        let (from, to) = (e.path(), to.join(e.file_name()));
        let moved = if !ppo_common::fs_stat::exists(&to) {
            std::fs::rename(&from, &to).map_err(|e| format!("{}: {e}", from.display()))
        } else if is_dir(&from) && is_dir(&to) {
            merge(&from, &to)
        } else {
            Err(format!("{} is there already.", to.display()))
        };
        left = left.or(moved.err());
    }
    // (Only an empty folder goes.)
    let _ = std::fs::remove_dir(from);
    left.map_or(Ok(()), Err)
}

/// Before Dolphin's custom textures go on for one pack: the others that were in place, which that
/// setting kept off, stay off.
pub fn keep_others_off(user: &str, folder: &str, name: &str) -> Result<(), String> {
    for p in list(user, true).iter().filter(|p| p.enabled && !(p.folder == folder && p.name == name)) {
        move_pack(user, &p.folder, &p.name, false)?;
    }
    if folder != texture_folder(crate::library::PPLUS) || name != PPLUS_HD_PACK.folder {
        let (there, _) = places(user, &texture_folder(crate::library::PPLUS), PPLUS_HD_PACK.folder)?;
        if is_dir(&there) {
            move_pack(user, &texture_folder(crate::library::PPLUS), PPLUS_HD_PACK.folder, false)?;
        }
    }
    Ok(())
}

/// Deletes a pack the launcher made.
pub fn remove(user: &str, folder: &str, name: &str) -> Result<(), String> {
    let (there, off) = places(user, folder, name)?;
    for dir in [there, off] {
        if folder != SHARED && ppo_common::fs_stat::is_file(dir.join(PACK_FILE)) {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
    }
    Ok(())
}

/// A pack: its folder in `Load/Textures`, and its name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
pub struct PackId {
    pub folder: String,
    pub name: String,
}

impl PackId {
    /// Project+'s HD textures.
    pub fn hd() -> PackId {
        PackId { folder: texture_folder(crate::library::PPLUS), name: PPLUS_HD_PACK.folder.into() }
    }
}

/// The packs that are on, Project+'s HD textures too.
pub fn on_now(user: &str, showing: bool) -> Vec<PackId> {
    let hd = showing && crate::hd_textures::installed(user).is_some_and(|(_, on)| on);
    let own = list(user, showing).into_iter().filter(|p| p.enabled).map(|p| PackId { folder: p.folder, name: p.name });
    own.chain(hd.then(PackId::hd)).collect()
}

/// Turns the packs `wanted` on, and unless `too` every other one off. Answers why some could not be. (One that is no
/// longer here is left out.)
pub fn choose(user: &str, wanted: &[PackId], showing: bool, too: bool) -> Vec<String> {
    // (While Dolphin's custom textures are off, what is in place is off as well.)
    let keep: Vec<PackId> = if too { on_now(user, showing) } else { Vec::new() };
    let mut all: Vec<PackId> = list(user, showing).into_iter().map(|p| PackId { folder: p.folder, name: p.name }).collect();
    all.extend(crate::hd_textures::installed(user).map(|_| PackId::hd()));
    let on = |p: &PackId| wanted.contains(p) || keep.contains(p);
    all.iter().filter_map(|p| move_pack(user, &p.folder, &p.name, on(p)).err()).collect()
}

/// Notes in a pack the launcher made where it is from.
pub fn set_source(user: &str, folder: &str, name: &str, source: &crate::library::SkinSource, author: Option<&str>) -> Result<(), String> {
    let (there, off) = places(user, folder, name)?;
    let file = [there, off].into_iter().map(|d| d.join(PACK_FILE)).find(|f| ppo_common::fs_stat::is_file(f)).ok_or("No such texture pack")?;
    let mut about = about_of(&file);
    about["source"] = serde_json::json!(source);
    if let Some(a) = author {
        about["author"] = serde_json::json!(a);
    }
    std::fs::write(&file, about.to_string()).map_err(|e| e.to_string())
}

fn about_of(file: &Path) -> serde_json::Value {
    let read = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    read.filter(|v| v.is_object()).unwrap_or_else(|| serde_json::json!({}))
}

/// Where the pack in `dir` is from, and who made it, when that was noted.
pub fn source_of(dir: &Path) -> (Option<crate::library::SkinSource>, Option<String>) {
    let about = about_of(&dir.join(PACK_FILE));
    (serde_json::from_value(about["source"].clone()).ok(), about["author"].as_str().map(str::to_owned))
}

/// The files of the pack in `dir`: each with its path below it and its size.
pub fn files_of(dir: &Path) -> Vec<(PathBuf, String, u64)> {
    let mut out = Vec::new();
    folder_textures(dir, "", &mut out);
    out.iter_mut().for_each(|f| f.1 = f.1.trim_start_matches('/').to_owned());
    out.sort();
    out
}

/// Nothing to import.
pub const NO_TEXTURES: &str = "No textures found.";

/// A loose texture, not a folder or an archive of them.
pub fn is_texture_file(path: &Path) -> bool {
    is_texture(&path.to_string_lossy()) && !is_dir(path)
}

/// A texture as Dolphin names it (`tex1_...`), a .png or .dds.
pub(crate) fn is_texture(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    name.starts_with("tex1_") && (name.ends_with(".dds") || name.ends_with(".png"))
}

/// Where a texture of a pack goes in it: its path below the pack's `Load/Textures/<game>` when it has
/// one. None for a name that would leave the folder, or that Windows can't have.
fn place_in_pack(path: &str) -> Option<PathBuf> {
    let parts: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect();
    let from = parts.iter().rposition(|p| p.eq_ignore_ascii_case("textures")).map_or(0, |i| i + 1);
    let from = parts[from..].iter().position(|p| p.to_ascii_uppercase().starts_with("RSB")).map_or(from, |i| from + i + 1);
    let parts = parts.get(from..).filter(|p| !p.is_empty()).unwrap_or(&parts[parts.len().saturating_sub(1)..]);
    let bad = |p: &&str| *p == ".." || p.ends_with(['.', ' ']) || p.chars().any(|c| (c as u32) < 32 || "<>:\"|?*".contains(c));
    if parts.is_empty() || parts.iter().any(bad) {
        return None;
    }
    Some(parts.iter().collect())
}

struct Writer<'a> {
    dir: &'a Path,
    written: u64,
}

impl Writer<'_> {
    fn put(&mut self, path: &str, data: &mut dyn Read, size: u64) -> Result<(), String> {
        let Some(rel) = place_in_pack(path) else { return Ok(()) };
        if size > MAX_TEXTURE {
            return Err("The file is too large.".into());
        }
        let to = self.dir.join(rel);
        // (Two of one name, "a/b/tex1_x" and "a\b\tex1_x": the first stays.)
        if ppo_common::fs_stat::exists(&to) {
            return Ok(());
        }
        ppo_common::fs_stat::create_dir_all(to.parent().unwrap_or(self.dir)).map_err(|e| e.to_string())?;
        let mut out = std::fs::File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?;
        let got = std::io::copy(&mut data.take(size + 1), &mut out).map_err(|e| format!("{path}: {e}"))?;
        if got != size {
            return Err(format!("The archive is damaged ({path})."));
        }
        self.written += 1;
        Ok(())
    }
}

/// The textures under `dir` and their size.
fn folder_textures(dir: &Path, base: &str, out: &mut Vec<(PathBuf, String, u64)>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let rel = format!("{base}/{}", e.file_name().to_string_lossy());
        match e.file_type() {
            Ok(t) if t.is_dir() => folder_textures(&e.path(), &rel, out),
            Ok(t) if t.is_file() && is_texture(&rel) => out.push((e.path(), rel, e.metadata().map_or(0, |m| m.len()))),
            _ => {}
        }
    }
}

/// A zip's entries, read from the file (a pack is hundreds of MB).
fn zip_directory(file: &mut std::fs::File) -> Result<Vec<ZipEntry>, String> {
    let bad = || "The archive is damaged or not a zip.".to_string();
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let tail = len.min(22 + 65535);
    let mut end = vec![0; tail as usize];
    file.seek(SeekFrom::Start(len - tail)).and_then(|_| file.read_exact(&mut end)).map_err(|e| e.to_string())?;
    let at = (0..end.len().saturating_sub(21)).rev().find(|&i| end[i..i + 4] == [0x50, 0x4b, 5, 6]).ok_or_else(bad)?;
    let n32 = |i: usize| u64::from(u32::from_le_bytes([end[at + i], end[at + i + 1], end[at + i + 2], end[at + i + 3]]));
    let count = u64::from(u16::from_le_bytes([end[at + 10], end[at + 11]]));
    let (size, offset) = (n32(12), n32(16));
    if offset + size > len || size > 64 << 20 {
        return Err(bad());
    }
    let mut dir = vec![0; size as usize];
    file.seek(SeekFrom::Start(offset)).and_then(|_| file.read_exact(&mut dir)).map_err(|e| e.to_string())?;
    parse_central_directory(&dir, count).map_err(|e| e.message)
}

/// The textures of a zip; false when it has none itself, but archives that may.
fn from_zip(file: &mut std::fs::File, room: &dyn Fn(u64) -> Result<(), String>, w: &mut Writer) -> Result<bool, String> {
    let all = zip_directory(file)?;
    let archives = all.iter().any(|e| ppo_mod_pack::archive::is_archive_name(&e.name));
    let entries: Vec<ZipEntry> = all.into_iter().filter(|e| is_texture(&e.name) && readable_method(e.method)).collect();
    if entries.is_empty() && archives {
        return Ok(false);
    }
    room(entries.iter().map(|e| e.size).sum())?;
    for e in entries {
        let mut head = [0u8; 30];
        file.seek(SeekFrom::Start(e.offset)).and_then(|_| file.read_exact(&mut head)).map_err(|err| err.to_string())?;
        let skip = i64::from(u16::from_le_bytes([head[26], head[27]])) + i64::from(u16::from_le_bytes([head[28], head[29]]));
        file.seek(SeekFrom::Current(skip)).map_err(|err| err.to_string())?;
        let packed = std::io::BufReader::new((&mut *file).take(e.compressed_size));
        match e.method {
            0 => w.put(&e.name, &mut { packed }, e.size)?,
            _ => w.put(&e.name, &mut flate2::read::DeflateDecoder::new(packed), e.size)?,
        }
    }
    Ok(true)
}

/// A pack's name as a folder name; ` 2`, ` 3` when there is one.
fn free_name(user: &str, folder: &str, name: &str) -> Result<String, String> {
    let clean: String = name.chars().map(|c| if (c as u32) < 32 || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(80).collect();
    let base = clean.trim().trim_matches('.').trim();
    let base = if base.is_empty() { "Textures" } else { base };
    let taken = |name: &str| places(user, folder, name).is_ok_and(|(a, b)| ppo_common::fs_stat::exists(a) || ppo_common::fs_stat::exists(b));
    (1..1000).map(|i| if i == 1 { base.to_owned() } else { format!("{base} {i}") }).find(|n| !taken(n)).ok_or_else(|| "No such texture pack".into())
}

/// Copies the textures of `from` (a folder, a zip, RAR or 7z; or loose ones) in as a pack of `build`: its name,
/// `name` or what they came in. `room` says whether that many bytes fit. The pack is there whole or not at all.
pub fn import(user: &str, build: &str, from: &[PathBuf], name: Option<&str>, room: &dyn Fn(u64) -> Result<(), String>) -> Result<String, String> {
    let folder = texture_folder(build);
    let all = from;
    let from: &Path = from.first().ok_or(NO_TEXTURES)?;
    let loose = is_texture_file(from);
    let came_in = if loose { from.parent().and_then(Path::file_name) } else if is_dir(from) { from.file_name() } else { from.file_stem() };
    let name = free_name(user, &folder, name.unwrap_or(&came_in.unwrap_or_default().to_string_lossy()))?;
    let (there, _) = places(user, &folder, &name)?;
    let part = off_dir(user).join(&folder).join(format!(".{name}"));
    let _ = std::fs::remove_dir_all(&part);
    ppo_common::fs_stat::create_dir_all(&part).map_err(|e| e.to_string())?;
    let mut w = Writer { dir: &part, written: 0 };
    let made = (|| {
        if loose || is_dir(from) {
            let mut files = Vec::new();
            if loose {
                let size = |p: &Path| ppo_common::fs_stat::metadata(p).map_or(0, |m| m.len());
                files.extend(all.iter().map(|p| (p.clone(), p.file_name().unwrap_or_default().to_string_lossy().into_owned(), size(p))));
            } else {
                folder_textures(from, "", &mut files);
            }
            room(files.iter().map(|f| f.2).sum())?;
            for (path, rel, size) in files {
                w.put(&rel, &mut std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?, size)?;
            }
        } else {
            let mut file = std::fs::File::open(from).map_err(|e| format!("{}: {e}", from.display()))?;
            let mut head = [0u8; 8];
            let _ = file.read(&mut head).map_err(|e| e.to_string())?;
            let zip = ppo_mod_pack::archive::format_of(&head) == ppo_mod_pack::archive::Format::Zip;
            if !zip || !from_zip(&mut file, room, &mut w)? {
                if file.metadata().map_err(|e| e.to_string())?.len() > MEMORY.max_archive {
                    return Err("The file is too large.".into());
                }
                let bytes = std::fs::read(from).map_err(|e| e.to_string())?;
                let name = from.file_name().unwrap_or_default().to_string_lossy();
                let read = ppo_mod_pack::archive::read(&bytes, &name, &|p, _| is_texture(p), MEMORY)?;
                room(read.entries.iter().map(|e| e.data.len() as u64).sum())?;
                for e in read.entries {
                    w.put(&e.path, &mut e.data.as_slice(), e.data.len() as u64)?;
                }
            }
        }
        if w.written == 0 {
            return Err(NO_TEXTURES.into());
        }
        let about = serde_json::json!({ "from": from.file_name().unwrap_or_default().to_string_lossy(), "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true) });
        std::fs::write(part.join(PACK_FILE), about.to_string()).map_err(|e| e.to_string())?;
        ppo_common::fs_stat::create_dir_all(there.parent().unwrap_or(&there)).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &there).map_err(|e| format!("{}: {e}", there.display()))
    })();
    if made.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    made.map(|()| name)
}

/// The folders of textures each build's card shows, for EmissaryRecomp (its `BRAWL_TEXTURE_FOLDERS`): a
/// line per folder, `<card>\t<folder>`, the first found of a texture shown; no card, every build.
pub fn texture_folders(user: &str, builds: &[BuildCard]) -> String {
    let mut out = String::new();
    for b in builds {
        let dir = on_dir(user).join(texture_folder(&b.id));
        if is_dir(&dir) {
            out += &format!("{}\t{}\n", b.card.display(), dir.display());
        }
    }
    let shared = on_dir(user).join(SHARED);
    if is_dir(&shared) {
        out += &format!("\t{}\n", shared.display());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::online::testing::temp_dir;
    use std::io::Write;

    const FIT: &dyn Fn(u64) -> Result<(), String> = &|_| Ok(());

    fn put(path: PathBuf, data: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, data).unwrap();
    }

    /// A zip of these files, deflated.
    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut dir) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(data).unwrap();
            let packed = enc.finish().unwrap();
            let crc = crc32fast::hash(data);
            let at = out.len() as u32;
            let mut fields = Vec::new();
            fields.extend([20, 0, 0, 0, 8, 0, 0, 0, 0, 0]);
            fields.extend(crc.to_le_bytes());
            fields.extend((packed.len() as u32).to_le_bytes());
            fields.extend((data.len() as u32).to_le_bytes());
            fields.extend((name.len() as u16).to_le_bytes());
            fields.extend([0, 0]);
            out.extend(b"PK\x03\x04");
            out.extend(&fields);
            out.extend(name.as_bytes());
            out.extend(packed);
            dir.extend(b"PK\x01\x02\x14\x00");
            dir.extend(&fields);
            dir.extend([0; 10]);
            dir.extend(at.to_le_bytes());
            dir.extend(name.as_bytes());
        }
        let at = out.len() as u32;
        let n = (files.len() as u16).to_le_bytes();
        out.extend(&dir);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend(n);
        out.extend(n);
        out.extend((dir.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    #[test]
    fn a_zip_becomes_a_pack_with_a_switch() {
        let dir = temp_dir("texture-pack-zip");
        let user = dir.join("User").to_string_lossy().into_owned();
        let file = dir.join("My pack.zip");
        put(file.clone(), &zip(&[
            ("My pack/Load/Textures/RSBE01/hud/tex1_8x8_aa_14.dds", b"one"),
            ("My pack/readme.txt", b"no"),
            ("My pack/Load/Textures/RSBE01/../../../tex1_8x8_bb_14.dds", b"out"),
        ]));
        let name = import(&user, "pplus", std::slice::from_ref(&file), None, FIT).unwrap();
        assert_eq!(name, "My pack");
        let on = on_dir(&user).join("RSBE01-pplus").join("My pack");
        assert_eq!(std::fs::read(on.join("hud").join("tex1_8x8_aa_14.dds")).unwrap(), b"one");
        let packs = list(&user, true);
        assert_eq!((packs.len(), packs[0].files, packs[0].size, packs[0].enabled, packs[0].own), (1, 1, 3, true, true));
        assert!(!list(&user, false)[0].enabled);
        // Off: nothing left where the games read, and on again.
        move_pack(&user, "RSBE01-pplus", "My pack", false).unwrap();
        assert!(!is_dir(&on) && !list(&user, true)[0].enabled);
        move_pack(&user, "RSBE01-pplus", "My pack", true).unwrap();
        assert!(list(&user, true)[0].enabled);
        // The same again is a second pack.
        assert_eq!(import(&user, "pplus", std::slice::from_ref(&file), None, FIT).unwrap(), "My pack 2");
        remove(&user, "RSBE01-pplus", "My pack").unwrap();
        assert_eq!(list(&user, true).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_zip_in_a_zip_is_a_pack_too() {
        let dir = temp_dir("texture-pack-zip-in-zip");
        let user = dir.join("User").to_string_lossy().into_owned();
        let pack = zip(&[("hud/tex1_8x8_aa_14.dds", b"one")]);
        put(dir.join("download.zip"), &zip(&[("Pack.zip", &pack)]));
        put(dir.join("nothing.zip"), &zip(&[("Pack.zip", &zip(&[("readme.txt", b"no")]))]));
        assert_eq!(import(&user, "pplus", &[dir.join("download.zip")], None, FIT).unwrap(), "download");
        assert_eq!(list(&user, true)[0].files, 1);
        assert_eq!(import(&user, "pplus", &[dir.join("nothing.zip")], None, FIT).unwrap_err(), NO_TEXTURES);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_is_copied_and_one_without_textures_is_refused() {
        let dir = temp_dir("texture-pack-folder");
        let user = dir.join("User").to_string_lossy().into_owned();
        put(dir.join("Pack").join("a").join("tex1_8x8_aa_14.png"), b"png");
        put(dir.join("Empty").join("picture.png"), b"png");
        assert_eq!(import(&user, "cobalt-x", &[dir.join("Pack")], None, FIT).unwrap(), "Pack");
        assert!(ppo_common::fs_stat::is_file(on_dir(&user).join("RSBE01-cobalt-x").join("Pack").join("a").join("tex1_8x8_aa_14.png")));
        assert_eq!(import(&user, "pplus", &[dir.join("Empty")], None, FIT).unwrap_err(), "No textures found.");
        assert_eq!(import(&user, "pplus", &[dir.join("Pack")], None, &|_| Err("full".into())).unwrap_err(), "full");
        // Neither left anything behind.
        assert_eq!(list(&user, true).len(), 1);
        assert_eq!(measure(&off_dir(&user)), (0, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_the_player_put_there_by_hand_is_switched_and_never_deleted() {
        let dir = temp_dir("texture-pack-shared");
        let user = dir.join("User").to_string_lossy().into_owned();
        put(on_dir(&user).join(SHARED).join("tex1_8x8_aa_14.png"), b"png");
        put(dir.join("Pack").join("tex1_8x8_bb_14.png"), b"png");
        import(&user, "pplus", &[dir.join("Pack")], None, FIT).unwrap();
        let shared = list(&user, false).into_iter().find(|p| p.folder == SHARED).unwrap();
        assert_eq!((shared.build.as_str(), shared.own, shared.enabled), ("", false, false));
        // Dolphin's setting goes on for the pack: what it kept off stays off.
        keep_others_off(&user, "RSBE01-pplus", "Pack").unwrap();
        let on: Vec<_> = list(&user, true).into_iter().filter(|p| p.enabled).map(|p| p.name).collect();
        assert_eq!(on, ["Pack"]);
        remove(&user, SHARED, SHARED).unwrap();
        assert!(ppo_common::fs_stat::is_file(off_dir(&user).join(SHARED).join("tex1_8x8_aa_14.png")));
        assert!(remove(&user, "RSBE01-pplus", "..").is_err());
        assert!(move_pack(&user, "RSBE01-..\\x", "Pack", false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn packs_another_tool_adds_while_the_shared_folder_is_off_join_it() {
        let dir = temp_dir("texture-pack-merge");
        let user = dir.join("User").to_string_lossy().into_owned();
        let on = on_dir(&user).join(SHARED);
        put(on.join("Tool pack").join("tex1_8x8_aa_14.png"), b"one");
        move_pack(&user, SHARED, SHARED, false).unwrap();
        put(on.join("Tool pack").join("tex1_8x8_bb_14.png"), b"two");
        put(on.join("New pack").join("tex1_8x8_cc_14.png"), b"three");
        move_pack(&user, SHARED, SHARED, true).unwrap();
        assert_eq!(measure(&on).0, 3);
        assert!(!is_dir(&off_dir(&user).join(SHARED)));
        // Off and on again with one file in both places: neither is lost.
        move_pack(&user, SHARED, SHARED, false).unwrap();
        put(on.join("Tool pack").join("tex1_8x8_aa_14.png"), b"newer");
        assert!(move_pack(&user, SHARED, SHARED, true).unwrap_err().contains("is there already"));
        assert_eq!(std::fs::read(on.join("Tool pack").join("tex1_8x8_aa_14.png")).unwrap(), b"newer");
        assert_eq!((measure(&on).0, measure(&off_dir(&user)).0), (3, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_recomp_gets_each_cards_folder() {
        let dir = temp_dir("texture-folders");
        let user = dir.join("User").to_string_lossy().into_owned();
        put(on_dir(&user).join("RSBE01-pplus").join("x").join("tex1_a.png"), b"x");
        put(on_dir(&user).join(SHARED).join("tex1_b.png"), b"x");
        let build = |id: &str| BuildCard { id: id.into(), name: id.into(), card: format!("D:/{id}/sd.raw").into(), folder: id.into() };
        let text = texture_folders(&user, &[build("pplus"), build("cobalt-x")]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("D:/pplus/sd.raw\t") && lines[0].ends_with("RSBE01-pplus"));
        assert!(lines[1].starts_with('\t') && lines[1].ends_with(SHARED));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
