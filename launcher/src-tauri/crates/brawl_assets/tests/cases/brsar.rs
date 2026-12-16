//! The sound archive (BRSAR, RWSD, SAWND): parsed, and sounds found by name and id.

use ppo_brawl_assets::formats::brsar::{
    build_brsar, file_groups, find_sound, find_sound_by_id, parse_brsar, read_brsar_file, sound_type,
    BrsarFilePosition, BrsarGroup, BrsarGroupItem, BuildBrsarFile, BuildBrsarGroup, BuildBrsarSound,
};
use ppo_brawl_assets::formats::dsp_adpcm::BYTES_PER_FRAME;
use ppo_brawl_assets::formats::rwsd::{
    build_rwsd, decode_rwsd_sound, parse_rwsd, wave_encoding, BuildRwsdChannel, BuildRwsdEntry, BuildRwsdWave,
    BuiltRwsd,
};
use ppo_brawl_assets::formats::sawnd::{build_sawnd, parse_sawnd, sawnd_file, sawnd_path};
use ppo_brawl_assets::js::read_u32be;

// Synthetic sound data only: hand-made ADPCM frames and PCM16 ramps, no game audio.

/// Zero-predictor ADPCM frames whose decoded samples are `nibble << scale`.
pub fn adpcm_frames(nibble_rows: &[[i32; 14]], scale_exp: u8) -> Vec<u8> {
    let mut out = vec![0u8; nibble_rows.len() * BYTES_PER_FRAME as usize];
    for (f, row) in nibble_rows.iter().enumerate() {
        out[f * 8] = scale_exp;
        for i in (0..14).step_by(2) {
            out[f * 8 + 1 + i / 2] = (((row[i] & 0xf) << 4) | (row[i + 1] & 0xf)) as u8;
        }
    }
    out
}

pub fn pcm16_be(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|s| s.to_be_bytes()).collect()
}

const ROW_A: [i32; 14] = [1, 2, 3, 4, 5, 6, 7, -1, -2, -3, -4, -5, -6, -7];
const ROW_B: [i32; 14] = [7, 7, 7, 7, 7, 7, 7, -8, -8, -8, -8, -8, -8, -8];
const COEFS: [i16; 16] = [0; 16];

fn make_rwsd(rows_for_adpcm: &[[i32; 14]]) -> BuiltRwsd {
    build_rwsd(
        &[
            BuildRwsdEntry { wave_index: 1, ..Default::default() }, // entry 0: the stereo PCM16 wave
            BuildRwsdEntry { wave_index: 0, pitch: Some(2.0), ..Default::default() }, // entry 1: the ADPCM wave, an octave up
        ],
        &[
            BuildRwsdWave {
                encoding: wave_encoding::ADPCM,
                sample_rate: 22050,
                sample_count: rows_for_adpcm.len() as u64 * 14 - 3,
                channels: vec![BuildRwsdChannel {
                    data: adpcm_frames(rows_for_adpcm, 4),
                    coefs: Some(COEFS.to_vec()),
                    ..Default::default()
                }],
                ..Default::default()
            },
            BuildRwsdWave {
                encoding: wave_encoding::PCM16,
                sample_rate: 32000,
                sample_count: 4,
                channels: vec![
                    BuildRwsdChannel { data: pcm16_be(&[0, 100, 200, 300]), ..Default::default() },
                    BuildRwsdChannel { data: pcm16_be(&[-1, -2, -3, -4]), ..Default::default() },
                ],
                ..Default::default()
            },
        ],
    )
}

struct Fixture {
    fox: BuiltRwsd,
    other: BuiltRwsd,
    archive: Vec<u8>,
}

fn fixture() -> Fixture {
    let fox = make_rwsd(&[ROW_A, ROW_B]);
    let other = build_rwsd(
        &[BuildRwsdEntry { wave_index: 0, ..Default::default() }],
        &[BuildRwsdWave {
            encoding: wave_encoding::PCM8,
            sample_rate: 8000,
            sample_count: 3,
            channels: vec![BuildRwsdChannel { data: vec![1, 2, 3], ..Default::default() }],
            ..Default::default()
        }],
    );
    let sound = |name: &str, file_id: i32, index: i32, sound_type: Option<u32>| BuildBrsarSound {
        name: name.to_string(),
        file_id,
        index,
        sound_type,
        volume: None,
    };
    let archive = build_brsar(
        &[
            sound("snd_se_common_test", 1, 0, None),
            sound("snd_se_fox_pcm", 0, 0, None),
            sound("snd_se_fox_adpcm", 0, 1, None),
            sound("snd_seq_test", 1, 0, Some(sound_type::SEQUENCE)),
        ],
        &[
            BuildBrsarGroup {
                name: "snd_group_common".to_string(),
                files: vec![BuildBrsarFile {
                    file_id: 1,
                    header: other.header.clone(),
                    wave_data: other.wave_data.clone(),
                }],
            },
            BuildBrsarGroup {
                name: "snd_group_fox".to_string(),
                files: vec![BuildBrsarFile { file_id: 0, header: fox.header.clone(), wave_data: fox.wave_data.clone() }],
            },
        ],
    );
    Fixture { fox, other, archive }
}

fn scaled(rows: &[[i32; 14]]) -> Vec<i16> {
    rows.iter().flatten().take(25).map(|n| (n * 16) as i16).collect()
}

