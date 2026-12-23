//! Every string of hits in the replays, with its numbers, for the Highlights tab's filter (docs/design/highlights.md
//! §14): the detector's list (detect_highlights.rs) keeps only the strings with its own tags, and not what they
//! measured, so a filter of the player's own has these to look through instead. A search is of this table alone: no
//! replay is read for one.
//!
//! The two tables are in replays.sqlite, made here when first used and not by a migration: an older launcher takes a
//! database with a migration it doesn't know for a broken one, and these can always be found again.

use std::collections::{HashMap, HashSet};

use ppo_common::node_path;
use ppo_database::sqlite::{all, run, Param, Statement};
use ppo_database::{Connection, DatabaseError};
use serde::{Deserialize, Serialize};

use super::types::{GameHighlights, Keys, ReplayHighlight, ReplayHighlights};

/// Bumped whenever what is kept of a string, or how strings are found, changes: the replays are read again.
pub const STRINGS_VERSION: i64 = 1;

/// A search answers at most this many strings, the first in its order: a filter that lets nearly everything through
/// over thousands of replays doesn't fill the page's memory.
pub const MOST_FOUND: usize = 20_000;

/// A string and what the detector measured of it (detect_highlights.rs `Conversion`).
#[derive(Debug, Clone, PartialEq)]
pub struct FoundString {
    pub highlight: ReplayHighlight,
    pub moves: i64,
    pub move_kinds: i64,
    pub damage: f64,
    pub start_percent: f64,
    pub densest_moves_1s: i64,
    pub inputs_per_s: f64,
    pub whiffs: i64,
}

