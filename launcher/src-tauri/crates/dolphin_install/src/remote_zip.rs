//! brawlback/remote_zip.ts: reads chosen files out of a zip on a web server without downloading
//! the whole archive: the central directory first (one Range request for the file's end), then one
//! Range request per run of wanted entries. Brawlback's release zip is ~570 MB, most of it debug
//! symbols and another game's SD card; its Dolphin is a fraction of that. Project+'s release zip is
//! read the same way for its sd.raw alone.

use crate::error::{InstallError, InstallResult};
use crate::fetch::{throw_if_aborted, AbortSignal, Body, Fetch, NodeFetch, Request, Response, READ_STREAM_BYTES};
use crate::fsx;
use ppo_dolphin_base::node_path;
use std::io::{Read, Write};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    /// 0 stored, 8 deflate, 9 Deflate64.
    pub method: u16,
    pub crc32: u32,
    pub compressed_size: u64,
    pub size: u64,
    /// Where its local header starts in the archive.
    pub offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteZip {
    pub url: String,
    /// The archive's size in bytes.
    pub size: u64,
    pub entries: Vec<ZipEntry>,
}

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const EOCD64_LOCATOR_SIGNATURE: u32 = 0x0706_4b50;
const EOCD64_SIGNATURE: u32 = 0x0606_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
pub(crate) const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
/// The end record, its longest comment and the zip64 locator in front of it.
const TAIL_BYTES: u64 = 22 + 65535 + 20;
/// Wanted entries this close together (in the archive) come in one request, the gap read and dropped.
const MAX_GAP_BYTES: i128 = 2 * 1024 * 1024;
/// A central directory longer than this is not an archive of ours.
const MAX_DIRECTORY_BYTES: u64 = 64 * 1024 * 1024;

/// CRC-32 of `data`, continuing `crc` (0 to start).
pub fn crc32(data: &[u8], crc: u32) -> u32 {
    let mut hasher = crc32fast::Hasher::new_with_initial(crc);
    hasher.update(data);
    hasher.finalize()
}

/// Whether this launcher unpacks entries packed with `method`: stored, deflate, Deflate64.
pub fn readable_method(method: u16) -> bool {
    matches!(method, 0 | 8 | 9)
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"))
}

/// `zlib.createInflateRaw()`'s chunk size.
const ZLIB_CHUNK: usize = 16 * 1024;
/// inflate64.ts's `OUT_BYTES`.
const INFLATE64_OUT_BYTES: usize = 4 * 1024 * 1024;

/// The stream that unpacks an entry packed with a method (8 or 9; 0 hands its input on).
pub(crate) enum Unpacker {
    Stored,
    /// `zlib.createInflateRaw()`, with the pieces it hands on: its 16 KB buffer as far as each
    /// write filled it.
    Deflate { z: Box<flate2::Decompress>, buffer: Vec<u8>, offset: usize, ended: bool },
    /// `createInflate64()` (brawlback/inflate64.ts).
    Deflate64 { z: Box<deflate64::InflaterManaged>, ended: bool },
}

impl Unpacker {
    pub(crate) fn new(method: u16) -> Unpacker {
        match method {
            0 => Unpacker::Stored,
            9 => Unpacker::Deflate64 { z: Box::new(deflate64::InflaterManaged::new()), ended: false },
            _ => Unpacker::Deflate { z: Box::new(flate2::Decompress::new(false)), buffer: vec![0; ZLIB_CHUNK], offset: 0, ended: false },
        }
    }

