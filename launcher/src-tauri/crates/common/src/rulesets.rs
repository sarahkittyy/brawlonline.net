//! Rulesets, as far as the launcher's Rust side uses them: the constants, the defaults, stage names, ruleset codes
//! and the ruleset as it is sent to the server. The Rulesets page's own functions (normalizing, validating, importing
//! and exporting a ruleset, a new ruleset, the strike pattern) are the page's (launcher/src/common/rulesets.ts).
//!
//! Rulesets (docs/rulesets-protocol.md): the launcher's side of `common::rules::Ruleset`
//! (server/crates/common/src/rules.rs). A ruleset travels through the launcher as it came (from the page to the
//! server and back), so it is a JSON value here, with its keys in the order they were written: the page's `Ruleset`,
//! `MatchRules` and `StageLists` are shapes of that value, not Rust types.

use crate::game_stages::{game_stage_info, GameRef};
use crate::js;
use ppo_ipc::IpcError;
use serde_json::{json, Map, Value};

/// `RuleStyle`: "time", "stock" or "coin".
pub const RULE_STYLES: [&str; 3] = ["time", "stock", "coin"];
/// `RulePause`: "normal" or "hold".
pub const RULE_PAUSES: [&str; 2] = ["normal", "hold"];
/// `StageChoice`. Without a set: `loser-picks` (game 1 random, then the loser picks any stage; the list only feeds
/// random stages), `loser-picks-list` (the same, held to the list), `strike` (every game struck from the starters),
/// `random` (every game) or `anyone-picks` (every player picks at once, game 1 too, seeing each other's cursors; the
/// first pick plays).
pub const STAGE_CHOICES: [&str; 5] = ["loser-picks", "loser-picks-list", "strike", "random", "anyone-picks"];

/// P+'s Special Versus box (docs/design/special-rules.md): its rows in the box's order, each OFF or one of its two
/// values (`common::rules::SpecialRules`, the set rule's +0x18..+0x1F): (key, values).
pub const SPECIAL_ROWS: [(&str, [&str; 2]); 8] = [
    ("stamina", ["300", "stamina"]),
    ("size", ["mega", "mini"]),
    ("attack", ["element", "regen"]),
    ("body", ["metal", "clear"]),
    ("status", ["turbo", "bunny"]),
    ("gravity", ["light", "heavy"]),
    ("speed", ["wild", "fast"]),
    ("other", ["meter", "all-star"]),
];

pub const RULESET_FORMAT: u32 = 1;
pub const MAX_RULESET_NAME_LEN: usize = 32;
pub const MAX_BANS: u32 = 3;
/// P+'s item frequencies (`common::rules::MAX_ITEM_FREQUENCY`): Brawl's four, then very high, intense, bomb rain.
pub const MAX_ITEM_FREQUENCY: u32 = 6;
/// P+'s stamina types (`common::rules::STAMINA_TYPES`).
pub const STAMINA_TYPES: u32 = 5;
/// The most stages whose hazards can differ from the default (the game keeps 8: `common::rules::MAX_HAZARD_STAGES`).
pub const MAX_HAZARD_STAGES: usize = 8;
pub const BEST_OF_CHOICES: [u32; 4] = [0, 3, 5, 7];

