//! The chat cleaner: what text a chat line, a name or a message may hold.
//!
//! The chat text cleaner (docs/chat-protocol.md §5), the same steps as Dolphin's
//! `Online::ChatText::Clean` and the server's `common::chat::clean_text`: applied to what is typed
//! before it is sent and to what arrives before it is shown.

pub const MAX_TEXT_BYTES: usize = 300;
pub const MAX_TEXT_CODE_POINTS: usize = 100;
pub const MAX_NAME_CODE_POINTS: usize = 32;

/// Step 2: controls, invisible and bidi formatting, variation selectors, fillers, private use, tags, planes 15-16, noncharacters.
fn is_removed(u: u32) -> bool {
    u <= 0x1f
        || (0x7f..=0x9f).contains(&u)
        || u == 0xad
        || u == 0x34f
        || u == 0x61c
        || u == 0x115f
        || u == 0x1160
        || u == 0x17b4
        || u == 0x17b5
        || (0x180b..=0x180f).contains(&u)
        || (0x200b..=0x200f).contains(&u)
        || (0x2028..=0x202e).contains(&u)
        || (0x2060..=0x206f).contains(&u)
        || u == 0x3164
        || (0xfe00..=0xfe0f).contains(&u)
        || u == 0xfeff
        || u == 0xffa0
        || (0xfff0..=0xfffb).contains(&u)
        || (0xe000..=0xf8ff).contains(&u)
        || (0x1d173..=0x1d17a).contains(&u)
        || (0xe0000..=0xe0fff).contains(&u)
        || u >= 0xf0000
        || (0xfdd0..=0xfdef).contains(&u)
        || (u & 0xfffe) == 0xfffe
}

/// Step 3's whitespace.
fn is_space(u: u32) -> bool {
    u == 0x20 || u == 0xa0 || u == 0x1680 || (0x2000..=0x200a).contains(&u) || u == 0x202f || u == 0x205f || u == 0x3000
}

/// Step 4's combining marks.
fn is_combining(u: u32) -> bool {
    (0x300..=0x36f).contains(&u)
        || (0x483..=0x489).contains(&u)
        || (0x591..=0x5bd).contains(&u)
        || (0x610..=0x61a).contains(&u)
        || (0x64b..=0x65f).contains(&u)
        || (0xe31..=0xe3a).contains(&u)
        || (0xe47..=0xe4e).contains(&u)
        || (0x1ab0..=0x1aff).contains(&u)
        || (0x1dc0..=0x1dff).contains(&u)
        || (0x20d0..=0x20ff).contains(&u)
        || (0x302a..=0x302f).contains(&u)
        || u == 0x3099
        || u == 0x309a
        || (0xfe20..=0xfe2f).contains(&u)
}

/// Cleans UTF-8 bytes from a peer; `None` when invalid or nothing is left.
pub fn clean_bytes(bytes: &[u8], max_code_points: usize) -> Option<String> {
    // `new TextDecoder("utf-8", { fatal: true })`: the same bytes are UTF-8 to both. (It also
    // drops a byte order mark at the start, which the cleaner removes anyway.)
    clean_text(std::str::from_utf8(bytes).ok()?, max_code_points)
}

