//! tests/golden/js_sort.json.gz (js_sort.golden.js, run with the launcher's Electron as Node):
//! Array.prototype.sort with comparators that are no order, 2 to 600 items, against js_sort.rs:
//! the order left, the number of comparator calls and a hash of the pairs called, in order.

use flate2::read::GzDecoder;
use ppo_common::js_sort::array_sort;
use serde_json::Value;
use std::io::Read;

fn golden() -> Value {
    let mut text = String::new();
    GzDecoder::new(&include_bytes!("golden/js_sort.json.gz")[..]).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

struct Item {
    i: u32,
    time: f64,
    track: f64,
}

#[test]
fn golden_v8_sort_with_a_comparator_that_is_no_order() {
    let g = golden();
    let cases = g["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 599);
    let mut differ = Vec::new();
    for case in cases {
        let times = case["times"].as_array().unwrap();
        let tracks = case.get("tracks").and_then(Value::as_array);
        let mp4 = case["kind"] == "mp4";
        let mut items: Vec<Item> = times
            .iter()
            .enumerate()
            .map(|(i, t)| Item {
                i: i as u32,
                time: t.as_f64().unwrap_or(f64::NAN),
                track: tracks.map_or(0.0, |tracks| tracks[i].as_f64().unwrap()),
            })
            .collect();
        let mut calls = 0u64;
        let mut hash: u32 = 0x811c_9dc5;
        let mut mix = |x: u32| hash = (hash ^ x).wrapping_mul(0x0100_0193);
        array_sort(&mut items, |a, b| {
            calls += 1;
            mix(a.i);
            mix(b.i);
            let by_time = a.time - b.time;
            // `a.time - b.time || a.track - b.track`: NaN and 0 are falsy.
            if mp4 && (by_time == 0.0 || by_time.is_nan()) {
                a.track - b.track
            } else {
                by_time
            }
        });
        let order: Vec<u64> = items.iter().map(|x| u64::from(x.i)).collect();
        let expected: Vec<u64> = case["order"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect();
        if order != expected || calls != case["calls"].as_u64().unwrap() || u64::from(hash) != case["hash"].as_u64().unwrap() {
            differ.push(format!("{} items ({}): calls {calls} (V8 {}), order same: {}", times.len(), case["kind"], case["calls"], order == expected));
        }
    }
    assert!(differ.is_empty(), "{} of {} differ:\n{}", differ.len(), cases.len(), differ.iter().take(30).cloned().collect::<Vec<_>>().join("\n"));
}