/// What the filter asks of a string; a limit left out is none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HighlightCriteria {
    /// It ends in a KO.
    pub kill: bool,
    pub min_moves: Option<f64>,
    pub min_damage: Option<f64>,
    /// The victim's damage before the first hit.
    pub max_start_percent: Option<f64>,
    /// The most moves landed within one second.
    pub min_moves_in_second: Option<f64>,
    /// The attacker's inputs a second, from the first hit to the last.
    pub min_inputs_per_second: Option<f64>,
    /// Different moves (a repeated one counts once).
    pub min_different_moves: Option<f64>,
    /// The attacker's attacks that hit nothing, from the first hit to the last.
    pub max_missed: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Whose {
    #[default]
    All,
    /// This machine's player's (the replay's recorder).
    Mine,
    /// Anyone's not on their side.
    Opponents,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FoundOrder {
    #[default]
    Newest,
    Best,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StringSearch {
    pub criteria: HighlightCriteria,
    pub whose: Whose,
    pub order: FoundOrder,
}

/// A starred highlight, as its star names it (the page's favorites.ts).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarredString {
    pub path: String,
    pub start_frame: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StringsFound {
    pub games: Vec<GameHighlights>,
    /// More fit than were answered (MOST_FOUND).
    pub capped: bool,
}

const MINE: i64 = 1;
const OPPONENTS: i64 = 2;

fn create(db: &Connection) -> Result<(), DatabaseError> {
    for sql in [
        r#"create table if not exists "highlight_string_files" ("id" integer primary key, "path" text not null unique, "size_bytes" integer not null, "mtime_ms" integer not null, "version" integer not null, "date" text not null, "game" text not null)"#,
        r#"create table if not exists "highlight_strings" ("file" integer not null, "attacker_port" integer not null, "victim_port" integer not null, "first_hit_frame" integer not null, "start_frame" integer not null, "end_frame" integer not null, "kill" integer not null, "whose" integer not null, "moves" integer not null, "different_moves" integer not null, "damage" real not null, "start_percent" real not null, "moves_in_second" integer not null, "inputs_per_second" real not null, "missed" integer not null, "score" real not null, "forms" text)"#,
        r#"create index if not exists "highlight_strings_file" on "highlight_strings" ("file")"#,
    ] {
        run(db, &Statement::raw(sql))?;
    }
    Ok(())
}

/// The replays whose strings are kept: size and modification time by path.
pub fn known(db: &Connection) -> Result<HashMap<String, (f64, f64)>, DatabaseError> {
    create(db)?;
    let rows = all(
        db,
        &Statement::new(
            r#"select "path", "size_bytes", "mtime_ms" from "highlight_string_files" where "version" = ?"#,
            vec![Param::Integer(STRINGS_VERSION)],
        ),
        |columns, row| Ok((columns.text(row, "path")?, (columns.number(row, "size_bytes")?, columns.number(row, "mtime_ms")?))),
    )?;
    Ok(rows.into_iter().collect())
}

/// The size and modification time `path`'s strings were kept at.
pub fn known_one(db: &Connection, path: &str) -> Result<Option<(f64, f64)>, DatabaseError> {
    create(db)?;
    let mut rows = all(
        db,
        &Statement::new(
            r#"select "size_bytes", "mtime_ms" from "highlight_string_files" where "path" = ? and "version" = ?"#,
            vec![Param::text(path), Param::Integer(STRINGS_VERSION)],
        ),
        |columns, row| Ok((columns.number(row, "size_bytes")?, columns.number(row, "mtime_ms")?)),
    )?;
    Ok(rows.pop())
}

/// Whose string it is: the recorder's, an opponent's of theirs, or neither (a teammate's; a replay that doesn't say).
fn whose(game: &ReplayHighlights, attacker: i64) -> i64 {
    let Some(me) = game.recorder_port.flatten() else {
        return 0;
    };
    if attacker == me {
        return MINE;
    }
    let team = |port: i64| game.players.iter().find(|p| p.port == port).and_then(|p| p.team_id);
    if game.is_teams && team(attacker).is_some() && team(attacker) == team(me) {
        0
    } else {
        OPPONENTS
    }
}

/// Keeps a replay's strings (`found.strings`; none for one that could not be read, so it is not tried again) in place
/// of those kept before.
pub fn keep(db: &Connection, path: &str, size: f64, mtime: f64, date: &str, found: &ReplayHighlights) -> Result<(), DatabaseError> {
    create(db)?;
    // What a row of the list shows of the game (its players, stage and stocks), without the lists.
    let game = ReplayHighlights { highlights: Vec::new(), clips: Vec::new(), strings: Vec::new(), stored: None, ..found.clone() };
    ppo_database::database::transaction(db, |trx| {
        run(trx, &Statement::new(r#"delete from "highlight_string_files" where "path" = ?"#, vec![Param::text(path)]))?;
        let id = run(
            trx,
            &Statement::new(
                r#"insert into "highlight_string_files" ("path", "size_bytes", "mtime_ms", "version", "date", "game") values (?, ?, ?, ?, ?, ?)"#,
                vec![
                    Param::text(path),
                    Param::number(size),
                    Param::number(mtime),
                    Param::Integer(STRINGS_VERSION),
                    Param::text(date),
                    Param::text(game.to_json()),
                ],
            ),
        )?
        .last_insert_rowid;
        // (An id is used again once its file's row is gone: no string of the one before may stay.)
        run(trx, &Statement::new(r#"delete from "highlight_strings" where "file" = ?"#, vec![Param::Integer(id)]))?;
        for s in &found.strings {
            let h = &s.highlight;
            if ![s.damage, s.start_percent, s.inputs_per_s, h.score].iter().all(|n| n.is_finite()) {
                continue; // a damaged replay's numbers
            }
            let forms = h.forms.as_ref().map_or(Param::Null, |forms| Param::text(serde_json::to_string(forms).unwrap_or_default()));
            run(
                trx,
                &Statement::new(
                    r#"insert into "highlight_strings" values (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
                    vec![
                        Param::Integer(id),
                        Param::Integer(h.attacker_port),
                        Param::Integer(h.victim_port),
                        Param::Integer(h.first_hit_frame),
                        Param::Integer(h.start_frame),
                        Param::Integer(h.end_frame),
                        Param::Integer(h.kill as i64),
                        Param::Integer(whose(&game, h.attacker_port)),
                        Param::Integer(s.moves),
                        Param::Integer(s.move_kinds),
                        Param::number(s.damage),
                        Param::number(s.start_percent),
                        Param::Integer(s.densest_moves_1s),
                        Param::number(s.inputs_per_s),
                        Param::Integer(s.whiffs),
                        Param::number(h.score),
                        forms,
                    ],
                ),
            )?;
        }
        Ok(())
    })
}

/// `where` and its values.
fn conditions(search: &StringSearch) -> (String, Vec<Param>) {
    let c = &search.criteria;
    let mut sql = r#"f."version" = ?"#.to_string();
    let mut values = vec![Param::Integer(STRINGS_VERSION)];
    if c.kill {
        sql.push_str(r#" and s."kill" = 1"#);
    }
    for (limit, condition) in [
        (c.min_moves, r#"s."moves" >= ?"#),
        (c.min_damage, r#"s."damage" >= ?"#),
        // (The damage shown is whole: 0% is anything under 1.)
        (c.max_start_percent.map(|percent| percent + 1.0), r#"s."start_percent" < ?"#),
        (c.min_moves_in_second, r#"s."moves_in_second" >= ?"#),
        (c.min_inputs_per_second, r#"s."inputs_per_second" >= ?"#),
        (c.min_different_moves, r#"s."different_moves" >= ?"#),
        (c.max_missed, r#"s."missed" <= ?"#),
    ] {
        if let Some(limit) = limit {
            sql.push_str(" and ");
            sql.push_str(condition);
            values.push(Param::number(limit));
        }
    }
    match search.whose {
        Whose::All => {}
        Whose::Mine => sql.push_str(&format!(r#" and s."whose" = {MINE}"#)),
        Whose::Opponents => sql.push_str(&format!(r#" and s."whose" = {OPPONENTS}"#)),
    }
    (sql, values)
}

const ROWS: &str = r#"select s.* from "highlight_strings" s join "highlight_string_files" f on f."id" = s."file" where "#;

fn read(db: &Connection, statement: &Statement) -> Result<Vec<(i64, ReplayHighlight)>, DatabaseError> {
    all(db, statement, |columns, row| {
        let highlight = ReplayHighlight {
            kind: "highlight".into(),
            attacker_port: columns.integer(row, "attacker_port")?,
            victim_port: columns.integer(row, "victim_port")?,
            first_hit_frame: columns.integer(row, "first_hit_frame")?,
            start_frame: columns.integer(row, "start_frame")?,
            end_frame: columns.integer(row, "end_frame")?,
            kill: columns.integer(row, "kill")? != 0,
            forms: columns.text_or_null(row, "forms")?.and_then(|text| serde_json::from_str(&text).ok()),
            score: columns.number(row, "score")?,
        };
        Ok((columns.integer(row, "file")?, highlight))
    })
}

/// The strings by their games, those of `files` (the replays there are now) alone.
fn by_game(db: &Connection, rows: Vec<(i64, ReplayHighlight)>, files: &HashSet<String>) -> Result<Vec<GameHighlights>, DatabaseError> {
    let mut order: Vec<i64> = Vec::new();
    let mut of: HashMap<i64, Vec<ReplayHighlight>> = HashMap::new();
    for (file, highlight) in rows {
        of.entry(file)
            .or_insert_with(|| {
                order.push(file);
                Vec::new()
            })
            .push(highlight);
    }
    let mut games = Vec::with_capacity(order.len());
    for file in order {
        let row = all(
            db,
            &Statement::new(r#"select "path", "date", "game" from "highlight_string_files" where "id" = ?"#, vec![Param::Integer(file)]),
            |columns, row| Ok((columns.text(row, "path")?, columns.text(row, "date")?, columns.text(row, "game")?)),
        )?
        .pop();
        let Some((path, date, game)) = row.filter(|(path, _, _)| files.contains(path)) else {
            continue;
        };
        let Some(game) = ReplayHighlights::from_stored(&game) else {
            continue;
        };
        let highlights =
            ReplayHighlights { highlights: of.remove(&file).unwrap_or_default(), stored: None, keys: Keys::Analyzed, ..game };
        games.push(GameHighlights { path, date, highlights });
    }
    Ok(games)
}

/// The strings that fit, by their games; of `files` alone.
pub fn search(db: &Connection, search: &StringSearch, files: &HashSet<String>) -> Result<StringsFound, DatabaseError> {
    create(db)?;
    let (conditions, mut values) = conditions(search);
    let order = match search.order {
        FoundOrder::Newest => r#"f."date" desc, f."path", s."start_frame""#,
        FoundOrder::Best => r#"s."score" desc, f."date" desc, f."path", s."start_frame""#,
    };
    values.push(Param::Integer(MOST_FOUND as i64 + 1));
    let mut rows = read(db, &Statement::new(format!("{ROWS}{conditions} order by {order} limit ?"), values))?;
    let capped = rows.len() > MOST_FOUND;
    rows.truncate(MOST_FOUND);
    Ok(StringsFound { games: by_game(db, rows, files)?, capped })
}

/// The starred strings that are kept here: one the filter found is in no other list.
pub fn starred(db: &Connection, starred: &[StarredString], files: &HashSet<String>) -> Result<StringsFound, DatabaseError> {
    create(db)?;
    let mut rows = Vec::new();
    for star in starred {
        let values = vec![Param::text(star.path.as_str()), Param::Integer(star.start_frame)];
        rows.extend(read(db, &Statement::new(format!(r#"{ROWS}f."path" = ? and s."start_frame" = ?"#), values))?);
    }
    Ok(StringsFound { games: by_game(db, rows, files)?, capped: false })
}

/// A moved folder's replays keep their strings (rebase_replay_paths.rs): everything in `from` is now in `to`.
pub fn rebase(db: &Connection, from: &str, to: &str) -> Result<(), DatabaseError> {
    create(db)?;
    let inside = |dir: &str| if dir.ends_with(node_path::sep()) { dir.to_string() } else { format!("{dir}{}", node_path::sep()) };
    let (from, to) = (inside(from), inside(to));
    let (from_length, to_length) = (from.chars().count() as i64, to.chars().count() as i64);
    ppo_database::database::transaction(db, |trx| {
        // (Those already read at the new place are the same files.)
        run(
            trx,
            &Statement::new(
                r#"delete from "highlight_string_files" where substr("path", 1, ?) = ?"#,
                vec![Param::Integer(to_length), Param::text(to.as_str())],
            ),
        )?;
        run(
            trx,
            &Statement::new(
                r#"update "highlight_string_files" set "path" = ? || substr("path", ?) where substr("path", 1, ?) = ?"#,
                vec![Param::text(to), Param::Integer(from_length + 1), Param::Integer(from_length), Param::text(from)],
            ),
        )?;
        Ok(())
    })
}
