//! tests/golden/protocol.json: protocol.ts over many inputs (protocol.golden.ts).
use ppo_brawlback::protocol::*;
use ppo_settings::js_json;
use ppo_settings::js_value::JsValue;
use serde_json::{json, Value};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/protocol.json")).unwrap()
}

fn attempt<T>(result: Result<T, String>, ok: impl Fn(T) -> Value) -> Value {
    match result {
        Ok(v) => json!({ "ok": ok(v) }),
        Err(e) => json!({ "error": e }),
    }
}

#[test]
fn server_events_as_the_original() {
    for case in golden()["events"].as_array().unwrap() {
        let text = case["message"].as_str().unwrap();
        let value = js_json::parse(text).unwrap();
        let got = attempt(parse_server_event(&value), |e| e.to_json());
        ppo_common::assert_json_eq!(got, case["result"], "{text}");
    }
}

#[test]
fn status_files_as_the_original() {
    for case in golden()["statusResults"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        let got = parse_dolphin_status(text, "m1").map(|s| s.to_json()).unwrap_or(Value::Null);
        ppo_common::assert_json_eq!(got, case["result"], "{text}");
    }
}

#[test]
fn game_configs_as_the_original() {
    for case in golden()["configResults"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        ppo_common::assert_json_eq!(attempt(parse_game_config(text), |c| serde_json::to_value(c).unwrap()), case["game"], "{text}");
        ppo_common::assert_json_eq!(attempt(parse_pplus_game_config(text), |c| serde_json::to_value(c).unwrap()), case["pplus"], "{text}");
    }
}

#[test]
fn game_hashes_releases_and_queue_joins_as_the_original() {
    let g = golden();
    for case in g["hashes"].as_array().unwrap() {
        let i = &case["input"];
        let discs: Vec<String> = i["knownGoodDiscs"].as_array().unwrap().iter().map(|d| d.as_str().unwrap().into()).collect();
        let got = game_hashes(i["launcher"].as_str().unwrap().as_bytes(), i["cardSha256"].as_str().unwrap(), i["discMd5"].as_str(), &discs);
        ppo_common::assert_json_eq!(serde_json::to_value(got).unwrap(), case["result"]);
    }
    for case in g["releaseResults"].as_array().unwrap() {
        let r = case["release"].as_str();
        ppo_common::assert_json_eq!(json!(disc_in_game_hash(r)), case["disc"]);
        let codes = match codes_hashing(r) {
            CodesHashing::Lf => "lf",
            CodesHashing::Windows100 => "windows-1.0.0",
        };
        ppo_common::assert_json_eq!(json!(codes), case["codes"]);
    }
    let a = SessionProposal {
        input_delay_mode: "safe".into(),
        rollback_window_override: Some(4.0),
        frame_boundary: 1.0,
        controller_type: "wiimote".into(),
        controller_tag: Some("tag".into()),
        controller_profile: Some("p".into()),
    };
    let b = SessionProposal {
        input_delay_mode: "safe".into(),
        rollback_window_override: None,
        frame_boundary: 5.0,
        controller_type: "gamecube".into(),
        controller_tag: Some("".into()),
        controller_profile: Some("".into()),
    };
    let got = [
        queue_join_request("project-plus", &GameHashes { game_hash: "a".into(), accepted_game_hashes: vec![] }, 2, &a),
        queue_join_request("brawl", &GameHashes { game_hash: "b".into(), accepted_game_hashes: vec!["c".into(), "d".into()] }, 4, &b),
    ];
    for (r, expected) in got.iter().zip(g["queueJoins"].as_array().unwrap()) {
        assert_eq!(serde_json::to_string(r).unwrap(), expected.as_str().unwrap());
    }
}

#[test]
fn launch_tickets_as_the_original() {
    let g = golden();
    let p = &g["paths"];
    let paths = TicketPaths {
        gecko_codes: p["geckoCodes"].as_str().unwrap().into(),
        card: p["card"].as_str().unwrap().into(),
        launcher: p["launcher"].as_str().unwrap().into(),
        disc: p["disc"].as_str().unwrap().into(),
        nand: p["nand"].as_str().unwrap().into(),
        status: p["status"].as_str().unwrap().into(),
        replays: p["replays"].as_str().unwrap().into(),
    };
    for (input, expected) in g["ticketInputs"].as_array().unwrap().iter().zip(g["tickets"].as_array().unwrap()) {
        let m = MatchFound(JsValue::from_wire(&input["match"]).as_object().unwrap().clone());
        let v = &input["video"];
        let video = TicketVideo {
            backend: v["backend"].as_str().unwrap().into(),
            internal_resolution: v["internalResolution"].as_f64().unwrap(),
            aspect_ratio: v["aspectRatio"].as_f64().unwrap(),
            fullscreen: v["fullscreen"].as_bool().unwrap(),
        };
        let codes: Option<Vec<u8>> = input["codes"].as_str().map(|c| c.chars().map(|ch| ch as u32 as u8).collect());
        let game = input.get("game").filter(|g| !g.is_null()).map(|g| TicketGame {
            game_id: g["gameId"].as_str().unwrap().into(),
            replay_name: g["replayName"].as_str().unwrap().into(),
            card_bytes: g["cardBytes"].as_f64(),
            card_sha256: g["cardSha256"].as_str().map(String::from),
        });
        let ticket = launch_ticket(&LaunchTicketInput {
            match_found: &m,
            paths: &paths,
            video: &video,
            gecko_codes: codes.as_deref(),
            codes_hashing: if input["hashing"] == "lf" { CodesHashing::Lf } else { CodesHashing::Windows100 },
            save_replays: input["saveReplays"].as_bool().unwrap(),
            music: input["music"].as_bool(),
            delay: input["delay"].as_f64(),
            game: game.as_ref(),
        });
        assert_eq!(serde_json::to_string(&ticket.to_json()).unwrap(), serde_json::to_string(expected).unwrap());
    }
}
