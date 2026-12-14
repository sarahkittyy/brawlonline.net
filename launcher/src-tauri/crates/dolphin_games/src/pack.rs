//! games/pack.ts: a built-in game's SD card, made from the store's pack (docs/design/play-anything.md
//! section 6.2; tools/games/games.py writes the format).
//!
//! The card is cut into 64 KiB chunks. The index names each chunk by a hash and says where its bytes
//! are in the pack (each chunk deflated on its own; an all-zero chunk has none; the same bytes twice
//! are in the pack once). Making the card is one rule, whatever is there before: hash the chunks of
//! the file the launcher has, fetch the ones that differ by Range requests, check each against its
//! hash, write it in place. So a first install, an update and a download that was stopped halfway
//! are the same code, and an update costs what changed.

use crate::abort::{throw_if_aborted, Signal};
use crate::error::{GamesError, GamesResult};
use crate::file::{read_once, write_all_at, Handle};
use crate::types::StoreFile;
use futures::future::BoxFuture;
use ppo_common::node_path;
use ppo_dolphin_install::fetch::{Fetch, NodeFetch, Request};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const CHUNK_BYTES: u64 = 64 * 1024;
const INDEX_MAGIC: &[u8] = b"BOGI";
const INDEX_VERSION: u32 = 1;
const HEAD_BYTES: usize = 24;
const RECORD_BYTES: usize = 28;
const HASH_BYTES: usize = 16;
/// In a record's length: the chunk is in the pack as it is, not deflated.
pub const STORED: u32 = 0x8000_0000;
/// Chunks next to each other in the pack are fetched in one request, up to this much.
const MAX_RUN_BYTES: i64 = 4 * 1024 * 1024;
/// Two wanted chunks this close in the pack are one request (the bytes between are thrown away).
const MAX_GAP_BYTES: i64 = 16 * 1024;
const PARALLEL: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackIndex {
    pub card_bytes: u64,
    pub chunks: u32,
    /// Every chunk's hash, one after another (16 bytes each).
    pub hashes: Vec<u8>,
    /// Every chunk's packed length (0: an all-zero chunk) with STORED.
    pub lengths: Vec<u32>,
    /// Every chunk's offset in the pack.
    pub offsets: Vec<u64>,
}

/// `first`..`last` (inclusive) of the file at `url`: `(url, first, last, signal)`.
pub type RangeFetch = Arc<dyn Fn(String, i64, i64, Option<Signal>) -> BoxFuture<'static, GamesResult<Vec<u8>>> + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProgressPhase {
    Check,
    Download,
}

/// `PackProgress` (and card_files.ts `FilesProgress`, the same).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackProgress {
    pub phase: ProgressPhase,
    pub done: f64,
    pub total: f64,
}

pub type OnProgress<'a> = &'a (dyn Fn(PackProgress) + Send + Sync);

pub fn chunk_hash(data: &[u8]) -> [u8; HASH_BYTES] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; HASH_BYTES];
    out.copy_from_slice(&digest[..HASH_BYTES]);
    out
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// `zlib.inflateRawSync(data, { maxOutputLength })`: None where Node throws.
pub(crate) fn inflate_raw_sync(data: &[u8], max_output_length: usize) -> Option<Vec<u8>> {
    use flate2::{Decompress, FlushDecompress, Status};
    let mut stream = Decompress::new(false);
    let mut out: Vec<u8> = Vec::with_capacity(max_output_length.min(64 * 1024) + 1);
    loop {
        let in_before = stream.total_in();
        let out_before = stream.total_out();
        let input = &data[(in_before as usize).min(data.len())..];
        let status = stream.decompress_vec(input, &mut out, FlushDecompress::Finish).ok()?;
        if out.len() > max_output_length {
            return None;
        }
        match status {
            Status::StreamEnd => return Some(out),
            Status::Ok | Status::BufError => {
                if out.len() < out.capacity() && stream.total_in() == in_before && stream.total_out() == out_before {
                    return None;
                }
                if out.len() == out.capacity() {
                    let wanted = (out.capacity() * 2).min(max_output_length.saturating_add(1)).max(out.capacity() + 1);
                    out.reserve_exact(wanted - out.len());
                } else if stream.total_in() as usize >= data.len() && stream.total_out() == out_before {
                    return None;
                }
            }
        }
    }
}

