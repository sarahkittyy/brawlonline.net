//! formats/dsp_adpcm, rwsd, brsar, sawnd and wav against tests/golden/sound.json.

use ppo_brawl_assets::formats::brsar::{
    file_groups, find_sound, find_sound_by_id, parse_brsar, read_brsar_file, Brsar, BrsarFileData, BrsarGroup,
    BrsarGroupItem,
};
use ppo_brawl_assets::formats::dsp_adpcm::{
    adpcm_byte_length, decode_dsp_adpcm, decode_pcm16_be, decode_pcm8, nibbles_to_samples, samples_to_nibbles,
};
use ppo_brawl_assets::formats::rwsd::{decode_rwsd_sound, decode_rwsd_wave, parse_rwsd, Rwsd, RwsdWave};
use ppo_brawl_assets::formats::sawnd::{parse_sawnd, sawnd_file, sawnd_path};
use ppo_brawl_assets::wav::{decode_wav, encode_wav};
use ppo_brawl_assets::Result;
use serde_json::{json, Value};

use crate::common::{self, digest, i16s, num, Fixtures};

fn attempt(r: Result<Value>) -> Value {
    match r {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": e.message }),
    }
}

fn wave_json(w: &RwsdWave) -> Value {
    json!({
        "encoding": w.encoding,
        "looped": w.looped,
        "sampleRate": w.sample_rate,
        "loopStart": w.loop_start,
        "sampleCount": w.sample_count,
        "dataLocation": w.data_location,
        "channels": w.channels.iter().map(|c| json!({
            "dataOffset": c.data_offset,
            "coefs": c.coefs,
            "hist1": c.hist1,
            "hist2": c.hist2,
        })).collect::<Vec<_>>(),
    })
}

pub fn rwsd_json(r: &Rwsd) -> Value {
    json!({
        "version": r.version,
        "entries": r.entries.iter().map(|e| {
            let mut v = json!({
                "pitch": num(e.pitch as f64),
                "tracks": e.tracks.iter().map(|t| t.iter().map(|ev| json!({
                    "position": num(ev.position as f64),
                    "length": num(ev.length as f64),
                    "noteIndex": ev.note_index,
                })).collect::<Vec<_>>()).collect::<Vec<_>>(),
                "notes": e.notes.iter().map(|n| json!({
                    "waveIndex": n.wave_index,
                    "originalKey": n.original_key,
                    "volume": n.volume,
                    "pan": n.pan,
                    "pitch": num(n.pitch as f64),
                })).collect::<Vec<_>>(),
            });
            if let Some(pan) = e.pan {
                v["pan"] = json!(pan);
            }
            v
        }).collect::<Vec<_>>(),
        "waves": r.waves.iter().map(wave_json).collect::<Vec<_>>(),
    })
}

fn sounds(header: &[u8], wave_data: &[u8]) -> Result<Value> {
    let rwsd = parse_rwsd(header)?;
    let waves: Vec<Value> = rwsd
        .waves
        .iter()
        .map(|w| attempt(decode_rwsd_wave(w, wave_data).map(|c| Value::Array(c.iter().map(|c| i16s(c)).collect()))))
        .collect();
    let sounds: Vec<Value> = [-1, 0, 1, 2, 3, 4, 5]
        .iter()
        .map(|&i| {
            attempt(decode_rwsd_sound(&rwsd, wave_data, i).map(|s| {
                json!({
                    "sampleRate": num(s.sample_rate),
                    "channels": s.channels.iter().map(|c| i16s(c)).collect::<Vec<_>>(),
                    "waveIndex": s.wave_index,
                    "wave": wave_json(&s.wave),
                    "noteEvents": s.note_events,
                })
            }))
        })
        .collect();
    Ok(json!({ "rwsd": rwsd_json(&rwsd), "waves": waves, "sounds": sounds }))
}

