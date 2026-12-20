//! The input display (Settings > Game > Input Display; card 775): the player's controller drawn
//! over the game with what it holds, as streamers show their inputs. Off by default.
//!
//! Dolphin.ini `[Online] InputDisplay`, `InputDisplayX`, `InputDisplayY`, `InputDisplayWidth`: the
//! box's top-left corner and width in per mille of the game's picture; its height is half its
//! width. Online games show the player's own controller; replays and spectated games every
//! player's, and so do the videos rendered from replays, when Show in replays is on (`replays`;
//! not set: as `enabled`, as before there was one). The playback Dolphin's Dolphin.ini has that as
//! its `InputDisplay`. (Dolphin.ini's `InputDisplayEveryone`, not set by the launcher, shows every player's
//! online too: the harness's.) The game draws it with core/ui InputDisplayUI.cpp, whose layouts the
//! page's preview draws too (`INPUT_DISPLAY_LAYOUTS`, which only the page uses).

use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDisplaySettings {
    pub enabled: bool,
    /// The box's left edge, per mille of the game's width (0-1000).
    pub x: i32,
    /// The box's top edge, per mille of the game's height.
    pub y: i32,
    /// The box's width, per mille of the game's width.
    pub width: i32,
    /// Show in replays: replays, spectated games and rendered videos show it. `None`: as `enabled`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replays: Option<bool>,
}

impl InputDisplaySettings {
    /// Whether replays, spectated games and rendered videos show it.
    pub fn in_replays(&self) -> bool {
        self.replays.unwrap_or(self.enabled)
    }

    /// The setting as the game Play opens takes it (`enabled`).
    pub fn for_play(&self) -> InputDisplaySettings {
        InputDisplaySettings { replays: None, ..*self }
    }

    /// The setting as the playback Dolphin takes it: its `enabled` is Show in replays.
    pub fn for_replays(&self) -> InputDisplaySettings {
        InputDisplaySettings { enabled: self.in_replays(), replays: None, ..*self }
    }
}

/// core/ui's defaults (OnlineSettings.cpp): bottom left, a little over a fifth of the width.
pub const DEFAULT_INPUT_DISPLAY: InputDisplaySettings =
    InputDisplaySettings { enabled: false, x: 20, y: 760, width: 220, replays: None };
pub const INPUT_DISPLAY_MIN_WIDTH: i32 = 60;
pub const INPUT_DISPLAY_MAX_WIDTH: i32 = 600;

/// The box's height over its width (in pixels).
pub const INPUT_DISPLAY_ASPECT: f64 = 0.5;

/// `normalizeInputDisplay`'s default `pictureAspect`.
pub const DEFAULT_PICTURE_ASPECT: f64 = 16.0 / 9.0;

/// `normalizeInputDisplay(s)`: for a 16:9 picture.
pub fn normalize_input_display(s: &Value) -> InputDisplaySettings {
    normalize_input_display_for(s, DEFAULT_PICTURE_ASPECT)
}

/// A setting kept inside the picture as the game draws it: whole numbers, the width in its range,
/// the box not past the picture's right or bottom edge (`pictureAspect` = width / height).
///
/// `s` is the stored value, whatever it is (`null` for none); `picture_aspect` must be a number.
pub fn normalize_input_display_for(s: &Value, picture_aspect: f64) -> InputDisplaySettings {
    let d = DEFAULT_INPUT_DISPLAY;
    let field = |name: &str| s.as_object().and_then(|object| object.get(name));
    // A JSON number is always finite.
    let num = |v: Option<&Value>, def: i32| match v.and_then(Value::as_f64) {
        Some(n) if v.is_some_and(Value::is_number) => js::math_round(n),
        _ => f64::from(def),
    };
    let width = f64::from(INPUT_DISPLAY_MAX_WIDTH).min(f64::from(INPUT_DISPLAY_MIN_WIDTH).max(num(field("width"), d.width)));
    // The box's height in per mille of the picture's height.
    let height = js::math_round(width * INPUT_DISPLAY_ASPECT * picture_aspect);
    let x = (1000.0 - width).min(0f64.max(num(field("x"), d.x)));
    let y = 0f64.max(1000.0 - height).min(0f64.max(num(field("y"), d.y)));
    let enabled = match field("enabled") {
        Some(Value::Bool(v)) => *v,
        _ => d.enabled,
    };
    let replays = match field("replays") {
        Some(Value::Bool(v)) => Some(*v),
        _ => None,
    };
    InputDisplaySettings { enabled, x: x as i32, y: y as i32, width: width as i32, replays }
}

