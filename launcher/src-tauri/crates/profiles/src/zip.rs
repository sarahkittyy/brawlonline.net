//! The zip a profile is shared as when it has files of the player's own: written an entry at a time, and read the same way,
//! since texture packs are hundreds of MB. What is read is a stranger's: sizes are limited, and checked as they come.

use ppo_dolphin_install::remote_zip::{parse_central_directory, ZipEntry};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The largest entry (a texture pack's largest texture, a long WAV).
pub const MAX_ENTRY: u64 = 256 << 20;
/// (Without ZIP64.)
const MAX_FILE: u64 = 0xFFFF_0000;
const MAX_ENTRIES: usize = 60_000;
/// All of it unpacked.
const MAX_UNPACKED: u64 = 8 << 30;
const TOO_LARGE: &str = "The file is too large.";
const DAMAGED: &str = "The archive is damaged or not a zip.";

pub struct Writer {
    out: BufWriter<File>,
    at: u64,
    list: Vec<u8>,
    entries: usize,
}

impl Writer {
    pub fn create(path: &Path) -> Result<Writer, String> {
        let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Writer { out: BufWriter::new(file), at: 0, list: Vec::new(), entries: 0 })
    }

    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        let packed = enc.write_all(data).and_then(|()| enc.finish()).map_err(|e| e.to_string())?;
        let (method, body) = if packed.len() < data.len() { (8u16, &packed[..]) } else { (0, data) };
        if data.len() as u64 > MAX_ENTRY || self.at + body.len() as u64 + self.list.len() as u64 > MAX_FILE || self.entries >= MAX_ENTRIES {
            return Err(TOO_LARGE.into());
        }
        // Version 2.0, UTF-8 names, 1 January 1980.
        let mut fields = Vec::new();
        for v in [20u16, 0x0800, method, 0, 0x21] {
            fields.extend(v.to_le_bytes());
        }
        for v in [crc32fast::hash(data), body.len() as u32, data.len() as u32] {
            fields.extend(v.to_le_bytes());
        }
        fields.extend((name.len() as u16).to_le_bytes());
        fields.extend([0, 0]);
        self.list.extend(b"PK\x01\x02\x14\x00");
        self.list.extend(&fields);
        self.list.extend([0; 10]);
        self.list.extend((self.at as u32).to_le_bytes());
        self.list.extend(name.as_bytes());
        for part in [&b"PK\x03\x04"[..], &fields, name.as_bytes(), body] {
            self.out.write_all(part).map_err(|e| e.to_string())?;
            self.at += part.len() as u64;
        }
        self.entries += 1;
        Ok(())
    }

    pub fn finish(mut self) -> Result<(), String> {
        let mut end = b"PK\x05\x06\0\0\0\0".to_vec();
        end.extend([(self.entries as u16).to_le_bytes(); 2].concat());
        end.extend((self.list.len() as u32).to_le_bytes());
        end.extend((self.at as u32).to_le_bytes());
        end.extend([0, 0]);
        self.out.write_all(&self.list).and_then(|()| self.out.write_all(&end)).and_then(|()| self.out.flush()).map_err(|e| e.to_string())
    }
}

pub struct Reader {
    file: File,
    entries: Vec<ZipEntry>,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Reader, String> {
        let text = |e: std::io::Error| e.to_string();
        let mut file = File::open(path).map_err(text)?;
        let len = file.metadata().map_err(text)?.len();
        let tail = len.min(22 + 65535);
        let mut end = vec![0; tail as usize];
        file.seek(SeekFrom::Start(len - tail)).and_then(|_| file.read_exact(&mut end)).map_err(text)?;
        let at = (0..end.len().saturating_sub(21)).rev().find(|&i| end[i..i + 4] == [0x50, 0x4b, 5, 6]).ok_or(DAMAGED)?;
        let n32 = |i: usize| u64::from(u32::from_le_bytes([end[at + i], end[at + i + 1], end[at + i + 2], end[at + i + 3]]));
        let count = usize::from(u16::from_le_bytes([end[at + 10], end[at + 11]]));
        let (size, offset) = (n32(12), n32(16));
        if offset + size > len || size > 64 << 20 || count > MAX_ENTRIES {
            return Err(DAMAGED.into());
        }
        let mut list = vec![0; size as usize];
        file.seek(SeekFrom::Start(offset)).and_then(|_| file.read_exact(&mut list)).map_err(text)?;
        let entries = parse_central_directory(&list, count as u64).map_err(|e| e.message)?;
        if entries.iter().try_fold(0u64, |sum, e| sum.checked_add(e.size)).is_none_or(|sum| sum > MAX_UNPACKED) {
            return Err(TOO_LARGE.into());
        }
        Ok(Reader { file, entries })
    }

