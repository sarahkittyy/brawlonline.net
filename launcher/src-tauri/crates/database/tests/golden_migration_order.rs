//! The order of the migrations a database has had, against what kysely's Migrator gave
//! (recorded in tests/golden/migration_order.json): `localeCompare` of names, and the "corrupted
//! migrations" errors, which name the first unknown or misplaced migration in that order.

mod common;

use std::cmp::Ordering;
use std::path::Path;

use ppo_database::collation::locale_compare_utf16;
use ppo_database::sqlite::{run, Param, Statement};
use ppo_database::{migrate_to_latest, MigrateToLatestOptions};
use serde_json::{json, Value};

use common::golden_json;

fn units(value: &Value) -> Vec<u16> {
    value.as_array().unwrap().iter().map(|u| u.as_u64().unwrap() as u16).collect()
}

#[test]
fn names_compare_as_locale_compare_does() {
    let golden = golden_json("migration_order.json");
    let mut wrong = Vec::new();
    let cases = golden["compare"].as_array().unwrap();
    for case in cases {
        let (a, b) = (units(&case[0]), units(&case[1]));
        let expected = match case[2].as_i64().unwrap() {
            n if n < 0 => Ordering::Less,
            0 => Ordering::Equal,
            _ => Ordering::Greater,
        };
        let got = locale_compare_utf16(&a, &b);
        if got != expected {
            wrong.push(format!("{:?} vs {:?}: {expected:?}, got {got:?}", String::from_utf16_lossy(&a), String::from_utf16_lossy(&b)));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), cases.len(), wrong.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn the_errors_name_migrations_in_kyselys_order() {
    let golden = golden_json("migration_order.json");
    for (name, scenario) in golden["scenarios"].as_object().unwrap() {
        let db = ppo_database::database::open_connection(":memory:").unwrap();
        run(
            &db,
            &Statement::raw(
                r#"create table "kysely_migration" ("name" varchar(255) not null primary key, "timestamp" varchar(255) not null)"#,
            ),
        )
        .unwrap();
        for row in scenario["rows"].as_array().unwrap() {
            let name = row[0].as_str().unwrap();
            let insert = if name.starts_with("x'") {
                // Bytes that are not UTF-8, as text.
                Statement::new(
                    format!(r#"insert into "kysely_migration" ("name", "timestamp") values (cast({name} as text), ?)"#),
                    vec![Param::text(row[1].as_str().unwrap())],
                )
            } else {
                Statement::new(
                    r#"insert into "kysely_migration" ("name", "timestamp") values (?, ?)"#,
                    vec![Param::text(name), Param::text(row[1].as_str().unwrap())],
                )
            };
            run(&db, &insert).unwrap();
        }
        let mut steps = Vec::new();
        let answer;
        loop {
            match migrate_to_latest(&db, Path::new("unused"), Some(MigrateToLatestOptions::default())) {
                Ok(results) => {
                    answer = json!(results.iter().map(|r| r.migration_name.clone()).collect::<Vec<_>>());
                    break;
                }
                Err(error) => {
                    let text = error.to_string();
                    steps.push(text.clone());
                    let missing = text
                        .strip_prefix("Error: Error migrating database: Error: corrupted migrations: previously executed migration ")
                        .and_then(|rest| rest.strip_suffix(" is missing"));
                    match missing {
                        Some(missing) => {
                            // By what the name reads as, as the recording did.
                            let mut select = db.prepare(r#"select rowid, cast("name" as blob) from "kysely_migration""#).unwrap();
                            let rows: Vec<(i64, Vec<u8>)> =
                                select.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
                            let id = rows.iter().find(|(_, bytes)| String::from_utf8_lossy(bytes) == missing).map(|(id, _)| *id);
                            let delete = Statement::new(r#"delete from "kysely_migration" where rowid = ?"#, vec![Param::Integer(id.unwrap())]);
                            run(&db, &delete).unwrap();
                        }
                        None => {
                            answer = Value::Null;
                            break;
                        }
                    }
                }
            }
        }
        ppo_common::assert_json_eq!(json!(steps), scenario["steps"], "{name}: the errors");
        ppo_common::assert_json_eq!(answer, scenario["answer"], "{name}: the answer");
    }
}