    /// Hands it the next piece of the stream; what that unpacked goes to `emit`, piece by piece.
    pub(crate) fn write(&mut self, mut input: &[u8], emit: &mut dyn FnMut(&[u8]) -> InstallResult<()>) -> InstallResult<()> {
        match self {
            Unpacker::Stored => emit(input),
            Unpacker::Deflate { z, buffer, offset, ended } => {
                while !*ended {
                    let (in_before, out_before) = (z.total_in(), z.total_out());
                    let status = z.decompress(input, &mut buffer[*offset..], flate2::FlushDecompress::None).map_err(|err| {
                        InstallError::new(err.message().unwrap_or("invalid stored block lengths").to_owned()).with_code("Z_DATA_ERROR")
                    })?;
                    input = &input[(z.total_in() - in_before) as usize..];
                    let have = (z.total_out() - out_before) as usize;
                    let room_left = ZLIB_CHUNK - *offset - have;
                    if have > 0 {
                        emit(&buffer[*offset..*offset + have])?;
                        *offset += have;
                    }
                    if room_left == 0 || *offset >= ZLIB_CHUNK {
                        *offset = 0;
                    }
                    if status == flate2::Status::StreamEnd {
                        *ended = true;
                    } else if room_left != 0 {
                        break;
                    }
                }
                Ok(())
            }
            Unpacker::Deflate64 { z, ended } => {
                // One piece for what a write unpacked, as inflate64.ts hands it on (it cuts a piece
                // where its 4 MB buffer is full).
                let mut out: Vec<u8> = Vec::new();
                let mut buffer = vec![0u8; 64 * 1024];
                while !*ended {
                    let result = z.inflate(input, &mut buffer);
                    if result.data_error {
                        return Err(InstallError::new("The packed data is damaged."));
                    }
                    input = &input[result.bytes_consumed..];
                    out.extend_from_slice(&buffer[..result.bytes_written]);
                    if out.len() >= INFLATE64_OUT_BYTES {
                        emit(&out)?;
                        out.clear();
                    }
                    if z.finished() {
                        *ended = true;
                    } else if result.bytes_written == 0 && input.is_empty() {
                        break;
                    }
                }
                if !out.is_empty() {
                    emit(&out)?;
                }
                Ok(())
            }
        }
    }

    /// The stream has no more: the error of one that ended early.
    pub(crate) fn end(&mut self) -> InstallResult<()> {
        match self {
            Unpacker::Deflate { ended: false, .. } => Err(InstallError::new("unexpected end of file").with_code("Z_BUF_ERROR")),
            Unpacker::Deflate64 { ended: false, .. } => Err(InstallError::new("The packed data ended early.")),
            _ => Ok(()),
        }
    }
}

async fn fetch_range(fetch: &dyn Fetch, url: &str, range: &str, signal: Option<&AbortSignal>) -> InstallResult<Response> {
    let headers = [("Range", format!("bytes={range}"))];
    let response = fetch.fetch(Request { url, headers: &headers, signal }).await?;
    if response.status != 206 {
        return Err(InstallError::new(format!("Could not read {url}: HTTP {} (the server must answer byte ranges)", response.status)));
    }
    Ok(response)
}

/// Which sizes and offsets an entry's extra field is asked for.
struct Zip64Want {
    size: bool,
    compressed: bool,
    offset: bool,
}

#[derive(Default)]
struct Zip64Values {
    size: Option<u64>,
    compressed: Option<u64>,
    offset: Option<u64>,
}

/// Sizes and offsets a zip64 archive keeps in an entry's extra field, in the order they are missing.
fn zip64_values(extra: &[u8], want: &Zip64Want) -> Zip64Values {
    let mut out = Zip64Values::default();
    let mut at = 0;
    while at + 4 <= extra.len() {
        let id = u16_at(extra, at);
        let length = usize::from(u16_at(extra, at + 2));
        if id == 0x0001 {
            let mut field = at + 4;
            let end = at + 4 + length;
            // (a field the extra's length cuts short throws a RangeError in the original)
            let next = |field: &mut usize| {
                let value = if *field + 8 <= extra.len() { u64_at(extra, *field) } else { 0 };
                *field += 8;
                value
            };
            if want.size && field + 8 <= end {
                out.size = Some(next(&mut field));
            }
            if want.compressed && field + 8 <= end {
                out.compressed = Some(next(&mut field));
            }
            if want.offset && field + 8 <= end {
                out.offset = Some(next(&mut field));
            }
            break;
        }
        at += 4 + length;
    }
    out
}