/// Node's `buffer.kMaxLength`: what a zlib call without `maxOutputLength` gives at most.
pub(crate) const K_MAX_LENGTH: usize = 1 << 32;

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// The index file's contents (zlib), read into arrays. Throws on anything it does not know.
pub fn parse_index(file: &[u8]) -> GamesResult<PackIndex> {
    let data = ppo_common::node_zlib::inflate_sync(file, K_MAX_LENGTH).ok_or_else(|| GamesError::pack("The game's file list is damaged."))?;
    if data.len() < HEAD_BYTES || &data[0..4] != INDEX_MAGIC {
        return Err(GamesError::pack("The game's file list is not one this launcher reads."));
    }
    let version = u32_at(&data, 4);
    let chunk_bytes = u32_at(&data, 8);
    let card_bytes = u64_at(&data, 12);
    let chunks = u32_at(&data, 20);
    if version != INDEX_VERSION || chunk_bytes as u64 != CHUNK_BYTES {
        return Err(GamesError::pack("The game's file list is newer than this launcher. Update the launcher."));
    }
    if chunks as u64 != card_bytes.div_ceil(CHUNK_BYTES) || data.len() as u64 != HEAD_BYTES as u64 + chunks as u64 * RECORD_BYTES as u64 {
        return Err(GamesError::pack("The game's file list is damaged."));
    }
    let n = chunks as usize;
    let mut hashes = vec![0u8; n * HASH_BYTES];
    let mut lengths = vec![0u32; n];
    let mut offsets = vec![0u64; n];
    for i in 0..n {
        let at = HEAD_BYTES + i * RECORD_BYTES;
        hashes[i * HASH_BYTES..(i + 1) * HASH_BYTES].copy_from_slice(&data[at..at + HASH_BYTES]);
        lengths[i] = u32_at(&data, at + HASH_BYTES);
        offsets[i] = u64_at(&data, at + HASH_BYTES + 4);
    }
    Ok(PackIndex { card_bytes, chunks, hashes, lengths, offsets })
}

fn chunk_size(index: &PackIndex, i: usize) -> u64 {
    CHUNK_BYTES.min(index.card_bytes - i as u64 * CHUNK_BYTES)
}

fn hash_at(index: &PackIndex, i: usize) -> &[u8] {
    &index.hashes[i * HASH_BYTES..(i + 1) * HASH_BYTES]
}

/// The index of the card itself as the "pack": each chunk where it is on the card, as it is (not
/// deflated). With it, `assemble_card` makes the card from a plain copy of it on a web host.
pub fn plain_card_index(index: &PackIndex) -> PackIndex {
    let n = index.chunks as usize;
    let mut lengths = vec![0u32; n];
    let mut offsets = vec![0u64; n];
    for i in 0..n {
        // An all-zero chunk is written here, not fetched.
        lengths[i] = if index.lengths[i] == 0 { 0 } else { chunk_size(index, i) as u32 | STORED };
        offsets[i] = i as u64 * CHUNK_BYTES;
    }
    PackIndex { lengths, offsets, ..index.clone() }
}

/// A stretch of the pack cut from a run, with the card's chunks it fills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPiece {
    pub offset: u64,
    pub length: u32,
    pub stored: bool,
    pub targets: Vec<usize>,
}

/// One request: a stretch of the pack, and the chunks cut from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub first: i64,
    pub last: i64,
    pub pieces: Vec<RunPiece>,
}

