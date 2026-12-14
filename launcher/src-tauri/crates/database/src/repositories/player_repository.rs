use indexmap::IndexMap;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::error::DatabaseError;
use crate::schema::{NewPlayer, PlayerRecord};
use crate::sqlite::{self, Param, Statement};

use super::file_repository::insert_returning_all;

// SQLite has a limit of 999 parameters per query
const SQLITE_PARAM_LIMIT_BATCH_SIZE: usize = 500;

// TODO(port): use ppo_common::chunk::chunk (src/common/chunk.ts) once that crate is in the tree.
fn chunk<T: Clone>(items: &[T], chunk_size: usize) -> Vec<Vec<T>> {
    if chunk_size == 0 {
        return Vec::new();
    }
    items.chunks(chunk_size).map(<[T]>::to_vec).collect()
}

/// A player of the replays (by connect code): the name and character of their most games.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayPlayerRecord {
    pub connect_code: String,
    pub games: i64,
    pub display_name: Option<String>,
    pub character_id: Option<i64>,
    pub character_color: Option<i64>,
}

/// The statement of [`PlayerRepository::search_players`], as its template wrote it.
const SEARCH_PLAYERS: &str = "
      WITH m AS MATERIALIZED (
        SELECT p.connect_code AS code, p.display_name AS name, p.character_id AS cid, p.character_color AS color,
               g.start_time AS t
        FROM player p JOIN game g ON g._id = p.game_id
        WHERE p.connect_code IS NOT NULL AND p.connect_code != ''
          AND (p.connect_code LIKE ? ESCAPE '\\' OR p.display_name LIKE ? ESCAPE '\\'
               OR p.tag LIKE ? ESCAPE '\\')
      ),
      c AS (SELECT code, COUNT(*) AS games FROM m GROUP BY code ORDER BY games DESC LIMIT ?)
      SELECT c.code AS connect_code, c.games AS games,
        (SELECT name FROM m WHERE m.code = c.code AND name != '' ORDER BY t DESC LIMIT 1) AS display_name,
        c.main AS character_id,
        (SELECT color FROM m WHERE m.code = c.code AND m.cid IS c.main GROUP BY color ORDER BY COUNT(*) DESC LIMIT 1)
          AS character_color
      FROM (
        SELECT c.*, (SELECT cid FROM m WHERE m.code = c.code GROUP BY cid ORDER BY COUNT(*) DESC LIMIT 1) AS main FROM c
      ) c ORDER BY c.games DESC
    ";

pub struct PlayerRepository;

impl PlayerRepository {
    /// The players with a connect code whose code, name or tag has `query` (any case), the most games first: the
    /// Replays and Highlights player search's suggestions.
    ///
    /// `limit` is a JavaScript number, bound as it is (-1: every player).
    pub fn search_players(db: &Connection, query: &str, limit: f64) -> Result<Vec<ReplayPlayerRecord>, DatabaseError> {
        let mut like = String::from("%");
        for c in query.chars() {
            if matches!(c, '\\' | '%' | '_') {
                like.push('\\');
            }
            like.push(c);
        }
        like.push('%');
        let statement = Statement::new(
            SEARCH_PLAYERS,
            vec![Param::text(like.as_str()), Param::text(like.as_str()), Param::Text(like), Param::number(limit)],
        );
        sqlite::all(db, &statement, |columns, row| {
            Ok(ReplayPlayerRecord {
                connect_code: columns.text(row, "connect_code")?,
                games: columns.integer(row, "games")?,
                display_name: columns.text_or_null(row, "display_name")?,
                character_id: columns.integer_or_null(row, "character_id")?,
                character_color: columns.integer_or_null(row, "character_color")?,
            })
        })
    }

    pub fn insert_player(db: &Connection, player: &[NewPlayer]) -> Result<Vec<PlayerRecord>, DatabaseError> {
        // Every column but `_id` has a value in each row (kysely writes null for a value one row
        // has and another leaves out, and none of these columns has another default).
        let with_id = player.iter().any(|p| p._id.is_some());
        let mut columns = vec![
            "game_id",
            "port",
            "type",
            "character_id",
            "character_color",
            "team_id",
            "is_winner",
            "start_stocks",
            "connect_code",
            "display_name",
            "tag",
            "user_id",
        ];
        if with_id {
            columns.insert(0, "_id");
        }
        let mut parameters: Vec<Param> = Vec::new();
        for p in player {
            if with_id {
                parameters.push(p._id.into());
            }
            parameters.extend([
                Param::Integer(p.game_id),
                Param::Integer(p.port),
                p.r#type.into(),
                p.character_id.into(),
                p.character_color.into(),
                p.team_id.into(),
                p.is_winner.into(),
                p.start_stocks.into(),
                p.connect_code.clone().into(),
                p.display_name.clone().into(),
                p.tag.clone().into(),
                p.user_id.clone().into(),
            ]);
        }
        let statement = insert_returning_all("player", &columns, parameters, player.len());
        sqlite::all(db, &statement, PlayerRecord::read)
    }

    /// The players of these games, by game, in the order the games were first met.
    pub fn find_all_players_by_game(
        db: &Connection,
        game_id: &[i64],
    ) -> Result<IndexMap<i64, Vec<PlayerRecord>>, DatabaseError> {
        let mut game_id_to_players_map: IndexMap<i64, Vec<PlayerRecord>> = IndexMap::new();

        // Batch the query to stay under SQLite's 999 parameter limit
        // This ensures the code works regardless of how many game IDs are passed
        let batches = chunk(game_id, SQLITE_PARAM_LIMIT_BATCH_SIZE);

        for batch in batches {
            let marks = vec!["?"; batch.len()].join(", ");
            let statement = Statement::new(
                format!("select * from \"player\" where \"game_id\" in ({marks}) order by \"player\".\"game_id\", \"player\".\"port\""),
                batch.iter().map(|id| Param::Integer(*id)).collect(),
            );
            let player_records = sqlite::all(db, &statement, PlayerRecord::read)?;

            for player in player_records {
                game_id_to_players_map.entry(player.game_id).or_default().push(player);
            }
        }

        Ok(game_id_to_players_map)
    }
}
