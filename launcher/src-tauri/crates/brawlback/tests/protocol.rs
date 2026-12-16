//! What Brawlback's server and its Dolphin expect (protocol.rs), case by case.
use ppo_brawlback::protocol::*;
use ppo_settings::js_value::JsValue;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

// A ticket Brawlback's own client v1.0.0 wrote for this match (its headless
// `--build-brawlback-ticket-from-launch-request`), with the project-plus codes.ini its Windows zip ships:
// its session_fingerprint is what ours must be, or its Dolphin refuses ours as a peer.
const CODES: &str = "[Gecko]\r\n$[Brawlback] Preserve Tags In Replays\r\n0404B140 38A00000\r\n";
const CLIENT_FINGERPRINT: &str = "65ff80861f37a1dde01784d57db9e2e7fecc252713a2f79676febe009a707da2";

fn match_json() -> Value {
    json!({
        "type": "match_found",
        "contract_version": 1,
        "match_id": "match-local-1",
        "player_id": "player-one",
        "seat": 1,
        "players": [
            { "player_id": "player-one", "display_name": "Player One", "seat": 1, "controller_type": "gamecube", "controller_tag": "", "controller_profile": "" },
            { "player_id": "player-two", "display_name": "Player Two", "seat": 2, "controller_type": "gamecube", "controller_tag": "", "controller_profile": "" },
        ],
        "rendezvous_addr": "127.0.0.1:47800",
        "rendezvous_token": "tok-one",
        "expires_at": "2026-12-03T00:00:00Z",
        "test_solo": false,
        "game": "project-plus",
        "input_delay_mode": "safe",
        "frame_boundary": 1,
    })
}

/// `{ ...match, ...changes }`.
fn with(changes: Value) -> Value {
    let mut m = match_json();
    for (k, v) in changes.as_object().unwrap() {
        m[k] = v.clone();
    }
    m
}

fn js(v: &Value) -> JsValue {
    JsValue::from_wire(v)
}

fn found(v: &Value) -> MatchFound {
    MatchFound(js(v).as_object().unwrap().clone())
}

fn paths() -> TicketPaths {
    TicketPaths {
        gecko_codes: r"C:\bb\client\GameConfigs\project-plus\codes.ini".into(),
        card: r"C:\bb\sd.raw".into(),
        launcher: r"C:\bb\client\Dolphin\User\Launcher\Project+ Netplay Launcher.dol".into(),
        disc: r"D:\brawl.iso".into(),
        nand: r"C:\bb\nand".into(),
        status: r"C:\bb\tickets\m.status.json".into(),
        replays: r"C:\bb\replays".into(),
    }
}

fn video() -> TicketVideo {
    TicketVideo { backend: "D3D".into(), internal_resolution: 1.0, aspect_ratio: 5.0, fullscreen: false }
}

fn ticket_with(m: &MatchFound, codes: &[u8], hashing: CodesHashing, music: Option<bool>, delay: Option<f64>) -> LaunchTicket {
    let (p, v) = (paths(), video());
    launch_ticket(&LaunchTicketInput {
        match_found: m,
        paths: &p,
        video: &v,
        gecko_codes: Some(codes),
        codes_hashing: hashing,
        save_replays: true,
        music,
        delay,
        game: None,
    })
}

fn ticket() -> LaunchTicket {
    ticket_with(&found(&match_json()), CODES.as_bytes(), CodesHashing::Windows100, None, None)
}

// ---- the launch ticket ----

#[test]
fn has_the_session_fingerprint_brawlback_s_own_client_computes() {
    assert_eq!(ticket().session_fingerprint(), CLIENT_FINGERPRINT);
}

#[test]
fn turns_their_dolphin_s_music_off_for_this_player_only_when_the_launcher_s_music_is_off() {
    let m = found(&match_json());
    let on = ticket_with(&m, CODES.as_bytes(), CodesHashing::Windows100, None, None);
    let off = ticket_with(&m, CODES.as_bytes(), CodesHashing::Windows100, Some(false), None);
    assert_eq!(on.to_json()["disable_project_plus_music"], false);
    assert_eq!(off.to_json()["disable_project_plus_music"], true);
    // A player's own: a peer with the other Music setting still plays with them.
    assert_eq!(off.session_fingerprint(), CLIENT_FINGERPRINT);
}