/// The requests that fetch `wanted` (card chunk numbers): one per stretch of the pack, in pack order.
pub fn plan_runs(index: &PackIndex, wanted: &[usize]) -> Vec<Run> {
    let mut by_offset: HashMap<u64, usize> = HashMap::new();
    let mut pieces: Vec<RunPiece> = Vec::new();
    for &i in wanted {
        let length = index.lengths[i] & !STORED;
        match by_offset.get(&index.offsets[i]) {
            Some(&at) => pieces[at].targets.push(i),
            None => {
                by_offset.insert(index.offsets[i], pieces.len());
                pieces.push(RunPiece { offset: index.offsets[i], length, stored: index.lengths[i] & STORED != 0, targets: vec![i] });
            }
        }
    }
    // (a stable sort of the map's values, which are in insertion order)
    pieces.sort_by(|a, b| a.offset.cmp(&b.offset));
    let mut runs: Vec<Run> = Vec::new();
    for piece in pieces {
        let end = piece.offset as i64 + piece.length as i64 - 1;
        if let Some(run) = runs.last_mut() {
            if piece.offset as i64 - run.last - 1 <= MAX_GAP_BYTES && end - run.first + 1 <= MAX_RUN_BYTES {
                run.last = end;
                run.pieces.push(piece);
                continue;
            }
        }
        runs.push(Run { first: piece.offset as i64, last: end, pieces: vec![piece] });
    }
    runs
}

/// Bytes `first`..`last` of the pack, which is its parts one after another.
async fn fetch_pack(parts: &[StoreFile], first: i64, last: i64, fetch_range: &RangeFetch, signal: Option<&Signal>) -> GamesResult<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    let mut start: i64 = 0;
    for part in parts {
        let end = start + part.bytes as i64 - 1;
        if first <= end && last >= start {
            let got = fetch_range(part.url.clone(), first.max(start) - start, last.min(end) - start, signal.cloned()).await?;
            out.extend_from_slice(&got);
        }
        start += part.bytes as i64;
    }
    if out.len() as i64 != last - first + 1 {
        return Err(GamesError::pack("The download server sent less than was asked for."));
    }
    Ok(out)
}

/// The options of [`assemble_card`].
pub struct AssembleCard<'a> {
    pub file: &'a str,
    pub index: &'a PackIndex,
    pub parts: &'a [StoreFile],
    pub fetch_range: &'a RangeFetch,
    pub signal: Option<&'a Signal>,
    pub on_progress: Option<OnProgress<'a>>,
    /// Other cards on this computer (the player's own copy of the game): a chunk one of them has
    /// right at the same place is copied from it, not fetched. One that can't be read is passed over.
    pub local: &'a [String],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssembleResult {
    pub fetched_bytes: u64,
    pub kept_chunks: u64,
    pub written_chunks: u64,
    pub copied_chunks: u64,
}

