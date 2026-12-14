//! HPACK (RFC 7541) as Chromium writes it: the encoder is a port of quiche's `HpackEncoder` with its default
//! policy, which is what Chromium 132's HTTP/2 sessions use (tests/golden/electron_h2.json compares the raw
//! header blocks):
//! - a field whose name and value are in the static or dynamic table is sent as its index (static table first);
//! - pseudo-headers other than `:authority` are literals without indexing; every other field is a literal with
//!   incremental indexing (into the dynamic table);
//! - a literal's name is the index of the name (static table first, else the latest dynamic entry) or the name
//!   itself;
//! - a string is Huffman-coded when that is strictly shorter;
//! - `cookie` is split into its crumbs (at each `;`, one following space dropped), each a field of its own.
//!
//! The decoder reads the server's answers (any representation, with its dynamic table).

use crate::huffman::CODES;

const STATIC: [(&str, &str); 61] = [
    (":authority", ""),
    (":method", "GET"),
    (":method", "POST"),
    (":path", "/"),
    (":path", "/index.html"),
    (":scheme", "http"),
    (":scheme", "https"),
    (":status", "200"),
    (":status", "204"),
    (":status", "206"),
    (":status", "304"),
    (":status", "400"),
    (":status", "404"),
    (":status", "500"),
    ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"),
    ("accept-language", ""),
    ("accept-ranges", ""),
    ("accept", ""),
    ("access-control-allow-origin", ""),
    ("age", ""),
    ("allow", ""),
    ("authorization", ""),
    ("cache-control", ""),
    ("content-disposition", ""),
    ("content-encoding", ""),
    ("content-language", ""),
    ("content-length", ""),
    ("content-location", ""),
    ("content-range", ""),
    ("content-type", ""),
    ("cookie", ""),
    ("date", ""),
    ("etag", ""),
    ("expect", ""),
    ("expires", ""),
    ("from", ""),
    ("host", ""),
    ("if-match", ""),
    ("if-modified-since", ""),
    ("if-none-match", ""),
    ("if-range", ""),
    ("if-unmodified-since", ""),
    ("last-modified", ""),
    ("link", ""),
    ("location", ""),
    ("max-forwards", ""),
    ("proxy-authenticate", ""),
    ("proxy-authorization", ""),
    ("range", ""),
    ("referer", ""),
    ("refresh", ""),
    ("retry-after", ""),
    ("server", ""),
    ("set-cookie", ""),
    ("strict-transport-security", ""),
    ("transfer-encoding", ""),
    ("user-agent", ""),
    ("vary", ""),
    ("via", ""),
    ("www-authenticate", ""),
];

/// A dynamic table: newest entry first.
#[derive(Default)]
struct Table {
    entries: std::collections::VecDeque<(Vec<u8>, Vec<u8>)>,
    size: usize,
    max: usize,
}

impl Table {
    fn new(max: usize) -> Self {
        Table { entries: Default::default(), size: 0, max }
    }

    fn evict(&mut self) {
        while self.size > self.max {
            let Some((name, value)) = self.entries.pop_back() else { break };
            self.size -= name.len() + value.len() + 32;
        }
    }

    fn insert(&mut self, name: &[u8], value: &[u8]) {
        let size = name.len() + value.len() + 32;
        self.size += size;
        self.entries.push_front((name.to_vec(), value.to_vec()));
        self.evict();
    }

    fn get(&self, index: usize) -> Option<(Vec<u8>, Vec<u8>)> {
        if (1..=STATIC.len()).contains(&index) {
            let (n, v) = STATIC[index - 1];
            return Some((n.as_bytes().to_vec(), v.as_bytes().to_vec()));
        }
        self.entries.get(index.checked_sub(STATIC.len() + 1)?).cloned()
    }

    fn by_name_and_value(&self, name: &[u8], value: &[u8]) -> Option<usize> {
        if let Some(at) = STATIC.iter().position(|(n, v)| n.as_bytes() == name && v.as_bytes() == value) {
            return Some(at + 1);
        }
        self.entries.iter().position(|(n, v)| n == name && v == value).map(|at| STATIC.len() + 1 + at)
    }

    fn by_name(&self, name: &[u8]) -> Option<usize> {
        if let Some(at) = STATIC.iter().position(|(n, _)| n.as_bytes() == name) {
            return Some(at + 1);
        }
        self.entries.iter().position(|(n, _)| n == name).map(|at| STATIC.len() + 1 + at)
    }
}

