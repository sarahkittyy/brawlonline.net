//! For this crate's tests: scratch folders and the golden files.
#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A new empty folder under the system's temporary one (`fs.mkdtemp(path.join(os.tmpdir(), prefix))`).
pub fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}{}-{}-{nanos:x}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A scratch folder that is deleted when the test ends.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(prefix: &str) -> Self {
        Self(temp_dir(prefix))
    }

    pub fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    pub fn write(&self, name: &str, bytes: &[u8]) -> String {
        let file = self.0.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, bytes).unwrap();
        file.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `tests/golden/<name>.json`, made from the TypeScript by `<name>.golden.ts` beside it.
pub fn golden(name: &str) -> serde_json::Value {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display()));
    serde_json::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", file.display()))
}

/// The launcher's own Electron, to ask Node what it does (skipped where it is not installed).
pub fn electron() -> Option<PathBuf> {
    let launcher = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..");
    let exe = launcher.join("node_modules").join("electron").join("dist").join(if cfg!(windows) {
        "electron.exe"
    } else if cfg!(target_os = "macos") {
        "Electron.app/Contents/MacOS/Electron"
    } else {
        "electron"
    });
    exe.exists().then_some(exe)
}

/// Runs `script` in the launcher's Electron as Node and returns what it printed.
pub fn node_eval(script: &str, args: &[&str]) -> Option<String> {
    let exe = electron()?;
    let output = std::process::Command::new(exe)
        .arg("-e")
        .arg(script)
        .arg("--")
        .args(args)
        .env("ELECTRON_RUN_AS_NODE", "1")
        .output()
        .expect("Electron runs as Node");
    assert!(output.status.success(), "node: {}", String::from_utf8_lossy(&output.stderr));
    Some(String::from_utf8(output.stdout).expect("UTF-8"))
}
