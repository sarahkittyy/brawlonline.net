//! Content codings of an answer, unpacked piece by piece as the original unpacks them.
//!
//! undici: `gzip`/`x-gzip` with zlib's gunzip, `deflate` with inflate or raw inflate by the first byte, `br`,
//! each with `Z_SYNC_FLUSH` as its finishing flush (a stream cut short ends without an error); a coding it
//! does not know anywhere in the list leaves the body as it came. Chromium: the same plus `zstd`; a damaged
//! stream is `net::ERR_CONTENT_DECODING_FAILED`.

use flate2::{Decompress, FlushDecompress, Status};

/// Why a body could not be unpacked: zlib's text and code (`incorrect header check`, `Z_DATA_ERROR`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    pub message: String,
    pub code: &'static str,
}

enum One {
    /// zlib inflate; `sniff` while the first byte decides between zlib and raw deflate.
    Inflate { z: Decompress, sniff: bool, done: bool },
    Brotli(Box<BrotliState>),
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
                "br" => out.push(One::Brotli(Box::new(brotli_state()))),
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

/// brotli's decoder errors and Node's codes for them: `ERR_` and the name BrotliDecoderErrorString gives, the
/// error's name without its `_ERROR_FORMAT_`, `_ERROR_ALLOC_` or `_ERROR_` group (node_stacks.json: "damaged
/// br" is ERR_PADDING_2, "br with a damaged middle" ERR_CL_SPACE).
const BROTLI_CODES: [(&str, &str); 26] = [
    ("BROTLI_DECODER_ERROR_FORMAT_EXUBERANT_NIBBLE", "ERR_EXUBERANT_NIBBLE"),
    ("BROTLI_DECODER_ERROR_FORMAT_RESERVED", "ERR_RESERVED"),
    ("BROTLI_DECODER_ERROR_FORMAT_EXUBERANT_META_NIBBLE", "ERR_EXUBERANT_META_NIBBLE"),
    ("BROTLI_DECODER_ERROR_FORMAT_SIMPLE_HUFFMAN_ALPHABET", "ERR_SIMPLE_HUFFMAN_ALPHABET"),
    ("BROTLI_DECODER_ERROR_FORMAT_SIMPLE_HUFFMAN_SAME", "ERR_SIMPLE_HUFFMAN_SAME"),
    ("BROTLI_DECODER_ERROR_FORMAT_CL_SPACE", "ERR_CL_SPACE"),
    ("BROTLI_DECODER_ERROR_FORMAT_HUFFMAN_SPACE", "ERR_HUFFMAN_SPACE"),
    ("BROTLI_DECODER_ERROR_FORMAT_CONTEXT_MAP_REPEAT", "ERR_CONTEXT_MAP_REPEAT"),
    ("BROTLI_DECODER_ERROR_FORMAT_BLOCK_LENGTH_1", "ERR_BLOCK_LENGTH_1"),
    ("BROTLI_DECODER_ERROR_FORMAT_BLOCK_LENGTH_2", "ERR_BLOCK_LENGTH_2"),
    ("BROTLI_DECODER_ERROR_FORMAT_TRANSFORM", "ERR_TRANSFORM"),
    ("BROTLI_DECODER_ERROR_FORMAT_DICTIONARY", "ERR_DICTIONARY"),
    ("BROTLI_DECODER_ERROR_FORMAT_WINDOW_BITS", "ERR_WINDOW_BITS"),
    ("BROTLI_DECODER_ERROR_FORMAT_PADDING_1", "ERR_PADDING_1"),
    ("BROTLI_DECODER_ERROR_FORMAT_PADDING_2", "ERR_PADDING_2"),
    ("BROTLI_DECODER_ERROR_FORMAT_DISTANCE", "ERR_DISTANCE"),
    ("BROTLI_DECODER_ERROR_COMPOUND_DICTIONARY", "ERR_COMPOUND_DICTIONARY"),
    ("BROTLI_DECODER_ERROR_DICTIONARY_NOT_SET", "ERR_DICTIONARY_NOT_SET"),
    ("BROTLI_DECODER_ERROR_INVALID_ARGUMENTS", "ERR_INVALID_ARGUMENTS"),
    ("BROTLI_DECODER_ERROR_ALLOC_CONTEXT_MODES", "ERR_CONTEXT_MODES"),
    ("BROTLI_DECODER_ERROR_ALLOC_TREE_GROUPS", "ERR_TREE_GROUPS"),
    ("BROTLI_DECODER_ERROR_ALLOC_CONTEXT_MAP", "ERR_CONTEXT_MAP"),
    ("BROTLI_DECODER_ERROR_ALLOC_RING_BUFFER_1", "ERR_RING_BUFFER_1"),
    ("BROTLI_DECODER_ERROR_ALLOC_RING_BUFFER_2", "ERR_RING_BUFFER_2"),
    ("BROTLI_DECODER_ERROR_ALLOC_BLOCK_TYPE_TREES", "ERR_BLOCK_TYPE_TREES"),
    ("BROTLI_DECODER_ERROR_UNREACHABLE", "ERR_UNREACHABLE"),
];

type BrotliState = brotli_decompressor::BrotliState<brotli_decompressor::StandardAlloc, brotli_decompressor::StandardAlloc, brotli_decompressor::StandardAlloc>;

fn brotli_state() -> BrotliState {
    use brotli_decompressor::StandardAlloc;
    BrotliState::new(StandardAlloc::default(), StandardAlloc::default(), StandardAlloc::default())
}

/// Unpacks `input` with Node's brotli rules: a damaged stream is `Decompression failed` with the decoder's
/// error as the code (BROTLI_CODES); bytes after the end of the stream are dropped.
fn brotli_push(state: &mut BrotliState, input: &[u8]) -> Result<Vec<u8>, DecodeError> {
    use brotli_decompressor::{BrotliDecompressStream, BrotliResult};
    let mut out = Vec::new();
    let mut buffer = vec![0u8; 16384];
    let mut available_in = input.len();
    let mut input_offset = 0;
    loop {
        let mut available_out = buffer.len();
        let mut output_offset = 0;
        let mut total_out = 0;
        let result = BrotliDecompressStream(&mut available_in, &mut input_offset, input, &mut available_out, &mut output_offset, &mut buffer, &mut total_out, state);
        out.extend_from_slice(&buffer[..output_offset]);
        match result {
            BrotliResult::NeedsMoreOutput => continue,
            BrotliResult::ResultSuccess | BrotliResult::NeedsMoreInput => return Ok(out),
            BrotliResult::ResultFailure => {
                let name = format!("{:?}", state.error_code);
                let code = BROTLI_CODES.iter().find(|(n, _)| *n == name).map_or("ERR_UNREACHABLE", |(_, code)| code);
                return Err(DecodeError { message: "Decompression failed".to_owned(), code });
            }
        }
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
            One::Brotli(state) => brotli_push(state, input),
            One::Zstd(all) => {
                all.extend_from_slice(input);
                Ok(Vec::new())
            }
        }
    }

    fn finish(&mut self) -> Result<Vec<u8>, DecodeError> {
        match self {
            One::Inflate { .. } => Ok(Vec::new()),
            // (a stream cut short ends here without an error, as Node's flush ends it)
            One::Brotli(_) => Ok(Vec::new()),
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