/// The entries of a zip's central directory (`directory`: its bytes).
pub fn parse_central_directory(directory: &[u8], count: u64) -> InstallResult<Vec<ZipEntry>> {
    let damaged = || InstallError::new("The archive's file list is damaged");
    let mut entries = Vec::new();
    let mut at = 0usize;
    for _ in 0..count {
        if at + 46 > directory.len() || u32_at(directory, at) != CENTRAL_SIGNATURE {
            return Err(damaged());
        }
        let method = u16_at(directory, at + 10);
        let crc = u32_at(directory, at + 16);
        let mut compressed_size = u64::from(u32_at(directory, at + 20));
        let mut size = u64::from(u32_at(directory, at + 24));
        let name_length = usize::from(u16_at(directory, at + 28));
        let extra_length = usize::from(u16_at(directory, at + 30));
        let comment_length = usize::from(u16_at(directory, at + 32));
        let mut offset = u64::from(u32_at(directory, at + 42));
        let end = at + 46 + name_length + extra_length + comment_length;
        if end > directory.len() {
            return Err(damaged());
        }
        let name = String::from_utf8_lossy(&directory[at + 46..at + 46 + name_length]).into_owned();
        let extra = &directory[at + 46 + name_length..at + 46 + name_length + extra_length];
        let big = zip64_values(
            extra,
            &Zip64Want { size: size == 0xffff_ffff, compressed: compressed_size == 0xffff_ffff, offset: offset == 0xffff_ffff },
        );
        size = big.size.unwrap_or(size);
        compressed_size = big.compressed.unwrap_or(compressed_size);
        offset = big.offset.unwrap_or(offset);
        entries.push(ZipEntry { name, method, crc32: crc, compressed_size, size, offset });
        at = end;
    }
    Ok(entries)
}

/// `{ fetch, signal }` of [`open_remote_zip`].
#[derive(Default, Clone, Copy)]
pub struct OpenRemoteZip<'a> {
    /// `None`: Node's fetch.
    pub fetch: Option<&'a dyn Fetch>,
    pub signal: Option<&'a AbortSignal>,
}

/// `Number(/\/(\d+)$/.exec(contentRange)?.[1])`, when it is a number.
fn total_of(content_range: &str) -> Option<u64> {
    let (_, digits) = content_range.rsplit_once('/')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(digits.parse().unwrap_or(u64::MAX))
}

