//! tests/player_repository_search.test.ts, case by case ("PlayerRepository.searchPlayers").

mod common;

use ppo_database::schema::{NewGame, NewPlayer};
use ppo_database::{Connection, FileRepository, GameRepository, PlayerRepository};

use common::{a_mock_file_with, a_mock_game_with, a_mock_player_with, init_test_db};

#[derive(Clone)]
struct Who {
    code: &'static str,
    name: &'static str,
    character: i64,
}

struct Games {
    db: Connection,
    n: usize,
}

impl Games {
    fn new() -> Self {
        Games { db: init_test_db(), n: 0 }
    }

    /// A game of these players (port 1, 2, ...) started at `start`.
    fn add_game(&mut self, start: &str, players: &[Who]) {
        let file = FileRepository::insert_file(&self.db, &a_mock_file_with("/replays", &format!("g{}.slp", self.n))).unwrap();
        self.n += 1;
        let game = GameRepository::insert_game(&self.db, &NewGame { start_time: Some(start.into()), ..a_mock_game_with(file._id) })
            .unwrap();
        let players: Vec<NewPlayer> = players
            .iter()
            .enumerate()
            .map(|(i, p)| NewPlayer {
                port: i as i64 + 1,
                connect_code: Some(p.code.into()),
                display_name: Some(p.name.into()),
                tag: Some(String::new()),
                character_id: Some(p.character),
                character_color: Some(0),
                ..a_mock_player_with(game._id)
            })
            .collect();
        PlayerRepository::insert_player(&self.db, &players).unwrap();
    }

    fn codes(&self, query: &str, limit: f64) -> Vec<String> {
        PlayerRepository::search_players(&self.db, query, limit).unwrap().into_iter().map(|p| p.connect_code).collect()
    }
}

fn sara(character: i64) -> Who {
    sara_named(character, "sarah")
}

fn sara_named(character: i64, name: &'static str) -> Who {
    Who { code: "SARA#694", name, character }
}

const IMPY: Who = Who { code: "IMPY#5", name: "IMPOSSIBLE", character: 22 };
const KOF: Who = Who { code: "TST#67", name: "KoF_comatoast", character: 27 };

#[test]
fn suggests_the_players_with_the_most_games_first_with_their_latest_name_and_most_played_character() {
    let mut games = Games::new();
    games.add_game("2026-11-01T10:00:00Z", &[sara_named(20, "old name"), IMPY]);
    games.add_game("2026-11-02T10:00:00Z", &[sara(20), IMPY]);
    games.add_game("2026-11-03T10:00:00Z", &[sara(7), KOF]);

    let all = PlayerRepository::search_players(&games.db, "", 8.0).unwrap();
    assert_eq!(
        all.iter().map(|p| (p.connect_code.as_str(), p.games)).collect::<Vec<_>>(),
        [("SARA#694", 3), ("IMPY#5", 2), ("TST#67", 1)]
    );
    assert_eq!(all[0].display_name.as_deref(), Some("sarah"));
    assert_eq!(all[0].character_id, Some(20));
}

#[test]
fn matches_the_code_or_the_name_in_any_case_and_a_percent_or_underscore_only_as_itself() {
    let mut games = Games::new();
    games.add_game("2026-11-01T10:00:00Z", &[sara(20), IMPY]);
    games.add_game("2026-11-02T10:00:00Z", &[sara(20), KOF]);

    assert_eq!(games.codes("comA", 8.0), ["TST#67"]);
    assert_eq!(games.codes("#5", 8.0), ["IMPY#5"]);
    assert_eq!(PlayerRepository::search_players(&games.db, "%", 8.0).unwrap(), []);
    assert_eq!(games.codes("f_c", 8.0), ["TST#67"]);
    assert_eq!(PlayerRepository::search_players(&games.db, "k_f", 8.0).unwrap(), []);
}

#[test]
fn leaves_out_players_without_a_connect_code_and_keeps_to_the_limit() {
    let mut games = Games::new();
    games.add_game("2026-11-01T10:00:00Z", &[sara(20), Who { code: "", name: "local", character: 1 }, IMPY, KOF]);

    let two = PlayerRepository::search_players(&games.db, "", 2.0).unwrap();
    assert_eq!(two.len(), 2);
    assert_eq!(PlayerRepository::search_players(&games.db, "local", 8.0).unwrap().len(), 0);
}
