//! A LevelDB folder read without opening it as a database: Chromium keeps a profile's localStorage
//! in one (`<profile>/Local Storage/leveldb`), and the profile's storage that earlier launcher
//! versions left (legacy_storage.rs) has to be read while such a launcher may run and hold its
//! `LOCK`, and without writing a byte into it (the player may go back to that version). A database
//! library would take the lock, turn the log into a table and write a new manifest; this reads the
//! files as they are.
//!
//! What is read, as leveldb's own `DB::Open` would see it (leveldb's `doc/log_format.md`,
//! `doc/table_format.md`, `db/version_edit.cc`, `db/write_batch.cc`):
//! - `CURRENT` names the manifest; the manifest's version edits give the live table files and the
//!   number of the oldest log still to replay (older logs are leftovers, not read);
//! - each live table (`NNNNNN.ldb`, or `.sst` of older leveldb): its index and data blocks, raw or
//!   snappy, with their checksums;
//! - each log still to replay, in order: its write batches (puts and deletions), records split over
//!   the 32 KiB blocks put back together, a damaged or torn record skipped as leveldb's recovery
//!   skips it (a log ends torn when the process was ended mid-write);
//! - for each key the entry with the highest sequence number wins; a deletion removes the key.
//!
//! The comparator's name (Chromium's localStorage uses `leveldb.BytewiseComparator`) does not
//! matter here: every entry is read and merged by sequence number, not looked up by order.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

const BLOCK_SIZE: usize = 32768;
const HEADER_SIZE: usize = 7;
const TABLE_MAGIC: u64 = 0xdb47_7524_8b80_fb57;
const FOOTER_SIZE: usize = 48;

const CRC32C: crc::Crc<u32> = crc::Crc::<u32>::new(&crc::CRC_32_ISCSI);

#[derive(Debug)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Error(err.to_string())
    }
}

fn corrupt(what: impl Into<String>) -> Error {
    Error(what.into())
}

/// The database's keys and values as leveldb would answer them now. An absent folder or one with no
/// `CURRENT` is an empty database (leveldb would make a new one there).
pub fn read_all(dir: &Path) -> Result<BTreeMap<Vec<u8>, Vec<u8>>, Error> {
    let current = match fs::read(dir.join("CURRENT")) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(err) => return Err(err.into()),
    };
    let current = String::from_utf8_lossy(&current);
    let manifest_name = current.strip_suffix('\n').ok_or_else(|| corrupt("CURRENT file does not end with newline"))?;
    if manifest_name.is_empty() || manifest_name.contains(['/', '\\']) {
        return Err(corrupt("CURRENT file is not a manifest's name"));
    }
    let version = read_manifest(&fs::read(dir.join(manifest_name))?)?;

    // key -> (sequence, value or deleted)
    let mut entries: BTreeMap<Vec<u8>, (u64, Option<Vec<u8>>)> = BTreeMap::new();
    let mut merge = |key: Vec<u8>, seq: u64, value: Option<Vec<u8>>| match entries.get(&key) {
        Some((had, _)) if *had > seq => {}
        _ => {
            entries.insert(key, (seq, value));
        }
    };

    let mut tables: Vec<u64> = version.files.iter().copied().collect();
    tables.sort_unstable();
    for number in tables {
        let bytes = match fs::read(dir.join(format!("{number:06}.ldb"))) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => fs::read(dir.join(format!("{number:06}.sst")))?,
            Err(err) => return Err(err.into()),
        };
        read_table(&bytes, &mut merge).map_err(|err| Error(format!("{number:06}.ldb: {err}")))?;
    }

    // DBImpl::Recover: the logs at or after the manifest's log number, and the previous log, in order.
    let mut logs = Vec::new();
    for item in fs::read_dir(dir)? {
        let name = item?.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(stem) = name.strip_suffix(".log") else { continue };
        if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(number) = stem.parse::<u64>() else { continue };
        if number >= version.log_number || Some(number) == version.prev_log_number {
            logs.push((number, name.to_string()));
        }
    }
    logs.sort();
    for (_, name) in logs {
        for record in log_records(&fs::read(dir.join(&name))?) {
            // A batch that does not parse is skipped, as leveldb's recovery does with paranoid checks off.
            let _ = read_write_batch(&record, &mut merge);
        }
    }

    Ok(entries.into_iter().filter_map(|(key, (_, value))| value.map(|value| (key, value))).collect())
}

/// The live files and logs of the manifest's last version.
struct Version {
    files: HashSet<u64>,
    log_number: u64,
    prev_log_number: Option<u64>,
}

