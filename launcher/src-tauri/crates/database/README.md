# ppo-database

The replay database (`replays.sqlite` in the profile folder), in the format earlier launcher versions
wrote with better-sqlite3 11.10.0, kysely and kysely-sqlite-worker. It is `rusqlite` 0.36.0 with its bundled
SQLite, the same SQLite as better-sqlite3's (3.49.2; a test checks it), and every statement is the text
kysely compiled, so a database made or changed by one launcher version is every other's too: the same
schema text, the same `kysely_migration` rows, the same rows in the same order from each query.

## How callers use it

`create_database(path, migrations_folder).await` gives a `Database`: a handle to a thread ("replay-database")
that owns the one connection. Nothing of SQLite runs on the async runtime's threads.

```rust
let db = ppo_database::create_database(Some(&path), &migrations_folder).await?;
// One call:
let files = db.call(|db| FileRepository::find_all_files_in_folder(db, "C:\\replays")).await?;
// A transaction:
db.transaction(|trx| {
    let file = FileRepository::insert_file(trx, &new_file)?;
    GameRepository::insert_game(trx, &NewGame { file_id: file._id, ..game })?;
    Ok(())
}).await?;
db.destroy().await;
```

- The repository functions are synchronous and take `&Connection` first. They are called inside `call` or
  `transaction`; the closure is the unit the connection's thread runs at once.
- Numbers that come from the page and that SQLite sees (limits, ids in continuation values, filter values)
  are `f64` where the value reaches a statement: a number is bound as an integer only when it is a 32-bit
  one, and as a real otherwise, and that shows (a `limit` of 2.5 is "SqliteError: datatype mismatch").
- `call_blocking`, `transaction_blocking`, `destroy_blocking` and `create_database_blocking` are the same
  for code that is not async (the tests, mostly). Not to be called on a runtime thread.
- Errors are `DatabaseError`; `to_string()` is what the log lines show. An error that came through the
  connection's thread reads "[object Object]" there (see below) and keeps SQLite's code in `code()` and its
  text in `sqlite_message()`.
- For SQL of their own (the replays crate has some: `highlight_cache`, the folder rebase),
  `sqlite::{Statement, Param, all, run, all_objects}` run a statement, and `kysely::{Expr,
  SelectQueryBuilder}` write conditions as kysely writes them.
- `migrations_folder` is only named in a log line ("Running migrations in ..."): the migrations are
  compiled in (`migrations::all()`).

Two things about the connection that are easy to lose (`database.rs`, `open_connection`):

- `SQLITE_DBCONFIG_ENABLE_QPSG` is on: without it rusqlite's build plans a statement again with the bound
  values, and with a bound `LIMIT` of 1 the plan of `search_players` differs, and with it the order of rows
  that tie. With the switch on, every golden answer is the same.
- Statements are prepared for each run, not cached.

## The order of the migrations a database had

The rows of `kysely_migration` are sorted by their times, and two of the same time text by
`a.localeCompare(b)`; the "corrupted migrations" errors name the first unknown or misplaced one in that
order (a database of a newer launcher, or a hand-edited one). `collation.rs` is `localeCompare`: ICU's
collation for V8's default locale, with ICU4X 1.4, which is made from ICU 74.2's data (CLDR 44.1, Unicode
15.1). ICU4X 2.4 (CLDR 48) orders 835 of the golden file's 34,761 pairs otherwise. The sort is V8's
(`ppo_common::js::sort_by_number`), so rows whose times are not dates are left as V8 leaves them. Names are
read with a sequence that is not UTF-8 as U+FFFD. The default locale is ICU's default, from the system
(Windows: `GetUserDefaultLocaleName`; elsewhere `LC_ALL`, `LC_MESSAGES`, `LANG`; "en-US" for none or
POSIX). Only an en-US system was tried.

## When the opening goes on (`start.rs`)

`create_database`'s first steps ("Using database at", the `user_version` read, the version line, then
"Backing up database to" or "Applying SQLite PRAGMA settings...") run before the setup that calls it
returns; the backup's file calls and the connection wait until the app is ready. The app calls
`start::expect_create()` before that setup and `CreateStarted::wait` after it; it holds
`start::MAIN_LOOP` (the backup's file calls) and `start::DRIVER` (the connection is opened, and statements
run, only once it is released) from its start and releases them when the app is ready. A second start of
the launcher, which quits before it is ready, never releases `DRIVER`: its main.log has "Applying SQLite
PRAGMA settings..." and nothing of the database after it, and the file is never opened. Unheld, nothing
waits (tests, tools). `tests/start.rs` checks it.

