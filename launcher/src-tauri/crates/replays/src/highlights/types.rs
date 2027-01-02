//! A replay's highlights and L+R+Z clips, as the stats page lists them (highlight_service.rs finds
//! and caches them). Frames are the replay's (session frames, as playback seeks): `startFrame` to
//! `endFrame` is what plays.
//!
//! The page's copy of these types is launcher/src/replays/highlights/types.ts.

use super::strings::FoundString;
use crate::js;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

/// A field that is left out, `null`, or has a value (`name?: T | null`): `None`, `Some(None)`, `Some(Some(v))`.
pub type Optional<T> = Option<Option<T>>;

/// Reads a field that is there as `Some(..)`, also when it is `null` (with `#[serde(default)]` for
/// a field that is not there).
pub fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightPlayer {
    /// 1-4
    pub port: i64,
    pub display_name: String,
    pub connect_code: String,
    pub character_id: i64,
    pub costume: i64,
    pub team_id: Option<i64>,
}

/// A player who was their other form for most of a string, with that form's characterId.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Form {
    pub port: i64,
    pub character_id: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayHighlight {
    /// "highlight"
    pub kind: String,
    /// The attacker (the player with most of the string's damage) and the victim, as ports.
    pub attacker_port: i64,
    pub victim_port: i64,
    pub first_hit_frame: i64,
    pub start_frame: i64,
    pub end_frame: i64,
    pub kill: bool,
    /// The players who were their other form for most of the string (a Zelda who was Sheik, a Sheik who
    /// was Zelda), with that form's characterId, so the row shows who did it (bug report #323); none
    /// for everyone else. Results cached before detector version 7 have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forms: Option<Vec<Form>>,
    /// Private (DESIGN.md): only used to sort. (NaN or infinite from a damaged replay's numbers:
    /// `null` once it has been through the cache's JSON.)
    #[serde(serialize_with = "js::ser_f64", deserialize_with = "number_or_nan")]
    pub score: f64,
}

fn number_or_nan<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(deserializer)?.unwrap_or(f64::NAN))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayClip {
    /// "clip"
    pub kind: String,
    /// Who held L+R+Z.
    pub port: i64,
    /// When the hold was complete.
    pub frame: i64,
    pub start_frame: i64,
    pub end_frame: i64,
}

/// A player's stock count from `frame` on (the game's first frame, then each change).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockChange {
    pub frame: i64,
    pub port: i64,
    pub stocks: i64,
}

/// A replay's highlights and clips.
///
/// It reaches the page and the highlight cache as JSON with its keys in a fixed order (the stored
/// cache has it), and the two places that make one write them in different orders: a replay that was
/// looked at ([`Keys::Analyzed`]), and "nothing here" or "could not be read" ([`Keys::Empty`]). One
/// read back from the cache is passed on as it was stored (`stored`), with whatever an older launcher
/// wrote in it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayHighlights {
    pub detector_version: i64,
    pub players: Vec<HighlightPlayer>,
    pub is_teams: bool,
    /// The stage id (its game's: @common/game_stages), as the replay's INFO; null when it doesn't say.
    #[serde(default, deserialize_with = "present")]
    pub stage_id: Optional<i64>,
    /// The build it was played on (INFO's `gameBuild`, "<folder>:<hash>"): the game whose stage it names. Null for none
    /// (Project+'s); results cached before it was kept get it from the replay's header as they are read.
    #[serde(default, deserialize_with = "present")]
    pub game_build: Optional<String>,
    /// Everyone's stocks through the game (a row shows them at its start: stocksAt).
    #[serde(default)]
    pub stocks: Option<Vec<StockChange>>,
    /// This machine's player (the replay's recorder), whose highlights are "mine" in Replays >
    /// Highlights; null when the replay doesn't say. (Results cached before it was kept get it from
    /// the replay's header as they are read: highlight_service.rs.)
    #[serde(default, deserialize_with = "present")]
    pub recorder_port: Optional<i64>,
    /// Sorted by score, best first.
    pub highlights: Vec<ReplayHighlight>,
    /// In game order.
    pub clips: Vec<ReplayClip>,
    /// Why nothing could be found (an older replay without fighter memory, a damaged file).
    #[serde(default)]
    pub error: Option<String>,
    #[serde(skip)]
    pub keys: Keys,
    /// The cache's JSON this was read from: what is passed on.
    #[serde(skip)]
    pub stored: Option<Map<String, Value>>,
    /// Every string found, for the Highlights tab's filter (strings.rs keeps them): not the page's, nor the cache's.
    #[serde(skip)]
    pub strings: Vec<FoundString>,
}

