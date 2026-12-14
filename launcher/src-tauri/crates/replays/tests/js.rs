//! JavaScript's and Node's own answers (tests/golden/js.golden.ts) against src/js.rs, js_date.rs and
//! node_path.rs: Date.parse and local time, path.*, JSON.parse, numbers as text, Math.round,
//! Math.hypot, Array.prototype.sort.

mod common;

use common::Diffs;
use ppo_replays::js::{self, Json};
use ppo_replays::js_date;
use ppo_replays::node_path::{Cwd, Flavor};
use serde_json::{json, Value};

fn number(text: &str) -> f64 {
    match text {
        "NaN" => f64::NAN,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        other => other.parse().unwrap(),
    }
}

fn double_of_hex(hex: &str) -> f64 {
    let bytes: Vec<u8> = (0..8).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
    f64::from_le_bytes(bytes.try_into().unwrap())
}

fn text_of(n: f64) -> String {
    if n == 0.0 && n.is_sign_negative() {
        "-0".into()
    } else {
        js::number_to_string(n)
    }
}

#[test]
fn golden_dates() {
    let golden = common::golden("js");
    let mut diffs = Diffs::default();
    for zone in golden["dates"].as_array().unwrap() {
        let name = zone["zone"].as_str().unwrap();
        let tz: chrono_tz::Tz = name.parse().unwrap();
        for case in zone["parse"].as_array().unwrap() {
            let text = case[0].as_str().unwrap();
            let ours = js::number_to_string(js_date::date_parse(text, &tz));
            diffs.check(&format!("Date.parse({text:?}) in {name}"), &json!(ours), &case[1]);
        }
        for case in zone["local"].as_array().unwrap() {
            let d: Vec<f64> = case[0].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect();
            let ours = js::number_to_string(js_date::local_date(d[0], d[1], d[2], d[3], d[4], &tz));
            diffs.check(&format!("new Date({d:?}) in {name}"), &json!(ours), &case[1]);
        }
        for case in zone["fields"].as_array().unwrap() {
            let time = number(case[0].as_str().unwrap());
            let ours = match js_date::local_fields(time, &tz) {
                Some(f) => json!([f.year, f.month, f.date, f.hours, f.minutes]),
                None => Value::Null,
            };
            diffs.check(&format!("fields of {time} in {name}"), &ours, &case[1]);
        }
    }
    for case in golden["iso"].as_array().unwrap() {
        let time = number(case[0].as_str().unwrap());
        diffs.check(&format!("toISOString of {time}"), &json!(js_date::to_iso_string(time)), &case[1]);
    }
    diffs.finish("dates");
}

#[test]
fn golden_paths() {
    let golden = common::golden("js");
    let mut diffs = Diffs::default();
    for flavor in golden["paths"].as_array().unwrap() {
        let name = flavor["flavor"].as_str().unwrap();
        let p = if name == "win32" { Flavor::Win32 } else { Flavor::Posix };
        let drives = flavor["drives"].clone();
        let cwd = Cwd {
            cwd: flavor["cwd"].as_str().unwrap().to_string(),
            of_drive: Box::new(move |device| drives[device].as_str().map(str::to_string)),
        };
        for case in flavor["one"].as_array().unwrap() {
            let x = case[0].as_str().unwrap();
            let ours = json!([x, p.normalize(x), p.is_absolute(x), p.extname(x), p.basename(x), p.resolve(&[x], &cwd)]);
            diffs.check(&format!("{name} {x:?}"), &ours, case);
        }
        for case in flavor["pairs"].as_array().unwrap() {
            let (a, b) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            diffs.check(&format!("{name} relative({a:?}, {b:?})"), &json!(p.relative(a, b, &cwd)), &case[2]);
        }
        for case in flavor["lists"].as_array().unwrap() {
            let list: Vec<&str> = case[0].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
            diffs.check(&format!("{name} join({list:?})"), &json!(p.join(&list)), &case[1]);
            diffs.check(&format!("{name} resolve({list:?})"), &json!(p.resolve(&list, &cwd)), &case[2]);
        }
    }
    diffs.finish("paths");
}

/// A parsed value as the golden script writes it: numbers as `{ n: text }`, what is 6 levels down as "[...]".
fn shallow(v: &Json, depth: usize) -> Value {
    match v {
        Json::Null => Value::Null,
        Json::Bool(b) => json!(b),
        Json::Number(n) => json!({ "n": text_of(*n) }),
        Json::String(s) => json!(s),
        Json::Array(_) if depth >= 6 => json!("[...]"),
        Json::Array(items) => Value::Array(items.iter().map(|x| shallow(x, depth + 1)).collect()),
        Json::Object(_) if depth >= 6 => json!("{...}"),
        Json::Object(fields) => {
            // (A key written twice: its last value, at its first place, as JavaScript's objects; whole
            // numbers as keys come first there, which no case here has.)
            let mut map = serde_json::Map::new();
            for (key, value) in fields {
                map.insert(key.clone(), shallow(value, depth + 1));
            }
            Value::Object(map)
        }
    }
}

#[test]
fn golden_json_numbers_and_sort() {
    let golden = common::golden("js");
    let mut diffs = Diffs::default();
    for case in golden["json"].as_array().unwrap() {
        let text = case[0].as_str().unwrap();
        let ours = match js::json_parse(text) {
            Some(value) => json!({ "value": shallow(&value, 0) }),
            None => json!({ "error": true }),
        };
        let shown: String = text.chars().take(60).collect();
        diffs.check(&format!("JSON.parse({shown:?})"), &ours, &case[1]);
    }
    for case in golden["numbers"].as_array().unwrap() {
        let n = double_of_hex(case[0].as_str().unwrap());
        diffs.check(&format!("String({n:e})"), &json!(js::number_to_string(n)), &case[1]);
        let written = js::json_stringify(&serde_json::to_value(n).unwrap());
        diffs.check(&format!("JSON.stringify({n:e})"), &json!(written), &case[2]);
    }
    for case in golden["round"].as_array().unwrap() {
        let n = double_of_hex(case[0].as_str().unwrap());
        diffs.check(&format!("Math.round({n:e})"), &json!(text_of(js::math_round(n))), &case[1]);
    }
    for case in golden["hypot"].as_array().unwrap() {
        let (x, y) = (case[0].as_f64().unwrap(), case[1].as_f64().unwrap());
        diffs.check(&format!("Math.hypot({x}, {y})"), &json!(js::number_to_string(js::math_hypot(x, y))), &case[2]);
    }
    for (i, case) in golden["sorts"].as_array().unwrap().iter().enumerate() {
        let scores: Vec<f64> = case["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap_or_else(|| number(v.as_str().unwrap())))
            .collect();
        let mut order: Vec<usize> = (0..scores.len()).collect();
        js::sort_by_number(&mut order, |a, b| scores[*b] - scores[*a]);
        // (64 items or more with a NaN among them would differ: none of those cases has one.)
        diffs.check(&format!("sort {i} ({} items)", scores.len()), &json!(order), &case["order"]);
    }
    diffs.finish("json, numbers and sort");
}
