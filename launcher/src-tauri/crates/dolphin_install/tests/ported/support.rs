//! What the ported tests share: scratch folders (`fs.mkdtempSync(path.join(os.tmpdir(), ...))`).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A scratch folder that is deleted when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> TempDir {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::var_os("PPO_TEST_SCRATCH").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let dir = root.join(format!("{prefix}{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The folder as text.
    pub fn str(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }

    /// `path.join(dir, ...parts)`.
    pub fn join(&self, parts: &[&str]) -> String {
        let mut all = vec![self.str()];
        all.extend(parts.iter().map(|p| (*p).to_owned()));
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        ppo_dolphin_base::node_path::join(&refs)
    }
}

/// Also when the test fails (dropped as it unwinds). On Windows a file the test has just closed can
/// still be held for a moment (the indexer, a virus scanner), so a removal that fails is tried
/// again for up to 10 s; one that never succeeds is named on stderr.
impl Drop for TempDir {
    fn drop(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match std::fs::remove_dir_all(&self.0) {
                Ok(()) => return,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
                Err(err) if std::time::Instant::now() >= deadline => {
                    eprintln!("scratch folder {} left: {err}", self.0.display());
                    return;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
    }
}

/// `path.join(...parts)`.
pub fn join(parts: &[&str]) -> String {
    ppo_dolphin_base::node_path::join(parts)
}

/// `path.resolve(...parts)`.
pub fn resolve(parts: &[&str]) -> String {
    ppo_dolphin_base::node_path::resolve(parts)
}

/// `fs.writeFileSync(file, data)` with its folders made first.
pub fn write(file: &str, data: impl AsRef<[u8]>) {
    if let Some(parent) = Path::new(file).parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(file, data).unwrap();
}

pub fn exists(file: &str) -> bool {
    Path::new(file).exists()
}

pub fn read(file: &str) -> Vec<u8> {
    std::fs::read(file).unwrap()
}

pub fn read_text(file: &str) -> String {
    std::fs::read_to_string(file).unwrap()
}

/// `fs.readdirSync(dir).sort()`.
pub fn names(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    names
}

/// `sha256(await fs.promises.readFile(file))`.
pub fn file_hash(file: &str) -> String {
    ppo_dolphin_install::sd_card::sha256(&read(file))
}

/// `stat.mtimeMs` as the tests compare it: the modification time.
pub fn mtime(file: &str) -> std::time::SystemTime {
    std::fs::metadata(file).unwrap().modified().unwrap()
}

pub fn size(file: &str) -> u64 {
    std::fs::metadata(file).unwrap().len()
}

/// The tests' `writeOnCard`.
pub fn write_on_card(image: &str, sd_path: &str, data: &[u8]) {
    let mut vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open_with(image, true).unwrap();
    vol.write_file(sd_path, data).unwrap();
    vol.close().unwrap();
}

/// The tests' `readOnCard`.
pub fn read_on_card(image: &str, sd_path: &str) -> Option<Vec<u8>> {
    let mut fat = ppo_brawl_assets::fat32::FatImage::open(image).unwrap();
    let data = if fat.exists(sd_path).unwrap() { Some(fat.read_file(sd_path).unwrap()) } else { None };
    fat.close().unwrap();
    data
}

/// Deletes a file on a card with the writer.
pub fn delete_on_card(image: &str, sd_path: &str) {
    let mut vol = ppo_brawl_assets::fat32_writer::Fat32Volume::open_with(image, true).unwrap();
    vol.delete(sd_path).unwrap();
    vol.close().unwrap();
}

/// A log callback that keeps its lines.
#[derive(Clone, Default)]
pub struct Logs(pub std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl Logs {
    pub fn sink(&self) -> impl Fn(String) + Send + Sync + 'static {
        let lines = self.0.clone();
        move |line| lines.lock().unwrap().push(line)
    }

    pub fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}
