//! The part of kysely's query builder the database's code used, writing the SQL kysely wrote,
//! character for character (tests/golden_queries.rs holds every query to the text kysely compiled).
//!
//! kysely's rules, as far as they show here:
//! - every value is a `?` parameter, in the order of the text;
//! - `eb.and([...])` and `eb.or([...])` of two or more are in parentheses, of one are that one, of
//!   none are `1 = 1` and `1 = 0`;
//! - `eb.not(x)` is `not x`;
//! - `eb.parens(x)` adds parentheses unless `x` has them already;
//! - a query's `.where()` calls are joined with `and`, without parentheses.

use crate::sqlite::{Param, Statement};

/// `"table"."column"` for "table.column", `"column"` for "column".
pub fn reference(name: &str) -> String {
    name.split('.').map(|part| format!("\"{}\"", part.replace('"', "\"\""))).collect::<Vec<_>>().join(".")
}

/// A condition of a `where`.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// SQL text with its parameters.
    Raw(String, Vec<Param>),
    And(Vec<Expr>),
    Or(Vec<Expr>),
    Not(Box<Expr>),
    Parens(Box<Expr>),
}

impl Expr {
    pub fn raw(sql: impl Into<String>, parameters: Vec<Param>) -> Expr {
        Expr::Raw(sql.into(), parameters)
    }

    /// `eb("game.mode", "=", value)`.
    pub fn cmp(column: &str, operator: &str, value: impl Into<Param>) -> Expr {
        Expr::Raw(format!("{} {operator} ?", reference(column)), vec![value.into()])
    }

    /// `eb(sql`...`, "=", value)`: the left side is SQL text with its own parameters.
    pub fn cmp_raw(left: Expr, operator: &str, value: impl Into<Param>) -> Expr {
        let (mut sql, mut parameters) = left.compiled();
        sql.push_str(&format!(" {operator} ?"));
        parameters.push(value.into());
        Expr::Raw(sql, parameters)
    }

    /// `eb("game.last_frame", "is", null)` and `"is not"`.
    pub fn is_null(column: &str) -> Expr {
        Expr::Raw(format!("{} is null", reference(column)), Vec::new())
    }

    pub fn is_not_null(column: &str) -> Expr {
        Expr::Raw(format!("{} is not null", reference(column)), Vec::new())
    }

    /// `eb("game.mode", "in", values)` and `"not in"`. An empty list is `in ()`, which SQLite takes.
    pub fn in_list(column: &str, operator: &str, values: Vec<Param>) -> Expr {
        Expr::in_list_raw(Expr::Raw(reference(column), Vec::new()), operator, values)
    }

    pub fn in_list_raw(left: Expr, operator: &str, values: Vec<Param>) -> Expr {
        let (mut sql, mut parameters) = left.compiled();
        let marks = vec!["?"; values.len()].join(", ");
        sql.push_str(&format!(" {operator} ({marks})"));
        parameters.extend(values);
        Expr::Raw(sql, parameters)
    }

    /// `eb.exists(subquery)`.
    pub fn exists(subquery: Statement) -> Expr {
        Expr::Raw(format!("exists ({})", subquery.sql), subquery.parameters)
    }

    pub fn and(conditions: Vec<Expr>) -> Expr {
        Expr::And(conditions)
    }

    pub fn or(conditions: Vec<Expr>) -> Expr {
        Expr::Or(conditions)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn not(condition: Expr) -> Expr {
        Expr::Not(Box::new(condition))
    }

    pub fn parens(condition: Expr) -> Expr {
        Expr::Parens(Box::new(condition))
    }

    fn has_parens(&self) -> bool {
        match self {
            Expr::And(list) | Expr::Or(list) => match list.len() {
                0 => false,
                1 => list[0].has_parens(),
                _ => true,
            },
            Expr::Parens(_) => true,
            _ => false,
        }
    }

    pub fn compile(&self, sql: &mut String, parameters: &mut Vec<Param>) {
        match self {
            Expr::Raw(text, values) => {
                sql.push_str(text);
                parameters.extend(values.iter().cloned());
            }
            Expr::And(list) | Expr::Or(list) => {
                let (word, none) = if matches!(self, Expr::And(_)) { (" and ", "1 = 1") } else { (" or ", "1 = 0") };
                match list.len() {
                    0 => sql.push_str(none),
                    1 => list[0].compile(sql, parameters),
                    _ => {
                        sql.push('(');
                        for (index, condition) in list.iter().enumerate() {
                            if index > 0 {
                                sql.push_str(word);
                            }
                            condition.compile(sql, parameters);
                        }
                        sql.push(')');
                    }
                }
            }
            Expr::Not(condition) => {
                sql.push_str("not ");
                condition.compile(sql, parameters);
            }
            Expr::Parens(condition) => {
                if condition.has_parens() {
                    condition.compile(sql, parameters);
                } else {
                    sql.push('(');
                    condition.compile(sql, parameters);
                    sql.push(')');
                }
            }
        }
    }

    pub fn compiled(&self) -> (String, Vec<Param>) {
        let mut sql = String::new();
        let mut parameters = Vec::new();
        self.compile(&mut sql, &mut parameters);
        (sql, parameters)
    }
}

/// A `select` being put together: `db.selectFrom(...)` with its joins and `where`s, to which the
/// columns, the order and the limit are added when it is compiled.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectQueryBuilder {
    /// The text after `from`: `"file" inner join "game" on ...`.
    from: String,
    wheres: Vec<Expr>,
}

