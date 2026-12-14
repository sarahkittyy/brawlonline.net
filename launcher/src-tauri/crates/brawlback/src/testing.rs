//! Helpers for this crate's tests (testing.ts): a Brawl save with name tags. (`makeZip` and the stand-in
//! server come with the ports that use them.)

/// One name tag of `save_with_tags`.
#[derive(Debug, Clone, Default)]
pub struct TagSpec {
    pub name: String,
    pub rumble: bool,
    pub tap_jump: bool,
}

impl TagSpec {
    pub fn named(name: &str) -> Self {
        TagSpec { name: name.into(), ..Default::default() }
    }
}

/// A Brawl save's autosv0.bin with these name tags (name, rumble, tap jump), from record `first` on.
pub fn save_with_tags(tags: &[TagSpec], first: usize) -> Vec<u8> {
    let mut save = vec![0u8; 0xc680];
    for (i, tag) in tags.iter().enumerate() {
        let at = 0x3dd8 + (first + i) * 0x124;
        // `character.charCodeAt(0)` of each code point: its first UTF-16 unit.
        for (n, c) in tag.name.chars().enumerate() {
            let mut units = [0u16; 2];
            let unit = c.encode_utf16(&mut units)[0];
            save[at + n * 2..at + n * 2 + 2].copy_from_slice(&unit.to_be_bytes());
        }
        save[at + 0x0c] = if tag.rumble { 1 } else { 0 };
        // GameCube: L R Z, the three taunts, A B C-stick Y X, then the flags (P+'s "controls set", tap jump).
        let gc = [3, 3, 4, 0x0a, 0x0b, 0x0c, 0, 1, 5, 2, 2, 0x70 | if tag.tap_jump { 0x80 } else { 0 }];
        save[at + 0x14..at + 0x14 + 12].copy_from_slice(&gc);
        // Wii Remote, Nunchuk, Classic Controller.
        save[at + 0x20..at + 0x28].copy_from_slice(&[1, 0, 5, 9, 3, 4, 2, 4]);
        save[at + 0x28..at + 0x34].copy_from_slice(&[0x0a, 0x0c, 0x0b, 0, 1, 4, 3, 2, 2, 4, 3, 0]);
        save[at + 0x34..at + 0x41].copy_from_slice(&[3, 3, 4, 4, 0x0a, 0x0b, 0x0c, 0, 1, 5, 2, 2, 0]);
    }
    save
}
