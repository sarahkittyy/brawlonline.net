//! The JavaScript and Node behaviour the module keeps: `JSON.parse` with a JavaScript object's key
//! order, truthiness, `fs.stat`'s numbers (a folder's size 0, as libuv says on Windows), and the file
//! calls with Node's error texts (the page and the log show them).
// TODO: these belong in ppo-common; ppo-main's node_stat.rs and ppo-brawl-assets' extract.rs carry
// the same.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use ppo_common::node_error::{description, NodeError};
use ppo_ipc::IpcError;
use serde_json::{Map, Value};

/// A key JavaScript keeps in number order ahead of the others: a whole number below 2^32 - 1, written plainly.
fn array_index(key: &str) -> Option<u32> {
    if key.is_empty() || key.len() > 10 || (key.len() > 1 && key.starts_with('0')) || !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse::<u64>().ok().filter(|&n| n < u32::MAX as u64).map(|n| n as u32)
}

/// The value with every object's keys in the order a JavaScript object has them: number-like keys first, rising,
/// then the others as they came.
pub fn js_order(v: Value) -> Value {
    match v {
        Value::Array(list) => Value::Array(list.into_iter().map(js_order).collect()),
        Value::Object(map) => {
            let mut numbered: Vec<(u32, String, Value)> = Vec::new();
            let mut named: Vec<(String, Value)> = Vec::new();
            for (k, v) in map {
                match array_index(&k) {
                    Some(n) => numbered.push((n, k, js_order(v))),
                    None => named.push((k, js_order(v))),
                }
            }
            numbered.sort_by_key(|e| e.0);
            let mut out = Map::new();
            for (_, k, v) in numbered {
                out.insert(k, v);
            }
            for (k, v) in named {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        other => other,
    }
}

/// `JSON.parse(text)`, or `None` where it throws. (serde_json refuses a number past a double's range, an
/// escaped half of a surrogate pair on its own and nesting deeper than 128, which `JSON.parse` takes.)
pub fn json_parse(text: &str) -> Option<Value> {
    serde_json::from_str::<Value>(text).ok().map(js_order)
}

/// `JSON.stringify(value)` of parsed JSON.
pub fn json_stringify(value: &Value) -> String {
    ppo_dolphin_base::js::json_stringify_value(value)
}

/// `JSON.stringify(value, null, 2)` of parsed JSON.
pub fn json_stringify_pretty(value: &Value) -> String {
    ppo_dolphin_base::js::json_stringify_value_pretty(value, 2)
}

/// A JavaScript number as JSON holds it (a whole one without a fraction).
pub fn json_number(x: f64) -> Value {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9.007_199_254_740_992e15 {
        Value::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

/// Whether a value counts as true in JavaScript (`None` is `undefined`).
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

/// `Number(value)` of a JSON value, as a comparison with a number makes it.
pub fn to_number(v: &Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => ppo_common::js::string_to_number(s),
        // A list is its text first: "" of an empty one, the one element's of a list of one.
        Value::Array(list) => to_number(&Value::String(js_join(list, ","))),
        Value::Object(_) => f64::NAN,
    }
}

/// `String(value)` of a JSON value, as `Array.prototype.join` and a template literal write an element.
pub fn to_js_string(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => ppo_common::js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(list) => js_join(list, ","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

/// `list.join(separator)`: `null` is the empty text.
pub fn js_join(list: &[Value], separator: &str) -> String {
    list.iter().map(|v| if v.is_null() { String::new() } else { to_js_string(v) }).collect::<Vec<_>>().join(separator)
}

/// The error a rejected promise of Node's `fs` carries.
pub fn node(err: NodeError) -> IpcError {
    IpcError::new(err.message)
}

/// `fs.existsSync(path)`: on Windows Node asks for the path's attributes, which a link has even when
/// what it points to is gone; elsewhere a link is followed.
pub fn exists_sync(path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    if cfg!(windows) {
        ppo_common::fs_stat::symlink_metadata(path).is_ok()
    } else {
        ppo_common::fs_stat::metadata(path).is_ok()
    }
}

/// What the module reads of `fs.Stats`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    /// `stats.size`.
    pub size: f64,
    /// `stats.mtimeMs`.
    pub mtime_ms: f64,
}

/// A time as libuv hands it to Node: whole seconds and the nanoseconds past them (on Windows a
/// multiple of 100, the file time's own step).
fn time_spec(time: SystemTime) -> (f64, f64) {
    match time.duration_since(UNIX_EPOCH) {
        Ok(since) => (since.as_secs() as f64, since.subsec_nanos() as f64),
        // Before 1970: seconds toward minus infinity, nanoseconds forward from them.
        Err(before) => {
            let before = before.duration();
            if before.subsec_nanos() == 0 {
                (-(before.as_secs() as f64), 0.0)
            } else {
                (-(before.as_secs() as f64) - 1.0, (1_000_000_000 - before.subsec_nanos()) as f64)
            }
        }
    }
}

/// `msFromTimeSpec(sec, nsec)` of Node's lib/internal/fs/utils.js: the double `stats.mtimeMs` is.
pub fn ms_from_time(time: SystemTime) -> f64 {
    let (sec, nsec) = time_spec(time);
    sec * 1000.0 + nsec / 1_000_000.0
}

/// A path as an error of Node's `fs` names it. On Windows every `fs` call is given
/// `path.toNamespacedPath(path)`, and the error's text has that without its `\\?\`: an absolute
/// path with a drive or a share is written resolved (backslashes, no `..`), any other as it came.
pub fn error_path(path: &str) -> String {
    if !cfg!(windows) || path.is_empty() {
        return path.to_string();
    }
    let resolved = ppo_common::node_path::resolve(&[path]);
    let bytes = resolved.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    let share = bytes.len() > 2 && bytes[0] == b'\\' && bytes[1] == b'\\' && bytes[2] != b'?' && bytes[2] != b'.';
    if drive || share {
        resolved
    } else {
        path.to_string()
    }
}

/// `fs.statSync(path)`, with Node's error (`ENOENT: no such file or directory, stat '...'`). On
/// Windows libuv says a folder's size is 0 (Windows itself gives some folders a size, System32 one).
pub fn stat_sync(path: &str) -> Result<Stats, NodeError> {
    let meta = ppo_common::fs_stat::metadata(path).map_err(|e| NodeError::from_io(&e, "stat", &error_path(path)))?;
    let size = if cfg!(windows) && meta.is_dir() { 0.0 } else { meta.len() as f64 };
    Ok(Stats { size, mtime_ms: meta.modified().map(ms_from_time).unwrap_or(0.0) })
}

/// `fs.promises.mkdir(dir, { recursive: true })`, with Node's error when something is in the way.
pub fn mkdir_recursive_sync(dir: &str) -> Result<(), NodeError> {
    let Err(e) = ppo_common::fs_stat::create_dir_all(dir) else {
        return Ok(());
    };
    // Node names what is in the way: the path itself when that is a file, or the file above it.
    let mut at = Path::new(dir);
    loop {
        if let Ok(meta) = ppo_common::fs_stat::metadata(at) {
            if meta.is_file() {
                let code = if at == Path::new(dir) { "EEXIST" } else { "ENOTDIR" };
                let message = format!("{code}: {}, mkdir '{}'", description(code), error_path(&at.to_string_lossy()));
                return Err(NodeError::with_code(code, message));
            }
            break;
        }
        match at.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => at = parent,
            _ => break,
        }
    }
    Err(NodeError::from_io(&e, "mkdir", &error_path(dir)))
}

/// `fs.promises.writeFile(file, data)`.
pub fn write_file_sync(file: &str, data: &[u8]) -> Result<(), NodeError> {
    std::fs::write(file, data).map_err(|e| {
        if cfg!(windows) && ppo_common::fs_stat::metadata(file).is_ok_and(|m| m.is_dir()) {
            let message = format!("EISDIR: {}, open '{}'", description("EISDIR"), error_path(file));
            return NodeError::with_code("EISDIR", message);
        }
        NodeError::from_io(&e, "open", &error_path(file))
    })
}

/// `fs.promises.readFile(file, "utf8")`, or `None` where it rejects.
pub fn read_text_sync(file: &str) -> Option<String> {
    std::fs::read(file).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// A blocking piece of work on a thread of its own, off the runtime's threads. A panic in it is the
/// rejection.
pub async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, IpcError> + Send + 'static) -> Result<T, IpcError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(err) => Err(IpcError::new(err.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[test]
    fn a_time_is_nodes_double() {
        // 2026-12-13T10:00:00.1234567Z as a Windows file time has it.
        let time = UNIX_EPOCH + Duration::new(1_797_156_000, 123_456_700);
        assert_eq!(ms_from_time(time), 1_797_156_000.0 * 1000.0 + 123_456_700.0 / 1e6);
        assert_eq!(ms_from_time(UNIX_EPOCH), 0.0);
        assert_eq!(ms_from_time(UNIX_EPOCH - Duration::new(1, 250_000_000)), -2.0 * 1000.0 + 750.0);
    }

    #[cfg(windows)]
    #[test]
    fn an_errors_path_is_the_resolved_one() {
        assert_eq!(error_path("C:/a/b/../c.iso"), "C:\\a\\c.iso");
        assert_eq!(error_path("C:\\a\\b\\"), "C:\\a\\b");
        assert_eq!(error_path("//server/share/x/"), "\\\\server\\share\\x");
        assert_eq!(error_path("\\\\?\\C:\\a/b"), "\\\\?\\C:\\a/b");
        assert_eq!(error_path(""), "");
        assert_eq!(stat_sync("C:/no such folder here/x").unwrap_err().message, "ENOENT: no such file or directory, stat 'C:\\no such folder here\\x'");
    }

    #[test]
    fn parsed_json_has_javascripts_key_order() {
        let v = json_parse(r#"{"b":1,"10":2,"9":{"z":1,"1":2},"a":3,"01":4}"#).unwrap();
        assert_eq!(json_stringify(&v), r#"{"9":{"1":2,"z":1},"10":2,"b":1,"a":3,"01":4}"#);
        assert_eq!(json_stringify(&json_parse("[1.0,1e21,0.1,-0]").unwrap()), "[1,1e+21,0.1,0]");
        assert!(json_parse("\u{feff}{}").is_none());
        assert!(json_parse("").is_none());
    }

    #[test]
    fn values_join_and_count_as_true_like_javascripts() {
        assert_eq!(js_join(&[json!("a"), json!(null), json!(1.5), json!(true), json!([1, [2]]), json!({})], ", "), "a, , 1.5, true, 1,2, [object Object]");
        assert!(!truthy(None));
        assert!(!truthy(Some(&json!(0))));
        assert!(!truthy(Some(&json!(""))));
        assert!(truthy(Some(&json!([]))));
        assert!(truthy(Some(&json!({}))));
    }
}
