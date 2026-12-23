//! Game file sources: the Brawl disc (an extracted DATA/files folder, or an ISO read on demand through DolphinTool)
//! and the Project+ virtual SD card (a FAT32 sd.raw image, or a folder holding the SD contents).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::Arc;

use ppo_common::node_error::{code_of, NodeError};

pub use crate::catalog::Origin;
use crate::fat32::FatImage;
use crate::js::{Error, Result};
use crate::node_path;

/// A file's bytes, shared between whoever read it and the caches that keep it.
pub type FileData = Arc<Vec<u8>>;

/// A read-only tree of game files addressed by relative, slash-separated paths (e.g. "menu2/sc_title_en.pac").
pub trait GameFileSource {
    fn kind(&self) -> Origin;
    fn label(&self) -> String;
    /// Returns the file contents, or `None` if the file does not exist.
    fn read(&mut self, rel_path: &str) -> Result<Option<FileData>>;
    fn close(&mut self) -> Result<()>;
}

pub(crate) fn normalize_rel(p: &str) -> String {
    p.replace('\\', "/").trim_start_matches('/').to_string()
}

fn is_dir(p: &str) -> bool {
    ppo_common::fs_stat::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

/// `fs.promises.readFile(p)`, with Node's error for what cannot be read.
pub(crate) fn read_file(p: &str) -> std::result::Result<Vec<u8>, NodeError> {
    match std::fs::read(p) {
        Ok(data) => Ok(data),
        // Node opens a folder and fails at the read; Windows does not open one this way.
        Err(_) if cfg!(windows) && is_dir(p) => {
            Err(NodeError::with_code("EISDIR", "EISDIR: illegal operation on a directory, read"))
        }
        Err(e) if code_of(&e) == "EISDIR" => Err(NodeError::from_io_call(&e, "read")),
        Err(e) => Err(NodeError::from_io(&e, "open", p)),
    }
}

fn read_if_exists(p: &str) -> Result<Option<FileData>> {
    match read_file(p) {
        Ok(data) => Ok(Some(Arc::new(data))),
        Err(err) if err.code == "ENOENT" || err.code == "ENOTDIR" => Ok(None),
        Err(err) => Err(Error::node(err)),
    }
}

fn join_rel(root: &str, parts: &[&str]) -> String {
    let mut all = vec![root];
    all.extend_from_slice(parts);
    node_path::join(&all)
}

/// Resolves a user-supplied extracted-disc path to the folder that directly contains "menu2", "system", ...
pub fn resolve_disc_root(p: &str) -> Result<String> {
    for candidate in [node_path::join(&[p, "DATA", "files"]), node_path::join(&[p, "files"]), p.to_string()] {
        if is_dir(&node_path::join(&[&candidate, "system"])) {
            return Ok(candidate);
        }
    }
    Err(Error::new(format!("No Brawl disc files found under {p} (expected .../DATA/files/system)")))
}

#[derive(Debug)]
pub struct DiscFolderSource {
    root: String,
}

impl DiscFolderSource {
    pub fn open(p: &str) -> Result<DiscFolderSource> {
        Ok(DiscFolderSource { root: resolve_disc_root(p)? })
    }
}

impl GameFileSource for DiscFolderSource {
    fn kind(&self) -> Origin {
        Origin::Disc
    }

    fn label(&self) -> String {
        self.root.clone()
    }

    fn read(&mut self, rel_path: &str) -> Result<Option<FileData>> {
        let rel = normalize_rel(rel_path);
        read_if_exists(&join_rel(&self.root, &rel.split('/').collect::<Vec<_>>()))
    }

    fn close(&mut self) -> Result<()> {
        // nothing to release
        Ok(())
    }
}

/// What a run of a program printed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
}

/// What a run that failed was rejected with: Node's error, with what the program printed where there was any.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecError {
    pub message: String,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
}

pub type ExecFileFn = Box<dyn FnMut(&str, &[String]) -> std::result::Result<ExecOutput, ExecError>>;

