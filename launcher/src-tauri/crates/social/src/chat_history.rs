//! social/chat_history.ts.
//!
//! Direct message history on disk (docs/social-protocol.md §8), main process. Every line of a
//! conversation, sent or received, is appended to its file; the chat window reads it back a page at a
//! time, newest first, as the player scrolls up.
//!
//! Layout: `<dir>/<own uid>/<their uid>/<n>.jsonl`, one JSON object per line
//! (`{"i": id, "o": 1 when sent, "t": text, "a": unix ms}`; a received line also keeps its signature for a report:
//! `"q": seq, "s": sig`, and `"r"`, the text as signed, when the cleaner changed it), `n` an eight-digit chunk number that
//! grows. A chunk is closed at CHUNK_BYTES, so a page never reads more than a chunk or two whatever
//! the history's length. Every account on the PC shares one budget (MAX_BYTES, MAX_CHUNKS): over it,
//! the chunk whose newest line is the oldest goes, so the oldest messages are cleared first.
//!
//! Each conversation's folder also keeps `player.json`, the other player as last seen (name, code,
//! main, flag), so the messages list (the chat bar's pinned button) can name a player who is offline.
//! It is rewritten when that changes and deleted with the folder's last chunk.
//!
//! The files are the launcher's own, but they are still read as untrusted: a line that doesn't parse
//! or whose text doesn't survive the chat cleaner is skipped.

use crate::chat_text::{clean_text, MAX_TEXT_CODE_POINTS};
use crate::js::{json_stringify, slice_whole};
use crate::shared_files::{is_uid, read_utf8};
use crate::types::{ChatLine, ChatProof, HistoryPage};
use indexmap::IndexMap;
use ppo_common::js::{json_string, number_to_string};
use ppo_core::Scope;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

const LOG: Scope = Scope::new("chat-history");

/// A signed message's text, at most (docs/chat-protocol.md §4).
pub const MAX_SIGNED_TEXT_BYTES: usize = 300;

/// All accounts' history together, at most.
pub const MAX_BYTES: u64 = 32 * 1024 * 1024;
/// Chunk files at most (many one-line conversations would otherwise be many small files).
pub const MAX_CHUNKS: usize = 4096;
/// A chunk is closed once it holds this much.
pub const CHUNK_BYTES: u64 = 64 * 1024;
/// Lines per page.
pub const PAGE_LINES: usize = 50;
/// A chunk bigger than this wasn't written by us: it isn't read.
const MAX_READ_BYTES: u64 = 4 * CHUNK_BYTES;
const MAX_ID_CHARS: usize = 64;

const PLAYER_FILE: &str = "player.json";
/// A player.json bigger than this wasn't written by us: it isn't read.
const MAX_PLAYER_BYTES: u64 = 8 * 1024;
/// Conversations the messages list shows at most.
pub const MAX_CONVERSATIONS: usize = 200;

fn chunk_name(n: u64) -> String {
    format!("{n:08}.jsonl")
}

/// `/^(\d{8})\.jsonl$/`: the chunk's number.
fn chunk_number(name: &str) -> Option<u64> {
    let digits = name.strip_suffix(".jsonl")?;
    (digits.len() == 8 && digits.bytes().all(|c| c.is_ascii_digit())).then(|| digits.parse().expect("eight digits"))
}

struct Chunk {
    file: PathBuf,
    bytes: u64,
    /// Newest line's write, ms.
    newest: f64,
}

#[derive(Clone, Default)]
pub struct ChatHistoryOptions {
    pub max_bytes: Option<u64>,
    pub max_chunks: Option<usize>,
    pub chunk_bytes: Option<u64>,
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
}

/// A line as stored, or `None` when it can't be used.
pub fn parse_stored_line(raw: &str) -> Option<ChatLine> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let id = v.get("i")?.as_str()?;
    if id.is_empty() || ppo_common::js::length(id) > MAX_ID_CHARS {
        return None;
    }
    let (t, a) = (v.get("t")?.as_str()?, v.get("a")?.as_f64()?);
    let text = clean_text(slice_whole(t, 1024)?, MAX_TEXT_CODE_POINTS)?;
    let own = v.get("o").and_then(Value::as_f64) == Some(1.0);
    let proof = if own { None } else { parse_proof(v.get("q"), v.get("s"), v.get("r")) };
    Some(ChatLine { id: id.to_owned(), own, text, at: a, proof })
}

