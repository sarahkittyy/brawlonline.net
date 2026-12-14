//! launcher/src/dolphin/mp4_concat.ts
//!
//! Joins MP4 files into one, without re-encoding (docs/design/highlights.md §4): a combo movie whose
//! replays were recorded on different Project+ releases is rendered in pieces (a Dolphin plays one
//! release's card) and joined here, so the player only ever gets one movie.
//!
//! For the files our render Dolphins write (ClipRecorder.h: one H.264 track and one AAC track, the
//! same encoder for every piece): each track's samples are the pieces' samples one after another,
//! copied byte for byte into one `mdat` after a rebuilt `moov` (one sample per chunk, 64-bit
//! offsets, the two tracks interleaved by time). The first piece's edit list stays for the whole
//! file; a later piece's video is shifted onto the first piece's start (its composition offsets),
//! and a later piece's audio drops the encoder's leading priming samples its own edit list skipped,
//! so the tracks don't drift apart at the joins. A piece whose sample description differs (another
//! encoder) adds an entry of its own to `stsd`.
//!
//! The TypeScript's numbers are JavaScript's (doubles), and so are the ones here that it computes
//! with: a file whose index is damaged gives the same error text, or the same bytes, as there.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{DolphinError, DolphinResult};
use crate::js::{math_round, number_to_string, JsNumber};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};

#[derive(Debug, Clone)]
struct BoxAt {
    /// The four bytes of its type.
    kind: [u8; 4],
    start: usize,
    header: usize,
    size: usize,
}

/// One sample: where its bytes are, how long it lasts, its composition offset and description.
#[derive(Debug, Clone)]
struct Sample {
    file: usize,
    offset: f64,
    size: u32,
    delta: f64,
    cto: f64,
    sync: bool,
    sdi: u32,
}

/// An edit of a track's edit list (segment duration in the movie's timescale, media time; -1 empty).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Edit {
    duration: f64,
    media_time: f64,
}

#[derive(Debug, Clone)]
struct Track {
    handler: String,
    timescale: u32,
    /// The track's boxes to copy (tkhd, mdhd, hdlr, vmhd/smhd, dinf) as they are.
    tkhd: Vec<u8>,
    mdhd: Vec<u8>,
    hdlr: Vec<u8>,
    mhd: Option<Vec<u8>>,
    dinf: Option<Vec<u8>>,
    /// stsd's sample entries, each as bytes.
    entries: Vec<Vec<u8>>,
    edits: Vec<Edit>,
    samples: Vec<Sample>,
}

struct Movie {
    ftyp: Option<Vec<u8>>,
    timescale: u32,
    mvhd: Vec<u8>,
    tracks: Vec<Track>,
}

// Node's errors (lib/internal/errors.js, lib/internal/buffer.js): a damaged file's reads and
// writes throw them, and their text is what the caller logs.

/// `addNumericalSeparator`.
fn add_numerical_separator(val: &str) -> String {
    let chars: Vec<char> = val.chars().collect();
    let start = usize::from(chars.first() == Some(&'-'));
    let mut res = String::new();
    let mut i = chars.len();
    while i >= start + 4 {
        res = format!("_{}{res}", chars[i - 3..i].iter().collect::<String>());
        i -= 3;
    }
    format!("{}{res}", chars[..i].iter().collect::<String>())
}

/// ERR_OUT_OF_RANGE's "Received" for a number.
fn received_number(x: f64) -> String {
    let text = number_to_string(x);
    if x.is_finite() && x.trunc() == x && x.abs() > 4_294_967_296.0 {
        add_numerical_separator(&text)
    } else {
        text
    }
}

/// ERR_OUT_OF_RANGE's "Received" for a BigInt made of a whole double.
fn received_bigint(x: f64) -> String {
    let text = format!("{x:.0}");
    if x.abs() > 4_294_967_296.0 {
        format!("{}n", add_numerical_separator(&text))
    } else {
        format!("{text}n")
    }
}

fn out_of_range(name: &str, range: &str, received: &str) -> DolphinError {
    DolphinError {
        message: format!("The value of \"{name}\" is out of range. It must be {range}. Received {received}"),
        code: Some("ERR_OUT_OF_RANGE"),
        name: Some("RangeError"),
    }
}

/// `boundsError(offset, length - width)`: a read or write of `width` bytes past a buffer's end.
fn bounds_error(len: usize, offset: u64, width: u64) -> DolphinError {
    if (len as u64) < width {
        return DolphinError { message: "Attempt to access memory outside buffer bounds".into(), code: Some("ERR_BUFFER_OUT_OF_BOUNDS"), name: Some("RangeError") };
    }
    out_of_range("offset", &format!(">= 0 and <= {}", len as u64 - width), &received_number(offset as f64))
}

/// `BigInt(x)`'s RangeError for a number that is not whole.
fn not_a_bigint(x: f64) -> DolphinError {
    DolphinError::named("RangeError", format!("The number {} cannot be converted to a BigInt because it is not an integer", number_to_string(x)))
}

fn type_error_undefined(property: &str) -> DolphinError {
    DolphinError::named("TypeError", format!("Cannot read properties of undefined (reading '{property}')"))
}

/// How many numbers one of the joiner's lists holds before V8 refuses the next ("Invalid array
/// length"): a damaged table's count of billions ends there. (V8's limit for a list of small
/// whole numbers, as a sound file's are; see PORT_NOTES.md.)
const MAX_LISTED: u64 = 112_813_858;

