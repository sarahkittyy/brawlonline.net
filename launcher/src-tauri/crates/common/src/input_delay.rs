//! common/input_delay.ts.
//!
//! The online input delay setting (`inputDelay`, Dolphin.ini `[Online] InputDelay`): the frames
//! between a player's button press and the game using it, for that player's own inputs, as Slippi's
//! delay frames.
//!
//! A profile (0 Normal, the default; -1 Aggressive; -2 Smooth) has Dolphin pick the frames from the
//! ping at the start of each game (`Gprb::Session::ProfileInputDelay`), and in an Other Games room
//! each time someone joins (`Machine::PickInputDelay`). Each player plays their own profile: a
//! player's delay smooths their own screen only.
//! A number of frames (0-8, the setting's Automatic switch off) is played as it is, in every mode:
//! a player's delay costs only their own screen (until 2026-10-23 Direct and rooms only). 1-8 are
//! stored as they are; 0 frames as -3 (`INPUT_DELAY_ZERO_FRAMES`), 0 being Normal.
//! Match Offline is stored as -4 (`INPUT_DELAY_MATCH_OFFLINE`), which only the launcher knows: the game gets its
//! frames (`inputDelayForGame`).
//!
//! In Rust a setting that may be anything (the settings file, Dolphin.ini) is a `serde_json::Value`
//! ([`normalize_input_delay`]); once normalized it is an `i32` (a profile, -3, -4 or 1-8).

use crate::js;
use serde_json::Value;

pub const INPUT_DELAY_NORMAL: i32 = 0;
pub const INPUT_DELAY_AGGRESSIVE: i32 = -1;
pub const INPUT_DELAY_SMOOTH: i32 = -2;
pub const INPUT_DELAY_ZERO_FRAMES: i32 = -3;
pub const INPUT_DELAY_MATCH_OFFLINE: i32 = -4;

/// "Match Offline" (docs/design/every-game.md §4; Sarah's board, 2026-12-06): a fixed delay that makes an online game
/// feel like offline, as Settings > Game's button and the first start's question set it. 2 frames: what the players
/// who fix their delay pick most (96 of 268 Fixed players with 10+ games, 2026-11-20; GitHub #72's 2-3 frames for
/// console parity). "Lowest Recommended Delay" is Automatic, Normal (the default).
///
/// Stored as its own setting (`INPUT_DELAY_MATCH_OFFLINE`), not as 2 frames, because the frames depend on the
/// picture: EmissaryRecomp's Interpolate (above 60 FPS, Config.toml `[video] frame_interpolation_mode =
/// "interpolate"`) shows each frame a frame late, so Match Offline plays a frame less there (`matchOfflineFrames`).
/// Before 2026-12-10 the button stored 2 frames; SettingsManager makes a stored 2 Match Offline once.
pub const MATCH_OFFLINE_FRAMES: i32 = 2;

/// A setting stored before Match Offline was its own (2026-12-10): 2 frames, which its button stored and Settings showed
/// as Match Offline, becomes Match Offline; anything else stays. SettingsManager does it once.
///
/// `None` is a setting that is not there (`undefined`).
pub fn split_match_offline(stored: Option<&Value>) -> Option<Value> {
    match stored {
        Some(Value::Number(n)) if n.as_f64() == Some(f64::from(MATCH_OFFLINE_FRAMES)) => {
            Some(Value::from(INPUT_DELAY_MATCH_OFFLINE))
        }
        other => other.cloned(),
    }
}

/// The frames of input delay EmissaryRecomp's Interpolate adds: it shows a frame once the next one is made.
pub const INTERPOLATE_DELAY_FRAMES: i32 = 1;

/// The frames Match Offline plays: `MATCH_OFFLINE_FRAMES`, less the frame Interpolate already adds.
pub fn match_offline_frames(interpolates: bool) -> i32 {
    (MATCH_OFFLINE_FRAMES - if interpolates { INTERPOLATE_DELAY_FRAMES } else { 0 }).max(0)
}

/// The setting as the game takes it (Dolphin.ini `[Online] InputDelay`, input-delay.json): Match Offline as its frames
/// for the picture the game is played with (`interpolates`: EmissaryRecomp interpolating), anything else as it is.
pub fn input_delay_for_game(setting: impl Into<f64>, interpolates: bool) -> i32 {
    let normalized = normalize_input_delay_number(setting.into());
    if normalized == INPUT_DELAY_MATCH_OFFLINE {
        input_delay_from_frames(match_offline_frames(interpolates))
    } else {
        normalized
    }
}

/// The profiles, as the setting lists them: least delay first.
pub const INPUT_DELAY_PROFILES: [i32; 3] = [INPUT_DELAY_AGGRESSIVE, INPUT_DELAY_NORMAL, INPUT_DELAY_SMOOTH];

