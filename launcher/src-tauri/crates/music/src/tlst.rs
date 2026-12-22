//! A tracklist, `pf/sound/tracklist/<name>.tlst` (docs/design/music.md §1): the songs of one stage.
//! Big-endian: "TLST", u32 count, u16 file size, u16 offset of the names; then 16 bytes a song.

/// A song's id from here on is a file on the card, below it one of the disc's.
pub const FIRST_CARD_ID: u32 = 0xF000;
/// The most bytes a list may have: the longest a build ships (Cobalt's Pokémon Stadium 2, 65 songs).
/// The game reads a list to 0x8053F200; what is free after that much is not known.
pub const MAX_BYTES: usize = 3797;

const HEADER: usize = 12;
const ENTRY: usize = 16;
const NONE: u16 = 0xFFFF;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: u32,
    /// Frames before the song starts (0xFFFF: at GO).
    pub delay: u16,
    /// 0-127, for the card's files only.
    pub volume: u8,
    pub odds: u8,
    /// Under `strm/`, without ending.
    pub file: Option<String>,
    pub title: Option<String>,
    /// The time left, in frames, from which the last-stock song may play.
    pub switch: u16,
    /// No last-stock song on the last stock.
    pub no_pinch: u8,
    pub hidden: u8,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn name_at(b: &[u8], names: usize, at: u16) -> Option<String> {
    let text = b.get(names + usize::from(at)..).filter(|_| at != NONE)?;
    let end = text.iter().position(|&c| c == 0)?;
    Some(String::from_utf8_lossy(&text[..end]).into_owned())
}

pub fn parse(b: &[u8]) -> Option<Vec<Entry>> {
    if !b.starts_with(b"TLST") {
        return None;
    }
    let count = u32::from_be_bytes(b.get(4..8)?.try_into().ok()?) as usize;
    let names = usize::from(u16_at(b, 10)?);
    if count > b.len() / ENTRY {
        return None;
    }
    (0..count)
        .map(|i| {
            let e = b.get(HEADER + i * ENTRY..HEADER + (i + 1) * ENTRY)?;
            Some(Entry {
                id: u32::from_be_bytes(e[..4].try_into().ok()?),
                delay: u16_at(e, 4)?,
                volume: e[6],
                odds: e[7],
                file: name_at(b, names, u16_at(e, 8)?),
                title: name_at(b, names, u16_at(e, 10)?),
                switch: u16_at(e, 12)?,
                no_pinch: e[14],
                hidden: e[15],
            })
        })
        .collect()
}

/// The list as a file; None when it is longer than [`MAX_BYTES`].
pub fn write(entries: &[Entry]) -> Option<Vec<u8>> {
    let mut names: Vec<u8> = Vec::new();
    let mut known: std::collections::HashMap<String, u16> = Default::default();
    let mut place = |name: &Option<String>| -> u16 {
        let Some(name) = name.as_deref() else { return NONE };
        // (A name with a zero in it would end there.)
        let name = name.split('\0').next().unwrap_or_default();
        *known.entry(name.to_owned()).or_insert_with(|| {
            let at = names.len() as u16;
            names.extend_from_slice(name.as_bytes());
            names.push(0);
            at
        })
    };
    let start = HEADER + entries.len() * ENTRY;
    let mut out = Vec::with_capacity(start);
    out.extend_from_slice(b"TLST");
    out.extend_from_slice(&(entries.len() as u32).to_be_bytes());
    out.extend_from_slice(&[0; 4]);
    for e in entries {
        out.extend_from_slice(&e.id.to_be_bytes());
        out.extend_from_slice(&e.delay.to_be_bytes());
        out.extend_from_slice(&[e.volume, e.odds]);
        out.extend_from_slice(&place(&e.file).to_be_bytes());
        out.extend_from_slice(&place(&e.title).to_be_bytes());
        out.extend_from_slice(&e.switch.to_be_bytes());
        out.extend_from_slice(&[e.no_pinch, e.hidden]);
    }
    out.extend_from_slice(&names);
    if out.len() > MAX_BYTES {
        return None;
    }
    let size = out.len() as u16;
    out[8..10].copy_from_slice(&size.to_be_bytes());
    out[10..12].copy_from_slice(&(start as u16).to_be_bytes());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_reads_back_as_written() {
        let song = Entry { id: 0x26fc, odds: 40, volume: 80, title: Some("Battlefield".into()), ..Default::default() };
        let card = Entry { id: 0xF001, file: Some("DK/Fear Factory".into()), delay: 0xFFFF, switch: 1800, ..song.clone() };
        let hidden = Entry { id: 0xFE00, title: None, hidden: 1, no_pinch: 1, ..card.clone() };
        let list = vec![song, card, hidden];
        let bytes = write(&list).unwrap();
        assert_eq!(parse(&bytes).unwrap(), list);
        assert_eq!(usize::from(u16_at(&bytes, 8).unwrap()), bytes.len());
        // Each name once.
        assert_eq!(bytes.len(), 12 + 3 * 16 + "Battlefield\0DK/Fear Factory\0".len());
    }

    #[test]
    fn what_is_no_list_or_too_long_a_one_is_refused() {
        assert_eq!(parse(b"TLST"), None);
        assert_eq!(parse(b"TLST\0\0\xff\xff\0\0\0\x0c"), None);
        assert_eq!(parse(&[0; 64]), None);
        let long: Vec<Entry> = (0..300).map(|id| Entry { id, ..Default::default() }).collect();
        assert_eq!(write(&long), None);
    }
}
