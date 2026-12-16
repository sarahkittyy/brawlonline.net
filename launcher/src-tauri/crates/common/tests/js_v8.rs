//! JavaScript's and Node's own answers, recorded (tests/golden/js_v8.json, the same as ppo-replays') against
//! src/js.rs, js_date.rs, js_json.rs and node_path.rs: Date.parse and local time in six zones,
//! toISOString, path.*, JSON.parse, numbers as text, Math.round, Math.hypot, Array.prototype.sort.

use ppo_common::node_path::{Cwd, Flavor};
use ppo_common::{js, js_date};
use serde_json::{json, Value};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/js_v8.json")).unwrap()
}

#[derive(Default)]
struct Diffs(Vec<String>, usize);

impl Diffs {
    fn check(&mut self, what: &str, ours: &Value, theirs: &Value) {
        self.1 += 1;
        if ours != theirs {
            self.0.push(format!("{what}: ours {ours}, JavaScript's {theirs}"));
        }
    }

    fn finish(self, name: &str) {
        assert!(self.1 > 0, "{name}: no cases");
        assert!(self.0.is_empty(), "{name}: {} of {} differ:\n{}", self.0.len(), self.1, self.0.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
    }
}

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
    let golden = golden();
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
    let golden = golden();
    let mut diffs = Diffs::default();
    for flavor in golden["paths"].as_array().unwrap() {
        let name = flavor["flavor"].as_str().unwrap();
        let p = if name == "win32" { Flavor::Win32 } else { Flavor::Posix };
        let drives = flavor["drives"].clone();
        let cwd = Cwd { cwd: flavor["cwd"].as_str().unwrap().to_string(), of_drive: Box::new(move |device| drives[device].as_str().map(str::to_string)) };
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

#[test]
fn golden_numbers_and_sort() {
    let golden = golden();
    let mut diffs = Diffs::default();
    for case in golden["numbers"].as_array().unwrap() {
        let n = double_of_hex(case[0].as_str().unwrap());
        diffs.check(&format!("String({n:e})"), &json!(js::number_to_string(n)), &case[1]);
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
        let scores: Vec<f64> = case["items"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap_or_else(|| number(v.as_str().unwrap()))).collect();
        let mut order: Vec<usize> = (0..scores.len()).collect();
        js::sort_by_number(&mut order, |a, b| scores[*b] - scores[*a]);
        diffs.check(&format!("sort {i} ({} items)", scores.len()), &json!(order), &case["order"]);
    }
    diffs.finish("numbers and sort");
}