/// Reads the file list of the zip at `url`.
pub async fn open_remote_zip(url: &str, opts: OpenRemoteZip<'_>) -> InstallResult<RemoteZip> {
    let fetch: &dyn Fetch = opts.fetch.unwrap_or(&NodeFetch);
    // How long the file is, from its first byte: GitHub's release downloads refuse "the last N bytes"
    // (`bytes=-N`: HTTP 501 "Unsupported client range"), so the end is asked for by its offsets.
    let first_response = fetch_range(fetch, url, "0-0", opts.signal).await?;
    let total = total_of(&first_response.header("content-range").unwrap_or_default());
    // A release download redirects to a signed address: the next requests go straight there.
    let resolved = if first_response.url.is_empty() { url.to_owned() } else { first_response.url.clone() };
    drop(first_response);
    let Some(total) = total.filter(|total| *total >= 22) else {
        return Err(InstallError::new(format!("Could not read {url}: the server did not say how long the file is")));
    };
    let tail_response = fetch_range(fetch, &resolved, &format!("{}-{}", total.saturating_sub(TAIL_BYTES), total - 1), opts.signal).await?;
    let tail = tail_response.array_buffer().await?;
    let mut eocd = None;
    if tail.len() >= 22 {
        for i in (0..=tail.len() - 22).rev() {
            if u32_at(&tail, i) == EOCD_SIGNATURE && i + 22 + usize::from(u16_at(&tail, i + 20)) == tail.len() {
                eocd = Some(i);
                break;
            }
        }
    }
    let Some(eocd) = eocd else {
        return Err(InstallError::new(format!("{url} is not a zip archive")));
    };
    let mut count = u64::from(u16_at(&tail, eocd + 10));
    let mut directory_size = u64::from(u32_at(&tail, eocd + 12));
    let mut directory_offset = u64::from(u32_at(&tail, eocd + 16));
    if count == 0xffff || directory_size == 0xffff_ffff || directory_offset == 0xffff_ffff {
        let damaged = || InstallError::new(format!("{url}: the archive's end record is damaged"));
        if eocd < 20 || u32_at(&tail, eocd - 20) != EOCD64_LOCATOR_SIGNATURE {
            return Err(damaged());
        }
        let record_offset = u64_at(&tail, eocd - 20 + 8);
        let record_response =
            fetch_range(fetch, &resolved, &format!("{record_offset}-{}", record_offset.saturating_add(55)), opts.signal).await?;
        let record = record_response.array_buffer().await?;
        if record.len() < 56 || u32_at(&record, 0) != EOCD64_SIGNATURE {
            return Err(damaged());
        }
        count = u64_at(&record, 32);
        directory_size = u64_at(&record, 40);
        directory_offset = u64_at(&record, 48);
    }
    if directory_size > MAX_DIRECTORY_BYTES || directory_offset.saturating_add(directory_size) > total {
        return Err(InstallError::new(format!("{url}: the archive's file list is damaged")));
    }
    // The tail usually holds the whole directory already.
    let tail_start = total - tail.len() as u64;
    let entries = if directory_offset >= tail_start {
        let from = ((directory_offset - tail_start) as usize).min(tail.len());
        let to = (from + directory_size as usize).min(tail.len());
        parse_central_directory(&tail[from..to], count)?
    } else {
        let response =
            fetch_range(fetch, &resolved, &format!("{directory_offset}-{}", directory_offset + directory_size - 1), opts.signal).await?;
        parse_central_directory(&response.array_buffer().await?, count)?
    };
    Ok(RemoteZip { url: resolved, size: total, entries })
}

/// Reads a response's bytes in order: exact counts, skips, and runs handed to a consumer.
struct ByteReader {
    body: Box<dyn Body>,
    chunk: Vec<u8>,
    at: usize,
}

impl ByteReader {
    fn new(body: Box<dyn Body>) -> ByteReader {
        ByteReader { body, chunk: Vec::new(), at: 0 }
    }

    async fn fill(&mut self) -> InstallResult<bool> {
        if self.at < self.chunk.len() {
            return Ok(true);
        }
        match self.body.chunk().await? {
            None => Ok(false),
            Some(value) => {
                self.chunk = value;
                self.at = 0;
                Ok(true)
            }
        }
    }

    /// The next piece of the next `left` bytes, or the error of a download that ended early.
    async fn piece(&mut self, left: u64) -> InstallResult<&[u8]> {
        if !self.fill().await? {
            return Err(InstallError::new("The download ended early"));
        }
        let take = (left.min((self.chunk.len() - self.at) as u64)) as usize;
        let piece = &self.chunk[self.at..self.at + take];
        self.at += take;
        Ok(piece)
    }

    async fn read(&mut self, count: u64) -> InstallResult<Vec<u8>> {
        let mut out = Vec::with_capacity(count as usize);
        while (out.len() as u64) < count {
            let piece = self.piece(count - out.len() as u64).await?;
            out.extend_from_slice(piece);
        }
        Ok(out)
    }

    async fn skip(&mut self, count: i128) -> InstallResult<()> {
        let mut left = count;
        while left > 0 {
            left -= self.piece(left as u64).await?.len() as i128;
        }
        Ok(())
    }
}