/// The numbers of frames a player can pick, as frames (not as stored). Dolphin itself takes 0-9.
pub const INPUT_DELAY_FRAMES: [i32; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];

/// Whether a setting is a profile (Automatic) rather than a number of frames.
pub fn is_input_delay_profile(input_delay: impl Into<f64>) -> bool {
    let n = input_delay.into();
    INPUT_DELAY_PROFILES.iter().any(|profile| f64::from(*profile) == n)
}

/// `inputDelayFrames` on any number, as JavaScript has it (2.5 is "2.5 frames").
fn input_delay_frames_number(input_delay: f64) -> Option<f64> {
    if input_delay == f64::from(INPUT_DELAY_ZERO_FRAMES) {
        Some(0.0)
    } else if input_delay == f64::from(INPUT_DELAY_MATCH_OFFLINE) {
        Some(f64::from(MATCH_OFFLINE_FRAMES))
    } else if input_delay > 0.0 {
        Some(input_delay)
    } else {
        None
    }
}

/// A setting of a number of frames as those frames (-3 is 0; Match Offline its frames in Dolphin); a profile as null.
pub fn input_delay_frames(input_delay: i32) -> Option<i32> {
    if input_delay == INPUT_DELAY_ZERO_FRAMES {
        Some(0)
    } else if input_delay == INPUT_DELAY_MATCH_OFFLINE {
        Some(MATCH_OFFLINE_FRAMES)
    } else if input_delay > 0 {
        Some(input_delay)
    } else {
        None
    }
}

/// A number of frames as the setting stores it (0 as -3).
pub fn input_delay_from_frames(frames: i32) -> i32 {
    if frames == 0 {
        INPUT_DELAY_ZERO_FRAMES
    } else {
        frames
    }
}

/// A stored or ini value as the launcher uses it: a profile, one of the frames or Match Offline, else Normal.
pub fn normalize_input_delay(value: &Value) -> i32 {
    match value {
        Value::String(text) => normalize_input_delay_str(text),
        Value::Number(n) => normalize_input_delay_number(n.as_f64().unwrap_or(f64::NAN)),
        _ => INPUT_DELAY_NORMAL,
    }
}

/// [`normalize_input_delay`] of a text (Dolphin.ini's value).
pub fn normalize_input_delay_str(value: &str) -> i32 {
    let n = if js::trim(value).is_empty() { f64::NAN } else { js::string_to_number(value) };
    normalize_input_delay_number(n)
}

/// [`normalize_input_delay`] of a number.
pub fn normalize_input_delay_number(n: f64) -> i32 {
    let frames = input_delay_frames_number(n).unwrap_or(f64::NAN);
    if is_input_delay_profile(n)
        || n == f64::from(INPUT_DELAY_MATCH_OFFLINE)
        || INPUT_DELAY_FRAMES.iter().any(|allowed| f64::from(*allowed) == frames)
    {
        n as i32
    } else {
        INPUT_DELAY_NORMAL
    }
}

/// The offline input delay (Settings > Game > Input Delay's "Offline" switch, `offlineInputDelay`, on by default):
/// offline play (the menus, Training, Subspace, Versus, Project Punch, Other Games' Play offline) gets a delay on this
/// PC's controllers so practice feels like the player's online games (card 1295). Dolphin adds the
/// frames `offlineDelayFrames` gives (Dolphin.ini `[Online] OfflineInputDelay`, input-delay.json `offlineDelay`) and
/// none while anything online runs.
///
/// Offline play already feels like an online game at 1 frame: offline, Brawl's pad thread reads the controller a field
/// before the frame uses it (17.5 ms), as the loop top's read at 1 frame does online (17.6-17.9 ms with the host
/// decode; docs/input-latency.md). So offline adds a frame less than the online delay it matches. Measured for P+ in
/// our Dolphin; Other Games' sessions not.
pub const OFFLINE_FEELS_LIKE_FRAMES: i32 = 1;

/// The frames an Automatic profile plays at a low ping (under 90 ms, 74% of Normal's 1v1 games): Aggressive and Normal
/// 1, Smooth 2. What offline matches for a player on Automatic who has played no online game yet.
pub fn profile_usual_frames(profile: i32) -> i32 {
    if profile == INPUT_DELAY_SMOOTH {
        2
    } else {
        1
    }
}