#[test]
fn carries_the_player_s_own_delay_outside_the_fingerprint_and_none_while_their_dolphin_picks_it() {
    let m = found(&match_json());
    let of = |delay: Option<f64>| ticket_with(&m, CODES.as_bytes(), CodesHashing::Windows100, None, delay);
    assert_eq!(of(Some(4.0)).to_json()["input_delay_override"], 4);
    assert_eq!(of(Some(0.0)).to_json()["input_delay_override"], 0);
    assert!(of(None).get("input_delay_override").is_none());
    // A player's own (lib.rs session_fingerprint_excludes_local_settings): a peer with another delay still plays.
    assert_eq!(of(Some(4.0)).session_fingerprint(), CLIENT_FINGERPRINT);
}

#[test]
fn carries_the_match_the_files_and_no_fields_of_its_own() {
    let t = ticket().to_json();
    let p = paths();
    let expected = json!({
        "schema_version": 1, "mode": "netplay", "match_id": "match-local-1", "player_id": "player-one", "seat": 1,
        "rendezvous_addr": "127.0.0.1:47800", "rendezvous_token": "tok-one", "game": "project-plus",
        "game_id": "ID-Project+ Netplay Launcher", "game_revision": 0, "game_platform": 2, "frame_boundary": 1,
        "sd_card_path": p.card, "game_path": p.launcher, "base_disc_path": p.disc, "wii_nand_path": p.nand,
        "gamecube_memory_card_path": "", "status_path": p.status, "replay_game_name": "Project+",
    });
    for (k, v) in expected.as_object().unwrap() {
        ppo_common::assert_json_eq!(&t[k], v, "{k}");
    }
    // Brawlback's Dolphin refuses a ticket with a field it does not know.
    assert!(t.get("rollback_window_override").is_none());
    let with_override = found(&with(json!({ "rollback_window_override": 5 })));
    let t2 = ticket_with(&with_override, CODES.as_bytes(), CodesHashing::Windows100, None, None);
    assert!(t2.get("rollback_window_override").is_some());
}

#[test]
fn changes_its_fingerprint_with_anything_the_players_must_share_and_with_nothing_else() {
    let m = found(&match_json());
    let players = m.players();
    let safe = JsValue::String("safe".into());
    let base = || FingerprintInput {
        game: "project-plus",
        game_id: "ID-Project+ Netplay Launcher",
        game_revision: 0.0,
        game_platform: 2.0,
        players: &players,
        input_delay_mode: &safe,
        rollback_window_override: None,
        frame_boundary: 1.0,
        gecko_codes: Some(CODES.as_bytes()),
        codes_hashing: CodesHashing::Windows100,
        card_bytes: Some(BRAWLBACK_PPLUS_CARD.bytes as f64),
        card_sha256: Some(BRAWLBACK_PPLUS_CARD.sha256),
    };
    assert_eq!(session_fingerprint(&base()), CLIENT_FINGERPRINT);
    let normal = JsValue::String("normal".into());
    let swapped = vec![players[1].clone(), players[0].clone()];
    let others = [
        FingerprintInput { frame_boundary: 5.0, ..base() },
        FingerprintInput { input_delay_mode: &normal, ..base() },
        FingerprintInput { rollback_window_override: Some(5.0), ..base() },
        FingerprintInput { gecko_codes: Some(b"[Gecko]\r\n"), ..base() },
        FingerprintInput { players: &swapped, ..base() },
    ];
    for other in &others {
        assert_ne!(session_fingerprint(other), CLIENT_FINGERPRINT);
    }
    // Both players' tickets differ in seat, token and paths, and still agree.
    let second = found(&with(json!({ "player_id": "player-two", "seat": 2, "rendezvous_token": "tok-two" })));
    let p = TicketPaths { card: r"E:\other\sd.raw".into(), nand: r"E:\other\nand".into(), ..paths() };
    let v = TicketVideo { backend: "Vulkan".into(), fullscreen: true, ..video() };
    let t = launch_ticket(&LaunchTicketInput {
        match_found: &second,
        paths: &p,
        video: &v,
        gecko_codes: Some(CODES.as_bytes()),
        codes_hashing: CodesHashing::Windows100,
        save_replays: false,
        music: None,
        delay: None,
        game: None,
    });
    assert_eq!(t.session_fingerprint(), CLIENT_FINGERPRINT);
}

// ---- the Gecko codes in the fingerprint (bug #435) ----

