//! (launcher/src/replays/database_replay_provider/continuation.ts)

use crate::js;

/// Responsible for encoding all necessary continuation information into a string to be sent
/// to the renderer. Typically what's required is at least a composite key (e.g. game start time or
/// last frame as well as a record's unique ID). This makes it possible to return the same search
/// results to continue where we left off.
///
/// The continuation token is the base64 encoded form of `${value},${nextIdInclusive}`.
///
/// - `value`: The start time or last frame of the next record that should be returned
/// - `next_id_inclusive`: The ID of the next record that should be returned
#[derive(Debug, Clone, PartialEq)]
pub struct Continuation {
    value: String,
    /// A JavaScript number: `parseInt` of the token's second part.
    next_id_inclusive: f64,
}

const SEPARATOR: &str = ",";

impl Continuation {
    pub fn from_string(continuation: Option<&str>) -> Option<Continuation> {
        let continuation = continuation.filter(|text| !text.is_empty())?;

        Self::from_bytes(&base64_bytes(continuation))
    }

    /// The rest of [`Continuation::from_string`] for what `Buffer.from(continuation, "base64")`
    /// gave: a token that is no text but a value `Buffer.from` takes (a list of numbers, a Date).
    pub fn from_bytes(bytes: &[u8]) -> Option<Continuation> {
        let decoded = js::utf8_to_string(bytes);
        let parts: Vec<&str> = decoded.split(SEPARATOR).collect();
        if parts.len() == 2 {
            let value = parts[0];
            if let Some(next_id_inclusive) = validate_id(parts[1]) {
                return Some(Continuation { value: value.to_string(), next_id_inclusive });
            }
        }

        None
    }

    /// Takes the last element of the list of records to be used as the next value to be returned.
    /// The original list of records is truncated to the required size, and the continuation token
    /// is generated based on the values in the last record.
    ///
    /// - `records`: The list of records returned from the database. Should be of length `limit` + 1.
    /// - `limit`: The desired limit of the records
    /// - `mapper`: A function that extracts the required continuation fields from the last record
    ///   (`None`: the list is empty and `limit` is -1, where the original reads a field of
    ///   `undefined`, which is the mapper's failure).
    ///
    /// Returns the correctly sized record list, and the encoded continuation token.
    pub fn truncate<T, E>(
        mut records: Vec<T>,
        limit: f64,
        mapper: impl FnOnce(Option<&T>) -> Result<(String, f64), E>,
    ) -> Result<(Vec<T>, Option<String>), E> {
        if records.len() as f64 == limit + 1.0 {
            let (value, next_id_inclusive) = mapper(records.last())?;
            // (`records.slice(0, limit)`, where `limit` is the length less one.)
            records.pop();
            return Ok((records, Continuation { value, next_id_inclusive }.to_token()));
        }
        Ok((records, None))
    }

    pub fn get_value(&self) -> &str {
        &self.value
    }

    pub fn get_next_id_inclusive(&self) -> f64 {
        self.next_id_inclusive
    }

    /// `toString()`.
    pub fn to_token(&self) -> Option<String> {
        let joined = [self.value.clone(), js::number_to_string(self.next_id_inclusive)].join(SEPARATOR);
        Some(encode_to_base64(&joined))
    }
}

fn validate_id(val: &str) -> Option<f64> {
    let num = js::parse_int_10(val);
    if num.is_finite() && num >= 0.0 {
        return Some(num);
    }
    None
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `Buffer.from(val).toString("base64")`.
pub fn encode_to_base64(val: &str) -> String {
    let bytes = val.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = (group[0] as u32) << 16 | (*group.get(1).unwrap_or(&0) as u32) << 8 | *group.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if group.len() > 1 { ALPHABET[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if group.len() > 2 { ALPHABET[n as usize & 63] as char } else { '=' });
    }
    out
}

/// `Buffer.from(val, "base64")`: Node's decoder takes both alphabets (`+/` and `-_`), skips what is
/// in neither, and ends at the first `=`. A character is read by the low byte of its UTF-16 unit.
pub fn base64_bytes(val: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(val.len() / 4 * 3 + 3);
    let mut held: u32 = 0;
    let mut count = 0;
    for unit in val.encode_utf16() {
        let sextet = match unit as u8 {
            b'=' => break,
            c @ b'A'..=b'Z' => c - b'A',
            c @ b'a'..=b'z' => c - b'a' + 26,
            c @ b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        held = held << 6 | sextet as u32;
        count += 1;
        if count == 4 {
            out.extend_from_slice(&[(held >> 16) as u8, (held >> 8) as u8, held as u8]);
            held = 0;
            count = 0;
        }
    }
    match count {
        2 => out.push((held >> 4) as u8),
        3 => out.extend_from_slice(&[(held >> 10) as u8, (held >> 2) as u8]),
        _ => {}
    }
    out
}