/// P+ v3.2's item switch after a fresh boot: Stage Items and EX Items on.
pub const PPLUS_ITEM_SWITCH: [i32; 8] = [0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

/// Our default item switch: P+'s with Stage Items off (2026-10-13), so a ruleset that turns an item or two on does
/// not also get the stages' items. EX Items stays on.
pub const DEFAULT_ITEM_SWITCH: [i32; 8] = [0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];

/// P+ v3.2's legal stages (srStageKind) with their names, in the order the editor lists them: (id, name).
pub const PPLUS_LEGAL_STAGES: [(u32, &str); 15] = [
    (0x01, "Battlefield"),
    (0x02, "Final Destination"),
    (0x21, "Smashville"),
    (0x2d, "Dream Land"),
    (0x2e, "Pokémon Stadium 2"),
    (0x1f, "Fountain of Dreams"),
    (0x23, "Green Hill Zone"),
    (0x0d, "Yoshi's Island"),
    (0x03, "Delfino's Secret"),
    (0x0c, "Frigate Husk"),
    (0x04, "Luigi's Mansion"),
    (0x05, "Metal Cavern"),
    (0x06, "Bowser's Castle"),
    (0x09, "Temple of Time"),
    (0x1c, "Wario Land"),
];

/// Ranked's starters, the default ruleset's (2026-10-12): Battlefield, Luigi's Mansion, Temple of Time, Smashville,
/// Pokémon Stadium 2.
pub const PPLUS_STARTERS: [u32; 5] = [0x01, 0x04, 0x09, 0x21, 0x2e];

/// Ranked's counterpicks, the default ruleset's: Frigate Husk, Fountain of Dreams, Green Hill Zone,
/// Dream Land. Unranked draws its random stages from all nine and Final Destination, Metal Cavern,
/// Bowser's Castle, Yoshi's Island and Wario Land; Direct picks any stage.
pub const PPLUS_COUNTERPICKS: [u32; 4] = [0x0c, 0x1f, 0x23, 0x2d];

/// The stages whose hazards a new ruleset has the other way from its default (off): Fountain of Dreams, as Unranked,
/// Ranked and Direct play it (server config/rulesets.json, 2026-10-26).
pub const NEW_RULESET_HAZARD_STAGES: [u32; 1] = [0x1f];

/// A stage's name in its game's stage select (none: Project+'s), or its number for a stage the launcher doesn't know.
pub fn stage_name(id: u32, game: Option<&str>) -> String {
    match game_stage_info(GameRef::or_pplus(game), id) {
        Some(stage) => stage.name.to_owned(),
        None => format!("Stage {id}"),
    }
}

/// `defaultMatchRules()`, a `MatchRules`.
pub fn default_match_rules() -> Value {
    json!({
        "style": "stock",
        "stocks": 4,
        "timeMinutes": 8,
        "damageRatio": 1,
        "teamAttack": true,
        "pause": "normal",
        "itemFrequency": 0,
        "itemSwitch": DEFAULT_ITEM_SWITCH,
        // Off by default (2026-10-12), as the server's MatchRules::default.
        "hazards": false,
        "hazardStages": [],
        "autoLCancel": false,
        "inputAssist": false,
        "scoreDisplay": false,
        "damageGauge": true,
        "mkStageClause": false,
        "icsFdClause": false,
        "ledgeGrabLimit": 0,
        "stockControl": false,
        "special": {},
        "staminaType": 1,
    })
}

/// `Ruleset::default()`: the value of a missing key (New ruleset starts from `newRuleset`). A room without a
/// ruleset plays it with alternate stages on (mm `RoomBook::pplus_default`, 2026-10-27).
pub fn default_ruleset() -> Value {
    json!({
        "format": RULESET_FORMAT,
        "name": "P+ default",
        "version": 0,
        "by": "",
        "rules": default_match_rules(),
        "stages": {
            "starters": PPLUS_STARTERS,
            "counterpicks": PPLUS_COUNTERPICKS,
        },
        "bestOf": 0,
        "stageChoice": "loser-picks",
        "alternateStages": false,
        "strikes": [],
        "bans": 0,
        "dsr": false,
    })
}

/// Whether JavaScript takes the value as true (`if (v)`).
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0 && !n.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// The rows of `special` that are on, keyed by row (an unknown or "off" value dropped).
pub fn special_on(special: Option<&Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, values) in SPECIAL_ROWS {
        let v = special.and_then(Value::as_object).and_then(|special| special.get(key));
        if let Some(Value::String(v)) = v {
            if values.contains(&v.as_str()) {
                out.insert(key.to_owned(), Value::String(v.clone()));
            }
        }
    }
    out
}

