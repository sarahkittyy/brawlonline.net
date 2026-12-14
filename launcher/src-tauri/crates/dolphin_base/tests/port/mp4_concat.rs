//! launcher/src/dolphin/mp4_concat.test.ts, and tests/golden/mp4.json.

use crate::support::{assert_json, golden, sha256_hex, TempDir};
use ppo_dolphin_base::js::json_stringify;
use ppo_dolphin_base::mp4_concat::{concat_mp4, describe_mp4, Mp4Edit, Mp4TrackDescription};
use ppo_dolphin_base::DolphinError;
use serde_json::{json, Value};

// A small MP4 as our render Dolphins write them: a video track (B-frames: composition offsets, an
// edit list starting after the encoder's delay) and an AAC track (an edit list skipping the
// encoder's priming and hiding its padding). Sample bytes are their index, so a join's order shows.

fn be32(xs: &[i64]) -> Vec<u8> {
    xs.iter().flat_map(|&x| (x as i32).to_be_bytes()).collect()
}

fn mp4_box(kind: &str, parts: &[Vec<u8>]) -> Vec<u8> {
    let body = parts.concat();
    [be32(&[8 + body.len() as i64]), kind.as_bytes().to_vec(), body].concat()
}

fn full(kind: &str, parts: &[Vec<u8>]) -> Vec<u8> {
    let mut all = vec![be32(&[0])];
    all.extend_from_slice(parts);
    mp4_box(kind, &all)
}

struct TrackSpec {
    handler: &'static str,
    timescale: i64,
    deltas: Vec<i64>,
    ctos: Option<Vec<i64>>,
    /// Edit: shown duration (movie timescale) and media start.
    edit: Option<(f64, i64)>,
    entry: &'static str,
    /// A byte per sample: what it holds.
    bytes: Vec<u8>,
}

fn mp4(tracks: &[TrackSpec]) -> Vec<u8> {
    let movie_timescale = 1000;
    let ftyp = mp4_box("ftyp", &[b"isom".to_vec(), be32(&[512]), b"isomavc1".to_vec()]);
    let build = |offsets: &[Vec<i64>]| {
        let mut parts = vec![full("mvhd", &[be32(&[0, 0, movie_timescale, 1000]), vec![0; 80]])];
        for (ti, t) in tracks.iter().enumerate() {
            let mut trak = vec![full("tkhd", &[be32(&[0, 0, ti as i64 + 1, 0, 1000]), vec![0; 60]])];
            if let Some((shown, start)) = t.edit {
                // (`x | 0`: the test's 66.67 is written as 66.)
                trak.push(mp4_box("edts", &[full("elst", &[be32(&[1, shown as i64, start]), vec![0, 1, 0, 0]])]));
            }
            let mut stbl = vec![
                full("stsd", &[be32(&[1]), mp4_box(t.entry, &[vec![0; 8]])]),
                full("stts", &[be32(&[t.deltas.len() as i64]), t.deltas.iter().flat_map(|&d| be32(&[1, d])).collect()]),
            ];
            if let Some(ctos) = &t.ctos {
                stbl.push(full("ctts", &[be32(&[ctos.len() as i64]), ctos.iter().flat_map(|&c| be32(&[1, c])).collect()]));
            }
            stbl.push(full("stsc", &[be32(&[1, 1, 1, 1])]));
            stbl.push(full("stsz", &[be32(&[0, t.bytes.len() as i64]), t.bytes.iter().flat_map(|_| be32(&[1])).collect()]));
            stbl.push(full("stco", &[be32(&[offsets[ti].len() as i64]), be32(&offsets[ti])]));
            trak.push(mp4_box(
                "mdia",
                &[
                    full("mdhd", &[be32(&[0, 0, t.timescale, t.deltas.iter().sum()]), be32(&[0])]),
                    full("hdlr", &[be32(&[0]), t.handler.as_bytes().to_vec(), vec![0; 13]]),
                    mp4_box("minf", &[mp4_box("stbl", &stbl)]),
                ],
            ));
            parts.push(mp4_box("trak", &trak));
        }
        mp4_box("moov", &parts)
    };
    // mdat first (as Media Foundation writes them): its offsets don't depend on the moov.
    let mut at = ftyp.len() as i64 + 8;
    let offsets: Vec<Vec<i64>> = tracks
        .iter()
        .map(|t| {
            t.bytes
                .iter()
                .map(|_| {
                    at += 1;
                    at - 1
                })
                .collect()
        })
        .collect();
    let mdat = mp4_box("mdat", &[tracks.iter().flat_map(|t| t.bytes.clone()).collect()]);
    [ftyp, mdat, build(&offsets)].concat()
}

