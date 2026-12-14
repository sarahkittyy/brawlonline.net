//! Deflate64 ("enhanced deflate", zip method 9), which neither Node's zlib nor the zip tools the launcher has can
//! unpack. Some mods ship their zips packed with it (7-Zip and Windows Explorer write it for large files): REX
//! Raturdays TE's official download is one (docs/design/play-anything.md section 0.3).
//!
//! It is deflate (RFC 1951) with three changes: a 64 KiB window instead of 32 KiB, length code 285 taking 16 extra
//! bits (lengths 3..65538) instead of meaning 258, and distance codes 30 and 31 (32769..65536) in use. Written after
//! zlib's contrib/infback9 and Mark Adler's puff.c.
//!
//! The port of `launcher/src/dolphin/brawlback/inflate64.ts`. The original's decoder is a generator that stops
//! wherever its input runs out and goes on with the next piece; here it is a state machine whose states are the
//! places the generator could stop at, with the same bit buffer, the same hand-overs of unpacked bytes (one when
//! the input runs out, one each time the output buffer wraps, one at the end) and the same errors.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;

const MAX_BITS: u32 = 15;
const FAST_BITS: u32 = 10;
const WINDOW: usize = 65536;
/// What is unpacked between two hand-overs: far more than the longest match (65,538 bytes, length code 285).
const OUT_BYTES: usize = 4 * 1024 * 1024;

const LENGTH_BASE: [u32; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 3,
];
const LENGTH_EXTRA: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 16];
const DIST_BASE: [u32; 32] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577, 32769, 49153,
];
const DIST_EXTRA: [u32; 32] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13, 14, 14,
];
/// The order the code length code's lengths come in.
const CLEN_ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// `Inflate64Error`: its message is the original's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inflate64Error(pub &'static str);

impl fmt::Display for Inflate64Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Inflate64Error {}

const ENDED_EARLY: Inflate64Error = Inflate64Error("The packed data ended early.");

/// A Huffman code: `fast` decodes codes of up to FAST_BITS bits in one look-up (symbol << 4 | length; 0: a longer
/// code), `count` and `symbol` the rest bit by bit, as puff.c does.
#[derive(Clone)]
struct Huffman {
    fast: Vec<i32>,
    count: [u16; (MAX_BITS + 1) as usize],
    symbol: Vec<u16>,
}

fn build_huffman(lengths: &[u8], n: usize) -> Result<Huffman, Inflate64Error> {
    let mut count = [0u16; (MAX_BITS + 1) as usize];
    for &len in &lengths[..n] {
        count[len as usize] = count[len as usize].wrapping_add(1);
    }
    count[0] = 0;
    let mut left: i32 = 1;
    for len in 1..=MAX_BITS as usize {
        left = (left << 1) - count[len] as i32;
        if left < 0 {
            return Err(Inflate64Error("The packed data is damaged (a code is over-subscribed)."));
        }
    }
    let mut offsets = [0u16; (MAX_BITS + 2) as usize];
    for len in 1..=MAX_BITS as usize {
        offsets[len + 1] = offsets[len].wrapping_add(count[len]);
    }
    let mut symbol = vec![0u16; n];
    let mut fast = vec![0i32; 1 << FAST_BITS];
    let mut next_code = [0u32; (MAX_BITS + 1) as usize];
    let mut code: u32 = 0;
    for len in 1..=MAX_BITS as usize {
        next_code[len] = code;
        code = (code + count[len] as u32) << 1;
    }
    for s in 0..n {
        let len = lengths[s] as usize;
        if len == 0 {
            continue;
        }
        symbol[offsets[len] as usize] = s as u16;
        offsets[len] += 1;
        let c = next_code[len];
        next_code[len] += 1;
        if len as u32 <= FAST_BITS {
            // The stream holds a code's bits first bit first from the low end: the table is indexed by them reversed.
            let mut reversed = 0usize;
            for i in 0..len {
                reversed |= (((c >> i) & 1) as usize) << (len - 1 - i);
            }
            let mut i = reversed;
            while i < 1 << FAST_BITS {
                fast[i] = ((s as i32) << 4) | len as i32;
                i += 1 << len;
            }
        }
    }
    Ok(Huffman { fast, count, symbol })
}