/// `{ ...v }` of a value that is not null: an object's own keys, a list's items by their index, a text's characters
/// by theirs, nothing for a number or a boolean.
fn spread(v: &Value) -> Map<String, Value> {
    match v {
        Value::Object(map) => map.clone(),
        Value::Array(items) => items.iter().enumerate().map(|(i, item)| (i.to_string(), item.clone())).collect(),
        Value::String(text) => {
            let units = text.encode_utf16().enumerate();
            units.map(|(i, unit)| (i.to_string(), Value::String(String::from_utf16_lossy(&[unit])))).collect()
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => Map::new(),
    }
}

/// The ruleset as sent to the server (a draft, a publish): P+'s special rows only when one is on and the stamina type
/// only when not 1, as the server writes them, so that a server from before them (which refuses rules fields it does not
/// know) still takes every ruleset that does not use them.
///
/// `r` is the ruleset as the page sent it. Its keys stay in their order (`game`, when set, moves to the end, and the
/// rules' five optional ones to the end of the rules), and keys the launcher does not know are kept. A value that has
/// no `rules` is the TypeError of reading them.
pub fn ruleset_for_server(r: &Value) -> Result<Value, IpcError> {
    let rules = match r {
        Value::Null => return Err(IpcError::named("TypeError", "Cannot read properties of null (reading 'rules')")),
        Value::Object(r) => r.get("rules"),
        _ => None,
    };
    let Some(rules) = rules.filter(|rules| !rules.is_null()) else {
        let what = if rules.is_some() { "null" } else { "undefined" };
        return Err(IpcError::named("TypeError", format!("Cannot destructure property 'special' of 'r.rules' as it is {what}.")));
    };
    // const { special, staminaType, scoreDisplay, damageGauge, mkStageClause, icsFdClause, ledgeGrabLimit, ...rules } =
    //   r.rules;
    let mut out_rules = spread(rules);
    let special = out_rules.shift_remove("special");
    let stamina_type = out_rules.shift_remove("staminaType");
    let score_display = out_rules.shift_remove("scoreDisplay");
    let damage_gauge = out_rules.shift_remove("damageGauge");
    let mk_stage_clause = out_rules.shift_remove("mkStageClause");
    let ics_fd_clause = out_rules.shift_remove("icsFdClause");
    let ledge_grab_limit = out_rules.shift_remove("ledgeGrabLimit");
    let on = special_on(special.as_ref());
    if !on.is_empty() {
        out_rules.insert("special".to_owned(), Value::Object(on));
    }
    // (JSON has no undefined: a key that is there has a value)
    if let Some(stamina_type) = stamina_type.filter(|v| v.as_f64() != Some(1.0)) {
        out_rules.insert("staminaType".to_owned(), stamina_type);
    }
    // (Brawl's score display and damage gauge, the same: only when not Brawl's default)
    if let Some(score_display) = score_display.filter(|v| truthy(Some(v))) {
        out_rules.insert("scoreDisplay".to_owned(), score_display);
    }
    if damage_gauge == Some(Value::Bool(false)) {
        out_rules.insert("damageGauge".to_owned(), Value::Bool(false));
    }
    if let Some(mk_stage_clause) = mk_stage_clause.filter(|v| truthy(Some(v))) {
        out_rules.insert("mkStageClause".to_owned(), mk_stage_clause);
    }
    if let Some(ics_fd_clause) = ics_fd_clause.filter(|v| truthy(Some(v))) {
        out_rules.insert("icsFdClause".to_owned(), ics_fd_clause);
    }
    if let Some(ledge_grab_limit) = ledge_grab_limit.filter(|v| truthy(Some(v))) {
        out_rules.insert("ledgeGrabLimit".to_owned(), ledge_grab_limit);
    }
    // (`game` only when set, as the server writes it: P+'s rulesets and their hashes stay the same)
    let mut out = spread(r);
    if let Some(game) = out.shift_remove("game").filter(|v| truthy(Some(v))) {
        out.insert("game".to_owned(), game);
    }
    out.insert("rules".to_owned(), Value::Object(out_rules));
    Ok(Value::Object(out))
}

/// Normalizes a ruleset code typed anywhere (case, full width, spaces); None unless it is one.
pub fn parse_ruleset_code(input: &str) -> Option<String> {
    let normalized = crate::intl::nfkc(input);
    let code = js::trim(&normalized).to_uppercase();
    let is_code = code.len() == 6 && code.bytes().all(|b| b"BCDFGHJKLMNPQRSTVWXZ".contains(&b));
    is_code.then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Bo3 of the server's tests (server/crates/common/src/rules.rs `weekly`), with these rules over the default's.
    fn weekly(rules: Value, over: Value) -> Value {
        let mut r = default_ruleset();
        for (key, value) in [("name", json!("NorCal Weekly")), ("bestOf", json!(3)), ("strikes", json!([1, 2, 1])), ("bans", json!(2)), ("dsr", json!(true))] {
            r[key] = value;
        }
        for (key, value) in rules.as_object().unwrap() {
            r["rules"][key] = value.clone();
        }
        for (key, value) in over.as_object().unwrap() {
            r[key] = value.clone();
        }
        r
    }

    // The defaults, ruleset codes and `rulesetForServer` (the page's own functions are tested with the page).

    #[test]
    fn has_the_servers_defaults() {
        let r = default_ruleset();
        // As `Ruleset::default()` serializes (rules.rs canonical JSON test).
        crate::assert_json_eq!(r["stages"], json!({ "starters": [1, 4, 9, 33, 46], "counterpicks": [12, 31, 35, 45] }));
        crate::assert_json_eq!(
            r["rules"],
            json!({
                "style": "stock",
                "stocks": 4,
                "timeMinutes": 8,
                "damageRatio": 1,
                "teamAttack": true,
                "pause": "normal",
                "itemFrequency": 0,
                "itemSwitch": [0, 4, 0, 0, 0, 0, 0, 0],
                "hazards": false,
                "hazardStages": [],
                "autoLCancel": false,
                "inputAssist": false,
                "scoreDisplay": false,
                "damageGauge": true,
                "mkStageClause": false,
                "icsFdClause": false,
                "ledgeGrabLimit": 0,
                "stockControl": false,
                "special": {},
                "staminaType": 1,
            })
        );
    }

    #[test]
    fn parses_codes() {
        assert_eq!(parse_ruleset_code(" kfqbtr ").as_deref(), Some("KFQBTR"));
        assert_eq!(parse_ruleset_code("\u{ff2b}\u{ff26}\u{ff31}\u{ff22}\u{ff34}\u{ff32}").as_deref(), Some("KFQBTR"));
        for bad in ["", "KFQB", "KFQBTRX", "AFQBTR", "KFQ BT"] {
            assert_eq!(parse_ruleset_code(bad), None);
        }
    }

    #[test]
    fn imports_and_exports_files() {
        let brawl = weekly(json!({ "scoreDisplay": true, "damageGauge": false }), json!({}));
        let sent = ruleset_for_server(&brawl).unwrap();
        assert_eq!(sent["rules"]["scoreDisplay"], true);
        assert_eq!(sent["rules"]["damageGauge"], false);
        let plain = ruleset_for_server(&weekly(json!({}), json!({}))).unwrap();
        assert!(plain["rules"].get("damageGauge").is_none());
        // The MK stage clause (vBrawl): written only when on.
        assert!(plain["rules"].get("mkStageClause").is_none());
        let mk = weekly(json!({ "mkStageClause": true }), json!({}));
        assert_eq!(ruleset_for_server(&mk).unwrap()["rules"]["mkStageClause"], true);
        // The Ice Climbers clause and the ledge grab limit, the same: only when on.
        assert!(plain["rules"].get("icsFdClause").is_none() && plain["rules"].get("ledgeGrabLimit").is_none());
        let vb = weekly(json!({ "icsFdClause": true, "ledgeGrabLimit": 30 }), json!({}));
        let sent = ruleset_for_server(&vb).unwrap();
        assert_eq!((sent["rules"]["icsFdClause"].clone(), sent["rules"]["ledgeGrabLimit"].clone()), (json!(true), json!(30)));
        let off = weekly(json!({ "icsFdClause": false, "ledgeGrabLimit": 0 }), json!({}));
        let sent = ruleset_for_server(&off).unwrap();
        assert!(sent["rules"].get("icsFdClause").is_none() && sent["rules"].get("ledgeGrabLimit").is_none());
    }

    #[test]
    fn has_a_mods_rulesets_its_game_and_its_stages_card_1298() {
        // P+'s writes none, so its files and hashes stay the same.
        assert!(ruleset_for_server(&weekly(json!({}), json!({ "game": "" }))).unwrap().get("game").is_none());
    }

    /// tests/golden/rulesets.json: the constants and defaults, stage names for every game, codes typed every way,
    /// and rulesets of every shape as they are sent to the server (the text, so the order of the keys too).
    #[test]
    fn golden_rulesets() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/rulesets.json")).unwrap();
        let constants = &golden["constants"][0];
        assert_eq!(default_ruleset().to_string(), constants["defaultRuleset"].to_string());
        assert_eq!(default_match_rules().to_string(), constants["defaultMatchRules"].to_string());
        let rows: Vec<Value> = SPECIAL_ROWS.iter().map(|(key, values)| json!({ "key": key, "values": values })).collect();
        crate::assert_json_eq!(json!(rows), constants["SPECIAL_ROWS"]);
        let legal: Vec<Value> = PPLUS_LEGAL_STAGES.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect();
        crate::assert_json_eq!(json!(legal), constants["PPLUS_LEGAL_STAGES"]);
        crate::assert_json_eq!(
            json!([RULESET_FORMAT, MAX_RULESET_NAME_LEN, MAX_BANS, MAX_ITEM_FREQUENCY, STAMINA_TYPES, MAX_HAZARD_STAGES]),
            constants["numbers"]
        );
        crate::assert_json_eq!(
            json!([BEST_OF_CHOICES, PPLUS_ITEM_SWITCH, DEFAULT_ITEM_SWITCH, PPLUS_STARTERS, PPLUS_COUNTERPICKS, NEW_RULESET_HAZARD_STAGES]),
            constants["lists"]
        );
        let names = golden["stageName"].as_array().unwrap();
        for case in names {
            let game = case.get("game").map(|game| game.as_str().unwrap());
            let got: Vec<String> = (0..256).map(|id| stage_name(id, game)).collect();
            crate::assert_json_eq!(json!(got), case["names"], "{:?}", game);
        }
        let codes = golden["parseRulesetCode"].as_array().unwrap();
        for case in codes {
            crate::assert_json_eq!(json!(parse_ruleset_code(case["input"].as_str().unwrap())), case["out"], "{case}");
        }
        let specials = golden["specialOn"].as_array().unwrap();
        for case in specials {
            assert_eq!(Value::Object(special_on(case.get("special"))).to_string(), case["out"].to_string(), "{case}");
        }
        let sent = golden["rulesetForServer"].as_array().unwrap();
        for case in sent {
            match ruleset_for_server(&case["r"]) {
                Ok(out) => assert_eq!(out.to_string(), case["out"]["ok"].to_string(), "{case}"),
                Err(err) => crate::assert_json_eq!(json!({ "error": err.message, "name": err.name }), case["out"], "{case}"),
            }
        }
        assert!(
            names.len() >= 10 && codes.len() >= 150 && specials.len() >= 40 && sent.len() >= 300,
            "{} {} {} {}",
            names.len(),
            codes.len(),
            specials.len(),
            sent.len()
        );
    }
}
