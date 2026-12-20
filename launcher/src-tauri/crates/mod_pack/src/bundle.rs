//! The bundle the packaging tool makes and the catalog serves (docs/design/skins-library.md §10.4):
//! a zip of stored entries (what goes in is compressed already: the costume is LZ77, the pictures
//! PNG), `bundle.json` first, then the files it names. One bundle is one mod of one kind; for a
//! costume:
//!
//! ```json
//! { "v": 1, "type": "costume", "build": "pplus", "fighter": 0, "baseSlot": 0, "name": "Gold",
//!   "author": "...", "source": { "kind": "gamebanana", "modId": 1, "fileId": 2, "path": "P+/FitMarioGold.pac" },
//!   "files": { "costume": { "name": "costume.pac", "sha256": "...", "size": 1 },
//!              "csp": {...}, "stc": {...}, "bp": {...}, "thumb": {...} },
//!   "check": { ...Report } }
//! ```
//!
//! The server keeps each file by its SHA-256, so a launcher fetches the costume alone at match time
//! and the pictures alone for the catalog page.

use serde_json::Value;
use sha2::{Digest, Sha256};

pub const MANIFEST: &str = "bundle.json";
/// Bundle format version.
pub const VERSION: u64 = 1;
/// The largest bundle read back (a costume's is well under 1.5 MB).
pub const MAX_BUNDLE: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleFile {
    pub name: String,
    pub data: Vec<u8>,
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// `{ name, sha256, size }` of a file, as the manifest lists it.
pub fn file_entry(file: &BundleFile) -> Value {
    serde_json::json!({ "name": file.name, "sha256": sha256_hex(&file.data), "size": file.data.len() })
}

/// The bundle: `manifest` as `bundle.json`, then `files`, all stored.
pub fn write(manifest: &Value, files: &[BundleFile]) -> Vec<u8> {
    let json = serde_json::to_vec_pretty(manifest).unwrap_or_default();
    let all: Vec<(&str, &[u8])> =
        std::iter::once((MANIFEST, json.as_slice())).chain(files.iter().map(|f| (f.name.as_str(), f.data.as_slice()))).collect();
    let mut out = Vec::new();
    let mut dir = Vec::new();
    for (name, data) in &all {
        let crc = crc32fast::hash(data);
        let offset = out.len() as u32;
        let head = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&sig.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes());
            }
            h.extend_from_slice(&20u16.to_le_bytes()); // version needed
            h.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&[0, 0, 0x21, 0]); // 1980-01-01 00:00: bundles of the same files are the same bytes
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(data.len() as u32).to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes());
            h
        };
        out.extend(head(0x0403_4b50, false));
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        dir.extend(head(0x0201_4b50, true));
        dir.extend_from_slice(&[0; 6]); // comment, disk, internal attributes
        dir.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        dir.extend_from_slice(&offset.to_le_bytes());
        dir.extend_from_slice(name.as_bytes());
    }
    let at = out.len() as u32;
    let n = all.len() as u16;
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

/// A bundle read back: its manifest and files, each file's size and SHA-256 checked against the
/// manifest's `files`.
pub fn read(bytes: &[u8]) -> Result<(Value, Vec<BundleFile>), String> {
    if bytes.len() > MAX_BUNDLE {
        return Err("The bundle is too large.".into());
    }
    let limits = crate::archive::Limits { max_archive: MAX_BUNDLE as u64, max_entry: MAX_BUNDLE as u64, max_total: MAX_BUNDLE as u64, max_entries: 16 };
    if crate::archive::format_of(bytes) != crate::archive::Format::Zip {
        return Err("Not a bundle.".into());
    }
    let archive = crate::archive::read(bytes, "bundle", &|_, _| true, limits)?;
    if let Some(bad) = archive.skipped.iter().find(|s| s.error.is_some()) {
        return Err(format!("{} can't be read.", bad.path));
    }
    let mut files: Vec<BundleFile> = archive.entries.into_iter().map(|e| BundleFile { name: e.path, data: e.data }).collect();
    let at = files.iter().position(|f| f.name == MANIFEST).ok_or("The bundle has no manifest.")?;
    let manifest: Value = serde_json::from_slice(&files.remove(at).data).map_err(|e| format!("The manifest can't be read: {e}"))?;
    if manifest.get("v").and_then(Value::as_u64) != Some(VERSION) {
        return Err("A bundle of another version.".into());
    }
    let listed = manifest.get("files").and_then(Value::as_object).ok_or("The manifest lists no files.")?;
    for (role, entry) in listed {
        let name = entry.get("name").and_then(Value::as_str).unwrap_or_default();
        let file = files.iter().find(|f| f.name == name).ok_or_else(|| format!("{role}: {name} is missing."))?;
        if entry.get("size").and_then(Value::as_u64) != Some(file.data.len() as u64)
            || entry.get("sha256").and_then(Value::as_str) != Some(sha256_hex(&file.data).as_str())
        {
            return Err(format!("{role}: {name} is not the file the manifest lists."));
        }
    }
    if files.len() != listed.len() {
        return Err("The bundle has files its manifest doesn't list.".into());
    }
    Ok((manifest, files))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Value, Vec<BundleFile>) {
        let costume = BundleFile { name: "costume.pac".into(), data: b"\x11costume bytes".to_vec() };
        let csp = BundleFile { name: "csp.png".into(), data: b"\x89PNG picture".to_vec() };
        let manifest = serde_json::json!({
            "v": 1, "type": "costume", "build": "pplus", "fighter": 0, "baseSlot": 0, "name": "Gold",
            "files": { "costume": file_entry(&costume), "csp": file_entry(&csp) },
        });
        (manifest, vec![costume, csp])
    }

    #[test]
    fn writes_and_reads_back() {
        let (manifest, files) = sample();
        let bytes = write(&manifest, &files);
        assert_eq!(write(&manifest, &files), bytes, "the same files make the same bytes");
        let (m, f) = read(&bytes).unwrap();
        assert_eq!(m, manifest);
        assert_eq!(f, files);
        // Small: the files, the manifest and ~100 bytes a file of zip headers.
        assert!(bytes.len() < 30 + 400 + 3 * 110, "{}", bytes.len());
    }

    #[test]
    fn refuses_a_file_that_is_not_the_listed_one() {
        let (mut manifest, files) = sample();
        manifest["files"]["csp"]["sha256"] = "00".into();
        assert!(read(&write(&manifest, &files)).unwrap_err().contains("csp"));
        let (manifest, mut files) = sample();
        files.push(BundleFile { name: "extra.bin".into(), data: vec![1] });
        assert!(read(&write(&manifest, &files)).is_err());
        let (mut manifest, files) = sample();
        manifest["v"] = 2.into();
        assert!(read(&write(&manifest, &files)).is_err());
    }
}