/// The original passes a list as a call's arguments (`out.samples.push(...samples)`,
/// `be32(...sizes)`, `fullBox(..., ...runs)`), which V8 refuses past what its stack holds:
/// "RangeError: Maximum call stack size exceeded". Measured with the launcher's Electron (30, as
/// Node): a piece's samples pass `push` up to 125,599 (125,599 to 125,610 over five runs, two
/// callbacks deep as concatMp4 calls it); a joined track's list passes `be32` up to 124,850 to
/// 124,882 (`be32` calls `writeUInt32BE` for each, a frame deeper): 124,875 to 124,882 in a fresh
/// process, after 0 to 2000 joins; 124,850 passed and 124,860 failed in the golden script, after
/// its 2,000 joins of small pieces. The limit is V8's stack (its frames' sizes change as it
/// optimizes), so the port takes the lowest seen: at most a track between 124,851 and 124,882
/// samples is joined here where the original might fail.
const PUSH_ARGUMENTS: usize = 125_599;
const BE32_ARGUMENTS: usize = 124_850;

fn stack_exceeded() -> DolphinError {
    DolphinError::named("RangeError", "Maximum call stack size exceeded")
}

fn invalid_array_length() -> DolphinError {
    DolphinError::named("RangeError", "Invalid array length")
}

/// `for (let k = 0; k < c; k++) list.push(value)`.
fn push_times<T: Copy>(list: &mut Vec<T>, c: u32, value: T) -> DolphinResult<()> {
    if list.len() as u64 + c as u64 > MAX_LISTED {
        return Err(invalid_array_length());
    }
    list.resize(list.len() + c as usize, value);
    Ok(())
}

fn slice_at(buf: &[u8], o: u64, width: u64) -> DolphinResult<&[u8]> {
    usize::try_from(o)
        .ok()
        .and_then(|at| buf.get(at..at.checked_add(width as usize)?))
        .ok_or_else(|| bounds_error(buf.len(), o, width))
}

