//! The skin preview's replay (docs/design/skins.md §3): a made-up .brep that the render Dolphin plays
//! with the comm file's `"preview": true` (Dolphin's ReplayPlayback.h). The game itself loads the
//! fighter, so its props, effects and flat or outlined looks (Game & Watch) are the game's own.
//!
//! It is a three-player time match on one stage: port 1 is the previewed fighter, walking along a
//! tape (stand, walk left, stand, walk right, stand); ports 2 and 3 are Mario and carry the "gone"
//! marker from the first frame, so the plugin takes them out of the match as it does a player who left (3-4 player
//! matches only, so three ports), and a time match goes on with one fighter left. A preview has no
//! recording's state: Dolphin's preview mode plays the local game's own (its init block, task order
//! and sync block) and never compares checksums, so only SETP's session is read.

use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde_json::json;
use std::io::Write;

/// The SESSION block (game-code/PPOnline/include/ppom.h, v13 size): what PlaybackSession reads.
pub const SESSION_SIZE: usize = 0x640;
const S_MODE: usize = 0x05;
const S_GAME: usize = 0x06;
const S_LAST_WINNER: usize = 0x07;
const S_STAGE: usize = 0x08;
const S_NUM_PLAYERS: usize = 0x0b;
const S_PLAYERS: usize = 0x0c;
const SP_SIZE: usize = 0x80;
const SP_PRESENT: usize = 0;
const SP_KIND: usize = 1;
const SP_COSTUME: usize = 2;
const SP_TEAM: usize = 3;
const S_TEAMS: usize = 0x210;
const S_RULES: usize = 0x220;
/// valid, style (0 time), stocks, time (minutes), damage ratio, team attack, pause.
const RULES: [u8; 7] = [1, 0, 3, 5, 10, 1, 1];
const NO_TEAM: u8 = 0xff;
/// The fighter of the ports taken out (Mario). Not the previewed one: a match of three Peaches hangs
/// at its first frame (the game jumps to 0x20), with two Marios beside her it plays.
const GONE_KIND: u8 = 0x00;
const MODE_DIRECT: u8 = 2;

const PAD_SIZE: usize = 0x40;
const PAD_STICK_X: usize = 0x30;
/// gfPadStatus +0x39: "GON", the player left (Session::GONE_MARKER).
const PAD_GONE: usize = 0x39;
const PLAYERS: usize = 3;
const FRAMES_PER_CHUNK: u32 = 60;
/// SETP start_frame: the frame of the session its first match frame is (120 in every recording).
const START_FRAME: u32 = 120;

const MAGIC: [u8; 8] = [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a];
const FLAG_DEFLATE: u32 = 1;
const FLAG_CRITICAL: u32 = 2;

/// Where the tape walks: (first frame, last frame + 1, stick X). Port 1 of a three-player match
/// starts at the right of the stages a preview plays on (PREVIEW_STAGES), facing the middle: it walks
/// left, then back as far, so it ends where it started and never walks off the stage (walking goes
/// over an edge), then turns to face left again, as it started, so that the video loops.
const WALK: [(u32, u32, i32); 3] = [(165, 245, -0x50), (275, 355, 0x50), (381, 384, -0x30)];
/// The tape's length (frames).
pub const PREVIEW_FRAMES: u32 = 400;
/// The part a preview video shows: from after GO! (the others are gone by frame 155) to the end.
pub const PREVIEW_CLIP_START: u32 = 155;
pub const PREVIEW_CLIP_END: u32 = PREVIEW_FRAMES - 2;
/// The stages a preview plays on (P+ ids): port 1 starts on the right of each, on the ground.
pub const PREVIEW_STAGES: [u16; 1] = [0x21];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewSetup {
    /// gmCharacterKind.
    pub kind: u8,
    /// The CSS costume index (Masquerade's slot).
    pub costume: u8,
    /// The game's stage id.
    pub stage: u16,
}

/// P1's stick on tape frame `f`: a short ramp into each walk, so it starts as a walk, not a dash.
pub fn walk_stick_x(f: u32) -> i32 {
    for (from, to, x) in WALK {
        if f >= from && f < to {
            let ramp = x.abs().min((f - from + 1) as i32 * 0x10);
            return if x < 0 { -ramp } else { ramp };
        }
    }
    0
}

fn walk_pad(f: u32) -> [u8; PAD_SIZE] {
    let mut pad = [0u8; PAD_SIZE];
    pad[PAD_STICK_X] = walk_stick_x(f) as i8 as u8;
    pad
}

