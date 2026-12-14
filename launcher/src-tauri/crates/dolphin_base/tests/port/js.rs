//! Golden: JavaScript's conversions (tests/golden/js.golden.ts).

use crate::support::{from_bits, golden, number};
use ppo_dolphin_base::js;

#[test]
fn golden_number_to_string() {
    let g = golden("js");
    let cases = g["numberToString"].as_array().unwrap();
    assert!(cases.len() > 300);
    for case in cases {
        let x = from_bits(case["bits"].as_str().unwrap());
        assert_eq!(js::number_to_string(x), case["out"].as_str().unwrap(), "String({x:e})");
        // JSON.stringify(x): a JsNumber's text, also inside a value and through serde_json::Value.
        let json = case["json"].as_str().unwrap();
        assert_eq!(serde_json::to_string(&js::JsNumber(x)).unwrap(), json, "JSON.stringify({x:e})");
        assert_eq!(serde_json::to_string(&vec![js::JsNumber(x)]).unwrap(), format!("[{json}]"));
        let value = serde_json::to_value(js::JsNumber(x)).unwrap();
        if x.is_finite() {
            assert_eq!(value.as_f64().unwrap().to_bits(), if x == 0.0 { 0 } else { x.to_bits() }, "{x:e} as a Value");
        } else {
            assert!(value.is_null());
        }
    }
}

#[test]
fn golden_string_to_number() {
    let g = golden("js");
    for case in g["stringToNumber"].as_array().unwrap() {
        let s = case["s"].as_str().unwrap();
        let want = from_bits(case["bits"].as_str().unwrap());
        let got = js::string_to_number(s);
        assert!(got.to_bits() == want.to_bits() || (got.is_nan() && want.is_nan()), "Number({s:?}): {got} not {want}");
    }
}

#[test]
fn golden_date_parse() {
    use chrono::TimeZone;
    let g = golden("js");
    let mut wrong = Vec::new();
    for case in g["dateParse"].as_array().unwrap() {
        let s = case["s"].as_str().unwrap();
        let want = number(&case["out"]);
        let mut got = js::date_parse(s);
        if s == "2026-1-1" {
            // V8's older parser reads it (as local time); this port does not (PORT_NOTES.md).
            assert!(got.is_nan());
            continue;
        }
        if case["local"].as_bool().unwrap() && got.is_finite() {
            // A local time: compared as its wall time (the golden file's PC had its own time zone).
            let instant = chrono::Utc.timestamp_millis_opt(got as i64).unwrap();
            let offset = instant.with_timezone(&chrono::Local).offset().local_minus_utc();
            got += offset as f64 * 1000.0;
        }
        if !(got == want || (got.is_nan() && want.is_nan())) {
            wrong.push(format!("Date.parse({s:?}): {got} not {want}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn golden_to_iso_string_trim_and_round() {
    let g = golden("js");
    for case in g["toISOString"].as_array().unwrap() {
        assert_eq!(js::to_iso_string(case["t"].as_i64().unwrap()), case["out"].as_str().unwrap());
    }
    for case in g["trim"].as_array().unwrap() {
        let s = case["s"].as_str().unwrap();
        assert_eq!(js::js_trim(s), case["out"].as_str().unwrap(), "{s:?}.trim()");
    }
    for case in g["round"].as_array().unwrap() {
        let x = from_bits(case["bits"].as_str().unwrap());
        assert_eq!(js::math_round(x), number(&case["out"]), "Math.round({x})");
    }
}
