# ppo-database: port notes

The port of `launcher/src/database/`: the replay database (`replays.sqlite`), which the Electron
launcher reads and writes with better-sqlite3 11.10.0 through kysely and kysely-sqlite-worker. Here
it is `rusqlite` 0.36.0 with its bundled SQLite, which is the same SQLite as better-sqlite3's
(3.49.2; a test checks it against the golden file).

## What is ported

| TypeScript (`src/database/`) | Rust (`src/`) | Checked by |
| --- | --- | --- |
| `schema.ts` | `schema.rs` | golden queries (every column of every row, with its SQLite type) |
| `create_database.ts` | `create_database.rs`, `database.rs` | golden schema: 13 scenarios |
| `migrate_to_latest.ts` and kysely's `Migrator` | `migrate_to_latest.rs` | golden schema: 4 levels, 2 of the scenarios |
| `migrations/*.ts` (4) | `migrations/*.rs` | golden schema: statements, `sqlite_master` and file bytes per level |
| `utils.ts` | `utils.rs` | unit test |
| `repositories/file_repository.ts` | `repositories/file_repository.rs` | golden queries |
| `repositories/game_repository.ts` | `repositories/game_repository.rs` | golden queries |
| `repositories/player_repository.ts` | `repositories/player_repository.rs` | golden queries |
| `filters/types.ts` | `filters/types.rs` | golden queries (filters are read from the JSON the TypeScript took) |
| `filters/apply.ts` | `filters/apply.rs` | golden queries |
| kysely's query compiler, as far as the above use it | `kysely.rs` | golden queries (SQL text and parameters of every call) |
| better-sqlite3's binding and reading of values | `sqlite.rs` | golden queries, unit tests |
| what `${err}` gives for an error | `error.rs` | golden queries and schema (error texts), unit test |

Not ported: the `Updateable` types of `schema.ts` (nothing uses them), and
`tests/esm_migration_provider.ts` (how the tests load the migration files on Windows; here the
migrations are compiled in, `migrations::all()`).

## Tests

`cargo test -p ppo-database`: 96 tests. 79 are the cases of the TypeScript's six test files (the
table at the end), 8 are unit tests of the pieces that stand in for kysely and better-sqlite3, and
9 hold the crate to the golden files:

- `tests/golden_schema.rs` (4): the SQLite version; each schema level's statements, `sqlite_master`,
  kysely rows, pragmas and file bytes; the 13 `createDatabase` scenarios; the `Database` handle from
  async code.
- `tests/golden_queries.rs`, `tests/golden_queries_other_sep.rs` (1 each): every call, search and
  walk of `queries.<system>.json.gz`, for this system's folder separator and for the other's.
- `tests/golden_filled.rs` (1): a filled database both ways (below).
- `tests/golden_migration_order.rs` (2): `localeCompare` of 34,761 pairs of names, and the order
  kysely's Migrator gave the migrations a database had (below).

Golden files, all made by the TypeScript (`tests/golden/*.golden.ts`, see "Golden files" below):

- `schema.json` (`schema.golden.ts`): the SQLite version and compile options; for each of the 4
  migrations the statements kysely ran, `sqlite_master`, the rows of kysely's two tables, the
  pragmas and the file size; and 13 `createDatabase` scenarios (new, current, old_user_version,
  newer_user_version, not_a_database, empty_file, partial_m1..3, memory, missing_directory,
  future_migration, migrations_out_of_order), each with the files before, while open and when
  closed, the log lines, the pragmas of the connection, the schema and the rows kept, or the error.
- `empty_m1..4.sqlite.gz`: the database the TypeScript made with the first N migrations. The Rust
  test makes the same file and compares the bytes (all 65536 of each are equal, but for the times
  the migrations ran), and starts the scenarios from these files.
- `queries.win32.json.gz`, `queries.posix.json.gz` (`queries.golden.ts`, with `path.sep` as on
  Windows and as elsewhere): 209 inserts, 160 calls of every repository function (with the SQL text
  and parameters kysely compiled, and the rows or the error text), 279 searches (136 chosen filter
  lists, 140 random ones from a seed, continuation values; each with the SQL, the parameters, the
  ids in order, the full rows, `countGames` and `getAllFilePaths`), 16 walks through the pages, and
  the tables after the deletes, each value with its SQLite type.
- `filled.sqlite.gz`: the database of `queries.win32`, made through the real `createDatabase`, plus
  two `highlight_cache` rows.
- `game_filter.json` (`game_filter.golden.ts`): the builds and the 10 filters of `gameFilterOf`
  that `filters/game_filter.test.ts` takes from the catalogue.
