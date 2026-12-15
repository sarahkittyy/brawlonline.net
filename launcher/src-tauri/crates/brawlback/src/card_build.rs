//! card_build.ts: Brawlback's SD card built on this computer from the player's own Project+ card,
//! with only the blocks that differ from the unchanged card fetched (in byte ranges) out of
//! Project+'s plain sd.raw. The result is checked whole (its SHA-256) by the caller, as every card is.

use futures::future::try_join_all;
use ppo_dolphin_install::error::{InstallError, InstallResult};
use ppo_dolphin_install::fetch::{throw_if_aborted, AbortSignal, Fetch, Request};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::io::SeekFrom;
use std::path::Path;
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

/// `CardBlocks`: the unchanged card as blocks, the first `hash_bytes` of each block's SHA-256 one after another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardBlocks {
    /// The whole card's SHA-256 and size: which card this list is of.
    pub sha256: Cow<'static, str>,
    pub bytes: u64,
    pub block_bytes: u64,
    pub hash_bytes: usize,
    /// The card as a plain file that answers byte ranges.
    pub url: Cow<'static, str>,
    pub hashes: Cow<'static, [u8]>,
}

/// `CardBuildProgress`: (phase "copy" or "download", current, total).
pub type CardBuildProgress<'a> = &'a (dyn Fn(&'static str, u64, u64) + Send + Sync);

/// A card that differs in more than this share is not built from: the whole download is as quick.
const MAX_DIFFERENT: f64 = 0.5;
/// One request asks for at most this much, so a broken one costs little.
const MAX_REQUEST_BYTES: u64 = 8 * 1024 * 1024;
const REQUESTS_AT_ONCE: usize = 4;
const TRIES: u32 = 3;

fn is_block(blocks: &CardBlocks, index: u64, data: &[u8]) -> bool {
    let hash = Sha256::digest(data);
    let at = index as usize * blocks.hash_bytes;
    // (`subarray` past the end gives fewer bytes, and a shorter hash never equals)
    let listed = blocks.hashes.get(at..(at + blocks.hash_bytes).min(blocks.hashes.len())).unwrap_or(&[]);
    hash.get(..blocks.hash_bytes.min(hash.len())).unwrap_or(&[]) == listed
}

/// A run of blocks next to each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockRun {
    pub first: u64,
    pub count: u64,
}

/// `blockRuns(indexes, blockBytes)`: runs of blocks next to each other, none longer than one request.
pub fn block_runs(indexes: &[u64], block_bytes: u64) -> Vec<BlockRun> {
    let most = (MAX_REQUEST_BYTES as f64 / block_bytes as f64).floor().max(1.0);
    let mut runs: Vec<BlockRun> = Vec::new();
    for &index in indexes {
        match runs.last_mut() {
            Some(last) if last.first + last.count == index && (last.count as f64) < most => last.count += 1,
            _ => runs.push(BlockRun { first: index, count: 1 }),
        }
    }
    runs
}

/// `opts` of `buildCardFromLocal`.
#[derive(Clone, Copy, Default)]
pub struct BuildOptions<'a> {
    pub signal: Option<&'a AbortSignal>,
    pub on_progress: Option<CardBuildProgress<'a>>,
    pub log: Option<&'a (dyn Fn(&str) + Send + Sync)>,
}

/// Reads up to `buffer.len()` bytes at `at` (`filehandle.read(buffer, 0, size, at)`'s `bytesRead`).
async fn read_at(file: &mut tokio::fs::File, buffer: &mut [u8], at: u64) -> std::io::Result<usize> {
    file.seek(SeekFrom::Start(at)).await?;
    let mut read = 0;
    while read < buffer.len() {
        let n = file.read(&mut buffer[read..]).await?;
        if n == 0 {
            break;
        }
        read += n;
    }
    Ok(read)
}

async fn write_at(file: &mut tokio::fs::File, data: &[u8], at: u64) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(at)).await?;
    file.write_all(data).await?;
    file.flush().await
}

/// `buildCardFromLocal(local, out, blocks, opts)`: writes the unchanged card to `out` from `local`
/// (the player's own card of the same size) and the blocks of `blocks.url` that `local` has
/// differently. Answers how many bytes were fetched, or `None` when the card can't be built this
/// way (no such local card, one that is mostly different, or a download that is not the listed
/// card): `out` is deleted then, and the caller downloads the card. Fails with what the signal
/// throws when cancelled.
pub async fn build_card_from_local(
    local: &Path,
    out: &Path,
    blocks: &CardBlocks,
    fetch: &dyn Fetch,
    opts: BuildOptions<'_>,
) -> InstallResult<Option<u64>> {
    let bytes = blocks.bytes;
    let block_bytes = blocks.block_bytes;
    let count = bytes.div_ceil(block_bytes);
    let stat = tokio::fs::metadata(local).await.ok();
    if !stat.as_ref().is_some_and(|s| s.is_file() && s.len() == bytes) || blocks.hashes.len() as u64 != count * blocks.hash_bytes as u64 {
        return Ok(None);
    }
    let mut source = tokio::fs::File::open(local).await.map_err(|err| InstallError::io(&err, "open", local))?;
    let target = match tokio::fs::File::create(out).await {
        Ok(target) => target,
        Err(err) => return Err(InstallError::io(&err, "open", out)),
    };
    let target = tokio::sync::Mutex::new(target);
    let answer = build(&mut source, &target, blocks, fetch, opts, count).await;
    drop(source);
    // (`target.close()`: what was written is on disk before the answer)
    let _ = target.into_inner().flush().await;
    if !matches!(answer, Ok(Some(_))) {
        let _ = ppo_common::node_fs::unlink_path(out).await;
    }
    answer
}