/// A line's signature (stored as `q`, `s`, `r`), or `None` when it has none or it isn't well formed.
/// An argument that is `None` is `undefined`.
pub fn parse_proof(seq: Option<&Value>, sig: Option<&Value>, raw: Option<&Value>) -> Option<ChatProof> {
    let seq = seq?.as_str()?;
    // /^[1-9]\d{0,15}$/ and a safe integer
    let digits = seq.as_bytes();
    if digits.is_empty() || digits.len() > 16 || digits[0] == b'0' || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if seq.parse::<u64>().ok()? > 9_007_199_254_740_991 {
        return None;
    }
    let sig = sig?.as_str()?;
    if sig.len() != 128 || !sig.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let Some(raw) = raw else {
        return Some(ChatProof { seq: seq.to_owned(), sig: sig.to_owned(), raw: None });
    };
    let raw = raw.as_str()?;
    (1..=MAX_SIGNED_TEXT_BYTES)
        .contains(&raw.len())
        .then(|| ChatProof { seq: seq.to_owned(), sig: sig.to_owned(), raw: Some(raw.to_owned()) })
}

/// A line as its chunk holds it, with the newline.
pub fn stored_line(line: &ChatLine) -> String {
    let mut data = format!(
        "{{\"i\":{},\"o\":{},\"t\":{},\"a\":{}",
        json_string(&line.id),
        if line.own { 1 } else { 0 },
        json_string(&line.text),
        number_to_string(line.at)
    );
    if let Some(p) = &line.proof {
        data.push_str(&format!(",\"q\":{},\"s\":{}", json_string(&p.seq), json_string(&p.sig)));
        if let Some(raw) = &p.raw {
            data.push_str(&format!(",\"r\":{}", json_string(raw)));
        }
    }
    data.push_str("}\n");
    data
}

/// A conversation on disk, for the messages list.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredConversation {
    pub uid: String,
    /// `player.json` as stored (unchecked); `None` when there is none.
    pub player: Option<Value>,
    pub last: ChatLine,
}

/// A folder's names as Node's `readdir` lists them: libuv sorts them by their bytes, except on
/// Windows, where they come as the system gives them.
fn readdir(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut names: Vec<String> =
        fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    if !cfg!(windows) {
        names.sort();
    }
    Ok(names)
}