/// A piece: 4 video frames (delay 2 ticks, the last decode duration short as FFmpeg writes it) and 3 AAC frames.
fn piece(tag: u8, video_entry: &'static str) -> Vec<u8> {
    mp4(&[
        TrackSpec {
            handler: "vide",
            timescale: 60,
            deltas: vec![1, 1, 1, 0],
            ctos: Some(vec![2, 4, 2, 2]),
            edit: Some((4.0 * (1000.0 / 60.0), 2)),
            entry: video_entry,
            bytes: vec![tag, tag + 1, tag + 2, tag + 3],
        },
        TrackSpec {
            handler: "soun",
            timescale: 48000,
            deltas: vec![1024, 1024, 1024],
            // Priming 1024 (the first frame), shown 1.5 frames: the rest is padding.
            edit: Some((32.0, 1024)),
            ctos: None,
            entry: "mp4a",
            bytes: vec![tag + 10, tag + 11, tag + 12],
        },
    ])
}

fn index_of(data: &[u8], what: &str) -> Option<usize> {
    data.windows(what.len()).position(|w| w == what.as_bytes())
}

fn edit(duration: f64, media_time: f64) -> Mp4Edit {
    Mp4Edit { duration: duration.into(), media_time: media_time.into() }
}

#[tokio::test]
async fn joins_pieces_into_one_movie_video_back_to_back_audio_without_the_later_pieces_priming() {
    let dir = TempDir::new("mp4-concat-");
    let files = vec![dir.join(&["a.mp4"]), dir.join(&["b.mp4"])];
    std::fs::write(&files[0], piece(0, "avc1")).unwrap();
    std::fs::write(&files[1], piece(100, "avc1")).unwrap();
    let out = dir.join(&["out.mp4"]);
    concat_mp4(&files, &out).await.unwrap();

    let tracks = describe_mp4(&out).await.unwrap();
    let (video, audio) = (&tracks[0], &tracks[1]);
    // Video: every frame; each piece lasts its 4 frames shown (its last decode duration made up).
    assert_eq!((video.handler.as_str(), video.samples, video.duration.get()), ("vide", 8, 8.0));
    assert_eq!(video.edits, vec![edit((8.0 * (1000.0 / 60.0) as f64).round(), 2.0)]);
    // Audio: the first piece's priming stays (the edit list skips it), the second's is dropped,
    // and each piece ends where its edit list did (1.5 frames shown: its last frame shortened).
    assert_eq!((audio.handler.as_str(), audio.samples, audio.duration.get()), ("soun", 3 + 2, 1024.0 + 1536.0 + 1536.0));
    assert_eq!(audio.edits, vec![edit(64.0, 1024.0)]);

    // Samples are copied in decode order, both tracks interleaved by time.
    let data = std::fs::read(&out).unwrap();
    let mdat = index_of(&data, "mdat").unwrap();
    let bytes = &data[mdat + 12..];
    let video_bytes: Vec<u8> = bytes.iter().copied().filter(|&b| b < 10 || (100..110).contains(&b)).collect();
    assert_eq!(video_bytes, vec![0, 1, 2, 3, 100, 101, 102, 103]);
    let mut audio_bytes: Vec<u8> = bytes.iter().copied().filter(|&b| (10..100).contains(&b) || b >= 110).collect();
    audio_bytes.sort();
    assert_eq!(audio_bytes, vec![10, 11, 12, 111, 112]);
}

#[tokio::test]
async fn gives_a_piece_of_another_encoder_its_own_sample_description() {
    let dir = TempDir::new("mp4-concat-");
    let files = vec![dir.join(&["a.mp4"]), dir.join(&["b.mp4"])];
    std::fs::write(&files[0], piece(0, "avc1")).unwrap();
    std::fs::write(&files[1], piece(100, "avc3")).unwrap();
    let out = dir.join(&["out.mp4"]);
    concat_mp4(&files, &out).await.unwrap();
    let data = std::fs::read(&out).unwrap();
    assert!(index_of(&data, "avc1").unwrap() > 0);
    assert!(index_of(&data, "avc3").unwrap() > 0);
    let tracks: Vec<Mp4TrackDescription> = describe_mp4(&out).await.unwrap();
    assert_eq!(tracks[0].samples, 8);
}

