//! launcher/src/replays/database_replay_provider/tests/game_ending.test.ts

use ppo_replays::database_replay_provider::game_ending_of;
use ppo_replays::replay_format::ReplayEnd;
use ppo_replays::types::GameEnding;

fn end(end_method: &str, winner_port: Option<i64>, draw: bool) -> ReplayEnd {
    ReplayEnd {
        end_method: end_method.to_string(),
        first_frame: 0,
        last_frame: 100,
        final_frame: 100,
        winner_port,
        draw,
        players: Vec::new(),
    }
}

#[test]
fn counts_a_game_with_a_winner_as_won_a_ranked_quits_too() {
    assert_eq!(game_ending_of(Some(&end("game", Some(1), false))), GameEnding::Won);
    assert_eq!(game_ending_of(Some(&end("quit", Some(2), false))), GameEnding::Won);
}

#[test]
fn tells_a_draw_a_quit_or_runback_and_a_desync_apart() {
    assert_eq!(game_ending_of(Some(&end("game", None, true))), GameEnding::Draw);
    assert_eq!(game_ending_of(Some(&end("quit", None, false))), GameEnding::Quit);
    assert_eq!(game_ending_of(Some(&end("quit-left", None, false))), GameEnding::Quit);
    assert_eq!(game_ending_of(Some(&end("runback", None, false))), GameEnding::Quit);
    assert_eq!(game_ending_of(Some(&end("desync", None, false))), GameEnding::Desync);
}

#[test]
fn calls_the_rest_unfinished_a_disconnect_a_stop_a_file_without_its_end() {
    assert_eq!(game_ending_of(Some(&end("disconnect", None, false))), GameEnding::Unfinished);
    assert_eq!(game_ending_of(Some(&end("stopped", None, false))), GameEnding::Unfinished);
    assert_eq!(game_ending_of(None), GameEnding::Unfinished);
}
