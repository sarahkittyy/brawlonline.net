//! rewrite of Inifile.cpp/Inifile.h from dolphin in Typescript
//! https://github.com/dolphin-emu/dolphin/blob/master/Source/Core/Common/IniFile.cpp
//!
//! (launcher/src/dolphin/config/ini_file.ts, in Rust.)

use crate::js::js_trim;
use crate::node_errors::node_error_code;
use crate::node_path;
use ppo_core::Scope;
use std::collections::HashMap;
use std::future::Future;
pub use ppo_common::node_error::NodeError;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const LOG: Scope = Scope::new("iniFile");

fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The start of a `key = value` line as Dolphin and the launcher write them: `/^[A-Za-z_][\w.]* = /`.
fn key_start(text: &str) -> bool {
    let b = text.as_bytes();
    if b.is_empty() || !(b[0].is_ascii_alphabetic() || b[0] == b'_') {
        return false;
    }
    let mut i = 1;
    while i < b.len() && (is_word(b[i]) || b[i] == b'.') {
        i += 1;
    }
    b[i..].starts_with(b" = ")
}

/// A section header such as `[Online]` or `[SDL_Hints]` at the start of `text`
/// (`/^\[[A-Za-z][\w]*\]/`): the header's length.
fn header(text: &str) -> Option<usize> {
    let b = text.as_bytes();
    if b.len() < 3 || b[0] != b'[' || !b[1].is_ascii_alphabetic() {
        return None;
    }
    let mut i = 2;
    while i < b.len() && is_word(b[i]) {
        i += 1;
    }
    (i < b.len() && b[i] == b']').then_some(i + 1)
}

fn starts_line(text: &str) -> bool {
    key_start(text) || header(text).is_some()
}

/// Splits a line that two overlapping saves wrote over each other. Each writer wrote the
/// file line by line at its own offset, and when the offsets differed by one byte the
/// second writer's lines landed one byte later, so a run of lines lost their newlines and
/// usually gained a doubled first character:
///
/// ```text
///     SSaveReplays = TrueRReplayMonthlyFolders = True[[Analytics]ID = 0123...
/// ```
///
/// Returns the lines found in it (`SaveReplays = True`, `ReplayMonthlyFolders = True`,
/// `[Analytics]`, `ID = 0123...`), or `None` when the line is not one of these. A part
/// whose boundary left no doubled character runs into the next part
/// (`HINT_4 = 1SDL_JOYSTICK_HINT_5 = 1`); it cannot be split reliably, so it is dropped.
pub fn split_interleaved_line(line: &str) -> Option<Vec<String>> {
    let b = line.as_bytes();
    if b.is_empty() || b"#$+*".contains(&b[0]) {
        return None;
    }
    let len = b.len();

    // (A doubled character that starts a line is an ASCII one, so the bytes compare as the
    // TypeScript's UTF-16 units do, and every index used to slice is at a character's start.)
    let doubled_at = |j: usize| j + 1 < len && b[j] == b[j + 1] && b[j].is_ascii() && starts_line(&line[j + 1..]);
    // Where the part after a boundary at `at` begins: past the doubled character, taking the
    // last pair in a run of equal characters ("BARRReplay..." is "BAR" + "R" + "Replay...").
    let part_start = |at: usize| {
        if !doubled_at(at) {
            return at;
        }
        let mut pair = at;
        while doubled_at(pair + 1) {
            pair += 1;
        }
        pair + 1
    };

    let mut parts: Vec<&str> = Vec::new();
    let mut start = part_start(0);
    let mut j = start + 1;
    while j < len {
        let head = if b.get(start) == Some(&b'[') { header(&line[start..]) } else { None };
        if let Some(head_len) = head {
            // A header part ends at its "]".
            parts.push(&line[start..start + head_len]);
            start = part_start(start + head_len);
            j = start + 1;
        } else if doubled_at(j) && line[start..j].contains(" = ") {
            // Only inside a value: "SSAA = 1" is a key, not "S" + "A = 1".
            let next = part_start(j);
            parts.push(&line[start..next - 1]);
            start = next;
            j = start + 1;
        } else {
            j += 1;
        }
    }
    if start < len {
        parts.push(&line[start..]);
    }

    if parts.len() < 2 {
        return None;
    }
    Some(
        parts
            .into_iter()
            .filter(|part| {
                if let Some(head_len) = header(part) {
                    return head_len == part.len();
                }
                key_start(part) && {
                    // (`indexOf(" = ") + 3`: a key start has one.)
                    let after = part.find(" = ").map(|at| at + 3).unwrap_or(2.min(part.len()));
                    !part[after..].contains(" = ")
                }
            })
            .map(str::to_string)
            .collect(),
    )
}