#[tokio::test]
async fn refuses_pieces_with_other_tracks() {
    let dir = TempDir::new("mp4-concat-");
    let files = vec![dir.join(&["a.mp4"]), dir.join(&["b.mp4"])];
    std::fs::write(&files[0], piece(0, "avc1")).unwrap();
    std::fs::write(
        &files[1],
        mp4(&[TrackSpec { handler: "vide", timescale: 60, deltas: vec![1], ctos: None, edit: None, entry: "avc1", bytes: vec![1] }]),
    )
    .unwrap();
    let err = concat_mp4(&files, &dir.join(&["out.mp4"])).await.unwrap_err();
    assert!(err.message.contains("tracks"), "{err}");
}

// The golden file: the TypeScript's answers for the same files.

fn unhex(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn failure(dir: &TempDir, err: &DolphinError) -> Value {
    // (The folder as the files' names have it: `path.join`'s separators.)
    let name = dir.join(&["x"]);
    let folder = &name[..name.len() - 1];
    json!({ "message": err.message.replace(folder, "<DIR>/"), "code": err.code })
}

fn tracks_json(tracks: &[Mp4TrackDescription]) -> Value {
    serde_json::from_str(&json_stringify(&tracks)).unwrap()
}

async fn describe(dir: &TempDir, file: &str) -> Value {
    match describe_mp4(file).await {
        Ok(tracks) => json!({ "tracks": tracks_json(&tracks) }),
        Err(err) => json!({ "error": failure(dir, &err) }),
    }
}

/// What joining gives: the file (its hash, size and tracks), or the error and what it left behind.
async fn join(dir: &TempDir, parts: &[String]) -> Value {
    let out = dir.join(&["out.mp4"]);
    let _ = std::fs::remove_file(&out);
    match concat_mp4(parts, &out).await {
        Ok(()) => {
            let data = std::fs::read(&out).unwrap();
            json!({ "sha256": sha256_hex(&data), "size": data.len(), "tracks": tracks_json(&describe_mp4(&out).await.unwrap()) })
        }
        Err(err) => {
            let left = std::fs::read(&out).ok().map(|left| json!({ "sha256": sha256_hex(&left), "size": left.len() }));
            json!({ "error": failure(dir, &err), "left": left })
        }
    }
}

struct Pool {
    dir: TempDir,
    files: Vec<Vec<u8>>,
}

impl Pool {
    fn new(g: &Value) -> Self {
        let dir = TempDir::new("mp4-golden-");
        let files: Vec<Vec<u8>> = g["files"].as_array().unwrap().iter().map(|f| unhex(f.as_str().unwrap())).collect();
        for (i, data) in files.iter().enumerate() {
            std::fs::write(dir.join(&[&format!("f{i}.mp4")]), data).unwrap();
        }
        Self { dir, files }
    }

    fn name(&self, i: u64) -> String {
        self.dir.join(&[&format!("f{i}.mp4")])
    }
}

#[tokio::test]
async fn golden_described_files() {
    let g = golden("mp4");
    let pool = Pool::new(&g);
    let described = g["described"].as_array().unwrap();
    assert_eq!(described.len(), pool.files.len());
    for (i, expected) in described.iter().enumerate() {
        assert_eq!(&describe(&pool.dir, &pool.name(i as u64)).await, expected, "file {i}");
    }
}

#[tokio::test]
async fn golden_joins() {
    let g = golden("mp4");
    let pool = Pool::new(&g);
    let joins = g["joins"].as_array().unwrap();
    assert!(joins.len() > 150);
    let mut joined = 0;
    for (i, case) in joins.iter().enumerate() {
        let parts: Vec<String> = case["parts"].as_array().unwrap().iter().map(|p| pool.name(p.as_u64().unwrap())).collect();
        let out = join(&pool.dir, &parts).await;
        assert_json(&out, &case["out"], format!("join {i} of {}", case["parts"]));
        joined += usize::from(out.get("sha256").is_some());
    }
    assert!(joined > 100, "{joined}");
}

/// The golden script's long piece: one video track of `n` one-byte samples in one chunk.
fn long_piece(n: i64, tag: u8) -> Vec<u8> {
    let text = |s: &str| s.as_bytes().to_vec();
    let ftyp = mp4_box("ftyp", &[text("isom"), be32(&[512]), text("isomavc1")]);
    let moov = |offset: i64| {
        mp4_box(
            "moov",
            &[
                full("mvhd", &[be32(&[0, 0, 1000, 1000]), vec![0; 80]]),
                mp4_box(
                    "trak",
                    &[
                        full("tkhd", &[be32(&[0, 0, 1, 0, 1000]), vec![0; 60]]),
                        mp4_box(
                            "mdia",
                            &[
                                full("mdhd", &[be32(&[0, 0, 60, n]), be32(&[0])]),
                                full("hdlr", &[be32(&[0]), text("vide"), vec![0; 12], text("ab\0\0")]),
                                mp4_box(
                                    "minf",
                                    &[
                                        full("vmhd", &[be32(&[0, 0])]),
                                        mp4_box(
                                            "stbl",
                                            &[
                                                full("stsd", &[be32(&[1]), mp4_box("avc1", &[vec![0; 8]])]),
                                                full("stts", &[be32(&[1, n, 1])]),
                                                full("stsc", &[be32(&[1, 1, n, 1])]),
                                                full("stsz", &[be32(&[1, n])]),
                                                full("stco", &[be32(&[1, offset])]),
                                            ],
                                        ),
                                    ],
                                ),
                            ],
                        ),
                    ],
                ),
            ],
        )
    };
    let size = moov(0).len() as i64;
    let data = vec![tag; (n + (4 - n % 4) % 4) as usize];
    [ftyp.clone(), moov(ftyp.len() as i64 + size + 8), mp4_box("mdat", &[data])].concat()
}

/// Pieces with a track whose timescale is 0: its samples' times are NaN and Infinity, so the
/// original's `order.sort((a, b) => a.time - b.time || a.track - b.track)` is no order and the
/// mdat's order is V8's TimSort's (mp4.json's `nanTimes`: the files and the joined file).
#[tokio::test]
async fn golden_samples_whose_times_are_nan() {
    let g = golden("mp4");
    let dir = TempDir::new("mp4-nan-");
    let cases = g["nanTimes"].as_array().unwrap();
    assert_eq!(cases.len(), 8);
    for (i, case) in cases.iter().enumerate() {
        let parts: Vec<String> = case["files"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(k, hex)| {
                let file = dir.join(&[&format!("nan-{i}-{k}.mp4")]);
                std::fs::write(&file, unhex(hex.as_str().unwrap())).unwrap();
                file
            })
            .collect();
        let out = join(&dir, &parts).await;
        assert_json(&out, &case["out"], format!("nanTimes {i}: {}", case["pieces"]));
        for p in parts {
            std::fs::remove_file(p).unwrap();
        }
    }
}

/// A piece's samples, and a joined track's, past what the original's stack holds as a call's
/// arguments: "Maximum call stack size exceeded", nothing written (mp4.json's `long`).
#[tokio::test]
async fn golden_long_pieces() {
    let g = golden("mp4");
    let dir = TempDir::new("mp4-long-");
    for (i, case) in g["long"].as_array().unwrap().iter().enumerate() {
        let parts: Vec<String> = case["samples"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .map(|(k, n)| {
                let n = n.as_i64().unwrap();
                let file = dir.join(&[&format!("long-{n}-{}.mp4", 7 * k)]);
                std::fs::write(&file, long_piece(n, 7 * k as u8)).unwrap();
                file
            })
            .collect();
        let mut out = join(&dir, &parts).await;
        // (By its hash and size: its tracks' lists are long.)
        out.as_object_mut().unwrap().shift_remove("tracks");
        assert_json(&out, &case["out"], format!("long {i}: {}", case["samples"]));
        for p in parts {
            std::fs::remove_file(p).unwrap();
        }
    }
}

#[tokio::test]
async fn golden_damaged_files() {
    let g = golden("mp4");
    let pool = Pool::new(&g);
    let mutations = g["mutations"].as_array().unwrap();
    assert!(mutations.len() > 400);
    let damaged = pool.dir.join(&["damaged.mp4"]);
    for (i, case) in mutations.iter().enumerate() {
        let base = case["base"].as_u64().unwrap();
        let mut data = pool.files[base as usize].clone();
        for patch in case["patches"].as_array().unwrap() {
            data[patch[0].as_u64().unwrap() as usize] = patch[1].as_u64().unwrap() as u8;
        }
        if let Some(cut) = case["cut"].as_u64() {
            data.truncate(cut as usize);
        }
        std::fs::write(&damaged, &data).unwrap();
        let what = format!("damaged {i}: file {base}, {} cut {}", case["patches"], case["cut"]);
        assert_json(&describe(&pool.dir, &damaged).await, &case["described"], format!("{what}"));
        assert_json(&join(&pool.dir, &[damaged.clone()]).await, &case["alone"], format!("{what}, alone"));
        assert_json(&join(&pool.dir, &[pool.name(base), damaged.clone()]).await, &case["after"], format!("{what}, after"));
        assert_json(&join(&pool.dir, &[damaged.clone(), pool.name(base)]).await, &case["before"], format!("{what}, before"));
    }
}