fn gone_pad() -> [u8; PAD_SIZE] {
    let mut pad = [0u8; PAD_SIZE];
    pad[PAD_GONE..PAD_GONE + 3].copy_from_slice(b"GON");
    pad
}

/// The SESSION block of the preview's match (PlaybackSession checks every byte it takes).
pub fn preview_session(setup: PreviewSetup) -> Vec<u8> {
    let mut s = vec![0u8; SESSION_SIZE];
    s[S_MODE] = MODE_DIRECT;
    s[S_GAME] = 1;
    s[S_LAST_WINNER] = 0xff;
    s[S_STAGE..S_STAGE + 2].copy_from_slice(&setup.stage.to_be_bytes());
    s[S_NUM_PLAYERS] = PLAYERS as u8;
    for i in 0..4 {
        let p = S_PLAYERS + i * SP_SIZE;
        let playing = i < PLAYERS;
        s[p + SP_PRESENT] = u8::from(playing);
        // The others leave before the first frame.
        s[p + SP_KIND] = match i {
            0 => setup.kind,
            _ if playing => GONE_KIND,
            _ => 0xff,
        };
        s[p + SP_COSTUME] = if i == 0 { setup.costume } else { 0 };
        s[p + SP_TEAM] = NO_TEAM;
    }
    s[S_TEAMS] = 0;
    s[S_RULES..S_RULES + RULES.len()].copy_from_slice(&RULES);
    s
}

fn deflate(raw: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw).expect("deflating into memory");
    enc.finish().expect("deflating into memory")
}

fn chunk(kind: &[u8; 4], raw: &[u8], deflated: bool, critical: bool) -> Vec<u8> {
    let stored = if deflated { deflate(raw) } else { raw.to_vec() };
    let mut out = Vec::with_capacity(20 + stored.len());
    out.extend_from_slice(kind);
    let flags = (if deflated { FLAG_DEFLATE } else { 0 }) | (if critical { FLAG_CRITICAL } else { 0 });
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&stored).to_le_bytes());
    out.extend_from_slice(&stored);
    out
}

