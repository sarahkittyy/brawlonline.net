use ppo_database::repositories::GameAndFileRecord;
use ppo_database::schema::PlayerRecord;

use ppo_common::node_path;
use crate::types::{FileResult, GameInfo, PlayerInfo};

fn map_player_record_to_player_info(player: &PlayerRecord) -> PlayerInfo {
    PlayerInfo {
        player_index: player.port - 1,
        port: player.port,
        kind: player.r#type,
        character_id: player.character_id,
        character_color: player.character_color,
        team_id: player.team_id,
        is_winner: player.is_winner.is_some_and(|won| won != 0),
        connect_code: player.connect_code.clone(),
        display_name: player.display_name.clone(),
        tag: player.tag.clone(),
        start_stocks: player.start_stocks,
        user_id: player.user_id.clone().filter(|uid| !uid.is_empty()),
    }
}

pub fn map_game_record_to_file_result(game_and_file_record: &GameAndFileRecord, player_records: &[PlayerRecord]) -> FileResult {
    let full_path = node_path::resolve(&[&game_and_file_record.folder, &game_and_file_record.name]);
    FileResult {
        id: game_and_file_record.file_id.to_string(),
        file_name: game_and_file_record.name.clone(),
        full_path,
        game: GameInfo {
            players: player_records.iter().map(map_player_record_to_player_info).collect(),
            is_teams: game_and_file_record.is_teams != 0,
            stage_id: game_and_file_record.stage,
            start_time: game_and_file_record.start_time.clone(),
            platform: game_and_file_record.platform.clone(),
            console_nickname: game_and_file_record.console_nickname.clone(),
            mode: game_and_file_record.mode,
            last_frame: game_and_file_record.last_frame,
            timer_type: game_and_file_record.timer_type,
            starting_timer_seconds: game_and_file_record.starting_timer_secs,
            pplus_release: game_and_file_record.pplus_release.clone(),
            game_build: game_and_file_record.game_build.clone(),
            session_id: game_and_file_record.session_id.clone().filter(|id| !id.is_empty()),
            game_number: game_and_file_record.session_id.as_deref().filter(|id| !id.is_empty()).map(|_| game_and_file_record.game_number),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(session_id: Option<&str>, game_number: i64) -> GameAndFileRecord {
        GameAndFileRecord {
            _id: 1,
            folder: "replays".into(),
            name: "a.brep".into(),
            size_bytes: 1,
            birth_time: None,
            file_id: 7,
            is_ranked: 1,
            is_teams: 0,
            stage: Some(1),
            start_time: None,
            platform: None,
            console_nickname: None,
            mode: None,
            last_frame: None,
            timer_type: None,
            starting_timer_secs: None,
            session_id: session_id.map(str::to_string),
            game_number,
            tiebreak_number: 0,
            pplus_release: None,
            game_build: None,
        }
    }

    fn player(user_id: Option<&str>) -> PlayerRecord {
        PlayerRecord {
            _id: 1,
            game_id: 1,
            port: 1,
            r#type: Some(0),
            character_id: Some(9),
            character_color: Some(0),
            team_id: None,
            is_winner: Some(1),
            start_stocks: Some(3),
            connect_code: Some("ORAN#1".into()),
            display_name: Some("Orange".into()),
            tag: None,
            user_id: user_id.map(str::to_string),
        }
    }

    /// Matches & Replays groups a set's games by the match id and orders them by their number; the player's account
    /// says which side is the player's.
    #[test]
    fn a_game_carries_its_match_and_number_and_the_players_accounts() {
        let file = map_game_record_to_file_result(&game(Some("mode.ranked-7"), 2), &[player(Some("uid-1"))]);
        assert_eq!(file.game.session_id.as_deref(), Some("mode.ranked-7"));
        assert_eq!(file.game.game_number, Some(2));
        assert_eq!(file.game.players[0].user_id.as_deref(), Some("uid-1"));
        let json = serde_json::to_value(&file).unwrap();
        assert_eq!(json["game"]["sessionId"], "mode.ranked-7");
        assert_eq!(json["game"]["gameNumber"], 2);
        assert_eq!(json["game"]["players"][0]["userId"], "uid-1");
    }

    /// A game of no match (and a player of no account) leaves the keys out, as the page had them before.
    #[test]
    fn no_match_and_no_account_leave_the_keys_out() {
        for session in [None, Some("")] {
            let json = serde_json::to_value(map_game_record_to_file_result(&game(session, 1), &[player(Some(""))])).unwrap();
            assert!(json["game"].get("sessionId").is_none());
            assert!(json["game"].get("gameNumber").is_none());
            assert!(json["game"]["players"][0].get("userId").is_none());
        }
    }
}