/// `execFile(file, args, { windowsHide: true, maxBuffer: 16 * 1024 * 1024 })`: `ppo_common::node_exec`'s execFile
/// (the program started as libuv starts it, through `node_spawn`):
///
/// - On Windows the program is found as libuv finds it (`search_path`), and a batch file (`.bat`, `.cmd`) is refused
///   (Node's `IsWindowsBatchFile`).
/// - A program that does not start: for `EACCES`, `EAGAIN`, `EMFILE`, `ENFILE` and `ENOENT` Node emits
///   `spawn <file> <CODE>` and the callback gets empty outputs; any other code is thrown from `execFile` itself as
///   `spawn <CODE>`, with no outputs.
/// - The program's input is a pipe left open, as Node's is.
/// - Its outputs are read as they come and decoded as UTF-8 as Node's stream decoder does; when one passes 16 MiB
///   (counted in the UTF-8 bytes of what was decoded), the piece that passed it is cut to what is left counted in
///   UTF-16 units, both outputs stop being read, the program is ended, and the error is `<stdout|stderr> maxBuffer
///   length exceeded`.
/// - A program that ends other than with 0: `Command failed: <file> <args joined by spaces>\n<stderr>`.
///
/// It runs on a thread of its own (`exec_file_blocking`): the source is read from code that waits for it.
pub fn default_exec(file: &str, args: &[String]) -> std::result::Result<ExecOutput, ExecError> {
    use ppo_common::node_exec::{exec_file_blocking, ExecFileOptions};
    let options = ExecFileOptions { windows_hide: true, max_buffer: 16 * 1024 * 1024, ..Default::default() };
    match exec_file_blocking(file, args, &options) {
        Ok(result) => {
            let (stdout, stderr) = (result.stdout.text(), result.stderr.text());
            match result.error {
                None => Ok(ExecOutput { stdout, stderr }),
                Some(err) => Err(ExecError { message: err.message, stdout: Some(stdout), stderr: Some(stderr) }),
            }
        }
        Err(thrown) => Err(ExecError { message: thrown.message, stdout: None, stderr: None }),
    }
}

/// `DiscIsoSource.open`'s options.
pub struct DiscIsoOptions {
    pub iso_path: String,
    pub dolphin_tool_path: String,
    pub tmp_dir: Option<String>,
    pub exec: Option<ExecFileFn>,
}

/// Reads single files out of a Wii disc image (ISO/WBFS/RVZ/...) with Dolphin's command line tool:
/// `DolphinTool extract -i <image> -o <tmp> -p DATA -s /<path> -q`, which writes `<tmp>/DATA/files/<path>`.
/// The Wii disc encryption is handled entirely by DolphinTool; no keys are used here.
pub struct DiscIsoSource {
    // What each path gave, an error too.
    cache: HashMap<String, Result<Option<FileData>>>,
    iso_path: String,
    dolphin_tool_path: String,
    tmp_dir: String,
    owns_tmp: bool,
    exec: ExecFileFn,
}

/// `fs.promises.access(path, mode)`: that the file is there (and, off Windows, can be read when `readable`).
fn access(path: &str, readable: bool) -> Result<()> {
    let checked = if readable && !cfg!(windows) {
        std::fs::File::open(path).map(|_| ())
    } else {
        ppo_common::fs_stat::metadata(path).map(|_| ())
    };
    checked.map_err(|e| Error::io_path(&e, "access", path))
}

fn mkdir_recursive(dir: &str) -> Result<()> {
    ppo_common::fs_stat::create_dir_all(dir).map_err(|e| Error::io_path(&e, "mkdir", dir))
}

/// `fs.promises.rm(path, { recursive: true, force: true })`: libuv's calls (ppo-common's `node_fs::rm_blocking`).
fn rm_recursive_force(path: &str) -> Result<()> {
    let options = ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() };
    ppo_common::node_fs::rm_blocking(std::path::Path::new(path), options).map_err(Error::node)
}

impl DiscIsoSource {
    pub fn open(opts: DiscIsoOptions) -> Result<DiscIsoSource> {
        access(&opts.iso_path, true)?;
        access(&opts.dolphin_tool_path, false)?;
        let owns_tmp = opts.tmp_dir.is_none();
        let tmp = match opts.tmp_dir {
            Some(tmp) => tmp,
            None => node_path::mkdtemp(&node_path::join(&[&node_path::os_tmpdir(), "brawl-assets-"]))?,
        };
        mkdir_recursive(&tmp)?;
        Ok(DiscIsoSource {
            cache: HashMap::new(),
            iso_path: opts.iso_path,
            dolphin_tool_path: opts.dolphin_tool_path,
            tmp_dir: tmp,
            owns_tmp,
            exec: opts.exec.unwrap_or_else(|| Box::new(default_exec)),
        })
    }

