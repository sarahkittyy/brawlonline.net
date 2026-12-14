//! node-stream-zip, as far as this crate's files use it: a zip on this computer opened
//! (`new StreamZip.async({ file, storeEntries: true })`), its entries listed (`zip.entries()`) and
//! one entry's data read piece by piece (`zip.stream(name)`), with the library's checks and their
//! texts ("Bad archive", "Invalid CRC", ...). Not a file of the TypeScript.
//!
//! The pieces are the library's: the packed data is read 16 KB at a time (a Readable's
//! `highWaterMark` in the launcher's Node), a stored entry hands those on, a deflated one what
//! `zlib.createInflateRaw()` makes of each.

use crate::error::{InstallError, InstallResult};
use crate::remote_zip::Unpacker;
use ppo_brawl_assets::fat32::read_at;
use std::collections::VecDeque;
use std::fs::File;

/// An entry of the central directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamZipEntry {
    pub name: String,
    pub is_directory: bool,
    pub size: u64,
    pub compressed_size: u64,
    pub method: u16,
    pub crc: u32,
    pub flags: u16,
    /// Where its local header is.
    pub offset: u64,
}

/// An open archive.
pub struct StreamZip {
    file: File,
    entries: Vec<StreamZipEntry>,
}

const ENDHDR: usize = 22;
const MAXFILECOMMENT: usize = 0xffff;
const CENHDR: usize = 46;
const LOCHDR: usize = 30;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"))
}

fn error(message: impl Into<String>) -> InstallError {
    InstallError::new(message)
}

/// `count` bytes of the file from `position`, fewer at its end.
fn read_exact_at(file: &File, position: u64, count: usize) -> InstallResult<Vec<u8>> {
    let mut buffer = vec![0u8; count];
    let mut done = 0;
    while done < count {
        let n = read_at(file, &mut buffer[done..], position + done as u64).map_err(|err| InstallError::io_call(&err, "read"))?;
        if n == 0 {
            break;
        }
        done += n;
    }
    buffer.truncate(done);
    Ok(buffer)
}

/// `/\\|^\w+:|^\/|(^|\/)\.\.(\/|$)/.test(name)`.
fn malicious(name: &str) -> bool {
    let drive = {
        let word = name.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
        word > 0 && name.as_bytes().get(word) == Some(&b':')
    };
    name.contains('\\') || drive || name.starts_with('/') || name.split('/').any(|part| part == "..")
}

impl StreamZip {
    /// Opens the archive and reads its list.
    pub fn open(path: &str) -> InstallResult<StreamZip> {
        let file = File::open(path).map_err(|err| InstallError::io(&err, "open", path))?;
        let file_size = file.metadata().map_err(|err| InstallError::io(&err, "fstat", path))?.len();
        // The end record: the last "PK\x05\x06" in what a record and its longest comment can take.
        let tail_length = ((ENDHDR + MAXFILECOMMENT) as u64).min(file_size);
        let tail_start = file_size - tail_length;
        let tail = read_exact_at(&file, tail_start, tail_length as usize)?;
        let end = (0..tail.len().saturating_sub(3)).rev().find(|&at| u32_at(&tail, at) == 0x0605_4b50).ok_or_else(|| error("Bad archive"))?;
        if tail.len() < end + ENDHDR {
            return Err(error("Invalid central directory"));
        }
        let volume_entries = u64::from(u16_at(&tail, end + 8));
        let total_entries = u64::from(u16_at(&tail, end + 10));
        let mut count = volume_entries;
        let mut directory_size = u64::from(u32_at(&tail, end + 12));
        let mut directory_offset = u64::from(u32_at(&tail, end + 16));
        if (volume_entries == 0xffff && total_entries == 0xffff) || directory_size == 0xffff_ffff || directory_offset == 0xffff_ffff {
            let locator_at = (tail_start + end as u64).checked_sub(20).ok_or_else(|| error("Invalid zip64 central directory locator"))?;
            let locator = read_exact_at(&file, locator_at, 20)?;
            if locator.len() < 20 || u32_at(&locator, 0) != 0x0706_4b50 {
                return Err(error("Invalid zip64 central directory locator"));
            }
            let record = read_exact_at(&file, u64_at(&locator, 8), 56)?;
            if record.len() < 56 || u32_at(&record, 0) != 0x0606_4b50 {
                return Err(error("Invalid central directory"));
            }
            count = u64_at(&record, 24);
            directory_size = u64_at(&record, 40);
            directory_offset = u64_at(&record, 48);
        }
        let directory = read_exact_at(&file, directory_offset, directory_size.min(file_size) as usize)?;
        if count > 0 && directory.is_empty() {
            return Err(error("Entries read error"));
        }
        let mut entries: Vec<StreamZipEntry> = Vec::new();
        let mut at = 0usize;
        for _ in 0..count {
            if directory.len() < at + CENHDR || u32_at(&directory, at) != 0x0201_4b50 {
                return Err(error("Invalid entry header"));
            }
            let flags = u16_at(&directory, at + 8);
            let method = u16_at(&directory, at + 10);
            let crc = u32_at(&directory, at + 16);
            let mut compressed_size = u64::from(u32_at(&directory, at + 20));
            let mut size = u64::from(u32_at(&directory, at + 24));
            let name_length = usize::from(u16_at(&directory, at + 28));
            let extra_length = usize::from(u16_at(&directory, at + 30));
            let comment_length = usize::from(u16_at(&directory, at + 32));
            let mut offset = u64::from(u32_at(&directory, at + 42));
            let name_at = at + CENHDR;
            let end = (name_at + name_length + extra_length + comment_length).min(directory.len());
            let name_bytes = &directory[name_at.min(end)..(name_at + name_length).min(end)];
            let name = String::from_utf8_lossy(name_bytes).into_owned();
            let is_directory = matches!(name_bytes.last(), Some(b'/' | b'\\'));
            // The zip64 extra field: the sizes and the offset that did not fit, in this order.
            let extra = &directory[(name_at + name_length).min(end)..(name_at + name_length + extra_length).min(end)];
            let mut field = 0usize;
            while field + 4 <= extra.len() {
                let signature = u16_at(extra, field);
                let length = usize::from(u16_at(extra, field + 2));
                field += 4;
                if signature == 0x0001 {
                    let mut data = &extra[field..(field + length).min(extra.len())];
                    for value in [&mut size, &mut compressed_size, &mut offset] {
                        if data.len() >= 8 && *value == 0xffff_ffff {
                            *value = u64_at(data, 0);
                            data = &data[8..];
                        }
                    }
                }
                field += length;
            }
            if malicious(&name) {
                return Err(error(format!("Malicious entry: {name}")));
            }
            let entry = StreamZipEntry { name, is_directory, size, compressed_size, method, crc, flags, offset };
            // (`entries[entry.name] = entry`: a name that comes again takes the first one's place)
            match entries.iter_mut().find(|has| has.name == entry.name) {
                Some(slot) => *slot = entry,
                None => entries.push(entry),
            }
            at = end;
        }
        Ok(StreamZip { file, entries })
    }