fn fixed() -> &'static (Huffman, Huffman) {
    static FIXED: std::sync::OnceLock<(Huffman, Huffman)> = std::sync::OnceLock::new();
    FIXED.get_or_init(|| {
        let mut lengths = [0u8; 288];
        lengths[0..144].fill(8);
        lengths[144..256].fill(9);
        lengths[256..280].fill(7);
        lengths[280..288].fill(8);
        let dist = [5u8; 32];
        (build_huffman(&lengths, 288).unwrap(), build_huffman(&dist, 32).unwrap())
    })
}

/// A code of `h` read bit by bit from `bits` (at least 15 there); symbol << 4 | its length, or -1.
fn slow_decode(h: &Huffman, bits: u32) -> i32 {
    let mut code: i32 = 0;
    let mut first: i32 = 0;
    let mut index: i32 = 0;
    for len in 1..=MAX_BITS {
        code |= ((bits >> (len - 1)) & 1) as i32;
        let count = h.count[len as usize] as i32;
        if code - count < first {
            return ((h.symbol[(index + (code - first)) as usize] as i32) << 4) | len as i32;
        }
        index += count;
        first += count;
        first <<= 1;
        code <<= 1;
    }
    -1
}

/// Where the generator of the original stands when its input runs out.
enum State {
    /// The block's header: 3 bits.
    Header,
    /// Stored: LEN.
    StoredLength,
    /// Stored: NLEN.
    StoredInverse { length: u32 },
    /// Stored: LEN bytes as they are.
    StoredCopy { left: u32, length: u32 },
    /// Dynamic: HLIT, HDIST, HCLEN.
    DynamicHeader,
    /// Dynamic: the code length code's lengths.
    CodeLengthLengths { i: usize, nlen: usize, ndist: usize, ncode: usize },
    /// Dynamic: the literal/length and distance codes' lengths.
    CodeLengths { index: usize, nlen: usize, ndist: usize, clen: Box<Huffman> },
    /// The block's data: a literal/length code.
    Data,
    /// A length code's extra bits.
    LengthExtra { lcode: usize },
    /// A distance code.
    Distance { length: u32 },
    /// A distance code's extra bits.
    DistanceExtra { length: u32, dcode: usize },
    /// The generator returned.
    Done,
    /// The generator threw: the next `next()` answers `done: true`.
    Threw,
}

enum Codes {
    Fixed,
    Dynamic(Box<(Huffman, Huffman)>),
}

/// Unpacks a Deflate64 stream piece by piece.
pub struct Inflate64 {
    outputs: Vec<Vec<u8>>,
    done: bool,
    state: State,
    last: bool,
    /// Zero bytes put in past the input's end, so the last code can be looked at whole.
    padding: u32,
    bits: u32,
    bit_count: u32,
    out: Vec<u8>,
    op: usize,
    emitted: usize,
    /// Bytes unpacked so far: no match reaches further back than this.
    total: u64,
    final_block: bool,
    codes: Codes,
    lengths: [u8; 286 + 32],
}

impl Default for Inflate64 {
    fn default() -> Self {
        Self::new()
    }
}

/// What a bit request ran into.
enum Need {
    Have,
    /// The input ran out and more may come: the generator yields here.
    Yield,
}

impl Inflate64 {
    pub fn new() -> Self {
        Inflate64 {
            outputs: Vec::new(),
            done: false,
            state: State::Header,
            last: false,
            padding: 0,
            bits: 0,
            bit_count: 0,
            out: vec![0u8; WINDOW + OUT_BYTES],
            op: 0,
            emitted: 0,
            total: 0,
            final_block: false,
            codes: Codes::Fixed,
            lengths: [0u8; 286 + 32],
        }
    }

    /// Whether the stream's last block has been read.
    pub fn ended(&self) -> bool {
        self.done
    }

    /// Hands it the next piece of the stream (`None`: the stream has no more); what that unpacked.
    ///
    /// An error is the original's throw out of `push`: what was unpacked before it is handed out by the next
    /// call, which also says the stream ended (the original's finished generator answers `done: true`).
    pub fn push(&mut self, piece: Option<&[u8]>) -> Result<Vec<Vec<u8>>, Inflate64Error> {
        if !self.done {
            match piece {
                None => {
                    if matches!(self.state, State::Threw | State::Done) {
                        self.done = true;
                    } else {
                        self.last = true;
                        self.resume(&[])?;
                    }
                }
                Some(p) if !p.is_empty() => {
                    if matches!(self.state, State::Threw | State::Done) {
                        self.done = true;
                    } else {
                        self.resume(p)?;
                    }
                }
                Some(_) => {}
            }
        }
        Ok(std::mem::take(&mut self.outputs))
    }