/// `buf.readUInt32BE(o)`.
fn u32_at(buf: &[u8], o: u64) -> DolphinResult<u32> {
    slice_at(buf, o, 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// `buf.readInt32BE(o)`.
fn i32_at(buf: &[u8], o: u64) -> DolphinResult<i32> {
    u32_at(buf, o).map(|x| x as i32)
}

/// `buf.readBigUInt64BE(o)`.
fn raw_u64_at(buf: &[u8], o: u64) -> DolphinResult<u64> {
    slice_at(buf, o, 8).map(|b| u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
}

/// `Number(buf.readBigUInt64BE(o))`.
fn u64_at(buf: &[u8], o: u64) -> DolphinResult<f64> {
    raw_u64_at(buf, o).map(|x| x as f64)
}

/// `Number(buf.readBigInt64BE(o))`.
fn i64_at(buf: &[u8], o: u64) -> DolphinResult<f64> {
    raw_u64_at(buf, o).map(|x| x as i64 as f64)
}

/// `buf[o] === 1`.
fn byte_is_one(buf: &[u8], o: usize) -> bool {
    buf.get(o) == Some(&1)
}

/// `buf.toString("latin1", from, to)`.
fn latin1(buf: &[u8], from: usize, to: usize) -> String {
    let to = to.min(buf.len());
    let from = from.min(to);
    buf[from..to].iter().map(|&b| b as char).collect()
}

fn bad_box(kind: &[u8; 4], pos: usize) -> DolphinError {
    DolphinError::new(format!("bad MP4 box {} at {pos}", latin1(kind, 0, 4)))
}

fn children(buf: &[u8], from: usize, to: usize) -> DolphinResult<Vec<BoxAt>> {
    let mut boxes = Vec::new();
    let mut pos = from;
    while pos + 8 <= to {
        let mut size = u32_at(buf, pos as u64)? as u64;
        let b = slice_at(buf, pos as u64 + 4, 4)?;
        let kind = [b[0], b[1], b[2], b[3]];
        let mut header = 8;
        if size == 1 {
            size = raw_u64_at(buf, pos as u64 + 8)?;
            header = 16;
        } else if size == 0 {
            size = (to - pos) as u64;
        }
        if size < header || (pos as u64).checked_add(size).map_or(true, |end| end > to as u64) {
            return Err(bad_box(&kind, pos));
        }
        boxes.push(BoxAt { kind, start: pos, header: header as usize, size: size as usize });
        pos += size as usize;
    }
    Ok(boxes)
}

fn find<'a>(boxes: &'a [BoxAt], kind: &[u8; 4]) -> Option<&'a BoxAt> {
    boxes.iter().find(|b| &b.kind == kind)
}

fn inside(buf: &[u8], b: &BoxAt) -> DolphinResult<Vec<BoxAt>> {
    children(buf, b.start + b.header, b.start + b.size)
}

fn bytes(buf: &[u8], b: &BoxAt) -> Vec<u8> {
    buf[b.start..b.start + b.size].to_vec()
}

fn payload(b: &BoxAt) -> u64 {
    (b.start + b.header) as u64
}

fn need<T>(x: Option<T>, what: &str) -> DolphinResult<T> {
    x.ok_or_else(|| DolphinError::new(format!("MP4 without {what}")))
}

/// `fh.read(buf, 0, buf.length, pos)`: what is there of it, at most the buffer.
fn read_at(file: &mut File, buf: &mut [u8], pos: u64) -> std::io::Result<usize> {
    file.seek(SeekFrom::Start(pos))?;
    let mut done = 0;
    while done < buf.len() {
        match file.read(&mut buf[done..]) {
            Ok(0) => break,
            Ok(n) => done += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(done)
}

/// The top-level boxes of a file (read in pieces: an mdat can be large).
fn top_level(file: &mut File) -> DolphinResult<Vec<BoxAt>> {
    let file_size = file.metadata()?.len();
    let mut boxes = Vec::new();
    // (One buffer for every header, as the original's: a header cut short by the file's end is
    // read with the header before it still behind it.)
    let mut head = [0u8; 16];
    let mut pos: u64 = 0;
    while pos + 8 <= file_size {
        read_at(file, &mut head, pos)?;
        let mut size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        let kind = [head[4], head[5], head[6], head[7]];
        let mut header = 8;
        if size == 1 {
            size = u64::from_be_bytes([head[8], head[9], head[10], head[11], head[12], head[13], head[14], head[15]]);
            header = 16;
        } else if size == 0 {
            size = file_size - pos;
        }
        if size < header || pos.checked_add(size).map_or(true, |end| end > file_size) {
            return Err(DolphinError::new(format!("bad MP4 box {} at {pos}", latin1(&kind, 0, 4))));
        }
        boxes.push(BoxAt { kind, start: pos as usize, header: header as usize, size: size as usize });
        pos += size;
    }
    Ok(boxes)
}

fn read_box(file: &mut File, b: &BoxAt) -> DolphinResult<Vec<u8>> {
    let mut buf = vec![0u8; b.size];
    read_at(file, &mut buf, b.start as u64)?;
    Ok(buf)
}

fn parse_track(buf: &[u8], trak: &BoxAt, file: usize) -> DolphinResult<Track> {
    let tb = inside(buf, trak)?;
    let tkhd = need(find(&tb, b"tkhd"), "tkhd")?;
    let mdia = need(find(&tb, b"mdia"), "mdia")?;
    let mb = inside(buf, mdia)?;
    let mdhd = need(find(&mb, b"mdhd"), "mdhd")?;
    let hdlr = need(find(&mb, b"hdlr"), "hdlr")?;
    let minf = need(find(&mb, b"minf"), "minf")?;
    let nb = inside(buf, minf)?;
    let stbl = need(find(&nb, b"stbl"), "stbl")?;
    let sb = inside(buf, stbl)?;

    let mdhd_at = payload(mdhd);
    let timescale = if byte_is_one(buf, mdhd_at as usize) { u32_at(buf, mdhd_at + 20)? } else { u32_at(buf, mdhd_at + 12)? };
    let handler = latin1(buf, payload(hdlr) as usize + 8, payload(hdlr) as usize + 12);

    // stsd: its sample entries.
    let stsd = need(find(&sb, b"stsd"), "stsd")?;
    let entries: Vec<Vec<u8>> = children(buf, payload(stsd) as usize + 8, stsd.start + stsd.size)?.iter().map(|b| bytes(buf, b)).collect();

    // Edit list.
    let mut edits = Vec::new();
    let elst = match find(&tb, b"edts") {
        Some(edts) => find(&inside(buf, edts)?, b"elst").cloned(),
        None => None,
    };
    if let Some(elst) = &elst {
        let at = payload(elst);
        let v1 = byte_is_one(buf, at as usize);
        let n = u32_at(buf, at + 4)?;
        let mut o = at + 8;
        for _ in 0..n {
            edits.push(if v1 {
                Edit { duration: u64_at(buf, o)?, media_time: i64_at(buf, o + 8)? }
            } else {
                Edit { duration: u32_at(buf, o)? as f64, media_time: i32_at(buf, o + 4)? as f64 }
            });
            o += if v1 { 20 } else { 12 };
        }
    }

    // Sizes.
    let stsz = need(find(&sb, b"stsz"), "stsz")?;
    let sz_at = payload(stsz);
    let fixed = u32_at(buf, sz_at + 4)?;
    let count = u32_at(buf, sz_at + 8)? as usize;
    let mut sizes: Vec<u32> = Vec::new();
    if fixed != 0 {
        // (The original lists a damaged count of billions until the launcher is out of memory:
        // here it is the error a list too long gives. See PORT_NOTES.md.)
        push_times(&mut sizes, count as u32, fixed)?;
    } else {
        for i in 0..count as u64 {
            sizes.push(u32_at(buf, sz_at + 12 + 4 * i)?);
        }
    }

    // Decode deltas.
    let mut deltas: Vec<u32> = Vec::new();
    let stts = need(find(&sb, b"stts"), "stts")?;
    {
        let at = payload(stts);
        let n = u32_at(buf, at + 4)? as u64;
        for i in 0..n {
            let c = u32_at(buf, at + 8 + 8 * i)?;
            let d = u32_at(buf, at + 12 + 8 * i)?;
            push_times(&mut deltas, c, d)?;
        }
    }

    // Composition offsets.
    let mut ctos: Vec<f64> = Vec::new();
    if let Some(ctts) = find(&sb, b"ctts") {
        let at = payload(ctts);
        let v1 = byte_is_one(buf, at as usize);
        let n = u32_at(buf, at + 4)? as u64;
        for i in 0..n {
            let c = u32_at(buf, at + 8 + 8 * i)?;
            let o = if v1 { i32_at(buf, at + 12 + 8 * i)? as f64 } else { u32_at(buf, at + 12 + 8 * i)? as f64 };
            push_times(&mut ctos, c, o)?;
        }
    }

    // Sync samples (none listed: every one is).
    let mut sync: Option<HashSet<i64>> = None;
    if let Some(stss) = find(&sb, b"stss") {
        let at = payload(stss);
        let n = u32_at(buf, at + 4)? as u64;
        let mut set = HashSet::new();
        for i in 0..n {
            set.insert(u32_at(buf, at + 8 + 4 * i)? as i64 - 1);
        }
        sync = Some(set);
    }

    // Chunk offsets and samples per chunk.
    let mut chunk_offsets: Vec<f64> = Vec::new();
    if let Some(stco) = find(&sb, b"stco") {
        let at = payload(stco);
        let n = u32_at(buf, at + 4)? as u64;
        for i in 0..n {
            chunk_offsets.push(u32_at(buf, at + 8 + 4 * i)? as f64);
        }
    } else {
        let at = payload(need(find(&sb, b"co64"), "stco")?);
        let n = u32_at(buf, at + 4)? as u64;
        for i in 0..n {
            chunk_offsets.push(u64_at(buf, at + 8 + 8 * i)?);
        }
    }
    let stsc = need(find(&sb, b"stsc"), "stsc")?;
    // (first, per, sdi)
    let mut runs: Vec<(u32, u32, u32)> = Vec::new();
    {
        let at = payload(stsc);
        let n = u32_at(buf, at + 4)? as u64;
        for i in 0..n {
            runs.push((u32_at(buf, at + 8 + 12 * i)?, u32_at(buf, at + 12 + 12 * i)?, u32_at(buf, at + 16 + 12 * i)?));
        }
    }

    let mut samples: Vec<Sample> = Vec::new();
    let mut s = 0usize;
    let mut chunk = 1usize;
    while chunk <= chunk_offsets.len() && s < count {
        let mut run = runs.first().copied();
        for r in &runs {
            if r.0 as usize <= chunk {
                run = Some(*r);
            }
        }
        let mut offset = chunk_offsets[chunk - 1];
        let (_, per, sdi) = run.ok_or_else(|| type_error_undefined("per"))?;
        let mut k = 0;
        while k < per && s < count {
            samples.push(Sample {
                file,
                offset,
                size: sizes[s],
                delta: deltas.get(s).map_or(0.0, |&d| d as f64),
                cto: ctos.get(s).copied().unwrap_or(0.0),
                sync: sync.as_ref().map_or(true, |set| set.contains(&(s as i64))),
                sdi,
            });
            offset += sizes[s] as f64;
            k += 1;
            s += 1;
        }
        chunk += 1;
    }
    if samples.len() != count {
        return Err(DolphinError::new(format!("MP4 track's chunks hold {} of its {count} samples", samples.len())));
    }

    Ok(Track {
        handler,
        timescale,
        tkhd: bytes(buf, tkhd),
        mdhd: bytes(buf, mdhd),
        hdlr: bytes(buf, hdlr),
        mhd: find(&nb, b"vmhd").or_else(|| find(&nb, b"smhd")).map(|b| bytes(buf, b)),
        dinf: find(&nb, b"dinf").map(|b| bytes(buf, b)),
        entries,
        edits,
        samples,
    })
}

fn parse_movie(file: &mut File, index: usize) -> DolphinResult<Movie> {
    let top = top_level(file)?;
    let moov_box = need(top.iter().find(|b| &b.kind == b"moov"), "moov")?;
    let moov = read_box(file, moov_box)?;
    let local = BoxAt { start: 0, ..moov_box.clone() };
    let mb = inside(&moov, &local)?;
    let mvhd = need(find(&mb, b"mvhd"), "mvhd")?;
    let at = payload(mvhd);
    let timescale = if byte_is_one(&moov, at as usize) { u32_at(&moov, at + 20)? } else { u32_at(&moov, at + 12)? };
    let ftyp = match top.iter().find(|b| &b.kind == b"ftyp") {
        Some(b) => Some(read_box(file, b)?),
        None => None,
    };
    let mut tracks = Vec::new();
    for b in mb.iter().filter(|b| &b.kind == b"trak") {
        tracks.push(parse_track(&moov, b, index)?);
    }
    Ok(Movie { ftyp, timescale, mvhd: bytes(&moov, mvhd), tracks })
}

/// `Math.max(a, b)`: NaN when either is.
fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// `Math.min(a, b)`: NaN when either is.
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// How long a track's edit list shows of it (the track's timescale), or `None` without one.
fn presented_length(t: &Track, movie_timescale: u32) -> Option<f64> {
    let mut shown = t.edits.iter().filter(|e| e.media_time >= 0.0).peekable();
    shown.peek()?;
    let sum = shown.fold(0.0, |a, e| a + e.duration);
    Some(math_round((sum * t.timescale as f64) / movie_timescale as f64))
}

/// The most common sample duration: a frame's.
fn typical_delta(samples: &[Sample]) -> f64 {
    // (A Map's keys: in the order they came, NaN one key, -0 and 0 one key.)
    let key = |x: f64| if x.is_nan() { f64::NAN.to_bits() } else if x == 0.0 { 0 } else { x.to_bits() };
    let mut index: HashMap<u64, usize> = HashMap::new();
    let mut counts: Vec<(f64, usize)> = Vec::new();
    for x in samples {
        match index.get(&key(x.delta)) {
            Some(&i) => counts[i].1 += 1,
            None => {
                index.insert(key(x.delta), counts.len());
                counts.push((x.delta, 1));
            }
        }
    }
    // The sort is stable: of the most common ones, the first seen.
    let mut best: Option<(f64, usize)> = None;
    for &(delta, count) in &counts {
        if best.map_or(true, |(_, most)| count > most) {
            best = Some((delta, count));
        }
    }
    best.map_or(1.0, |(delta, _)| delta)
}

/// Where a track's presentation starts in its media (the first edit with media).
fn media_start(t: &Track) -> f64 {
    t.edits.iter().find(|e| e.media_time >= 0.0).map_or(0.0, |e| e.media_time)
}

// Writing.

fn make_box(kind: &str, parts: &[&[u8]]) -> Vec<u8> {
    let length: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = Vec::with_capacity(8 + length);
    out.extend_from_slice(&((8 + length) as u32).to_be_bytes());
    out.extend_from_slice(kind.as_bytes());
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

fn full_box(kind: &str, version: u8, parts: &[&[u8]]) -> Vec<u8> {
    let vf = [version, 0, 0, 0];
    let mut all: Vec<&[u8]> = vec![&vf];
    all.extend_from_slice(parts);
    make_box(kind, &all)
}

/// `x >>> 0`.
fn to_uint32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    x.trunc().rem_euclid(4_294_967_296.0) as u32
}

fn be32(xs: &[f64]) -> Vec<u8> {
    xs.iter().flat_map(|&x| to_uint32(x).to_be_bytes()).collect()
}

/// `b.writeUInt32BE(value, at)`.
fn write_u32(b: &mut [u8], value: f64, at: usize) -> DolphinResult<()> {
    if value > 4_294_967_295.0 || value < 0.0 {
        return Err(out_of_range("value", ">= 0 and <= 4294967295", &received_number(value)));
    }
    let len = b.len();
    let slot = b.get_mut(at..at + 4).ok_or_else(|| bounds_error(len, at as u64, 4))?;
    slot.copy_from_slice(&to_uint32(value).to_be_bytes());
    Ok(())
}

/// `b.writeInt32BE(value, at)`.
fn write_i32(b: &mut [u8], value: f64, at: usize) -> DolphinResult<()> {
    if value > 2_147_483_647.0 || value < -2_147_483_648.0 {
        return Err(out_of_range("value", ">= -2147483648 and <= 2147483647", &received_number(value)));
    }
    let len = b.len();
    let slot = b.get_mut(at..at + 4).ok_or_else(|| bounds_error(len, at as u64, 4))?;
    slot.copy_from_slice(&to_uint32(value).to_be_bytes());
    Ok(())
}

/// `b.writeBigUInt64BE(BigInt(value), at)`.
fn write_big_u64(b: &mut [u8], value: f64, at: usize) -> DolphinResult<()> {
    if !value.is_finite() || value.trunc() != value {
        return Err(not_a_bigint(value));
    }
    if value < 0.0 || value >= 18_446_744_073_709_551_616.0 {
        return Err(out_of_range("value", ">= 0n and < 2n ** 64n", &received_bigint(value)));
    }
    let len = b.len();
    let slot = b.get_mut(at..at + 8).ok_or_else(|| bounds_error(len, at as u64, 8))?;
    slot.copy_from_slice(&(value as u64).to_be_bytes());
    Ok(())
}

/// `b.writeBigInt64BE(BigInt(value), at)`.
fn write_big_i64(b: &mut [u8], value: f64, at: usize) -> DolphinResult<()> {
    if !value.is_finite() || value.trunc() != value {
        return Err(not_a_bigint(value));
    }
    if value < -9_223_372_036_854_775_808.0 || value >= 9_223_372_036_854_775_808.0 {
        return Err(out_of_range("value", ">= -(2n ** 63n) and < 2 ** 63n", &received_bigint(value)));
    }
    let len = b.len();
    let slot = b.get_mut(at..at + 8).ok_or_else(|| bounds_error(len, at as u64, 8))?;
    slot.copy_from_slice(&(value as i64).to_be_bytes());
    Ok(())
}

/// A box with its duration field (mvhd, tkhd, mdhd) replaced.
fn with_duration(src: &[u8], duration: f64) -> DolphinResult<Vec<u8>> {
    let mut b = src.to_vec();
    let kind = latin1(&b, 4, 8);
    let v1 = byte_is_one(&b, 8);
    // After the version/flags: creation, modification, then timescale (mvhd, mdhd) or track ID and
    // a reserved word (tkhd), then the duration.
    let at = 12 + if v1 { 16 } else { 8 } + if kind == "tkhd" { 8 } else { 4 };
    if v1 {
        write_big_u64(&mut b, math_round(duration), at)?;
    } else {
        write_u32(&mut b, js_min(4_294_967_295.0, math_round(duration)), at)?;
    }
    Ok(b)
}

/// Run-length table entries (count, value) of consecutive equal values.
fn runs(values: impl Iterator<Item = f64>) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for v in values {
        match out.last_mut() {
            Some(last) if last.1 == v => last.0 += 1.0,
            _ => out.push((1.0, v)),
        }
    }
    out
}

struct OutTrack {
    track: Track,
    samples: Vec<Sample>,
    entries: Vec<Vec<u8>>,
    edits: Vec<Edit>,
    media_duration: f64,
}

fn build_stbl(t: &OutTrack, offsets: &[f64]) -> DolphinResult<Vec<u8>> {
    let s = &t.samples;
    let mut stsd_parts: Vec<&[u8]> = Vec::new();
    let entry_count = be32(&[t.entries.len() as f64]);
    stsd_parts.push(&entry_count);
    stsd_parts.extend(t.entries.iter().map(Vec::as_slice));
    let stsd = full_box("stsd", 0, &stsd_parts);
    let delta_runs = runs(s.iter().map(|x| x.delta));
    // (Each list given as a call's arguments: see BE32_ARGUMENTS. `fullBox(..., ...entries)` is
    // taken to hold as many as `be32`, unmeasured.)
    if delta_runs.len() > BE32_ARGUMENTS {
        return Err(stack_exceeded());
    }
    let mut stts_body = be32(&[delta_runs.len() as f64]);
    for &(c, d) in &delta_runs {
        stts_body.extend(be32(&[c, d]));
    }
    let stts = full_box("stts", 0, &[&stts_body]);
    let mut parts = vec![stsd, stts];
    if s.iter().any(|x| x.cto != 0.0) {
        let r = runs(s.iter().map(|x| x.cto));
        let signed = r.iter().any(|&(_, o)| o < 0.0);
        let mut body = be32(&[r.len() as f64]);
        for &(c, o) in &r {
            let mut b = [0u8; 8];
            write_u32(&mut b, c, 0)?;
            if signed {
                write_i32(&mut b, o, 4)?;
            } else {
                write_u32(&mut b, o, 4)?;
            }
            body.extend_from_slice(&b);
        }
        if r.len() > BE32_ARGUMENTS {
            return Err(stack_exceeded());
        }
        parts.push(full_box("ctts", u8::from(signed), &[&body]));
    }
    if s.iter().any(|x| !x.sync) {
        let syncs: Vec<f64> = s.iter().enumerate().filter(|(_, x)| x.sync).map(|(i, _)| (i + 1) as f64).collect();
        if syncs.len() > BE32_ARGUMENTS {
            return Err(stack_exceeded());
        }
        parts.push(full_box("stss", 0, &[&be32(&[syncs.len() as f64]), &be32(&syncs)]));
    }
    // One sample a chunk: an entry wherever the description changes.
    let mut stsc: Vec<[f64; 3]> = Vec::new();
    for (i, x) in s.iter().enumerate() {
        if i == 0 || s[i - 1].sdi != x.sdi {
            stsc.push([(i + 1) as f64, 1.0, x.sdi as f64]);
        }
    }
    if stsc.len() > BE32_ARGUMENTS {
        return Err(stack_exceeded());
    }
    let mut stsc_body = be32(&[stsc.len() as f64]);
    for e in &stsc {
        stsc_body.extend(be32(e));
    }
    parts.push(full_box("stsc", 0, &[&stsc_body]));
    let sizes: Vec<f64> = s.iter().map(|x| x.size as f64).collect();
    if sizes.len() > BE32_ARGUMENTS {
        return Err(stack_exceeded());
    }
    parts.push(full_box("stsz", 0, &[&be32(&[0.0, s.len() as f64]), &be32(&sizes)]));
    let mut co = vec![0u8; 8 * offsets.len()];
    for (i, &o) in offsets.iter().enumerate() {
        write_big_u64(&mut co, o, 8 * i)?;
    }
    parts.push(full_box("co64", 0, &[&be32(&[offsets.len() as f64]), &co]));
    let refs: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    Ok(make_box("stbl", &refs))
}

fn build_moov(movie: &Movie, tracks: &[OutTrack], offsets: &[Vec<f64>]) -> DolphinResult<Vec<u8>> {
    let to_movie = |t: &OutTrack, d: f64| (d * movie.timescale as f64) / t.track.timescale as f64;
    let mut traks: Vec<(Vec<u8>, f64)> = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        // (Video's samples already last exactly what is shown: see concat_mp4. Audio's first piece
        // starts after its priming.)
        let presentation = if t.track.handler == "soun" { t.media_duration - media_start(&t.track) } else { t.media_duration };
        let last = t.edits.len().wrapping_sub(1);
        let edits: Vec<Edit> = t
            .edits
            .iter()
            .enumerate()
            // The last edit with media covers the whole joined track.
            .map(|(k, e)| if k == last && e.media_time >= 0.0 { Edit { duration: to_movie(t, presentation), ..*e } } else { *e })
            .collect();
        let sum = edits.iter().fold(0.0, |a, e| a + e.duration);
        let total = if sum == 0.0 || sum.is_nan() { to_movie(t, t.media_duration) } else { sum };
        let elst = if edits.is_empty() {
            Vec::new()
        } else {
            let mut body = be32(&[edits.len() as f64]);
            for e in &edits {
                let mut b = [0u8; 20];
                write_big_u64(&mut b, math_round(e.duration), 0)?;
                write_big_i64(&mut b, e.media_time, 8)?;
                b[16..18].copy_from_slice(&1u16.to_be_bytes());
                body.extend_from_slice(&b);
            }
            make_box("edts", &[&full_box("elst", 1, &[&body])])
        };
        let stbl = build_stbl(t, &offsets[i])?;
        let mut minf_parts: Vec<&[u8]> = Vec::new();
        // (An empty box's bytes are still a Buffer there: only a missing one is left out.)
        if let Some(mhd) = &t.track.mhd {
            minf_parts.push(mhd);
        }
        if let Some(dinf) = &t.track.dinf {
            minf_parts.push(dinf);
        }
        minf_parts.push(&stbl);
        let minf = make_box("minf", &minf_parts);
        let mdia = make_box("mdia", &[&with_duration(&t.track.mdhd, t.media_duration)?, &t.track.hdlr, &minf]);
        traks.push((make_box("trak", &[&with_duration(&t.track.tkhd, total)?, &elst, &mdia]), total));
    }
    let duration = traks.iter().fold(f64::NEG_INFINITY, |a, t| js_max(a, t.1));
    let mvhd = with_duration(&movie.mvhd, duration)?;
    let mut parts: Vec<&[u8]> = vec![&mvhd];
    parts.extend(traks.iter().map(|t| t.0.as_slice()));
    Ok(make_box("moov", &parts))
}

struct Order {
    track: usize,
    index: usize,
    time: f64,
}

/// `order.sort((a, b) => a.time - b.time || a.track - b.track)`: a stable merge sort by the
/// original's comparison, which is no order at all once a time is NaN (see PORT_NOTES.md).
fn sort_order(order: Vec<Order>) -> Vec<Order> {
    fn after(a: &Order, b: &Order) -> bool {
        let by_time = a.time - b.time;
        let result = if by_time == 0.0 || by_time.is_nan() { a.track as f64 - b.track as f64 } else { by_time };
        result > 0.0
    }
    if order.len() < 2 {
        return order;
    }
    let mut left = order;
    let right = sort_order(left.split_off(left.len() / 2));
    let left = sort_order(left);
    let mut out = Vec::with_capacity(left.len() + right.len());
    let mut l = left.into_iter().peekable();
    let mut r = right.into_iter().peekable();
    loop {
        match (l.peek(), r.peek()) {
            (Some(a), Some(b)) => {
                if after(a, b) {
                    out.push(r.next().unwrap());
                } else {
                    out.push(l.next().unwrap());
                }
            }
            (Some(_), None) => out.push(l.next().unwrap()),
            (None, Some(_)) => out.push(r.next().unwrap()),
            (None, None) => return out,
        }
    }
}

/// A piece, open for reading its samples.
struct Handle {
    file: File,
    /// Where a read without a position goes on (Node reads there when the position is not a
    /// safe integer: a chunk offset past 2^53).
    cursor: u64,
}

#[cfg(unix)]
fn read_at_position(file: &File, buf: &mut [u8], pos: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, pos)
}

