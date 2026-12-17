//! JavaScript's and Node's own behaviour that this module's results depend on, beyond what
//! `ppo_common::js` and `ppo_social::js` have. Each is checked against Node's answers recorded in
//! tests/golden/js.json: 45 `path.join`s (Windows and POSIX), 326 `Buffer.from(text, "base64")`, 12
//! `encodeURIComponent`, 9 `toString(36)`, 8 range errors of `writeUInt32LE`, 304 sorts (300 with a
//! comparator that is not consistent, on fewer than 64 items). It also has Node's
//! `fs.mkdir(path, { recursive: true })`, whose error names the folder it stopped at.
// TODO: move to ppo_common (js, node_path) once it has these: path.join, Buffer.from(text,
// "base64"), encodeURIComponent, Number.prototype.toString(36), Array.prototype.sort's order for a
// comparator that is not consistent, the texts of V8's TypeErrors.

use ppo_ipc::IpcError;
use ppo_social::js::{number, string_of};
use serde_json::Value;

/// A thrown JavaScript error: its `name` and `message`.
pub type JsError = IpcError;

/// `!!v`
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// `Number(v)` of a value JSON can carry.
pub fn to_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => number(s),
        Some(v @ Value::Array(_)) => number(&string_of(v)),
        Some(Value::Object(_)) => f64::NAN,
    }
}

/// `String(v)`, where a value that is not there is `undefined`.
pub fn string_of_maybe(v: Option<&Value>) -> String {
    v.map(string_of).unwrap_or_else(|| "undefined".into())
}

/// A number as a JSON value that both `JSON.stringify` and serde_json write the same way where
/// they can: a whole number as an integer (`3`, not `3.0`; `-0` is `0`), NaN and the infinities as
/// `null`.
pub fn number_value(n: f64) -> Value {
    if !n.is_finite() {
        return Value::Null;
    }
    if n.fract() == 0.0 && n.abs() < 9.223_372_036_854_775_807e18 {
        return Value::from(n as i64);
    }
    serde_json::Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null)
}

/// `a === b` for two values JSON can carry, each a fresh object: an array or an object equals
/// nothing.
pub fn strict_equals(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::String(a), Value::String(b)) => a == b,
        _ => false,
    }
}

/// `value[key]` as V8 reads it: of `null` it throws, of anything that has no such member it is
/// `undefined` (`None`).
pub fn member<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>, JsError> {
    match value {
        Value::Null => Err(cannot_read("null", key)),
        Value::Object(map) => Ok(map.get(key)),
        _ => Ok(None),
    }
}

/// `value[key]` where `value` may be `undefined`.
pub fn member_of<'a>(value: Option<&'a Value>, key: &str) -> Result<Option<&'a Value>, JsError> {
    match value {
        None => Err(cannot_read("undefined", key)),
        Some(value) => member(value, key),
    }
}

/// `value?.[key]`
pub fn optional_member<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    value?.as_object()?.get(key)
}

fn cannot_read(of: &str, key: &str) -> JsError {
    IpcError::named("TypeError", format!("Cannot read properties of {of} (reading '{key}')"))
}

/// `value.<method>(...)` for an array's method: the array, or what V8 throws for a value that has
/// no such method. `said` is how V8 prints the callee (`list.games.filter`).
pub fn array_for<'a>(value: Option<&'a Value>, method: &str, said: &str) -> Result<&'a [Value], JsError> {
    match value {
        None => Err(cannot_read("undefined", method)),
        Some(Value::Null) => Err(cannot_read("null", method)),
        Some(Value::Array(items)) => Ok(items),
        // A string has no `find`, `some` or `filter` either.
        Some(_) => Err(IpcError::named("TypeError", format!("{said} is not a function"))),
    }
}

/// `encodeURIComponent(s)`
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `n.toString(36)` of a whole number that is not negative (`Date.now()`).
pub fn to_string_36(n: f64) -> String {
    let mut n = n.trunc().max(0.0);
    if n == 0.0 {
        return "0".into();
    }
    let mut digits = Vec::new();
    while n >= 1.0 {
        let d = (n % 36.0) as u32;
        digits.push(char::from_digit(d, 36).expect("a digit"));
        n = (n / 36.0).floor();
    }
    digits.iter().rev().collect()
}