impl SelectQueryBuilder {
    /// `db.selectFrom(table)`.
    pub fn select_from(table: &str) -> Self {
        Self { from: reference(table), wheres: Vec::new() }
    }

    /// `db.selectFrom("file").innerJoin("game", "game.file_id", "file._id")`: what every game query starts from.
    pub fn file_inner_join_game() -> Self {
        Self::select_from("file").inner_join("game", "game.file_id", "file._id")
    }

    pub fn inner_join(mut self, table: &str, left: &str, right: &str) -> Self {
        self.from.push_str(&format!(" inner join {} on {} = {}", reference(table), reference(left), reference(right)));
        self
    }

    #[allow(clippy::should_implement_trait)]
    pub fn where_(mut self, condition: Expr) -> Self {
        self.wheres.push(condition);
        self
    }

    /// `.whereRef(left, "=", right)`.
    pub fn where_ref(self, left: &str, operator: &str, right: &str) -> Self {
        self.where_(Expr::Raw(format!("{} {operator} {}", reference(left), reference(right)), Vec::new()))
    }

    /// The statement that selects `selection` (SQL text: `"file".*, "game".*`), with `tail` after
    /// the `where` (` order by ... limit ?`, with its parameters).
    pub fn compile(&self, selection: &str, tail: &str, tail_parameters: Vec<Param>) -> Statement {
        let mut sql = format!("select {selection} from {}", self.from);
        let mut parameters = Vec::new();
        for (index, condition) in self.wheres.iter().enumerate() {
            sql.push_str(if index == 0 { " where " } else { " and " });
            condition.compile(&mut sql, &mut parameters);
        }
        sql.push_str(tail);
        parameters.extend(tail_parameters);
        Statement { sql, parameters }
    }

    /// `.select(columns)`: the statement for these columns ("file.name", "game._id as _id").
    pub fn select(&self, columns: &[&str]) -> Statement {
        self.compile(&selection(columns), "", Vec::new())
    }

    /// `.selectAll(["file", "game"])`.
    pub fn select_all(&self, tables: &[&str]) -> Statement {
        let selection: Vec<String> = tables.iter().map(|table| format!("{}.*", reference(table))).collect();
        self.compile(&selection.join(", "), "", Vec::new())
    }
}

/// kysely's `.select([...])` list: "game._id as _id" is `"game"."_id" as "_id"`.
pub fn selection(columns: &[&str]) -> String {
    columns
        .iter()
        .map(|column| match column.split_once(" as ") {
            Some((name, alias)) => format!("{} as {}", reference(name), reference(alias)),
            None => reference(column),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_are_written_as_kysely_writes_them() {
        let a = || Expr::cmp("game.mode", "=", Param::Integer(1));
        let b = || Expr::is_null("game.last_frame");
        let text = |e: Expr| e.compiled().0;
        assert_eq!(text(Expr::and(vec![])), "1 = 1");
        assert_eq!(text(Expr::or(vec![])), "1 = 0");
        assert_eq!(text(Expr::and(vec![a()])), "\"game\".\"mode\" = ?");
        assert_eq!(text(Expr::or(vec![a(), b()])), "(\"game\".\"mode\" = ? or \"game\".\"last_frame\" is null)");
        assert_eq!(text(Expr::not(Expr::and(vec![a()]))), "not \"game\".\"mode\" = ?");
        assert_eq!(text(Expr::not(Expr::parens(Expr::or(vec![a(), b()])))), "not (\"game\".\"mode\" = ? or \"game\".\"last_frame\" is null)");
        assert_eq!(text(Expr::not(Expr::parens(a()))), "not (\"game\".\"mode\" = ?)");
        assert_eq!(text(Expr::in_list("game.mode", "not in", vec![])), "\"game\".\"mode\" not in ()");
        assert_eq!(selection(&["file.name", "game._id as _id"]), "\"file\".\"name\", \"game\".\"_id\" as \"_id\"");
    }
}