fn integer(out: &mut Vec<u8>, value: usize, prefix: u8, high: u8) {
    let mask = (1usize << prefix) - 1;
    if value < mask {
        out.push(high | value as u8);
        return;
    }
    out.push(high | mask as u8);
    let mut rest = value - mask;
    while rest >= 128 {
        out.push((rest % 128) as u8 | 0x80);
        rest /= 128;
    }
    out.push(rest as u8);
}

fn huffman_len(bytes: &[u8]) -> usize {
    let bits: usize = bytes.iter().map(|b| CODES[*b as usize].0 as usize).sum();
    bits.div_ceil(8)
}

fn huffman_encode(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut acc: u64 = 0;
    let mut n = 0u32;
    for b in bytes {
        let (bits, code) = CODES[*b as usize];
        acc = (acc << bits) | code as u64;
        n += bits as u32;
        while n >= 8 {
            n -= 8;
            out.push((acc >> n) as u8);
        }
        acc &= (1u64 << n) - 1;
    }
    if n > 0 {
        out.push(((acc << (8 - n)) | ((1u64 << (8 - n)) - 1)) as u8);
    }
    out
}

fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    let huffman = huffman_len(bytes);
    if huffman < bytes.len() {
        integer(out, huffman, 7, 0x80);
        out.extend_from_slice(&huffman_encode(bytes));
    } else {
        integer(out, bytes.len(), 7, 0);
        out.extend_from_slice(bytes);
    }
}

/// Chromium's (quiche's) HPACK encoder for one connection.
pub struct Encoder {
    table: Table,
    /// A table size the peer set that is still to be announced (the smallest since the last block, then the
    /// last).
    pending_size: Option<(usize, usize)>,
}

impl Default for Encoder {
    fn default() -> Self {
        Encoder { table: Table::new(4096), pending_size: None }
    }
}

impl Encoder {
    /// The peer's SETTINGS_HEADER_TABLE_SIZE.
    pub fn set_max_size(&mut self, size: usize) {
        if size == self.table.max && self.pending_size.is_none() {
            return;
        }
        let min = self.pending_size.map_or(size.min(self.table.max), |(min, _)| min.min(size));
        self.pending_size = Some((min, size));
        self.table.max = size;
        self.table.evict();
    }

    /// A header block for `fields` (pseudo-headers first, as given).
    pub fn encode(&mut self, fields: &[(String, String)]) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some((min, last)) = self.pending_size.take() {
            if min < last {
                integer(&mut out, min, 5, 0x20);
            }
            integer(&mut out, last, 5, 0x20);
        }
        let mut list: Vec<(&[u8], &[u8])> = Vec::new();
        let mut cookie_seen = false;
        for (name, value) in fields {
            if name == "cookie" && !cookie_seen {
                cookie_seen = true;
                let value = value.trim_matches(|c| c == ' ' || c == '\t');
                let mut pos = 0;
                loop {
                    match value[pos..].find(';') {
                        None => {
                            list.push((name.as_bytes(), value[pos..].as_bytes()));
                            break;
                        }
                        Some(at) => {
                            list.push((name.as_bytes(), value[pos..pos + at].as_bytes()));
                            pos += at + 1;
                            if pos != value.len() && value.as_bytes()[pos] == b' ' {
                                pos += 1;
                            }
                        }
                    }
                }
            } else {
                for piece in value.split('\0') {
                    list.push((name.as_bytes(), piece.as_bytes()));
                }
            }
        }
        for (name, value) in list {
            if let Some(index) = self.table.by_name_and_value(name, value) {
                integer(&mut out, index, 7, 0x80);
                continue;
            }
            let indexed = !name.is_empty() && (name[0] != b':' || name == b":authority");
            let (prefix, high) = if indexed { (6, 0x40) } else { (4, 0x00) };
            match self.table.by_name(name) {
                Some(index) => integer(&mut out, index, prefix, high),
                None => {
                    integer(&mut out, 0, prefix, high);
                    string(&mut out, name);
                }
            }
            string(&mut out, value);
            if indexed {
                self.table.insert(name, value);
            }
        }
        out
    }
}

/// Why a header block could not be read.
#[derive(Debug)]
pub struct DecodeError;