fn mtime_ms(st: &fs::Metadata) -> f64 {
    st.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

/// What the queue's jobs work on: only one runs at a time.
struct Disk {
    dir: PathBuf,
    max_bytes: u64,
    max_chunks: usize,
    chunk_bytes: u64,
    now: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// Every chunk on disk, by path; read from the folder on first use.
    chunks: Option<IndexMap<PathBuf, Chunk>>,
    total: u64,
    /// The chunk being written per conversation folder: its number.
    current: HashMap<PathBuf, u64>,
    /// The player.json last written or read per conversation folder (its JSON).
    players: Arc<Mutex<HashMap<PathBuf, String>>>,
}

type Job = Box<dyn FnOnce(&mut Disk) + Send>;

struct Queue {
    jobs: VecDeque<Job>,
    running: bool,
}

pub struct ChatHistory {
    dir: PathBuf,
    disk: Arc<Mutex<Disk>>,
    /// The player.json last written or read per conversation folder (its JSON).
    players: Arc<Mutex<HashMap<PathBuf, String>>>,
    /// Writes and reads, one at a time and in order, so a page sees every line appended before it.
    queue: Arc<Mutex<Queue>>,
}

impl ChatHistory {
    pub fn new(dir: impl Into<PathBuf>, opts: ChatHistoryOptions) -> Self {
        let dir = dir.into();
        let players = Arc::new(Mutex::new(HashMap::new()));
        let disk = Disk {
            dir: dir.clone(),
            max_bytes: opts.max_bytes.unwrap_or(MAX_BYTES),
            max_chunks: opts.max_chunks.unwrap_or(MAX_CHUNKS),
            chunk_bytes: opts.chunk_bytes.unwrap_or(CHUNK_BYTES),
            now: opts.now.unwrap_or_else(|| Arc::new(crate::js::date_now)),
            chunks: None,
            total: 0,
            current: HashMap::new(),
            players: players.clone(),
        };
        Self {
            dir,
            disk: Arc::new(Mutex::new(disk)),
            players,
            queue: Arc::new(Mutex::new(Queue { jobs: VecDeque::new(), running: false })),
        }
    }

    /// Puts a job at the queue's end. The jobs run on a thread of their own, started when the queue
    /// was idle (the TypeScript chained promises; the files were written in the same order).
    fn enqueue_job(&self, job: Job) {
        let mut queue = self.queue.lock().unwrap();
        queue.jobs.push_back(job);
        if queue.running {
            return;
        }
        queue.running = true;
        let (queue, disk) = (self.queue.clone(), self.disk.clone());
        std::thread::spawn(move || loop {
            let job = {
                let mut queue = queue.lock().unwrap();
                match queue.jobs.pop_front() {
                    Some(job) => job,
                    None => {
                        queue.running = false;
                        return;
                    }
                }
            };
            job(&mut disk.lock().unwrap());
        });
    }

    async fn enqueue<T: Send + 'static>(&self, work: impl FnOnce(&mut Disk) -> T + Send + 'static) -> T {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.enqueue_job(Box::new(move |disk| {
            let _ = tx.send(work(disk));
        }));
        rx.await.expect("the history's queue runs every job")
    }

    /// Waits for the writes so far (tests, and before quitting).
    pub async fn flush(&self) {
        self.enqueue(|_| ()).await
    }

    fn conv_dir(&self, me: &str, them: &str) -> PathBuf {
        self.dir.join(me).join(them)
    }

    /// Adds a line to the conversation between `me` and `them` (written in the background).
    pub fn append(&self, me: &str, them: &str, line: &ChatLine) {
        if !is_uid(me) || !is_uid(them) || me == them {
            return;
        }
        let data = stored_line(line);
        let dir = self.conv_dir(me, them);
        self.enqueue_job(Box::new(move |disk| {
            if let Err(err) = disk.write(&dir, &data) {
                LOG.warn(format!("can't save a chat line {err}"));
            }
        }));
    }

    /// Keeps who the other player of a conversation is (`player.json`), written in the background
    /// when it changed. `player` is plain data (the client checks it again when it reads it back).
    pub fn set_player(&self, me: &str, them: &str, player: &Value) {
        if !is_uid(me) || !is_uid(them) || me == them {
            return;
        }
        let dir = self.conv_dir(me, them);
        let json = json_stringify(player);
        {
            let mut players = self.players.lock().unwrap();
            if players.get(&dir) == Some(&json) || json.len() as u64 > MAX_PLAYER_BYTES {
                return;
            }
            players.insert(dir.clone(), json.clone());
        }
        let players = self.players.clone();
        self.enqueue_job(Box::new(move |_| {
            // Only beside a history: the folder goes when its last chunk does.
            if chunk_numbers(&dir).is_empty() {
                players.lock().unwrap().remove(&dir);
                return;
            }
            let file = dir.join(PLAYER_FILE);
            let tmp = dir.join(format!("{PLAYER_FILE}.tmp"));
            // (libuv's rename: MoveFileExW, EPERM on a held or read-only player.json)
            let saved = fs::write(&tmp, &json)
                .map_err(|err| ppo_common::node_error::NodeError::from_io(&err, "open", &tmp))
                .and_then(|()| ppo_common::node_fs::rename_sync(&tmp, &file));
            if let Err(err) = saved {
                players.lock().unwrap().remove(&dir);
                LOG.warn(format!("can't save a chat's player {err}"));
            }
        }));
    }

    /// `me`'s conversations, the one with the newest line first: the other player's uid, their
    /// `player.json` as stored (unchecked, `None` when there is none) and the newest line.
    pub async fn conversations(&self, me: &str, limit: Option<usize>) -> Vec<StoredConversation> {
        let limit = limit.unwrap_or(MAX_CONVERSATIONS);
        let me = me.to_owned();
        let players = self.players.clone();
        self.enqueue(move |disk| {
            if !is_uid(&me) {
                return Vec::new();
            }
            let base = disk.dir.join(&me);
            let chunks = disk.scan();
            // Each conversation's newest chunk, from what is known of the folder (no reads).
            let mut newest: IndexMap<PathBuf, &Chunk> = IndexMap::new();
            for c in chunks.values() {
                let Some(dir) = c.file.parent() else { continue };
                if dir.parent() != Some(base.as_path()) {
                    continue;
                }
                let replace = match newest.get(dir) {
                    None => true,
                    Some(had) => c.newest > had.newest || (c.newest == had.newest && c.file > had.file),
                };
                if replace {
                    newest.insert(dir.to_path_buf(), c);
                }
            }
            let mut order: Vec<&Chunk> = newest.into_values().collect();
            order.sort_by(|a, b| b.newest.total_cmp(&a.newest));
            let mut out: Vec<StoredConversation> = Vec::new();
            for c in order {
                if out.len() >= limit {
                    break;
                }
                let dir = c.file.parent().expect("a chunk is in a folder");
                let uid = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !is_uid(&uid) || uid == me {
                    continue;
                }
                if let Some(last) = read_chunk(&c.file).pop() {
                    out.push(StoredConversation { uid, player: read_player(dir, &players), last });
                }
            }
            out.sort_by(|a, b| b.last.at.total_cmp(&a.last.at));
            out
        })
        .await
    }

    /// Up to `limit` lines older than `before` (a page's cursor; `None`: from the newest), oldest first,
    /// skipping the lines in `exclude` (the ones the window already has from this session). The page's
    /// `before` reads the next older page; `None` when the history's start was reached.
    pub async fn page(
        &self,
        me: &str,
        them: &str,
        before: Option<&str>,
        exclude: impl FnOnce() -> HashSet<String> + Send + 'static,
        limit: Option<usize>,
    ) -> HistoryPage {
        let limit = limit.unwrap_or(PAGE_LINES);
        let valid = is_uid(me) && is_uid(them);
        let dir = self.conv_dir(me, them);
        let before = before.map(str::to_owned);
        self.enqueue(move |_| {
            if !valid {
                return HistoryPage::empty();
            }
            // Infinity: every chunk, every line.
            let (mut chunk, mut index) = (u64::MAX, usize::MAX);
            if let Some(before) = &before {
                // /^(\d{1,8}):(\d{1,6})$/
                let digits = |s: &str, max: usize| (1..=max).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit());
                match before.split_once(':') {
                    Some((c, i)) if digits(c, 8) && digits(i, 6) => {
                        chunk = c.parse().expect("digits");
                        index = i.parse().expect("digits");
                    }
                    _ => return HistoryPage::empty(),
                }
            }
            let skip = exclude();
            let mut numbers: Vec<u64> = chunk_numbers(&dir).into_iter().filter(|n| *n <= chunk).collect();
            numbers.reverse();
            let mut out: Vec<ChatLine> = Vec::new();
            for &n in &numbers {
                let mut lines = read_chunk(&dir.join(chunk_name(n)));
                let mut i = if n == chunk { index.min(lines.len()) } else { lines.len() };
                lines.truncate(i);
                while let Some(line) = lines.pop() {
                    i -= 1;
                    if !skip.contains(&line.id) {
                        out.push(line);
                        if out.len() >= limit {
                            out.reverse();
                            // Nothing older: no cursor, so the window doesn't ask again.
                            let more = i > 0 || numbers.iter().any(|m| *m < n);
                            return HistoryPage { lines: out, before: more.then(|| format!("{n}:{i}")) };
                        }
                    }
                }
            }
            out.reverse();
            HistoryPage { lines: out, before: None }
        })
        .await
    }
}

