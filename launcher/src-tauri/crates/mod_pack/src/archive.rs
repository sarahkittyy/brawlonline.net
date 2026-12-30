//! Archives as mods are published, read in memory (docs/design/skins-library.md §10.2): zip (stored
//! and deflated entries), RAR 1.5-4.x and RAR 5 (`rar-reader`, a port of libarchive's readers,
//! BSD-2-Clause) and 7z (`sevenz-rust2`, Apache-2.0), or one bare file. Both libraries are
//! compatible with the launcher's GPL-3.0; the unRAR source and anything under its license are not
//! used.
//!
//! An archive is hostile data: nothing is written to disk, names are only matched (never used as
//! paths), only the entries `want` asks for are unpacked, and every size is held to [`Limits`]
//! before and while it is unpacked. An archive inside the archive is read too, one level deep (packs
//! sometimes ship a zip per build inside a rar); an archive that is all another one holds is read as that
//! other one (some are zipped twice).

use std::io::{Cursor, Read};

/// What one read may take.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The archive itself, and those in it together.
    pub max_archive: u64,
    /// One entry unpacked.
    pub max_entry: u64,
    /// Everything unpacked from one archive together, but the archives in it.
    pub max_total: u64,
    /// Entries listed.
    pub max_entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_archive: 256 << 20, max_entry: 32 << 20, max_total: 256 << 20, max_entries: 20_000 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Zip,
    Rar,
    #[serde(rename = "7z")]
    SevenZip,
    /// Not an archive: the file itself.
    File,
}

/// One file of an archive, unpacked. `path` uses `/` and is only ever matched.
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: String,
    pub data: Vec<u8>,
}

/// An entry that was listed but not unpacked (not wanted, or refused).
#[derive(Clone, Debug, serde::Serialize)]
pub struct Skipped {
    pub path: String,
    pub size: u64,
    /// Why, when it was wanted but could not be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Default)]
pub struct Archive {
    pub entries: Vec<Entry>,
    pub skipped: Vec<Skipped>,
    /// The formats read, the outer one first.
    pub formats: Vec<Format>,
}

/// The format of `bytes` by its first bytes.
pub fn format_of(bytes: &[u8]) -> Format {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        Format::Zip
    } else if bytes.starts_with(b"Rar!\x1a\x07") {
        Format::Rar
    } else if bytes.starts_with(b"7z\xbc\xaf\x27\x1c") {
        Format::SevenZip
    } else {
        Format::File
    }
}

/// Whether `path` is named as an archive that can be read.
pub fn is_archive_name(path: &str) -> bool {
    let low = path.to_lowercase();
    low.ends_with(".zip") || low.ends_with(".rar") || low.ends_with(".7z")
}

/// Reads `bytes` (named `name`, for a bare file): the entries `want(path, size)` asks for, unpacked.
/// Archives inside it are read when `want` asks for them by their own name (or always, when they end
/// in .zip/.rar/.7z), one level deep, not counting one wrapper around everything.
pub fn read(bytes: &[u8], name: &str, want: &dyn Fn(&str, u64) -> bool, limits: Limits) -> Result<Archive, String> {
    if bytes.len() as u64 > limits.max_archive {
        return Err("The file is too large.".into());
    }
    let mut out = Archive::default();
    let mut total = Total::default();
    read_level(bytes, name, want, limits, &mut out, &mut total, Level::Outer)?;
    Ok(out)
}

/// Which archive is being read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    /// The file itself.
    Outer,
    /// The only thing in it: read as if it were the file.
    Wrapped,
    /// One among other things; those in it are not read.
    Inner,
}

