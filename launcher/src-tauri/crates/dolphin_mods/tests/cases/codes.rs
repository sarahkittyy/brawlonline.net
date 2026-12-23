//! Cases of src/codes.rs.

use ppo_dolphin_mods::code_rules::*;
use ppo_dolphin_mods::codes::*;
use ppo_dolphin_mods::types::{ModBuildCodes, ModCode, ModCodeKind, ModCodeSource, ModOnCode};
use serde_json::json;

fn gecko(name: &str, lines: usize) -> ModCode {
    ModCode {
        name: name.to_owned(),
        kind: ModCodeKind::Gecko,
        lines: (0..lines).map(|i| format!("04{:06X} 00000001", i)).collect(),
        author: None,
        notes: None,
    }
}

fn on(code: ModCode, source: ModCodeSource) -> ModOnCode {
    ModOnCode { name: code.name, kind: code.kind, lines: code.lines, author: code.author, notes: code.notes, source }
}

fn names_sources(codes: &ModBuildCodes) -> Vec<(String, ModCodeSource)> {
    codes.on.iter().map(|c| (c.name.clone(), c.source)).collect()
}

fn ns(items: &[(&str, ModCodeSource)]) -> Vec<(String, ModCodeSource)> {
    items.iter().map(|(n, s)| (n.to_string(), *s)).collect()
}

fn own_of(ini: IniCodes, files: &[&str]) -> OwnCodes {
    OwnCodes { ini, files: files.iter().map(|f| f.to_string()).collect() }
}

#[test]
fn are_read_in_dolphins_order() {
    assert_eq!(game_ini_names("GALE01", Some(2.0)), vec!["G", "GAL", "GALE01", "GALE01r2"]);
    assert_eq!(game_ini_names("GALE01", None), vec!["G", "GAL", "GALE01"]);
}

#[test]
fn give_their_codes_as_dolphin_reads_them() {
    let ini = parse_ini_codes(
        &[
            "[Gecko]",
            "# a comment",
            "$Netplay Safe Kill Music [Dan Salvato, Summate]",
            "*First note",
            "*Second note",
            "c21c28bc 00000002",
            "+$On Already",
            "04001234 00000001",
            "$Has Options",
            "0412XXXX 00000001",
            "[Gecko_Enabled]",
            "$Netplay Safe Kill Music",
            "[ActionReplay]",
            "$Max Coins [not an author]",
            "0C3B3D2A-8A3C4-1D2E8",
            "[ActionReplay_Disabled]",
            "$Max Coins [not an author]",
            "[Core]",
            "MMU = True",
        ]
        .join("\r\n"),
    );
    // (In the page's order: name, kind, lines and enabled, then author and notes when there are.)
    let got: Vec<serde_json::Value> = ini.codes.iter().map(|c| serde_json::to_value(c).unwrap()).collect();
    ppo_common::assert_json_eq!(
        got,
        vec![
            json!({ "name": "Netplay Safe Kill Music", "kind": "gecko", "lines": ["C21C28BC 00000002"], "enabled": false, "author": "Dan Salvato, Summate", "notes": "First note\nSecond note" }),
            json!({ "name": "On Already", "kind": "gecko", "lines": ["04001234 00000001"], "enabled": true }),
            json!({ "name": "Has Options", "kind": "gecko", "lines": ["0412XXXX 00000001"], "enabled": false }),
            // An AR code's whole title is its name.
            json!({ "name": "Max Coins [not an author]", "kind": "ar", "lines": ["0C3B3D2A-8A3C4-1D2E8"], "enabled": false }),
        ]
    );
    assert_eq!(ini.enabled, vec!["gecko\u{0000}Netplay Safe Kill Music"]);
    assert_eq!(ini.disabled, vec!["ar\u{0000}Max Coins [not an author]"]);
    assert!(!is_runnable(ini.codes[2].kind, &ini.codes[2].lines));
}

#[test]
fn start_a_game_with_what_dolphin_runs_on_in_the_players_ini_or_dolphins_own_unless_turned_off() {
    let own = parse_ini_codes(&["[Gecko]", "$Mine", "04000000 00000001", "[Gecko_Enabled]", "$Mine", "[Gecko_Disabled]", "$SSL Patch"].join("\n"));
    let dolphin = parse_ini_codes(&["[Gecko]", "$SSL Patch", "04000004 00000001", "$Default On", "04000008 00000001", "[Gecko_Enabled]", "$SSL Patch", "$Default On"].join("\n"));
    assert_eq!(names_sources(&starting_codes(&own, &dolphin, &[])), ns(&[("Mine", ModCodeSource::Own), ("Default On", ModCodeSource::Dolphin)]));
}

