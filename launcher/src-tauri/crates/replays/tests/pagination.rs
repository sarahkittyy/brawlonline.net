//! launcher/src/replays/database_replay_provider/tests/pagination.test.ts
//! (replay pagination integration tests)

use futures::FutureExt;
use ppo_database::repositories::{Direction, OrderField};
use ppo_database::schema::{NewFile, NewGame};
use ppo_database::{migrate_to_latest, Database, FileRepository, GameRepository};
use ppo_replays::database_replay_provider::DatabaseReplayProvider;
use ppo_replays::js_date;
use ppo_replays::types::SearchGamesResult;
use std::sync::Arc;

type Order = (OrderField, Option<Direction>);

/// The original's default: `{ field: "startTime", direction: "desc" }`.
const DEFAULT: Order = (OrderField::StartTime, Some(Direction::Desc));

struct Fixture {
    db: Database,
    provider: DatabaseReplayProvider,
}

/// `beforeEach`: init_test_db.ts (a database in memory with every migration) and a provider on it.
async fn fixture() -> Fixture {
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    let provider = DatabaseReplayProvider::new(db.clone(), None, Arc::new(|_| async { Ok(()) }.boxed()));
    Fixture { db, provider }
}

/// `new Date(year, month).toISOString()`.
fn month(year: i32, month: u32) -> Game {
    let tz = js_date::local_zone();
    Game::StartTime(js_date::to_iso_string(js_date::local_date(year as f64, month as f64, 1.0, 0.0, 0.0, &tz)))
}

enum Game {
    StartTime(Option<String>),
    LastFrame(Option<i64>),
}

impl Fixture {
    /// `addMockGame({ folder, name }, gameOpts)`: mocks.ts `aMockFileWith` and `aMockGameWith`.
    async fn add_mock_game(&self, folder: &str, name: &str, game: Game) {
        let file = NewFile { _id: None, folder: folder.into(), name: name.into(), size_bytes: Some(123), birth_time: None };
        self.db
            .call(move |db| {
                let file_id = FileRepository::insert_file(db, &file)?._id;
                let mut new_game = NewGame {
                    file_id,
                    is_teams: Some(0),
                    stage: Some(12),
                    start_time: None,
                    platform: Some("dolphin".into()),
                    console_nickname: Some("Wii".into()),
                    mode: Some(1),
                    last_frame: Some(123),
                    timer_type: Some(1),
                    starting_timer_secs: Some(480),
                    ..NewGame::default()
                };
                match game {
                    Game::StartTime(start_time) => new_game.start_time = start_time,
                    Game::LastFrame(last_frame) => new_game.last_frame = last_frame,
                }
                GameRepository::insert_game(db, &new_game).map(|_| ())
            })
            .await
            .unwrap();
    }

    async fn search(&self, folder: &str, limit: f64, continuation: Option<&str>, order_by: Order) -> SearchGamesResult {
        self.provider.search_replays(Some(folder), limit, continuation, order_by, &[], None).await.unwrap()
    }

    /// The three pages of five games, two at a time: the names of each, and a token after all but the last.
    async fn pages(&self, folder: &str, order_by: Order) -> [Vec<String>; 3] {
        let limit = 2.0;

        // Get the first 2
        let res1 = self.search(folder, limit, None, order_by).await;
        assert_eq!(res1.files.len(), 2);
        assert!(res1.continuation.is_some());

        // Get the next 2
        let res2 = self.search(folder, limit, res1.continuation.as_deref(), order_by).await;
        assert_eq!(res2.files.len(), 2);
        assert!(res2.continuation.is_some());

        // Get the last 1
        let res3 = self.search(folder, limit, res2.continuation.as_deref(), order_by).await;
        assert_eq!(res3.files.len(), 1);
        assert!(res3.continuation.is_none());

        [names(&res1), names(&res2), names(&res3)]
    }
}

fn names(result: &SearchGamesResult) -> Vec<String> {
    result.files.iter().map(|file| file.file_name.clone()).collect()
}

fn of(pages: [&[&str]; 3]) -> [Vec<String>; 3] {
    pages.map(|page| page.iter().map(|name| name.to_string()).collect())
}

#[tokio::test]
async fn should_return_no_continuation_when_all_results_are_fetched() {
    let f = fixture().await;
    let folder = "folder";
    f.add_mock_game(folder, "jan.slp", month(2023, 0)).await;
    f.add_mock_game(folder, "feb.slp", month(2023, 1)).await;
    f.add_mock_game(folder, "mar.slp", month(2023, 3)).await;
    f.add_mock_game(folder, "apr.slp", month(2023, 4)).await;
    f.add_mock_game(folder, "may.slp", month(2023, 5)).await;

    let res = f.search(folder, 5.0, None, DEFAULT).await;
    assert_eq!(res.files.len(), 5);
    assert!(res.continuation.is_none());

    let res2 = f.search(folder, 6.0, None, DEFAULT).await;
    assert_eq!(res2.files.len(), 5);
    assert!(res2.continuation.is_none());
}

