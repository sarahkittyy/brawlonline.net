#![allow(dead_code)]

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// A golden file of tests/golden, parsed.
pub fn golden(name: &str) -> Value {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", file.display()))
}

/// A golden number: the recording writes NaN and the infinities as strings.
pub fn number(value: &Value) -> f64 {
    match value {
        Value::String(s) if s == "NaN" => f64::NAN,
        Value::String(s) if s == "Infinity" => f64::INFINITY,
        Value::String(s) if s == "-Infinity" => f64::NEG_INFINITY,
        other => other.as_f64().unwrap_or_else(|| panic!("not a number: {other}")),
    }
}

/// An f64 from the recording's little-endian hex of its bytes.
pub fn from_bits(hex: &str) -> f64 {
    let bytes: Vec<u8> = (0..16).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    f64::from_le_bytes(bytes.try_into().unwrap())
}

pub fn strings(value: &Value) -> Vec<String> {
    value.as_array().expect("an array").iter().map(|v| v.as_str().expect("a string").to_string()).collect()
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A new empty folder (`mkdtemp`), deleted when dropped. Under the build's own temp folder.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "{prefix}{}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The folder as the launcher's code takes paths: a string.
    pub fn str(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    /// `path.join(dir, ...parts)`.
    pub fn join(&self, parts: &[&str]) -> String {
        let mut all = vec![self.str()];
        all.extend(parts.iter().map(|p| p.to_string()));
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        ppo_dolphin_base::node_path::join(&refs)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn read(file: &str) -> String {
    std::fs::read_to_string(file).unwrap_or_else(|err| panic!("{file}: {err}"))
}

pub fn write(file: &str, text: impl AsRef<[u8]>) {
    std::fs::write(file, text).unwrap_or_else(|err| panic!("{file}: {err}"))
}

pub fn exists(file: &str) -> bool {
    Path::new(file).exists()
}

/// `readdir(dir)` sorted, as the tests compare it.
pub fn list(dir: &str) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).map(|d| d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    names.sort();
    names
}

/// Lower-case hex of a SHA-256.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// `got == want` with the keys of each object in the same order: serde_json's `Map` equality ignores
/// the order, but the page and the files get the keys in the order they are written.
#[track_caller]
pub fn assert_json(got: &Value, want: &Value, what: impl std::fmt::Display) {
    if got != want || got.to_string() != want.to_string() {
        panic!("{what}:\n  got  {got}\n  want {want}");
    }
}