/// Makes `file` the card the index describes. What the file already holds right is kept (an older
/// release, a download that stopped); the rest is fetched from the pack. Resolves with what it cost.
pub async fn assemble_card(options: AssembleCard<'_>) -> GamesResult<AssembleResult> {
    let AssembleCard { file, index, parts, fetch_range, signal, on_progress, .. } = options;
    let file_resolved = node_path::resolve(&[file]);
    let local: Vec<String> = options.local.iter().filter(|c| node_path::resolve(&[c.as_str()]) != file_resolved).cloned().collect();
    let pack_bytes: i64 = parts.iter().map(|p| p.bytes as i64).sum();
    let handle = Handle::open_or_create(file).await?;
    let index = Arc::new(index.clone());
    let progress = |p: PackProgress| {
        if let Some(on) = on_progress {
            on(p);
        }
    };
    let before = handle.size().await?;
    if before != index.card_bytes {
        handle.truncate(index.card_bytes).await?;
    }
    // What the file holds now, chunk by chunk. With other cards to copy from, each counts once more in the check.
    let check_total = index.card_bytes as f64 * (1 + local.len()) as f64;
    let mut wanted: Vec<usize> = Vec::new();
    let mut zeros: Vec<usize> = Vec::new();
    let mut kept = 0u64;
    let chunks = index.chunks as usize;
    let mut i = 0usize;
    while i < chunks {
        throw_if_aborted(signal)?;
        let count = 64.min(chunks - i);
        let want = (64 * CHUNK_BYTES).min(index.card_bytes - i as u64 * CHUNK_BYTES) as usize;
        let idx = index.clone();
        // Past the file's old end there is nothing to read: those chunks are zeros (the truncate made them).
        let verdicts: Vec<u8> = handle
            .with(move |f| {
                let mut buffer = vec![0u8; want];
                let read = read_once(f, &mut buffer, i as u64 * CHUNK_BYTES)?;
                buffer[read..].fill(0);
                Ok((0..count)
                    .map(|k| {
                        let size = chunk_size(&idx, i + k) as usize;
                        let at = k * CHUNK_BYTES as usize;
                        let have = chunk_hash(&buffer[at..at + size]);
                        if have[..] == *hash_at(&idx, i + k) {
                            0
                        } else if idx.lengths[i + k] == 0 {
                            1
                        } else {
                            2
                        }
                    })
                    .collect())
            })
            .await?;
        for (k, verdict) in verdicts.into_iter().enumerate() {
            match verdict {
                0 => kept += 1,
                1 => zeros.push(i + k),
                _ => wanted.push(i + k),
            }
        }
        progress(PackProgress { phase: ProgressPhase::Check, done: index.card_bytes.min((i + count) as u64 * CHUNK_BYTES) as f64, total: check_total });
        i += 64;
    }
    for &z in &zeros {
        let size = chunk_size(&index, z) as usize;
        handle.write(vec![0u8; size], z as u64 * CHUNK_BYTES).await?;
    }
    let mut copied = 0u64;
    for (n, card) in local.iter().enumerate() {
        if wanted.is_empty() {
            break;
        }
        let card_bytes = index.card_bytes as f64;
        let on_fraction = |fraction: f64| {
            progress(PackProgress { phase: ProgressPhase::Check, done: ppo_common::js::math_round(card_bytes * (1.0 + n as f64 + fraction)), total: check_total })
        };
        let (c, left) = copy_chunks(card, &handle, &index, &wanted, signal, &on_fraction).await?;
        copied += c;
        wanted = left;
    }
    let runs = plan_runs(&index, &wanted);
    let total: i64 = runs.iter().map(|r| r.last - r.first + 1).sum();
    progress(PackProgress { phase: ProgressPhase::Download, done: 0.0, total: total as f64 });
    let next = AtomicUsize::new(0);
    let done = Mutex::new(0i64);
    let worker = || async {
        loop {
            let at = next.fetch_add(1, Ordering::SeqCst);
            if at >= runs.len() {
                return Ok::<(), GamesError>(());
            }
            let run = &runs[at];
            throw_if_aborted(signal)?;
            if run.last >= pack_bytes {
                return Err(GamesError::pack("The game's file list does not match its files on the download server."));
            }
            let data = fetch_pack(parts, run.first, run.last, fetch_range, signal).await?;
            let mut writes: Vec<(Vec<u8>, u64)> = Vec::new();
            for piece in &run.pieces {
                let from = (piece.offset as i64 - run.first) as usize;
                let packed = &data[from..from + piece.length as usize];
                let chunk = if piece.stored {
                    packed.to_vec()
                } else {
                    inflate_raw_sync(packed, K_MAX_LENGTH).ok_or_else(|| GamesError::pack("A part of the download is damaged."))?
                };
                for &target in &piece.targets {
                    if chunk.len() as u64 != chunk_size(&index, target) || chunk_hash(&chunk)[..] != *hash_at(&index, target) {
                        return Err(GamesError::pack("A part of the download is not what it should be."));
                    }
                    writes.push((chunk.clone(), target as u64 * CHUNK_BYTES));
                }
            }
            handle
                .with(move |f| {
                    for (chunk, position) in &writes {
                        write_all_at(f, chunk, *position)?;
                    }
                    Ok(())
                })
                .await?;
            let now = {
                let mut d = done.lock().unwrap();
                *d += run.last - run.first + 1;
                *d
            };
            progress(PackProgress { phase: ProgressPhase::Download, done: now as f64, total: total as f64 });
        }
    };
    futures::future::try_join_all((0..PARALLEL.min(runs.len())).map(|_| worker())).await?;
    handle.sync().await?;
    Ok(AssembleResult {
        fetched_bytes: total as u64,
        kept_chunks: kept,
        written_chunks: wanted.len() as u64 + zeros.len() as u64 + copied,
        copied_chunks: copied,
    })
}