/// `input-display.json` (core: Online/InputView.h PollLauncherFile): the setting, for a running game.
pub const INPUT_DISPLAY_REQUEST_FILE: &str = "input-display.json";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn is_the_default_for_nothing_or_junk() {
        assert_eq!(normalize_input_display(&Value::Null), DEFAULT_INPUT_DISPLAY);
        // (NaN has no JSON form: a stored NaN reads back as null.)
        assert_eq!(normalize_input_display(&json!({ "x": null, "y": "3", "enabled": 1 })), DEFAULT_INPUT_DISPLAY);
    }

    #[test]
    fn keeps_the_width_in_its_range_and_the_box_inside_the_picture() {
        assert_eq!(normalize_input_display(&json!({ "width": 5 })).width, INPUT_DISPLAY_MIN_WIDTH);
        assert_eq!(normalize_input_display(&json!({ "width": 5000 })).width, INPUT_DISPLAY_MAX_WIDTH);
        // 300 wide: its height is 300 * 0.5 * 16/9 = 267 per mille of the picture's height.
        let boxed = normalize_input_display(&json!({ "x": 900, "y": 900, "width": 300 }));
        assert_eq!((boxed.x, boxed.y, boxed.width), (700, 733, 300));
        let clamped = normalize_input_display(&json!({ "x": -40, "y": -1, "width": 200.4 }));
        assert_eq!((clamped.x, clamped.y, clamped.width), (0, 0, 200));
        assert_eq!(
            normalize_input_display(&json!({ "enabled": true, "x": 10, "y": 20, "width": 250 })),
            InputDisplaySettings { enabled: true, x: 10, y: 20, width: 250, replays: None }
        );
    }

    #[test]
    fn show_in_replays_is_as_the_switch_until_it_is_set() {
        let on = normalize_input_display(&json!({ "enabled": true }));
        assert_eq!(on.replays, None);
        assert!(on.in_replays());
        assert!(!normalize_input_display(&json!({ "enabled": false })).in_replays());
        // Set: whatever the switch.
        let replays_only = normalize_input_display(&json!({ "enabled": false, "replays": true, "x": 40 }));
        assert_eq!(replays_only.replays, Some(true));
        let at = |enabled| InputDisplaySettings { enabled, x: 40, y: 760, width: 220, replays: None };
        assert_eq!(replays_only.for_replays(), at(true));
        assert_eq!(replays_only.for_play(), at(false));
        assert!(!normalize_input_display(&json!({ "enabled": true, "replays": false })).in_replays());
        assert_eq!(normalize_input_display(&json!({ "enabled": true, "replays": 1 })).replays, None);
        // Kept as stored (not written when it was never set).
        assert_eq!(serde_json::to_value(replays_only).unwrap()["replays"], json!(true));
        assert!(serde_json::to_value(on).unwrap().get("replays").is_none());
    }

    /// tests/golden/input_display.json: normalizeInputDisplay on stored values of every kind, at
    /// several picture shapes.
    #[test]
    fn golden_input_display() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/input_display.json")).unwrap();
        let cases = golden["normalizeInputDisplay"].as_array().unwrap();
        for case in cases {
            let got = match case.get("pictureAspect") {
                Some(aspect) => normalize_input_display_for(&case["s"], aspect.as_f64().unwrap()),
                None => normalize_input_display(&case["s"]),
            };
            assert_eq!(serde_json::to_string(&got).unwrap(), case["out"].to_string(), "{case}");
        }
        assert!(cases.len() >= 1000, "{} cases", cases.len());
        crate::assert_json_eq!(serde_json::to_value(DEFAULT_INPUT_DISPLAY).unwrap(), golden["constants"][0]["DEFAULT_INPUT_DISPLAY"]);
        crate::assert_json_eq!(json!(INPUT_DISPLAY_MIN_WIDTH), golden["constants"][0]["INPUT_DISPLAY_MIN_WIDTH"]);
        crate::assert_json_eq!(json!(INPUT_DISPLAY_MAX_WIDTH), golden["constants"][0]["INPUT_DISPLAY_MAX_WIDTH"]);
        crate::assert_json_eq!(json!(INPUT_DISPLAY_REQUEST_FILE), golden["constants"][0]["INPUT_DISPLAY_REQUEST_FILE"]);
    }
}
