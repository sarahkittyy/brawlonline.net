//! The game's files: big endian, and a read past the end gives zero, as the files are strangers'.

#[derive(Clone, Copy)]
pub struct Bytes<'a>(pub &'a [u8]);

impl<'a> Bytes<'a> {
    #[inline(always)]
    pub fn u8(self, at: i64) -> i32 {
        usize::try_from(at).ok().and_then(|at| self.0.get(at)).map_or(0, |&b| i32::from(b))
    }
    pub fn u16(self, at: i64) -> i32 {
        self.u8(at) << 8 | self.u8(at + 1)
    }
    pub fn i16(self, at: i64) -> i32 {
        i32::from(self.u16(at) as u16 as i16)
    }
    pub fn i32(self, at: i64) -> i32 {
        self.u16(at) << 16 | self.u16(at + 2)
    }
    /// An offset or a size.
    pub fn offset(self, at: i64) -> i64 {
        i64::from(self.i32(at))
    }
    /// Zero for a number too large to be meant (or none at all).
    pub fn f32(self, at: i64) -> f32 {
        let bits = self.i32(at) as u32;
        if bits >> 23 & 255 >= 158 { 0.0 } else { f32::from_bits(bits) }
    }
    /// A text up to its zero; empty when it has no end.
    pub fn text(self, at: i64) -> &'a [u8] {
        let rest = usize::try_from(at).ok().and_then(|at| self.0.get(at..)).unwrap_or_default();
        rest.iter().position(|&b| b == 0).map_or(&[], |end| &rest[..end])
    }
    pub fn has_tag(self, at: i64, tag: &[u8; 4]) -> bool {
        usize::try_from(at).ok().and_then(|at| self.0.get(at..at.checked_add(4)?)) == Some(tag)
    }

    /// How many entries a resource group has.
    pub fn group_count(self, group: i64) -> i64 {
        let count = self.offset(group + 4);
        if (0..=4096).contains(&count) { count } else { 0 }
    }
    /// An entry's name and where it is.
    pub fn group_entry(self, group: i64, index: i64) -> (&'a [u8], i64) {
        let entry = group + 24 + 16 * index;
        let name = self.offset(entry + 8);
        (if name != 0 { self.text(group + name) } else { &[] }, group + self.offset(entry + 12))
    }
    pub fn group(self, group: i64) -> impl Iterator<Item = (&'a [u8], i64)> {
        (0..self.group_count(group)).map(move |i| self.group_entry(group, i))
    }
}

pub fn is_packed(b: &[u8]) -> bool {
    b.len() > 4 && (b[0] == 0x10 || b[0] == 0x11) && b[1..4] != [0, 0, 0]
}

/// Nintendo's LZ10 and LZ11, as far as the file goes.
pub fn unpack(data: &[u8]) -> Vec<u8> {
    let size = usize::from(data[1]) | usize::from(data[2]) << 8 | usize::from(data[3]) << 16;
    let mut out = Vec::with_capacity(size);
    let mut at = 4;
    while out.len() < size && at < data.len() {
        let flags = data[at];
        at += 1;
        for bit in (0..8).rev() {
            if out.len() >= size {
                break;
            }
            let packed = flags >> bit & 1 == 1;
            let Some(&first) = data.get(at) else { return out };
            if !packed {
                out.push(first);
                at += 1;
                continue;
            }
            let Some(&[a, b, c, d]) = data.get(at..at + 4) else { return out };
            let [a, b, c, d] = [a, b, c, d].map(usize::from);
            let (length, back, used) = match (data[0], a >> 4) {
                (0x11, 0) => (((a & 15) << 4 | b >> 4) + 17, (b & 15) << 8 | c, 3),
                (0x11, 1) => (((a & 15) << 12 | b << 4 | c >> 4) + 273, (c & 15) << 8 | d, 4),
                (0x11, high) => (high + 1, (a & 15) << 8 | b, 2),
                (_, high) => (high + 3, (a & 15) << 8 | b, 2),
            };
            at += used;
            let Some(from) = out.len().checked_sub(back + 1) else { return Vec::new() };
            for i in 0..length.min(size - out.len()) {
                out.push(out[from + i]);
            }
        }
    }
    out
}