    /// `createInflate64()`'s flush: the end of the stream, and an error when its last block never came.
    pub fn flush(&mut self) -> Result<Vec<Vec<u8>>, Inflate64Error> {
        let out = self.push(None)?;
        if self.done {
            Ok(out)
        } else {
            Err(ENDED_EARLY)
        }
    }

    fn resume(&mut self, input: &[u8]) -> Result<(), Inflate64Error> {
        let mut at = 0usize;
        match self.run(input, &mut at) {
            Ok(true) => {
                self.done = true;
                Ok(())
            }
            Ok(false) => Ok(()),
            Err(e) => {
                self.state = State::Threw;
                Err(e)
            }
        }
    }

    fn flush_out(&mut self) {
        if self.op > self.emitted {
            self.outputs.push(self.out[self.emitted..self.op].to_vec());
            self.emitted = self.op;
        }
    }

    /// Room for `n` more bytes after the window.
    fn room(&mut self, n: usize) {
        if self.op + n > self.out.len() {
            self.flush_out();
            let keep = self.op.min(WINDOW);
            self.out.copy_within(self.op - keep..self.op, 0);
            self.op = keep;
            self.emitted = keep;
        }
    }

    /// At least `n` bits in the buffer; past the input's end zero bytes are put in (`pad`) or it is an error.
    fn need(&mut self, n: u32, input: &[u8], at: &mut usize, pad: bool) -> Result<Need, Inflate64Error> {
        while self.bit_count < n {
            if *at < input.len() {
                self.bits |= (input[*at] as u32) << self.bit_count;
                *at += 1;
                self.bit_count += 8;
            } else if self.last {
                if !pad {
                    return Err(ENDED_EARLY);
                }
                self.padding += 1;
                self.bit_count += 8;
            } else {
                self.flush_out();
                return Ok(Need::Yield);
            }
        }
        Ok(Need::Have)
    }

    fn drop_bits(&mut self, n: u32) {
        self.bits >>= n;
        self.bit_count -= n;
    }