async fn build(
    source: &mut tokio::fs::File,
    target: &tokio::sync::Mutex<tokio::fs::File>,
    blocks: &CardBlocks,
    fetch: &dyn Fetch,
    opts: BuildOptions<'_>,
    count: u64,
) -> InstallResult<Option<u64>> {
    let bytes = blocks.bytes;
    let block_bytes = blocks.block_bytes;
    let block_size = |index: u64| block_bytes.min(bytes - index * block_bytes);
    let progress = |phase: &'static str, current: u64, total: u64| {
        if let Some(on_progress) = opts.on_progress {
            on_progress(phase, current, total);
        }
    };

    // 1. The player's card, block by block: copied, and each block compared with the unchanged one.
    let mut different: Vec<u64> = Vec::new();
    let mut buffer = vec![0u8; block_bytes as usize];
    for index in 0..count {
        throw_if_aborted(opts.signal)?;
        let size = block_size(index) as usize;
        let read = read_at(source, &mut buffer[..size], index * block_bytes).await.map_err(|err| InstallError::io_call(&err, "read"))?;
        let block = &buffer[..size];
        if read != size || !is_block(blocks, index, block) {
            different.push(index);
        }
        write_at(&mut *target.lock().await, block, index * block_bytes).await.map_err(|err| InstallError::io_call(&err, "write"))?;
        if index % 16 == 0 || index == count - 1 {
            progress("copy", bytes.min((index + 1) * block_bytes), bytes);
        }
    }
    if different.len() as f64 > count as f64 * MAX_DIFFERENT {
        if let Some(log) = opts.log {
            log(&format!("The card here differs from the unchanged one in {} of {count} blocks: not built from", different.len()));
        }
        return Ok(None);
    }

    // 2. The blocks that differ, from the unchanged card's own download.
    let total: u64 = different.iter().map(|&index| block_size(index)).sum();
    progress("download", 0, total);
    let runs = block_runs(&different, block_bytes);
    struct Shared {
        next: usize,
        wrong: bool,
        fetched: u64,
    }
    let shared = Mutex::new(Shared { next: 0, wrong: false, fetched: 0 });
    let fetch_run = |run: BlockRun| {
        let shared = &shared;
        let progress = &progress;
        async move {
            let start = run.first * block_bytes;
            let end = bytes.min((run.first + run.count) * block_bytes) - 1;
            let mut tries = 1;
            loop {
                throw_if_aborted(opts.signal)?;
                let attempt: InstallResult<()> = async {
                    let headers = [("Range", format!("bytes={start}-{end}"))];
                    let sent = fetch.fetch(Request { url: &blocks.url, headers: &headers, signal: opts.signal });
                    // (`await fetchFn(...)` hands over to the other workers before any answer is read,
                    // so each starts its request first, as in the original)
                    tokio::task::yield_now().await;
                    let response = sent.await?;
                    if response.status != 206 {
                        // (the body cancelled)
                        let status = response.status;
                        drop(response);
                        return Err(InstallError::new(format!("HTTP {status}")));
                    }
                    let data = response.array_buffer().await?;
                    if data.len() as u64 != end - start + 1 {
                        return Err(InstallError::new(format!("{} bytes for {}", data.len(), end - start + 1)));
                    }
                    for i in 0..run.count {
                        let index = run.first + i;
                        let from = (i * block_bytes) as usize;
                        let block = &data[from..(from + block_size(index) as usize).min(data.len())];
                        if !is_block(blocks, index, block) {
                            // Not the listed card (Project+ replaced the file): nothing a second try changes.
                            shared.lock().unwrap().wrong = true;
                            return Ok(());
                        }
                    }
                    write_at(&mut *target.lock().await, &data, start).await.map_err(|err| InstallError::io_call(&err, "write"))?;
                    let fetched = {
                        let mut shared = shared.lock().unwrap();
                        shared.fetched += data.len() as u64;
                        shared.fetched
                    };
                    progress("download", fetched, total);
                    Ok(())
                }
                .await;
                match attempt {
                    Ok(()) => return Ok::<(), InstallError>(()),
                    Err(err) => {
                        throw_if_aborted(opts.signal)?;
                        if tries >= TRIES {
                            return Err(err);
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(500 * u64::from(tries))).await;
                        tries += 1;
                    }
                }
            }
        }
    };
    let worker = || async {
        loop {
            let run = {
                let mut state = shared.lock().unwrap();
                if state.next >= runs.len() || state.wrong {
                    break;
                }
                state.next += 1;
                runs[state.next - 1]
            };
            fetch_run(run).await?;
        }
        Ok::<(), InstallError>(())
    };
    try_join_all((0..REQUESTS_AT_ONCE.min(runs.len())).map(|_| worker())).await?;
    if shared.lock().unwrap().wrong {
        if let Some(log) = opts.log {
            log(&format!("{} is not the card it was when its blocks were listed: not built from", blocks.url));
        }
        return Ok(None);
    }
    Ok(Some(total))
}
