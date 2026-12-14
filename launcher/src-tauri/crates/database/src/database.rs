//! The launcher's handle on its replay database: the original's `Kysely<Database>` over
//! kysely-sqlite-worker, which ran SQLite in a worker thread and took one statement at a time.
//!
//! [`Database`] owns a thread with the one connection. Work is given to it as closures, which run
//! there one after the other in the order they were given: nothing of SQLite runs on the caller's
//! thread, so an async task never waits on the disk.
//!
//! ```ignore
//! let count = db.call(move |db| GameRepository::count_games(db, folder.as_deref(), &filters)).await?;
//! let added = db.transaction(move |trx| {
//!     let file = FileRepository::insert_file(trx, &new_file)?;
//!     GameRepository::insert_game(trx, &NewGame { file_id: file._id, ..new_game })
//! }).await?;
//! ```
//!
//! A closure is the unit that cannot be interleaved (in the original it was a single statement,
//! or a whole `db.transaction().execute(...)`): keep one to what the original awaited as one, so
//! a long sync does not hold up a page's query for longer than it did.

use std::sync::mpsc;
use std::sync::Arc;
use std::thread;

use rusqlite::Connection;
use tokio::sync::oneshot;

use crate::error::DatabaseError;
use crate::sqlite::{run, Statement};

type Job = Box<dyn FnOnce(&mut Worker) + Send>;

/// What the thread holds: the connection, or why there is none.
enum Worker {
    Open(Connection),
    /// The connection could not be opened: every call fails with this, as each query of a kysely
    /// whose driver failed to start did.
    Failed(DatabaseError),
    Destroyed,
}

/// The replay database. Clones are the same database.
#[derive(Clone)]
pub struct Database {
    jobs: Arc<mpsc::Sender<Job>>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Database")
    }
}

impl Database {
    /// Opens `source` (a file's path, or ":memory:") on a thread of its own:
    /// `new Kysely({ dialect: new SqliteWorkerDialect({ source }) })`. Like it, this does not
    /// fail: a database that cannot be opened fails each call. The file is opened when the driver
    /// may start ([`crate::start::DRIVER`]: at once unless the app holds it), and calls wait for it.
    pub fn open(source: &str) -> Database {
        let (jobs, queue) = mpsc::channel::<Job>();
        let source = source.to_string();
        thread::Builder::new()
            .name("replay-database".to_string())
            .spawn(move || {
                crate::start::DRIVER.pass();
                let mut worker = match open_connection(&source) {
                    Ok(connection) => Worker::Open(connection),
                    Err(error) => Worker::Failed(error),
                };
                while let Ok(job) = queue.recv() {
                    job(&mut worker);
                }
            })
            .expect("the replay database's thread starts");
        Database { jobs: Arc::new(jobs) }
    }

    fn post<T, F>(&self, f: F) -> oneshot::Receiver<Result<T, DatabaseError>>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, DatabaseError> + Send + 'static,
    {
        let (answer, receiver) = oneshot::channel();
        let job: Job = Box::new(move |worker: &mut Worker| {
            let result = match worker {
                Worker::Open(connection) => f(connection),
                Worker::Failed(error) => Err(error.clone()),
                Worker::Destroyed => Err(DatabaseError::error("driver has already been destroyed")),
            };
            // SQLite's own failures cross the worker's boundary without their text (error.rs).
            let _ = answer.send(result.map_err(DatabaseError::through_worker));
        });
        // The thread only ends when every handle is gone, so this is received.
        let _ = self.jobs.send(job);
        receiver
    }

    /// Runs `f` with the connection, on the database's thread, after everything given before it.
    pub async fn call<T, F>(&self, f: F) -> Result<T, DatabaseError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, DatabaseError> + Send + 'static,
    {
        self.post(f).await.unwrap_or_else(|_| Err(DatabaseError::error("the database's thread has stopped")))
    }

    /// [`Database::call`] for a caller that is not async: waits on this thread. Not for an async
    /// task (it would hold the runtime's thread).
    pub fn call_blocking<T, F>(&self, f: F) -> Result<T, DatabaseError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, DatabaseError> + Send + 'static,
    {
        self.post(f).blocking_recv().unwrap_or_else(|_| Err(DatabaseError::error("the database's thread has stopped")))
    }

    /// `db.transaction().execute(f)`: `begin`, `f`, then `commit`, or `rollback` when `f` fails
    /// (its error is the answer).
    pub async fn transaction<T, F>(&self, f: F) -> Result<T, DatabaseError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, DatabaseError> + Send + 'static,
    {
        self.call(move |db| transaction(db, f)).await
    }

    /// [`Database::transaction`] for a caller that is not async.
    pub fn transaction_blocking<T, F>(&self, f: F) -> Result<T, DatabaseError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, DatabaseError> + Send + 'static,
    {
        self.call_blocking(move |db| transaction(db, f))
    }

    /// `db.destroy()`: closes the connection, after everything given before. Calls after it fail.
    pub async fn destroy(&self) {
        let (done, receiver) = oneshot::channel();
        let _ = self.jobs.send(Box::new(move |worker: &mut Worker| {
            *worker = Worker::Destroyed;
            let _ = done.send(());
        }));
        let _ = receiver.await;
    }

    /// [`Database::destroy`] for a caller that is not async.
    pub fn destroy_blocking(&self) {
        let (done, receiver) = oneshot::channel();
        let _ = self.jobs.send(Box::new(move |worker: &mut Worker| {
            *worker = Worker::Destroyed;
            let _ = done.send(());
        }));
        let _ = receiver.blocking_recv();
    }
}

/// kysely's transaction on a connection: for code that already runs on the database's thread.
pub fn transaction<T>(db: &Connection, f: impl FnOnce(&Connection) -> Result<T, DatabaseError>) -> Result<T, DatabaseError> {
    run(db, &Statement::raw("begin"))?;
    match f(db) {
        Ok(answer) => {
            run(db, &Statement::raw("commit"))?;
            Ok(answer)
        }
        Err(error) => {
            let _ = run(db, &Statement::raw("rollback"));
            Err(error)
        }
    }
}

/// `new Database(source)` of better-sqlite3: the connection as that library set it up. It checks
/// the folder first, has foreign keys on (its build's default), waits 5 s on a locked file (its
/// `timeout`, which is rusqlite's too), and plans statements by their text alone.
pub fn open_connection(source: &str) -> Result<Connection, DatabaseError> {
    if source != ":memory:" && !source.is_empty() {
        let directory = std::path::Path::new(source).parent().filter(|parent| !parent.as_os_str().is_empty());
        if let Some(directory) = directory {
            if !directory.exists() {
                return Err(DatabaseError::TypeError("Cannot open database because the directory does not exist".to_string()));
            }
        }
    }
    let connection = Connection::open(source)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    // Seen with EXPLAIN QUERY PLAN in both: better-sqlite3's SQLite plans a statement without
    // looking at the values bound to it (with `limit ?` bound to 1 it keeps the plan of any limit),
    // where rusqlite's build of the same SQLite plans again for the 1, and then reads the rows of
    // PlayerRepository::search_players' ties in another order. Which build option makes the
    // difference was not looked for. This is SQLite's "query planner stability guarantee" switch,
    // which gives what better-sqlite3 does: a plan that depends on the statement's text alone.
    connection.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
    Ok(connection)
}
