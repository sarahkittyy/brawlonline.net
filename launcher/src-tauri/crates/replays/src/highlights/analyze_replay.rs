//! A replay's highlights and clips, from its timeline.

use super::detect_highlights::{find_conversions, is_highlight, Conversion, DetectOptions, DETECTOR_VERSION};
use super::lrz_clips::find_lrz_clips;
use super::strings::FoundString;
use super::replay_frames::{read_timeline, ReadTimelineError, Timeline};
use super::types::{Form, HighlightPlayer, Keys, ReplayClip, ReplayHighlight, ReplayHighlights, StockChange};
use crate::js::{math_round, sort_by_number};

/// A highlight plays from 1.5 s before its first hit to 1 s after the string (a KO: after the stock is lost).
pub const PRE_FRAMES: usize = 90;
pub const POST_FRAMES: usize = 60;

/// Whose L+R+Z presses count: the recording player's only (the default), or every player's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipPlayers {
    Local,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalyzeOptions {
    /// Find highlights (Settings > Clips: "Disable automatic highlight detection" turns it off).
    pub highlights: bool,
    /// Find L+R+Z clips.
    pub clips: bool,
    pub clip_players: ClipPlayers,
    /// The clip hotkey's buttons (common/clip_hotkey; L+R+Z when not given).
    pub clip_buttons: Option<u32>,
}

// Zelda and Sheik, the one pair of forms a P+ player switches between in a game (Down-B; P+'s Pokémon
// and Samus don't switch): their gmCharacterKind (the replay's characterId) and the live fighter's
// ftKind (Timeline.kind; docs/brawl-memory-map.md, harness brawl.py FT_KIND).
const ZELDA: i64 = 0x0e;
const SHEIK: i64 = 0x0f;
const FT_ZELDA: u32 = 0x0d;
const FT_SHEIK: u32 = 0x0e;

/// A player picked Zelda or Sheik (so a highlight of theirs may show the other: forms_during).
pub fn has_forms(character_id: i64) -> bool {
    character_id == ZELDA || character_id == SHEIK
}

/// The players (all of them: a teams row shows teammates too) who were their other form for most
/// of the timeline's frames `from` to `to`, with that form's characterId (ReplayHighlight.forms).
pub fn forms_during(t: &Timeline, from: i64, to: i64) -> Vec<Form> {
    let mut out = Vec::new();
    for (i, player) in t.players.iter().enumerate() {
        if !has_forms(player.character_id) {
            continue;
        }
        let kind = &t.kind[i];
        let mut zelda = 0;
        let mut sheik = 0;
        let mut f = from.max(0);
        while f <= to.min(t.frames as i64 - 1) {
            if kind[f as usize] == FT_ZELDA {
                zelda += 1;
            } else if kind[f as usize] == FT_SHEIK {
                sheik += 1;
            }
            f += 1;
        }
        let shown = if sheik > zelda {
            SHEIK
        } else if zelda > sheik {
            ZELDA
        } else {
            player.character_id
        };
        if shown != player.character_id {
            out.push(Form { port: player.port, character_id: shown });
        }
    }
    out
}

/// Each player's stocks at the first frame, then on each frame they change (game order).
fn stock_changes(t: &Timeline) -> Vec<StockChange> {
    let mut out = Vec::new();
    for (i, player) in t.players.iter().enumerate() {
        let stocks = &t.stocks[i];
        for f in 0..t.frames {
            if f == 0 || stocks[f] != stocks[f - 1] {
                out.push(StockChange { frame: t.first_frame + f as i64, port: player.port, stocks: stocks[f] as i64 });
            }
        }
    }
    out.sort_by(|a, b| a.frame.cmp(&b.frame).then(a.port.cmp(&b.port)));
    out
}

pub fn analyze_timeline(t: &Timeline, options: &AnalyzeOptions) -> ReplayHighlights {
    let port = |index: usize| t.players[index].port;
    let last = t.frames as i64 - 1;
    let row = |c: &Conversion| {
        let first_hit = c.hits[0].frame as i64;
        let forms = forms_during(t, first_hit, c.end_frame as i64);
        ReplayHighlight {
            kind: "highlight".into(),
            attacker_port: port(c.attacker.max(0) as usize),
            victim_port: port(c.victim),
            first_hit_frame: t.first_frame + first_hit,
            start_frame: t.first_frame + (first_hit - PRE_FRAMES as i64).max(1),
            end_frame: t.first_frame + (c.end_frame as i64 + POST_FRAMES as i64).min(last),
            kill: c.kill,
            forms: if forms.is_empty() { None } else { Some(forms) },
            score: math_round(c.score * 100.0) / 100.0,
        }
    };
    let (highlights, strings) = if options.highlights {
        let mut found = find_conversions(t, DetectOptions::default());
        // (Two moves or more, and the zero-to-deaths of one: a single hit is no string.)
        let strings = found
            .iter()
            .filter(|c| c.moves >= 2 || is_highlight(c))
            .map(|c| FoundString {
                highlight: row(c),
                moves: c.moves as i64,
                move_kinds: c.move_kinds as i64,
                damage: c.damage,
                start_percent: c.start_percent,
                densest_moves_1s: c.densest_moves_1s as i64,
                inputs_per_s: c.attacker_inputs_per_s,
                whiffs: c.whiffs as i64,
            })
            .collect();
        found.retain(is_highlight);
        sort_by_number(&mut found, |a, b| b.score - a.score);
        (found.iter().map(row).collect(), strings)
    } else {
        (Vec::new(), Vec::new())
    };
    let clip_players: Vec<usize> = match options.clip_players {
        ClipPlayers::All => t.players.iter().map(|p| p.index).collect(),
        ClipPlayers::Local => t.players.iter().filter(|p| p.local).map(|p| p.index).collect(),
    };
    let clips = if options.clips {
        find_lrz_clips(t, &clip_players, options.clip_buttons)
            .iter()
            .map(|c| ReplayClip {
                kind: "clip".into(),
                port: port(c.player),
                frame: t.first_frame + c.frame as i64,
                start_frame: t.first_frame + c.start as i64,
                end_frame: t.first_frame + c.end as i64,
            })
            .collect()
    } else {
        Vec::new()
    };
    ReplayHighlights {
        detector_version: DETECTOR_VERSION,
        stage_id: Some(t.stage_id),
        game_build: Some(t.game_build.clone()),
        stocks: Some(stock_changes(t)),
        players: t
            .players
            .iter()
            .map(|p| HighlightPlayer {
                port: p.port,
                display_name: p.display_name.clone(),
                connect_code: p.connect_code.clone(),
                character_id: p.character_id,
                costume: p.costume,
                team_id: p.team_id,
            })
            .collect(),
        is_teams: t.is_teams,
        recorder_port: Some(t.recorder_port),
        highlights,
        clips,
        error: None,
        keys: Keys::Analyzed,
        stored: None,
        strings,
    }
}

pub fn analyze_replay(full_path: &str, options: &AnalyzeOptions) -> Result<ReplayHighlights, ReadTimelineError> {
    let mut timeline = read_timeline(full_path)?;
    // A spectated game's recorder is the player who streamed it: nobody in it is this launcher's player, so none of
    // its strings are "mine" and the streamer's presses of the clip hotkey are no clips of ours.
    if super::manual_clips::is_spectated_file(full_path) {
        timeline.recorder_port = None;
        for player in &mut timeline.players {
            player.local = false;
        }
    }
    Ok(analyze_timeline(&timeline, options))
}