/// The `wanted` chunks `card` has right at the same place, written into `target`: read a run of
/// neighbours at a time. Resolves with how many it copied and the chunks still wanted. A card that
/// can't be opened or read (gone, or open in a program that does not share it) copies none.
async fn copy_chunks(
    card: &str,
    target: &Handle,
    index: &Arc<PackIndex>,
    wanted: &[usize],
    signal: Option<&Signal>,
    on_fraction: &(dyn Fn(f64) + Sync),
) -> GamesResult<(u64, Vec<usize>)> {
    let Ok(source) = Handle::open_read(card).await else {
        return Ok((0, wanted.to_vec()));
    };
    let mut left: Vec<usize> = Vec::new();
    let mut copied = 0u64;
    let mut w = 0usize;
    while w < wanted.len() {
        throw_if_aborted(signal)?;
        // Neighbouring chunks, up to 64, in one read.
        let mut end = w + 1;
        while end < wanted.len() && end - w < 64 && wanted[end] == wanted[end - 1] + 1 {
            end += 1;
        }
        let first = wanted[w];
        let last = wanted[end - 1];
        let want = (last - first) as u64 * CHUNK_BYTES + chunk_size(index, last);
        let read = source
            .with(move |f| {
                let mut buffer = vec![0u8; want as usize];
                let n = read_once(f, &mut buffer, first as u64 * CHUNK_BYTES)?;
                Ok((buffer, n))
            })
            .await;
        let Ok((buffer, bytes_read)) = read else {
            left.extend_from_slice(&wanted[w..]);
            break;
        };
        let mut writes: Vec<(Vec<u8>, u64)> = Vec::new();
        for &k in &wanted[w..end] {
            let at = (k - first) * CHUNK_BYTES as usize;
            let size = chunk_size(index, k) as usize;
            if at + size <= bytes_read && chunk_hash(&buffer[at..at + size])[..] == *hash_at(index, k) {
                writes.push((buffer[at..at + size].to_vec(), k as u64 * CHUNK_BYTES));
                copied += 1;
            } else {
                left.push(k);
            }
        }
        target
            .with(move |f| {
                for (chunk, position) in &writes {
                    write_all_at(f, chunk, *position)?;
                }
                Ok(())
            })
            .await?;
        w = end;
        on_fraction(w as f64 / wanted.len() as f64);
    }
    Ok((copied, left))
}

/// A request that gets no byte for this long is dropped and asked again on a new connection. A
/// connection that died under a request (the player's internet gone for a moment) sends nothing and
/// says nothing: Node's fetch waits 300 s for it, and the download sat at 0% all that time with its
/// four requests on dead connections (bug #545).
pub const STALL_MS: u64 = 20_000;

/// What one try of [`http_range_fetch`] ends with.
enum Try {
    Done(Vec<u8>),
    Failed(GamesError),
    Stalled,
    Cancelled,
}

