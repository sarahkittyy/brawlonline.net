//! Each plugin game's Special Versus box (docs/design/special-rules.md), as its own card has it: the box's eight rows
//! are the same bytes on every build, but a build's own code says what they do. Read off each card's
//! `pf/menu2/mu_menumain.pac` (MenuMain_en's msbin: lines 0-31 the words, 34 + 3 * row + value the descriptions),
//! 2026-12-08:
//! - Project+, and Project+ Ex until its card is read: P+'s box (Turbo, Regen, Meter, All-Star...).
//! - Cobalt 1.34: P+'s, but OTHER's first value is War ("KO players to steal their stocks!").
//! - REX 0.5, REX Raturdays TE 1.2.0 and R+: P+'s, but OTHER's first value is "Final Smash Meter".
//! - vBrawl V4: Brawl's own Special Brawl (no P+ special codes on its card): HEAD Flower / Bunny, STATUS Curry /
//!   Reflect, SPEED Slow / Fast, CAMERA Fixed / Angled; no stamina type, no frame control, no All-Star.
//! - Combo Mode 1.2.1 (2026-12-12): Brawl's own Special Brawl, as vBrawl's (its card has no P+ special codes: no hook
//!   at P+'s "Reflect is Bunny" word, so the game code's Build::pplusSpecial is off there too).
//!
//! A ruleset keeps P+'s names for the values (`rulesets` SPECIAL_ROWS: the box's positions); these are only
//! the words a game shows for them.

use crate::game_stages::{is_pplus, GameRef};

const BRAWL_SPECIAL: [&str; 2] = ["vbrawl-v4", "combo-1.2.1"];
const NO_L_CANCEL: [&str; 3] = ["vbrawl-v4", "combo-1.2.1", "minus-5.1.5"];
const MK_STAGE_CLAUSE: [&str; 1] = ["vbrawl-v4"];
/// Cobalt's releases (mm's ids; a later one names one of these in `tables`): its OTHER 1 is War.
const COBALT: [&str; 2] = ["cobalt-1.34", "cobalt-1.35"];
const REX: [&str; 3] = ["rex-0.5", "rex-raturdays-1.2.0", "rplus"];

/// (a game the launcher doesn't know counts as Project+ here)
fn table_of(game: GameRef<'_>) -> &str {
    match game {
        GameRef::Id(id) if !is_pplus(game) => crate::games_catalog::tables_of(id),
        _ => "pplus",
    }
}

/// Whether a game plays P+'s Special Versus (its stamina types, Regen's frame control, All-Star).
pub fn pplus_special<'a>(game: impl Into<GameRef<'a>>) -> bool {
    !BRAWL_SPECIAL.contains(&table_of(game.into()))
}

/// Whether a game has P+'s auto L-cancel and input assist (P+'s L-Cancel.asm, which turns the rules menu's SCORE
/// DISPLAY and DAMAGE GAUGE lines into them). vBrawl, Combo Mode and Brawl Minus have neither: their lines are Brawl's,
/// rules of their own (the rules' scoreDisplay and damageGauge; Build::lCancelRules), so a ruleset of theirs shows those two
/// switches instead.
pub fn l_cancel_rules<'a>(game: impl Into<GameRef<'a>>) -> bool {
    !NO_L_CANCEL.contains(&table_of(game.into()))
}

/// Whether a game's rules menu has the MK stage clause in place of Brawl's damage gauge (vBrawl; the server's games.json
/// layout `mkClause`): a ruleset of it shows MK Stage Clause where Combo Mode's shows Damage gauge, and a new one starts
/// with it on, as its Ranked and its rooms' default play it.
pub fn mk_stage_clause<'a>(game: impl Into<GameRef<'a>>) -> bool {
    MK_STAGE_CLAUSE.contains(&table_of(game.into()))
}

/// Brawl's own words for P+'s values (vBrawl's box).
fn brawl_value(value: &str) -> Option<&'static str> {
    Some(match value {
        "element" => "Flower",
        "regen" => "Bunny",
        "turbo" => "Curry",
        "bunny" => "Reflect",
        "wild" => "Slow",
        "meter" => "Fixed",
        "all-star" => "Angled",
        _ => return None,
    })
}

fn brawl_help(value: &str) -> Option<&'static str> {
    Some(match value {
        "element" => "Fight wearing a flower, building up damage.",
        "regen" => "Wear a Bunny Hood, boosting performance.",
        "turbo" => "Play with spicy, flaming curry breath!",
        "bunny" => "Play while reflecting all projectiles.",
        "wild" => "Play in slow motion!",
        "meter" => "Keep the camera from zooming or scrolling!",
        "all-star" => "Fight with the camera tilted at a slight angle.",
        _ => return None,
    })
}

