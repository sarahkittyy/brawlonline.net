//! Running a statement as better-sqlite3 ran it for kysely: values bound by JavaScript's rules,
//! every statement prepared and run to its end, rows read as JavaScript objects were.

use std::cell::RefCell;
use std::sync::OnceLock;

use rusqlite::types::{ToSqlOutput, Value, ValueRef};
use rusqlite::{Connection, Row};
use serde_json::{Map, Number};

use crate::error::DatabaseError;

/// A value bound to a `?`.
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
}

impl Param {
    /// A JavaScript number, bound as better-sqlite3 binds one: as an integer when it is a 32-bit
    /// integer (`value->IsInt32()`, which -0 is not), as a double otherwise. A whole double is
    /// stored as an integer by a column of INTEGER affinity either way, and compares the same.
    pub fn number(value: f64) -> Param {
        let whole = value.trunc() == value && value >= i32::MIN as f64 && value <= i32::MAX as f64;
        if whole && !(value == 0.0 && value.is_sign_negative()) {
            Param::Integer(value as i64)
        } else {
            Param::Real(value)
        }
    }

    pub fn text(value: impl Into<String>) -> Param {
        Param::Text(value.into())
    }

    /// The parameter as JSON (`Real` of NaN or an infinity: null, as JSON.stringify writes them).
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Param::Null => serde_json::Value::Null,
            Param::Integer(i) => serde_json::Value::Number((*i).into()),
            Param::Real(f) => Number::from_f64(*f).map_or(serde_json::Value::Null, serde_json::Value::Number),
            Param::Text(s) => serde_json::Value::String(s.clone()),
        }
    }
}

impl From<i64> for Param {
    fn from(value: i64) -> Self {
        Param::Integer(value)
    }
}

impl From<&str> for Param {
    fn from(value: &str) -> Self {
        Param::Text(value.to_string())
    }
}

impl From<String> for Param {
    fn from(value: String) -> Self {
        Param::Text(value)
    }
}

impl<T: Into<Param>> From<Option<T>> for Param {
    fn from(value: Option<T>) -> Self {
        value.map_or(Param::Null, Into::into)
    }
}

impl rusqlite::ToSql for Param {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(match self {
            Param::Null => ToSqlOutput::Owned(Value::Null),
            Param::Integer(i) => ToSqlOutput::Owned(Value::Integer(*i)),
            Param::Real(f) => ToSqlOutput::Owned(Value::Real(*f)),
            Param::Text(s) => ToSqlOutput::Borrowed(ValueRef::Text(s.as_bytes())),
        })
    }
}

/// A statement with its parameters: kysely's `CompiledQuery`.
#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub sql: String,
    pub parameters: Vec<Param>,
}

impl Statement {
    pub fn new(sql: impl Into<String>, parameters: Vec<Param>) -> Self {
        Self { sql: sql.into(), parameters }
    }

    pub fn raw(sql: impl Into<String>) -> Self {
        Self { sql: sql.into(), parameters: Vec::new() }
    }
}

/// better-sqlite3's `stmt.run()` answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunResult {
    pub changes: u64,
    pub last_insert_rowid: i64,
}

thread_local! {
    static CAPTURED: RefCell<Option<Vec<Statement>>> = const { RefCell::new(None) };
}

/// Runs `f` and gives, with its answer, every statement it ran on this thread: kysely's `log`
/// option (`level: "query"`), as the golden tests use it. A statement that fails is not in the list
/// (kysely logs it at level "error").
pub fn capture_statements<T>(f: impl FnOnce() -> T) -> (T, Vec<Statement>) {
    let before = CAPTURED.with(|captured| captured.borrow_mut().replace(Vec::new()));
    let answer = f();
    let statements = CAPTURED.with(|captured| std::mem::replace(&mut *captured.borrow_mut(), before));
    (answer, statements.unwrap_or_default())
}

/// create_database.ts `SHOULD_LOG_SQL`: `DEBUG_REPLAY_DATABASE=1` prints every statement.
fn should_log_sql() -> bool {
    static SHOULD_LOG_SQL: OnceLock<bool> = OnceLock::new();
    *SHOULD_LOG_SQL.get_or_init(|| std::env::var("DEBUG_REPLAY_DATABASE").as_deref() == Ok("1"))
}