    fn extract(&mut self, rel: &str) -> Result<Option<FileData>> {
        let out = node_path::join(&[&self.tmp_dir, "x"]);
        let args: Vec<String> = ["extract", "-i", &self.iso_path, "-o", &out, "-p", "DATA", "-s", &format!("/{rel}"), "-q"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if let Err(err) = (self.exec)(&self.dolphin_tool_path, &args) {
            let msg = format!("{}{}", err.stderr.as_deref().unwrap_or(""), err.stdout.as_deref().unwrap_or(""));
            // DolphinTool prints "No file/folder was extracted." and exits 1 for a path that is not on the disc.
            let lower = msg.to_ascii_lowercase();
            if ["no file/folder was extracted", "not found", "does not exist", "no such"].iter().any(|s| lower.contains(s)) {
                return Ok(None);
            }
            let trimmed = ppo_common::js::trim(&msg);
            let said = if trimmed.is_empty() { err.message.as_str() } else { trimmed };
            return Err(Error::new(format!("DolphinTool failed to extract /{rel}: {said}")));
        }
        let parts: Vec<&str> = rel.split('/').collect();
        let under = |head: &[&str]| {
            let mut all = vec![out.as_str()];
            all.extend_from_slice(head);
            all.extend_from_slice(&parts);
            node_path::join(&all)
        };
        for candidate in [under(&["DATA", "files"]), under(&["files"]), under(&[])] {
            if let Some(data) = read_if_exists(&candidate)? {
                // `fs.promises.rm(candidate, { force: true })`
                let options = ppo_common::node_fs::RmOptions { force: true, ..Default::default() };
                ppo_common::node_fs::rm_blocking(std::path::Path::new(&candidate), options).map_err(Error::node)?;
                return Ok(Some(data));
            }
        }
        Ok(None)
    }
}

impl GameFileSource for DiscIsoSource {
    fn kind(&self) -> Origin {
        Origin::Disc
    }

    fn label(&self) -> String {
        self.iso_path.clone()
    }

    fn read(&mut self, rel_path: &str) -> Result<Option<FileData>> {
        let rel = normalize_rel(rel_path);
        if let Some(cached) = self.cache.get(&rel) {
            return cached.clone();
        }
        // DolphinTool runs are serialised; concurrent runs on one image gain nothing.
        let result = self.extract(&rel);
        self.cache.insert(rel, result.clone());
        result
    }

    fn close(&mut self) -> Result<()> {
        if self.owns_tmp {
            rm_recursive_force(&self.tmp_dir)
        } else {
            rm_recursive_force(&node_path::join(&[&self.tmp_dir, "x"]))
        }
    }
}

/// Default location of the Project+ game files on the SD card.
pub const PPLUS_ROOT: &str = "/Project+/pf/";

/// The Project+ SD card: a FAT32 image (sd.raw) or a folder with the card contents. Paths are relative to the P+
/// root (`/Project+/pf/`).
#[derive(Debug)]
pub struct SdSource {
    label: String,
    fat: Option<FatImage>,
    folder: Option<String>,
    root: String,
}

impl SdSource {
    /// `SdSource.open(sdPath)`: rooted at [`PPLUS_ROOT`].
    pub fn open(sd_path: &str) -> Result<SdSource> {
        SdSource::open_at(sd_path, PPLUS_ROOT)
    }

    /// `SdSource.open(sdPath, root)`.
    pub fn open_at(sd_path: &str, root: &str) -> Result<SdSource> {
        if is_dir(sd_path) {
            return Ok(SdSource {
                label: sd_path.to_string(),
                fat: None,
                folder: Some(sd_path.to_string()),
                root: root.to_string(),
            });
        }
        Ok(SdSource { label: sd_path.to_string(), fat: Some(FatImage::open(sd_path)?), folder: None, root: root.to_string() })
    }

