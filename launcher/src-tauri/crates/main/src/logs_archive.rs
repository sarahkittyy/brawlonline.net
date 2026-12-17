//! Which files a logs zip has, and the zip itself as yazl 3.3.1 writes it
//! (the records, their fields and their order; the compressed bytes are a deflate stream of the
//! same data, not zlib's own bytes: README.md).

use crate::error::{MainError, MainResult};
use crate::js_regex::is_space;
use crate::node_stat::{mtime_date_ms, mtime_ms};
use ppo_common::node_error::NodeError;
use ppo_dolphin_base::node_path;
use regex::Regex;
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::{Arc, OnceLock};

/// The most of any one file that goes in (its end): logs from builds before Dolphin capped them can be huge.
pub const MAX_ARCHIVED_FILE_BYTES: u64 = 50 * 1024 * 1024;

/// The same for a bug report's zip, which is uploaded (the server takes at most 32 MiB in all).
pub const BUG_REPORT_MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

/// Dolphin config files worth sending. Not RetroAchievements.ini (an API token) or Online/user.json (the play key).
/// Qt.ini: where the windows are (bug report #442: which screen a Brawlback match opened on).
const DOLPHIN_CONFIG_FILES: [&str; 5] = ["Dolphin.ini", "GFX.ini", "Logger.ini", "GCPadNew.ini", "Qt.ini"];

/// A file on disk, or the text to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveSource {
    Path(String),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveFile {
    /// Path inside the zip, with forward slashes.
    pub name: String,
    pub source: ArchiveSource,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Other,
}

/// A folder's entries as `readdir(folder, { withFileTypes: true })` has them (a missing folder: none),
/// in its order (`ppo_common::node_fs::sort_as_readdir`).
fn dirents(folder: &str) -> Vec<(String, Kind)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in entries {
        // (libuv ends the listing at an entry it cannot read, and readdir rejects: nothing is listed.)
        let Ok(entry) = entry else { return Vec::new() };
        let name = entry.file_name().to_string_lossy().into_owned();
        out.push((name, dirent_kind(&entry)));
    }
    ppo_common::node_fs::sort_as_readdir(&mut out, |e| &e.0);
    out
}

#[cfg(windows)]
fn dirent_kind(entry: &std::fs::DirEntry) -> Kind {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_DEVICE: u32 = 0x40;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    // libuv: a device is a device, any reparse point is a link, then folder or file.
    match entry.metadata().map(|m| m.file_attributes()) {
        Ok(attributes) if attributes & (FILE_ATTRIBUTE_DEVICE | FILE_ATTRIBUTE_REPARSE_POINT) != 0 => Kind::Other,
        Ok(attributes) if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 => Kind::Directory,
        Ok(_) => Kind::File,
        Err(_) => Kind::Other,
    }
}

#[cfg(not(windows))]
fn dirent_kind(entry: &std::fs::DirEntry) -> Kind {
    match entry.file_type() {
        Ok(kind) if kind.is_file() => Kind::File,
        Ok(kind) if kind.is_dir() => Kind::Directory,
        _ => Kind::Other,
    }
}

/// The files of `folder` (not its subfolders) under `zipFolder`. A missing folder adds nothing.
pub fn folder_files(folder: &str, zip_folder: &str) -> Vec<ArchiveFile> {
    dirents(folder)
        .into_iter()
        .filter(|(_, kind)| *kind == Kind::File)
        .map(|(name, _)| ArchiveFile {
            name: format!("{zip_folder}/{name}"),
            source: ArchiveSource::Path(node_path::join(&[folder, &name])),
        })
        .collect()
}

