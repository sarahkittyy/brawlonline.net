use std::sync::atomic::{AtomicU32, Ordering};

use rusqlite::Connection;

use crate::error::DatabaseError;
use crate::kysely::{Expr, SelectQueryBuilder};
use crate::schema::{FileRecord, NewFile};
use crate::sqlite::{self, Param, Statement};

/// 0: the system's separator. Otherwise the character tests have set ([`override_path_sep`]).
static PATH_SEP: AtomicU32 = AtomicU32::new(0);

/// Node's `path.sep`.
fn path_sep() -> char {
    match PATH_SEP.load(Ordering::Relaxed) {
        0 => std::path::MAIN_SEPARATOR,
        other => char::from_u32(other).unwrap_or(std::path::MAIN_SEPARATOR),
    }
}

/// For tests only: the folder separator [`in_folder_tree`] takes instead of the system's, for the
/// whole process (`None`: the system's again). The golden files hold the queries of both kinds of
/// system.
#[doc(hidden)]
pub fn override_path_sep(sep: Option<char>) {
    PATH_SEP.store(sep.map_or(0, |c| c as u32), Ordering::Relaxed);
}

/// `file.folder` is `folder` or a folder under it (a replay folder's month folders): an exact,
/// case-sensitive prefix match on the path with its separator.
pub fn in_folder_tree(folder: &str) -> Expr {
    let sep = path_sep();
    let prefix = if folder.ends_with(sep) { folder.to_string() } else { format!("{folder}{sep}") };
    Expr::or(vec![
        Expr::cmp("file.folder", "=", folder),
        Expr::cmp_raw(Expr::raw("instr(\"file\".\"folder\", ?)", vec![Param::Text(prefix)]), "=", Param::Integer(1)),
    ])
}

/// kysely's `DeleteResult`: how many rows a `deleteFrom` took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeleteResult {
    pub num_deleted_rows: u64,
}

/// A file's `_id` and `name` (`Pick<FileRecord, "_id" | "name">`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileIdAndName {
    pub _id: i64,
    pub name: String,
}

/// A file of [`FileRepository::find_files_to_sync_in_folder`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileToSync {
    pub _id: i64,
    pub name: String,
    /// Its size when it was indexed.
    pub size_bytes: i64,
    /// Indexed before Dolphin had written it whole: without a readable header or an end.
    pub unfinished: bool,
}

pub struct FileRepository;

impl FileRepository {
    pub fn insert_file(db: &Connection, file: &NewFile) -> Result<FileRecord, DatabaseError> {
        // A value left out (`undefined`) is a column left out: it takes its default.
        let mut columns = Vec::new();
        let mut parameters = Vec::new();
        if let Some(id) = file._id {
            columns.push("_id");
            parameters.push(Param::Integer(id));
        }
        columns.push("folder");
        parameters.push(Param::text(file.folder.as_str()));
        columns.push("name");
        parameters.push(Param::text(file.name.as_str()));
        if let Some(size_bytes) = file.size_bytes {
            columns.push("size_bytes");
            parameters.push(Param::Integer(size_bytes));
        }
        columns.push("birth_time");
        parameters.push(file.birth_time.clone().into());
        let statement = insert_returning_all("file", &columns, parameters, 1);
        sqlite::all(db, &statement, FileRecord::read)?
            .into_iter()
            .next()
            .ok_or_else(|| DatabaseError::error("no result"))
    }

    pub fn find_all_files_in_folder(db: &Connection, folder: &str) -> Result<Vec<FileIdAndName>, DatabaseError> {
        let statement = SelectQueryBuilder::select_from("file").where_(Expr::cmp("folder", "=", folder)).select(&["_id", "name"]);
        sqlite::all(db, &statement, |columns, row| {
            Ok(FileIdAndName { _id: columns.integer(row, "_id")?, name: columns.text(row, "name")? })
        })
    }

    /// The files of `folder` as the replay sync compares them with the disk: [`Self::find_all_files_in_folder`]'s, with
    /// the size each had when it was indexed and whether it was indexed before it was whole (no game, a header that was
    /// not readable yet: no mode, or no end yet: no last frame). A replay is indexed once, so one indexed while Dolphin
    /// was still writing it is indexed again once its size changed (bug report #854).
    pub fn find_files_to_sync_in_folder(db: &Connection, folder: &str) -> Result<Vec<FileToSync>, DatabaseError> {
        let statement = Statement::new(
            "select \"file\".\"_id\", \"file\".\"name\", \"file\".\"size_bytes\", \
             (\"game\".\"_id\" is null or \"game\".\"mode\" is null or \"game\".\"last_frame\" is null) as \"unfinished\" \
             from \"file\" left join \"game\" on \"game\".\"file_id\" = \"file\".\"_id\" where \"file\".\"folder\" = ?"
                .to_string(),
            vec![Param::text(folder)],
        );
        sqlite::all(db, &statement, |columns, row| {
            Ok(FileToSync {
                _id: columns.integer(row, "_id")?,
                name: columns.text(row, "name")?,
                size_bytes: columns.integer(row, "size_bytes")?,
                unfinished: columns.integer(row, "unfinished")? != 0,
            })
        })
    }

    /// The folders under `folder` (not itself) that have files in the database.
    pub fn find_folders_under(db: &Connection, folder: &str) -> Result<Vec<String>, DatabaseError> {
        let statement = SelectQueryBuilder::select_from("file")
            .where_(in_folder_tree(folder))
            .where_(Expr::cmp("folder", "!=", folder))
            .compile("distinct \"folder\"", "", Vec::new());
        sqlite::all(db, &statement, |columns, row| columns.text(row, "folder"))
    }

    pub fn delete_file_by_id(db: &Connection, ids: &[i64]) -> Result<DeleteResult, DatabaseError> {
        let marks = vec!["?"; ids.len()].join(", ");
        let statement = Statement::new(
            format!("delete from \"file\" where \"_id\" in ({marks})"),
            ids.iter().map(|id| Param::Integer(*id)).collect(),
        );
        let result = sqlite::run(db, &statement)?;
        Ok(DeleteResult { num_deleted_rows: result.changes })
    }

    pub fn find_total_size_by_folder(db: &Connection, folder: &str) -> Result<i64, DatabaseError> {
        let statement = SelectQueryBuilder::select_from("file")
            .where_(Expr::cmp("folder", "=", folder))
            .compile("sum(\"file\".\"size_bytes\") as \"total_size\"", "", Vec::new());
        let rows = sqlite::all(db, &statement, |columns, row| columns.integer_or_null(row, "total_size"))?;
        Ok(rows.into_iter().next().flatten().unwrap_or(0))
    }
}

/// `db.insertInto(table).values(rows).returningAll()`: `parameters` holds `rows` rows of `columns`.
pub(crate) fn insert_returning_all(table: &str, columns: &[&str], parameters: Vec<Param>, rows: usize) -> Statement {
    let names: Vec<String> = columns.iter().map(|column| format!("\"{column}\"")).collect();
    let row = format!("({})", vec!["?"; columns.len()].join(", "));
    Statement::new(
        format!("insert into \"{table}\" ({}) values {} returning *", names.join(", "), vec![row; rows].join(", ")),
        parameters,
    )
}