/// A game's own word for one of P+'s values, or None where it is P+'s.
pub fn game_special_value<'a>(game: impl Into<GameRef<'a>>, value: &str) -> Option<&'static str> {
    let t = table_of(game.into());
    if BRAWL_SPECIAL.contains(&t) {
        return brawl_value(value);
    }
    if value == "meter" {
        if COBALT.contains(&t) {
            return Some("War");
        }
        if REX.contains(&t) {
            return Some("Final Smash Meter");
        }
    }
    None
}

/// A game's own description of one of P+'s values, or None where it is P+'s.
pub fn game_special_help<'a>(game: impl Into<GameRef<'a>>, value: &str) -> Option<&'static str> {
    let t = table_of(game.into());
    if BRAWL_SPECIAL.contains(&t) {
        return brawl_help(value);
    }
    if value == "meter" {
        if COBALT.contains(&t) {
            return Some("KO players to steal their stocks!");
        }
        if REX.contains(&t) {
            return Some("Fill your meter to unleash Final Smashes!");
        }
    }
    None
}

/// A game's own name for one of P+'s rows, or None where it is P+'s.
pub fn game_special_row<'a>(game: impl Into<GameRef<'a>>, row: &str) -> Option<&'static str> {
    if !BRAWL_SPECIAL.contains(&table_of(game.into())) {
        return None;
    }
    match row {
        "attack" => Some("Head"),
        "other" => Some("Camera"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const ABSENT: GameRef<'static> = GameRef::Absent;

    #[test]
    fn are_p_pluss_on_project_plus_and_its_mods_with_p_pluss_l_cancel_code_brawls_score_display_and_damage_gauge_on_vbrawl_and_combo_mode() {
        for game in [ABSENT, "".into(), "pplus".into(), "pex-1.8".into(), "cobalt-1.35".into(), "rex-0.5".into(), "rplus".into()] {
            assert!(l_cancel_rules(game));
        }
        assert!(!l_cancel_rules("vbrawl-v4"));
        assert!(!l_cancel_rules("combo-1.2.1"));
    }

    #[test]
    fn are_p_pluss_on_project_plus_and_its_own_on_a_mod_whose_box_differs() {
        for game in [ABSENT, "".into(), "pplus".into(), "pex-1.8".into()] {
            assert!(pplus_special(game));
            assert_eq!(game_special_value(game, "meter"), None);
        }
        // Cobalt's OTHER is War, REX's the Final Smash Meter (their cards' msbins).
        assert_eq!(game_special_value("cobalt-1.34", "meter"), Some("War"));
        assert_eq!(game_special_help("cobalt-1.34", "meter"), Some("KO players to steal their stocks!"));
        assert_eq!(game_special_value("rex-raturdays-1.2.0", "meter"), Some("Final Smash Meter"));
        assert_eq!(game_special_value("cobalt-1.34", "all-star"), None);
        assert!(pplus_special("cobalt-1.34"));
    }

    #[test]
    fn are_brawls_own_special_brawl_on_vbrawl() {
        assert!(!pplus_special("vbrawl-v4"));
        assert_eq!(game_special_row("vbrawl-v4", "attack"), Some("Head"));
        assert_eq!(game_special_row("vbrawl-v4", "other"), Some("Camera"));
        let values = ["element", "regen", "turbo", "bunny", "wild", "meter", "all-star"];
        assert_eq!(
            values.map(|v| game_special_value("vbrawl-v4", v)),
            ["Flower", "Bunny", "Curry", "Reflect", "Slow", "Fixed", "Angled"].map(Some)
        );
        // The rows Brawl and P+ share keep P+'s words.
        assert_eq!(game_special_value("vbrawl-v4", "metal"), None);
        assert_eq!(game_special_row("vbrawl-v4", "size"), None);
    }

    #[test]
    fn is_only_vbrawls_damage_gauge_line() {
        assert!(mk_stage_clause("vbrawl-v4"));
        for game in [ABSENT, "".into(), "pplus".into(), "combo-1.2.1".into(), "cobalt-1.35".into()] {
            assert!(!mk_stage_clause(game));
        }
    }

    /// tests/golden/game_stages.json, `special`: every game with every value and row of the box.
    #[test]
    fn golden_game_special() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/game_stages.json")).unwrap();
        let cases = golden["special"].as_array().unwrap();
        for case in cases {
            let game = crate::game_stages::tests::game_ref(&case["game"]);
            crate::assert_json_eq!(json!(pplus_special(game)), case["pplusSpecial"], "{case}");
            crate::assert_json_eq!(json!(l_cancel_rules(game)), case["lCancelRules"], "{case}");
            crate::assert_json_eq!(json!(mk_stage_clause(game)), case["mkStageClause"], "{case}");
            for (word, expected) in case["words"].as_object().unwrap() {
                let got = json!([game_special_value(game, word), game_special_help(game, word), game_special_row(game, word)]);
                crate::assert_json_eq!(got, *expected, "{} {word}", case["game"]);
            }
        }
        assert!(cases.len() >= 14, "{}", cases.len());
    }
}
