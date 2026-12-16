//! For this crate's tests: scratch folders.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A new empty folder under the system's temporary one (`fs.mkdtemp(path.join(os.tmpdir(), prefix))`).
pub fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let dir = std::env::temp_dir().join(format!(
        "{prefix}-{}-{}-{nanos:x}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The golden file `tests/golden/<name>` (gzipped when its name ends in ".gz"), read as JSON.
pub fn golden(name: &str) -> serde_json::Value {
    use std::io::Read;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    let mut text = String::new();
    if name.ends_with(".gz") {
        flate2::read::GzDecoder::new(&bytes[..]).read_to_string(&mut text).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    } else {
        text = String::from_utf8(bytes).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
    }
    serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
}

/// A golden file's value (in the bridge's form) as text, its numbers written as js_value writes
/// them: the file has `12345678901234567000` where serde_json writes that double as `1.2345678901234567e19`.
pub fn wire_text(value: &serde_json::Value) -> String {
    serde_json::to_string(&crate::js_value::JsValue::from_wire(value).to_wire()).unwrap()
}