/// The order of a [`ReplayHighlights`]'s keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keys {
    /// analyze_replay.rs `analyze_timeline`: detectorVersion, stageId, gameBuild, stocks, players,
    /// isTeams, recorderPort, highlights, clips.
    #[default]
    Analyzed,
    /// highlight_service.rs `empty`: detectorVersion, players, isTeams, highlights, clips, then
    /// `error` when there is one.
    Empty,
}

impl ReplayHighlights {
    /// A result with nothing found.
    pub fn empty(detector_version: i64) -> Self {
        ReplayHighlights {
            detector_version,
            players: Vec::new(),
            is_teams: false,
            stage_id: None,
            game_build: None,
            stocks: None,
            recorder_port: None,
            highlights: Vec::new(),
            clips: Vec::new(),
            error: None,
            keys: Keys::Empty,
            stored: None,
            strings: Vec::new(),
        }
    }

    /// `JSON.parse(text) as ReplayHighlights` of the cache's row: `None` when it is not one.
    pub fn from_stored(text: &str) -> Option<Self> {
        let Value::Object(stored) = serde_json::from_str::<Value>(text).ok()? else {
            return None;
        };
        let mut result: ReplayHighlights = serde_json::from_value(Value::Object(stored.clone())).ok()?;
        result.stored = Some(stored);
        Some(result)
    }

    /// `JSON.stringify(result)`: the highlight cache's `result`.
    pub fn to_json(&self) -> String {
        js::json_stringify(&serde_json::to_value(self).unwrap_or(Value::Null))
    }
}

impl Serialize for ReplayHighlights {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(stored) = &self.stored {
            return stored.serialize(serializer);
        }
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("detectorVersion", &self.detector_version)?;
        match self.keys {
            Keys::Analyzed => {
                map.serialize_entry("stageId", &self.stage_id.flatten())?;
                map.serialize_entry("gameBuild", &self.game_build.clone().flatten())?;
                map.serialize_entry("stocks", self.stocks.as_deref().unwrap_or(&[]))?;
                map.serialize_entry("players", &self.players)?;
                map.serialize_entry("isTeams", &self.is_teams)?;
                map.serialize_entry("recorderPort", &self.recorder_port.flatten())?;
                map.serialize_entry("highlights", &self.highlights)?;
                map.serialize_entry("clips", &self.clips)?;
            }
            Keys::Empty => {
                map.serialize_entry("players", &self.players)?;
                map.serialize_entry("isTeams", &self.is_teams)?;
                map.serialize_entry("highlights", &self.highlights)?;
                map.serialize_entry("clips", &self.clips)?;
            }
        }
        if let Some(error) = &self.error {
            map.serialize_entry("error", error)?;
        }
        map.end()
    }
}

/// A manual clip (docs/design/highlights.md §9): frames of a replay or a spectated game the player
/// chose on the playback Dolphin's seek bar (Clip, then "Save as highlight"). Kept in the settings
/// (`manualClips`) with what its rows show of the game, as the replay's highlights aren't always
/// found (a spectated game has fighter memory only once it was watched to its end).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualClip {
    /// The replay (a spectated game: its copy in <Root Replay Folder>/Spectated).
    pub path: String,
    #[serde(serialize_with = "js::ser_f64")]
    pub start_frame: f64,
    #[serde(serialize_with = "js::ser_f64")]
    pub end_frame: f64,
    /// When it was saved, and when the game was played (ISO).
    pub saved_at: String,
    pub date: String,
    pub players: Vec<HighlightPlayer>,
    pub is_teams: bool,
    pub recorder_port: Option<i64>,
    /// The replay's stage (clips saved before 2026-11-08 have none).
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub stage_id: Optional<i64>,
    /// The replay's build (ReplayHighlights `gameBuild`; clips saved before 2026-12-07 have none: Project+'s).
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub game_build: Optional<String>,
    /// Clipped while spectating.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spectated: Option<bool>,
    /// A spectated game's: the stream's file it was clipped from (a cache cleared at every start), as Dolphin named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// A manual clip as a row of the lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayManualClip {
    /// "manual"
    pub kind: String,
    #[serde(serialize_with = "js::ser_f64")]
    pub start_frame: f64,
    #[serde(serialize_with = "js::ser_f64")]
    pub end_frame: f64,
    pub saved_at: String,
}