/// The chunk numbers in a conversation's folder, oldest first.
fn chunk_numbers(dir: &Path) -> Vec<u64> {
    let mut out: Vec<u64> = readdir(dir).unwrap_or_default().iter().filter_map(|name| chunk_number(name)).collect();
    out.sort();
    out
}

fn read_player(dir: &Path, players: &Mutex<HashMap<PathBuf, String>>) -> Option<Value> {
    let file = dir.join(PLAYER_FILE);
    if fs::metadata(&file).ok()?.len() > MAX_PLAYER_BYTES {
        return None;
    }
    let v: Value = serde_json::from_str(&read_utf8(&file).ok()?).ok()?;
    players.lock().unwrap().insert(dir.to_path_buf(), json_stringify(&v));
    Some(v)
}

fn read_chunk(file: &Path) -> Vec<ChatLine> {
    let Ok(st) = fs::metadata(file) else {
        return Vec::new();
    };
    if st.len() > MAX_READ_BYTES {
        return Vec::new();
    }
    let Ok(text) = read_utf8(file) else {
        return Vec::new();
    };
    text.split('\n').filter(|raw| !raw.is_empty()).filter_map(parse_stored_line).collect()
}

impl Disk {
    fn scan(&mut self) -> &mut IndexMap<PathBuf, Chunk> {
        if self.chunks.is_none() {
            let mut chunks = IndexMap::new();
            let list = |d: &Path| readdir(d).unwrap_or_default();
            for me in list(&self.dir).into_iter().filter(|n| is_uid(n)) {
                for them in list(&self.dir.join(&me)).into_iter().filter(|n| is_uid(n)) {
                    let dir = self.dir.join(&me).join(&them);
                    for n in chunk_numbers(&dir) {
                        let file = dir.join(chunk_name(n));
                        // Else: gone meanwhile.
                        if let Ok(st) = fs::metadata(&file) {
                            chunks.insert(file.clone(), Chunk { file, bytes: st.len(), newest: mtime_ms(&st) });
                        }
                    }
                }
            }
            self.total = chunks.values().map(|c| c.bytes).sum();
            self.chunks = Some(chunks);
        }
        self.chunks.as_mut().expect("scanned")
    }