## Tests and golden files

The golden files under `tests/golden/` are recorded reference data:

- `schema.json`: the SQLite version and compile options; for each of the 4 migrations the statements run,
  `sqlite_master`, the rows of kysely's two tables, the pragmas and the file size; and 13 `create_database`
  scenarios (new, current, old_user_version, newer_user_version, not_a_database, empty_file,
  partial_m1..3, memory, missing_directory, future_migration, migrations_out_of_order), each with the files
  before, while open and when closed, the log lines, the pragmas of the connection, the schema and the rows
  kept, or the error.
- `empty_m1..4.sqlite.gz`: the database with the first N migrations. `tests/golden_schema.rs` makes the
  same file and compares the bytes (all equal but for the times the migrations ran), and starts the
  scenarios from these files: a database of an older launcher (1, 2 or 3 migrations) is migrated up with
  its rows kept, one of an older `user_version` is backed up and made new.
- `queries.win32.json.gz`, `queries.posix.json.gz` (with Windows' and others' folder separator): 209
  inserts, 160 calls of every repository function (the SQL text and parameters, and the rows or the error
  text), 279 searches, 16 walks through the pages, and the tables after the deletes, each value with its
  SQLite type. `tests/golden_queries.rs` and `tests/golden_queries_other_sep.rs` replay them.
- `filled.sqlite.gz`: the database of `queries.win32` plus two `highlight_cache` rows, opened by
  `create_database` (no backup, no migration) and queried by `tests/golden_filled.rs`.
- `game_filter.json`: the builds and the 10 filters of `game_filter_of` the game filter tests take.
- `migration_order.json`: `a.localeCompare(b)` of 34,761 pairs of names, and 13 scenarios of rows put
  into `kysely_migration` and the errors `migrate_to_latest` gives in turn.

`tests/golden_schema.rs` and `tests/golden_filled.rs` leave their databases in `<target>/tmp/ppo-database`
(`PPO_DATABASE_RUST_DBS` names another folder). Their bytes are the golden files' but for the times the
migrations ran. Every test runs on Windows; the three scenarios that end differently where an open file
can be renamed (not_a_database, future_migration, migrations_out_of_order) are skipped elsewhere.

## Decided behaviours

1. `GameRepository::find_game_by_file_id` always fails with "SqliteError: ambiguous column name: _id"
   (`where("_id", ...)` over the join of `file` and `game`). Nothing calls it.
2. On Windows a file that is not a database is never recovered: the version read fails before the file is
   closed, the rename to `.bak` and the delete both fail with EBUSY, and `create_database` fails with
   "Unable to recreate database. Please manually delete: <path>". Elsewhere the rename works and a new
   database is made.
3. When the migrations fail (a migration the launcher does not know, or out of order), the first
   connection is not closed, so on Windows the retry with a new file fails the same way.
4. An error from the connection's thread is logged as "[object Object]": "Error initializing database:
   [object Object]" is all the log has.
5. `PRAGMA page_size = 8192` does nothing for a file: it comes after `journal_mode = WAL`. Pages are 4096
   bytes. (An in-memory database does get 8192.)
6. The "Failed to execute migration" log line cannot happen: the migrations are refused before any runs
   when their state is wrong, and a migration that fails rolls all back.
7. A database from a newer launcher that has one more migration is taken for a broken one: backed up and
   made new (on Windows: see 3).
8. A new profile is left with a 0-byte `replays.sqlite.bak`: reading the version of a file that is not
   there creates it empty, its version 0 is not 2, so it is "backed up".
9. `search_games` with a `limit` that is not whole fails with "SqliteError: datatype mismatch".
10. A migration's time is read only in the form `toISOString` writes.
11. With `DEBUG_REPLAY_DATABASE=1` the parameters are printed as JSON.
12. A text column that holds something other than text or NULL is an error. No statement of the launcher
    writes such a value.
13. The backup's delete and rename are libuv's (`node_fs::rm_blocking`, `node_fs::rename_sync`): a folder in
    the old database's place gives ERR_FS_EISDIR, and an old backup another program holds open shared for
    delete is left pending, its name taken, so the backup's rename fails and the database is made again
    without one (`tests/backup_held.rs`).
14. Each migration's `down` runs the SQL kysely would compile; nothing in the launcher runs one.