// Brawlback v1.0.0's Linux zip has the same codes.ini with LF line ends.
fn linux_codes() -> String {
    CODES.replace("\r\n", "\n")
}
const OTHER_CODES: &str = "[Gecko]\n$Other\n04000000 60000000\n";
fn codes_ticket(codes: &str, hashing: CodesHashing) -> String {
    ticket_with(&found(&match_json()), codes.as_bytes(), hashing, None, None).session_fingerprint()
}

#[test]
fn are_hashed_as_v1_0_0_s_windows_zip_has_them_on_every_system_with_that_release() {
    assert_eq!(codes_hashing(Some("v1.0.0")), CodesHashing::Windows100);
    assert_eq!(codes_ticket(&linux_codes(), CodesHashing::Windows100), CLIENT_FINGERPRINT);
    // A file v1.0.0 ships with the same line ends everywhere (vBrawl's) is hashed as it lies.
    assert_eq!(codes_ticket(OTHER_CODES, CodesHashing::Windows100), codes_ticket(OTHER_CODES, CodesHashing::Lf));
}

#[test]
fn are_hashed_with_every_crlf_as_lf_by_later_releases_as_their_client_does() {
    assert_eq!(codes_hashing(Some("v1.0.1")), CodesHashing::Lf);
    assert_eq!(codes_hashing(Some("v1.1.0")), CodesHashing::Lf);
    assert_eq!(codes_hashing(None), CodesHashing::Lf);
    let lf = codes_ticket(&linux_codes(), CodesHashing::Lf);
    assert_eq!(codes_ticket(CODES, CodesHashing::Lf), lf);
    assert_ne!(lf, CLIENT_FINGERPRINT);
    assert_ne!(codes_ticket(&linux_codes().replace("38A00000", "38A00001"), CodesHashing::Lf), lf);
}

// ---- the game hash ----

fn sha256(parts: &[&[u8]]) -> Vec<u8> {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().to_vec()
}

#[test]
fn is_the_launcher_salted_with_its_sd_card_then_the_disc_brawlback_s_lib_rs_game_hash_tests() {
    let launcher = b"launcher code";
    let card_sha256 = hex::encode(sha256(&[b"first sd"]));
    let disc = "00112233445566778899aabbccddeeff";
    let other = "ffeeddccbbaa99887766554433221100";
    let launcher_only = sha256(&[&sha256(&[b"first sd"]), launcher]);
    let hashes = game_hashes(launcher, &card_sha256, Some(disc), &[other.into(), disc.into()]);
    assert_eq!(hashes.game_hash, hex::encode(sha256(&[&launcher_only, &hex::decode(disc).unwrap()])));
    assert_eq!(
        hashes.accepted_game_hashes,
        vec![hex::encode(sha256(&[&launcher_only, &hex::decode(other).unwrap()])), hashes.game_hash.clone()]
    );
}

#[test]
fn is_the_launcher_and_its_sd_card_alone_since_v1_0_1_any_disc_lib_rs_any_validated_brawl_iso_matches() {
    let launcher = b"launcher code";
    let card_sha256 = hex::encode(sha256(&[b"first sd"]));
    let launcher_only = sha256(&[&sha256(&[b"first sd"]), launcher]);
    assert_eq!(
        game_hashes(launcher, &card_sha256, None, &["00".repeat(16)]),
        GameHashes { game_hash: hex::encode(sha256(&[&launcher_only])), accepted_game_hashes: vec![] }
    );
    assert!(disc_in_game_hash(Some("v1.0.0")));
    assert!(!disc_in_game_hash(Some("v1.0.1")));
    assert!(!disc_in_game_hash(Some("v1.1.0")));
    assert!(!disc_in_game_hash(None));
}

#[test]
fn goes_into_queue_join_as_brawlback_s_client_sends_it() {
    let hashes = GameHashes { game_hash: "ab".repeat(32), accepted_game_hashes: vec!["cd".repeat(32)] };
    let proposal = SessionProposal {
        input_delay_mode: "safe".into(),
        rollback_window_override: None,
        frame_boundary: 1.0,
        controller_type: "gamecube".into(),
        controller_tag: None,
        controller_profile: None,
    };
    let request = queue_join_request("project-plus", &hashes, 2, &proposal);
    assert_eq!(
        serde_json::to_string(&request).unwrap(),
        serde_json::to_string(&json!({
            "action": "queue_join",
            "game": "project-plus",
            "game_hash": "ab".repeat(32),
            "accepted_game_hashes": ["cd".repeat(32)],
            "mode": "unranked",
            "players": 2,
            "input_delay_mode": "safe",
            "frame_boundary": 1,
            "controller_type": "gamecube",
        }))
        .unwrap()
    );
}