fn read_level(
    bytes: &[u8],
    name: &str,
    want: &dyn Fn(&str, u64) -> bool,
    limits: Limits,
    out: &mut Archive,
    total: &mut Total,
    level: Level,
) -> Result<(), String> {
    let format = format_of(bytes);
    out.formats.push(format);
    let inner_want = |path: &str, size: u64| want(path, size) || (level != Level::Inner && is_archive_name(path));
    let found = match format {
        Format::File => {
            if want(name, bytes.len() as u64) {
                vec![Entry { path: name.replace('\\', "/"), data: bytes.to_vec() }]
            } else {
                out.skipped.push(Skipped { path: name.to_owned(), size: bytes.len() as u64, error: None });
                vec![]
            }
        }
        Format::Zip => read_zip(bytes, &inner_want, limits, total, &mut out.skipped)?,
        Format::Rar => read_rar(bytes, &inner_want, limits, total, &mut out.skipped)?,
        Format::SevenZip => read_7z(bytes, &inner_want, limits, total, &mut out.skipped)?,
    };
    let next = if level == Level::Outer && found.len() == 1 && out.skipped.is_empty() { Level::Wrapped } else { Level::Inner };
    for e in found {
        let nested = format != Format::File && level != Level::Inner && format_of(&e.data) != Format::File && is_archive_name(&e.path);
        if nested {
            let mut inner = Archive::default();
            match read_level(&e.data, &e.path, want, limits, &mut inner, total, next) {
                Ok(()) => {
                    let prefix = e.path.clone();
                    out.entries.extend(inner.entries.into_iter().map(|i| Entry { path: format!("{prefix}/{}", i.path), data: i.data }));
                    out.skipped.extend(inner.skipped.into_iter().map(|s| Skipped { path: format!("{prefix}/{}", s.path), ..s }));
                    for f in inner.formats {
                        if !out.formats.contains(&f) {
                            out.formats.push(f);
                        }
                    }
                }
                Err(error) => out.skipped.push(Skipped { path: e.path, size: e.data.len() as u64, error: Some(error) }),
            }
        } else if want(&e.path, e.data.len() as u64) {
            out.entries.push(e);
        }
    }
    Ok(())
}

/// What was unpacked so far.
#[derive(Default)]
struct Total {
    files: u64,
    /// The archives in it: each is as large as the many files it holds, and none of those itself.
    archives: u64,
}

/// Counts the entry `path` against the limits before it is unpacked.
fn budget(path: &str, size: u64, limits: Limits, total: &mut Total) -> Result<(), String> {
    let (one, all, so_far) = if is_archive_name(path) {
        (limits.max_archive, limits.max_archive, &mut total.archives)
    } else {
        (limits.max_entry, limits.max_total, &mut total.files)
    };
    if size > one {
        return Err("too large".into());
    }
    if *so_far + size > all {
        return Err("the archive unpacks to too much".into());
    }
    *so_far += size;
    Ok(())
}

fn u16_at(b: &[u8], at: usize) -> u64 {
    u64::from(u16::from_le_bytes([b[at], b[at + 1]]))
}

fn u32_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]))
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap_or_default())
}

struct ZipEntry {
    name: String,
    method: u64,
    flags: u64,
    crc: u32,
    packed: u64,
    size: u64,
    offset: u64,
}

fn zip_list(zip: &[u8], limits: Limits) -> Result<Vec<ZipEntry>, String> {
    let bad = || "The archive is damaged.".to_string();
    if zip.len() < 22 {
        return Err(bad());
    }
    let from = zip.len().saturating_sub(22 + 65535);
    let eocd = (from..=zip.len() - 22).rev().find(|&i| u32_at(zip, i) == 0x0605_4b50).ok_or_else(bad)?;
    let count = u16_at(zip, eocd + 10) as usize;
    if count > limits.max_entries {
        return Err("The archive has too many files.".into());
    }
    let size = u32_at(zip, eocd + 12) as usize;
    let offset = u32_at(zip, eocd + 16) as usize;
    let dir = zip.get(offset..offset.checked_add(size).ok_or_else(bad)?).ok_or_else(bad)?;
    let mut at = 0usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if at + 46 > dir.len() || u32_at(dir, at) != 0x0201_4b50 {
            return Err(bad());
        }
        let name_len = u16_at(dir, at + 28) as usize;
        let extra_len = u16_at(dir, at + 30) as usize;
        let comment_len = u16_at(dir, at + 32) as usize;
        let end = at + 46 + name_len + extra_len + comment_len;
        if end > dir.len() {
            return Err(bad());
        }
        let mut e = ZipEntry {
            name: String::from_utf8_lossy(&dir[at + 46..at + 46 + name_len]).replace('\\', "/"),
            method: u16_at(dir, at + 10),
            flags: u16_at(dir, at + 8),
            crc: u32_at(dir, at + 16) as u32,
            packed: u32_at(dir, at + 20),
            size: u32_at(dir, at + 24),
            offset: u32_at(dir, at + 42),
        };
        // Zip64: the values written as 0xFFFFFFFF follow in the 0x0001 extra field, in this order.
        let mut extra = &dir[at + 46 + name_len..at + 46 + name_len + extra_len];
        while extra.len() >= 4 {
            let (id, len) = (u16_at(extra, 0), u16_at(extra, 2) as usize);
            let body = extra.get(4..4 + len).unwrap_or_default();
            if id == 1 {
                let mut p = 0;
                for v in [&mut e.size, &mut e.packed, &mut e.offset] {
                    if *v == 0xffff_ffff && p + 8 <= body.len() {
                        *v = u64_at(body, p);
                        p += 8;
                    }
                }
            }
            extra = extra.get(4 + len..).unwrap_or_default();
        }
        out.push(e);
        at = end;
    }
    Ok(out)
}