#[test]
fn show_a_code_once_in_the_first_list_that_has_it() {
    let code = "[Gecko]\n$Shared\n04000000 00000001\n$Other\n04000004 00000001\n";
    let lists = code_lists(
        &own_of(parse_ini_codes(code), &["own.ini"]),
        &parse_ini_codes(&format!("{code}$Dolphin Only\n04000008 00000001\n")),
        &[ModCode { name: "Other".into(), kind: ModCodeKind::Gecko, lines: vec!["04000004 00000001".into()], author: None, notes: None }],
        &[],
    );
    assert_eq!(lists.own.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["Shared"]);
    assert_eq!(lists.dolphin.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["Dolphin Only"]);
}

#[test]
fn is_read_as_dolphins_download_codes_reads_it_each_versions_codes_saying_their_version() {
    let text = [
        "GALE01",
        "Super Smash Bros. Melee",
        "",
        "Version 1.0",
        "",
        "Target Test Never Ends [Link Master]",
        "041C3374 38030000",
        "",
        "Unrestricted Pause Camera [Link Master]",
        "04450F94 42000000",
        "04450F98 42000000",
        "Co-author: Jay007",
        "",
        "Version 1.1",
        "",
        "Target Test Never Ends [Link Master]",
        "041C3CD8 38030000",
        "",
    ]
    .join("\r\n");
    let got: Vec<serde_json::Value> = parse_database_codes(&text).iter().map(|c| serde_json::to_value(c).unwrap()).collect();
    ppo_common::assert_json_eq!(
        got,
        vec![
            json!({ "name": "Target Test Never Ends", "kind": "gecko", "lines": ["041C3374 38030000"], "author": "Link Master", "notes": "Version 1.0" }),
            json!({ "name": "Unrestricted Pause Camera", "kind": "gecko", "lines": ["04450F94 42000000", "04450F98 42000000"], "author": "Link Master", "notes": "Version 1.0\nCo-author: Jay007" }),
            json!({ "name": "Target Test Never Ends", "kind": "gecko", "lines": ["041C3CD8 38030000"], "author": "Link Master", "notes": "Version 1.1" }),
        ]
    );
}

#[test]
fn is_gecko_or_action_replay_as_picked_and_an_encrypted_line_makes_it_action_replay() {
    assert_eq!(
        parse_pasted_code(" 0426b6a0   0000001e \n\n04001234 00000001", ModCodeKind::Gecko),
        Some(PastedCode { kind: ModCodeKind::Gecko, lines: vec!["0426B6A0 0000001E".into(), "04001234 00000001".into()] })
    );
    assert_eq!(parse_pasted_code("04002F04 CAFEBABE", ModCodeKind::Ar).map(|p| p.kind), Some(ModCodeKind::Ar));
    assert_eq!(
        parse_pasted_code("0C3B-3D2A-8A3C4\n1D2E-8F00-3B1C2", ModCodeKind::Gecko),
        Some(PastedCode { kind: ModCodeKind::Ar, lines: vec!["0C3B-3D2A-8A3C4".into(), "1D2E-8F00-3B1C2".into()] })
    );
}

#[test]
fn is_refused_when_a_line_is_not_a_code_line() {
    assert_eq!(parse_pasted_code("0412XXXX 00000001", ModCodeKind::Gecko), None);
    assert_eq!(parse_pasted_code("hello", ModCodeKind::Gecko), None);
    assert_eq!(parse_pasted_code("0C3B-3D2A-8A3C4", ModCodeKind::Gecko).map(|p| p.kind), Some(ModCodeKind::Ar));
    assert_eq!(parse_pasted_code("   ", ModCodeKind::Gecko), None);
}

