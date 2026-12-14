//! tests/golden/text.json: ini_text.ts, qt_geometry.ts and transition_page.ts over many inputs (text.golden.ts).
use ppo_brawlback::ini_text::{read_ini_section, read_ini_value, set_ini_section, set_ini_values};
use ppo_brawlback::qt_geometry::{our_game_geometry, qt_geometry_rect, read_qt_geometry, write_qt_geometry};
use ppo_brawlback::transition_page::{transition_html, transition_opponents, transition_phase_text};
use ppo_brawlback::types::MatchPhase;
use serde_json::{json, Value};

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/text.json")).unwrap()
}

fn strs(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect()
}

#[test]
fn ini_text_as_the_original() {
    let g = golden();
    let sections = strs(&g["sections"]);
    let keys = strs(&g["keys"]);
    for case in g["iniCases"].as_array().unwrap() {
        let ini = case["ini"].as_str().unwrap();
        let values: Vec<Vec<Option<String>>> =
            sections.iter().map(|s| keys.iter().map(|k| read_ini_value(ini, s, k)).collect()).collect();
        ppo_common::assert_json_eq!(json!(values), case["values"], "{ini:?}");
        let read: Vec<Option<Vec<String>>> = sections.iter().map(|s| read_ini_section(ini, s)).collect();
        ppo_common::assert_json_eq!(json!(read), case["sections"], "{ini:?}");
        let body = vec!["A = 1".to_string(), "B = 2".to_string()];
        let set: Vec<Vec<String>> = sections
            .iter()
            .map(|s| vec![set_ini_section(ini, s, Some(&body)), set_ini_section(ini, s, Some(&[])), set_ini_section(ini, s, None)])
            .collect();
        ppo_common::assert_json_eq!(json!(set), case["setSection"], "{ini:?}");
        let set_values = vec![
            set_ini_values(ini, &[("Core", &[("SIDevice0", "6"), ("SIDevice1", "0")])]),
            set_ini_values(ini, &[("core", &[("sidevice0", "x")]), ("Display", &[("RenderToMain", "False")])]),
            set_ini_values(ini, &[("Missing", &[("Key", "v")]), ("Core", &[("Key", "w"), ("Indented", "no")])]),
            set_ini_values(ini, &[("a]b", &[("k", "9")]), ("Other", &[("Key", "y")])]),
            set_ini_values(ini, &[]),
        ];
        ppo_common::assert_json_eq!(json!(set_values), case["setValues"], "{ini:?}");
    }
}

#[test]
fn qt_geometry_as_the_original() {
    let g = golden();
    let q = &g["qtCases"];
    for case in q["rects"].as_array().unwrap() {
        let raw = case["raw"].as_str().unwrap();
        ppo_common::assert_json_eq!(json!(qt_geometry_rect(raw)), case["rect"], "{raw:?}");
    }
    let main = g["geometries"][0].as_str().unwrap();
    let qt_inis = strs(&g["qtInis"]);
    let reads: Vec<Vec<Option<String>>> = qt_inis
        .iter()
        .map(|ini| ["mainwindow", "renderwidget", "RENDERWIDGET", "x"].iter().map(|s| read_qt_geometry(ini, s)).collect())
        .collect();
    ppo_common::assert_json_eq!(json!(reads), q["reads"]);
    let writes: Vec<Vec<String>> = qt_inis
        .iter()
        .map(|ini| ["mainwindow", "renderwidget", "New"].iter().map(|s| write_qt_geometry(ini, s, main)).collect())
        .collect();
    ppo_common::assert_json_eq!(json!(writes), q["writes"]);
    let ours: Vec<Option<String>> = qt_inis
        .iter()
        .flat_map(|qt| {
            ["", "[Display]\nRenderToMain = TRUE\n", "[display]\nrendertomain=false\n"]
                .iter()
                .map(|d| our_game_geometry(qt, d))
                .collect::<Vec<_>>()
        })
        .collect();
    ppo_common::assert_json_eq!(json!(ours), q["ours"]);
}

#[test]
fn transition_page_as_the_original() {
    let g = golden();
    let phases = [MatchPhase::Closing, MatchPhase::Starting, MatchPhase::Connecting, MatchPhase::Synchronizing, MatchPhase::Playing];
    ppo_common::assert_json_eq!(json!(phases.map(transition_phase_text)), g["phases"]);
    for case in g["pageCases"].as_array().unwrap() {
        let opponents = strs(&case["opponents"]);
        let phase: MatchPhase = serde_json::from_value(case["phase"].clone()).unwrap();
        assert_eq!(transition_html(&opponents, phase, case["color"].as_str()), case["html"].as_str().unwrap());
        assert_eq!(transition_opponents(&opponents), case["opponentsText"].as_str().unwrap());
    }
}