fn zip_entry(zip: &[u8], e: &ZipEntry) -> Result<Vec<u8>, String> {
    let bad = || "damaged".to_string();
    if e.flags & 1 != 0 {
        return Err("encrypted".into());
    }
    let at = usize::try_from(e.offset).map_err(|_| bad())?;
    if zip.len() < at + 30 || u32_at(zip, at) != 0x0403_4b50 {
        return Err(bad());
    }
    let start = at + 30 + u16_at(zip, at + 26) as usize + u16_at(zip, at + 28) as usize;
    let end = start.checked_add(usize::try_from(e.packed).map_err(|_| bad())?).ok_or_else(bad)?;
    let raw = zip.get(start..end).ok_or_else(bad)?;
    let data = match e.method {
        0 => raw.to_vec(),
        8 => {
            let mut out = Vec::with_capacity(e.size as usize);
            flate2::read::DeflateDecoder::new(raw).take(e.size + 1).read_to_end(&mut out).map_err(|_| bad())?;
            out
        }
        m => return Err(format!("packed with method {m}")),
    };
    if data.len() as u64 != e.size || crc32fast::hash(&data) != e.crc {
        return Err(bad());
    }
    Ok(data)
}

fn read_zip(
    zip: &[u8],
    want: &dyn Fn(&str, u64) -> bool,
    limits: Limits,
    total: &mut Total,
    skipped: &mut Vec<Skipped>,
) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for e in zip_list(zip, limits)? {
        if e.name.ends_with('/') {
            continue;
        }
        if !want(&e.name, e.size) {
            skipped.push(Skipped { path: e.name, size: e.size, error: None });
            continue;
        }
        match budget(&e.name, e.size, limits, total).and_then(|()| zip_entry(zip, &e)) {
            Ok(data) => out.push(Entry { path: e.name, data }),
            Err(error) => skipped.push(Skipped { path: e.name, size: e.size, error: Some(error) }),
        }
    }
    Ok(out)
}

fn read_rar(
    bytes: &[u8],
    want: &dyn Fn(&str, u64) -> bool,
    limits: Limits,
    total: &mut Total,
    skipped: &mut Vec<Skipped>,
) -> Result<Vec<Entry>, String> {
    let mut rar_limits = rar_reader::Limits::default();
    // (`budget` tells the archives in it from its files.)
    rar_limits.max_entry_size = limits.max_entry.max(limits.max_archive);
    rar_limits.max_total_size = limits.max_total.saturating_add(limits.max_archive);
    rar_limits.max_entries = u32::try_from(limits.max_entries).unwrap_or(u32::MAX);
    let mut archive = rar_reader::Archive::with_limits(Cursor::new(bytes), rar_limits).map_err(|e| format!("The archive can't be read: {e}"))?;
    let mut out = Vec::new();
    for index in 0..archive.entries().len() {
        let entry = &archive.entries()[index];
        if !entry.is_file() {
            continue;
        }
        let path = match entry.sanitized_path() {
            Ok(p) => p.replace('\\', "/"),
            Err(_) => continue,
        };
        let size = entry.size;
        if !want(&path, size) {
            skipped.push(Skipped { path, size, error: None });
            continue;
        }
        let read = budget(&path, size, limits, total).and_then(|()| archive.extract_to_vec(index).map_err(|e| e.to_string()));
        match read {
            Ok(data) => out.push(Entry { path, data }),
            Err(error) => skipped.push(Skipped { path, size, error: Some(error) }),
        }
    }
    Ok(out)
}

