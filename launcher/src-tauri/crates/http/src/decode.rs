//! Content codings of an answer, unpacked piece by piece as the original unpacks them.
//!
//! undici: `gzip`/`x-gzip` with zlib's gunzip, `deflate` with inflate or raw inflate by the first byte, `br`,
//! each with `Z_SYNC_FLUSH` as its finishing flush (a stream cut short ends without an error); a coding it
//! does not know anywhere in the list leaves the body as it came. Chromium: the same plus `zstd`; a damaged
//! stream is `net::ERR_CONTENT_DECODING_FAILED`.

use flate2::{Decompress, FlushDecompress, Status};
use std::io::Write;

/// Why a body could not be unpacked: zlib's text and code (`incorrect header check`, `Z_DATA_ERROR`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    pub message: String,
    pub code: &'static str,
}

enum One {
    /// zlib inflate; `sniff` while the first byte decides between zlib and raw deflate.
    Inflate { z: Decompress, sniff: bool, done: bool },
    Brotli(Box<brotli_decompressor::DecompressorWriter<Vec<u8>>>),
    /// zstd is unpacked whole at the end.
    Zstd(Vec<u8>),
}

/// The decoders of a body, in the order the bytes pass them.
pub struct Decoders(Vec<One>);

/// Which codings a stack unpacks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Codings {
    Undici,
    Chromium,
}

impl Decoders {
    /// The decoders for a `content-encoding` value; None when the body is to be left as it came.
    pub fn for_encoding(value: &str, codings: Codings) -> Option<Decoders> {
        let mut out = Vec::new();
        let list: Vec<String> = value.to_ascii_lowercase().split(',').map(|c| c.trim().to_owned()).collect();
        for coding in list.iter().rev() {
            match coding.as_str() {
                "gzip" | "x-gzip" => out.push(One::Inflate { z: Decompress::new_gzip(15), sniff: false, done: false }),
                "deflate" => out.push(One::Inflate { z: Decompress::new(true), sniff: true, done: false }),
                "br" => out.push(One::Brotli(Box::new(brotli_decompressor::DecompressorWriter::new(Vec::new(), 4096)))),
                "zstd" if codings == Codings::Chromium => out.push(One::Zstd(Vec::new())),
                // Chromium skips an empty coding and leaves the rest when it meets one it does not know.
                "" if codings == Codings::Chromium => {}
                _ => return None,
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(Decoders(out))
        }
    }

    pub fn push(&mut self, input: &[u8]) -> Result<Vec<u8>, DecodeError> {
        let mut data = input.to_vec();
        for one in &mut self.0 {
            data = one.push(&data)?;
        }
        Ok(data)
    }

    pub fn finish(&mut self) -> Result<Vec<u8>, DecodeError> {
        let mut data = Vec::new();
        for one in &mut self.0 {
            let mut out = if data.is_empty() { Vec::new() } else { one.push(&data)? };
            out.extend(one.finish()?);
            data = out;
        }
        Ok(data)
    }
}

fn zlib_error(err: &flate2::DecompressError) -> DecodeError {
    DecodeError { message: err.message().unwrap_or("invalid stored block lengths").to_owned(), code: "Z_DATA_ERROR" }
}

impl One {
    fn push(&mut self, input: &[u8]) -> Result<Vec<u8>, DecodeError> {
        match self {
            One::Inflate { z, sniff, done } => {
                if *sniff && !input.is_empty() {
                    // undici: zlib when the low nibble of the first byte is 8 (deflate), else raw deflate.
                    if input[0] & 0x0f != 0x08 {
                        *z = Decompress::new(false);
                    }
                    *sniff = false;
                }
                let mut out = Vec::with_capacity(input.len() * 4 + 64);
                let mut at = 0;
                while at < input.len() && !*done {
                    let before_in = z.total_in();
                    out.reserve(32 * 1024);
                    let status = z.decompress_vec(&input[at..], &mut out, FlushDecompress::Sync).map_err(|e| zlib_error(&e))?;
                    at += (z.total_in() - before_in) as usize;
                    match status {
                        Status::StreamEnd => *done = true,
                        Status::BufError if out.capacity() > out.len() => break,
                        _ => {}
                    }
                }
                // (bytes after the end of the stream are dropped, as zlib's stream ends there)
                Ok(out)
            }
            One::Brotli(writer) => {
                writer.write_all(input).map_err(|_| DecodeError { message: "Decompression failed".to_owned(), code: "ERR__ERROR_FORMAT_PADDING_1" })?;
                Ok(std::mem::take(writer.get_mut()))
            }
            One::Zstd(all) => {
                all.extend_from_slice(input);
                Ok(Vec::new())
            }
        }
    }

    fn finish(&mut self) -> Result<Vec<u8>, DecodeError> {
        match self {
            One::Inflate { .. } => Ok(Vec::new()),
            One::Brotli(writer) => {
                let _ = writer.flush();
                Ok(std::mem::take(writer.get_mut()))
            }
            One::Zstd(all) => {
                let mut out = Vec::new();
                let mut decoder = ruzstd::decoding::StreamingDecoder::new(all.as_slice())
                    .map_err(|e| DecodeError { message: e.to_string(), code: "ZSTD" })?;
                std::io::Read::read_to_end(&mut decoder, &mut out).map_err(|e| DecodeError { message: e.to_string(), code: "ZSTD" })?;
                Ok(out)
            }
        }
    }
}