    /// `await zip.entries()`, in the archive's order.
    pub fn entries(&self) -> &[StreamZipEntry] {
        &self.entries
    }

    /// `entries[name]`.
    pub fn entry(&self, name: &str) -> Option<&StreamZipEntry> {
        self.entries.iter().find(|entry| entry.name == name)
    }

    /// `await zip.stream(name)`.
    pub fn stream(&self, name: &str) -> InstallResult<EntryStream> {
        let entry = self.entry(name).ok_or_else(|| error("Entry not found"))?;
        if entry.is_directory {
            return Err(error("Entry is not file"));
        }
        let header = read_exact_at(&self.file, entry.offset, LOCHDR)?;
        if header.len() < LOCHDR {
            return Err(InstallError::new("The value of \"offset\" is out of range.").with_code("ERR_OUT_OF_RANGE"));
        }
        if u32_at(&header, 0) != 0x0403_4b50 {
            return Err(error("Invalid local header"));
        }
        // The local header's own values take the list's place where it has them.
        let flags = u16_at(&header, 6);
        let method = u16_at(&header, 8);
        let crc = match u32_at(&header, 14) {
            0 => entry.crc,
            crc => crc,
        };
        let pick = |local: u32, listed: u64| if local != 0 && local != 0xffff_ffff { u64::from(local) } else { listed };
        let compressed_size = pick(u32_at(&header, 18), entry.compressed_size);
        let size = pick(u32_at(&header, 22), entry.size);
        if flags & 1 != 0 {
            return Err(error("Entry encrypted"));
        }
        if method != 0 && method != 8 {
            return Err(error(format!("Unknown compression method: {method}")));
        }
        let data = entry.offset + LOCHDR as u64 + u64::from(u16_at(&header, 26)) + u64::from(u16_at(&header, 28));
        Ok(EntryStream {
            file: self.file.try_clone().map_err(|err| InstallError::io_call(&err, "open"))?,
            position: data,
            left: compressed_size,
            unpacker: Unpacker::new(method),
            // if bit 3 (0x08) of the general-purpose flags field is set, then the CRC-32 and file sizes are not known when the header is written
            verify: (flags & 0x8 != 0x8).then_some((crc, size)),
            crc: crc32fast::Hasher::new(),
            seen: 0,
            ready: VecDeque::new(),
            ended: false,
        })
    }
}

