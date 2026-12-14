//! launcher/src/dolphin/missing_dlls.ts
//!
//! Why Dolphin could not start on Windows (exit 0xC0000135, a DLL not found, or 0xC000007B, a DLL
//! that is not 64-bit): reads the import tables of Dolphin.exe and of the DLLs beside it and looks
//! for each imported DLL where Windows would, so the toast can name the file and what installs it
//! (board card 2026-10-24: a player still had "Required DLLs ... are missing" after installing the
//! Visual C++ Redistributable, and nothing said which DLL).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{DolphinError, DolphinResult};
use crate::node_path;
use crate::types::{MissingDll, MissingDllProblem};
use futures::future::BoxFuture;
use std::collections::HashSet;

const IMAGE_FILE_MACHINE_AMD64: u16 = 0x8664;

/// The machine type and the load-time imports (not delay-loaded ones) of a PE file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeInfo {
    pub machine: u16,
    pub imports: Vec<String>,
}

/// Node's error for a `buf.readUIntXXLE(offset)` past the end of the buffer (`width` bytes at `offset`).
fn out_of_range(len: usize, offset: u64, width: u64) -> DolphinError {
    if (len as u64) < width {
        return DolphinError { message: "Attempt to access memory outside buffer bounds".into(), code: Some("ERR_BUFFER_OUT_OF_BOUNDS"), name: Some("RangeError") };
    }
    // Node writes an integer past 2^32 with "_" between its thousands.
    let mut received = offset.to_string();
    if offset > 1 << 32 {
        let mut grouped = String::new();
        for (i, c) in received.chars().enumerate() {
            if i > 0 && (received.len() - i) % 3 == 0 {
                grouped.push('_');
            }
            grouped.push(c);
        }
        received = grouped;
    }
    DolphinError {
        message: format!(
            "The value of \"offset\" is out of range. It must be >= 0 and <= {}. Received {received}",
            len as u64 - width
        ),
        code: Some("ERR_OUT_OF_RANGE"),
        name: Some("RangeError"),
    }
}

fn u16_le(data: &[u8], at: u64) -> DolphinResult<u16> {
    match usize::try_from(at).ok().and_then(|at| data.get(at..at.checked_add(2)?)) {
        Some(bytes) => Ok(u16::from_le_bytes([bytes[0], bytes[1]])),
        None => Err(out_of_range(data.len(), at, 2)),
    }
}

fn u32_le(data: &[u8], at: u64) -> DolphinResult<u32> {
    match usize::try_from(at).ok().and_then(|at| data.get(at..at.checked_add(4)?)) {
        Some(bytes) => Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        None => Err(out_of_range(data.len(), at, 4)),
    }
}

struct PeSection {
    va: u64,
    size: u64,
    raw: u64,
}

/// The machine type and the load-time imports (not delay-loaded ones) of a PE file: `None` for a
/// file that is not one. A PE whose headers point past its end is an error, as the TypeScript's
/// reads throw there.
pub fn read_pe(data: &[u8]) -> DolphinResult<Option<PeInfo>> {
    if data.len() < 0x40 || u16_le(data, 0)? != 0x5a4d {
        return Ok(None);
    }
    let pe = u32_le(data, 0x3c)? as u64;
    if pe + 24 > data.len() as u64 || u32_le(data, pe)? != 0x4550 {
        return Ok(None);
    }
    let machine = u16_le(data, pe + 4)?;
    let section_count = u16_le(data, pe + 6)? as u64;
    let optional_size = u16_le(data, pe + 20)? as u64;
    let optional = pe + 24;
    let magic = u16_le(data, optional)?;
    let data_dirs = optional + if magic == 0x20b { 112 } else { 96 };
    let import_rva = u32_le(data, data_dirs + 8)? as u64;
    let mut sections: Vec<PeSection> = Vec::new();
    for i in 0..section_count {
        let s = optional + optional_size + i * 40;
        let virtual_size = u32_le(data, s + 8)? as u64;
        let raw_size = u32_le(data, s + 16)? as u64;
        sections.push(PeSection { va: u32_le(data, s + 12)? as u64, size: virtual_size.max(raw_size), raw: u32_le(data, s + 20)? as u64 });
    }
    let offset = |rva: u64| -> Option<u64> {
        sections.iter().find(|sec| rva >= sec.va && rva < sec.va + sec.size).map(|s| rva - s.va + s.raw)
    };
    // `data.toString("latin1", at, end)`: every byte is the character of its number.
    let c_string = |at: u64| -> String {
        let Some(rest) = usize::try_from(at).ok().and_then(|at| data.get(at..)) else {
            return String::new();
        };
        let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        rest[..end].iter().map(|b| *b as char).collect()
    };
    let mut imports: Vec<String> = Vec::new();
    let mut entry = if import_rva != 0 { offset(import_rva) } else { None };
    while let Some(at) = entry {
        if at + 20 > data.len() as u64 {
            break;
        }
        let name_rva = u32_le(data, at + 12)? as u64;
        if name_rva == 0 {
            break;
        }
        if let Some(name_at) = offset(name_rva) {
            imports.push(c_string(name_at));
        }
        entry = Some(at + 20);
    }
    Ok(Some(PeInfo { machine, imports }))
}