/// `console.debug("Params:", parameters)`: Node's way of writing a list of strings and numbers.
fn inspect(parameters: &[Param]) -> String {
    if parameters.is_empty() {
        return "[]".to_string();
    }
    let items: Vec<String> = parameters
        .iter()
        .map(|p| match p {
            Param::Null => "null".to_string(),
            Param::Integer(i) => i.to_string(),
            // util.inspect writes a number as String(n) does, but -0 as "-0" (Rust's `{}` writes
            // 1e21 in full, 1e-7 as 0.0000001, the infinities as "inf").
            Param::Real(f) if *f == 0.0 && f.is_sign_negative() => "-0".to_string(),
            Param::Real(f) => ppo_common::js::number_to_string(*f),
            Param::Text(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
        })
        .collect();
    let line = format!("[ {} ]", items.join(", "));
    if line.len() <= 72 {
        line
    } else {
        format!("[\n  {}\n]", items.join(",\n  "))
    }
}

fn logged(statement: &Statement) {
    if should_log_sql() {
        println!("SQL: {}", statement.sql);
        println!("Params: {}", inspect(&statement.parameters));
    }
    CAPTURED.with(|captured| {
        if let Some(list) = captured.borrow_mut().as_mut() {
            list.push(statement.clone());
        }
    });
}

/// Runs a statement to its end and gives each of its rows to `map` (`stmt.all()`), with where
/// its columns are. The statement is prepared for this run alone, as kysely-sqlite-worker prepared
/// one for each query (`db.prepare(sql)`): SQLite plans a statement again once it knows the values
/// bound to it (a `limit ?` of 1, a LIKE pattern), and a statement kept from an earlier run can end
/// up with another plan, and so another order of rows that tie, than a new one.
pub fn all<T>(
    db: &Connection,
    statement: &Statement,
    mut map: impl FnMut(&Columns, &Row<'_>) -> Result<T, DatabaseError>,
) -> Result<Vec<T>, DatabaseError> {
    let mut prepared = db.prepare(&statement.sql)?;
    let columns = Columns::of(&prepared);
    let mut rows = prepared.query(rusqlite::params_from_iter(statement.parameters.iter()))?;
    let mut answer = Vec::new();
    while let Some(row) = rows.next()? {
        answer.push(map(&columns, row)?);
    }
    drop(rows);
    drop(prepared);
    logged(statement);
    Ok(answer)
}

/// Runs a statement that gives no rows (`stmt.run()`).
pub fn run(db: &Connection, statement: &Statement) -> Result<RunResult, DatabaseError> {
    all(db, statement, |_, _| Ok(()))?;
    Ok(RunResult { changes: db.changes(), last_insert_rowid: db.last_insert_rowid() })
}

/// Runs a statement and gives its rows as better-sqlite3 gave them: one object per row, keyed by
/// column name in column order, where a later column of the same name takes the earlier one's
/// value (its place stays the first one's). What a query's rows were to the TypeScript, for a
/// query written outside the repositories.
pub fn all_objects(db: &Connection, statement: &Statement) -> Result<Vec<Map<String, serde_json::Value>>, DatabaseError> {
    all(db, statement, |_, row| {
        let mut object = Map::new();
        for index in 0..row.as_ref().column_count() {
            object.insert(row.as_ref().column_name(index)?.to_string(), json_of(row.get_ref(index)?));
        }
        Ok(object)
    })
}

/// A column's value as JavaScript had it: a number for INTEGER and REAL alike.
pub fn json_of(value: ValueRef<'_>) -> serde_json::Value {
    match value {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(i) => serde_json::Value::Number(i.into()),
        ValueRef::Real(f) => Number::from_f64(f).map_or(serde_json::Value::Null, serde_json::Value::Number),
        ValueRef::Text(text) => serde_json::Value::String(String::from_utf8_lossy(text).into_owned()),
        ValueRef::Blob(bytes) => serde_json::Value::Array(bytes.iter().map(|b| serde_json::Value::Number((*b).into())).collect()),
    }
}

/// Where each named column of a statement is, a later column of a name taking the earlier one's
/// place (as in a JavaScript row object: `select "file".*, "game".*` has two `_id`).
pub struct Columns(Vec<(String, usize)>);

impl Columns {
    fn of(prepared: &rusqlite::Statement<'_>) -> Self {
        let mut columns: Vec<(String, usize)> = Vec::new();
        for (index, name) in prepared.column_names().into_iter().enumerate() {
            match columns.iter_mut().find(|(known, _)| known == name) {
                Some(column) => column.1 = index,
                None => columns.push((name.to_string(), index)),
            }
        }
        Self(columns)
    }

    fn index(&self, name: &str) -> Result<usize, DatabaseError> {
        self.0
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, index)| *index)
            .ok_or_else(|| DatabaseError::error(format!("no column {name}")))
    }

    /// A column the schema says is a whole number.
    pub fn integer(&self, row: &Row<'_>, name: &str) -> Result<i64, DatabaseError> {
        self.integer_or_null(row, name)?.ok_or_else(|| DatabaseError::error(format!("column {name} is null")))
    }

    /// A REAL that is whole reads as the integer it is (JavaScript had one number type; the
    /// Electron launcher could have written one into a row). Any other REAL is an error.
    pub fn integer_or_null(&self, row: &Row<'_>, name: &str) -> Result<Option<i64>, DatabaseError> {
        match row.get_ref(self.index(name)?)? {
            ValueRef::Null => Ok(None),
            ValueRef::Integer(i) => Ok(Some(i)),
            ValueRef::Real(f) if f.trunc() == f && f.abs() < 9.0e15 => Ok(Some(f as i64)),
            other => Err(DatabaseError::error(format!("column {name} is not a whole number: {other:?}"))),
        }
    }

    /// A number of any kind (`highlight_cache.mtime_ms` has a fraction).
    pub fn number(&self, row: &Row<'_>, name: &str) -> Result<f64, DatabaseError> {
        match row.get_ref(self.index(name)?)? {
            ValueRef::Integer(i) => Ok(i as f64),
            ValueRef::Real(f) => Ok(f),
            other => Err(DatabaseError::error(format!("column {name} is not a number: {other:?}"))),
        }
    }

    pub fn text(&self, row: &Row<'_>, name: &str) -> Result<String, DatabaseError> {
        self.text_or_null(row, name)?.ok_or_else(|| DatabaseError::error(format!("column {name} is null")))
    }

    pub fn text_or_null(&self, row: &Row<'_>, name: &str) -> Result<Option<String>, DatabaseError> {
        match row.get_ref(self.index(name)?)? {
            ValueRef::Null => Ok(None),
            ValueRef::Text(text) => Ok(Some(String::from_utf8_lossy(text).into_owned())),
            other => Err(DatabaseError::error(format!("column {name} is not text: {other:?}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_bound_as_an_integer_only_when_it_is_a_32_bit_one() {
        assert_eq!(Param::number(1677.0), Param::Integer(1677));
        assert_eq!(Param::number(-123.0), Param::Integer(-123));
        assert_eq!(Param::number(2147483647.0), Param::Integer(2147483647));
        assert_eq!(Param::number(2147483648.0), Param::Real(2147483648.0));
        assert_eq!(Param::number(1677.5), Param::Real(1677.5));
        assert_eq!(Param::number(-0.0), Param::Real(-0.0));
        assert!(matches!(Param::number(f64::NAN), Param::Real(f) if f.is_nan()));
    }

    #[test]
    fn a_row_object_keeps_the_last_value_of_a_name_at_its_first_place() {
        let db = Connection::open_in_memory().unwrap();
        let rows = all_objects(&db, &Statement::raw("select 1 as a, 'x' as b, 2.5 as a, null as c")).unwrap();
        assert_eq!(serde_json::to_string(&rows).unwrap(), r#"[{"a":2.5,"b":"x","c":null}]"#);
    }

    #[test]
    fn the_statements_of_a_call_are_captured() {
        let db = Connection::open_in_memory().unwrap();
        let (_, statements) = capture_statements(|| {
            run(&db, &Statement::raw("create table t (a)")).unwrap();
            run(&db, &Statement::new("insert into t values (?)", vec![Param::Integer(1)])).unwrap();
            assert!(run(&db, &Statement::raw("insert into nothing values (1)")).is_err());
        });
        assert_eq!(statements.len(), 2);
        assert_eq!(statements[1].parameters, vec![Param::Integer(1)]);
        assert_eq!(inspect(&[Param::text("a'b"), Param::Integer(1), Param::Null]), "[ 'a\\'b', 1, null ]");
    }

    /// Node's `console.debug("Params:", [1.5, -0, NaN])` and the same of the other numbers, one by one.
    #[test]
    fn the_logged_parameters_have_nodes_numbers() {
        assert_eq!(inspect(&[Param::Real(1.5), Param::Real(-0.0), Param::Real(f64::NAN)]), "[ 1.5, -0, NaN ]");
        for (x, node) in [(f64::INFINITY, "Infinity"), (f64::NEG_INFINITY, "-Infinity"), (1e21, "1e+21"), (1e-7, "1e-7"), (188.787384033203125, "188.78738403320312")] {
            assert_eq!(inspect(&[Param::Real(x)]), format!("[ {node} ]"), "{x:e}");
        }
        // What Rust's own text of them was.
        assert_eq!((f64::INFINITY.to_string(), 1e21.to_string(), 1e-7.to_string()), ("inf".into(), "1000000000000000000000".into(), "0.0000001".into()));
    }
}