#[test]
fn fit_the_gecko_code_lines_the_games_ram_holds() {
    assert!(fits_room(&[gecko("a", GECKO_LINES_MAX)]));
    assert!(!fits_room(&[gecko("a", GECKO_LINES_MAX), gecko("b", 1)]));
    // Action Replay codes run from Dolphin, not from the game's RAM.
    let ar = ModCode { name: "ar".into(), kind: ModCodeKind::Ar, lines: vec!["04002F04 CAFEBABE".into()], author: None, notes: None };
    assert!(fits_room(&[gecko("a", GECKO_LINES_MAX), ar]));
}

#[test]
fn are_kept_checked_runnable_in_order_as_many_as_fit() {
    let big = gecko("big", GECKO_LINES_MAX - 1);
    let kept = clean_codes(&ModBuildCodes {
        on: vec![
            on(big, ModCodeSource::Dolphin),
            on(gecko("too many", 2), ModCodeSource::Dolphin),
            on(gecko("fits", 1), ModCodeSource::Own),
            on(ModCode { name: "options".into(), kind: ModCodeKind::Gecko, lines: vec!["0412XXXX 00000001".into()], author: None, notes: None }, ModCodeSource::Database),
        ],
        yours: vec![ModCode { name: " \u{0001} ".into(), kind: ModCodeKind::Gecko, lines: vec!["04000000 00000001".into()], author: None, notes: None }],
        changed: None,
        recommended: None,
    });
    assert_eq!(kept.on.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["big", "fits"]);
    assert_eq!(kept.yours, vec![]);
}

fn table() -> serde_json::Value {
    json!({
        "STKE08": [
            { "name": "All Characters", "author": "James", "kind": "gecko", "on": true, "lines": ["043EBA84 FFFFFFFF"] },
            { "name": "Optional", "kind": "gecko", "lines": ["04000010 00000001"] },
        ]
    })
}

fn v1() -> Vec<IniCode> {
    recommended_codes("STKE08", None, &table())
}

fn v2() -> Vec<IniCode> {
    let mut t = table();
    t["STKE08"].as_array_mut().unwrap().push(json!({ "name": "Skip Intro", "kind": "gecko", "on": true, "lines": ["04000014 00000001"] }));
    recommended_codes("STKE08", None, &t)
}

const MINE: &str = "[Gecko]\n+$Mine\n04000000 00000001";

#[test]
fn are_the_launchers_list_for_the_games_exact_id_each_on_by_default_or_not() {
    let got: Vec<serde_json::Value> = v1().iter().map(|c| serde_json::to_value(c).unwrap()).collect();
    ppo_common::assert_json_eq!(
        got,
        vec![
            json!({ "name": "All Characters", "kind": "gecko", "lines": ["043EBA84 FFFFFFFF"], "enabled": true, "author": "James" }),
            json!({ "name": "Optional", "kind": "gecko", "lines": ["04000010 00000001"], "enabled": false }),
        ]
    );
    assert_eq!(recommended_codes("STKJ08", None, &table()), vec![]);
    // Tatsunoko vs. Capcom (US) has them in the launcher's own list.
    assert!(recommended_codes("STKE08", None, recommended_table()).iter().filter(|c| c.enabled).count() > 0);
    assert!(recommended_codes("STKE08", None, recommended_table()).iter().all(|c| is_runnable(c.kind, &c.lines)));
    // Melee 1.02 only: another revision has other code at those addresses.
    assert_eq!(recommended_codes("GALE01", Some(2.0), recommended_table()).iter().filter(|c| c.enabled).count(), 1);
    assert_eq!(recommended_codes("GALE01", Some(0.0), recommended_table()), vec![]);
    assert_eq!(recommended_codes("GALE01", None, recommended_table()), vec![]);
    assert_eq!(recommended_codes("GALP01", Some(2.0), recommended_table()), vec![]);
    // The key changes only with the ones on by default.
    let off_changed: Vec<IniCode> = v1().into_iter().map(|c| if c.enabled { c } else { IniCode { lines: vec!["04000018 00000001".into()], ..c } }).collect();
    assert_eq!(recommended_key(&off_changed), recommended_key(&v1()));
    assert_ne!(recommended_key(&v2()), recommended_key(&v1()));
    assert_eq!(recommended_key(&[]), None);
}