fn read_manifest(bytes: &[u8]) -> Result<Version, Error> {
    let mut files: HashSet<(u32, u64)> = HashSet::new();
    let mut log_number = None;
    let mut prev_log_number = None;
    let mut seen_any = false;
    for record in log_records(bytes) {
        seen_any = true;
        let mut input = record.as_slice();
        while !input.is_empty() {
            let tag = varint32(&mut input)?;
            match tag {
                1 => {
                    slice(&mut input)?; // comparator
                }
                2 => log_number = Some(varint64(&mut input)?),
                3 | 4 => {
                    varint64(&mut input)?; // next file number, last sequence
                }
                5 => {
                    varint32(&mut input)?; // compact pointer: level, key
                    slice(&mut input)?;
                }
                6 => {
                    let level = varint32(&mut input)?;
                    let number = varint64(&mut input)?;
                    files.remove(&(level, number));
                }
                7 => {
                    let level = varint32(&mut input)?;
                    let number = varint64(&mut input)?;
                    varint64(&mut input)?; // size
                    slice(&mut input)?; // smallest
                    slice(&mut input)?; // largest
                    files.insert((level, number));
                }
                9 => prev_log_number = Some(varint64(&mut input)?),
                _ => return Err(corrupt(format!("unknown tag {tag} in the manifest"))),
            }
        }
    }
    if !seen_any {
        return Err(corrupt("the manifest is empty"));
    }
    Ok(Version {
        files: files.into_iter().map(|(_, number)| number).collect(),
        log_number: log_number.unwrap_or(0),
        prev_log_number: prev_log_number.filter(|n| *n != 0),
    })
}

/// leveldb's log reader: the logical records of a log file, damaged ones left out.
pub fn log_records(file: &[u8]) -> Vec<Vec<u8>> {
    let mut records = Vec::new();
    let mut fragments: Option<Vec<u8>> = None;
    let mut block_start = 0;
    while block_start < file.len() {
        let block = &file[block_start..file.len().min(block_start + BLOCK_SIZE)];
        let mut pos = 0;
        while pos + HEADER_SIZE <= block.len() {
            let header = &block[pos..pos + HEADER_SIZE];
            let length = u16::from_le_bytes([header[4], header[5]]) as usize;
            let kind = header[6];
            if pos + HEADER_SIZE + length > block.len() {
                // Torn at the file's end, or damage: the rest of the block is dropped.
                fragments = None;
                break;
            }
            let data = &block[pos + HEADER_SIZE..pos + HEADER_SIZE + length];
            pos += HEADER_SIZE + length;
            if kind == 0 && length == 0 {
                // Space leveldb set aside and never wrote (an mmap'd file): nothing more in this block.
                break;
            }
            let stored = unmask(u32::from_le_bytes([header[0], header[1], header[2], header[3]]));
            let mut digest = CRC32C.digest();
            digest.update(&[kind]);
            digest.update(data);
            if digest.finalize() != stored {
                fragments = None;
                break;
            }
            match kind {
                1 => {
                    fragments = None;
                    records.push(data.to_vec());
                }
                2 => fragments = Some(data.to_vec()),
                3 => {
                    if let Some(f) = fragments.as_mut() {
                        f.extend_from_slice(data);
                    }
                }
                4 => {
                    if let Some(mut f) = fragments.take() {
                        f.extend_from_slice(data);
                        records.push(f);
                    }
                }
                _ => fragments = None,
            }
        }
        block_start += BLOCK_SIZE;
    }
    records
}

fn unmask(masked: u32) -> u32 {
    let rot = masked.wrapping_sub(0xa282_ead8);
    rot.rotate_left(15)
}

/// db/write_batch.cc: an 8-byte sequence number, a 4-byte count, then puts (1) and deletions (0).
fn read_write_batch(record: &[u8], merge: &mut impl FnMut(Vec<u8>, u64, Option<Vec<u8>>)) -> Result<(), Error> {
    if record.len() < 12 {
        return Err(corrupt("write batch is too small"));
    }
    let sequence = u64::from_le_bytes(record[0..8].try_into().unwrap());
    let count = u32::from_le_bytes(record[8..12].try_into().unwrap());
    let mut input = &record[12..];
    // Parsed whole first: leveldb applies a batch only when all of it reads.
    let mut parsed = Vec::new();
    while !input.is_empty() {
        let tag = input[0];
        input = &input[1..];
        match tag {
            1 => {
                let key = slice(&mut input)?.to_vec();
                let value = slice(&mut input)?.to_vec();
                parsed.push((key, Some(value)));
            }
            0 => parsed.push((slice(&mut input)?.to_vec(), None)),
            _ => return Err(corrupt("unknown write batch tag")),
        }
    }
    if parsed.len() != count as usize {
        return Err(corrupt("write batch has wrong count"));
    }
    for (i, (key, value)) in parsed.into_iter().enumerate() {
        merge(key, sequence + i as u64, value);
    }
    Ok(())
}