/// The server's side: an HPACK decoder with its dynamic table.
pub struct Decoder {
    table: Table,
    /// The largest table size this side allows (its SETTINGS_HEADER_TABLE_SIZE).
    limit: usize,
}

impl Decoder {
    pub fn new(limit: usize) -> Self {
        Decoder { table: Table::new(4096), limit }
    }

    pub fn decode(&mut self, block: &[u8]) -> Result<Vec<(Vec<u8>, Vec<u8>)>, DecodeError> {
        let mut out = Vec::new();
        let mut at = 0;
        while at < block.len() {
            let first = block[at];
            if first & 0x80 != 0 {
                let index = read_integer(block, &mut at, 7)?;
                out.push(self.table.get(index).ok_or(DecodeError)?);
            } else if first & 0x40 != 0 {
                let index = read_integer(block, &mut at, 6)?;
                let name = if index == 0 { read_string(block, &mut at)? } else { self.table.get(index).ok_or(DecodeError)?.0 };
                let value = read_string(block, &mut at)?;
                self.table.insert(&name, &value);
                out.push((name, value));
            } else if first & 0x20 != 0 {
                let size = read_integer(block, &mut at, 5)?;
                if size > self.limit {
                    return Err(DecodeError);
                }
                self.table.max = size;
                self.table.evict();
            } else {
                let index = read_integer(block, &mut at, 4)?;
                let name = if index == 0 { read_string(block, &mut at)? } else { self.table.get(index).ok_or(DecodeError)?.0 };
                let value = read_string(block, &mut at)?;
                out.push((name, value));
            }
        }
        Ok(out)
    }
}

fn read_integer(block: &[u8], at: &mut usize, prefix: u8) -> Result<usize, DecodeError> {
    let mask = (1usize << prefix) - 1;
    let mut value = (*block.get(*at).ok_or(DecodeError)? as usize) & mask;
    *at += 1;
    if value < mask {
        return Ok(value);
    }
    let mut shift = 0;
    loop {
        let byte = *block.get(*at).ok_or(DecodeError)?;
        *at += 1;
        value = value.checked_add(((byte & 0x7f) as usize).checked_shl(shift).ok_or(DecodeError)?).ok_or(DecodeError)?;
        shift += 7;
        if shift > 28 {
            return Err(DecodeError);
        }
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
}

fn read_string(block: &[u8], at: &mut usize) -> Result<Vec<u8>, DecodeError> {
    let huffman = *block.get(*at).ok_or(DecodeError)? & 0x80 != 0;
    let length = read_integer(block, at, 7)?;
    let raw = block.get(*at..*at + length).ok_or(DecodeError)?;
    *at += length;
    if huffman {
        huffman_decode(raw)
    } else {
        Ok(raw.to_vec())
    }
}

fn huffman_decode(bytes: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let mut out = Vec::new();
    let mut code: u32 = 0;
    let mut bits: u8 = 0;
    for byte in bytes {
        for i in (0..8).rev() {
            code = (code << 1) | ((byte >> i) & 1) as u32;
            bits += 1;
            if let Some(symbol) = CODES.iter().position(|&(b, c)| b == bits && c == code) {
                if symbol == 256 {
                    return Err(DecodeError);
                }
                out.push(symbol as u8);
                code = 0;
                bits = 0;
            } else if bits > 30 {
                return Err(DecodeError);
            }
        }
    }
    if bits > 7 || code != (1u32 << bits) - 1 {
        return Err(DecodeError);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let fields: Vec<(String, String)> = [(":method", "GET"), (":authority", "example.com"), ("cookie", "a=1; b=2"), ("x-y", "zz")]
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect();
        let mut encoder = Encoder::default();
        let mut decoder = Decoder::new(65536);
        for _ in 0..2 {
            let block = encoder.encode(&fields);
            let got: Vec<(String, String)> = decoder.decode(&block).unwrap().into_iter().map(|(n, v)| (String::from_utf8(n).unwrap(), String::from_utf8(v).unwrap())).collect();
            assert_eq!(got[2], ("cookie".to_owned(), "a=1".to_owned()));
            assert_eq!(got[3], ("cookie".to_owned(), "b=2".to_owned()));
            assert_eq!(got[4], ("x-y".to_owned(), "zz".to_owned()));
        }
    }
}