/// EmissaryRecomp's crash dumps, written by the Brawl Online core in it into the netplay User folder's Logs.
fn is_emissary_dump(name: &str) -> bool {
    // /^recomp-\d+\.dmp$/
    name.strip_prefix("recomp-")
        .and_then(|rest| rest.strip_suffix(".dmp"))
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// How many of EmissaryRecomp's last runs a zip has (its run folders and its dumps).
pub const EMISSARY_RUNS_ARCHIVED: usize = 3;

/// `readFile(file, "utf-8").catch(() => null)`.
fn read_text(file: &str) -> Option<String> {
    std::fs::read(file).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// `path.posix.basename(name)`.
fn posix_basename(name: &str) -> &str {
    let trimmed = name.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// A Dolphin User folder's logs and the config files that say how it was set up, under `zipFolder`.
pub fn dolphin_user_files(user_folder: &str, zip_folder: &str) -> Vec<ArchiveFile> {
    // EmissaryRecomp's dumps go in whole with its logs (emissaryFiles), never cut to their end.
    let mut files: Vec<ArchiveFile> = folder_files(&node_path::join(&[user_folder, "Logs"]), &format!("{zip_folder}/Logs"))
        .into_iter()
        .filter(|f| !is_emissary_dump(posix_basename(&f.name)))
        .collect();
    for name in DOLPHIN_CONFIG_FILES {
        let file = node_path::join(&[user_folder, "Config", name]);
        if let Some(text) = read_text(&file) {
            files.push(ArchiveFile {
                name: format!("{zip_folder}/Config/{name}"),
                source: ArchiveSource::Text(if name == "Dolphin.ini" { redact_dolphin_ini(&text) } else { text }),
            });
        }
    }
    files
}

/// `(await stat(file).catch(() => null))?.mtimeMs ?? 0`.
fn mtime_or_zero(file: &str) -> f64 {
    ppo_common::fs_stat::metadata(file).map(|m| mtime_ms(&m)).unwrap_or(0.0)
}

/// `count` newest entries of `entries`, by modification time.
fn newest(folder: &str, names: Vec<String>, count: usize) -> Vec<String> {
    let mut dated: Vec<(String, f64)> =
        names.into_iter().map(|name| (mtime_or_zero(&node_path::join(&[folder, &name])), name)).map(|(at, name)| (name, at)).collect();
    // sort((a, b) => b.at - a.at): a stable sort.
    dated.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    dated.into_iter().take(count).map(|(name, _)| name).collect()
}

/// EmissaryRecomp's logs under `zipFolder`: its last runs' folders (`<UserData>/Logs/<run>/`:
/// console.log and what a crash left) and the crash dumps of the Brawl Online core in it
/// (`<netplay User>/Logs/recomp-<pid>.dmp`), the newest of each, the dumps only when they fit
/// whole (`maxDumpBytes`): a dump cut to its end can't be read.
pub fn emissary_files(user_data: &str, netplay_user_folder: &str, zip_folder: &str, max_dump_bytes: u64) -> Vec<ArchiveFile> {
    let mut files = Vec::new();
    let logs = node_path::join(&[user_data, "Logs"]);
    let runs: Vec<String> = dirents(&logs).into_iter().filter(|(_, kind)| *kind == Kind::Directory).map(|(name, _)| name).collect();
    for run in newest(&logs, runs, EMISSARY_RUNS_ARCHIVED) {
        files.extend(folder_files(&node_path::join(&[&logs, &run]), &format!("{zip_folder}/Logs/{run}")));
    }
    let core_logs = node_path::join(&[netplay_user_folder, "Logs"]);
    let dumps: Vec<String> = dirents(&core_logs).into_iter().map(|(name, _)| name).filter(|name| is_emissary_dump(name)).collect();
    for name in newest(&core_logs, dumps, EMISSARY_RUNS_ARCHIVED) {
        let file = node_path::join(&[&core_logs, &name]);
        let size = ppo_common::fs_stat::metadata(&file).map(|m| m.len()).unwrap_or(0);
        if size > 0 && size <= max_dump_bytes {
            files.push(ArchiveFile { name: format!("{zip_folder}/dumps/{name}"), source: ArchiveSource::Path(file) });
        }
    }
    if let Some(config) = read_text(&node_path::join(&[user_data, "Config.toml"])) {
        files.push(ArchiveFile { name: format!("{zip_folder}/Config.toml"), source: ArchiveSource::Text(config) });
    }
    files
}

/// macOS's crash reports of Dolphin, dolphin-tool and the launcher (`<name>-<date>.ips`).
fn is_mac_crash_report(name: &str) -> bool {
    static REGEX: OnceLock<Regex> = OnceLock::new();
    REGEX
        .get_or_init(|| Regex::new(r"^(Dolphin|dolphin-tool|Brawl Online)[-_ ][^\n\r\u{2028}\u{2029}]*\.ips$").expect("a pattern"))
        .is_match(name)
}

/// How many of them a zip has, the newest.
pub const MAC_CRASH_REPORTS_ARCHIVED: usize = 3;
/// And how old they may be.
const MAC_CRASH_REPORT_MAX_AGE_MS: f64 = 14.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// The newest crash reports macOS wrote (`~/Library/Logs/DiagnosticReports`) for our programs
/// under `zipFolder`: a crash at start leaves no Dolphin log, only this (bug report #366).
/// `now`: `Date.now()`.
pub fn mac_crash_reports(folder: &str, zip_folder: &str, now: f64) -> Vec<ArchiveFile> {
    let recent: Vec<String> = dirents(folder)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| is_mac_crash_report(name))
        .filter(|name| now - mtime_or_zero(&node_path::join(&[folder, name])) <= MAC_CRASH_REPORT_MAX_AGE_MS)
        .collect();
    newest(folder, recent, MAC_CRASH_REPORTS_ARCHIVED)
        .into_iter()
        .map(|name| ArchiveFile { name: format!("{zip_folder}/{name}"), source: ArchiveSource::Path(node_path::join(&[folder, &name])) })
        .collect()
}

/// Dolphin.ini without the analytics ID (`[Analytics] ID`), which identifies the player's machine.
pub fn redact_dolphin_ini(text: &str) -> String {
    let mut section = String::new();
    let mut out = String::with_capacity(text.len());
    // text.split(/(\r?\n)/): the lines, with their ends between them (which are no header or ID line).
    let mut rest = text;
    loop {
        let (line, end, after) = match rest.find('\n') {
            Some(at) => {
                let line_end = if at > 0 && rest.as_bytes()[at - 1] == b'\r' { at - 1 } else { at };
                (&rest[..line_end], &rest[line_end..=at], Some(&rest[at + 1..]))
            }
            None => (rest, "", None),
        };
        let body = line.trim_start_matches(is_space);
        // /^\s*\[([^\]]*)\]/
        let header = body.strip_prefix('[').and_then(|inner| inner.find(']').map(|close| &inner[..close]));
        if let Some(header) = header {
            section = header.to_string();
            out.push_str(line);
        } else if section == "Analytics"
            && body.strip_prefix("ID").is_some_and(|after_id| after_id.trim_start_matches(is_space).starts_with('='))
        {
            // /^\s*ID\s*=/
            out.push_str("ID = (removed)");
        } else {
            out.push_str(line);
        }
        out.push_str(end);
        match after {
            Some(after) => rest = after,
            None => return out,
        }
    }
}

/// The clock, the time zone and the compressor a zip is written with: the system's, or a test's.
#[derive(Clone)]
pub struct ZipEnv {
    /// `Date.now()`, for a text's entry.
    pub now_ms: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// A time's year, month (1 to 12), day, hours, minutes and seconds in the system's time zone.
    pub local: Arc<dyn Fn(f64) -> [i64; 6] + Send + Sync>,
    /// A test's compressor (the entry's index and its data): the real one is a level 6 raw deflate.
    pub deflate: Option<Arc<dyn Fn(usize, &[u8]) -> Vec<u8> + Send + Sync>>,
}

impl Default for ZipEnv {
    fn default() -> Self {
        Self { now_ms: Arc::new(ppo_common::js::date_now), local: Arc::new(local_fields), deflate: None }
    }
}

/// `getFullYear()`, `getMonth() + 1`, `getDate()`, `getHours()`, `getMinutes()`, `getSeconds()` of `new Date(ms)`.
pub fn local_fields(ms: f64) -> [i64; 6] {
    use chrono::{Datelike, Local, TimeZone, Timelike};
    match Local.timestamp_millis_opt(ms.floor() as i64).earliest() {
        Some(t) => [i64::from(t.year()), i64::from(t.month()), i64::from(t.day()), i64::from(t.hour()), i64::from(t.minute()), i64::from(t.second())],
        None => [1980, 1, 1, 0, 0, 0],
    }
}

/// yazl's `dateToDosDateTime`: (time, date).
fn dos_date_time(fields: [i64; 6]) -> (u16, u16) {
    let fields = fields.clamp([1980, 1, 1, 0, 0, 0], [2107, 12, 31, 23, 59, 58]);
    let [year, month, day, hours, minutes, seconds] = fields;
    let date = (day & 0x1f) | ((month & 0xf) << 5) | (((year - 1980) & 0x7f) << 9);
    let time = (seconds / 2) | ((minutes & 0x3f) << 5) | ((hours & 0x1f) << 11);
    (time as u16, date as u16)
}

/// yazl's `validateMetadataPath(metadataPath, false)`.
fn validate_metadata_path(metadata_path: &str) -> MainResult<String> {
    if metadata_path.is_empty() {
        return Err(MainError::new("empty metadataPath"));
    }
    let path = metadata_path.replace('\\', "/");
    let bytes = path.as_bytes();
    if (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':') || path.starts_with('/') {
        return Err(MainError::new(format!("absolute path: {path}")));
    }
    if path.split('/').any(|part| part == "..") {
        return Err(MainError::new(format!("invalid relative path: {path}")));
    }
    if path.ends_with('/') {
        return Err(MainError::new(format!("file path cannot end with '/': {path}")));
    }
    if path.len() > 0xffff {
        return Err(MainError::new("utf8FileName is not defined"));
    }
    Ok(path)
}

enum Data {
    /// `addBuffer`: the sizes are known before the entry is written.
    Buffer(Vec<u8>),
    /// `addReadStreamLazy`: `size` bytes of the file from `start`, read when the entry's turn comes.
    Stream { path: String, start: u64, size: u64 },
}

struct Prepared {
    name: String,
    mtime_ms: f64,
    data: Data,
}

/// `logsZip`'s first part: what goes in, as the files are when the archive starts.
fn prepare(files: &[ArchiveFile], max_file_bytes: u64, env: &ZipEnv) -> MainResult<Vec<Prepared>> {
    let mut entries = Vec::new();
    for file in files {
        let path = match &file.source {
            ArchiveSource::Text(text) => {
                let name = validate_metadata_path(&file.name)?;
                entries.push(Prepared { name, mtime_ms: (env.now_ms)(), data: Data::Buffer(text.clone().into_bytes()) });
                continue;
            }
            ArchiveSource::Path(path) => path,
        };
        let Ok(stats) = ppo_common::fs_stat::metadata(path) else { continue };
        if !stats.is_file() {
            continue;
        }
        let name = validate_metadata_path(&file.name)?;
        let mtime_ms = mtime_date_ms(&stats);
        if stats.len() == 0 {
            entries.push(Prepared { name, mtime_ms, data: Data::Buffer(Vec::new()) });
            continue;
        }
        let start = stats.len().saturating_sub(max_file_bytes);
        entries.push(Prepared { name, mtime_ms, data: Data::Stream { path: path.clone(), start, size: stats.len() - start } });
    }
    Ok(entries)
}

struct Counted<W: Write> {
    out: W,
    written: u64,
}

impl<W: Write> Write for Counted<W> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let n = self.out.write(buffer)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

struct Written {
    name: String,
    flags: u16,
    time: u16,
    date: u16,
    crc32: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    timestamp: u32,
    offset: u64,
}

const VERSION_NEEDED_TO_EXTRACT_UTF8: u16 = 20;
const VERSION_MADE_BY: u16 = (3 << 8) | 63;
const FILE_NAME_IS_UTF8: u16 = 1 << 11;
const UNKNOWN_CRC32_AND_FILE_SIZES: u16 = 1 << 3;
const DEFLATE_COMPRESSION: u16 = 8;
/// A file's default mode, 0o100664, in the high half.
const EXTERNAL_FILE_ATTRIBUTES: u32 = 0o100664 << 16;
/// yazl's default `compressionLevel`.
const COMPRESSION_LEVEL: u32 = 6;

fn write_error(err: std::io::Error) -> MainError {
    NodeError::from_io_call(&err, "write").into()
}

fn too_large() -> MainError {
    // (yazl would go on in the ZIP64 format: README.md.)
    MainError::new("the logs are too large for a zip without ZIP64")
}

/// `logsZip`'s second part: the records as yazl writes them, entry by entry.
fn write_zip<W: Write>(entries: Vec<Prepared>, env: &ZipEnv, out: W) -> MainResult<()> {
    let mut out = Counted { out, written: 0 };
    let mut written: Vec<Written> = Vec::new();
    for (index, entry) in entries.into_iter().enumerate() {
        let (time, date) = dos_date_time((env.local)(entry.mtime_ms));
        // Math.floor(mtime.getTime() / 1000), kept within 32 bits.
        let timestamp = (entry.mtime_ms / 1000.0).floor().clamp(-2_147_483_648.0, 2_147_483_647.0) as i64 as u32;
        let offset = out.written;
        if offset > 0xffff_fffe {
            return Err(too_large());
        }
        let known = matches!(entry.data, Data::Buffer(_));
        let flags = if known { FILE_NAME_IS_UTF8 } else { FILE_NAME_IS_UTF8 | UNKNOWN_CRC32_AND_FILE_SIZES };
        let header = |crc32: u32, compressed: u32, uncompressed: u32| {
            let mut h = Vec::with_capacity(30 + entry.name.len());
            h.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            h.extend_from_slice(&VERSION_NEEDED_TO_EXTRACT_UTF8.to_le_bytes());
            h.extend_from_slice(&flags.to_le_bytes());
            h.extend_from_slice(&DEFLATE_COMPRESSION.to_le_bytes());
            h.extend_from_slice(&time.to_le_bytes());
            h.extend_from_slice(&date.to_le_bytes());
            h.extend_from_slice(&crc32.to_le_bytes());
            h.extend_from_slice(&compressed.to_le_bytes());
            h.extend_from_slice(&uncompressed.to_le_bytes());
            h.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h.extend_from_slice(entry.name.as_bytes());
            h
        };
        let (crc32, compressed_size, uncompressed_size) = match &entry.data {
            Data::Buffer(data) => {
                let crc32 = crc32fast::hash(data);
                let compressed = match &env.deflate {
                    Some(deflate) => deflate(index, data),
                    None => {
                        let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(COMPRESSION_LEVEL));
                        encoder.write_all(data).map_err(write_error)?;
                        encoder.finish().map_err(write_error)?
                    }
                };
                out.write_all(&header(crc32, compressed.len() as u32, data.len() as u32)).map_err(write_error)?;
                out.write_all(&compressed).map_err(write_error)?;
                (crc32, compressed.len() as u64, data.len() as u64)
            }
            Data::Stream { path, start, size } => {
                out.write_all(&header(0, 0, 0)).map_err(write_error)?;
                // createReadStream(filePath, { start, end: stats.size - 1 }), opened at its turn.
                let mut file = std::fs::File::open(path).map_err(|err| MainError::from(NodeError::from_io(&err, "open", path)))?;
                file.seek(SeekFrom::Start(*start)).map_err(|err| MainError::from(NodeError::from_io_call(&err, "read")))?;
                let mut reader = file.take(*size);
                let before = out.written;
                let mut hasher = crc32fast::Hasher::new();
                let mut read: u64 = 0;
                if let Some(deflate) = &env.deflate {
                    let mut data = Vec::new();
                    reader.read_to_end(&mut data).map_err(|err| MainError::from(NodeError::from_io_call(&err, "read")))?;
                    hasher.update(&data);
                    read = data.len() as u64;
                    out.write_all(&deflate(index, &data)).map_err(write_error)?;
                } else {
                    let mut encoder = flate2::write::DeflateEncoder::new(&mut out, flate2::Compression::new(COMPRESSION_LEVEL));
                    let mut buffer = vec![0u8; 64 * 1024];
                    loop {
                        let n = reader.read(&mut buffer).map_err(|err| MainError::from(NodeError::from_io_call(&err, "read")))?;
                        if n == 0 {
                            break;
                        }
                        hasher.update(&buffer[..n]);
                        read += n as u64;
                        encoder.write_all(&buffer[..n]).map_err(write_error)?;
                    }
                    encoder.finish().map_err(write_error)?;
                }
                if read != *size {
                    return Err(MainError::new("file data stream has unexpected number of bytes"));
                }
                let crc32 = hasher.finalize();
                let compressed_size = out.written - before;
                if compressed_size > 0xffff_fffe {
                    return Err(too_large());
                }
                // The data descriptor.
                let mut descriptor = Vec::with_capacity(16);
                descriptor.extend_from_slice(&0x0807_4b50u32.to_le_bytes());
                descriptor.extend_from_slice(&crc32.to_le_bytes());
                descriptor.extend_from_slice(&(compressed_size as u32).to_le_bytes());
                descriptor.extend_from_slice(&(*size as u32).to_le_bytes());
                out.write_all(&descriptor).map_err(write_error)?;
                (crc32, compressed_size, *size)
            }
        };
        written.push(Written { name: entry.name, flags, time, date, crc32, compressed_size, uncompressed_size, timestamp, offset });
    }

    let central_start = out.written;
    if written.len() >= 0xffff || central_start >= 0xffff_ffff {
        return Err(too_large());
    }
    for entry in &written {
        let mut record = Vec::with_capacity(46 + entry.name.len() + 9);
        record.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        record.extend_from_slice(&VERSION_MADE_BY.to_le_bytes());
        record.extend_from_slice(&VERSION_NEEDED_TO_EXTRACT_UTF8.to_le_bytes());
        record.extend_from_slice(&entry.flags.to_le_bytes());
        record.extend_from_slice(&DEFLATE_COMPRESSION.to_le_bytes());
        record.extend_from_slice(&entry.time.to_le_bytes());
        record.extend_from_slice(&entry.date.to_le_bytes());
        record.extend_from_slice(&entry.crc32.to_le_bytes());
        record.extend_from_slice(&(entry.compressed_size as u32).to_le_bytes());
        record.extend_from_slice(&(entry.uncompressed_size as u32).to_le_bytes());
        record.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        record.extend_from_slice(&9u16.to_le_bytes());
        record.extend_from_slice(&0u16.to_le_bytes());
        record.extend_from_slice(&0u16.to_le_bytes());
        record.extend_from_slice(&0u16.to_le_bytes());
        record.extend_from_slice(&EXTERNAL_FILE_ATTRIBUTES.to_le_bytes());
        record.extend_from_slice(&(entry.offset as u32).to_le_bytes());
        record.extend_from_slice(entry.name.as_bytes());
        // Info-ZIP's universal timestamp: the time itself, which the DOS fields have in local time.
        record.extend_from_slice(&0x5455u16.to_le_bytes());
        record.extend_from_slice(&5u16.to_le_bytes());
        record.push(0b11);
        record.extend_from_slice(&entry.timestamp.to_le_bytes());
        out.write_all(&record).map_err(write_error)?;
    }
    let central_size = out.written - central_start;
    if central_size >= 0xffff_ffff {
        return Err(too_large());
    }
    let mut end = Vec::with_capacity(22);
    end.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    end.extend_from_slice(&(written.len() as u16).to_le_bytes());
    end.extend_from_slice(&(written.len() as u16).to_le_bytes());
    end.extend_from_slice(&(central_size as u32).to_le_bytes());
    end.extend_from_slice(&(central_start as u32).to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    out.write_all(&end).map_err(write_error)?;
    out.flush().map_err(write_error)
}

/// `writeLogsArchive` with the clock, time zone and compressor given.
pub fn write_logs_archive_with(dest: &str, files: &[ArchiveFile], max_file_bytes: u64, env: &ZipEnv) -> MainResult<()> {
    let entries = prepare(files, max_file_bytes, env)?;
    let partial = format!("{dest}.partial");
    let result = (|| {
        let file = std::fs::File::create(&partial).map_err(|err| MainError::from(NodeError::from_io(&err, "open", &partial)))?;
        let mut out = std::io::BufWriter::new(file);
        write_zip(entries, env, &mut out)?;
        // The file is closed before it is renamed or removed (Windows keeps open files).
        out.into_inner().map_err(|err| write_error(err.into_error()))?;
        ppo_common::node_fs::rename_sync(std::path::Path::new(&partial), std::path::Path::new(dest)).map_err(MainError::from)
    })();
    if result.is_err() {
        let _ = ppo_common::node_fs::unlink_sync(std::path::Path::new(&partial));
    }
    result
}

/// Writes the zip of `files` to `dest`: next to it first, then renamed, so a failed archive leaves nothing behind.
pub async fn write_logs_archive(dest: &str, files: Vec<ArchiveFile>, max_file_bytes: u64) -> MainResult<()> {
    let dest = dest.to_string();
    tokio::task::spawn_blocking(move || write_logs_archive_with(&dest, &files, max_file_bytes, &ZipEnv::default()))
        .await
        .map_err(|err| MainError::new(err.to_string()))?
}

/// `logsArchiveBuffer` with the clock, time zone and compressor given.
pub fn logs_archive_buffer_with(files: &[ArchiveFile], max_file_bytes: u64, env: &ZipEnv) -> MainResult<Vec<u8>> {
    let entries = prepare(files, max_file_bytes, env)?;
    let mut out = Vec::new();
    write_zip(entries, env, &mut out)?;
    Ok(out)
}

/// The zip of `files` in memory, for uploading.
pub async fn logs_archive_buffer(files: Vec<ArchiveFile>, max_file_bytes: u64) -> MainResult<Vec<u8>> {
    tokio::task::spawn_blocking(move || logs_archive_buffer_with(&files, max_file_bytes, &ZipEnv::default()))
        .await
        .map_err(|err| MainError::new(err.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_outside_what_a_zip_can_hold_is_its_first_or_last() {
        // yazl's minDosDate and maxDosDate.
        assert_eq!(dos_date_time([1979, 12, 31, 23, 59, 59]), (0, 0x21));
        assert_eq!(dos_date_time([2109, 6, 6, 18, 13, 20]), dos_date_time([2107, 12, 31, 23, 59, 58]));
        assert_eq!(dos_date_time([2107, 12, 31, 23, 59, 58]), ((23 << 11) | (59 << 5) | 29, (127 << 9) | (12 << 5) | 31));
        assert_eq!(dos_date_time([2025, 12, 11, 0, 48, 21]), ((48 << 5) | 10, (45 << 9) | (12 << 5) | 11));
    }
}
