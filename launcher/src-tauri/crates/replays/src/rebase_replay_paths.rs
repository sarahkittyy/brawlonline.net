//! A moved replay folder (the Dolphin manager's main folder move, ppo-dolphin-install's main_folder.rs) keeps its rows in
//! replays.sqlite: the files' folders and the highlight cache's paths get the new path, so nothing
//! is read again (the move keeps sizes and modification times, which the highlight cache checks).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use ppo_database::sqlite::{run, Param, Statement};
use ppo_database::{Connection, Database, DatabaseError};

use ppo_common::node_path;

/// A move of a folder: everything at or under `from` is now under `to`.
// ppo-dolphin-install's `main_folder::FolderMove` is the same; this crate does not depend on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderMove {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Copy)]
enum PathColumn {
    Folder,
    Path,
}

impl PathColumn {
    fn name(self) -> &'static str {
        match self {
            PathColumn::Folder => "folder",
            PathColumn::Path => "path",
        }
    }
}

fn with_sep(p: &str) -> String {
    let sep = node_path::sep();
    if p.ends_with(sep) {
        p.to_string()
    } else {
        format!("{p}{sep}")
    }
}

/// (SQLite's substr counts characters, not UTF-16 units as JS's length does.)
fn chars(s: &str) -> i64 {
    s.chars().count() as i64
}

/// `column` is a path inside `dir`: the condition and its values.
fn inside(column: PathColumn, dir: &str) -> (String, Vec<Param>) {
    let dir = with_sep(dir);
    (format!("substr(\"{}\", 1, ?) = ?", column.name()), vec![Param::Integer(chars(&dir)), Param::text(dir)])
}

/// `column` is `dir` or a path inside it.
fn under(column: PathColumn, dir: &str) -> (String, Vec<Param>) {
    let (inside, values) = inside(column, dir);
    let mut parameters = vec![Param::text(dir)];
    parameters.extend(values);
    (format!("(\"{}\" = ? or {inside})", column.name()), parameters)
}

/// The statements of one move, in the order they run (as kysely wrote them).
fn statements(from: &str, to: &str) -> Vec<Statement> {
    // `<from>/<rest>` -> `<to>/<rest>`
    let rebased = |table: &str, column: PathColumn| {
        let (inside, values) = inside(column, from);
        let mut parameters = vec![Param::text(with_sep(to)), Param::Integer(chars(&with_sep(from)) + 1)];
        parameters.extend(values);
        Statement::new(
            format!("update \"{table}\" set \"{0}\" = ? || substr(\"{0}\", ?) where {inside}", column.name()),
            parameters,
        )
    };
    let delete_under = |table: &str, column: PathColumn| {
        let (under, parameters) = under(column, to);
        Statement::new(format!("delete from \"{table}\" where {under}"), parameters)
    };
    vec![
        // Rows already under the new path are the same files read there since they moved: the moved
        // rows replace them.
        delete_under("file", PathColumn::Folder),
        delete_under("highlight_cache", PathColumn::Path),
        Statement::new("update \"file\" set \"folder\" = ? where \"folder\" = ?", vec![Param::text(to), Param::text(from)]),
        rebased("file", PathColumn::Folder),
        rebased("highlight_cache", PathColumn::Path),
    ]
}

/// [`rebase_replay_paths`] on the database's own thread, in a transaction.
pub fn rebase_replay_paths_on(db: &Connection, from: &str, to: &str) -> Result<(), DatabaseError> {
    let statements = statements(from, to);
    ppo_database::database::transaction(db, |trx| {
        for statement in &statements {
            run(trx, statement)?;
        }
        Ok(())
    })
}

/// Rows of files at or under `move.from` get the same path under `move.to`.
pub async fn rebase_replay_paths(db: &Database, folder_move: &FolderMove) -> Result<(), DatabaseError> {
    let from = node_path::resolve(&[&folder_move.from]);
    let to = node_path::resolve(&[&folder_move.to]);
    db.call(move |db| {
        rebase_replay_paths_on(db, &from, &to)?;
        crate::highlights::strings::rebase(db, &from, &to)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_statements_are_kyselys() {
        let sep = node_path::sep();
        let from = format!("{sep}a{sep}b \u{1F3AE}");
        let to = format!("{sep}c");
        let all = statements(&from, &to);
        let text: Vec<&str> = all.iter().map(|s| s.sql.as_str()).collect();
        assert_eq!(
            text,
            [
                "delete from \"file\" where (\"folder\" = ? or substr(\"folder\", 1, ?) = ?)",
                "delete from \"highlight_cache\" where (\"path\" = ? or substr(\"path\", 1, ?) = ?)",
                "update \"file\" set \"folder\" = ? where \"folder\" = ?",
                "update \"file\" set \"folder\" = ? || substr(\"folder\", ?) where substr(\"folder\", 1, ?) = ?",
                "update \"highlight_cache\" set \"path\" = ? || substr(\"path\", ?) where substr(\"path\", 1, ?) = ?",
            ]
        );
        assert_eq!(all[0].parameters, [Param::text(to.clone()), Param::Integer(3), Param::text(format!("{to}{sep}"))]);
        assert_eq!(
            all[3].parameters,
            // The game pad is one character to SQLite.
            [Param::text(format!("{to}{sep}")), Param::Integer(8), Param::Integer(7), Param::text(format!("{from}{sep}"))]
        );
    }
}