- `migration_order.json` (`migration_order.golden.ts`): `a.localeCompare(b)` of names (the
  migrations' own, near misses of them, single letters, and random ones from a seed of ASCII,
  Latin, Greek, Cyrillic, Hebrew, Arabic, Thai, Hangul, kana, Han, marks, ignorables, symbols,
  unassigned and private-use code points, letters added in Unicode 16, astral characters), and 13
  scenarios: rows put into `kysely_migration` (same times, mixed times, times that are not dates,
  text that is not UTF-8, random names), then `migrateToLatest` again and again, each time without
  the row its "previously executed migration ... is missing" named: the errors in turn and the
  last answer.

## The order of the migrations a database had

kysely sorts the rows of `kysely_migration` by their times, and two of the same time text by
`a.localeCompare(b)`; the "corrupted migrations" errors name the first unknown or misplaced one in
that order (a database of a newer launcher, or a hand-edited one). `collation.rs` is
`localeCompare`: ICU's collation for V8's default locale. Electron 34 has ICU 74.2 (CLDR 44.1,
Unicode 15.1); the crate uses ICU4X 1.4, which is made from the same data. ICU4X 2.4 (the
workspace's other copy, CLDR 48) orders 835 of the golden file's 34,761 pairs otherwise (the
letters Unicode 16 added, and some CLDR changes such as U+019B). The sort is V8's
(`ppo_common::js::sort_by_number`), so rows whose times are not dates (the comparator answers NaN)
are left as V8 leaves them. Names are read as V8 reads text from SQLite: a sequence that is not
UTF-8 is U+FFFD (so no name can have a lone surrogate, which ICU 74 and ICU4X weigh differently).

V8's default locale in Electron's main process is ICU's default, from the system: `--lang=da`
leaves `Intl.Collator().resolvedOptions().locale` at the system's "en-US". `collation.rs` reads it
as ICU does (Windows: `GetUserDefaultLocaleName`; elsewhere `LC_ALL`, `LC_MESSAGES`, `LANG`;
"en-US" for none or POSIX). Only an en-US system was tried; a system locale with its own
collation (Danish "aa", Lithuanian "y") is taken from ICU4X's data for that locale.

## A database both ways between the launchers

Electron's database in the Rust launcher (`tests/golden_filled.rs`, `tests/golden_schema.rs`):

- `filled.sqlite.gz` is opened by `create_database` (no backup, no migration to run), its two
  `highlight_cache` rows are read with their types, and every call, search and walk of
  `queries.win32.json.gz` answers on it what the TypeScript answered.
- The 13 scenarios start from the TypeScript's `empty_m<N>.sqlite.gz`: a database of an older
  launcher (1, 2 or 3 migrations) is migrated up with its rows kept, one of an older
  `user_version` is backed up and made new, as the original does.

The Rust launcher's database in Electron (`tests/golden/check_rust_db.ts`):

```
cd launcher
cargo test --manifest-path src-tauri/Cargo.toml -p ppo-database --test golden_schema --test golden_filled
node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/check_rust_db.ts
```

The two Rust tests leave their databases in `<target>/tmp/ppo-database` (`schema-levels/rust_m1..4.sqlite`,
empty at each schema version, and `rust-made/replays.sqlite`, made by `create_database` and filled
through the repositories); with `CARGO_TARGET_DIR` set, the script finds them from it, and
`PPO_DATABASE_RUST_DBS` names another folder for both commands. The script opens a copy of each
with the real `createDatabase` and holds it to: the log lines of the TypeScript's own database in
that state (no backup, the missing migrations run), the schema of a database the TypeScript makes,
`integrity_check` and `foreign_key_check`, rows going in and out through the real repositories,
and for the filled one the bytes of `filled.sqlite.gz` and every call, search and walk of
`queries.win32.json.gz` through the real repositories. Last run (2026-12-13, Windows):
"check_rust_db: 1766 comparisons, all the same". It exits 1 at the first difference (tried with a
changed row and an added index). Windows only.

The files themselves are equal: each `rust_m<N>.sqlite` and the filled database have the bytes of
the TypeScript's, all of them, but for the times the migrations ran.

## How callers use it

`create_database(path, migrations_folder).await` gives a `Database`: a handle to a thread
("replay-database") that owns the one connection, as kysely-sqlite-worker's worker did. Nothing of
SQLite runs on the async runtime's threads.

```rust
let db = ppo_database::create_database(Some(&path), &migrations_folder).await?;
// One call:
let files = db.call(|db| FileRepository::find_all_files_in_folder(db, "C:\\replays")).await?;
// db.transaction().execute(async (trx) => { ... }):
db.transaction(|trx| {
    let file = FileRepository::insert_file(trx, &new_file)?;
    GameRepository::insert_game(trx, &NewGame { file_id: file._id, ..game })?;
    Ok(())
}).await?;
db.destroy().await;
```

- The repository functions have the TypeScript's names in snake_case and its parameters, are
  synchronous, and take `&Connection` first (the TypeScript's `db: Kysely<Database>` or `trx`).
  They are called inside `call` or `transaction`; the closure is the unit that the worker's mutex
  made of each query.
- Numbers that came from JavaScript and that SQLite sees (limits, ids in continuation values,
  filter values) are `f64` where the TypeScript's own type was `number` and the value reaches a
  statement: better-sqlite3 binds a number as an integer only when it is a 32-bit one, and as a
  real otherwise, and that shows (a `limit` of 2.5 is "SqliteError: datatype mismatch").
- `call_blocking`, `transaction_blocking`, `destroy_blocking` and `create_database_blocking` are
  the same for code that is not async (the tests, mostly). Not to be called on a runtime thread.
- Errors are `DatabaseError`; `to_string()` is what `${err}` gave in the original's log lines.
  An error that came through the worker reads "[object Object]" there (see below) and keeps
  SQLite's code in `code()` and its text in `sqlite_message()`.
- For SQL of their own (the replays package has some: `highlight_cache`, the folder rebase),
  `sqlite::{Statement, Param, all, run, all_objects}` run a statement as the worker did, and
  `kysely::{Expr, SelectQueryBuilder}` write conditions as kysely wrote them.
- `migrations_folder` is only named in a log line ("Running migrations in ..."): the migrations
  are compiled in. The original takes it from `app.getAppPath()` (dev) or `process.resourcesPath`.

Two things about the connection that are easy to lose (`database.rs`, `open_connection`):

- `SQLITE_DBCONFIG_ENABLE_QPSG` is on. Seen with EXPLAIN QUERY PLAN on both sides: better-sqlite3's
  SQLite plans a statement from its text alone, rusqlite's build of the same version plans it
  again with the bound values. With a bound `LIMIT` of 1 the plan of `searchPlayers` then differs,
  and with it the order of rows that tie. Which build option makes the difference was not looked
  for; with the switch on, every golden answer is the same.
- Statements are prepared for each run, not cached, as the worker did.

## When the opening goes on (`start.rs`)

The original's `createDatabase` ran its first steps on the main process's thread before
`setupReplaysIpc` returned ("Using database at", the `user_version` read, the version line, then
"Backing up database to" or "Applying SQLite PRAGMA settings..."), and everything after its first
`await` on Node's event loop, which Electron turns only once the app is ready: the backup's `rm`
and `rename`, and the driver's start. kysely-generic-sqlite starts its driver on the first query
with `import('kysely')`, a dynamic import of kysely's ES module build (about 200 files read through
the loop), and only after it starts kysely-sqlite-worker's thread, which opens the file. In a
second start of the launcher (`app.quit()` asked before ready), the process ended while that import
was still being read: a probe on the file reads and on `worker_threads` (2026-12-14, three second
starts) saw in each the import's 211 file reads begun and one of them answered when the process
ended, and no worker made. So its main.log has
"Applying SQLite PRAGMA settings..." and nothing of the database after it, and the file is never
opened by the worker.

Here the opening runs on a thread of its own, so the app says what it waits for:
`start::expect_create()` before the setup that calls `create_database` and `CreateStarted::wait`
after it (the first steps' lines come before the next module's, as in the original);
`start::MAIN_LOOP` (the backup's file calls) and `start::DRIVER` (the connection is opened, and
statements run, only once it is released: `Database::open`'s thread waits for it) are held by the
app from its start and released when the app is ready; a second start never releases `DRIVER`
(app PORT_NOTES, "Closing (22d)"). Unheld, nothing waits (tests, tools). `tests/start.rs`: the lines
before each first `await`, nothing after it and the file not opened while held (Windows: a file
SQLite has open cannot be renamed), the backup not made while `MAIN_LOOP` is held, all of it after.

## Golden files: how they are made

From `launcher/`:

```
node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/schema.golden.ts
node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/queries.golden.ts
node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/game_filter.golden.ts
node src-tauri/tools/golden/run.js src-tauri/crates/database/tests/golden/migration_order.golden.ts
```

(`filled.sqlite.gz` is written by `queries.golden.ts`, on Windows.)

`support.ts` finds better-sqlite3 and kysely from `src/database` (a script outside `src/` cannot
resolve them), stands in for `electron` and `electron-log`, and keeps the log lines. Scratch files
go to `E:\brawl-online-testing\tauri-launcher\database` (or `PPO_DATABASE_SCRATCH`).

## Known differences

- `Date.parse` of a migration's time: only the form `toISOString` writes is read.
- With `DEBUG_REPLAY_DATABASE=1` the original prints `Params:` with `console.debug`'s formatting
  of an array; here it is JSON.
- The `down` of each migration runs the SQL kysely would compile, but no golden file has it
  (nothing in the launcher runs a migration down).
- A text column that holds something other than text or NULL is an error here; better-sqlite3
  would give the number or the buffer. No statement of the launcher writes such a value.
- (No longer a difference: the backup's `rm(file, { force: true })` and `rename` are ppo-common's
  `node_fs::rm_blocking` and `node_fs::rename_sync`, libuv's calls, so a folder in the old database's place gives
  Node's ERR_FS_EISDIR, and an old backup another program holds open shared for delete is left pending, its name
  taken, so the backup's rename fails and the database is made again without one, as in the original; Rust's
  delete freed the name and the backup was made. `tests/backup_held.rs`, not in the original's tests, failed
  with Rust's delete.) The tests' scratch folders are written with the system's separators: Node's file errors
  name a path made absolute and normalized, which `node_fs::rm` does too but `node_fs::rename` does not yet
  (it names the paths as given), so a `/` in CARGO_TARGET_DIR made the two disagree in schema.json's log.

## Needs from others

- `gameFilterOf` (`@common/game_stages`): the replays package builds the game filter with it; this
  crate only takes the filter. The test of the game filter reads what the TypeScript's
  `gameFilterOf` gave from `tests/golden/game_filter.json`.
- The app: `create_database` needs the migrations folder for its log line (`app.getAppPath()` +
  `src/database/migrations` in dev, `process.resourcesPath` + `migrations` when packaged), and
  `ppo_core::AppInfo` has no app path.

Taken from ppo-common: `chunk::chunk` (`@common/chunk`) and `node_error::NodeError` (Node's text
for a failed rename or delete, in the log lines of the backup).

## Looks wrong in the original

1. `GameRepository.findGameByFileId` always throws "SqliteError: ambiguous column name: _id"
   (`where("_id", ...)` over the join of `file` and `game`). Nothing calls it. Ported as it is.
2. On Windows a file that is not a database is never recovered. `getDatabaseUserVersion` throws
   before its `close()`, the file stays open, the rename to `.bak` and the delete both fail with
   EBUSY, and `createDatabase` rejects with "Unable to recreate database. Please manually delete:
   <path>". Elsewhere the rename works and a new database is made.
3. When the migrations fail (a migration the launcher does not know, or out of order), the first
   Kysely instance is not destroyed, so on Windows the retry with a new file fails the same way.
4. An error from the worker is logged as "[object Object]": only its `code` crosses, in a plain
   object. So "Error initializing database: [object Object]" is all the log has.
5. `PRAGMA page_size = 8192` does nothing for a file: it comes after `journal_mode = WAL`. Pages
   are 4096 bytes. (An in-memory database does get 8192.)
6. The "Failed to execute migration" log line cannot happen: kysely gives the error and no results
   when the state of the migrations is wrong, and a migration that throws rolls all back.
7. A database from a newer launcher that has one more migration is taken for a broken one: backed
   up and made new (on Windows: see 3).
8. A new profile is left with a 0-byte `replays.sqlite.bak`: reading the version of a file that is
   not there creates it empty, its version 0 is not 2, so it is "backed up".
9. `searchGames` with a `limit` that is not whole fails with "SqliteError: datatype mismatch".
10. kysely warns "orderBy(array) is deprecated" for `searchGames` on every call (to the console).

## Test cases of the TypeScript

Each case has a Rust test of its name (in snake_case, a module for each `describe`) with its
assertions.

| Test file | Rust | Cases ported / total |
| --- | --- | --- |
| `tests/database.test.ts` | `tests/database.rs` | 5 / 5 |
| `tests/unique_constraint.test.ts` | `tests/unique_constraint.rs` | 2 / 2 |
| `tests/player_repository_search.test.ts` | `tests/player_repository_search.rs` | 3 / 3 |
| `tests/game_repository_filters.test.ts` | `tests/game_repository_filters.rs` | 45 / 45 |
| `filters/apply.test.ts` | `tests/apply.rs` | 17 / 17 |
| `filters/game_filter.test.ts` | `tests/game_filter.rs` | 7 / 7 |

`tests/init_test_db.ts` and `tests/mocks.ts` are `tests/common/mod.rs`. Where the original only
expects a failure (`rejects.toThrow()`), the Rust test also names SQLite's message. Three cases of
"Filter Negation" assert nothing in the original when no row comes back; the Rust tests also name
the rows.

## What is left

Nothing of `src/database` is left to port. Not checked:

- macOS and Linux: every test ran on Windows only. The queries of a system with "/" folders are
  checked there by setting the separator; the three scenarios that end differently where an open
  file can be renamed (not_a_database, future_migration, migrations_out_of_order) are skipped off
  Windows and have no golden answers from such a system.
- The `down` of the migrations and the "Known difference" about migration times.
- The order of migration names on a system whose locale is not en-US.
- `check_rust_db.ts` is run by hand, not by `cargo test`.