/// The online delay offline play matches, in frames: a Fixed setting's own (Match Offline's for the picture,
/// `interpolates`); on Automatic, the delay of the player's last online game (`lastOnline`, from game-status.json),
/// else the profile's usual. Interpolate's frame needs no making up: offline shows it too.
pub fn online_frames_to_match(input_delay: impl Into<f64>, last_online: Option<f64>, interpolates: bool) -> i32 {
    let input_delay = input_delay.into();
    if let Some(fixed) = input_delay_frames(input_delay_for_game(input_delay, interpolates)) {
        return fixed;
    }
    if let Some(last_online) = last_online {
        if js::is_integer(last_online) && (0.0..=9.0).contains(&last_online) {
            return last_online as i32;
        }
    }
    profile_usual_frames(normalize_input_delay_number(input_delay))
}

/// The frames Dolphin adds offline: none with the switch off, else what makes offline feel like `onlineFramesToMatch`.
pub fn offline_delay_frames(input_delay: impl Into<f64>, offline_on: bool, last_online: Option<f64>, interpolates: bool) -> i32 {
    if offline_on {
        (online_frames_to_match(input_delay, last_online, interpolates) - OFFLINE_FEELS_LIKE_FRAMES).max(0)
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn normalized(values: &[Value]) -> Vec<i32> {
        values.iter().map(normalize_input_delay).collect()
    }

    #[test]
    fn keeps_the_frames_from_the_settings_file_or_dolphin_ini() {
        assert_eq!(normalized(&[json!(-3), json!(1), json!(2), json!(3), json!(4), json!(8)]), [-3, 1, 2, 3, 4, 8]);
        assert_eq!(normalized(&[json!("-3"), json!("1"), json!("2"), json!("3"), json!("4"), json!("8")]), [-3, 1, 2, 3, 4, 8]);
    }

    #[test]
    fn keeps_the_profiles() {
        assert_eq!(
            normalized(&[json!(-1), json!(0), json!(-2)]),
            [INPUT_DELAY_AGGRESSIVE, INPUT_DELAY_NORMAL, INPUT_DELAY_SMOOTH]
        );
        assert_eq!(normalized(&[json!("-1"), json!("0"), json!("-2")]), [-1, 0, -2]);
    }

    #[test]
    fn makes_anything_else_normal() {
        // (undefined and NaN have no JSON form: a setting that is not there is null here.)
        for v in [json!(9), json!(-5), json!(2.5), json!(""), json!("auto"), json!("1.5"), Value::Null] {
            assert_eq!(normalize_input_delay(&v), INPUT_DELAY_NORMAL, "{v}");
        }
        assert_eq!(normalize_input_delay_number(f64::NAN), INPUT_DELAY_NORMAL);
    }

    #[test]
    fn is_kept_as_itself_a_fixed_setting() {
        assert_eq!(normalize_input_delay(&json!(-4)), INPUT_DELAY_MATCH_OFFLINE);
        assert_eq!(normalize_input_delay(&json!("-4")), INPUT_DELAY_MATCH_OFFLINE);
        assert!(!is_input_delay_profile(INPUT_DELAY_MATCH_OFFLINE));
    }

    #[test]
    fn plays_2_frames_1_where_emissaryrecomp_interpolates() {
        assert_eq!(match_offline_frames(false), 2);
        assert_eq!(match_offline_frames(true), 1);
        assert_eq!(input_delay_for_game(INPUT_DELAY_MATCH_OFFLINE, false), 2);
        assert_eq!(input_delay_for_game(INPUT_DELAY_MATCH_OFFLINE, true), 1);
    }

    #[test]
    fn leaves_every_other_setting_as_it_is_interpolating_or_not() {
        for v in [-3, -2, -1, 0, 1, 2, 3, 8] {
            assert_eq!(input_delay_for_game(v, false), v);
            assert_eq!(input_delay_for_game(v, true), v);
        }
    }

    #[test]
    fn is_what_a_2_stored_before_it_became_its_own_setting_was() {
        crate::assert_json_eq!(split_match_offline(Some(&json!(2))), Some(json!(INPUT_DELAY_MATCH_OFFLINE)));
        assert_eq!(split_match_offline(None), None);
        for v in [-3, -2, -1, 0, 1, 3, 8] {
            crate::assert_json_eq!(split_match_offline(Some(&json!(v))), Some(json!(v)));
        }
    }

    #[test]
    fn offline_matches_the_frames_it_plays() {
        assert_eq!(online_frames_to_match(INPUT_DELAY_MATCH_OFFLINE, Some(4.0), false), 2);
        assert_eq!(online_frames_to_match(INPUT_DELAY_MATCH_OFFLINE, Some(4.0), true), 1);
        assert_eq!(offline_delay_frames(INPUT_DELAY_MATCH_OFFLINE, true, None, false), 1);
        assert_eq!(offline_delay_frames(INPUT_DELAY_MATCH_OFFLINE, true, None, true), 0);
        assert_eq!(offline_delay_frames(input_delay_from_frames(3), true, None, true), 2);
    }

    #[test]
    fn tells_automatics_profiles_from_fixeds_frames() {
        assert_eq!([-1, 0, -2].map(is_input_delay_profile), [true, true, true]);
        assert_eq!([-3, 1, 4, 8].map(is_input_delay_profile), [false, false, false, false]);
    }

    #[test]
    fn stores_0_frames_as_3_as_0_is_normal() {
        assert_eq!(input_delay_from_frames(0), INPUT_DELAY_ZERO_FRAMES);
        assert_eq!(
            [0, 1, 2, 8].map(input_delay_from_frames).map(input_delay_frames),
            [Some(0), Some(1), Some(2), Some(8)]
        );
        assert_eq!([-1, 0, -2].map(input_delay_frames), [None, None, None]);
    }

    #[test]
    fn matches_a_fixed_delay_a_frame_less_since_offline_already_plays_like_1_frame() {
        assert_eq!([0, 1, 2, 3, 8].map(|f| online_frames_to_match(input_delay_from_frames(f), None, false)), [0, 1, 2, 3, 8]);
        assert_eq!(
            [0, 1, 2, 3, 8].map(|f| offline_delay_frames(input_delay_from_frames(f), true, Some(5.0), false)),
            [0, 0, 1, 2, 7]
        );
    }

    #[test]
    fn on_automatic_matches_the_last_online_game_else_the_profiles_usual() {
        assert_eq!(online_frames_to_match(INPUT_DELAY_NORMAL, Some(3.0), false), 3);
        assert_eq!(offline_delay_frames(INPUT_DELAY_NORMAL, true, Some(3.0), false), 2);
        assert_eq!(online_frames_to_match(INPUT_DELAY_NORMAL, None, false), 1);
        assert_eq!(online_frames_to_match(INPUT_DELAY_AGGRESSIVE, None, false), 1);
        assert_eq!(online_frames_to_match(INPUT_DELAY_SMOOTH, None, false), 2);
        assert_eq!(offline_delay_frames(INPUT_DELAY_SMOOTH, true, None, false), 1);
        assert_eq!(online_frames_to_match(INPUT_DELAY_NORMAL, Some(12.0), false), 1);
    }

    #[test]
    fn adds_nothing_with_the_switch_off() {
        assert_eq!(offline_delay_frames(input_delay_from_frames(4), false, Some(4.0), false), 0);
        assert_eq!(offline_delay_frames(INPUT_DELAY_NORMAL, false, Some(4.0), false), 0);
    }

    /// tests/golden/input_delay.json: every function on stored values of every kind.
    #[test]
    fn golden_input_delay() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/input_delay.json")).unwrap();
        let normalize = golden["normalizeInputDelay"].as_array().unwrap();
        for case in normalize {
            crate::assert_json_eq!(json!(normalize_input_delay(&case["value"])), case["out"], "{case}");
            crate::assert_json_eq!(split_match_offline(Some(&case["value"])).unwrap(), case["split"], "{case}");
        }
        let numbers = golden["numbers"].as_array().unwrap();
        for case in numbers {
            let n = case["n"].as_f64().unwrap();
            crate::assert_json_eq!(json!(is_input_delay_profile(n)), case["isInputDelayProfile"], "{case}");
            crate::assert_json_eq!(json!(input_delay_for_game(n, false)), case["forGame"], "{case}");
            crate::assert_json_eq!(json!(input_delay_for_game(n, true)), case["forGameInterpolating"], "{case}");
            if js::is_integer(n) && n.abs() < 1e9 {
                crate::assert_json_eq!(json!(input_delay_frames(n as i32)), case["inputDelayFrames"], "{case}");
                crate::assert_json_eq!(json!(input_delay_from_frames(n as i32)), case["inputDelayFromFrames"], "{case}");
                crate::assert_json_eq!(json!(profile_usual_frames(n as i32)), case["profileUsualFrames"], "{case}");
            }
        }
        let offline = golden["offline"].as_array().unwrap();
        for case in offline {
            let n = case["inputDelay"].as_f64().unwrap();
            let last = case["lastOnline"].as_f64();
            let interpolates = case["interpolates"].as_bool().unwrap();
            crate::assert_json_eq!(json!(online_frames_to_match(n, last, interpolates)), case["onlineFramesToMatch"], "{case}");
            crate::assert_json_eq!(json!(offline_delay_frames(n, true, last, interpolates)), case["offlineOn"], "{case}");
            crate::assert_json_eq!(json!(offline_delay_frames(n, false, last, interpolates)), case["offlineOff"], "{case}");
        }
        assert!(normalize.len() >= 70 && numbers.len() >= 25 && offline.len() >= 600, "{} {} {}", normalize.len(), numbers.len(), offline.len());
    }
}