    /// `SdSource.fromFat(fat)`: labelled "sd", rooted at [`PPLUS_ROOT`].
    pub fn from_fat(fat: FatImage) -> SdSource {
        SdSource::from_fat_at(fat, "sd", PPLUS_ROOT)
    }

    /// `SdSource.fromFat(fat, label, root)`.
    pub fn from_fat_at(fat: FatImage, label: &str, root: &str) -> SdSource {
        SdSource { label: label.to_string(), fat: Some(fat), folder: None, root: root.to_string() }
    }

    /// The names of a folder's files; none for a folder that is not there.
    pub fn list(&mut self, rel_dir: &str) -> Result<Vec<String>> {
        let full = format!("{}/{}", self.root.trim_end_matches('/'), normalize_rel(rel_dir));
        if let Some(fat) = &mut self.fat {
            return match fat.stat(&full)? {
                Some(e) if e.is_directory => Ok(fat.readdir(&full)?.into_iter().filter(|e| !e.is_directory).map(|e| e.name).collect()),
                _ => Ok(Vec::new()),
            };
        }
        let folder = self.folder.as_deref().unwrap_or("");
        let dir = join_rel(folder, &full.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>());
        let Ok(entries) = std::fs::read_dir(&dir) else { return Ok(Vec::new()) };
        Ok(entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
    }
}

impl GameFileSource for SdSource {
    fn kind(&self) -> Origin {
        Origin::Sd
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn read(&mut self, rel_path: &str) -> Result<Option<FileData>> {
        let full = format!("{}/{}", self.root.trim_end_matches('/'), normalize_rel(rel_path));
        if let Some(fat) = &mut self.fat {
            return match fat.stat(&full)? {
                Some(e) if !e.is_directory => Ok(Some(Arc::new(fat.read_file(&full)?))),
                _ => Ok(None),
            };
        }
        let folder = self.folder.as_deref().unwrap_or("");
        read_if_exists(&join_rel(folder, &full.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>()))
    }

    fn close(&mut self) -> Result<()> {
        match &mut self.fat {
            Some(fat) => fat.close(),
            None => Ok(()),
        }
    }
}

/// Names a P+ SD file may have for a disc path: P+ ships un-localised names ("mu_menumain.pac") for files the disc
/// localises ("mu_menumain_en.pac"), and sometimes the localised name as well.
pub fn sd_name_variants(disc_rel_path: &str) -> Vec<String> {
    let rel = normalize_rel(disc_rel_path);
    let mut out = vec![rel.clone()];
    // rel.replace(/_(en|us|fr|sp|de|it|jp)(\.[^./]+)$/i, "$2")
    if let Some(dot) = rel.rfind('.') {
        let ext = &rel[dot + 1..];
        let before = &rel.as_bytes()[..dot];
        if !ext.is_empty() && !ext.contains('/') && before.len() >= 3 && before[before.len() - 3] == b'_' {
            let lang = [before[before.len() - 2].to_ascii_lowercase(), before[before.len() - 1].to_ascii_lowercase()];
            if [b"en", b"us", b"fr", b"sp", b"de", b"it", b"jp"].contains(&&lang) {
                out.insert(0, format!("{}{}", &rel[..dot - 3], &rel[dot..]));
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayeredHit {
    pub origin: Origin,
    pub path: String,
    pub data: FileData,
}

/// Looks a disc-relative path up on the SD (P+ overrides) first, then on the disc.
pub fn read_layered(
    disc: &mut dyn GameFileSource,
    sd: Option<&mut dyn GameFileSource>,
    disc_rel_path: &str,
) -> Result<Vec<LayeredHit>> {
    let mut hits: Vec<LayeredHit> = Vec::new();
    if let Some(sd) = sd {
        for v in sd_name_variants(disc_rel_path) {
            if let Some(data) = sd.read(&v)? {
                hits.push(LayeredHit { origin: Origin::Sd, path: v, data });
                break;
            }
        }
    }
    if let Some(d) = disc.read(disc_rel_path)? {
        hits.push(LayeredHit { origin: Origin::Disc, path: normalize_rel(disc_rel_path), data: d });
    }
    Ok(hits)
}