/// Whether `file` already is `entry`'s content (its size and CRC-32).
async fn already_extracted(file: &str, entry: &ZipEntry) -> bool {
    let (file, size, crc) = (file.to_owned(), entry.size, entry.crc32);
    tokio::task::spawn_blocking(move || {
        let Ok(meta) = std::fs::metadata(&file) else { return false };
        if !meta.is_file() || meta.len() != size {
            return false;
        }
        let Ok(mut handle) = std::fs::File::open(&file) else { return false };
        let mut hasher = crc32fast::Hasher::new();
        let mut buffer = vec![0u8; READ_STREAM_BYTES];
        loop {
            match handle.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => hasher.update(&buffer[..n]),
                Err(_) => return false,
            }
        }
        hasher.finalize() == crc
    })
    .await
    .unwrap_or(false)
}

fn unreadable(entry: &ZipEntry) -> InstallError {
    InstallError::new(format!("{} is packed in a way this launcher can't read (method {})", entry.name, entry.method))
}

fn write_error(err: &std::io::Error) -> InstallError {
    InstallError::io_call(err, "write")
}

/// One entry's data from `reader` (positioned at its local header) into `file`, checked. Returns
/// how many bytes the entry took in the archive (its header and its packed data).
async fn extract_entry(reader: &mut ByteReader, entry: &ZipEntry, file: &str, on_bytes: &mut (dyn FnMut(u64) + Send)) -> InstallResult<u64> {
    let header = reader.read(30).await?;
    if u32_at(&header, 0) != LOCAL_SIGNATURE {
        return Err(InstallError::new(format!("The archive is damaged at {}", entry.name)));
    }
    let header_bytes = 30 + u64::from(u16_at(&header, 26)) + u64::from(u16_at(&header, 28));
    reader.skip(i128::from(header_bytes) - 30).await?;
    if !readable_method(entry.method) {
        return Err(unreadable(entry));
    }
    fsx::mkdir_p(&node_path::dirname(file)).await?;
    let partial = format!("{file}.part");
    let work = async {
        let mut out = std::fs::File::create(&partial).map_err(|err| InstallError::io(&err, "open", &partial))?;
        let mut crc = crc32fast::Hasher::new();
        let mut written = 0u64;
        let mut unpacker = Unpacker::new(entry.method);
        let mut left = entry.compressed_size;
        while left > 0 {
            let piece = reader.piece(left).await?;
            left -= piece.len() as u64;
            on_bytes(piece.len() as u64);
            unpacker.write(piece, &mut |data| {
                crc.update(data);
                written += data.len() as u64;
                out.write_all(data).map_err(|err| write_error(&err))
            })?;
        }
        unpacker.end()?;
        drop(out);
        if written != entry.size || crc.finalize() != entry.crc32 {
            return Err(InstallError::new(format!("{} did not arrive whole", entry.name)));
        }
        fsx::rename(&partial, file).await?;
        Ok(header_bytes + entry.compressed_size)
    };
    match work.await {
        Ok(taken) => Ok(taken),
        Err(err) => {
            let _ = fsx::rm_force(&partial).await;
            Err(err)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractItem {
    pub entry: ZipEntry,
    pub file: String,
}

/// The bytes `extract_remote_entries` downloads for `items`: their packed sizes.
pub fn download_bytes(items: &[ExtractItem]) -> u64 {
    items.iter().map(|item| item.entry.compressed_size).sum()
}

/// `{ fetch, signal, onProgress }` of [`extract_remote_entries`].
#[derive(Default)]
pub struct ExtractRemoteEntries<'a> {
    /// `None`: Node's fetch.
    pub fetch: Option<&'a dyn Fetch>,
    pub signal: Option<&'a AbortSignal>,
    /// `(current, total)`: packed bytes of all items, done ones included.
    pub on_progress: Option<&'a mut (dyn FnMut(u64, u64) + Send)>,
}

/// Downloads `items` out of `zip`, each entry into its file, CRC-checked. Entries that are already
/// there (same size and CRC) are not downloaded again, so a failed run continues where it stopped.
/// `on_progress` counts packed bytes of all items, done ones included.
pub async fn extract_remote_entries(zip: &RemoteZip, items: &[ExtractItem], opts: ExtractRemoteEntries<'_>) -> InstallResult<()> {
    let fetch: &dyn Fetch = opts.fetch.unwrap_or(&NodeFetch);
    let total = download_bytes(items);
    let mut current = 0u64;
    let mut on_progress = opts.on_progress;
    let mut sorted: Vec<&ExtractItem> = items.iter().collect();
    sorted.sort_by_key(|item| item.entry.offset);
    let mut wanted: Vec<&ExtractItem> = Vec::new();
    for item in sorted {
        throw_if_aborted(opts.signal)?;
        if item.entry.size == 0 {
            fsx::mkdir_p(&node_path::dirname(&item.file)).await?;
            fsx::write_file(&item.file, b"").await?;
            continue;
        }
        if already_extracted(&item.file, &item.entry).await {
            current += item.entry.compressed_size;
            if let Some(report) = on_progress.as_mut() {
                report(current, total);
            }
        } else {
            wanted.push(item);
        }
    }
    // The longest local header: 30 bytes, a name and an extra field.
    let span = |item: &ExtractItem| i128::from(item.entry.offset) + 30 + 2 * 65535 + i128::from(item.entry.compressed_size);
    let mut index = 0;
    while index < wanted.len() {
        let mut last = index;
        while last + 1 < wanted.len() && i128::from(wanted[last + 1].entry.offset) - span(wanted[last]) < MAX_GAP_BYTES {
            last += 1;
        }
        let start = wanted[index].entry.offset;
        let end = i128::from(zip.size).min(span(wanted[last])) - 1;
        let response = fetch_range(fetch, &zip.url, &format!("{start}-{end}"), opts.signal).await?;
        let Some(body) = response.body else {
            return Err(InstallError::new(format!("Could not read {}: empty answer", zip.url)));
        };
        let mut reader = ByteReader::new(body);
        let mut position = i128::from(start);
        for item in &wanted[index..=last] {
            throw_if_aborted(opts.signal)?;
            let entry = &item.entry;
            reader.skip(i128::from(entry.offset) - position).await?;
            let before = current;
            let taken = extract_entry(&mut reader, entry, &item.file, &mut |bytes| {
                current += bytes;
                if let Some(report) = on_progress.as_mut() {
                    report(current, total);
                }
            })
            .await?;
            position = i128::from(entry.offset) + i128::from(taken);
            // Progress counts packed data only, whatever the header took.
            current = before + entry.compressed_size;
            if let Some(report) = on_progress.as_mut() {
                report(current, total);
            }
        }
        index = last + 1;
    }
    Ok(())
}

/// `phase` of [`extract_large_entry`]'s progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LargePhase {
    Download,
    Unpack,
}

impl LargePhase {
    pub fn as_str(self) -> &'static str {
        match self {
            LargePhase::Download => "download",
            LargePhase::Unpack => "unpack",
        }
    }
}