#[cfg(windows)]
fn read_at_position(file: &File, buf: &mut [u8], pos: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, pos)
}

/// `handles[s.file].read(b, 0, s.size, s.offset)`'s bytes: fewer than `size` at the file's end.
fn read_sample(handle: &mut Handle, size: u32, offset: f64) -> DolphinResult<Vec<u8>> {
    if size == 0 {
        return Ok(Vec::new());
    }
    let safe = offset.is_finite() && offset.trunc() == offset && offset.abs() <= 9_007_199_254_740_991.0;
    let at = if safe { offset as u64 } else { handle.cursor };
    // A read at a position, as libuv's (pread; ReadFile at an offset on Windows): a position past
    // the end gives nothing. (A seek there fails on Linux with EINVAL beyond the file system's
    // largest file, where pread answers 0 bytes.)
    let mut data = vec![0u8; size as usize];
    let mut done = 0;
    while done < data.len() {
        match read_at_position(&handle.file, &mut data[done..], at + done as u64) {
            Ok(0) => break,
            Ok(n) => done += n,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err.into()),
        }
    }
    data.truncate(done);
    if !safe {
        handle.cursor += data.len() as u64;
    }
    Ok(data)
}

fn concat_mp4_blocking(parts: &[String], output: &str) -> DolphinResult<()> {
    let mut handles = Vec::new();
    for p in parts {
        handles.push(Handle { file: File::open(p).map_err(|e| DolphinError::fs(&e, "open", p))?, cursor: 0 });
    }
    let mut movies = Vec::new();
    for (i, handle) in handles.iter_mut().enumerate() {
        movies.push(parse_movie(&mut handle.file, i)?);
    }
    let first = movies.first().ok_or_else(|| type_error_undefined("tracks"))?;
    let mut tracks: Vec<OutTrack> = first
        .tracks
        .iter()
        .map(|t| OutTrack { track: t.clone(), samples: Vec::new(), entries: t.entries.clone(), edits: t.edits.clone(), media_duration: 0.0 })
        .collect();
    // Each video track's first frame shown in the first piece (its own decode time).
    let mut video_start: HashMap<usize, f64> = HashMap::new();
    for (p, movie) in movies.iter().enumerate() {
        if movie.tracks.len() != tracks.len() {
            return Err(DolphinError::new(format!("{} has {} tracks, the first piece {}", parts[p], movie.tracks.len(), tracks.len())));
        }
        for (i, t) in movie.tracks.iter().enumerate() {
            let out = &mut tracks[i];
            if t.handler != out.track.handler || t.timescale != out.track.timescale {
                return Err(DolphinError::new(format!("{}'s {} track doesn't match the first piece's", parts[p], t.handler)));
            }
            // Its sample descriptions, as entries of the joined track's stsd.
            let sdi_map: Vec<u32> = t
                .entries
                .iter()
                .map(|entry| match out.entries.iter().position(|e| e == entry) {
                    Some(k) => k as u32 + 1,
                    None => {
                        out.entries.push(entry.clone());
                        out.entries.len() as u32
                    }
                })
                .collect();
            let mut samples: Vec<Sample> = t
                .samples
                .iter()
                .map(|s| Sample { sdi: (s.sdi as usize).checked_sub(1).and_then(|k| sdi_map.get(k).copied()).unwrap_or(1), ..s.clone() })
                .collect();
            if t.handler == "soun" && !samples.is_empty() {
                // The encoder's priming (before) and padding (after) that the piece's edit list hides:
                // a later piece's priming is dropped (whole samples), and every piece ends where its
                // edit list does (the last sample shortened), so audio doesn't drift at the joins.
                let start = media_start(t);
                let mut head = 0.0;
                if p > 0 {
                    let mut dropped = 0;
                    while samples.len() - dropped > 1 && head + samples[dropped].delta <= start {
                        head += samples[dropped].delta;
                        dropped += 1;
                    }
                    samples.drain(..dropped);
                }
                if let Some(shown) = presented_length(t, movie.timescale) {
                    let target = (if p == 0 { start } else { start - head }) + shown;
                    let mut total = samples.iter().fold(0.0, |a, x| a + x.delta);
                    while samples.len() > 1 && total - samples[samples.len() - 1].delta >= target {
                        total -= samples[samples.len() - 1].delta;
                        samples.pop();
                    }
                    let last = samples.last_mut().expect("a sample");
                    last.delta = js_max(1.0, last.delta - (total - target));
                }
            }
            if t.handler != "soun" && !samples.is_empty() {
                // Video (B-frames: shown in another order than decoded): the piece lasts from its first
                // frame shown to its last one's end, whatever its last decode duration says (FFmpeg's
                // and Apple's end short of it), and a later piece is shown from where the first
                // piece's first frame is (the joined track's edit list keeps the first piece's start).
                let mut dts = 0.0;
                let mut first_shown = f64::INFINITY;
                let mut last_shown = f64::NEG_INFINITY;
                for x in &samples {
                    first_shown = js_min(first_shown, dts + x.cto);
                    last_shown = js_max(last_shown, dts + x.cto);
                    dts += x.delta;
                }
                let frame = typical_delta(&samples);
                let length = last_shown + frame - first_shown;
                let last = samples.last_mut().expect("a sample");
                let others = dts - last.delta;
                last.delta = js_max(1.0, length - others);
                if p == 0 {
                    video_start.insert(i, first_shown);
                } else {
                    let shift = video_start.get(&i).copied().unwrap_or(first_shown) - first_shown;
                    for x in &mut samples {
                        x.cto += shift;
                    }
                }
            }
            // `out.samples.push(...samples)`: see PUSH_ARGUMENTS.
            if samples.len() > PUSH_ARGUMENTS {
                return Err(stack_exceeded());
            }
            out.media_duration += samples.iter().fold(0.0, |a, s| a + s.delta);
            out.samples.extend(samples);
        }
    }

    // The mdat's order: both tracks by decode time.
    let mut order: Vec<Order> = Vec::new();
    for (ti, t) in tracks.iter().enumerate() {
        let mut time = 0.0;
        for (index, s) in t.samples.iter().enumerate() {
            order.push(Order { track: ti, index, time: time / t.track.timescale as f64 });
            time += s.delta;
        }
    }
    let order = sort_order(order);

    let ftyp = match &first.ftyp {
        Some(ftyp) => ftyp.clone(),
        None => make_box("ftyp", &[b"isom", &be32(&[512.0]), b"isomiso2avc1mp41"]),
    };
    let placeholder: Vec<Vec<f64>> = tracks.iter().map(|t| vec![0.0; t.samples.len()]).collect();
    let moov_size = build_moov(first, &tracks, &placeholder)?.len();
    let data_size = order.iter().fold(0.0, |a, o| a + tracks[o.track].samples[o.index].size as f64);
    let mut mdat_header = [0u8; 16];
    mdat_header[..4].copy_from_slice(&1u32.to_be_bytes());
    mdat_header[4..8].copy_from_slice(b"mdat");
    write_big_u64(&mut mdat_header, 16.0 + data_size, 8)?;
    let mut at = (ftyp.len() + moov_size + 16) as f64;
    let mut offsets = placeholder;
    for o in &order {
        offsets[o.track][o.index] = at;
        at += tracks[o.track].samples[o.index].size as f64;
    }
    let moov = build_moov(first, &tracks, &offsets)?;
    if moov.len() != moov_size {
        return Err(DolphinError::new("MP4 index changed size"));
    }

    let mut out = BufWriter::new(File::create(output).map_err(|e| DolphinError::fs(&e, "open", output))?);
    let copied = (|| -> DolphinResult<()> {
        out.write_all(&ftyp)?;
        out.write_all(&moov)?;
        out.write_all(&mdat_header)?;
        for o in &order {
            let s = &tracks[o.track].samples[o.index];
            let data = read_sample(&mut handles[s.file], s.size, s.offset)?;
            if data.len() != s.size as usize {
                return Err(DolphinError::new(format!("{} ends inside a sample", parts[s.file])));
            }
            out.write_all(&data)?;
        }
        Ok(())
    })();
    // (What was written before a failure stays in the file, as there.)
    let flushed = out.flush();
    copied?;
    flushed?;
    Ok(())
}

