//! `decode_wav` of a file of 0 channels against tests/golden/wav_no_channels.json: each file decoded on a thread of
//! its own, given 3 seconds to answer, as the script gave the original's in a worker. A decode that never answers
//! keeps its thread busy until the test process ends (Rust cannot stop a thread), as the original's keeps its own.

use std::sync::mpsc;
use std::time::Duration;

use ppo_brawl_assets::wav::decode_wav;
use serde_json::{json, Value};

use crate::common::{self, i16s};

const WAIT: Duration = Duration::from_millis(3000);

fn decode_on_a_thread(bytes: Vec<u8>) -> Value {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let out = match decode_wav(&bytes) {
            Ok(w) => json!({ "ok": {
                "sampleRate": w.sample_rate,
                "channels": w.channels.iter().map(|c| i16s(c)).collect::<Vec<_>>(),
            }}),
            Err(e) => json!({ "error": e.message }),
        };
        let _ = tx.send(out);
    });
    rx.recv_timeout(WAIT).unwrap_or_else(|_| json!({ "noAnswerAfterMs": WAIT.as_millis() as u64 }))
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn a_wav_of_no_channels_decodes_as_in_the_original() {
    common::run_cases("wav_no_channels.json", |_, case| {
        let got = decode_on_a_thread(hex(case["hex"].as_str().unwrap()));
        let want = &case["out"];
        (common::canon(&got) != common::canon(want))
            .then(|| format!("gave {}, the original gave {}", common::canon(&got), common::canon(want)))
    });
}
