//! Node's `fs/promises` file handles as pack.ts and card_files.ts use them (`open`, positional
//! `read` and `write`, `truncate`, `sync`, `stat`), each call on a blocking thread. Not a file of
//! the TypeScript.

use crate::error::{io, io_call, GamesError, GamesResult};
use ppo_brawl_assets::fat32::{read_at, write_at};
use std::fs::{File, OpenOptions};
use std::sync::Arc;

pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.expect("a blocking file task")
}

#[derive(Clone)]
pub(crate) struct Handle(Arc<File>);

impl Handle {
    /// `open(file, "a+")` (made when it is not there), closed, then `open(file, "r+")`.
    pub async fn open_or_create(path: &str) -> GamesResult<Handle> {
        let p = path.to_owned();
        blocking(move || {
            OpenOptions::new().append(true).read(true).create(true).open(&p).map_err(|e| io(&e, "open", &p))?;
            let file = OpenOptions::new().read(true).write(true).open(&p).map_err(|e| io(&e, "open", &p))?;
            Ok(Handle(Arc::new(file)))
        })
        .await
    }

    /// `open(file, "r")`.
    pub async fn open_read(path: &str) -> GamesResult<Handle> {
        let p = path.to_owned();
        blocking(move || File::open(&p).map(|f| Handle(Arc::new(f))).map_err(|e| io(&e, "open", &p))).await
    }

    pub async fn size(&self) -> GamesResult<u64> {
        let f = self.0.clone();
        blocking(move || f.metadata().map(|m| m.len()).map_err(|e| io_call(&e, "fstat"))).await
    }

    pub async fn truncate(&self, len: u64) -> GamesResult<()> {
        let f = self.0.clone();
        blocking(move || f.set_len(len).map_err(|e| io_call(&e, "ftruncate"))).await
    }

    pub async fn sync(&self) -> GamesResult<()> {
        let f = self.0.clone();
        blocking(move || f.sync_all().map_err(|e| io_call(&e, "fsync"))).await
    }

    /// Runs `f` with the file on a blocking thread.
    pub async fn with<T: Send + 'static>(&self, f: impl FnOnce(&File) -> GamesResult<T> + Send + 'static) -> GamesResult<T> {
        let file = self.0.clone();
        blocking(move || f(&file)).await
    }

    pub async fn write(&self, data: Vec<u8>, position: u64) -> GamesResult<()> {
        self.with(move |f| write_all_at(f, &data, position)).await
    }
}

/// `handle.read(buffer, at, length, position)`: one read, as many bytes as it gave.
pub(crate) fn read_once(file: &File, buf: &mut [u8], position: u64) -> GamesResult<usize> {
    read_at(file, buf, position).map_err(|e| io_call(&e, "read"))
}

/// `handle.write(data, 0, data.length, position)`.
pub(crate) fn write_all_at(file: &File, data: &[u8], position: u64) -> GamesResult<()> {
    let mut done = 0;
    while done < data.len() {
        let n = write_at(file, &data[done..], position + done as u64).map_err(|e| io_call(&e, "write"))?;
        if n == 0 {
            return Err(GamesError::error("write wrote nothing"));
        }
        done += n;
    }
    Ok(())
}