// when sorting games by startTime

#[tokio::test]
async fn should_return_paged_results_in_reverse_chronological_order() {
    let f = fixture().await;
    let folder = "folder";
    f.add_mock_game(folder, "jan.slp", month(2023, 0)).await;
    f.add_mock_game(folder, "feb.slp", month(2023, 1)).await;
    f.add_mock_game(folder, "mar.slp", month(2023, 3)).await;
    f.add_mock_game(folder, "apr.slp", month(2023, 4)).await;
    f.add_mock_game(folder, "may.slp", month(2023, 5)).await;

    assert_eq!(f.pages(folder, DEFAULT).await, of([&["may.slp", "apr.slp"], &["mar.slp", "feb.slp"], &["jan.slp"]]));
}

#[tokio::test]
async fn should_return_null_start_times_at_the_end() {
    let f = fixture().await;
    let folder = "folder";
    f.add_mock_game(folder, "jan.slp", month(2023, 0)).await;
    f.add_mock_game(folder, "null_1.slp", Game::StartTime(None)).await;
    f.add_mock_game(folder, "mar.slp", month(2023, 3)).await;
    f.add_mock_game(folder, "null_2.slp", Game::StartTime(None)).await;
    f.add_mock_game(folder, "may.slp", month(2023, 5)).await;

    assert_eq!(f.pages(folder, DEFAULT).await, of([&["may.slp", "mar.slp"], &["jan.slp", "null_2.slp"], &["null_1.slp"]]));
}

#[tokio::test]
async fn should_support_sorting_by_reverse_chronological_order() {
    let f = fixture().await;
    let order_by = (OrderField::StartTime, Some(Direction::Asc));
    let folder = "folder";
    f.add_mock_game(folder, "jan.slp", month(2023, 0)).await;
    f.add_mock_game(folder, "null_1.slp", Game::StartTime(None)).await;
    f.add_mock_game(folder, "mar.slp", month(2023, 3)).await;
    f.add_mock_game(folder, "null_2.slp", Game::StartTime(None)).await;
    f.add_mock_game(folder, "may.slp", month(2023, 5)).await;

    assert_eq!(f.pages(folder, order_by).await, of([&["null_1.slp", "null_2.slp"], &["jan.slp", "mar.slp"], &["may.slp"]]));
}

// when sorting games by lastFrame

#[tokio::test]
async fn should_return_paged_results_for_the_longest_games_first() {
    let f = fixture().await;
    let order_by = (OrderField::LastFrame, None);
    let folder = "folder";
    f.add_mock_game(folder, "1.slp", Game::LastFrame(Some(100))).await;
    f.add_mock_game(folder, "2.slp", Game::LastFrame(Some(200))).await;
    f.add_mock_game(folder, "3.slp", Game::LastFrame(Some(200))).await;
    f.add_mock_game(folder, "4.slp", Game::LastFrame(Some(400))).await;
    f.add_mock_game(folder, "5.slp", Game::LastFrame(Some(500))).await;

    assert_eq!(f.pages(folder, order_by).await, of([&["5.slp", "4.slp"], &["3.slp", "2.slp"], &["1.slp"]]));
}

#[tokio::test]
async fn should_return_null_last_frame_games_at_the_end() {
    let f = fixture().await;
    let order_by = (OrderField::LastFrame, None);
    let folder = "folder";
    f.add_mock_game(folder, "1.slp", Game::LastFrame(Some(100))).await;
    f.add_mock_game(folder, "null_1.slp", Game::LastFrame(None)).await;
    f.add_mock_game(folder, "3.slp", Game::LastFrame(Some(300))).await;
    f.add_mock_game(folder, "null_2.slp", Game::LastFrame(None)).await;
    f.add_mock_game(folder, "5.slp", Game::LastFrame(Some(300))).await;

    assert_eq!(f.pages(folder, order_by).await, of([&["5.slp", "3.slp"], &["1.slp", "null_2.slp"], &["null_1.slp"]]));
}

#[tokio::test]
async fn should_support_sorting_by_shortest_game_first() {
    let f = fixture().await;
    let order_by = (OrderField::LastFrame, Some(Direction::Asc));
    let folder = "folder";
    f.add_mock_game(folder, "1.slp", Game::LastFrame(Some(100))).await;
    f.add_mock_game(folder, "null_1.slp", Game::LastFrame(None)).await;
    f.add_mock_game(folder, "3.slp", Game::LastFrame(Some(300))).await;
    f.add_mock_game(folder, "null_2.slp", Game::LastFrame(None)).await;
    f.add_mock_game(folder, "5.slp", Game::LastFrame(Some(300))).await;

    assert_eq!(f.pages(folder, order_by).await, of([&["null_1.slp", "null_2.slp"], &["1.slp", "3.slp"], &["5.slp"]]));
}