#[test]
fn start_a_game_on_after_the_players_dolphins_and_show_above_dolphins() {
    let own = parse_ini_codes(MINE);
    let start = starting_codes(&own, &parse_ini_codes(""), &v1());
    assert_eq!(names_sources(&start), ns(&[("Mine", ModCodeSource::Own), ("All Characters", ModCodeSource::Recommended)]));
    assert_eq!(start.changed, Some(false));
    assert_eq!(start.recommended, recommended_key(&v1()));
    let dolphin = parse_ini_codes("[Gecko]\n$Optional\n04000010 00000001");
    let lists = code_lists(&own_of(own, &[]), &dolphin, &[], &v1());
    assert_eq!(lists.recommended.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["All Characters", "Optional"]);
    assert_eq!(lists.dolphin, vec![]);
}

#[test]
fn come_with_an_update_while_the_player_never_changed_the_games_codes() {
    let start = starting_codes(&parse_ini_codes(MINE), &parse_ini_codes(""), &v1());
    let next = update_recommended(&start, &v2()).unwrap();
    assert_eq!(
        names_sources(&next),
        ns(&[("Mine", ModCodeSource::Own), ("All Characters", ModCodeSource::Recommended), ("Skip Intro", ModCodeSource::Recommended)])
    );
    assert_eq!(next.changed, Some(false));
    assert_eq!(next.recommended, recommended_key(&v2()));
    // Nothing new: the same codes.
    assert_eq!(update_recommended(&next, &v2()), None);
    // A launcher without them takes them away again.
    let none = update_recommended(&next, &[]).unwrap();
    assert_eq!(none.on.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["Mine"]);
    assert_eq!(none.recommended, None);
    assert!(serde_json::to_value(&none).unwrap().get("recommended").is_none());
}

/// Melee 1.02's Input Lag Reduction never comes on beside a code that patches the same place (the
/// two run the game at 2 to 3 times its speed), and the player's own choice is the one that stays.
#[test]
fn an_exclusive_one_gives_way_to_a_code_that_patches_the_same_place() {
    let melee = recommended_codes("GALE01", Some(2.0), recommended_table());
    let dolphin = dolphin_codes("GALE01", Some(2.0));
    let none = parse_ini_codes("");
    let clashing: Vec<&str> = dolphin.codes.iter().filter(|c| clash(*c, &melee[0])).map(|c| c.name.as_str()).collect();
    assert_eq!(clashing, vec!["Netplay Community Settings", "Increase Input Timing Accuracy"]);
    assert_eq!(names_sources(&starting_codes(&none, &dolphin, &melee)), ns(&[("Input Lag Reduction", ModCodeSource::Recommended)]));
    // One of Dolphin's, on in the player's own Dolphin.
    let on_there = parse_ini_codes("[Gecko_Enabled]\n$Netplay Community Settings");
    assert_eq!(names_sources(&starting_codes(&on_there, &dolphin, &melee)), ns(&[("Netplay Community Settings", ModCodeSource::Dolphin)]));
    // One of the player's own, in a game from before the update; and one that patches elsewhere.
    for (line, beside) in [("04019860 4BFFFD9D", false), ("C2376200 00000001", false), ("04019864 00000000", true)] {
        let own = parse_ini_codes(&format!("[Gecko]\n+$Mine\n{line}\n60000000 00000000"));
        let before = starting_codes(&own, &none, &[]);
        let after = update_recommended(&before, &melee).unwrap();
        assert_eq!(after.on.len(), if beside { 2 } else { 1 }, "{line}");
        assert_eq!(after.on[0].name, "Mine");
    }
    assert_eq!(code_lists(&own_of(none, &[]), &dolphin, &[], &melee).exclusive, vec!["Input Lag Reduction"]);
}

#[test]
fn leave_the_codes_alone_once_the_player_changed_them_or_had_codes_from_before() {
    let start = starting_codes(&parse_ini_codes(""), &parse_ini_codes(""), &v1());
    let changed = ModBuildCodes { on: vec![], changed: Some(true), ..start };
    assert_eq!(update_recommended(&changed, &v2()), None);
    // Kept before the launcher asked: only a game with no codes at all takes them.
    let old = ModBuildCodes { on: vec![on(gecko("Mine", 1), ModCodeSource::Own)], yours: vec![], changed: None, recommended: None };
    assert_eq!(update_recommended(&old, &v2()), None);
    let empty = update_recommended(&ModBuildCodes::default(), &v2()).unwrap();
    assert_eq!(empty.on.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["All Characters", "Skip Intro"]);
    assert_eq!(empty.changed, Some(false));
}