/// One FRMS chunk: its header, each port's pads (each XORed with the one before), zero checksums, no parts.
fn frames_chunk(first: u32, count: u32, pad_of: impl Fn(usize, u32) -> [u8; PAD_SIZE]) -> Vec<u8> {
    let mut raw = Vec::new();
    raw.extend_from_slice(&first.to_le_bytes());
    raw.extend_from_slice(&(count as u16).to_le_bytes());
    raw.push((1u8 << PLAYERS) - 1);
    raw.push(0);
    for port in 0..PLAYERS {
        let mut prev = [0u8; PAD_SIZE];
        for f in first..first + count {
            let cur = pad_of(port, f);
            for i in 0..PAD_SIZE {
                raw.push(if f == first { cur[i] } else { cur[i] ^ prev[i] });
            }
            prev = cur;
        }
    }
    raw.resize(raw.len() + 4 * count as usize + 2, 0);
    chunk(b"FRMS", &raw, true, true)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The preview's .brep.
pub fn build_preview_replay(setup: PreviewSetup) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&1u16.to_le_bytes()); // format 1.0
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    // (The uid: the same setup makes the same file, so a cached video's key is the file's bytes.)
    let mut uid = format!("skin{}.{}.{}", setup.kind, setup.costume, setup.stage).into_bytes();
    uid.resize(16, b'.');
    out.extend_from_slice(&uid[..16]);
    let info = json!({
        "v": 1,
        "mode": "preview",
        "stageId": setup.stage,
        "players": [{ "port": 1, "displayName": "", "characterId": setup.kind, "costume": setup.costume }],
    });
    let setp = json!({
        "v": 1,
        "start_frame": START_FRAME,
        "match_index": 0,
        "seed": 0x5eed,
        "ports": (1 << PLAYERS) - 1,
        "local_slot": 0,
        "host_slot": 0,
        "session": hex(&preview_session(setup)),
        "sync_task_order": false,
        "holds": [0, 0, 0, 0],
    });
    out.extend(chunk(b"INFO", info.to_string().as_bytes(), false, false));
    out.extend(chunk(b"SETP", setp.to_string().as_bytes(), false, true));
    let gone = gone_pad();
    let mut first = 0;
    while first < PREVIEW_FRAMES {
        let count = FRAMES_PER_CHUNK.min(PREVIEW_FRAMES - first);
        out.extend(frames_chunk(first, count, |port, f| if port == 0 { walk_pad(f) } else { gone }));
        first += FRAMES_PER_CHUNK;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::ZlibDecoder;
    use std::io::Read;

    struct Chunk {
        kind: String,
        flags: u32,
        raw: Vec<u8>,
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    fn chunks(file: &[u8]) -> Vec<Chunk> {
        assert_eq!(file[..8], MAGIC);
        assert_eq!(u16::from_le_bytes([file[8], file[9]]), 1);
        let mut out = Vec::new();
        let mut at = 32;
        while at < file.len() {
            let kind = String::from_utf8(file[at..at + 4].to_vec()).unwrap();
            let flags = u32_at(file, at + 4);
            let stored = u32_at(file, at + 8) as usize;
            let raw_len = u32_at(file, at + 12) as usize;
            let data = &file[at + 20..at + 20 + stored];
            assert_eq!(u32_at(file, at + 16), crc32fast::hash(data));
            let raw = if flags & 1 != 0 {
                let mut v = Vec::new();
                ZlibDecoder::new(data).read_to_end(&mut v).unwrap();
                v
            } else {
                data.to_vec()
            };
            assert_eq!(raw.len(), raw_len);
            out.push(Chunk { kind, flags, raw });
            at += 20 + stored;
        }
        out
    }

    const SETUP: PreviewSetup = PreviewSetup { kind: 0x14, costume: 2, stage: 0x21 };

    #[test]
    fn has_info_a_critical_setp_and_every_frame() {
        let list = chunks(&build_preview_replay(SETUP));
        let kinds: Vec<&str> = list.iter().map(|c| c.kind.as_str()).collect();
        assert_eq!(kinds, ["INFO", "SETP", "FRMS", "FRMS", "FRMS", "FRMS", "FRMS", "FRMS", "FRMS"]);
        assert_eq!(list[1].flags & 2, 2);
        let setp: serde_json::Value = serde_json::from_slice(&list[1].raw).unwrap();
        assert_eq!(setp["ports"], 7);
        assert_eq!(setp["local_slot"], 0);
        assert_eq!(setp["start_frame"], 120);
        assert_eq!(setp["session"], hex(&preview_session(SETUP)));
        let mut frames = 0;
        for c in &list[2..] {
            assert_eq!(u32_at(&c.raw, 0), frames);
            frames += u16::from_le_bytes([c.raw[4], c.raw[5]]) as u32;
        }
        assert_eq!(frames, PREVIEW_FRAMES);
    }

    #[test]
    fn fighter_in_port_1_and_the_others_gone() {
        let s = preview_session(SETUP);
        assert_eq!(u16::from_be_bytes([s[8], s[9]]), 0x21);
        assert_eq!(s[0x0b], 3);
        assert_eq!([s[0x0d], s[0x0e]], [0x14, 2]);
        assert_eq!([s[0x0c + 0x80 + 1], s[0x0c + 0x100 + 1]], [GONE_KIND, GONE_KIND]);
        assert_eq!(s[0x0c + 3 * 0x80], 0);
        assert_eq!([s[0x220], s[0x221]], [1, 0]);
        let list = chunks(&build_preview_replay(SETUP));
        let first = &list[2].raw;
        let count = u16::from_le_bytes([first[4], first[5]]) as usize;
        let port = |p: usize, f: usize| &first[8 + (p * count + f) * 0x40..8 + (p * count + f + 1) * 0x40];
        assert_eq!(&port(1, 0)[0x39..0x3c], b"GON");
        assert_eq!(&port(2, 0)[0x39..0x3c], b"GON");
        // (Later frames are XORed with the one before: the marker stays, so they're zero.)
        assert!(port(1, 1).iter().all(|&b| b == 0));
    }

    #[test]
    fn walks_there_and_back_as_far() {
        let sum: i32 = (0..PREVIEW_FRAMES).map(walk_stick_x).sum();
        assert!(sum.abs() <= 0x30 * 3);
        assert_eq!(walk_stick_x(0), 0);
        assert_eq!(walk_stick_x(PREVIEW_CLIP_START), 0);
        assert_eq!(walk_stick_x(165), -0x10);
        assert_eq!(walk_stick_x(200), -0x50);
    }

    #[test]
    fn same_setup_same_bytes() {
        assert_eq!(build_preview_replay(SETUP), build_preview_replay(SETUP));
    }
}