fn read_7z(
    bytes: &[u8],
    want: &dyn Fn(&str, u64) -> bool,
    limits: Limits,
    total: &mut Total,
    skipped: &mut Vec<Skipped>,
) -> Result<Vec<Entry>, String> {
    use sevenz_rust2::{ArchiveReader, Password};
    let mut reader = ArchiveReader::new_with_memory_limit(Cursor::new(bytes), Password::empty(), 320 * 1024)
        .map_err(|e| format!("The archive can't be read: {e}"))?;
    if reader.archive().files.len() > limits.max_entries {
        return Err("The archive has too many files.".into());
    }
    let mut out = Vec::new();
    let mut over = false;
    reader
        .for_each_entries(|entry, data| {
            if entry.is_directory() || !entry.has_stream() {
                return Ok(true);
            }
            let path = entry.name().replace('\\', "/");
            let size = entry.size;
            if !want(&path, size) {
                skipped.push(Skipped { path, size, error: None });
                // (Solid blocks: the reader drains what is left unread.)
                return Ok(true);
            }
            if let Err(error) = budget(&path, size, limits, total) {
                over = true;
                skipped.push(Skipped { path, size, error: Some(error) });
                return Ok(true);
            }
            let mut buf = Vec::with_capacity(size as usize);
            data.take(size + 1).read_to_end(&mut buf)?;
            if buf.len() as u64 != size {
                skipped.push(Skipped { path, size, error: Some("damaged".into()) });
            } else {
                out.push(Entry { path, data: buf });
            }
            Ok(true)
        })
        .map_err(|e| format!("The archive can't be read: {e}"))?;
    let _ = over;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zip of `(name, data, deflated)` entries, written by hand.
    pub fn zip_of(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut dir = Vec::new();
        for (name, data, deflate) in entries {
            let packed = if *deflate {
                let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
                std::io::Write::write_all(&mut enc, data).unwrap();
                enc.finish().unwrap()
            } else {
                data.to_vec()
            };
            let crc = crc32fast::hash(data);
            let method: u16 = if *deflate { 8 } else { 0 };
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&packed);
            dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            dir.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            dir.extend_from_slice(&method.to_le_bytes());
            dir.extend_from_slice(&[0; 4]);
            dir.extend_from_slice(&crc.to_le_bytes());
            dir.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            dir.extend_from_slice(&(data.len() as u32).to_le_bytes());
            dir.extend_from_slice(&(name.len() as u16).to_le_bytes());
            dir.extend_from_slice(&[0; 12]);
            dir.extend_from_slice(&offset.to_le_bytes());
            dir.extend_from_slice(name.as_bytes());
        }
        let at = out.len() as u32;
        let n = entries.len() as u16;
        out.extend_from_slice(&dir);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
        out.extend_from_slice(&at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    fn pacs(path: &str, _: u64) -> bool {
        path.to_lowercase().ends_with(".pac")
    }

    #[test]
    fn reads_the_wanted_entries_of_a_zip() {
        let zip = zip_of(&[("a/FitMarioX.pac", b"ARC costume", true), ("readme.txt", b"hi", false), ("b/FitFox01.pac", b"stored", false)]);
        let a = read(&zip, "x.zip", &pacs, Limits::default()).unwrap();
        assert_eq!(a.formats, vec![Format::Zip]);
        let names: Vec<_> = a.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(names, ["a/FitMarioX.pac", "b/FitFox01.pac"]);
        assert_eq!(a.entries[0].data, b"ARC costume");
        assert_eq!(a.skipped.len(), 1);
    }

    #[test]
    fn reads_a_zip_inside_a_zip() {
        let inner = zip_of(&[("FitMarioY.pac", b"inner", true)]);
        let outer = zip_of(&[("P+ version.zip", &inner, false), ("FitMarioZ.pac", b"outer", false)]);
        let a = read(&outer, "x.zip", &pacs, Limits::default()).unwrap();
        let names: Vec<_> = a.entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(names, ["P+ version.zip/FitMarioY.pac", "FitMarioZ.pac"]);
    }

    #[test]
    fn a_wrapper_is_no_level() {
        let build = zip_of(&[("FitMarioY.pac", b"inner", true)]);
        let pack = zip_of(&[("P+ version.zip", &build, false), ("FitMarioZ.pac", b"outer", false)]);
        let names = |zip: &[u8]| -> Vec<String> {
            read(zip, "download.zip", &pacs, Limits::default()).unwrap().entries.into_iter().map(|e| e.path).collect()
        };
        let copy = zip_of(&[("download/", b"", false), ("download/Pack.zip", &pack, false)]);
        assert_eq!(names(&copy), ["download/Pack.zip/P+ version.zip/FitMarioY.pac", "download/Pack.zip/FitMarioZ.pac"]);
        // Only one wrapper, and only when there is nothing beside it.
        assert_eq!(names(&zip_of(&[("a.zip", &zip_of(&[("b.zip", &pack, false)]), false)])), ["a.zip/b.zip/FitMarioZ.pac"]);
        assert_eq!(names(&zip_of(&[("Pack.zip", &pack, false), ("readme.txt", b"hi", false)])), ["Pack.zip/FitMarioZ.pac"]);
    }

    #[test]
    fn holds_entries_to_the_limits() {
        let zip = zip_of(&[("FitMarioX.pac", &[7u8; 5000], true), ("FitMarioY.pac", &[1u8; 10], false)]);
        let a = read(&zip, "x.zip", &pacs, Limits { max_entry: 4096, ..Limits::default() }).unwrap();
        assert_eq!(a.entries.len(), 1);
        assert_eq!(a.skipped[0].error.as_deref(), Some("too large"));
        let a = read(&zip, "x.zip", &pacs, Limits { max_total: 4000, ..Limits::default() }).unwrap();
        assert_eq!(a.entries.len(), 1);
    }

    #[test]
    fn an_archive_inside_is_not_held_to_the_size_of_a_file() {
        let limits = Limits { max_archive: 20_000, max_entry: 4096, max_total: 9000, ..Limits::default() };
        let pack = zip_of(&[("FitMarioX.pac", &[7u8; 4000], false), ("FitMarioY.pac", &[1u8; 4000], false)]);
        let a = read(&zip_of(&[("Pack.zip", &pack, false)]), "download.zip", &pacs, limits).unwrap();
        assert_eq!((a.entries.len(), a.skipped.len()), (2, 0));
        // Those inside together are held to what one archive is.
        let a = read(&zip_of(&[("1.zip", &pack, true), ("2.zip", &pack, true), ("3.zip", &pack, true)]), "x.zip", &pacs, limits).unwrap();
        assert!(a.skipped.iter().any(|s| s.path == "3.zip" && s.error.is_some()));
    }

    #[test]
    fn a_damaged_entry_is_skipped_not_trusted() {
        let mut zip = zip_of(&[("FitMarioX.pac", b"0123456789", false)]);
        let at = zip.windows(10).position(|w| w == b"0123456789").unwrap();
        zip[at] = b'X';
        let a = read(&zip, "x.zip", &pacs, Limits::default()).unwrap();
        assert!(a.entries.is_empty());
        assert_eq!(a.skipped[0].error.as_deref(), Some("damaged"));
    }

    #[test]
    fn a_bare_file_is_itself() {
        let a = read(b"\x11\x00\x10\x00", "FitMario07.pcs", &|_, _| true, Limits::default()).unwrap();
        assert_eq!(a.formats, vec![Format::File]);
        assert_eq!(a.entries[0].path, "FitMario07.pcs");
    }

    #[test]
    fn knows_the_formats() {
        assert_eq!(format_of(b"Rar!\x1a\x07\x01\x00"), Format::Rar);
        assert_eq!(format_of(b"Rar!\x1a\x07\x00"), Format::Rar);
        assert_eq!(format_of(b"7z\xbc\xaf\x27\x1c\x00\x04"), Format::SevenZip);
        assert_eq!(format_of(b"PK\x03\x04"), Format::Zip);
        assert!(read(b"Rar!\x1a\x07\x01\x00garbage", "x.rar", &|_, _| true, Limits::default()).is_err());
    }
}