/// An L+R+Z clip is of the last this many seconds before the hold (lrz_clips.rs).
pub const CLIP_BEFORE_SECONDS: i64 = 20;

/// What the stats page asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightsRequest {
    pub file_path: String,
}

/// A row the playback Dolphin plays: the replay from `startFrame` to `endFrame`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightPlayItem {
    pub path: String,
    pub start_frame: i64,
    pub end_frame: i64,
}

/// A star of [`HighlightListView`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightListMark {
    #[serde(serialize_with = "js::ser_f64")]
    pub start_frame: f64,
    #[serde(serialize_with = "js::ser_f64")]
    pub end_frame: f64,
    pub position: i64,
}

/// `HighlightListView["nav"]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightListNav {
    pub position: i64,
    pub total: i64,
    pub has_prev_replay: bool,
    pub has_next_replay: bool,
    /// `clips` false: a list of replays (the Replays tab's), << >> only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clips: Option<bool>,
}

/// What the playback Dolphin shows of the launcher's list (the page's highlight_playlist.ts, ReplayPlayback.h):
/// the list's highlights of the replay playing, as stars on the seek bar with their place in the list
/// (1-based), and "position/total  << < > >>" (whether there is a replay before or after this one).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HighlightListView {
    pub marks: Vec<HighlightListMark>,
    pub nav: HighlightListNav,
}

/// A replay's highlights in the Replays > Highlights tab: which replay, when it was played (ISO).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GameHighlights {
    pub path: String,
    pub date: String,
    pub highlights: ReplayHighlights,
}

/// The Highlights tab's fill: a replay done (`game` when it has any), and how many of all.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AllHighlightsEvent {
    /// (`{ game, done, total }` with `game` undefined for a replay without any.)
    #[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]
    pub game: Option<GameHighlights>,
    pub done: i64,
    pub total: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_written_with_its_makers_keys_in_order() {
        let mut empty = ReplayHighlights::empty(7);
        assert_eq!(empty.to_json(), r#"{"detectorVersion":7,"players":[],"isTeams":false,"highlights":[],"clips":[]}"#);
        empty.error = Some("the replay has no fighter memory".into());
        assert_eq!(
            empty.to_json(),
            r#"{"detectorVersion":7,"players":[],"isTeams":false,"highlights":[],"clips":[],"error":"the replay has no fighter memory"}"#
        );
        let analyzed = ReplayHighlights {
            stage_id: Some(Some(2)),
            game_build: Some(None),
            stocks: Some(vec![StockChange { frame: 0, port: 1, stocks: 3 }]),
            recorder_port: Some(Some(1)),
            highlights: vec![ReplayHighlight {
                kind: "highlight".into(),
                attacker_port: 1,
                victim_port: 2,
                first_hit_frame: 100,
                start_frame: 10,
                end_frame: 250,
                kill: false,
                forms: None,
                score: 12.0,
            }],
            keys: Keys::Analyzed,
            ..ReplayHighlights::empty(7)
        };
        assert_eq!(
            analyzed.to_json(),
            concat!(
                r#"{"detectorVersion":7,"stageId":2,"gameBuild":null,"stocks":[{"frame":0,"port":1,"stocks":3}],"players":[],"isTeams":false,"recorderPort":1,"#,
                r#""highlights":[{"kind":"highlight","attackerPort":1,"victimPort":2,"firstHitFrame":100,"startFrame":10,"endFrame":250,"kill":false,"score":12}],"clips":[]}"#
            )
        );
    }

    #[test]
    fn a_stored_result_is_passed_on_as_it_was_stored() {
        // An older launcher's row: no stage, no recorder, a key this launcher does not know.
        let text = r#"{"detectorVersion":6,"players":[],"isTeams":false,"highlights":[],"clips":[],"extra":1.5}"#;
        let result = ReplayHighlights::from_stored(text).unwrap();
        assert_eq!(result.recorder_port, None);
        assert_eq!(result.to_json(), text);
        assert_eq!(ReplayHighlights::from_stored(r#"{"recorderPort":null,"detectorVersion":7,"players":[],"isTeams":false,"highlights":[],"clips":[]}"#).unwrap().recorder_port, Some(None));
        assert!(ReplayHighlights::from_stored("[]").is_none());
        assert!(ReplayHighlights::from_stored("{}").is_none());
    }
}
