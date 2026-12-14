//! What the TypeScript took from Node's `Buffer` and from JavaScript's numbers, done the same way:
//! reads that throw past the end (with Node's message), `buf[i]` that is `undefined` there, `subarray`
//! and `toString("latin1")` that clamp, `indexOf` from an offset, `Math.round`, `Math.hypot` and the
//! 32-bit conversions of the bit operators.

use std::fmt;

/// An `Error` thrown by the TypeScript: its message, and which class it was where callers tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub message: String,
    pub kind: ErrorKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    /// `new Error(message)`.
    Error,
    /// Node's `RangeError` of a Buffer read or write past the end.
    Range,
    /// fat32_writer's `FatError`.
    Fat,
    /// A file system or child process error; `code` is Node's (`ENOENT`, ...), "" when it has none.
    Io { code: String },
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error { message: message.into(), kind: ErrorKind::Error }
    }

    pub fn fat(message: impl Into<String>) -> Self {
        Error { message: message.into(), kind: ErrorKind::Fat }
    }

    pub fn range(message: impl Into<String>) -> Self {
        Error { message: message.into(), kind: ErrorKind::Range }
    }

    /// A file system error as Node reports it: `ENOENT: no such file or directory, open 'C:\\x'`.
    pub fn node(err: ppo_common::node_error::NodeError) -> Self {
        Error { message: err.message, kind: ErrorKind::Io { code: err.code } }
    }

    /// `syscall` on `path` failed with `err`.
    pub fn io_path(err: &std::io::Error, syscall: &str, path: impl AsRef<std::path::Path>) -> Self {
        Error::node(ppo_common::node_error::NodeError::from_io(err, syscall, path))
    }

    /// `syscall` on an open file failed with `err`.
    pub fn io_call(err: &std::io::Error, syscall: &str) -> Self {
        Error::node(ppo_common::node_error::NodeError::from_io_call(err, syscall))
    }

    /// True for `instanceof FatError`.
    pub fn is_fat(&self) -> bool {
        self.kind == ErrorKind::Fat
    }

    /// `err.code`.
    pub fn code(&self) -> Option<&str> {
        match &self.kind {
            ErrorKind::Io { code } if !code.is_empty() => Some(code),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

// ---------------------------------------------------------------------------------------------------------------
// Numbers.

/// `v >>> 0` of a double (ToUint32).
pub fn to_uint32(v: f64) -> u32 {
    if !v.is_finite() {
        return 0;
    }
    let t = v.trunc();
    let m = t.rem_euclid(4294967296.0);
    m as u32
}

/// `v | 0` of a double (ToInt32).
pub fn to_int32(v: f64) -> i32 {
    to_uint32(v) as i32
}

/// `Math.round`: halves go up, also below zero.
pub fn math_round(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    let f = v.floor();
    if v - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// V8's `Math.hypot` of two numbers: scaled by the larger, summed with Kahan's compensation.
pub fn math_hypot(a: f64, b: f64) -> f64 {
    let one_nan = a.is_nan() || b.is_nan();
    let abs = [a.abs(), b.abs()];
    let mut max = 0.0f64;
    for v in abs {
        if !v.is_nan() && v > max {
            max = v;
        }
    }
    if max == f64::INFINITY {
        return f64::INFINITY;
    }
    if one_nan {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut compensation = 0.0f64;
    for v in abs {
        let n = v / max;
        let summand = n * n - compensation;
        let preliminary = sum + summand;
        compensation = (preliminary - sum) - summand;
        sum = preliminary;
    }
    sum.sqrt() * max
}

/// `Math.min(a, b)`: NaN if either is.
pub fn math_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// `Math.max(a, b)`: NaN if either is.
pub fn math_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// `String(v)` for the numbers the code writes into text: whole numbers as digits, NaN and Infinity by name.
pub fn number_to_string(v: f64) -> String {
    if v.is_nan() {
        "NaN".to_string()
    } else if v.is_infinite() {
        if v > 0.0 { "Infinity".to_string() } else { "-Infinity".to_string() }
    } else if v.fract() == 0.0 && v.abs() < 1e21 {
        format!("{}", v as i128)
    } else {
        format!("{v}")
    }
}

/// `Math.ceil(v / a) * a` for whole numbers.
pub fn align(v: usize, a: usize) -> usize {
    v.div_ceil(a) * a
}

// ---------------------------------------------------------------------------------------------------------------
// Buffer.

/// `buffer.constants.MAX_LENGTH` of the launcher's Electron.
pub const BUFFER_MAX_LENGTH: i64 = 34359738367;

/// `Buffer.alloc(len)` for a length a file names: zeroed memory that is not touched until it is written, and an
/// error (Node's `RangeError`) instead of the end of the process when there is no memory for it.
pub fn alloc_zeroed(len: usize) -> Result<Vec<u8>> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let failed = || Error::range("Array buffer allocation failed");
    let layout = std::alloc::Layout::array::<u8>(len).map_err(|_| failed())?;
    // SAFETY: the layout has a size above zero; a Vec<u8> of this length and capacity frees with the same layout,
    // and every byte of it is initialised (zero).
    unsafe {
        let ptr = std::alloc::alloc_zeroed(layout);
        if ptr.is_null() {
            return Err(failed());
        }
        Ok(Vec::from_raw_parts(ptr, len, len))
    }
}

/// `Buffer.alloc(size)` for a size worked out from a file's numbers, which may be below zero or past what a
/// Buffer can be: Node's error for those.
pub fn buffer_alloc(size: i64) -> Result<Vec<u8>> {
    if !(0..=BUFFER_MAX_LENGTH).contains(&size) {
        return Err(Error::range(format!(
            "The value of \"size\" is out of range. It must be >= 0 && <= {BUFFER_MAX_LENGTH}. Received {}",
            received(size)
        )));
    }
    alloc_zeroed(size as usize)
}

pub fn received(off: i64) -> String {
    // Node writes whole numbers past 2^32 with separators (addNumericalSeparator).
    if off.unsigned_abs() > 1 << 32 {
        let digits = off.unsigned_abs().to_string();
        let mut out = String::new();
        let lead = digits.len() % 3;
        for (i, ch) in digits.chars().enumerate() {
            if i != 0 && (i + 3 - lead) % 3 == 0 {
                out.push('_');
            }
            out.push(ch);
        }
        if off < 0 {
            format!("-{out}")
        } else {
            out
        }
    } else {
        off.to_string()
    }
}

/// Node's error for a read or write of `size` bytes at `off` that does not fit (boundsError).
pub fn bounds_error(len: usize, size: usize, off: i64) -> Error {
    if len < size {
        return Error::range("Attempt to access memory outside buffer bounds");
    }
    Error::range(format!(
        "The value of \"offset\" is out of range. It must be >= 0 and <= {}. Received {}",
        len - size,
        received(off)
    ))
}

fn at<const N: usize>(buf: &[u8], off: i64) -> Result<[u8; N]> {
    if off < 0 || off as u64 + N as u64 > buf.len() as u64 {
        return Err(bounds_error(buf.len(), N, off));
    }
    let o = off as usize;
    Ok(buf[o..o + N].try_into().expect("N bytes"))
}

/// `buf[off]`: `None` where JavaScript gives `undefined`.
pub fn byte(buf: &[u8], off: i64) -> Option<u8> {
    if off < 0 {
        None
    } else {
        buf.get(off as usize).copied()
    }
}

/// `buf[off]` inside a bit operation, where `undefined` is 0.
pub fn byte0(buf: &[u8], off: i64) -> u32 {
    byte(buf, off).unwrap_or(0) as u32
}

pub fn read_u8(buf: &[u8], off: i64) -> Result<u8> {
    Ok(at::<1>(buf, off)?[0])
}
pub fn read_i8(buf: &[u8], off: i64) -> Result<i8> {
    Ok(at::<1>(buf, off)?[0] as i8)
}
pub fn read_u16be(buf: &[u8], off: i64) -> Result<u16> {
    Ok(u16::from_be_bytes(at(buf, off)?))
}
pub fn read_i16be(buf: &[u8], off: i64) -> Result<i16> {
    Ok(i16::from_be_bytes(at(buf, off)?))
}
pub fn read_u32be(buf: &[u8], off: i64) -> Result<u32> {
    Ok(u32::from_be_bytes(at(buf, off)?))
}
pub fn read_i32be(buf: &[u8], off: i64) -> Result<i32> {
    Ok(i32::from_be_bytes(at(buf, off)?))
}
pub fn read_f32be(buf: &[u8], off: i64) -> Result<f32> {
    Ok(f32::from_be_bytes(at(buf, off)?))
}
pub fn read_u16le(buf: &[u8], off: i64) -> Result<u16> {
    Ok(u16::from_le_bytes(at(buf, off)?))
}
pub fn read_i16le(buf: &[u8], off: i64) -> Result<i16> {
    Ok(i16::from_le_bytes(at(buf, off)?))
}
pub fn read_u32le(buf: &[u8], off: i64) -> Result<u32> {
    Ok(u32::from_le_bytes(at(buf, off)?))
}
/// `buf.readUIntBE(off, 3)`.
pub fn read_u24be(buf: &[u8], off: i64) -> Result<u32> {
    let b = at::<3>(buf, off)?;
    Ok((b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32)
}

/// `buf.subarray(start, end)`: negative positions count from the end, all of it clamped.
pub fn subarray(buf: &[u8], start: i64, end: i64) -> &[u8] {
    let len = buf.len() as i64;
    let clamp = |v: i64| if v < 0 { (len + v).max(0) } else { v.min(len) };
    let s = clamp(start);
    let e = clamp(end);
    if e <= s {
        &[]
    } else {
        &buf[s as usize..e as usize]
    }
}

/// `buf.subarray(start)`.
pub fn subarray_from(buf: &[u8], start: i64) -> &[u8] {
    subarray(buf, start, buf.len() as i64)
}

/// A latin1 string of the bytes: each byte is the character of that number.
pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// `buf.toString("latin1", start, end)`.
pub fn latin1_slice(buf: &[u8], start: i64, end: i64) -> String {
    let len = buf.len() as i64;
    let s = if start <= 0 { 0 } else { start };
    if s >= len {
        return String::new();
    }
    let e = if end > len { len } else { end };
    if e <= 0 || e <= s {
        return String::new();
    }
    latin1(&buf[s as usize..e as usize])
}

/// `Buffer.from(s, "latin1")`: the low byte of each UTF-16 unit.
pub fn latin1_bytes(s: &str) -> Vec<u8> {
    s.encode_utf16().map(|u| u as u8).collect()
}

/// `buf.write(s, off, "latin1")`: as much of the string as fits.
pub fn write_latin1(buf: &mut [u8], s: &str, off: usize) {
    for (i, b) in latin1_bytes(s).into_iter().enumerate() {
        match buf.get_mut(off + i) {
            Some(slot) => *slot = b,
            None => break,
        }
    }
}

/// `buf.indexOf(0, off)`: -1 when there is none.
pub fn index_of_zero(buf: &[u8], off: i64) -> i64 {
    let len = buf.len() as i64;
    let start = if off < 0 { (len + off).max(0) } else { off };
    if start >= len {
        return -1;
    }
    match buf[start as usize..].iter().position(|&b| b == 0) {
        Some(p) => start + p as i64,
        None => -1,
    }
}

/// The C string at `off` as the parsers read one: up to the next zero byte, or to the end.
pub fn c_string(buf: &[u8], off: i64) -> String {
    let end = index_of_zero(buf, off);
    latin1_slice(buf, off, if end < 0 { buf.len() as i64 } else { end })
}

/// `s.length`: UTF-16 units.
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// `s.slice(0, n)` by UTF-16 units (a pair cut in half loses its half, as JavaScript's cannot be kept).
pub fn utf16_prefix(s: &str, n: usize) -> String {
    let units: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&units)
}

/// `s.padEnd(n)` with spaces, by UTF-16 units.
pub fn pad_end(s: &str, n: usize) -> String {
    let len = utf16_len(s);
    let mut out = s.to_string();
    for _ in len..n {
        out.push(' ');
    }
    out
}

/// `s.padStart(n, "0")`.
pub fn pad_start_zero(s: &str, n: usize) -> String {
    let len = utf16_len(s);
    let mut out = String::new();
    for _ in len..n {
        out.push('0');
    }
    out.push_str(s);
    out
}

/// `s.trimEnd()` for a latin1 string: JavaScript's white space among U+0000..U+00FF.
pub fn trim_end(s: &str) -> &str {
    s.trim_end_matches(|c: char| {
        matches!(c, '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{feff}')
            || (c > '\u{ff}' && c.is_whitespace())
    })
}

pub fn put_u16be(buf: &mut [u8], v: u16, off: usize) {
    buf[off..off + 2].copy_from_slice(&v.to_be_bytes());
}
pub fn put_i16be(buf: &mut [u8], v: i16, off: usize) {
    buf[off..off + 2].copy_from_slice(&v.to_be_bytes());
}
pub fn put_u32be(buf: &mut [u8], v: u32, off: usize) {
    buf[off..off + 4].copy_from_slice(&v.to_be_bytes());
}
pub fn put_i32be(buf: &mut [u8], v: i32, off: usize) {
    buf[off..off + 4].copy_from_slice(&v.to_be_bytes());
}
pub fn put_f32be(buf: &mut [u8], v: f32, off: usize) {
    buf[off..off + 4].copy_from_slice(&v.to_be_bytes());
}
pub fn put_u16le(buf: &mut [u8], v: u16, off: usize) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn put_i16le(buf: &mut [u8], v: i16, off: usize) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn put_u32le(buf: &mut [u8], v: u32, off: usize) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}
/// `buf.writeUIntBE(v, off, 3)`.
pub fn put_u24be(buf: &mut [u8], v: u32, off: usize) {
    buf[off] = (v >> 16) as u8;
    buf[off + 1] = (v >> 8) as u8;
    buf[off + 2] = v as u8;
}

/// `src.copy(dst, at)`: as much as fits.
pub fn copy_into(dst: &mut [u8], src: &[u8], at: usize) {
    if at >= dst.len() {
        return;
    }
    let n = src.len().min(dst.len() - at);
    dst[at..at + n].copy_from_slice(&src[..n]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_and_converts_as_javascript() {
        assert_eq!(math_round(2.5), 3.0);
        assert_eq!(math_round(-2.5), -2.0);
        assert_eq!(math_round(0.49999999999999994), 0.0);
        assert_eq!(to_uint32(-1.0), 0xffff_ffff);
        assert_eq!(to_uint32(4294967296.0 + 5.0), 5);
        assert_eq!(to_int32(2147483648.0), -2147483648);
        assert_eq!(math_hypot(3.0, 4.0), 5.0);
    }

    #[test]
    fn reads_like_a_buffer() {
        let b = [1u8, 2, 3, 0, 5];
        assert_eq!(read_u16be(&b, 0).unwrap(), 0x0102);
        assert_eq!(
            read_u32be(&b, 2).unwrap_err().message,
            "The value of \"offset\" is out of range. It must be >= 0 and <= 1. Received 2"
        );
        assert_eq!(read_u32be(&b[..2], 0).unwrap_err().message, "Attempt to access memory outside buffer bounds");
        assert_eq!(subarray(&b, -2, 99), &[0, 5]);
        assert_eq!(index_of_zero(&b, 0), 3);
        assert_eq!(index_of_zero(&b, 4), -1);
        assert_eq!(latin1_slice(&b, 3, 1), "");
        assert_eq!(received(4294967297), "4_294_967_297");
    }
}
