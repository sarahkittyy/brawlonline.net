//! games/card_files.ts: a built-in game's SD card as the files on it (tools/games/games.py writes
//! the format, `card.files`).
//!
//! card.index (pack.rs) cuts the card into 64 KiB chunks from its first byte, and two releases of a
//! mod share none of them: a card made again starts its files elsewhere. card.files cuts each file
//! of the card into 1 MiB pieces from the file's own first byte, wherever the file is; what no file
//! holds (the FAT, folders, free space) is cut along the card's 64 KiB boundaries. A piece is named
//! by the hash of its bytes and has its places on the card (runs of bytes; a file in clusters here
//! and there is several runs). The places of all pieces cover the card once.
//!
//! Making a card is one rule, whatever is on the disk: the pieces the file being made already holds
//! right are kept, the ones another card here has (the release before, wherever its files are on
//! it) are copied, and the rest are fetched (from our store's packs, or from the makers' plain card
//! file), each checked against its hash. Between Raturdays 1.1.1 and 1.2.0 BETA an update fetches
//! 1.38 GB instead of the whole 3.99.

use crate::abort::{throw_if_aborted, Signal};
use crate::error::{GamesError, GamesResult};
use crate::file::{blocking, read_once, write_all_at, Handle};
use crate::pack::{chunk_hash, inflate_raw_sync, OnProgress, PackProgress, ProgressPhase, RangeFetch};
use crate::types::StoreFile;
use ppo_brawl_assets::fat32::FatImage;
use std::collections::HashMap;
use std::fs::File;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const MAGIC: &[u8] = b"BOGF";
const VERSION: u32 = 1;
const HEAD_BYTES: usize = 32;
const PIECE_BYTES: usize = 40;
const RUN_BYTES: usize = 12;
const HASH_BYTES: usize = 16;
const NO_PACK: u16 = 0xffff;
const STORED: u16 = 1;
/// The pieces of files are this long (the last of a file shorter).
pub const FILE_PIECE: u64 = 1024 * 1024;
/// A card's places are at most this many runs: a card of 64 GiB in 2 KiB clusters, every one apart, is 32 Mi.
const MAX_RUNS: usize = 40_000_000;
const MAX_LIST_BYTES: usize = 1024 * 1024 * 1024;
const MAX_CARD_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// Pieces next to each other in a pack (or runs in a plain card) are fetched in one request, up to this much.
const MAX_REQUEST_BYTES: i64 = 4 * 1024 * 1024;
/// Two wanted stretches this close are one request (the bytes between are thrown away).
const MAX_GAP_BYTES: i64 = 16 * 1024;
const PARALLEL: usize = 4;