impl StreamZip {
    /// The entries as node-stream-zip's `entries` object lists them (`for (const e in entries)`):
    /// names that are array indexes first, by their number, then the others in the archive's order.
    fn entries_in_key_order(&self) -> Vec<&StreamZipEntry> {
        let index = |name: &str| -> Option<u32> {
            let n: u32 = name.parse().ok()?;
            (n != u32::MAX && n.to_string() == name).then_some(n)
        };
        let mut indexed: Vec<(u32, &StreamZipEntry)> = self.entries.iter().filter_map(|e| index(&e.name).map(|n| (n, e))).collect();
        indexed.sort_by_key(|(n, _)| *n);
        let mut out: Vec<&StreamZipEntry> = indexed.into_iter().map(|(_, e)| e).collect();
        out.extend(self.entries.iter().filter(|e| index(&e.name).is_none()));
        out
    }

    /// `await zip.extract(null, outPath)`: every folder the entries name made (fewest parts
    /// first), then every file written in turn (`fs.open(outPath, "w")` and the entry's stream
    /// piped in). Answers how many files were written.
    pub fn extract_all(&self, out_path: &str) -> InstallResult<u64> {
        use ppo_dolphin_base::node_path;
        use std::io::Write;
        let mut files: Vec<&StreamZipEntry> = Vec::new();
        let mut dirs: Vec<Vec<String>> = Vec::new();
        let mut all_dirs: std::collections::HashSet<String> = std::collections::HashSet::new();
        for entry in self.entries_in_key_order() {
            let mut rel_path = entry.name.clone();
            if !entry.is_directory {
                files.push(entry);
                rel_path = node_path::dirname(&rel_path);
            }
            if !rel_path.is_empty() && !all_dirs.contains(&rel_path) && rel_path != "." {
                all_dirs.insert(rel_path.clone());
                let mut parts: Vec<String> = rel_path.split('/').filter(|f| !f.is_empty()).map(str::to_owned).collect();
                if !parts.is_empty() {
                    dirs.push(parts.clone());
                }
                while parts.len() > 1 {
                    parts.pop();
                    let parts_path = parts.join("/");
                    if all_dirs.contains(&parts_path) || parts_path == "." {
                        break;
                    }
                    all_dirs.insert(parts_path);
                    dirs.push(parts.clone());
                }
            }
        }
        dirs.sort_by_key(Vec::len);
        for dir in &dirs {
            let parts: Vec<&str> = dir.iter().map(String::as_str).collect();
            let dir = node_path::join(&[out_path, &node_path::join(&parts)]);
            match std::fs::create_dir_all(&dir) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(err) => return Err(InstallError::io(&err, "mkdir", &dir)),
            }
        }
        let mut count = 0;
        for file in files {
            let target = node_path::join(&[out_path, &file.name]);
            let mut stream = self.stream(&file.name)?;
            let mut out = File::create(&target).map_err(|err| InstallError::io(&err, "open", &target))?;
            while let Some(piece) = stream.next()? {
                out.write_all(&piece).map_err(|err| InstallError::io_call(&err, "write"))?;
            }
            count += 1;
        }
        Ok(count)
    }
}

/// A Readable's `highWaterMark`.
const READ_BYTES: usize = 16 * 1024;

/// An entry's data, as the stream `zip.stream()` gives hands it on.
pub struct EntryStream {
    file: File,
    position: u64,
    left: u64,
    unpacker: Unpacker,
    verify: Option<(u32, u64)>,
    crc: crc32fast::Hasher,
    seen: u64,
    ready: VecDeque<Vec<u8>>,
    ended: bool,
}

impl EntryStream {
    /// The next `data` piece; `None` at the end; the error the stream ends with.
    pub fn next(&mut self) -> InstallResult<Option<Vec<u8>>> {
        loop {
            if let Some(piece) = self.ready.pop_front() {
                // EntryVerifyStream: the piece is checked, then handed on.
                self.crc.update(&piece);
                self.seen += piece.len() as u64;
                if let Some((crc, size)) = self.verify {
                    if self.seen >= size {
                        if self.crc.clone().finalize() != crc {
                            return Err(error("Invalid CRC"));
                        }
                        if self.seen != size {
                            return Err(error("Invalid size"));
                        }
                    }
                }
                return Ok(Some(piece));
            }
            if self.ended {
                return Ok(None);
            }
            let want = READ_BYTES.min(self.left as usize);
            let packed = if want == 0 { Vec::new() } else { read_exact_at(&self.file, self.position, want)? };
            if packed.is_empty() {
                self.ended = true;
                self.unpacker.end()?;
                continue;
            }
            self.position += packed.len() as u64;
            self.left -= packed.len() as u64;
            let ready = &mut self.ready;
            self.unpacker.write(&packed, &mut |piece| {
                ready.push_back(piece.to_vec());
                Ok(())
            })?;
        }
    }
}