/// A table file (doc/table_format.md): its footer, its index block, then every data block.
fn read_table(file: &[u8], merge: &mut impl FnMut(Vec<u8>, u64, Option<Vec<u8>>)) -> Result<(), Error> {
    if file.len() < FOOTER_SIZE {
        return Err(corrupt("file is too short to be an sstable"));
    }
    let footer = &file[file.len() - FOOTER_SIZE..];
    if u64::from_le_bytes(footer[40..48].try_into().unwrap()) != TABLE_MAGIC {
        return Err(corrupt("not an sstable (bad magic number)"));
    }
    let mut input = &footer[..40];
    let _metaindex = block_handle(&mut input)?;
    let index = block_handle(&mut input)?;
    let index_block = read_block(file, index)?;
    for (_, handle) in block_entries(&index_block)? {
        let mut h = handle.as_slice();
        let data = read_block(file, block_handle(&mut h)?)?;
        for (internal_key, value) in block_entries(&data)? {
            if internal_key.len() < 8 {
                return Err(corrupt("internal key is too short"));
            }
            let split = internal_key.len() - 8;
            let tag = u64::from_le_bytes(internal_key[split..].try_into().unwrap());
            let user_key = internal_key[..split].to_vec();
            match tag & 0xff {
                1 => merge(user_key, tag >> 8, Some(value)),
                0 => merge(user_key, tag >> 8, None),
                _ => return Err(corrupt("unknown entry type in a table")),
            }
        }
    }
    Ok(())
}

fn block_handle(input: &mut &[u8]) -> Result<(u64, u64), Error> {
    Ok((varint64(input)?, varint64(input)?))
}

/// A block's contents, checked against its trailer's checksum and decompressed.
fn read_block(file: &[u8], (offset, size): (u64, u64)) -> Result<Vec<u8>, Error> {
    let start = usize::try_from(offset).map_err(|_| corrupt("block offset out of range"))?;
    let size = usize::try_from(size).map_err(|_| corrupt("block size out of range"))?;
    let end = start.checked_add(size).and_then(|e| e.checked_add(5)).filter(|e| *e <= file.len()).ok_or_else(|| corrupt("truncated block read"))?;
    let data = &file[start..start + size];
    let kind = file[start + size];
    let stored = unmask(u32::from_le_bytes(file[start + size + 1..end].try_into().unwrap()));
    let mut digest = CRC32C.digest();
    digest.update(data);
    digest.update(&[kind]);
    if digest.finalize() != stored {
        return Err(corrupt("block checksum mismatch"));
    }
    match kind {
        0 => Ok(data.to_vec()),
        1 => snap::raw::Decoder::new().decompress_vec(data).map_err(|err| corrupt(format!("corrupted snappy compressed block contents: {err}"))),
        other => Err(corrupt(format!("block of compression type {other}"))),
    }
}

/// The key/value entries of a block (prefix-compressed keys, restart array at the end).
fn block_entries(block: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>, Error> {
    if block.len() < 4 {
        return Err(corrupt("bad block contents"));
    }
    let restarts = u32::from_le_bytes(block[block.len() - 4..].try_into().unwrap()) as usize;
    let restart_offset = block
        .len()
        .checked_sub(4)
        .and_then(|n| n.checked_sub(restarts.checked_mul(4)?))
        .ok_or_else(|| corrupt("bad block contents"))?;
    let mut input = &block[..restart_offset];
    let mut key: Vec<u8> = Vec::new();
    let mut entries = Vec::new();
    while !input.is_empty() {
        let shared = varint32(&mut input)? as usize;
        let non_shared = varint32(&mut input)? as usize;
        let value_len = varint32(&mut input)? as usize;
        if shared > key.len() || non_shared + value_len > input.len() {
            return Err(corrupt("bad entry in block"));
        }
        key.truncate(shared);
        key.extend_from_slice(&input[..non_shared]);
        let value = input[non_shared..non_shared + value_len].to_vec();
        input = &input[non_shared + value_len..];
        entries.push((key.clone(), value));
    }
    Ok(entries)
}

fn varint64(input: &mut &[u8]) -> Result<u64, Error> {
    let mut result: u64 = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = input.split_first().ok_or_else(|| corrupt("truncated varint"))?;
        *input = rest;
        result |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Ok(result);
        }
    }
    Err(corrupt("varint too long"))
}

fn varint32(input: &mut &[u8]) -> Result<u32, Error> {
    let value = varint64(input)?;
    u32::try_from(value).map_err(|_| corrupt("varint32 out of range"))
}

fn slice<'a>(input: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    let len = varint32(input)? as usize;
    if len > input.len() {
        return Err(corrupt("truncated slice"));
    }
    let (head, rest) = input.split_at(len);
    *input = rest;
    Ok(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn varints_read_as_leveldb_writes_them() {
        let mut input: &[u8] = &[0x96, 0x01, 0x7f, 0xff, 0xff, 0xff, 0xff, 0x0f];
        assert_eq!(varint64(&mut input).unwrap(), 150);
        assert_eq!(varint64(&mut input).unwrap(), 127);
        assert_eq!(varint32(&mut input).unwrap(), u32::MAX);
        assert!(input.is_empty());
        let mut short: &[u8] = &[0x80];
        assert!(varint64(&mut short).is_err());
    }

    #[test]
    fn a_missing_folder_or_current_is_an_empty_database() {
        let dir = std::env::temp_dir().join(format!("ppo-leveldb-none-{}", std::process::id()));
        assert!(read_all(&dir).unwrap().is_empty());
    }
}