    pub fn has(&self, name: &str) -> bool {
        self.entries.iter().any(|e| e.name == name)
    }

    /// The entries below the folder `dir` ("a/b/"), and their sizes.
    pub fn below(&self, dir: &str) -> Vec<(String, u64)> {
        self.entries.iter().filter(|e| e.name.starts_with(dir) && !e.name.ends_with('/')).map(|e| (e.name.clone(), e.size)).collect()
    }

    pub fn size(&self, name: &str) -> u64 {
        self.entries.iter().find(|e| e.name == name).map_or(0, |e| e.size)
    }

    /// An entry of `max` bytes at most.
    pub fn read(&mut self, name: &str, max: u64) -> Result<Vec<u8>, String> {
        let e = self.entries.iter().find(|e| e.name == name).ok_or_else(|| format!("The archive is damaged ({name})."))?.clone();
        if e.size > max.min(MAX_ENTRY) {
            return Err(TOO_LARGE.into());
        }
        let damaged = || format!("The archive is damaged ({name}).");
        let mut head = [0u8; 30];
        self.file.seek(SeekFrom::Start(e.offset)).and_then(|_| self.file.read_exact(&mut head)).map_err(|_| damaged())?;
        let skip = i64::from(u16::from_le_bytes([head[26], head[27]])) + i64::from(u16::from_le_bytes([head[28], head[29]]));
        self.file.seek(SeekFrom::Current(skip)).map_err(|_| damaged())?;
        let body = (&mut self.file).take(e.compressed_size);
        let mut out = Vec::new();
        // (One byte more than it says, to see that there isn't.)
        let read = match e.method {
            0 => { body }.take(e.size + 1).read_to_end(&mut out),
            8 => flate2::read::DeflateDecoder::new(body).take(e.size + 1).read_to_end(&mut out),
            _ => return Err(damaged()),
        };
        if read.is_err() || out.len() as u64 != e.size || crc32fast::hash(&out) != e.crc32 {
            return Err(damaged());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_again() {
        let path = std::env::temp_dir().join(format!("ppo-profiles-zip-{}.zip", std::process::id()));
        let mut w = Writer::create(&path).unwrap();
        w.add("profile.json", b"{}").unwrap();
        w.add("textures/0/a é.dds", &vec![7; 100_000]).unwrap();
        w.finish().unwrap();
        // The launcher's own reader of mods reads it too.
        let bytes = std::fs::read(&path).unwrap();
        assert!(bytes.len() < 2000);
        let all = ppo_mod_pack::archive::read(&bytes, "a.zip", &|_, _| true, Default::default()).unwrap();
        assert_eq!(all.entries.len(), 2);
        let mut r = Reader::open(&path).unwrap();
        assert!(r.has("profile.json") && !r.has("other"));
        assert_eq!((r.read("profile.json", 10).unwrap(), r.below("textures/0/"), r.size("profile.json")), (b"{}".to_vec(), vec![("textures/0/a é.dds".to_owned(), 100_000)], 2));
        assert_eq!(r.read("textures/0/a é.dds", 1 << 20).unwrap(), vec![7; 100_000]);
        assert_eq!(r.read("textures/0/a é.dds", 10), Err(TOO_LARGE.into()));
        // A changed byte is noticed, and what is no zip.
        let mut bad = bytes.clone();
        bad[30 + "profile.json".len()] ^= 1;
        std::fs::write(&path, &bad).unwrap();
        assert!(Reader::open(&path).unwrap().read("profile.json", 10).is_err());
        std::fs::write(&path, b"no zip").unwrap();
        assert!(Reader::open(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
