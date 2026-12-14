//! Node's `zlib.inflateSync(data, { maxOutputLength })`, for a replay's deflated chunks. Not a file
//! of the TypeScript.

use flate2::{Decompress, FlushDecompress, Status};

/// The inflated bytes, or `None` where Node throws: a stream that is damaged, cut short, wants a
/// dictionary, or gives more than `max_output_length` bytes. Bytes after the stream's end are
/// ignored, as Node ignores them.
pub fn inflate_sync(data: &[u8], max_output_length: usize) -> Option<Vec<u8>> {
    let mut stream = Decompress::new(true);
    let mut out: Vec<u8> = Vec::with_capacity(max_output_length.min(64 * 1024) + 1);
    loop {
        let in_before = stream.total_in();
        let out_before = stream.total_out();
        let input = &data[(in_before as usize).min(data.len())..];
        let status = stream.decompress_vec(input, &mut out, FlushDecompress::Finish).ok()?;
        if out.len() > max_output_length {
            return None;
        }
        match status {
            Status::StreamEnd => return Some(out),
            Status::Ok | Status::BufError => {
                if out.len() < out.capacity() && stream.total_in() == in_before && stream.total_out() == out_before {
                    // Room to write and nothing came: the stream ends before its end ("unexpected end of file").
                    return None;
                }
                if out.len() == out.capacity() {
                    // One byte past the limit is enough to know it is too long.
                    let wanted = (out.capacity() * 2).min(max_output_length + 1).max(out.capacity() + 1);
                    out.reserve_exact(wanted - out.len());
                } else if stream.total_in() as usize >= data.len() && stream.total_out() == out_before {
                    return None;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    #[test]
    fn inflates_up_to_the_limit_and_refuses_what_node_refuses() {
        let raw: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let stored = deflate(&raw);
        assert_eq!(inflate_sync(&stored, raw.len()).as_deref(), Some(&raw[..]));
        assert_eq!(inflate_sync(&stored, raw.len() + 5).as_deref(), Some(&raw[..]));
        assert_eq!(inflate_sync(&stored, raw.len() - 1), None);
        assert_eq!(inflate_sync(&stored[..stored.len() - 3], raw.len()), None);
        assert_eq!(inflate_sync(&[], 10), None);
        assert_eq!(inflate_sync(b"not zlib at all", 100), None);
        let mut trailing = stored.clone();
        trailing.extend_from_slice(b"more");
        assert_eq!(inflate_sync(&trailing, raw.len()).as_deref(), Some(&raw[..]));
        assert_eq!(inflate_sync(&deflate(b""), 1).as_deref(), Some(&[][..]));
    }
}
