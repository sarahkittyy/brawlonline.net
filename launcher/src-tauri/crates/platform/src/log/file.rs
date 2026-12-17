//! main.log's writer (electron-log 5.4.3's file transport, src/node/transports/file) with its
//! default options: every line is appended at once (`sync: true`), UTF-8, the system's line
//! end, and past `maxSize` (1 MiB) the file becomes `main.old.log` and a new one is begun. The
//! rename is ppo-common's `node_fs::rename_sync`, libuv's (MoveFileExW on Windows): when another
//! program holds main.old.log open shared for delete, the rename fails and the log keeps its end.

use ppo_common::fs_stat::PathStat as _;
use super::format::file_line;
use super::time::local_time;
use super::Message;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// `os.EOL`.
pub const EOL: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// `log.transports.file.maxSize`.
pub const MAX_SIZE: u64 = 1024 * 1024;

struct State {
    level: String,
    /// The registry made the file (FileRegistry.provide): the folder exists and the file is there.
    provided: bool,
    /// A file that could not be made is a NullFile: nothing is written to it.
    null: bool,
    /// `File.initialSize`: the file's size when it was first asked after a reset.
    initial_size: Option<u64>,
    /// `File.bytesWritten`: what this process appended since.
    bytes_written: u64,
}

pub struct FileTransport {
    path: PathBuf,
    max_size: u64,
    state: Mutex<State>,
}

/// `fs.writeFileSync(path, text, { flag: "a", mode: 0o666 })`.
fn append(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o666);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// The name a full log is kept under: `main.log` becomes `main.old.log`.
pub fn archive_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    path.with_file_name(format!("{stem}.old{ext}"))
}

impl FileTransport {
    pub fn new(path: PathBuf, level: &str) -> Self {
        Self::with_max_size(path, level, MAX_SIZE)
    }

    pub fn with_max_size(path: PathBuf, level: &str, max_size: u64) -> Self {
        // FileRegistry.provide: path.resolve(filePath).
        let path = std::path::absolute(&path).unwrap_or(path);
        Self {
            path,
            max_size,
            state: Mutex::new(State { level: level.to_string(), provided: false, null: false, initial_size: None, bytes_written: 0 }),
        }
    }

    /// `log.transports.file.getFile().path`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn level(&self) -> String {
        self.state.lock().unwrap().level.clone()
    }

    /// `log.transports.file.level = level`.
    pub fn set_level(&self, level: &str) {
        self.state.lock().unwrap().level = level.to_string();
    }

    /// Writes a message that has passed the level filter. `report` gets what is printed on the
    /// console when the file gives trouble (`electron-log.transports.file: ...`).
    pub fn write(&self, message: &Message, label_length: usize, report: &dyn Fn(&str, Option<String>)) {
        let mut state = self.state.lock().unwrap();
        // getFile: the registry makes the folder and the file the first time.
        if !state.provided {
            state.provided = true;
            let made = self.path.parent().map_or(Ok(()), ppo_common::fs_stat::create_dir_all).and_then(|()| append(&self.path, ""));
            if let Err(err) = made {
                state.null = true;
                let syscall = if self.path.parent().is_some_and(|dir| !dir.fs_is_dir()) { "mkdir" } else { "open" };
                report(&format!("Can't write to {}", self.path.display()), Some(crate::node_error::message(&err, syscall, &self.path, None)));
            }
        }

        // file.size > maxSize (a NullFile's size is 0)
        if !state.null {
            let initial_size = *state.initial_size.get_or_insert_with(|| ppo_common::fs_stat::metadata(&self.path).map(|m| m.len()).unwrap_or(0));
            let need_log_rotation = self.max_size > 0 && initial_size + state.bytes_written > self.max_size;
            if need_log_rotation {
                self.archive(&mut state, report);
                // file.reset()
                state.initial_size = None;
                state.bytes_written = 0;
            }
        }

        let content = file_line(&local_time(message.date), &message.level, message.scope.as_deref(), label_length, &message.data);
        if !state.null {
            self.write_line(&mut state, &content, report);
        }
    }

    /// File.writeLine.
    fn write_line(&self, state: &mut State, text: &str, report: &dyn Fn(&str, Option<String>)) {
        let text = format!("{text}{EOL}");
        match append(&self.path, &text) {
            Ok(()) => state.bytes_written += text.len() as u64,
            Err(err) => report(
                &format!("Can't write to {}", self.path.display()),
                Some(format!("Couldn't write to {}. {}", self.path.display(), crate::node_error::message(&err, "open", &self.path, None))),
            ),
        }
    }

    /// transport.archiveLogFn: the file takes its `.old` name; when it cannot, only its end is kept.
    fn archive(&self, state: &mut State, report: &dyn Fn(&str, Option<String>)) {
        let old_path = archive_path(&self.path);
        // (libuv's rename: MoveFileExW, which fails on an .old file another program has open)
        if let Err(err) = ppo_common::node_fs::rename_sync(&self.path, &old_path) {
            report("Could not rotate log", Some(err.message));
            let quarter_of_max_size = (self.max_size as f64 / 4.0).round() as u64;
            self.crop(state, quarter_of_max_size.min(256 * 1024), report);
        }
    }

    /// File.crop: the file is begun again with `[log cropped]` and its last `bytes_after` bytes.
    fn crop(&self, state: &mut State, bytes_after: u64, report: &dyn Fn(&str, Option<String>)) {
        let bytes_after = if bytes_after == 0 { 4096 } else { bytes_after };
        let cropped = (|| -> std::io::Result<()> {
            let content = read_from_end(&self.path, bytes_after)?;
            // file.clear()
            match std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(&self.path) {
                Ok(_) => {
                    state.initial_size = None;
                    state.bytes_written = 0;
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => report(&format!("Can't write to {}", self.path.display()), Some(crate::node_error::message(&err, "open", &self.path, None))),
            }
            self.write_line(state, &format!("[log cropped]{EOL}{content}"), report);
            Ok(())
        })();
        if let Err(err) = cropped {
            report(
                &format!("Can't write to {}", self.path.display()),
                Some(format!("Couldn't crop file {}. {}", self.path.display(), crate::node_error::message(&err, "open", &self.path, None))),
            );
        }
    }
}

/// readFileSyncFromEnd: the file's last bytes, read as UTF-8.
fn read_from_end(path: &Path, bytes_count: u64) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let size = ppo_common::fs_stat::file_len(&file)?;
    let read_length = size.min(bytes_count);
    file.seek(SeekFrom::Start(size.saturating_sub(bytes_count)))?;
    let mut buffer = vec![0u8; read_length as usize];
    file.read_exact(&mut buffer)?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}