// ---- the server's messages ----

fn event(v: Value) -> Result<Value, String> {
    parse_server_event(&js(&v)).map(|e| e.to_json())
}

#[test]
fn takes_a_valid_match_found() {
    ppo_common::assert_json_eq!(event(match_json()).unwrap(), match_json());
}

#[test]
fn refuses_a_match_found_that_brawlback_s_client_would_refuse() {
    let m = match_json();
    let p0 = m["players"][0].clone();
    let mut p1_seat = m["players"][1].clone();
    p1_seat["seat"] = json!(1);
    let mut p1_kb = m["players"][1].clone();
    p1_kb["controller_type"] = json!("keyboard");
    let broken = [
        with(json!({ "contract_version": 2 })),
        with(json!({ "seat": 3 })),
        with(json!({ "rendezvous_token": "" })),
        with(json!({ "frame_boundary": 9 })),
        with(json!({ "players": [p0.clone()] })),
        with(json!({ "players": [p0.clone(), p1_seat] })),
        with(json!({ "players": [p0, p1_kb] })),
        with(json!({ "player_id": "someone-else" })),
        with(json!({ "test_solo": true })),
    ];
    for value in broken {
        assert!(event(value).unwrap_err().contains("invalid match_found"));
    }
}

#[test]
fn reads_the_events_the_launcher_acts_on_and_names_the_rest() {
    ppo_common::assert_json_eq!(
        event(json!({ "type": "hello", "user": { "id": "u1", "username": "sara", "display_name": "Sara" }, "online_count": 12, "users": [], "history": [] })).unwrap(),
        json!({ "type": "hello", "user": { "id": "u1", "username": "sara", "display_name": "Sara" }, "online_count": 12 })
    );
    ppo_common::assert_json_eq!(event(json!({ "type": "queue", "state": "checking" })).unwrap(), json!({ "type": "queue", "state": "checking" }));
    ppo_common::assert_json_eq!(event(json!({ "type": "chat", "body": "hi" })).unwrap(), json!({ "type": "other", "name": "chat" }));
    assert!(event(json!({ "type": "queue", "state": "matched" })).is_err());
    assert!(event(json!({ "type": "match_probe", "candidate_id": "c" })).unwrap_err().contains("invalid match_probe"));
    assert!(event(json!("hello")).is_err());
}

// ---- Dolphin's status file ----