/// A RangeFetch over HTTP: a 206 with exactly the bytes asked for (a 200 only when that is the whole file).
pub fn http_range_fetch(fetch: Option<Arc<dyn Fetch>>, user_agent: Option<String>, stall_ms: u64) -> RangeFetch {
    Arc::new(move |url: String, first: i64, last: i64, signal: Option<Signal>| {
        let fetch = fetch.clone();
        let user_agent = user_agent.clone();
        Box::pin(async move {
            let fetch: &dyn Fetch = match &fetch {
                Some(f) => f.as_ref(),
                None => &NodeFetch,
            };
            let stall = Duration::from_millis(stall_ms);
            let stalled_error = || GamesError::pack(format!("The download server sent nothing for {} s.", ppo_common::js::number_to_string(ppo_common::js::math_round(stall_ms as f64 / 1000.0))));
            let mut last_error: Option<GamesError> = None;
            // A request that fails is asked again, more slowly each time: a card is thousands of
            // requests, and one lost connection must not cost the download.
            for attempt in 0..8u32 {
                throw_if_aborted(signal.as_ref())?;
                let request = ppo_dolphin_base::abort::AbortController::new();
                let request_signal = request.signal();
                let mut headers: Vec<(&'static str, String)> = vec![("Range", format!("bytes={first}-{last}"))];
                if let Some(ua) = &user_agent {
                    headers.push(("User-Agent", ua.clone()));
                }
                let attempt_once = async {
                    let response = match tokio::time::timeout(stall, fetch.fetch(Request { url: &url, headers: &headers, signal: Some(&request_signal) })).await {
                        Err(_) => return Try::Stalled,
                        Ok(Err(err)) => return Try::Failed(err.into()),
                        Ok(Ok(response)) => response,
                    };
                    if response.status != 206 && response.status != 200 {
                        return Try::Failed(GamesError::pack(format!("The download server answered {}.", response.status)));
                    }
                    let status = response.status;
                    let mut data: Vec<u8> = Vec::new();
                    if let Some(mut body) = response.body {
                        loop {
                            match tokio::time::timeout(stall, body.chunk()).await {
                                Err(_) => return Try::Stalled,
                                Ok(Err(err)) => return Try::Failed(js_error(err)),
                                Ok(Ok(None)) => break,
                                Ok(Ok(Some(piece))) => data.extend_from_slice(&piece),
                            }
                        }
                    }
                    if status == 200 && (first != 0 || data.len() as i64 != last + 1) {
                        return Try::Failed(GamesError::pack("The download server does not answer partial requests."));
                    }
                    if data.len() as i64 != last - first + 1 {
                        return Try::Failed(GamesError::pack("The download server sent less than was asked for."));
                    }
                    Try::Done(data)
                };
                let outcome = match &signal {
                    Some(signal) => tokio::select! {
                        biased;
                        () = signal.cancelled() => Try::Cancelled,
                        outcome = attempt_once => outcome,
                    },
                    None => attempt_once.await,
                };
                request.abort();
                match outcome {
                    Try::Done(data) => return Ok(data),
                    Try::Cancelled => return Err(signal.as_ref().map(Signal::reason).unwrap_or_else(crate::abort::abort_error)),
                    Try::Failed(err) => {
                        if signal.as_ref().is_some_and(Signal::aborted) {
                            return Err(err);
                        }
                        last_error = Some(err);
                    }
                    Try::Stalled => {
                        if signal.as_ref().is_some_and(Signal::aborted) {
                            return Err(signal.as_ref().unwrap().reason());
                        }
                        last_error = Some(stalled_error());
                    }
                }
                tokio::time::sleep(Duration::from_millis(15_000.min(500 * 2u64.pow(attempt)))).await;
            }
            Err(last_error.unwrap_or_else(|| GamesError::pack("null")))
        })
    })
}

/// A fetch body's error (`TypeError: terminated`, ...).
pub(crate) fn js_error(err: ppo_common::fetch_error::JsError) -> GamesError {
    let name = if err.class == ppo_common::fetch_error::ErrorClass::TypeError { "TypeError" } else { "Error" };
    GamesError::named(name, err.message())
}