/// API sets resolve inside Windows, not to files.
fn is_api_set(name: &str) -> bool {
    // /^(api|ext)-ms-/i
    let lower: String = name.chars().take(7).flat_map(char::to_lowercase).collect();
    lower == "api-ms-" || lower == "ext-ms-"
}

/// `systemDir`'s default: `%SystemRoot%\System32` (`C:\Windows` without the variable).
pub fn default_system_dir() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    node_path::join(&[&root, "System32"])
}

/// `pathDirs`' default: PATH's folders.
pub fn default_path_dirs() -> Vec<String> {
    std::env::var("PATH")
        .unwrap_or_default()
        .split(node_path::delimiter())
        .filter(|dir| !dir.is_empty())
        .map(str::to_string)
        .collect()
}

async fn exists(file: &str) -> bool {
    tokio::fs::metadata(file).await.map(|s| s.is_file()).unwrap_or(false)
}

async fn machine_of(file: &str) -> DolphinResult<Option<u16>> {
    let data = tokio::fs::read(file).await.unwrap_or_default();
    Ok(read_pe(&data)?.map(|pe| pe.machine))
}

struct Search<'a> {
    app_dir: String,
    system_dir: &'a str,
    path_dirs: &'a [String],
    found: Vec<MissingDll>,
    seen: HashSet<String>,
}

impl Search<'_> {
    fn visit<'s>(&'s mut self, file: String, label: String) -> BoxFuture<'s, DolphinResult<()>> {
        Box::pin(async move {
            let bytes = tokio::fs::read(&file).await.map_err(|e| DolphinError::read_file(&e, &file))?;
            let Some(pe) = read_pe(&bytes)? else {
                return Ok(());
            };
            for name in pe.imports {
                let key = name.to_lowercase();
                if is_api_set(&name) || self.seen.contains(&key) {
                    continue;
                }
                self.seen.insert(key);
                let local = node_path::join(&[&self.app_dir, &name]);
                if exists(&local).await {
                    if machine_of(&local).await? != Some(IMAGE_FILE_MACHINE_AMD64) {
                        self.found.push(MissingDll { name, imported_by: label.clone(), problem: MissingDllProblem::NotX64 });
                    } else {
                        self.visit(local, name).await?;
                    }
                    continue;
                }
                let mut location: Option<String> = None;
                for dir in std::iter::once(self.system_dir).chain(self.path_dirs.iter().map(String::as_str)) {
                    let candidate = node_path::join(&[dir, &name]);
                    if exists(&candidate).await {
                        location = Some(candidate);
                        break;
                    }
                }
                match location {
                    None => self.found.push(MissingDll { name, imported_by: label.clone(), problem: MissingDllProblem::Missing }),
                    Some(location) => {
                        if machine_of(&location).await? != Some(IMAGE_FILE_MACHINE_AMD64) {
                            self.found.push(MissingDll { name, imported_by: label.clone(), problem: MissingDllProblem::NotX64 });
                        }
                    }
                }
            }
            Ok(())
        })
    }
}

/// The DLLs Dolphin (`exePath`) imports that Windows cannot load: looked for beside it (and then
/// the DLLs found there in turn), else in System32 or a PATH folder.
/// `system_dir` and `path_dirs`: `None` for this PC's (`default_system_dir`, `default_path_dirs`).
pub async fn find_missing_dlls(exe_path: &str, system_dir: Option<&str>, path_dirs: Option<&[String]>) -> DolphinResult<Vec<MissingDll>> {
    let default_system = default_system_dir();
    let default_paths;
    let path_dirs = match path_dirs {
        Some(dirs) => dirs,
        None => {
            default_paths = default_path_dirs();
            &default_paths
        }
    };
    let mut search = Search {
        app_dir: node_path::dirname(exe_path),
        system_dir: system_dir.unwrap_or(&default_system),
        path_dirs,
        found: Vec::new(),
        seen: HashSet::new(),
    };
    search.visit(exe_path.to_string(), node_path::basename(exe_path)).await?;
    Ok(search.found)
}