pub fn brsar_json(b: &Brsar) -> Value {
    json!({
        "version": b.version,
        "sounds": b.sounds.iter().map(|s| json!({
            "id": s.id,
            "name": s.name,
            "fileId": s.file_id,
            "playerId": s.player_id,
            "volume": s.volume,
            "soundType": s.sound_type,
            "index": s.index,
        })).collect::<Vec<_>>(),
        "files": b.files.iter().map(|f| json!({
            "id": f.id,
            "headerLength": f.header_length,
            "dataLength": f.data_length,
            "externalName": f.external_name,
            "positions": f.positions.iter().map(|p| json!({ "groupId": p.group_id, "index": p.index })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "groups": b.groups.iter().map(|g| json!({
            "id": g.id,
            "name": g.name,
            "headerOffset": g.header_offset,
            "headerLength": g.header_length,
            "waveDataOffset": g.wave_data_offset,
            "waveDataLength": g.wave_data_length,
            "items": g.items.iter().map(|i| json!({
                "fileId": i.file_id,
                "headerOffset": i.header_offset,
                "headerLength": i.header_length,
                "dataOffset": i.data_offset,
                "dataLength": i.data_length,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "strings": b.strings,
    })
}

fn file_data_json(d: &Option<BrsarFileData>) -> Value {
    match d {
        None => Value::Null,
        Some(d) => json!({ "header": digest(&d.header), "waveData": digest(&d.wave_data), "groupId": d.group_id }),
    }
}

const IDS: [i32; 8] = [-1, 0, 1, 2, 3, 4, 5, 9];

fn archive(b: &[u8]) -> Result<Value> {
    let brsar = parse_brsar(b)?;
    let files: Vec<Value> =
        IDS.iter().map(|&id| attempt(read_brsar_file(b, &brsar, id).map(|d| file_data_json(&d)))).collect();
    let names = [
        "snd_se_a", "snd_se_b", "snd_bgm_c", "7", "nope", "caf\u{e9}", "", "snd_se_0", "snd_se_3", "0", "3", "99",
        "007", "1e1",
    ];
    let mut found: Vec<Value> = names.iter().map(|k| json!(find_sound(&brsar, k).map(|s| s.id))).collect();
    for id in [0usize, 2, 40] {
        found.push(json!(find_sound_by_id(&brsar, id).map(|s| s.id)));
    }
    let groups: Vec<Value> =
        IDS.iter().map(|&id| json!(file_groups(&brsar, id).iter().map(|g| g.id).collect::<Vec<_>>())).collect();
    Ok(json!({ "brsar": brsar_json(&brsar), "files": files, "found": found, "groups": groups }))
}

fn run(fx: &Fixtures, case: &Value) -> Option<String> {
    let int = |key: &str| case[key].as_i64().unwrap();
    let input = || fx.build(&case["in"]);
    let built = |key: &str, b: &[u8]| -> Option<String> {
        match case.get(key) {
            Some(d) if *d != digest(b) => Some(format!("{key}: {}, the original {}", digest(b), d)),
            _ => None,
        }
    };
    let out = &case["out"];
    match case["fn"].as_str().unwrap() {
        "nibbles" => {
            let got: Vec<Value> = (0..300u64)
                .map(|n| json!([nibbles_to_samples(n), samples_to_nibbles(n), adpcm_byte_length(n)]))
                .collect();
            (Value::Array(got) != *out).then(|| "the conversions differ".to_string())
        }
        "decodeDspAdpcm" => {
            let coefs: Vec<i16> = case["coefs"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i16).collect();
            let hist = |key: &str| case.get(key).map(|v| v.as_i64().unwrap() as i16).unwrap_or(0);
            let got = decode_dsp_adpcm(&input(), int("sampleCount") as u64, &coefs, hist("hist1"), hist("hist2"));
            common::differs(out, Ok(i16s(&got)))
        }
        "decodePcm8" => common::differs(out, Ok(i16s(&decode_pcm8(&input(), int("sampleCount") as u64)))),
        "decodePcm16BE" => common::differs(out, Ok(i16s(&decode_pcm16_be(&input(), int("sampleCount") as u64)))),
        "rwsd" => {
            let h = input();
            let w = fx.build(&case["wave"]);
            built("built", &h).or_else(|| built("builtWave", &w)).or_else(|| common::differs(out, sounds(&h, &w)))
        }
        "brsar" => {
            let b = input();
            built("built", &b).or_else(|| common::differs(out, archive(&b)))
        }
        "sawndPath" => {
            let got: Vec<Value> = [0usize, 1, 9, 10, 15, 16, 0xd5, 0xff, 0x100, 0xfff, 0x1000, 70000]
                .iter()
                .map(|&g| json!([g, sawnd_path(g)]))
                .collect();
            (Value::Array(got) != *out).then(|| "the paths differ".to_string())
        }
        "sawnd" => {
            let b = input();
            let group_index = int("groupIndex") as usize;
            let group = BrsarGroup {
                id: group_index,
                items: case["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| BrsarGroupItem { file_id: v.as_i64().unwrap() as i32, ..Default::default() })
                    .collect(),
                ..Default::default()
            };
            let read = || -> Result<Value> {
                let sawnd = parse_sawnd(&b, &group)?;
                let files: Vec<Value> =
                    [0, 3, 7, 11].iter().map(|&id| file_data_json(&sawnd_file(&sawnd, group_index, id))).collect();
                Ok(json!({
                    "sawnd": {
                        "version": sawnd.version,
                        "groupId": sawnd.group_id,
                        "files": sawnd.files.iter().map(|f| json!({
                            "fileId": f.file_id,
                            "header": digest(&f.header),
                            "waveData": digest(&f.wave_data),
                        })).collect::<Vec<_>>(),
                    },
                    "files": files,
                }))
            };
            built("built", &b).or_else(|| common::differs(out, read()))
        }
        "encodeWav" => {
            let channels: Vec<Vec<i16>> = case["channels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c.as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as i16).collect())
                .collect();
            common::differs(out, encode_wav(case["rate"].as_f64().unwrap(), &channels).map(|b| digest(&b)))
        }
        "decodeWav" => common::differs(
            out,
            decode_wav(&input()).map(|w| {
                json!({
                    "sampleRate": w.sample_rate,
                    "channels": w.channels.iter().map(|c| i16s(c)).collect::<Vec<_>>(),
                })
            }),
        ),
        other => Some(format!("no such function here: {other}")),
    }
}

#[test]
fn sound_formats_give_what_the_original_gives() {
    common::run_cases("sound.json", run);
}