    /// Runs until the input runs out (false) or the stream ends (true).
    fn run(&mut self, input: &[u8], at: &mut usize) -> Result<bool, Inflate64Error> {
        macro_rules! need {
            ($n:expr, $pad:expr) => {
                if let Need::Yield = self.need($n, input, at, $pad)? {
                    return Ok(false);
                }
            };
        }
        loop {
            match std::mem::replace(&mut self.state, State::Done) {
                State::Done | State::Threw => return Ok(true),
                State::Header => {
                    self.state = State::Header;
                    need!(3, true);
                    self.final_block = self.bits & 1 == 1;
                    let kind = (self.bits >> 1) & 3;
                    self.drop_bits(3);
                    match kind {
                        0 => {
                            // ---- stored: to a byte's boundary, LEN and NLEN, then LEN bytes as they are ----
                            let n = self.bit_count & 7;
                            self.drop_bits(n);
                            self.state = State::StoredLength;
                        }
                        3 => return Err(Inflate64Error("The packed data is damaged (a block of an unknown type).")),
                        1 => {
                            self.codes = Codes::Fixed;
                            self.state = State::Data;
                        }
                        _ => self.state = State::DynamicHeader,
                    }
                }
                State::StoredLength => {
                    self.state = State::StoredLength;
                    need!(16, false);
                    let length = self.bits & 0xffff;
                    self.drop_bits(16);
                    self.state = State::StoredInverse { length };
                }
                State::StoredInverse { length } => {
                    self.state = State::StoredInverse { length };
                    need!(16, false);
                    let inverse = self.bits & 0xffff;
                    self.drop_bits(16);
                    if length != (!inverse & 0xffff) {
                        return Err(Inflate64Error("The packed data is damaged (a stored block's length)."));
                    }
                    let mut left = length;
                    // Whole bytes still in the bit buffer come first.
                    while left > 0 && self.bit_count >= 8 {
                        self.room(1);
                        self.out[self.op] = (self.bits & 0xff) as u8;
                        self.op += 1;
                        self.drop_bits(8);
                        left -= 1;
                    }
                    self.state = State::StoredCopy { left, length };
                }
                State::StoredCopy { mut left, length } => {
                    while left > 0 {
                        if *at >= input.len() {
                            if self.last {
                                return Err(ENDED_EARLY);
                            }
                            self.flush_out();
                            self.state = State::StoredCopy { left, length };
                            return Ok(false);
                        }
                        let take = (left as usize).min(input.len() - *at).min(OUT_BYTES);
                        self.room(take);
                        self.out[self.op..self.op + take].copy_from_slice(&input[*at..*at + take]);
                        self.op += take;
                        *at += take;
                        left -= take as u32;
                    }
                    self.total += length as u64;
                    if let Some(done) = self.block_end()? {
                        return Ok(done);
                    }
                }
                State::DynamicHeader => {
                    self.state = State::DynamicHeader;
                    need!(14, true);
                    let nlen = (self.bits & 31) as usize + 257;
                    let ndist = ((self.bits >> 5) & 31) as usize + 1;
                    let ncode = ((self.bits >> 10) & 15) as usize + 4;
                    self.drop_bits(14);
                    if nlen > 286 {
                        return Err(Inflate64Error("The packed data is damaged (too many length codes)."));
                    }
                    self.lengths = [0u8; 286 + 32];
                    self.state = State::CodeLengthLengths { i: 0, nlen, ndist, ncode };
                }
                State::CodeLengthLengths { mut i, nlen, ndist, ncode } => {
                    while i < ncode {
                        self.state = State::CodeLengthLengths { i, nlen, ndist, ncode };
                        need!(3, true);
                        self.lengths[CLEN_ORDER[i]] = (self.bits & 7) as u8;
                        self.drop_bits(3);
                        i += 1;
                    }
                    let clen = build_huffman(&self.lengths, 19)?;
                    self.lengths[0..19].fill(0);
                    self.state = State::CodeLengths { index: 0, nlen, ndist, clen: Box::new(clen) };
                }
                State::CodeLengths { mut index, nlen, ndist, clen } => {
                    while index < nlen + ndist {
                        // A code length code (up to 7 bits) and its extra bits (up to 7).
                        if let Need::Yield = self.need(14, input, at, true)? {
                            self.state = State::CodeLengths { index, nlen, ndist, clen };
                            return Ok(false);
                        }
                        let symbol = slow_decode(&clen, self.bits);
                        if symbol < 0 {
                            return Err(Inflate64Error("The packed data is damaged (a code length code)."));
                        }
                        self.drop_bits((symbol & 15) as u32);
                        let sym = (symbol >> 4) as u8;
                        if sym < 16 {
                            self.lengths[index] = sym;
                            index += 1;
                            continue;
                        }
                        let mut value = 0u8;
                        let repeat: usize;
                        if sym == 16 {
                            if index == 0 {
                                return Err(Inflate64Error(
                                    "The packed data is damaged (a repeat with nothing before it).",
                                ));
                            }
                            value = self.lengths[index - 1];
                            repeat = 3 + (self.bits & 3) as usize;
                            self.drop_bits(2);
                        } else if sym == 17 {
                            repeat = 3 + (self.bits & 7) as usize;
                            self.drop_bits(3);
                        } else {
                            repeat = 11 + (self.bits & 127) as usize;
                            self.drop_bits(7);
                        }
                        if index + repeat > nlen + ndist {
                            return Err(Inflate64Error("The packed data is damaged (too many code lengths)."));
                        }
                        self.lengths[index..index + repeat].fill(value);
                        index += repeat;
                    }
                    if self.lengths[256] == 0 {
                        return Err(Inflate64Error("The packed data is damaged (no end-of-block code)."));
                    }
                    let lit = build_huffman(&self.lengths[0..nlen], nlen)?;
                    let dist = build_huffman(&self.lengths[nlen..nlen + ndist], ndist)?;
                    self.codes = Codes::Dynamic(Box::new((lit, dist)));
                    self.state = State::Data;
                }
                State::Data => {
                    self.state = State::Data;
                    need!(MAX_BITS, true);
                    let lit = match &self.codes {
                        Codes::Fixed => &fixed().0,
                        Codes::Dynamic(c) => &c.0,
                    };
                    let mut entry = lit.fast[(self.bits & ((1 << FAST_BITS) - 1)) as usize];
                    if entry == 0 {
                        entry = slow_decode(lit, self.bits);
                        if entry < 0 {
                            return Err(Inflate64Error("The packed data is damaged (a literal/length code)."));
                        }
                    }
                    self.drop_bits((entry & 15) as u32);
                    let sym = (entry >> 4) as usize;
                    if sym < 256 {
                        if self.op >= self.out.len() {
                            self.room(1);
                        }
                        self.out[self.op] = sym as u8;
                        self.op += 1;
                        self.total += 1;
                        continue;
                    }
                    if sym == 256 {
                        if let Some(done) = self.block_end()? {
                            return Ok(done);
                        }
                        continue;
                    }
                    let lcode = sym - 257;
                    if lcode >= 29 {
                        return Err(Inflate64Error("The packed data is damaged (a length code past the last)."));
                    }
                    self.state = State::LengthExtra { lcode };
                }
                State::LengthExtra { lcode } => {
                    self.state = State::LengthExtra { lcode };
                    let mut length = LENGTH_BASE[lcode];
                    let lextra = LENGTH_EXTRA[lcode];
                    if lextra > 0 {
                        need!(lextra, true);
                        length += self.bits & ((1 << lextra) - 1);
                        self.drop_bits(lextra);
                    }
                    self.state = State::Distance { length };
                }
                State::Distance { length } => {
                    self.state = State::Distance { length };
                    need!(MAX_BITS, true);
                    let dist = match &self.codes {
                        Codes::Fixed => &fixed().1,
                        Codes::Dynamic(c) => &c.1,
                    };
                    let mut dentry = dist.fast[(self.bits & ((1 << FAST_BITS) - 1)) as usize];
                    if dentry == 0 {
                        dentry = slow_decode(dist, self.bits);
                        if dentry < 0 {
                            return Err(Inflate64Error("The packed data is damaged (a distance code)."));
                        }
                    }
                    self.drop_bits((dentry & 15) as u32);
                    let dcode = (dentry >> 4) as usize;
                    self.state = State::DistanceExtra { length, dcode };
                }
                State::DistanceExtra { length, dcode } => {
                    self.state = State::DistanceExtra { length, dcode };
                    let mut distance = DIST_BASE[dcode];
                    let dextra = DIST_EXTRA[dcode];
                    if dextra > 0 {
                        need!(dextra, true);
                        distance += self.bits & ((1 << dextra) - 1);
                        self.drop_bits(dextra);
                    }
                    if distance as u64 > self.total {
                        return Err(Inflate64Error("The packed data is damaged (a distance too far back)."));
                    }
                    let (length, distance) = (length as usize, distance as usize);
                    if self.op + length > self.out.len() {
                        self.room(length);
                    }
                    let from = self.op - distance;
                    if distance >= length {
                        self.out.copy_within(from..from + length, self.op);
                        self.op += length;
                    } else {
                        // The match overlaps what it writes: byte by byte.
                        for k in 0..length {
                            self.out[self.op + k] = self.out[from + k];
                        }
                        self.op += length;
                    }
                    self.total += length as u64;
                    self.state = State::Data;
                }
            }
        }
    }

    /// The end of a block: `Some(true)` at the end of the stream, `None` to read the next block.
    fn block_end(&mut self) -> Result<Option<bool>, Inflate64Error> {
        if self.padding * 8 > self.bit_count {
            return Err(ENDED_EARLY);
        }
        if self.final_block {
            self.flush_out();
            self.state = State::Done;
            return Ok(Some(true));
        }
        self.state = State::Header;
        Ok(None)
    }
}

/// Unpacks a whole Deflate64 stream at once (tests, small entries).
pub fn inflate64_sync(data: &[u8]) -> Result<Vec<u8>, Inflate64Error> {
    let mut inflater = Inflate64::new();
    let mut out = inflater.push(Some(data))?;
    out.extend(inflater.push(None)?);
    if !inflater.ended() {
        return Err(ENDED_EARLY);
    }
    Ok(out.concat())
}