/// Cleans a string. (A lone surrogate is refused too; a Rust string cannot hold one.)
pub fn clean_text(s: &str, max_code_points: usize) -> Option<String> {
    let mut cleaned: Vec<char> = Vec::new();
    let mut space = false;
    let mut marks = 0;
    for ch in s.chars() {
        let u = ch as u32;
        if is_removed(u) {
            continue;
        }
        if is_space(u) {
            space = true;
            marks = 0;
            continue;
        }
        if is_combining(u) {
            if marks >= 2 {
                continue;
            }
            marks += 1;
        } else {
            marks = 0;
        }
        if space && !cleaned.is_empty() {
            cleaned.push(' ');
        }
        space = false;
        cleaned.push(ch);
    }
    let mut out = String::new();
    let mut count = 0;
    let mut last = None;
    for ch in cleaned {
        if count >= max_code_points || out.len() + ch.len_utf8() > MAX_TEXT_BYTES {
            break;
        }
        out.push(ch);
        count += 1;
        last = Some(ch);
    }
    // A space the cut left at the end goes too, so cleaning twice changes nothing.
    if last == Some(' ') {
        out.pop();
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    //! The chat cleaner.
    use super::*;

    fn clean(s: &str) -> Option<String> {
        clean_text(s, MAX_TEXT_CODE_POINTS)
    }

    fn points(us: &[u32]) -> String {
        us.iter().map(|u| char::from_u32(*u).unwrap()).collect()
    }

    #[test]
    fn drops_invalid_utf_8() {
        let cases: [&[u8]; 7] = [
            &[0xc0, 0xaf],
            &[0xe0, 0x80, 0xaf],
            &[0xed, 0xa0, 0x80],
            &[0xf4, 0x90, 0x80, 0x80],
            &[0x6f, 0x6b, 0x20, 0xe3, 0x81],
            &[0xff],
            &[0x61, 0x80, 0x62],
        ];
        for c in cases {
            assert_eq!(clean_bytes(c, MAX_TEXT_CODE_POINTS), None);
        }
        // `cleanText("a\ud800b")` cannot be asked: a Rust string cannot hold a lone surrogate.
    }

    #[test]
    fn removes_controls_and_invisible_characters() {
        assert_eq!(clean("a\u{0}b\u{7}c\td\ne\u{7f}f\u{80}g\u{9f}h").as_deref(), Some("abcdefgh"));
        assert_eq!(clean("a\u{ad}\u{34f}\u{61c}\u{115f}\u{1160}\u{17b4}\u{17b5}\u{180b}\u{180f}b").as_deref(), Some("ab"));
        assert_eq!(clean("x\u{200b}\u{200f}\u{2028}\u{202e}\u{2060}\u{206f}y").as_deref(), Some("xy"));
        assert_eq!(clean("x\u{3164}\u{fe00}\u{fe0f}\u{feff}\u{ffa0}\u{fff0}\u{fffb}y").as_deref(), Some("xy"));
        let private = points(&[0xe000, 0xf8ff, 0x1d173, 0xe0001, 0xe0fff, 0xf0000, 0x10fffd]);
        assert_eq!(clean(&format!("x{private}y")).as_deref(), Some("xy"));
        let non = points(&[0xfdd0, 0xfdef, 0xfffe, 0xffff, 0x1fffe, 0x10ffff]);
        assert_eq!(clean(&format!("x{non}y")).as_deref(), Some("xy"));
        assert_eq!(clean("\u{200b}\u{feff}\u{202e}"), None);
        assert_eq!(clean(""), None);
    }

    #[test]
    fn collapses_whitespace_and_limits_combining_marks() {
        assert_eq!(clean("  a \u{a0}\u{3000} b\u{2003}\u{2003}c   ").as_deref(), Some("a b c"));
        assert_eq!(clean("a \u{200b} b").as_deref(), Some("a b"));
        assert_eq!(clean("\u{200b} a").as_deref(), Some("a"));
        assert_eq!(clean("e\u{301}\u{302}\u{303}\u{304}").as_deref(), Some("e\u{301}\u{302}"));
        assert_eq!(clean("e\u{301}\u{200b}\u{302}\u{303}").as_deref(), Some("e\u{301}\u{302}"));
        assert_eq!(clean("e\u{301}\u{302} \u{303}\u{304}\u{305}").as_deref(), Some("e\u{301}\u{302} \u{303}\u{304}"));
    }

    #[test]
    fn cuts_to_100_code_points_and_300_bytes_and_is_idempotent() {
        assert_eq!(clean(&format!("{} b", "a".repeat(99))), Some("a".repeat(99)));
        assert_eq!(clean(&"a".repeat(150)), Some("a".repeat(100)));
        assert_eq!(clean(&"\u{306d}".repeat(150)), Some("\u{306d}".repeat(100)));
        let emoji = clean(&"\u{1f600}".repeat(100)).unwrap();
        assert_eq!(emoji.len(), 300);
        assert_eq!(emoji.chars().count(), 75);
        for s in ["  hi  there ".to_string(), "e\u{301}\u{302}\u{303}".to_string(), format!("{} b", "a".repeat(99))] {
            assert_eq!(clean(&clean(&s).unwrap()), clean(&s));
        }
    }
}