/// Bytes on the card: `[offset, length]`.
pub type Run = (u64, u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub hash: [u8; HASH_BYTES],
    pub bytes: u64,
    /// Its pack in the catalog's `packs`, or -1: an all-zero piece, in none.
    pub pack: i32,
    pub stored: bool,
    pub packed_length: u64,
    pub pack_offset: u64,
    /// Where the card has it; each place's runs hold `bytes` bytes.
    pub places: Vec<Vec<Run>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardFiles {
    pub card_bytes: u64,
    pub packs: u32,
    pub pieces: Vec<Piece>,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// A card.files' contents (zlib), checked: every piece in bounds, its places covering the card exactly once.
pub fn parse_card_files(file: &[u8]) -> GamesResult<CardFiles> {
    let damaged = || GamesError::pack("The game's file list is damaged.");
    let data = ppo_common::node_zlib::inflate_sync(file, MAX_LIST_BYTES).ok_or_else(damaged)?;
    if data.len() < HEAD_BYTES || &data[0..4] != MAGIC {
        return Err(GamesError::pack("The game's file list is not one this launcher reads."));
    }
    if u32_at(&data, 4) != VERSION {
        return Err(GamesError::pack("The game's file list is newer than this launcher. Update the launcher."));
    }
    let card_bytes = u64_at(&data, 8);
    let packs = u32_at(&data, 16);
    let count = u32_at(&data, 20);
    let max_piece = u32_at(&data, 24).max(u32_at(&data, 28)) as u64;
    if card_bytes == 0 || card_bytes > MAX_CARD_BYTES || packs > NO_PACK as u32 || max_piece > 64 * 1024 * 1024 {
        return Err(damaged());
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut starts: Vec<u64> = Vec::new();
    let mut lengths: Vec<u64> = Vec::new();
    let mut at = HEAD_BYTES;
    for _ in 0..count {
        if at + PIECE_BYTES > data.len() {
            return Err(damaged());
        }
        let mut hash = [0u8; HASH_BYTES];
        hash.copy_from_slice(&data[at..at + HASH_BYTES]);
        let bytes = u32_at(&data, at + 16) as u64;
        let pack = u16_at(&data, at + 20);
        let flags = u16_at(&data, at + 22);
        let packed_length = u32_at(&data, at + 24) as u64;
        let pack_offset = u64_at(&data, at + 28);
        let place_count = u32_at(&data, at + 36);
        at += PIECE_BYTES;
        if bytes == 0 || bytes > max_piece || (pack != NO_PACK && (pack as u32 >= packs || packed_length == 0)) {
            return Err(damaged());
        }
        if pack == NO_PACK && packed_length != 0 {
            return Err(damaged());
        }
        let mut places: Vec<Vec<Run>> = Vec::new();
        for _ in 0..place_count {
            if at + 4 > data.len() {
                return Err(damaged());
            }
            let n = u32_at(&data, at) as usize;
            at += 4;
            if n == 0 || at + n * RUN_BYTES > data.len() || starts.len() + n > MAX_RUNS {
                return Err(damaged());
            }
            let mut runs: Vec<Run> = Vec::with_capacity(n);
            let mut sum = 0u64;
            for _ in 0..n {
                let offset = u64_at(&data, at);
                let length = u32_at(&data, at + 8) as u64;
                at += RUN_BYTES;
                if length == 0 || offset as f64 + length as f64 > card_bytes as f64 {
                    return Err(damaged());
                }
                runs.push((offset, length));
                starts.push(offset);
                lengths.push(length);
                sum += length;
            }
            if sum != bytes {
                return Err(damaged());
            }
            places.push(runs);
        }
        if places.is_empty() {
            return Err(damaged());
        }
        pieces.push(Piece {
            hash,
            bytes,
            pack: if pack == NO_PACK { -1 } else { pack as i32 },
            stored: flags & STORED != 0,
            packed_length,
            pack_offset,
            places,
        });
    }
    if at != data.len() {
        return Err(damaged());
    }
    // The places cover the card, each byte once.
    let mut order: Vec<usize> = (0..starts.len()).collect();
    order.sort_by(|a, b| starts[*a].cmp(&starts[*b]));
    let mut end = 0u64;
    for i in order {
        if starts[i] != end {
            return Err(damaged());
        }
        end += lengths[i];
    }
    if end != card_bytes {
        return Err(damaged());
    }
    Ok(CardFiles { card_bytes, packs, pieces })
}

/// A file of a FAT image with its runs on the image (fat32 `files()`).
pub struct FileRuns {
    pub size: u64,
    pub runs: Vec<Run>,
}

/// A FAT image's files cut into pieces as card.files cuts them: each piece's runs.
pub fn file_piece_runs(files: &[FileRuns]) -> Vec<Vec<Run>> {
    let mut out: Vec<Vec<Run>> = Vec::new();
    for f in files {
        let mut piece: Vec<Run> = Vec::new();
        let mut room = FILE_PIECE;
        for &(start, length) in &f.runs {
            let mut offset = start;
            let mut left = length;
            while left > 0 {
                let take = room.min(left);
                match piece.last_mut() {
                    Some(last) if last.0 + last.1 == offset => last.1 += take,
                    _ => piece.push((offset, take)),
                }
                offset += take;
                left -= take;
                room -= take;
                if room == 0 {
                    out.push(std::mem::take(&mut piece));
                    room = FILE_PIECE;
                }
            }
        }
        if !piece.is_empty() {
            out.push(piece);
        }
    }
    out
}

/// fat32's files as `{ size, runs }`.
pub fn fat_file_runs(fat: &mut FatImage) -> GamesResult<Vec<FileRuns>> {
    Ok(fat
        .files()?
        .into_iter()
        .map(|f| FileRuns { size: f.size as u64, runs: f.runs.into_iter().map(|(o, n)| (o as u64, n as u64)).collect() })
        .collect())
}

fn read_runs(file: &File, runs: &[Run], total: u64) -> GamesResult<Vec<u8>> {
    let mut out = vec![0u8; total as usize];
    let mut at = 0usize;
    for &(offset, length) in runs {
        let mut done = 0u64;
        while done < length {
            let n = read_once(file, &mut out[at + done as usize..at + length as usize], offset + done)?;
            if n == 0 {
                // Past the file's end: zeros (a card being made that was not as long yet).
                break;
            }
            done += n as u64;
        }
        at += length as usize;
    }
    Ok(out)
}

fn write_runs(file: &File, runs: &[Run], data: &[u8]) -> GamesResult<()> {
    let mut at = 0usize;
    for &(offset, length) in runs {
        write_all_at(file, &data[at..at + length as usize], offset)?;
        at += length as usize;
    }
    Ok(())
}

/// The file pieces of a card on this computer (an older release, the player's own copy): hash ->
/// where they are on it. Reads the whole card; one that is no FAT image has none.
pub async fn local_pieces(card: &str, signal: Option<&Signal>, on_read: Option<&(dyn Fn(u64) + Send + Sync)>) -> GamesResult<HashMap<String, Vec<Run>>> {
    let mut found: HashMap<String, Vec<Run>> = HashMap::new();
    let path = card.to_owned();
    let pieces = blocking(move || -> Option<Vec<Vec<Run>>> {
        let mut fat = FatImage::open(&path).ok()?;
        let files = fat_file_runs(&mut fat);
        let _ = fat.close();
        files.ok().map(|f| file_piece_runs(&f))
    })
    .await;
    let Some(mut pieces) = pieces else {
        return Ok(found);
    };
    // In card order, so the card is read front to back.
    pieces.sort_by(|a, b| a[0].0.cmp(&b[0].0));
    let handle = Handle::open_read(card).await?;
    // Read in batches on the blocking thread; the signal and the progress between them.
    let mut i = 0usize;
    while i < pieces.len() {
        throw_if_aborted(signal)?;
        let batch: Vec<Vec<Run>> = pieces[i..(i + 64).min(pieces.len())].to_vec();
        let hashed: Vec<(String, u64)> = handle
            .with(move |f| {
                batch
                    .iter()
                    .map(|runs| {
                        let bytes: u64 = runs.iter().map(|r| r.1).sum();
                        Ok((hex(&chunk_hash(&read_runs(f, runs, bytes)?)), bytes))
                    })
                    .collect()
            })
            .await?;
        for (k, (key, bytes)) in hashed.into_iter().enumerate() {
            found.entry(key).or_insert_with(|| pieces[i + k].clone());
            if let Some(on) = on_read {
                on(bytes);
            }
        }
        i += 64;
    }
    Ok(found)
}

/// Where a piece's bytes are to be fetched from: stretches of one file on a web host, packed or as they are.
struct Want {
    piece: usize,
    url: String,
    segments: Vec<(u64, u64)>,
    packed: bool,
}

struct Cut {
    want: usize,
    segment: usize,
    offset: u64,
    length: u64,
}

/// One request: a stretch of a file, and the pieces' segments cut from it.
struct Request {
    url: String,
    first: i64,
    last: i64,
    cuts: Vec<Cut>,
}

/// JavaScript's `<` on two strings: UTF-16 code units.
fn js_less(a: &str, b: &str) -> bool {
    a.encode_utf16().lt(b.encode_utf16())
}

fn plan_requests(wants: &[Want]) -> Vec<Request> {
    let mut segments: Vec<Cut> = Vec::new();
    for (w, want) in wants.iter().enumerate() {
        for (i, s) in want.segments.iter().enumerate() {
            segments.push(Cut { want: w, segment: i, offset: s.0, length: s.1 });
        }
    }
    segments.sort_by(|a, b| {
        let (ua, ub) = (&wants[a.want].url, &wants[b.want].url);
        if ua == ub {
            a.offset.cmp(&b.offset)
        } else if js_less(ua, ub) {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
    let mut requests: Vec<Request> = Vec::new();
    for s in segments {
        let url = &wants[s.want].url;
        let end = s.offset as i64 + s.length as i64 - 1;
        let offset = s.offset as i64;
        if let Some(r) = requests.last_mut() {
            if &r.url == url && offset - r.last - 1 <= MAX_GAP_BYTES && offset >= r.first && end.max(r.last) - r.first + 1 <= MAX_REQUEST_BYTES {
                r.last = r.last.max(end);
                r.cuts.push(s);
                continue;
            }
        }
        requests.push(Request { url: url.clone(), first: offset, last: end, cuts: vec![s] });
    }
    requests
}

/// Where the rest of a card is fetched from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssembleSource {
    /// Our store's packs: the catalog's `packs`, in its order.
    Packs(Vec<StoreFile>),
    /// The card itself as a plain file on a web host (a makers' card file): each piece where the card has it.
    Plain(String),
}

/// The options of [`assemble_from_files`].
pub struct AssembleFromFiles<'a> {
    pub file: &'a str,
    pub list: &'a CardFiles,
    pub local: &'a [String],
    /// None: nothing is fetched, and a piece missing is an error.
    pub from: Option<&'a AssembleSource>,
    pub fetch_range: &'a RangeFetch,
    pub signal: Option<&'a Signal>,
    pub on_progress: Option<OnProgress<'a>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilesResult {
    pub fetched_bytes: u64,
    pub copied_bytes: u64,
    pub kept_bytes: u64,
    pub missing: u64,
    /// How long the check (with the copy from the cards here) took, and the download after it.
    pub check_ms: f64,
    pub download_ms: f64,
}

/// Makes `file` the card `list` describes. What the file holds right already is kept (a download
/// that stopped), the pieces the cards at `local` have are copied from them, the rest is fetched
/// from `from`. Resolves with what it cost.
pub async fn assemble_from_files(options: AssembleFromFiles<'_>) -> GamesResult<FilesResult> {
    let AssembleFromFiles { file, list, local, from, fetch_range, signal, on_progress } = options;
    let started = ppo_common::js::date_now();
    let handle = Handle::open_or_create(file).await?;
    let before = handle.size().await?;
    if before != list.card_bytes {
        handle.truncate(list.card_bytes).await?;
    }
    let card_bytes = list.card_bytes as f64;
    // Which pieces are right in the file already. A new file is zeros: its all-zero pieces are.
    let mut need: Vec<usize> = Vec::new();
    let mut kept_bytes = 0u64;
    // Each card here counts twice: once read (its pieces hashed), once for what is copied from it.
    // The copy of a release before is most of an update (8 GB of Cobalt X 1.34 into 1.35) and showed
    // no progress: the check sat at 98% (what its files take of the card) for as long as it ran.
    let check_total = (if before > 0 { card_bytes } else { 0.0 }) + 2.0 * local.len() as f64 * card_bytes;
    let checked = Mutex::new(0f64);
    let tell = |phase: ProgressPhase, done: f64, total: f64| {
        if let Some(on) = on_progress {
            on(PackProgress { phase, done: done.min(total), total });
        }
    };
    if before == 0 {
        for (i, piece) in list.pieces.iter().enumerate() {
            if piece.pack < 0 {
                kept_bytes += piece.bytes * piece.places.len() as u64;
            } else {
                need.push(i);
            }
        }
    } else {
        // Checked in batches of 256 pieces on the blocking thread (a progress at each 256th, as the original).
        let mut i = 0usize;
        while i < list.pieces.len() {
            throw_if_aborted(signal)?;
            let end = (i + 256).min(list.pieces.len());
            let batch: Vec<Piece> = list.pieces[i..end].to_vec();
            let verdicts: Vec<(bool, u64)> = handle
                .with(move |f| {
                    let mut out = Vec::new();
                    for piece in &batch {
                        let mut right = true;
                        let mut read = 0u64;
                        for runs in &piece.places {
                            let data = read_runs(f, runs, piece.bytes)?;
                            read += piece.bytes;
                            if chunk_hash(&data) != piece.hash {
                                right = false;
                                break;
                            }
                        }
                        out.push((right, read));
                    }
                    Ok(out)
                })
                .await?;
            for (k, (right, read)) in verdicts.into_iter().enumerate() {
                let piece = &list.pieces[i + k];
                *checked.lock().unwrap() += read as f64;
                if right {
                    kept_bytes += piece.bytes * piece.places.len() as u64;
                } else {
                    need.push(i + k);
                }
                if (i + k) % 256 == 0 {
                    tell(ProgressPhase::Check, *checked.lock().unwrap(), check_total);
                }
            }
            i = end;
        }
    }
    // All-zero pieces are written, not fetched.
    let mut left: Vec<usize> = Vec::new();
    let mut zero_writes: Vec<Piece> = Vec::new();
    for &i in &need {
        let piece = &list.pieces[i];
        if piece.pack < 0 {
            zero_writes.push(piece.clone());
        } else {
            left.push(i);
        }
    }
    handle
        .with(move |f| {
            for piece in &zero_writes {
                let zeros = vec![0u8; piece.bytes as usize];
                for runs in &piece.places {
                    write_runs(f, runs, &zeros)?;
                }
            }
            Ok(())
        })
        .await?;
    // The pieces the cards here have.
    let mut copied_bytes = 0u64;
    for card in local {
        if left.is_empty() {
            break;
        }
        let start = *checked.lock().unwrap();
        let on_read = |bytes: u64| {
            let now = {
                let mut c = checked.lock().unwrap();
                *c += bytes as f64;
                *c
            };
            tell(ProgressPhase::Check, now, check_total);
        };
        let have = local_pieces(card, signal, Some(&on_read)).await?;
        *checked.lock().unwrap() = start + card_bytes;
        let copied = start + 2.0 * card_bytes;
        if have.is_empty() {
            *checked.lock().unwrap() = copied;
            continue;
        }
        let Ok(source) = Handle::open_read(card).await else {
            *checked.lock().unwrap() = copied;
            continue;
        };
        // What this card gives, for its share of the progress: the bytes written.
        let to_copy: f64 = left
            .iter()
            .map(|&i| &list.pieces[i])
            .filter(|p| have.contains_key(&hex(&p.hash)))
            .map(|p| (p.bytes * p.places.len() as u64) as f64)
            .sum();
        let mut written = 0f64;
        let mut still: Vec<usize> = Vec::new();
        for &i in &left {
            let piece = &list.pieces[i];
            let Some(runs) = have.get(&hex(&piece.hash)) else {
                still.push(i);
                continue;
            };
            throw_if_aborted(signal)?;
            let runs = runs.clone();
            let bytes = piece.bytes;
            let data = source.with(move |f| read_runs(f, &runs, bytes)).await?;
            written += (piece.bytes * piece.places.len() as u64) as f64;
            if chunk_hash(&data) != piece.hash {
                still.push(i); // (the card changed while it was read)
                continue;
            }
            let places = piece.places.clone();
            handle
                .with(move |f| {
                    for place in &places {
                        write_runs(f, place, &data)?;
                    }
                    Ok(())
                })
                .await?;
            copied_bytes += piece.bytes;
            let now = start + card_bytes + (card_bytes * written / to_copy).floor();
            *checked.lock().unwrap() = now;
            tell(ProgressPhase::Check, now, check_total);
        }
        left = still;
        *checked.lock().unwrap() = copied;
    }
    tell(ProgressPhase::Check, check_total, check_total);
    let check_ms = ppo_common::js::date_now() - started;
    // The rest, fetched.
    if !left.is_empty() && from.is_none() {
        return Ok(FilesResult { fetched_bytes: 0, copied_bytes, kept_bytes, missing: left.len() as u64, check_ms, download_ms: 0.0 });
    }
    let mut wants: Vec<Want> = Vec::new();
    for &i in &left {
        let piece = &list.pieces[i];
        match from.expect("a source when pieces are left") {
            AssembleSource::Packs(packs) => {
                let pack = usize::try_from(piece.pack).ok().and_then(|p| packs.get(p));
                let Some(pack) = pack.filter(|pack| piece.pack_offset + piece.packed_length <= pack.bytes) else {
                    return Err(GamesError::pack("The game's file list does not match its files on the download server."));
                };
                wants.push(Want { piece: i, url: pack.url.clone(), segments: vec![(piece.pack_offset, piece.packed_length)], packed: !piece.stored });
            }
            AssembleSource::Plain(url) => {
                wants.push(Want { piece: i, url: url.clone(), segments: piece.places[0].clone(), packed: false });
            }
        }
    }
    let requests = plan_requests(&wants);
    let total: i64 = requests.iter().map(|r| r.last - r.first + 1).sum();
    let done = Mutex::new(0i64);
    let next = AtomicUsize::new(0);
    tell(ProgressPhase::Download, 0.0, total as f64);
    let parts: Mutex<HashMap<usize, Vec<Option<Vec<u8>>>>> = Mutex::new(HashMap::new());
    let worker = || async {
        loop {
            let at = next.fetch_add(1, Ordering::SeqCst);
            if at >= requests.len() {
                return Ok::<(), GamesError>(());
            }
            let request = &requests[at];
            throw_if_aborted(signal)?;
            let data = fetch_range(request.url.clone(), request.first, request.last, signal.cloned()).await?;
            if data.len() as i64 != request.last - request.first + 1 {
                return Err(GamesError::pack("The download server sent less than was asked for."));
            }
            for cut in &request.cuts {
                let want = &wants[cut.want];
                let from = (cut.offset as i64 - request.first) as usize;
                let whole = {
                    let mut parts = parts.lock().unwrap();
                    let got = parts.entry(cut.want).or_insert_with(|| vec![None; want.segments.len()]);
                    got[cut.segment] = Some(data[from..from + cut.length as usize].to_vec());
                    if got.iter().filter(|g| g.is_some()).count() < want.segments.len() {
                        None
                    } else {
                        parts.remove(&cut.want)
                    }
                };
                let Some(got) = whole else { continue };
                let piece = &list.pieces[want.piece];
                let joined: Vec<u8> = got.into_iter().flatten().flatten().collect();
                let bytes = if want.packed { inflate_raw_sync(&joined, piece.bytes as usize).ok_or_else(|| GamesError::pack("A part of the download is damaged."))? } else { joined };
                if bytes.len() as u64 != piece.bytes || chunk_hash(&bytes) != piece.hash {
                    return Err(GamesError::pack("A part of the download is not what it should be."));
                }
                let places = piece.places.clone();
                handle
                    .with(move |f| {
                        for place in &places {
                            write_runs(f, place, &bytes)?;
                        }
                        Ok(())
                    })
                    .await?;
            }
            let now = {
                let mut d = done.lock().unwrap();
                *d += request.last - request.first + 1;
                *d
            };
            tell(ProgressPhase::Download, now as f64, total as f64);
        }
    };
    futures::future::try_join_all((0..PARALLEL.min(requests.len())).map(|_| worker())).await?;
    handle.sync().await?;
    Ok(FilesResult {
        fetched_bytes: total as u64,
        copied_bytes,
        kept_bytes,
        missing: 0,
        check_ms,
        download_ms: ppo_common::js::date_now() - started - check_ms,
    })
}

/// What a first install of a card fetches from our store's packs: every piece's packed bytes once.
pub fn list_download_bytes(list: &CardFiles) -> u64 {
    list.pieces.iter().map(|p| p.packed_length).sum()
}