/// The options of [`extract_large_entry`].
#[derive(Default)]
pub struct ExtractLargeEntry<'a> {
    /// `None`: Node's fetch.
    pub fetch: Option<&'a dyn Fetch>,
    pub signal: Option<&'a AbortSignal>,
    /// `(phase, current, total)`: packed bytes while downloading, then unpacked bytes.
    pub on_progress: Option<&'a mut (dyn FnMut(LargePhase, u64, u64) + Send)>,
    /// Check the unpacked data against the archive's CRC-32 (for a file nothing else verifies).
    pub verify_crc: bool,
}

/// One large entry, in two steps a failed download can continue from: its packed bytes into
/// `packed_file` (a Range request from where that file ends), then unpacked into `file`. The CRC is
/// not checked here: the caller verifies the result its own way (the card's SHA-256).
/// `on_progress` counts packed bytes while downloading, then unpacked bytes (`phase`).
pub async fn extract_large_entry(zip: &RemoteZip, entry: &ZipEntry, file: &str, packed_file: &str, opts: ExtractLargeEntry<'_>) -> InstallResult<()> {
    let fetch: &dyn Fetch = opts.fetch.unwrap_or(&NodeFetch);
    let mut on_progress = opts.on_progress;
    if !readable_method(entry.method) {
        return Err(unreadable(entry));
    }
    fsx::mkdir_p(&node_path::dirname(packed_file)).await?;
    let mut have = fsx::stat(packed_file).await.map_or(0, |meta| meta.len());
    if have > entry.compressed_size {
        fsx::rm_force(packed_file).await?;
        have = 0;
    }
    if have < entry.compressed_size {
        let header_response = fetch_range(fetch, &zip.url, &format!("{}-{}", entry.offset, entry.offset + 29), opts.signal).await?;
        let header = header_response.array_buffer().await?;
        if header.len() < 30 || u32_at(&header, 0) != LOCAL_SIGNATURE {
            return Err(InstallError::new(format!("The archive is damaged at {}", entry.name)));
        }
        let data = entry.offset + 30 + u64::from(u16_at(&header, 26)) + u64::from(u16_at(&header, 28));
        let response = fetch_range(fetch, &zip.url, &format!("{}-{}", data + have, data + entry.compressed_size - 1), opts.signal).await?;
        let Some(body) = response.body else {
            return Err(InstallError::new(format!("Could not read {}: empty answer", zip.url)));
        };
        // What arrived stays for the next attempt.
        let mut out = std::fs::OpenOptions::new().append(true).create(true).open(packed_file).map_err(|err| InstallError::io(&err, "open", packed_file))?;
        let mut reader = ByteReader::new(body);
        let mut left = entry.compressed_size - have;
        while left > 0 {
            let piece = reader.piece(left).await?;
            left -= piece.len() as u64;
            have += piece.len() as u64;
            if let Some(report) = on_progress.as_mut() {
                report(LargePhase::Download, have, entry.compressed_size);
            }
            out.write_all(piece).map_err(|err| write_error(&err))?;
        }
    }
    throw_if_aborted(opts.signal)?;
    fsx::mkdir_p(&node_path::dirname(file)).await?;
    let partial = format!("{file}.part");
    let unpack = async {
        let mut source = std::fs::File::open(packed_file).map_err(|err| InstallError::io(&err, "open", packed_file))?;
        let mut out = std::fs::File::create(&partial).map_err(|err| InstallError::io(&err, "open", &partial))?;
        let mut written = 0u64;
        let mut crc = crc32fast::Hasher::new();
        let mut unpacker = Unpacker::new(entry.method);
        let mut buffer = vec![0u8; READ_STREAM_BYTES];
        loop {
            if opts.signal.is_some_and(AbortSignal::aborted) {
                return Err(InstallError::new("Cancelled"));
            }
            let n = source.read(&mut buffer).map_err(|err| InstallError::io_call(&err, "read"))?;
            if n == 0 {
                break;
            }
            unpacker.write(&buffer[..n], &mut |piece| {
                written += piece.len() as u64;
                if opts.verify_crc {
                    crc.update(piece);
                }
                if let Some(report) = on_progress.as_mut() {
                    report(LargePhase::Unpack, written, entry.size);
                }
                out.write_all(piece).map_err(|err| write_error(&err))
            })?;
            // (the unpacking of a 2 GB card: the other tasks of this thread get their turn)
            tokio::task::yield_now().await;
        }
        unpacker.end()?;
        drop(out);
        drop(source);
        throw_if_aborted(opts.signal)?;
        if written != entry.size || (opts.verify_crc && crc.finalize() != entry.crc32) {
            return Err(InstallError::new(format!("{} did not arrive whole", entry.name)));
        }
        fsx::rename(&partial, file).await?;
        fsx::rm_force(packed_file).await?;
        Ok(())
    };
    match unpack.await {
        Ok(()) => Ok(()),
        Err(err) => {
            let _ = fsx::rm_force(&partial).await;
            // Packed bytes that do not unpack are not worth continuing from.
            if !opts.signal.is_some_and(AbortSignal::aborted) {
                let _ = fsx::rm_force(packed_file).await;
            }
            Err(err)
        }
    }
}
