//! game_data.test.ts, and the golden file of tests/golden/tools.golden.ts.

use crate::support::{assert_json, from_bits, golden, number};
use ppo_dolphin_base::game_data::{
    describe_game_data, describe_game_data_problem, disc_container, parse_game_data, parse_tool_progress, DiscPlatform,
    ToolProgress, BRAWL_NTSC_U_DISC,
};
use ppo_dolphin_base::js::number_to_string_hex;
use serde_json::json;

// DolphinTool gamedata on the redump Rev 2 disc's WBFS (scrubbed: 8088 unused blocks).
const REV2_WBFS: &str = concat!(
    r#"{"data_offset":260046848,"game_data":"e6ae2404f96cff10be1c4dda8559001c3a7dfd34","game_id":"RSBE01","h3_ok":true,"#,
    r#""platform":"wii","revision":2,"tmd_sha1":"4f952258cd18278be7f9f3fa66efed82c0342898","unused_block_errors":8088,"#,
    r#""used_block_errors":0}"#
);

// describe("game data")

#[test]
fn reads_dolphin_tool_gamedata() {
    assert_eq!(
        serde_json::to_value(parse_game_data(REV2_WBFS).unwrap()).unwrap(),
        json!({
            "gameId": "RSBE01",
            "revision": 2,
            "platform": "wii",
            "dataOffset": 0xf800000,
            "tmdSha1": "4f952258cd18278be7f9f3fa66efed82c0342898",
            "h3Ok": true,
            "usedBlockErrors": 0,
            "unusedBlockErrors": 8088,
            "gameData": "e6ae2404f96cff10be1c4dda8559001c3a7dfd34",
        })
    );
    let gc = parse_game_data(r#"{"game_data":null,"game_id":"GALE01","platform":"gamecube","revision":2}"#).unwrap();
    assert_eq!(gc.platform, DiscPlatform::Gamecube);
    assert_eq!(gc.game_data, None);
    assert_eq!(gc.data_offset, None);
    assert_eq!(gc.used_block_errors, None);
    assert!(parse_game_data("Error: Unable to open disc image").unwrap_err().message.contains("not a GameCube or Wii disc"));
    assert!(parse_game_data(r#"{"game_id":""}"#).unwrap_err().message.contains("not a GameCube or Wii disc"));
}

#[test]
fn says_why_a_disc_has_no_game_data() {
    let text = REV2_WBFS
        .replace(r#""used_block_errors":0"#, r#""used_block_errors":64"#)
        .replace(r#""game_data":"e6ae2404f96cff10be1c4dda8559001c3a7dfd34""#, r#""game_data":null"#);
    let damaged = parse_game_data(&text).unwrap();
    assert_eq!(describe_game_data_problem(&damaged), "64 blocks of the game's data fail their hash check (damaged or modified)");
    assert_eq!(
        describe_game_data(&damaged),
        "game ID RSBE01, revision 2, game partition at 0xf800000, no game data (64 blocks of the game's data fail \
         their hash check (damaged or modified)), 8088 unused blocks scrubbed"
    );
    assert_eq!(
        describe_game_data(&parse_game_data(REV2_WBFS).unwrap()),
        "game ID RSBE01, revision 2, game partition at 0xf800000, game data e6ae2404f96cff10be1c4dda8559001c3a7dfd34, \
         8088 unused blocks scrubbed"
    );
}

#[test]
fn reads_progress_lines() {
    assert_eq!(parse_tool_progress("progress 100 8511160320"), Some(ToolProgress { done: 100.0, total: 8511160320.0 }));
    assert_eq!(parse_tool_progress("Error: x"), None);
}

#[test]
fn knows_dolphins_compressed_formats_from_their_first_bytes_and_a_plain_image_from_its_game_id() {
    assert_eq!(disc_container(b"WBFS\0\0\0\0"), Some("WBFS"));
    assert_eq!(disc_container(b"RVZ\x01\0\0\0\0"), Some("RVZ"));
    assert_eq!(disc_container(b"WIA\x01\0\0\0\0"), Some("WIA"));
    assert_eq!(disc_container(b"CISO\0\0\0\0"), Some("CISO"));
    assert_eq!(disc_container(&[0x01, 0xc0, 0x0b, 0xb1, 0, 0, 0, 0]), Some("GCZ"));
    assert_eq!(disc_container(b"RSBE01\0\x02"), None);
    assert_eq!(disc_container(&[]), None);
}

#[test]
fn names_ntsc_u_brawl_rev_1_and_rev_2_as_one_disc_the_same_in_every_launcher() {
    assert!(BRAWL_NTSC_U_DISC.len() == 40 && BRAWL_NTSC_U_DISC.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    assert_eq!(BRAWL_NTSC_U_DISC, "a56ffa9437ddf80f4e4fa9c9bfddc7094d216483");
}

// The golden file.

#[test]
fn golden_game_data() {
    let g = golden("tools");
    let cases = g["gameData"].as_array().unwrap();
    assert!(cases.len() > 60);
    for case in cases {
        let text = case["text"].as_str().unwrap();
        match parse_game_data(text) {
            Ok(data) => {
                assert_json(&serde_json::to_value(&data).unwrap(), &case["out"], text);
                assert_eq!(describe_game_data(&data), case["described"].as_str().unwrap(), "{text}");
                assert_eq!(describe_game_data_problem(&data), case["problem"].as_str().unwrap(), "{text}");
            }
            Err(err) => assert_eq!(err.message, case["error"].as_str().unwrap_or("(no error)"), "{text}"),
        }
    }
    for case in g["toolProgress"].as_array().unwrap() {
        let out = parse_tool_progress(case["line"].as_str().unwrap());
        match out {
            Some(p) => {
                assert_eq!(p.done, number(&case["out"]["done"]), "{case}");
                assert_eq!(p.total, number(&case["out"]["total"]), "{case}");
            }
            None => assert!(case["out"].is_null(), "{case}"),
        }
    }
    for case in g["discContainer"].as_array().unwrap() {
        let hex = case["hex"].as_str().unwrap();
        let header: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        assert_eq!(disc_container(&header), case["out"].as_str(), "{case}");
    }
}

#[test]
fn golden_number_to_string_hex() {
    let g = golden("tools");
    let cases = g["radix"].as_array().unwrap();
    assert!(cases.len() > 200);
    for case in cases {
        let x = from_bits(case["bits"].as_str().unwrap());
        assert_eq!(number_to_string_hex(x), case["out"].as_str().unwrap(), "{x} in base 16");
    }
}