#[test]
fn reads_names_sounds_files_and_groups() {
    let fx = fixture();
    let b = parse_brsar(&fx.archive).unwrap();
    let names: Vec<&str> = b.sounds.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["snd_se_common_test", "snd_se_fox_pcm", "snd_se_fox_adpcm", "snd_seq_test"]);
    let s = find_sound(&b, "snd_se_fox_adpcm").unwrap();
    assert_eq!((s.id, s.file_id, s.index, s.sound_type), (2, 0, 1, sound_type::WAVE));
    assert_eq!(find_sound_by_id(&b, 3).map(|s| s.sound_type), Some(sound_type::SEQUENCE));
    assert!(find_sound(&b, "nope").is_none());
    let groups: Vec<Option<&str>> = b.groups.iter().map(|g| g.name.as_deref()).collect();
    assert_eq!(groups, [Some("snd_group_common"), Some("snd_group_fox")]);
    assert_eq!(b.files[0].positions, [BrsarFilePosition { group_id: 1, index: 0 }]);
    let of_file: Vec<Option<&str>> = file_groups(&b, 0).iter().map(|g| g.name.as_deref()).collect();
    assert_eq!(of_file, [Some("snd_group_fox")]);
    let item = b.groups[1].items[0];
    assert_eq!((item.file_id, item.header_offset, item.data_offset), (0, 0, 0));
}

#[test]
fn finds_a_files_header_and_wave_data_and_decodes_its_entries() {
    let fx = fixture();
    let b = parse_brsar(&fx.archive).unwrap();
    let data = read_brsar_file(&fx.archive, &b, 0).unwrap().unwrap();
    assert_eq!(data.group_id, 1);
    assert_eq!(data.header[..fx.fox.header.len()], fx.fox.header[..]);
    let rwsd = parse_rwsd(&data.header).unwrap();
    assert_eq!(rwsd.version, 0x0102);
    assert_eq!(rwsd.entries.len(), 2);
    let waves: Vec<(u32, u32, u64, usize)> =
        rwsd.waves.iter().map(|w| (w.encoding, w.sample_rate, w.sample_count, w.channels.len())).collect();
    assert_eq!(waves, [(wave_encoding::ADPCM, 22050, 25, 1), (wave_encoding::PCM16, 32000, 4, 2)]);

    let pcm = decode_rwsd_sound(&rwsd, &data.wave_data, 0).unwrap();
    assert_eq!(pcm.sample_rate, 32000.0);
    assert_eq!(pcm.channels, [vec![0, 100, 200, 300], vec![-1, -2, -3, -4]]);

    let adpcm = decode_rwsd_sound(&rwsd, &data.wave_data, 1).unwrap();
    assert_eq!(adpcm.sample_rate, 44100.0); // the entry's pitch of 2
    assert_eq!(adpcm.channels[0], scaled(&[ROW_A, ROW_B]));

    let one = read_brsar_file(&fx.archive, &b, 1).unwrap().unwrap();
    let pcm8 = decode_rwsd_sound(&parse_rwsd(&one.header).unwrap(), &one.wave_data, 0).unwrap();
    assert_eq!(pcm8.channels[0], [256, 512, 768]);
    let err = decode_rwsd_sound(&rwsd, &data.wave_data, 5).unwrap_err();
    assert!(err.message.contains("no entry 5"), "{}", err.message);
}

#[test]
fn reads_a_group_replacement_sawnd_with_padded_headers() {
    let fx = fixture();
    let b = parse_brsar(&fx.archive).unwrap();
    assert_eq!(sawnd_path(1), "sfx/001.sawnd");
    assert_eq!(sawnd_path(0xd5), "sfx/0D5.sawnd");
    let replaced = make_rwsd(&[ROW_B, ROW_A]);
    let sawnd = build_sawnd(1, &[(0, &replaced.header, &replaced.wave_data)]);
    assert_eq!(read_u32be(&sawnd, 1).unwrap(), 8); // group index + 7
    let parsed = parse_sawnd(&sawnd, &b.groups[1]).unwrap();
    let data = sawnd_file(&parsed, 1, 0).unwrap();
    let adpcm = decode_rwsd_sound(&parse_rwsd(&data.header).unwrap(), &data.wave_data, 1).unwrap();
    assert_eq!(adpcm.channels[0], scaled(&[ROW_B, ROW_A]));

    // Two files, the first header padded past its NW4R length.
    let group = BrsarGroup {
        id: 0,
        items: vec![
            BrsarGroupItem { file_id: 4, ..Default::default() },
            BrsarGroupItem { file_id: 9, ..Default::default() },
        ],
        ..Default::default()
    };
    let mut padded = replaced.header.clone();
    padded.extend([0u8; 32]);
    let two = parse_sawnd(
        &build_sawnd(0, &[(4, &padded, &replaced.wave_data), (9, &fx.other.header, &fx.other.wave_data)]),
        &group,
    )
    .unwrap();
    let lengths: Vec<usize> = two.files.iter().map(|f| f.header.len()).collect();
    assert_eq!(lengths, [replaced.header.len(), fx.other.header.len()]);
    assert_eq!(two.files[1].wave_data, fx.other.wave_data);
    let err = parse_sawnd(
        &build_sawnd(0, &[(5, &fx.other.header, &fx.other.wave_data), (9, &fx.other.header, &fx.other.wave_data)]),
        &group,
    )
    .unwrap_err();
    assert!(err.message.contains("file 0 is 5"), "{}", err.message);
}

#[test]
fn rejects_what_it_cannot_read() {
    let fx = fixture();
    let err = parse_brsar(b"not a sound archive at all, really not one").unwrap_err();
    assert!(err.message.contains("not an RSAR"), "{}", err.message);
    let mut v13 = fx.fox.header.clone();
    v13[6..8].copy_from_slice(&0x0103u16.to_be_bytes());
    let err = parse_rwsd(&v13).unwrap_err();
    assert!(err.message.contains("not supported"), "{}", err.message);
}