/// `Buffer.from(text, "base64")`: Node takes both alphabets (`+/` and `-_`), skips what is in
/// neither, stops at the first `=`, and reads a UTF-16 unit by its low byte.
pub fn buffer_from_base64(text: &str) -> Vec<u8> {
    fn unbase64(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' | b'-' => Some(62),
            b'/' | b'_' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let mut group = [0u8; 4];
    let mut n = 0;
    for unit in text.encode_utf16() {
        let c = unit as u8;
        match unbase64(c) {
            Some(v) => {
                group[n] = v;
                n += 1;
                if n == 4 {
                    out.push(group[0] << 2 | group[1] >> 4);
                    out.push(group[1] << 4 | group[2] >> 2);
                    out.push(group[2] << 6 | group[3]);
                    n = 0;
                }
            }
            None if c == b'=' => break,
            None => {}
        }
    }
    if n >= 2 {
        out.push(group[0] << 2 | group[1] >> 4);
    }
    if n == 3 {
        out.push(group[1] << 4 | group[2] >> 2);
    }
    out
}

/// `items.sort(compare)` as V8 orders them (its TimSort) for fewer than 64 items, whatever the
/// comparator answers; a comparator's NaN is 0. From 64 items on, a stable merge sort: the same
/// order as V8's whenever the comparator is consistent.
pub fn sort_by<T>(items: &mut Vec<T>, compare: impl Fn(&T, &T) -> f64) {
    let order = |a: &T, b: &T| {
        let v = compare(a, b);
        if v.is_nan() {
            0.0
        } else {
            v
        }
    };
    let len = items.len();
    if len < 2 {
        return;
    }
    if len >= 64 {
        let mut sorted: Vec<T> = Vec::with_capacity(len);
        for item in items.drain(..) {
            // After the last one that is not greater.
            let mut at = sorted.len();
            while at > 0 && order(&item, &sorted[at - 1]) < 0.0 {
                at -= 1;
            }
            sorted.insert(at, item);
        }
        *items = sorted;
        return;
    }
    // CountAndMakeRun(0, len)
    let mut run = 2;
    let descending = order(&items[1], &items[0]) < 0.0;
    for idx in 2..len {
        let v = order(&items[idx], &items[idx - 1]);
        if descending {
            if v >= 0.0 {
                break;
            }
        } else if v < 0.0 {
            break;
        }
        run += 1;
    }
    if descending {
        items[..run].reverse();
    }
    // BinaryInsertionSort(0, run, len)
    for start in run..len {
        let (mut left, mut right) = (0, start);
        while left < right {
            let mid = left + ((right - left) >> 1);
            if order(&items[start], &items[mid]) < 0.0 {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        items[left..=start].rotate_right(1);
    }
}

/// What Node says when a number does not fit where a Buffer is to hold it (`ERR_OUT_OF_RANGE`).
pub fn out_of_range_u32(received: f64) -> JsError {
    let mut text = ppo_common::js::number_to_string(received);
    // A whole number past 2 ** 32: Node puts `_` before every three characters from the end of
    // its text (`addNumericalSeparator`; so 1e+21 reads `1e_+21`).
    if received.fract() == 0.0 && received.abs() > 4_294_967_296.0 {
        let chars: Vec<char> = text.chars().collect();
        let start = usize::from(chars[0] == '-');
        let mut i = chars.len();
        let mut res = String::new();
        while i >= start + 4 {
            res = format!("_{}{res}", chars[i - 3..i].iter().collect::<String>());
            i -= 3;
        }
        text = format!("{}{res}", chars[..i].iter().collect::<String>());
    }
    IpcError::named(
        "RangeError",
        format!("The value of \"value\" is out of range. It must be >= 0 and <= 4294967295. Received {text}"),
    )
}

// ------------------------------------------------------------------ path.join

fn is_separator_win32(c: char) -> bool {
    c == '/' || c == '\\'
}

fn is_separator_posix(c: char) -> bool {
    c == '/'
}

/// Node's `normalizeString`: resolves `.` and `..` elements in a path with directory names.
fn normalize_string(path: &[char], allow_above_root: bool, separator: char, is_separator: fn(char) -> bool) -> Vec<char> {
    let mut res: Vec<char> = Vec::new();
    let mut last_segment_length: i64 = 0;
    let mut last_slash: i64 = -1;
    let mut dots: i64 = 0;
    let mut code = '\0';
    let len = path.len() as i64;
    let mut i: i64 = 0;
    while i <= len {
        if i < len {
            code = path[i as usize];
        } else if is_separator(code) {
            break;
        } else {
            code = '/';
        }
        if is_separator(code) {
            if last_slash == i - 1 || dots == 1 {
                // NOOP
            } else if dots == 2 {
                if res.len() < 2 || last_segment_length != 2 || res[res.len() - 1] != '.' || res[res.len() - 2] != '.' {
                    if res.len() > 2 {
                        match res.iter().rposition(|c| *c == separator) {
                            None => {
                                res.clear();
                                last_segment_length = 0;
                            }
                            Some(last_slash_index) => {
                                res.truncate(last_slash_index);
                                last_segment_length = match res.iter().rposition(|c| *c == separator) {
                                    Some(index) => res.len() as i64 - 1 - index as i64,
                                    None => res.len() as i64,
                                };
                            }
                        }
                        last_slash = i;
                        dots = 0;
                        i += 1;
                        continue;
                    } else if !res.is_empty() {
                        res.clear();
                        last_segment_length = 0;
                        last_slash = i;
                        dots = 0;
                        i += 1;
                        continue;
                    }
                }
                if allow_above_root {
                    if !res.is_empty() {
                        res.push(separator);
                    }
                    res.extend(['.', '.']);
                    last_segment_length = 2;
                }
            } else {
                if !res.is_empty() {
                    res.push(separator);
                }
                res.extend_from_slice(&path[(last_slash + 1) as usize..i as usize]);
                last_segment_length = i - last_slash - 1;
            }
            last_slash = i;
            dots = 0;
        } else if code == '.' && dots != -1 {
            dots += 1;
        } else {
            dots = -1;
        }
        i += 1;
    }
    res
}

fn is_windows_device_root(c: char) -> bool {
    c.is_ascii_alphabetic()
}

/// `path.win32.normalize(path)`
fn normalize_win32(text: &str) -> String {
    let path: Vec<char> = text.chars().collect();
    let len = path.len();
    if len == 0 {
        return ".".into();
    }
    let mut root_end = 0;
    let mut device: Option<String> = None;
    let mut is_absolute = false;
    let code = path[0];
    let part = |from: usize, to: usize| path[from..to].iter().collect::<String>();
    if len == 1 {
        return if code == '/' { "\\".into() } else { text.to_owned() };
    }
    if is_separator_win32(code) {
        // Possible UNC root
        is_absolute = true;
        if is_separator_win32(path[1]) {
            let mut j = 2;
            let mut last = j;
            while j < len && !is_separator_win32(path[j]) {
                j += 1;
            }
            if j < len && j != last {
                let first_part = part(last, j);
                last = j;
                while j < len && is_separator_win32(path[j]) {
                    j += 1;
                }
                if j < len && j != last {
                    last = j;
                    while j < len && !is_separator_win32(path[j]) {
                        j += 1;
                    }
                    if j == len {
                        // A UNC root only.
                        return format!("\\\\{first_part}\\{}\\", part(last, len));
                    }
                    if j != last {
                        device = Some(format!("\\\\{first_part}\\{}", part(last, j)));
                        root_end = j;
                    }
                }
            }
        } else {
            root_end = 1;
        }
    } else if is_windows_device_root(code) && path[1] == ':' {
        device = Some(part(0, 2));
        root_end = 2;
        if len > 2 && is_separator_win32(path[2]) {
            is_absolute = true;
            root_end = 3;
        }
    }
    let mut tail: String = if root_end < len {
        normalize_string(&path[root_end..], !is_absolute, '\\', is_separator_win32).into_iter().collect()
    } else {
        String::new()
    };
    if tail.is_empty() && !is_absolute {
        tail.push('.');
    }
    if !tail.is_empty() && is_separator_win32(path[len - 1]) {
        tail.push('\\');
    }
    if !is_absolute && device.is_none() && text.contains(':') {
        // A relative path must not come out as something Windows reads as another drive's
        // (Node's fix for CVE-2024-36139).
        let t: Vec<char> = tail.chars().collect();
        if t.len() >= 2 && is_windows_device_root(t[0]) && t[1] == ':' {
            return format!(".\\{tail}");
        }
        for (index, c) in path.iter().enumerate() {
            if *c == ':' && (index == len - 1 || is_separator_win32(path[index + 1])) {
                return format!(".\\{tail}");
            }
        }
    }
    match device {
        None if is_absolute => format!("\\{tail}"),
        None => tail,
        Some(device) if is_absolute => format!("{device}\\{tail}"),
        Some(device) => format!("{device}{tail}"),
    }
}

/// `path.win32.join(...parts)`
pub fn join_win32(parts: &[&str]) -> String {
    let mut joined: Option<String> = None;
    let mut first_part = "";
    for part in parts {
        if !part.is_empty() {
            match &mut joined {
                None => {
                    joined = Some((*part).to_owned());
                    first_part = part;
                }
                Some(joined) => {
                    joined.push('\\');
                    joined.push_str(part);
                }
            }
        }
    }
    let Some(mut joined) = joined else {
        return ".".into();
    };
    // The joined path must not start with two slashes (a UNC path to `normalize`), unless the
    // first part is one: exactly two slashes, then something else.
    let first: Vec<char> = first_part.chars().collect();
    let mut needs_replace = true;
    let mut slash_count = 0;
    if is_separator_win32(first[0]) {
        slash_count += 1;
        if first.len() > 1 && is_separator_win32(first[1]) {
            slash_count += 1;
            if first.len() > 2 {
                if is_separator_win32(first[2]) {
                    slash_count += 1;
                } else {
                    needs_replace = false;
                }
            }
        }
    }
    if needs_replace {
        let chars: Vec<char> = joined.chars().collect();
        while slash_count < chars.len() && is_separator_win32(chars[slash_count]) {
            slash_count += 1;
        }
        if slash_count >= 2 {
            joined = format!("\\{}", chars[slash_count..].iter().collect::<String>());
        }
    }
    normalize_win32(&joined)
}

/// `path.posix.join(...parts)`
pub fn join_posix(parts: &[&str]) -> String {
    let joined = parts.iter().filter(|p| !p.is_empty()).copied().collect::<Vec<_>>().join("/");
    if joined.is_empty() {
        return ".".into();
    }
    let path: Vec<char> = joined.chars().collect();
    let is_absolute = path[0] == '/';
    let trailing_separator = path[path.len() - 1] == '/';
    let mut out: String = normalize_string(&path, !is_absolute, '/', is_separator_posix).into_iter().collect();
    if out.is_empty() {
        if is_absolute {
            return "/".into();
        }
        return if trailing_separator { "./".into() } else { ".".into() };
    }
    if trailing_separator {
        out.push('/');
    }
    if is_absolute {
        format!("/{out}")
    } else {
        out
    }
}

/// `path.join(...parts)` on this system.
pub fn path_join(parts: &[&str]) -> String {
    if cfg!(windows) {
        join_win32(parts)
    } else {
        join_posix(parts)
    }
}

/// `fs.mkdir(path, { recursive: true })` as Node makes the folders (node_file.cc MKDirpAsync): the
/// folder itself first, then, for each one whose parent is missing, the parent; what is in the way
/// decides the error, and the error names the folder it was made at.
pub fn mkdir_recursive_sync(path: &str) -> Result<(), ppo_common::node_error::NodeError> {
    use ppo_common::node_error::{code_of, description, NodeError};
    let failed = |code: &str, at: &str| {
        let mut err = NodeError::with_code(code, format!("{code}: {}, mkdir '{at}'", description(code)));
        err.syscall = Some("mkdir".into());
        err.path = Some(at.to_owned());
        err
    };
    let mut paths = vec![path.to_owned()];
    while let Some(next) = paths.pop() {
        let mut made = std::fs::create_dir(&next).map_err(|err| code_of(&err));
        loop {
            match made {
                Ok(()) => {}
                Err(code @ ("EACCES" | "ENOSPC" | "ENOTDIR" | "EPERM")) => return Err(failed(code, &next)),
                Err("ENOENT") => {
                    let parent = match next.rfind(std::path::MAIN_SEPARATOR) {
                        Some(at) => &next[..at],
                        None => next.as_str(),
                    };
                    if parent != next {
                        let parent = parent.to_owned();
                        paths.push(next.clone());
                        paths.push(parent);
                    } else if paths.is_empty() {
                        made = Err("EEXIST");
                        continue;
                    }
                }
                // Something is there, or another error: what is there decides.
                Err(code) => {
                    let found = ppo_common::fs_stat::metadata(&next);
                    if code == "EEXIST" && !paths.is_empty() {
                        match found {
                            Ok(found) if found.is_dir() => {}
                            _ => return Err(failed("ENOTDIR", &next)),
                        }
                    } else {
                        return match found {
                            Ok(found) if found.is_dir() => Ok(()),
                            Ok(_) => Err(failed("EEXIST", &next)),
                            Err(err) => Err(failed(code_of(&err), &next)),
                        };
                    }
                }
            }
            break;
        }
    }
    Ok(())
}

pub async fn mkdir_recursive(path: &str) -> Result<(), ppo_common::node_error::NodeError> {
    let path = path.to_owned();
    let at = path.clone();
    match tokio::task::spawn_blocking(move || mkdir_recursive_sync(&path)).await {
        Ok(made) => made,
        Err(_) => Err(ppo_common::node_error::NodeError::plain(format!("mkdir '{at}' was stopped"))),
    }
}