    fn write(&mut self, dir: &Path, data: &str) -> std::io::Result<()> {
        let chunk_bytes = self.chunk_bytes;
        self.scan();
        let bytes = data.len() as u64;
        let mut n = match self.current.get(dir) {
            Some(n) => *n,
            None => chunk_numbers(dir).pop().unwrap_or(0),
        };
        let mut file = dir.join(chunk_name(n));
        let chunks = self.chunks.as_mut().expect("scanned");
        if chunks.get(&file).is_some_and(|cur| cur.bytes + bytes > chunk_bytes) {
            n += 1;
            file = dir.join(chunk_name(n));
        }
        fs::create_dir_all(dir)?;
        fs::OpenOptions::new().append(true).create(true).open(&file)?.write_all(data.as_bytes())?;
        self.current.insert(dir.to_path_buf(), n);
        let now = (self.now)();
        let chunk = chunks.entry(file.clone()).or_insert_with(|| Chunk { file: file.clone(), bytes: 0, newest: 0.0 });
        chunk.bytes += bytes;
        chunk.newest = now;
        self.total += bytes;
        self.evict(&file);
        Ok(())
    }

    /// Deletes the chunks with the oldest lines until the history fits (never `keep`, just written).
    fn evict(&mut self, keep: &Path) {
        let chunks = self.chunks.as_mut().expect("scanned");
        while (self.total > self.max_bytes || chunks.len() > self.max_chunks) && chunks.len() > 1 {
            let mut oldest: Option<&Chunk> = None;
            for c in chunks.values() {
                if c.file != keep && oldest.is_none_or(|o| c.newest < o.newest) {
                    oldest = Some(c);
                }
            }
            let Some(oldest) = oldest.map(|c| c.file.clone()) else {
                return;
            };
            let gone = chunks.shift_remove(&oldest).expect("it was listed");
            self.total -= gone.bytes;
            // (libuv's unlink: a chunk another program holds open shared for delete is left pending)
            if let Err(err) = ppo_common::node_fs::unlink_sync(&gone.file) {
                if err.code != "ENOENT" {
                    LOG.warn(format!("can't delete old chat history {err}"));
                }
            }
            let dir = gone.file.parent().expect("a chunk is in a folder").to_path_buf();
            if chunk_numbers(&dir).is_empty() {
                self.current.remove(&dir);
                self.players.lock().unwrap().remove(&dir);
                let _ = ppo_common::node_fs::unlink_sync(&dir.join(PLAYER_FILE));
                let _ = ppo_common::node_fs::rmdir_sync(&dir);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! social/chat_history.test.ts
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};

    const ME: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const BOB: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const CAROL: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
    const OTHER_ME: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

    fn none() -> HashSet<String> {
        HashSet::new()
    }

    fn line(n: u32, own: bool) -> ChatLine {
        ChatLine { id: format!("id-{n}"), own, text: format!("message {n}"), at: 1000.0 + n as f64, proof: None }
    }

    fn texts(lines: &[ChatLine]) -> Vec<String> {
        lines.iter().map(|l| l.text.clone()).collect()
    }

    /// The tests' folder and clock (`now = () => clock++`).
    struct Fixture {
        dir: PathBuf,
        clock: Arc<AtomicU64>,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("chat-history-{}", uuid::Uuid::new_v4().simple()));
            fs::create_dir_all(&dir).unwrap();
            Self { dir, clock: Arc::new(AtomicU64::new(crate::js::date_now() as u64)) }
        }

        fn history(&self, chunk_bytes: Option<u64>, max_bytes: Option<u64>, max_chunks: Option<usize>) -> ChatHistory {
            let clock = self.clock.clone();
            ChatHistory::new(
                &self.dir,
                ChatHistoryOptions {
                    chunk_bytes,
                    max_bytes,
                    max_chunks,
                    now: Some(Arc::new(move || clock.fetch_add(1, Ordering::SeqCst) as f64)),
                },
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[tokio::test]
    async fn reads_a_conversation_back_a_page_at_a_time_newest_page_first() {
        let f = Fixture::new();
        let h = f.history(Some(400), None, None);
        for i in 1..=23 {
            h.append(ME, BOB, &line(i, i % 2 == 0));
        }
        let mut pages: Vec<Vec<String>> = Vec::new();
        let mut before: Option<String> = None;
        loop {
            let page = h.page(ME, BOB, before.as_deref(), none, Some(10)).await;
            pages.push(texts(&page.lines));
            before = page.before;
            if before.is_none() {
                break;
            }
        }
        let run = |from: u32, n: u32| (0..n).map(|i| format!("message {}", from + i)).collect::<Vec<_>>();
        assert_eq!(pages, vec![run(14, 10), run(4, 10), run(1, 3)]);
        // The pages crossed chunks.
        let files = fs::read_dir(f.dir.join(ME).join(BOB)).unwrap().count();
        assert!(files >= 3);
        let page = h.page(ME, BOB, None, none, Some(1)).await;
        assert_eq!(page.lines[0], ChatLine { id: "id-23".into(), own: false, text: "message 23".into(), at: 1023.0, proof: None });
    }

    #[tokio::test]
    async fn leaves_out_the_lines_the_conversation_already_has() {
        let f = Fixture::new();
        let h = f.history(None, None, None);
        for i in 1..=6 {
            h.append(ME, BOB, &line(i, false));
        }
        let has = || HashSet::from(["id-5".to_string(), "id-6".to_string()]);
        let page = h.page(ME, BOB, None, has, Some(3)).await;
        assert_eq!(texts(&page.lines), ["message 2", "message 3", "message 4"]);
        let rest = h.page(ME, BOB, page.before.as_deref(), has, Some(3)).await;
        assert_eq!(texts(&rest.lines), ["message 1"]);
        assert_eq!(rest.before, None);
    }

    #[tokio::test]
    async fn ends_without_a_cursor_when_the_last_page_reaches_the_start_exactly() {
        let f = Fixture::new();
        let h = f.history(None, None, None);
        for i in 1..=4 {
            h.append(ME, BOB, &line(i, false));
        }
        let page = h.page(ME, BOB, None, none, Some(4)).await;
        assert_eq!(page.lines.len(), 4);
        assert_eq!(page.before, None);
    }

    #[tokio::test]
    async fn keeps_each_accounts_and_each_players_conversations_apart() {
        let f = Fixture::new();
        let h = f.history(None, None, None);
        h.append(ME, BOB, &line(1, false));
        h.append(ME, CAROL, &line(2, false));
        h.append(OTHER_ME, BOB, &line(3, false));
        assert_eq!(texts(&h.page(ME, BOB, None, none, None).await.lines), ["message 1"]);
        assert_eq!(texts(&h.page(ME, CAROL, None, none, None).await.lines), ["message 2"]);
        assert_eq!(texts(&h.page(OTHER_ME, BOB, None, none, None).await.lines), ["message 3"]);
        assert_eq!(h.page(OTHER_ME, CAROL, None, none, None).await.lines, vec![]);
    }

    #[tokio::test]
    async fn deletes_the_oldest_messages_first_once_over_its_size_across_conversations_and_launches() {
        let f = Fixture::new();
        let h = f.history(Some(200), Some(1000), None);
        for i in 1..=5 {
            h.append(ME, BOB, &line(i, false));
        }
        for i in 6..=10 {
            h.append(ME, CAROL, &line(i, false));
        }
        h.flush().await;
        // A new launch reads the sizes (and the files' times) from the folder and goes on from there.
        f.clock.store(crate::js::date_now() as u64 + 60_000, Ordering::SeqCst);
        let next = f.history(Some(200), Some(1000), None);
        for i in 11..=30 {
            next.append(ME, CAROL, &line(i, false));
        }
        async fn all(next: &ChatHistory, them: &str) -> Vec<ChatLine> {
            let mut out: Vec<ChatLine> = Vec::new();
            let mut before: Option<String> = None;
            loop {
                let page = next.page(ME, them, before.as_deref(), none, Some(7)).await;
                out.splice(0..0, page.lines);
                before = page.before;
                if before.is_none() {
                    return out;
                }
            }
        }
        // Bob's lines were the oldest: all gone, and the folder with them.
        assert_eq!(all(&next, BOB).await, vec![]);
        assert!(fs::read_dir(f.dir.join(ME).join(BOB)).is_err());
        let carol = texts(&all(&next, CAROL).await);
        assert_eq!(carol.last().unwrap(), "message 30");
        assert!(!carol.contains(&"message 6".to_string()));
        // What is left is the newest lines, in a row.
        let first: u32 = carol[0].split(' ').nth(1).unwrap().parse().unwrap();
        assert_eq!(carol, (first..=30).map(|i| format!("message {i}")).collect::<Vec<_>>());
        let mut bytes = 0;
        for entry in fs::read_dir(f.dir.join(ME).join(CAROL)).unwrap() {
            bytes += fs::read(entry.unwrap().path()).unwrap().len();
        }
        assert!(bytes <= 1000);
    }

    #[tokio::test]
    async fn lists_the_conversations_the_newest_line_first_with_each_ones_player_as_last_seen() {
        let f = Fixture::new();
        let h = f.history(Some(200), None, None);
        for i in 1..=8 {
            h.append(ME, BOB, &line(i, i == 8));
        }
        h.set_player(ME, BOB, &json!({ "uid": BOB, "displayName": "bob" }));
        h.append(ME, CAROL, &line(20, false));
        h.append(OTHER_ME, BOB, &line(30, false));
        // No player.json without a history beside it.
        h.set_player(ME, OTHER_ME, &json!({ "uid": OTHER_ME, "displayName": "nobody" }));
        h.flush().await;
        assert_eq!(
            h.conversations(ME, None).await,
            vec![
                StoredConversation { uid: CAROL.into(), player: None, last: line(20, false) },
                StoredConversation { uid: BOB.into(), player: Some(json!({ "uid": BOB, "displayName": "bob" })), last: line(8, true) },
            ]
        );
        assert!(fs::read_dir(f.dir.join(ME).join(OTHER_ME)).is_err());
        // Rewritten when the player changes; a new launch reads it back.
        h.set_player(ME, BOB, &json!({ "uid": BOB, "displayName": "bobby" }));
        h.flush().await;
        let next = f.history(Some(200), None, None);
        let players: Vec<Option<Value>> = next.conversations(ME, None).await.into_iter().map(|c| c.player).collect();
        ppo_common::assert_json_eq!(players, vec![None, Some(json!({ "uid": BOB, "displayName": "bobby" }))]);
        assert_eq!(next.conversations(ME, Some(1)).await.len(), 1);
        assert_eq!(next.conversations("nope", None).await, vec![]);
    }

    #[tokio::test]
    async fn deletes_a_conversations_player_json_with_its_last_chunk() {
        let f = Fixture::new();
        let h = f.history(Some(200), Some(400), None);
        h.append(ME, BOB, &line(1, false));
        h.set_player(ME, BOB, &json!({ "uid": BOB, "displayName": "bob" }));
        for i in 2..=20 {
            h.append(ME, CAROL, &line(i, false));
        }
        h.flush().await;
        assert!(fs::read_dir(f.dir.join(ME).join(BOB)).is_err());
        let uids: Vec<String> = h.conversations(ME, None).await.into_iter().map(|c| c.uid).collect();
        assert_eq!(uids, [CAROL]);
    }

    /// The oldest chunk's unlink is libuv's (ppo-common's `node_fs::unlink_sync`): one another program
    /// holds open shared for delete is left pending and still listed, so the conversation keeps its
    /// player.json and folder, as in the original (Rust's delete freed the chunk's name at once and
    /// player.json went with it).
    #[cfg(windows)]
    #[tokio::test]
    async fn keeps_the_player_json_while_another_program_holds_the_last_chunk_open() {
        use std::os::windows::fs::OpenOptionsExt;
        let f = Fixture::new();
        let h = f.history(Some(200), Some(400), None);
        h.append(ME, BOB, &line(1, false));
        h.set_player(ME, BOB, &json!({ "uid": BOB, "displayName": "bob" }));
        h.flush().await;
        let bob = f.dir.join(ME).join(BOB);
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
        let held = fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(bob.join("00000000.jsonl")).unwrap();
        for i in 2..=20 {
            h.append(ME, CAROL, &line(i, false));
        }
        h.flush().await;
        assert!(bob.join(PLAYER_FILE).exists());
        drop(held);
        let mut left: Vec<String> = fs::read_dir(&bob).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [PLAYER_FILE]);
    }

    #[tokio::test]
    async fn keeps_at_most_so_many_chunk_files() {
        let f = Fixture::new();
        let h = f.history(None, None, Some(3));
        let people = [BOB, CAROL, OTHER_ME, "eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee"];
        for (i, p) in people.iter().enumerate() {
            h.append(ME, p, &line(i as u32, false));
        }
        h.flush().await;
        assert_eq!(h.page(ME, BOB, None, none, None).await.lines, vec![]);
        assert_eq!(texts(&h.page(ME, people[3], None, none, None).await.lines), ["message 3"]);
    }

    #[tokio::test]
    async fn skips_lines_it_cant_use_and_refuses_odd_cursors_and_uids() {
        let f = Fixture::new();
        let h = f.history(None, None, None);
        h.append(ME, BOB, &line(1, false));
        h.flush().await;
        let file = f.dir.join(ME).join(BOB).join("00000000.jsonl");
        let good = fs::read_to_string(&file).unwrap();
        fs::write(
            &file,
            format!("{good}not json\n{{\"i\":\"x\",\"t\":\"\\u202e\",\"a\":1}}\n{{\"i\":\"y\",\"t\":5,\"a\":1}}\n{{\"i\":\"z\",\"o\":1,\"t\":\"ok\",\"a\":2}}\n{{\"i\":\"tr"),
        )
        .unwrap();
        assert_eq!(
            h.page(ME, BOB, None, none, None).await.lines,
            vec![
                ChatLine { id: "id-1".into(), own: false, text: "message 1".into(), at: 1001.0, proof: None },
                ChatLine { id: "z".into(), own: true, text: "ok".into(), at: 2.0, proof: None },
            ]
        );
        assert_eq!(h.page(ME, BOB, Some("../x"), none, None).await, HistoryPage::empty());
        assert_eq!(h.page(ME, "../etc", None, none, None).await, HistoryPage::empty());
        h.append(ME, "nope", &line(2, false));
        h.append(ME, ME, &line(3, false));
        h.flush().await;
        let names: Vec<String> = fs::read_dir(f.dir.join(ME)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, [BOB]);
    }

    #[test]
    fn parses_a_stored_line_through_the_chat_cleaner() {
        assert_eq!(
            parse_stored_line(r#"{"i":"a","o":0,"t":"  hi   there ","a":5}"#),
            Some(ChatLine { id: "a".into(), own: false, text: "hi there".into(), at: 5.0, proof: None })
        );
        assert_eq!(parse_stored_line(r#"{"i":"","t":"x","a":5}"#), None);
        assert_eq!(parse_stored_line(r#"{"i":"a","t":"x","a":"5"}"#), None);
    }
}