#[test]
fn is_read_only_when_it_is_this_match_s_and_well_formed() {
    let status = json!({ "schemaVersion": 1, "matchId": "m1", "sequence": 3, "state": "started", "reason": "", "processId": 4242 });
    ppo_common::assert_json_eq!(parse_dolphin_status(&status.to_string(), "m1").unwrap().to_json(), status);
    assert!(parse_dolphin_status(&status.to_string(), "m2").is_none());
    let mut dancing = status.clone();
    dancing["state"] = json!("dancing");
    assert!(parse_dolphin_status(&dancing.to_string(), "m1").is_none());
    assert!(parse_dolphin_status(r#"{"schemaVersion":1,"matchId":"m1","seq"#, "m1").is_none());
    let mut failed = status.clone();
    failed["state"] = json!("failed");
    failed["reason"] = json!("Timed out");
    failed["errorCode"] = json!("managed_session_failed");
    let parsed = parse_dolphin_status(&failed.to_string(), "m1").unwrap();
    assert!(parsed.state_is("failed"));
    assert_eq!(parsed.reason, "Timed out");
    assert_eq!(parsed.error_code.as_deref(), Some("managed_session_failed"));
}

// ---- Brawlback's Project+ game config ----

fn pplus_config() -> Value {
    json!({
        "schema_version": 2,
        "type": "brawl_mod",
        "name": "Project+",
        "key": "project-plus",
        "game_id": "ID-Project+ Netplay Launcher",
        "revision": 0,
        "frame_boundary": "vi_begin_field",
        "gecko_codes": "codes.ini",
        "known_good_hashes": ["d18726e6dfdc8bdbdad540b561051087", "52ce7160ced2505ad5e397477d0ea4fe", "not a hash"],
    })
}

#[test]
fn gives_the_frame_boundary_s_number_the_discs_and_the_codes_file() {
    assert_eq!(
        parse_pplus_game_config(&pplus_config().to_string()).unwrap(),
        PPlusGameConfig {
            frame_boundary: 1,
            known_good_discs: vec!["d18726e6dfdc8bdbdad540b561051087".into(), "52ce7160ced2505ad5e397477d0ea4fe".into()],
            gecko_codes: "codes.ini".into(),
        }
    );
    let mut without = pplus_config();
    without.as_object_mut().unwrap().shift_remove("frame_boundary");
    assert_eq!(parse_pplus_game_config(&without.to_string()).unwrap().frame_boundary, 5);
}

#[test]
fn is_refused_when_it_is_another_game_s_or_names_a_boundary_this_launcher_does_not_know() {
    let mut other = pplus_config();
    other["key"] = json!("brawl");
    assert!(parse_pplus_game_config(&other.to_string()).is_err());
    let mut mid = pplus_config();
    mid["frame_boundary"] = json!("vi_mid_field");
    assert!(parse_pplus_game_config(&mid.to_string()).unwrap_err().contains("frame boundary"));
}

// ---- vanilla Brawl, Brawlback's other bundled game ----

// GameConfigs/vbrawl of Brawlback's release v1.0.0, and the fingerprint its own client put in a
// ticket for the match at the top of this file with `game: "brawl"`.
const VBRAWL_CODES: &str = "[Gecko]\n$[vBrawl] Disable Challenger Approaches [ds22]\n046F5D58 930F0008\n\n$[Brawlback] Preserve Tags In Replays\n0404B140 38A00000\n";
const VBRAWL_CLIENT_FINGERPRINT: &str = "a7321aec6f8581878ecb0dde3223cb8efe58997b995c2369d7075a8d2de7a857";
fn vbrawl_config() -> Value {
    json!({
        "schema_version": 2,
        "type": "brawl_mod",
        "name": "Super Smash Bros. Brawl",
        "key": "brawl",
        "game_id": "ID-vBrawl Netplay Launcher",
        "revision": 0,
        "launcher": { "bundled": "vBrawl Netplay Launcher.dol" },
        "offline_launcher": { "bundled": "vBrawl Offline Launcher.dol" },
        "base_disc": ["RSBE01", "RSBP01", "RSBJ01", "RSBK01"],
        "frame_boundary": "vi_begin_field",
        "sd_card": "vBrawl_V4.raw",
        "gecko_codes": "codes.ini",
        "save": { "type": "wii_nand", "path": "nand" },
        "controller_tags": true,
        "known_good_hashes": ["d18726e6dfdc8bdbdad540b561051087"],
        "replay_folder": "Brawl",
    })
}

#[test]
fn is_read_from_its_game_config_a_launcher_an_sd_card_and_a_nand_folder_of_its_own() {
    ppo_common::assert_json_eq!(
        serde_json::to_value(parse_game_config(&vbrawl_config().to_string()).unwrap()).unwrap(),
        json!({
            "key": "brawl",
            "name": "Super Smash Bros. Brawl",
            "gameId": "ID-vBrawl Netplay Launcher",
            "frameBoundary": 1,
            "launcher": "vBrawl Netplay Launcher.dol",
            "baseDiscs": ["RSBE01", "RSBP01", "RSBJ01", "RSBK01"],
            "card": { "kind": "file", "file": "vBrawl_V4.raw" },
            "geckoCodes": "codes.ini",
            "nand": "nand",
            "knownGoodDiscs": ["d18726e6dfdc8bdbdad540b561051087"],
            "replayFolder": "Brawl",
            "controllerTags": true,
        })
    );
}

#[test]
fn gets_the_session_fingerprint_brawlback_s_own_client_computes_the_card_s_size_not_an_exact_image() {
    let m = found(&with(json!({ "game": "brawl" })));
    let (p, v) = (paths(), video());
    let game = TicketGame {
        game_id: "ID-vBrawl Netplay Launcher".into(),
        replay_name: "Brawl".into(),
        card_bytes: Some(702545920.0),
        card_sha256: None,
    };
    let t = launch_ticket(&LaunchTicketInput {
        match_found: &m,
        paths: &p,
        video: &v,
        gecko_codes: Some(VBRAWL_CODES.as_bytes()),
        codes_hashing: CodesHashing::Windows100,
        save_replays: true,
        music: None,
        delay: None,
        game: Some(&game),
    });
    assert_eq!(t.session_fingerprint(), VBRAWL_CLIENT_FINGERPRINT);
    let j = t.to_json();
    assert_eq!((j["game"].clone(), j["game_id"].clone(), j["replay_game_name"].clone()), (json!("brawl"), json!("ID-vBrawl Netplay Launcher"), json!("Brawl")));
}

#[test]
fn reads_project_plus_s_config_the_same_way_and_refuses_what_the_launcher_can_t_start() {
    let pplus = parse_game_config(
        &json!({
            "type": "brawl_mod",
            "name": "Project+",
            "key": "project-plus",
            "game_id": "ID-Project+ Netplay Launcher",
            "launcher": { "bundled": "Project+ Netplay Launcher.dol" },
            "base_disc": ["RSBE01"],
            "frame_boundary": "vi_begin_field",
            "sd_card": { "user_file": "project_plus_sd" },
            "gecko_codes": "codes.ini",
            "replay_folder": "Project+",
        })
        .to_string(),
    )
    .unwrap();
    assert_eq!((pplus.key.as_str(), pplus.card.clone(), pplus.nand.clone(), pplus.replay_folder.as_str()), ("project-plus", Some(GameCard::Pplus), None, "Project+"));
    let v = |changes: Value| {
        let mut c = vbrawl_config();
        for (k, val) in changes.as_object().unwrap() {
            c[k] = val.clone();
        }
        c
    };
    let refused = [
        // A plain disc's config.
        json!({ "type": "game", "name": "Naruto", "game_id": "RNEPDA", "revision": 0, "frame_boundary": "vi_end_field" }),
        // A launcher of the player's own, files outside the config's folder, another kind of save.
        v(json!({ "launcher": { "path": r"C:\mods\launcher.dol" } })),
        v(json!({ "launcher": { "bundled": r"..\..\evil.dol" } })),
        v(json!({ "sd_card": "../../other.raw" })),
        v(json!({ "sd_card": r"C:\other.raw" })),
        v(json!({ "gecko_codes": "/etc/passwd" })),
        v(json!({ "save": { "type": "wii_data_bin", "path": "save.bin" } })),
        v(json!({ "game_id": "ID-Something Else" })),
        v(json!({ "frame_boundary": "vi_mid_field" })),
    ];
    for config in refused {
        assert!(parse_game_config(&config.to_string()).is_err());
    }
}

// ---- Brawlback's rooms, as its server lists them ----

#[test]
fn are_read_with_their_game_their_size_and_whether_they_ask_for_a_password() {
    let lobby = json!({
        "id": "l1", "name": "friendlies", "game": "project-plus", "game_name": "Project+", "players": 1, "max_players": 4,
        "password_protected": true, "members": [{ "id": "u1", "username": "host", "display_name": "Host" }],
    });
    ppo_common::assert_json_eq!(
        event(json!({ "type": "game_lobby_list", "query": "", "lobbies": [lobby.clone(), { "name": "no id" }, null] })).unwrap(),
        json!({ "type": "game_lobby_list", "lobbies": [{ "id": "l1", "name": "friendlies", "game": "project-plus", "gameName": "Project+", "players": 1, "maxPlayers": 4, "locked": true }] })
    );
    ppo_common::assert_json_eq!(event(json!({ "type": "game_lobby_list", "lobbies": null })).unwrap(), json!({ "type": "game_lobby_list", "lobbies": [] }));
    let snapshot = event(json!({
        "type": "game_lobby_snapshot", "lobby": lobby.clone(), "host_id": "u1",
        "members": [{ "id": "u1", "username": "host", "display_name": "Host" }, { "id": "u2", "username": "me" }],
    }))
    .unwrap();
    assert_eq!(snapshot["type"], "game_lobby_snapshot");
    assert_eq!(snapshot["hostId"], "u1");
    ppo_common::assert_json_eq!((snapshot["members"][0]["id"].clone(), snapshot["members"][0]["display_name"].clone()), (json!("u1"), json!("Host")));
    ppo_common::assert_json_eq!((snapshot["members"][1]["id"].clone(), snapshot["members"][1]["display_name"].clone()), (json!("u2"), json!("me")));
    assert!(event(json!({ "type": "game_lobby_snapshot", "lobby": lobby, "members": [] })).is_err());
    ppo_common::assert_json_eq!(
        event(json!({ "type": "game_lobby_closed", "lobby_id": "l1", "reason": "The host closed the lobby" })).unwrap(),
        json!({ "type": "game_lobby_closed", "lobbyId": "l1", "reason": "The host closed the lobby" })
    );
}
