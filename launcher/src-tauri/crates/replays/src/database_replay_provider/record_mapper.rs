//! (launcher/src/replays/database_replay_provider/record_mapper.ts)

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
        },
    }
}
