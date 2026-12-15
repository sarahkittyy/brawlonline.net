//! lodash's `set` and `merge` (4.18.1), as the settings use them: `set(object, "settings.isoPath", value)`
//! puts a change into the stored object (the SettingsManager's own copy, and electron-settings' copy
//! read from the file), and `merge({}, defaults, stored)` is what `SettingsManager.get()` gives.
//! Not a file of the TypeScript. (From ppo-settings' copy, moved here in work package 25.)
//!
//! Written from `_baseSet.js`, `_castPath.js`, `_isKey.js`, `_stringToPath.js`, `_baseMerge.js`,
//! `_baseMergeDeep.js` and `_assignMergeValue.js`, for the values of [`JsValue`].

use crate::js_value::{array_index, JsObject, JsValue, OBJECT_PROTOTYPE_KEYS};

/// An array longer than this is not made by a path such as `a[4000000000]` (the original makes it, and
/// then cannot write the file).
const MAX_ARRAY_LENGTH: usize = 1 << 20;

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// At `chars[at]` (a quote): the quoted text's end, the index just past the closing quote, as
/// `(["'])((?:(?!\1)[^\\]|\\.)*?)\1` matches it. `None` when it does not close.
fn quoted_end(chars: &[char], at: usize) -> Option<usize> {
    let quote = chars[at];
    let mut i = at + 1;
    loop {
        match chars.get(i)? {
            c if *c == quote => return Some(i + 1),
            '\\' => {
                // `\\.`: a backslash and any character but a line's end.
                if chars.get(i + 1).is_none_or(|c| is_line_terminator(*c)) {
                    return None;
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
}

/// `reIsDeepProp.test(value)`: `/\.|\[(?:[^[\]]*|(["'])(?:(?!\1)[^\\]|\\.)*?\1)\]/`.
fn is_deep_prop(value: &str) -> bool {
    if value.contains('.') {
        return true;
    }
    let chars: Vec<char> = value.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c != '[' {
            continue;
        }
        let next_bracket = chars[i + 1..].iter().position(|c| matches!(c, '[' | ']')).map(|at| i + 1 + at);
        if next_bracket.is_some_and(|at| chars[at] == ']') {
            return true;
        }
        if matches!(chars.get(i + 1), Some('"' | '\'')) && quoted_end(&chars, i + 1).is_some_and(|end| chars.get(end) == Some(&']')) {
            return true;
        }
    }
    false
}

/// `reIsPlainProp.test(value)`: `/^\w*$/`.
fn is_plain_prop(value: &str) -> bool {
    value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// `value in Object(object)`.
fn key_in(object: &JsValue, key: &str) -> bool {
    match object {
        JsValue::Object(object) => object.has(key),
        JsValue::Array(items) => key == "length" || array_index(key).is_some_and(|i| (i as usize) < items.len()),
        _ => false,
    }
}

/// `isKey(value, object)` for a text.
fn is_key(value: &str, object: &JsValue) -> bool {
    is_plain_prop(value) || !is_deep_prop(value) || key_in(object, value)
}

/// `stringToPath(string)`: the property names of a path such as `a.b[0]["c d"]`.
pub fn string_to_path(string: &str) -> Vec<String> {
    let chars: Vec<char> = string.chars().collect();
    let mut result = Vec::new();
    if chars.first() == Some(&'.') {
        result.push(String::new());
    }
    let is_name = |c: char| !matches!(c, '.' | '[' | ']');
    // `(?:\.|\[\])` at `at`: where it ends.
    let dot_or_brackets = |at: usize| match (chars.get(at), chars.get(at + 1)) {
        (Some('.'), _) => Some(at + 1),
        (Some('['), Some(']')) => Some(at + 2),
        _ => None,
    };
    let mut at = 0;
    while at <= chars.len() {
        // `[^.[\]]+`
        if chars.get(at).is_some_and(|c| is_name(*c)) {
            let end = chars[at..].iter().position(|c| !is_name(*c)).map_or(chars.len(), |n| at + n);
            result.push(chars[at..end].iter().collect());
            at = end;
            continue;
        }
        if chars.get(at) == Some(&'[') {
            // `\[(-?\d+(?:\.\d+)?)\]`
            let mut i = at + 1;
            if chars.get(i) == Some(&'-') {
                i += 1;
            }
            let digits = i;
            while chars.get(i).is_some_and(char::is_ascii_digit) {
                i += 1;
            }
            if i > digits {
                let mut end = i;
                if chars.get(i) == Some(&'.') && chars.get(i + 1).is_some_and(char::is_ascii_digit) {
                    let mut j = i + 1;
                    while chars.get(j).is_some_and(char::is_ascii_digit) {
                        j += 1;
                    }
                    if chars.get(j) == Some(&']') {
                        end = j;
                    }
                }
                if chars.get(end) == Some(&']') {
                    result.push(chars[at + 1..end].iter().collect());
                    at = end + 1;
                    continue;
                }
            }
            // `\[(["'])((?:(?!\2)[^\\]|\\.)*?)\2\]`
            if matches!(chars.get(at + 1), Some('"' | '\'')) {
                if let Some(end) = quoted_end(&chars, at + 1).filter(|end| chars.get(*end) == Some(&']')) {
                    // `subString.replace(/\\(\\)?/g, "$1")`
                    let inner = &chars[at + 2..end - 1];
                    let mut text = String::new();
                    let mut i = 0;
                    while i < inner.len() {
                        if inner[i] == '\\' {
                            if inner.get(i + 1) == Some(&'\\') {
                                text.push('\\');
                                i += 1;
                            }
                        } else {
                            text.push(inner[i]);
                        }
                        i += 1;
                    }
                    result.push(text);
                    at = end + 1;
                    continue;
                }
            }
        }
        // `(?=(?:\.|\[\])(?:\.|\[\]|$))`: an empty name between two separators, or after the last.
        if dot_or_brackets(at).is_some_and(|end| end == chars.len() || dot_or_brackets(end).is_some()) {
            result.push(String::new());
        }
        at += 1;
    }
    result
}

/// `castPath(path, object)`.
pub fn cast_path(path: &str, object: &JsValue) -> Vec<String> {
    if is_key(path, object) {
        vec![path.to_owned()]
    } else {
        string_to_path(path)
    }
}

/// `isIndex(value)`: `/^(?:0|[1-9]\d*)$/` and below 2^53.
fn is_index(key: &str) -> bool {
    let bytes = key.as_bytes();
    !bytes.is_empty()
        && bytes.iter().all(u8::is_ascii_digit)
        && (bytes.len() == 1 || bytes[0] != b'0')
        && key.parse::<f64>().is_ok_and(|n| n < 9_007_199_254_740_991.0)
}

/// `array[key] = value` as far as the model has it: an element (the array grows, the gap is
/// `undefined`) or `length`. False when nothing of the model changed (a property of another name,
/// which the original sets and `JSON.stringify` never writes).
fn set_on_array(items: &mut Vec<JsValue>, key: &str, value: JsValue) -> bool {
    if let Some(index) = array_index(key).map(|i| i as usize) {
        if index >= MAX_ARRAY_LENGTH {
            return false;
        }
        if index >= items.len() {
            items.resize(index + 1, JsValue::Undefined);
        }
        items[index] = value;
        return true;
    }
    if key == "length" {
        if let JsValue::Number(n) = value {
            if n >= 0.0 && n.fract() == 0.0 && (n as usize) < MAX_ARRAY_LENGTH {
                items.resize(n as usize, JsValue::Undefined);
                return true;
            }
        }
    }
    false
}

/// `assignValue(object, key, value)`.
fn assign_value(nested: &mut JsValue, key: &str, value: JsValue) -> bool {
    match nested {
        JsValue::Object(object) => {
            if !object.get(key).is_some_and(|own| own.same_value_zero(&value)) {
                object.set(key, value);
            }
            true
        }
        JsValue::Array(items) => {
            let same = array_index(key).and_then(|i| items.get(i as usize)).is_some_and(|own| own.same_value_zero(&value));
            same || set_on_array(items, key, value)
        }
        _ => false,
    }
}

/// `set(object, path, value)`: `object` is changed in place. An object that is not one (a number, a
/// text, `null`) is left as it is.
pub fn set(object: &mut JsValue, path: &str, value: JsValue) {
    if !object.is_object() {
        return;
    }
    let path = cast_path(path, object);
    let last = path.len().saturating_sub(1);
    let mut nested = object;
    for (index, key) in path.iter().enumerate() {
        if key == "__proto__" || key == "constructor" || key == "prototype" {
            return;
        }
        if index == last {
            assign_value(nested, key, value);
            return;
        }
        let keep = match nested.get(key) {
            Some(own) => own.is_object(),
            // A member every object has (`toString`): the original goes on into that function, which
            // nothing of the stored object shows.
            None if matches!(nested, JsValue::Object(_)) && OBJECT_PROTOTYPE_KEYS.contains(&key.as_str()) => return,
            None => false,
        };
        if !keep {
            let fresh = if is_index(&path[index + 1]) { JsValue::Array(Vec::new()) } else { JsValue::Object(JsObject::new()) };
            if !assign_value(nested, key, fresh) {
                return;
            }
        }
        nested = match nested {
            JsValue::Object(object) => match object.get_mut(key) {
                Some(next) => next,
                None => return,
            },
            JsValue::Array(items) => match array_index(key).and_then(|i| items.get_mut(i as usize)) {
                Some(next) => next,
                None => return,
            },
            _ => return,
        };
        // A Date or the like: the original sets a property on it, which is never written.
        if !matches!(nested, JsValue::Object(_) | JsValue::Array(_)) {
            return;
        }
    }
}

/// `assignMergeValue(object, key, value)`.
fn assign_merge_value(object: &mut JsValue, key: &str, value: JsValue) {
    let assign = if value.is_undefined() {
        !key_in(object, key)
    } else {
        !object.get(key).is_some_and(|own| own.same_value_zero(&value))
    };
    if assign {
        match object {
            JsValue::Object(object) => object.set(key, value),
            JsValue::Array(items) => {
                set_on_array(items, key, value);
            }
            _ => {}
        }
    }
}

/// `baseMerge(object, source)`: `object` is an object or an array.
fn base_merge(object: &mut JsValue, source: &JsValue) {
    let mut each = |key: &str, src_value: &JsValue| {
        if !src_value.is_object() {
            assign_merge_value(object, key, src_value.clone());
            return;
        }
        // baseMergeDeep. (`safeGet` gives undefined for "__proto__": such a property is never taken over.)
        if key == "__proto__" {
            return;
        }
        match src_value {
            JsValue::Array(_) | JsValue::Object(_) => {
                let is_array = matches!(src_value, JsValue::Array(_));
                let reuse = match object.get(key) {
                    Some(JsValue::Array(_)) => true,
                    Some(JsValue::Object(_)) => !is_array,
                    // An object's properties are merged into a Date that is there: it stays the Date it was.
                    Some(JsValue::Date(_) | JsValue::Other(_)) if !is_array => return,
                    _ => false,
                };
                if reuse {
                    let slot = match object {
                        JsValue::Object(object) => object.get_mut(key),
                        JsValue::Array(items) => array_index(key).and_then(|i| items.get_mut(i as usize)),
                        _ => None,
                    };
                    if let Some(slot) = slot {
                        base_merge(slot, src_value);
                    }
                } else {
                    let mut fresh = if is_array { JsValue::Array(Vec::new()) } else { JsValue::Object(JsObject::new()) };
                    base_merge(&mut fresh, src_value);
                    assign_merge_value(object, key, fresh);
                }
            }
            // A Date: not merged, taken as it is.
            other => assign_merge_value(object, key, other.clone()),
        }
    };
    match source {
        JsValue::Object(source) => {
            for (key, value) in source.iter() {
                each(key, value);
            }
        }
        JsValue::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                each(&index.to_string(), value);
            }
        }
        _ => {}
    }
}

/// `merge({}, ...sources)`. A source that is not an object or an array adds nothing.
pub fn merge(sources: &[&JsValue]) -> JsValue {
    let mut object = JsValue::Object(JsObject::new());
    for source in sources {
        base_merge(&mut object, source);
    }
    object
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js_json::stringify_pretty;
    use crate::test_support::{golden, wire_text};

    #[test]
    fn a_path_is_split_as_lodash_splits_it() {
        let path = |s: &str| string_to_path(s);
        assert_eq!(path("settings.isoPath"), ["settings", "isoPath"]);
        assert_eq!(path("a[0].b"), ["a", "0", "b"]);
        assert_eq!(path(".a"), ["", "a"]);
        assert_eq!(path("a..b"), ["a", "", "b"]);
        assert_eq!(path("a."), ["a", ""]);
        assert_eq!(path("a[]"), ["a", ""]);
        assert_eq!(path("a[x]"), ["a", "x"]);
        assert_eq!(path("a[\"b.c\"]"), ["a", "b.c"]);
        assert_eq!(path("a['b\\'c\\\\d']"), ["a", "b'c\\d"]);
        assert_eq!(path("a[-1.5]"), ["a", "-1.5"]);
        assert_eq!(path(""), Vec::<String>::new());
    }

    /// lodash.json.gz (tests/golden/lodash.golden.ts): `set(object, path, value)` and
    /// `merge({}, ...sources)` of the launcher's lodash, each result in the bridge's form (key order
    /// included) and as `JSON.stringify(result, null, 2)`.
    #[test]
    fn lodash_golden() {
        let golden = golden("lodash.json.gz");
        let sets = golden["set"].as_array().unwrap();
        assert!(sets.len() > 500);
        for case in sets {
            let mut object = JsValue::from_wire(&case["object"]);
            let path = case["path"].as_str().unwrap();
            set(&mut object, path, JsValue::from_wire(&case["value"]));
            let what = format!("set({}, {path:?}, {})", case["object"], case["value"]);
            assert_eq!(serde_json::to_string(&object.to_wire()).unwrap(), wire_text(&case["result"]), "{what}");
            assert_eq!(stringify_pretty(&object, 2), case["pretty"].as_str().map(str::to_owned), "{what}");
        }
        let merges = golden["merge"].as_array().unwrap();
        assert!(merges.len() > 500);
        for case in merges {
            let sources: Vec<JsValue> = case["sources"].as_array().unwrap().iter().map(JsValue::from_wire).collect();
            let merged = merge(&sources.iter().collect::<Vec<_>>());
            let what = format!("merge({})", case["sources"]);
            assert_eq!(serde_json::to_string(&merged.to_wire()).unwrap(), wire_text(&case["result"]), "{what}");
            assert_eq!(stringify_pretty(&merged, 2), case["pretty"].as_str().map(str::to_owned), "{what}");
        }
    }
}