/// Saves to the same file are queued here so their read-modify-write cycles don't overlap.
fn file_queues() -> &'static Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>> {
    static QUEUES: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    QUEUES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn queue_key(file_path: &str) -> String {
    let resolved = node_path::resolve(&[file_path]);
    if cfg!(target_os = "linux") {
        resolved
    } else {
        resolved.to_lowercase()
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The Section class
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub keys_order: Vec<String>,
    pub lines: Vec<String>,
    pub values: HashMap<String, String>,
}

impl Section {
    fn new(name: &str) -> Self {
        Self { name: name.to_string(), keys_order: Vec::new(), lines: Vec::new(), values: HashMap::new() }
    }

    /// Differs from IniFile.cpp by:
    /// passes key by value rather than address
    pub fn set(&mut self, key: &str, new_value: &str) {
        let new_key = !self.values.contains_key(key);
        if new_key {
            self.keys_order.push(key.to_string());
        }
        self.values.insert(key.to_string(), new_value.to_string());
    }

    pub fn get(&self, key: &str, default_value: &str) -> String {
        match self.values.get(key) {
            Some(value) => value.clone(),
            None => default_value.to_string(),
        }
    }

    pub fn exists(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    pub fn delete(&mut self, key: &str) -> bool {
        let success = self.values.remove(key).is_some();
        if success {
            if let Some(at) = self.keys_order.iter().position(|k| k == key) {
                self.keys_order.remove(at);
            }
        }
        success
    }

    pub fn set_lines(&mut self, lines: Vec<String>) {
        self.lines = lines;
    }

    /// Differs from IniFile.cpp by:
    /// returns lines instead of passing it by reference
    pub fn get_lines(&self, remove_comments: bool) -> Vec<String> {
        let mut lines = Vec::new();
        for l in &self.lines {
            let mut line = js_trim(l);
            if remove_comments {
                match line.find('#') {
                    Some(0) => continue,
                    Some(comment_pos) => line = &line[..comment_pos],
                    None => {}
                }
            }
            if line != "\n" && !line.is_empty() {
                lines.push(line.to_string());
            }
        }
        lines
    }
}

/// The IniFile Class, contains a Section subclass
#[derive(Debug, Clone)]
pub struct IniFile {
    file_path: String,
    sections: Vec<Section>,
    /// Whether loading split interleaved lines (see `split_interleaved_line`); `save` writes them fixed.
    pub repaired: bool,
}

impl IniFile {
    fn new(file_path: &str) -> Self {
        Self { file_path: file_path.to_string(), sections: Vec::new(), repaired: false }
    }

    /// The file this was loaded from and `save` writes.
    pub fn file_path(&self) -> &str {
        &self.file_path
    }

    /// Differs from IniFile.cpp via:
    /// Instead of editing keyOut and valueOut by reference, return them
    fn parse_line(line: &str) -> Option<(String, String)> {
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let first_equals = line.find('=')?;
        let key_out = js_trim(&line[..first_equals]).to_string();
        // remove quotes at the start or end of the string but not inside
        let mut value = js_trim(&line[first_equals + 1..]);
        if let Some(rest) = value.strip_prefix('"') {
            value = rest;
        }
        if let Some(rest) = value.strip_suffix('"') {
            value = rest;
        }
        Some((key_out, value.to_string()))
    }

    /// Differs from IniFile.cpp by:
    /// returns section object, not pointer
    pub fn get_section(&self, section_name: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.name == section_name)
    }

    pub fn get_section_mut(&mut self, section_name: &str) -> Option<&mut Section> {
        self.sections.iter_mut().find(|section| section.name == section_name)
    }

    fn section_index(&mut self, section_name: &str) -> usize {
        match self.sections.iter().position(|section| section.name == section_name) {
            Some(at) => at,
            None => {
                self.sections.push(Section::new(section_name));
                self.sections.len() - 1
            }
        }
    }

    /// Differs from IniFile.cpp by:
    /// returns section object, not pointer
    pub fn get_or_create_section(&mut self, section_name: &str) -> &mut Section {
        let at = self.section_index(section_name);
        &mut self.sections[at]
    }

    pub fn delete_section(&mut self, section_name: &str) -> bool {
        match self.sections.iter().position(|section| section.name == section_name) {
            Some(at) => {
                self.sections.remove(at);
                true
            }
            None => false,
        }
    }

    pub fn has_section(&self, section_name: &str) -> bool {
        self.get_section(section_name).is_some()
    }

    pub fn set_lines(&mut self, section_name: &str, lines: Vec<String>) {
        self.get_or_create_section(section_name).set_lines(lines);
    }

    pub fn delete_key(&mut self, section_name: &str, key: &str) -> bool {
        match self.get_section_mut(section_name) {
            Some(section) => section.delete(key),
            None => false,
        }
    }

    /// Differs from IniFile.cpp by:
    /// returns keys instead of passing it by reference
    pub fn get_keys(&self, section_name: &str) -> Vec<String> {
        match self.get_section(section_name) {
            Some(section) => section.keys_order.clone(),
            None => Vec::new(),
        }
    }

    /// Differs from IniFile.cpp by:
    /// returns lines instead of passing it by reference
    pub fn get_lines(&self, section_name: &str, remove_comments: bool) -> Vec<String> {
        match self.get_section(section_name) {
            Some(section) => section.get_lines(remove_comments),
            None => Vec::new(),
        }
    }

    /// Loads `file_name`; a missing file loads as empty.
    pub async fn init(file_name: &str) -> IniFile {
        let mut ini_file = IniFile::new(file_name);
        let bytes = match tokio::fs::read(file_name).await {
            Ok(bytes) => bytes,
            Err(err) => {
                if node_error_code(&err) != "ENOENT" {
                    // (`log.error("...", err)`: the error as `String(err)` writes it.)
                    LOG.error(format!("failed to read file with error {}", crate::error::DolphinError::read_file(&err, file_name).js_string()));
                }
                return ini_file;
            }
        };
        // (Node's "utf8": bytes that are not UTF-8 read as U+FFFD.)
        ini_file.parse(&String::from_utf8_lossy(&bytes));
        ini_file
    }

    /// An `IniFile` of `text`, as `init` reads a file with that text (`file_name` is where `save`
    /// writes). Not in the TypeScript, whose `parse` is private: for callers that have the text.
    pub fn from_text(file_name: &str, text: &str) -> IniFile {
        let mut ini_file = IniFile::new(file_name);
        ini_file.parse(text);
        ini_file
    }

    /// Loads `file_name` and runs `edit` on it (which saves it), after any earlier `modify` of
    /// the same file has finished, so overlapping edits don't drop each other's changes.
    pub async fn modify<T, F, Fut>(file_name: &str, edit: F) -> T
    where
        F: FnOnce(IniFile) -> Fut,
        Fut: Future<Output = T>,
    {
        let key = queue_key(file_name);
        let queue = file_queues().lock().unwrap().entry(key.clone()).or_default().clone();
        let result = {
            // (tokio's Mutex hands itself on in the order it was asked for.)
            let _turn = queue.lock().await;
            edit(IniFile::init(file_name).await).await
        };
        let mut queues = file_queues().lock().unwrap();
        // Ours and the map's: nobody else waits.
        if Arc::strong_count(&queue) == 2 {
            queues.remove(&key);
        }
        result
    }

    fn parse(&mut self, file_text: &str) {
        // Skips the UTF-8 BOM at the start of files. Notepad likes to add this.
        let text = file_text.strip_prefix('\u{feff}').unwrap_or(file_text);

        // Keys recovered from interleaved lines, set after loading unless the file has them.
        let mut recovered: Vec<(String, String, String)> = Vec::new();
        let mut current_section: Option<usize> = None;
        for line in split_lines(text) {
            // As in IniFile.cpp. `save` ends sections of raw lines with an empty line.
            if line.is_empty() {
                continue;
            }
            if let Some(parts) = split_interleaved_line(line) {
                self.repaired = true;
                let mut section_name: Option<String> = current_section.map(|at| self.sections[at].name.clone());
                for part in &parts {
                    if part.starts_with('[') {
                        section_name = Some(part[1..part.len() - 1].to_string());
                    } else if let Some(section) = &section_name {
                        if let Some((key, value)) = IniFile::parse_line(part) {
                            recovered.push((section.clone(), key, value));
                        }
                    }
                }
                // Readers before this fix took a line starting with "[" as a section header, so the
                // lines after it are in that section.
                if line.starts_with('[') {
                    if let Some(section) = &section_name {
                        current_section = Some(self.section_index(section));
                    }
                }
                continue;
            }

            //section line
            if line.starts_with('[') {
                if let Some(endpos) = line.find(']') {
                    //we have a new section
                    let sub = &line[1..endpos];
                    current_section = Some(self.section_index(sub));
                }
            } else if let Some(at) = current_section {
                let parsed = IniFile::parse_line(line);

                // Lines starting with '$', '*' or '+' are kept verbatim.
                // Kind of a hack, but the support for raw lines inside an
                // INI is a hack anyway.
                let raw = matches!(line.as_bytes()[0], b'$' | b'+' | b'*');
                match parsed {
                    Some((key, value)) if !raw => self.sections[at].set(&key, &value),
                    _ => self.sections[at].lines.push(line.to_string()),
                }
            }
        }

        // A key the file also has as a whole line was written after the interleaved save.
        for (section, key, value) in recovered {
            let s = self.get_or_create_section(&section);
            if !s.exists(&key) {
                s.set(&key, &value);
            }
        }
        if self.repaired {
            LOG.warn(format!("repaired interleaved lines in {}", self.file_path));
        }
    }

    /// The file's text as `save` writes it (the TypeScript's `toString()`).
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for section in &self.sections {
            // originally section.name was only written if the section was non-empty,
            // but that goes against us wanting to always show the Gecko section
            text.push_str(&format!("[{}]\n", section.name));

            if section.keys_order.is_empty() {
                for line in &section.lines {
                    text.push_str(line);
                    text.push('\n');
                }
                text.push('\n');
            } else {
                for kvit in &section.keys_order {
                    let value = section.values.get(kvit).map(String::as_str).unwrap_or("undefined");
                    text.push_str(&format!("{kvit} = {value}\n"));
                }
            }
        }
        text
    }

    /// Writes the whole file to a temporary file next to it and renames that over it, so a
    /// reader never sees a half-written file and two saves can't interleave their lines.
    ///
    /// A failed file call rejects with Node's error (its text and code): the folder's `mkdir`, the
    /// temporary file's `open`, the `rename` (libuv's, which a read-only file, a folder or a file
    /// another handle has open refuses with EPERM), or the temporary file's removal after that.
    pub async fn save(&self) -> Result<(), NodeError> {
        crate::node_fs::mkdir_recursive(&node_path::dirname(&self.file_path))
            .await
            .map_err(|err| NodeError::with_code(err.code.unwrap_or(""), err.message))?;
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst) + 1;
        let temp_path = format!("{}.{}-{}.tmp", self.file_path, std::process::id(), counter);
        tokio::fs::write(&temp_path, self.to_text()).await.map_err(|err| NodeError::from_io(&err, "open", &temp_path))?;
        if let Err(err) = rename_with_retry(&temp_path, &self.file_path).await {
            // `fs.promises.rm(tempPath, { force: true })`: its own failure is thrown instead.
            ppo_common::node_fs::rm(&temp_path, ppo_common::node_fs::RmOptions { force: true, ..Default::default() }).await?;
            return Err(err);
        }
        Ok(())
    }
}

impl std::fmt::Display for IniFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_text())
    }
}

/// `text.split(/\r\n|\n|\r/)`.
fn split_lines(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\r' => {
                lines.push(&text[start..i]);
                i += if b.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
                start = i;
            }
            b'\n' => {
                lines.push(&text[start..i]);
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    lines.push(&text[start..]);
    lines
}

/// Windows refuses to replace a file another process has open (Dolphin, antivirus) for a moment.
async fn rename_with_retry(from: &str, to: &str) -> Result<(), NodeError> {
    let mut attempt: u64 = 1;
    loop {
        match ppo_common::node_fs::rename(from, to).await {
            Ok(()) => return Ok(()),
            Err(err) => {
                let code = err.code.as_str();
                if attempt >= 10 || (code != "EPERM" && code != "EACCES" && code != "EBUSY") {
                    return Err(err);
                }
                tokio::time::sleep(Duration::from_millis(20 * attempt)).await;
            }
        }
        attempt += 1;
    }
}