/// Writes `parts` (MP4 files of the same tracks, in order) to `output` as one MP4. Fails when the
/// pieces don't have the same tracks.
pub async fn concat_mp4(parts: &[String], output: &str) -> DolphinResult<()> {
    let parts = parts.to_vec();
    let output = output.to_string();
    match tokio::task::spawn_blocking(move || concat_mp4_blocking(&parts, &output)).await {
        Ok(result) => result,
        Err(err) => std::panic::resume_unwind(err.into_panic()),
    }
}

/// An edit of a track's edit list (segment duration in the movie's timescale, media time; -1 empty).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mp4Edit {
    pub duration: JsNumber,
    pub media_time: JsNumber,
}

/// A track of a file, as the joiner reads it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mp4TrackDescription {
    pub handler: String,
    pub timescale: u32,
    pub samples: usize,
    pub duration: JsNumber,
    pub ctos: Vec<i64>,
    pub edits: Vec<Mp4Edit>,
}

fn describe_mp4_blocking(file: &str) -> DolphinResult<Vec<Mp4TrackDescription>> {
    let mut fh = File::open(file)?;
    let movie = parse_movie(&mut fh, 0)?;
    Ok(movie
        .tracks
        .iter()
        .map(|t| Mp4TrackDescription {
            handler: t.handler.clone(),
            timescale: t.timescale,
            samples: t.samples.len(),
            duration: JsNumber(t.samples.iter().fold(0.0, |a, s| a + s.delta)),
            ctos: t.samples.iter().map(|s| s.cto as i64).collect(),
            edits: t.edits.iter().map(|e| Mp4Edit { duration: JsNumber(e.duration), media_time: JsNumber(e.media_time) }).collect(),
        })
        .collect())
}

/// A file's tracks, as the joiner reads them (tests, diagnostics).
pub async fn describe_mp4(file: &str) -> DolphinResult<Vec<Mp4TrackDescription>> {
    let file = file.to_string();
    match tokio::task::spawn_blocking(move || describe_mp4_blocking(&file)).await {
        Ok(result) => result,
        Err(err) => std::panic::resume_unwind(err.into_panic()),
    }
}
