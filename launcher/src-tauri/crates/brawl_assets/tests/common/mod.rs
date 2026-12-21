//! What the golden tests share: the inputs made from a seed (the inputs the golden files were
//! recorded with), SHA-256 as hex, and the golden files.
#![allow(dead_code)]

use sha2::{Digest, Sha256};

pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

pub fn golden(name: &str) -> serde_json::Value {
    // PPO_GOLDEN_DIR: another folder to read the golden files from (ones made with GOLDEN_FULL=1, which hold
    // every result in full, to see what differs).
    let path = match std::env::var_os("PPO_GOLDEN_DIR") {
        Some(dir) => std::path::PathBuf::from(dir).join(name),
        None => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(name),
    };
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The recordings' random numbers: `(x = (Math.imul(x, a) + c) >>> 0) >>> 8`.
pub struct Lcg {
    pub x: u32,
    a: u32,
    c: u32,
}

impl Lcg {
    pub fn new(seed: u32) -> Self {
        Lcg { x: seed, a: 1664525, c: 1013904223 }
    }
    pub fn glibc(seed: u32) -> Self {
        Lcg { x: seed, a: 1103515245, c: 12345 }
    }
    pub fn next(&mut self) -> u32 {
        self.x = self.x.wrapping_mul(self.a).wrapping_add(self.c);
        self.x >> 8
    }
}

/// The deflate cases' input of `kind`, `n` bytes long, from `seed`.
pub fn gen(kind: u32, n: usize, seed: u32) -> Vec<u8> {
    let mut b = vec![0u8; n];
    let mut r = Lcg::new(seed);
    let mut run = 0u8;
    for i in 0..n {
        b[i] = match kind {
            0 => [0, 1, 0x20][(r.next() % 3) as usize],
            1 => ((((i >> 2) % 256) as u32 + (r.next() % 4)) & 255) as u8,
            2 => {
                if r.next() % 1000 == 0 {
                    (r.next() & 255) as u8
                } else {
                    0
                }
            }
            3 => (r.next() & 255) as u8,
            4 => [0, 1, 0x20, 0x21, 0x40, 0x41, 2, 0x22][(r.next() % 8) as usize],
            5 => {
                if i % 4 == 3 {
                    255
                } else {
                    ((r.next() % 5) * 51) as u8
                }
            }
            6 => {
                97 + if r.next() % 26 < 20 { ((i * 7 + (i >> 5)) % 13) as u8 } else { (r.next() % 26) as u8 }
            }
            _ => {
                if r.next() % 50 == 0 {
                    run = (r.next() & 255) as u8;
                }
                run
            }
        };
    }
    b
}

// ---------------------------------------------------------------------------------------------------------------
// The golden files' conventions.

use ppo_brawl_assets::font::ttf::{write_ttf, TtfFont, TtfGlyph, TtfPoint};
use ppo_brawl_assets::formats::arc::{build_arc, ArcBuildFile};
use ppo_brawl_assets::formats::brres::{build_brres, build_plt0, build_tex0};
use ppo_brawl_assets::formats::brsar::{build_brsar, BuildBrsarFile, BuildBrsarGroup, BuildBrsarSound};
use ppo_brawl_assets::formats::lz77::compress_lz77;
use ppo_brawl_assets::formats::rfnt::{build_rfnt, CharWidth, RfntBuildInput, RfntBuildMap};
use ppo_brawl_assets::formats::rwsd::{build_rwsd, BuildRwsdChannel, BuildRwsdEntry, BuildRwsdWave, BuiltRwsd};
use ppo_brawl_assets::formats::sawnd::build_sawnd;
use ppo_brawl_assets::formats::u8::{build_u8, U8BuildFile};
use ppo_brawl_assets::png::encode_png;
use ppo_brawl_assets::wav::encode_wav;
use serde_json::{json, Value};

/// Bytes as the golden files hold them: size and SHA-256, and the hex too when they are short.
pub fn digest(b: &[u8]) -> Value {
    if b.len() <= 32 {
        json!({ "hex": hex(b), "sha256": sha256(b), "size": b.len() })
    } else {
        json!({ "sha256": sha256(b), "size": b.len() })
    }
}

/// A number as the golden files hold it: a whole number as itself, others as their bits.
pub fn num(v: f64) -> Value {
    if v.is_finite() && v.fract() == 0.0 && v.abs() <= 9007199254740992.0 {
        return json!(v as i64);
    }
    if v.is_nan() {
        return json!({ "f64": "nan" });
    }
    json!({ "f64": hex(&v.to_be_bytes()) })
}

/// Doubles as big-endian bytes (NaN as the quiet NaN).
pub fn f64s(values: &[f64]) -> Vec<u8> {
    let mut b = Vec::new();
    for v in values {
        if v.is_nan() {
            b.extend([0x7f, 0xf8, 0, 0, 0, 0, 0, 0]);
        } else {
            b.extend(v.to_be_bytes());
        }
    }
    b
}

/// 16-bit samples as the golden files hold them.
pub fn i16s(v: &[i16]) -> Value {
    let bytes: Vec<u8> = v.iter().flat_map(|s| s.to_le_bytes()).collect();
    json!({ "i16": digest(&bytes) })
}

/// The JSON text of a value with every object's keys in sorted order.
/// Key order is left out on purpose: the values compared this way are the module's own results
/// (parsed archives, sounds, fonts, FAT trees, exec calls) put into objects by the tests, which no
/// page, file or server sees as objects. manifest.json, the one JSON the module writes, is compared
/// as its text (goldens/extract.rs), key order included.
pub fn canon(v: &Value) -> String {
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            Value::Object(o) => {
                let mut keys: Vec<&String> = o.keys().collect();
                keys.sort();
                let mut out = serde_json::Map::new();
                for k in keys {
                    out.insert(k.clone(), sorted(&o[k]));
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    }
    serde_json::to_string(&sorted(v)).unwrap()
}

/// An answer or error against what the golden file holds for it: `None` when they agree, otherwise what differs.
pub fn differs(expected: &Value, got: Result<Value, ppo_brawl_assets::Error>) -> Option<String> {
    match got {
        Err(e) => match expected.get("error").and_then(Value::as_str) {
            Some(message) if message == e.message => None,
            _ => Some(format!("threw {:?}, expected {}", e.message, brief(expected))),
        },
        Ok(v) => {
            let text = canon(&v);
            if let Some(sha) = expected.get("okSha").and_then(Value::as_str) {
                if sha256(text.as_bytes()) == sha {
                    return None;
                }
                return Some(format!("gave {}, of another SHA-256 than expected", brief_text(&text)));
            }
            match expected.get("ok") {
                Some(ok) if canon(ok) == text => None,
                Some(ok) => Some(first_difference(&text, &canon(ok))),
                _ => Some(format!("gave {}, expected {}", brief_text(&text), brief(expected))),
            }
        }
    }
}

/// Where two JSON texts part, with what is around it in each.
pub fn first_difference(got: &str, want: &str) -> String {
    let a: Vec<char> = got.chars().collect();
    let b: Vec<char> = want.chars().collect();
    let at = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let around = |t: &[char]| t[at.saturating_sub(200)..(at + 200).min(t.len())].iter().collect::<String>();
    format!("differs at character {at}:\n  gave     ...{}\n  expected ...{}", around(&a), around(&b))
}

fn brief_text(text: &str) -> String {
    if text.chars().count() > 1500 {
        format!("{}...", text.chars().take(1500).collect::<String>())
    } else {
        text.to_string()
    }
}

fn brief(v: &Value) -> String {
    brief_text(&canon(v))
}

/// The golden files were recorded on Windows. An expected answer that holds a
/// path with Windows' separator after a masked folder (`<tmp>\\x`) is Windows' answer, not this
/// system's: on macOS and Linux a case that differs is let through when its answer is one, and its
/// input printed (packaging/linux/README.md).
#[allow(dead_code)]
pub fn windows_answer(case: &Value, expected: &Value) -> bool {
    if cfg!(windows) {
        return false;
    }
    let windows = expected.to_string().contains(">\\\\");
    if windows {
        let mut input = canon(&case["in"]);
        input.truncate(120);
        eprintln!("not compared on this system (Windows' answer): {} {input}", case["fn"]);
    }
    windows
}

/// The whole of a golden file: every case run, the ones that differ listed.
pub fn run_cases(name: &str, mut run: impl FnMut(&Fixtures, &Value) -> Option<String>) {
    let golden = golden(name);
    let fixtures = Fixtures { list: golden["fixtures"].as_array().cloned().unwrap_or_default() };
    let cases = golden["cases"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        if let Some(why) = run(&fixtures, case) {
            let mut input = canon(&json!({ "fn": case["fn"], "in": case.get("in") }));
            input.truncate(300);
            wrong.push(format!("case {i} {input}: {why}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{name}: {} of {} cases differ:\n{}",
        wrong.len(),
        cases.len(),
        wrong.iter().take(6).cloned().collect::<Vec<_>>().join("\n\n")
    );
}

pub struct Fixtures {
    pub list: Vec<Value>,
}

fn int(v: &Value) -> i64 {
    v.as_i64().unwrap_or_else(|| panic!("a whole number: {v}"))
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| panic!("a string: {v}"))
}

fn list(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap_or_else(|| panic!("a list: {v}"))
}

/// A TrueType font as a golden case describes it.
pub fn ttf_font(f: &Value) -> TtfFont {
    let opt_text = |key: &str| f.get(key).map(|v| text(v).to_string());
    let number = |key: &str| f[key].as_f64().unwrap_or_else(|| panic!("a number: {key}"));
    TtfFont {
        family_name: text(&f["familyName"]).to_string(),
        style_name: opt_text("styleName"),
        version: opt_text("version"),
        units_per_em: number("unitsPerEm"),
        ascender: number("ascender"),
        descender: number("descender"),
        line_gap: number("lineGap"),
        weight_class: f.get("weightClass").map(|v| int(v) as u32),
        glyphs: list(&f["glyphs"])
            .iter()
            .map(|g| TtfGlyph {
                contours: list(&g["contours"])
                    .iter()
                    .map(|c| {
                        list(c)
                            .iter()
                            .map(|p| TtfPoint { x: p[0].as_f64().unwrap(), y: p[1].as_f64().unwrap() })
                            .collect()
                    })
                    .collect(),
                advance_width: g["advanceWidth"].as_f64().unwrap(),
            })
            .collect(),
        cmap: list(&f["cmap"]).iter().map(|e| (int(&e[0]) as u32, int(&e[1]) as u32)).collect(),
    }
}

impl Fixtures {
    pub fn rwsd(&self, spec: &Value) -> BuiltRwsd {
        let entries: Vec<BuildRwsdEntry> = list(&spec["entries"])
            .iter()
            .map(|e| BuildRwsdEntry {
                wave_index: int(&e["waveIndex"]) as i32,
                pitch: e.get("pitch").map(|p| p.as_f64().unwrap() as f32),
                note_pitch: e.get("notePitch").map(|p| p.as_f64().unwrap() as f32),
            })
            .collect();
        let waves: Vec<BuildRwsdWave> = list(&spec["waves"])
            .iter()
            .map(|w| BuildRwsdWave {
                encoding: int(&w["encoding"]) as u32,
                sample_rate: int(&w["sampleRate"]) as u32,
                sample_count: int(&w["sampleCount"]) as u64,
                channels: list(&w["channels"])
                    .iter()
                    .map(|c| BuildRwsdChannel {
                        data: self.build(&c["data"]),
                        coefs: c.get("coefs").map(|l| list(l).iter().map(|v| int(v) as i16).collect()),
                        hist1: c.get("hist1").map(|v| int(v) as i16),
                        hist2: c.get("hist2").map(|v| int(v) as i16),
                    })
                    .collect(),
                looped: w.get("looped").map(|v| v.as_bool().unwrap()),
                loop_start: w.get("loopStart").map(|v| int(v) as u64),
            })
            .collect();
        build_rwsd(&entries, &waves)
    }

    pub fn rfnt_input(&self, f: &Value) -> RfntBuildInput {
        RfntBuildInput {
            cell_width: int(&f["cellWidth"]) as u8,
            cell_height: int(&f["cellHeight"]) as u8,
            baseline: int(&f["baseline"]) as i8,
            ascent: int(&f["ascent"]) as u8,
            line_feed: int(&f["lineFeed"]) as i8,
            sheet_format: int(&f["sheetFormat"]) as u16,
            sheet_row: int(&f["sheetRow"]) as u16,
            sheet_line: int(&f["sheetLine"]) as u16,
            sheet_width: int(&f["sheetWidth"]) as u16,
            sheet_height: int(&f["sheetHeight"]) as u16,
            sheets: list(&f["sheets"]).iter().map(|s| self.build(s)).collect(),
            widths: list(&f["widths"])
                .iter()
                .map(|w| CharWidth {
                    left: int(&w[0]) as i32,
                    glyph_width: int(&w[1]) as i32,
                    char_width: int(&w[2]) as i32,
                })
                .collect(),
            maps: list(&f["maps"])
                .iter()
                .map(|m| match int(&m["method"]) {
                    0 => RfntBuildMap::Direct {
                        begin: int(&m["begin"]) as u16,
                        end: int(&m["end"]) as u16,
                        base: int(&m["base"]) as u16,
                    },
                    1 => RfntBuildMap::Table {
                        begin: int(&m["begin"]) as u16,
                        end: int(&m["end"]) as u16,
                        table: list(&m["table"]).iter().map(|v| int(v) as u16).collect(),
                    },
                    _ => RfntBuildMap::Scan {
                        pairs: list(&m["pairs"]).iter().map(|p| (int(&p[0]) as u16, int(&p[1]) as u16)).collect(),
                    },
                })
                .collect(),
            encoding: f.get("encoding").map(|v| int(v) as u8),
        }
    }

    /// The bytes of a golden case's input node.
    pub fn build(&self, node: &Value) -> Vec<u8> {
        if let Some(g) = node.get("gen") {
            return gen(int(&g[0]) as u32, int(&g[1]) as usize, int(&g[2]) as u32);
        }
        if let Some(i) = node.get("fx") {
            return self.build(&self.list[int(i) as usize]);
        }
        if let Some(h) = node.get("hex") {
            return unhex(text(h));
        }
        if let Some(inner) = node.get("mut") {
            let mut b = self.build(inner);
            for m in list(&node["muts"]) {
                let pos = int(&m[0]) as usize;
                if pos < b.len() {
                    b[pos] = int(&m[1]) as u8;
                }
            }
            if let Some(len) = node.get("len") {
                b.truncate(int(len) as usize);
            }
            return b;
        }
        if let Some(parts) = node.get("concat") {
            return list(parts).iter().flat_map(|p| self.build(p)).collect();
        }
        if let Some(inner) = node.get("lz") {
            return compress_lz77(&self.build(inner), node["ext"].as_bool().unwrap());
        }
        if let Some(name) = node.get("arc") {
            let data: Vec<Vec<u8>> = list(&node["files"]).iter().map(|f| self.build(&f["data"])).collect();
            let files: Vec<ArcBuildFile> = list(&node["files"])
                .iter()
                .zip(&data)
                .map(|(f, data)| ArcBuildFile {
                    r#type: int(&f["type"]) as i16,
                    file_index: int(&f["fileIndex"]) as i16,
                    data,
                })
                .collect();
            return build_arc(text(name), &files);
        }
        if let Some(files) = node.get("u8") {
            let data: Vec<Vec<u8>> = list(files).iter().map(|f| self.build(&f["data"])).collect();
            let files: Vec<U8BuildFile> =
                list(files).iter().zip(&data).map(|(f, data)| U8BuildFile { path: text(&f["path"]), data }).collect();
            return build_u8(&files);
        }
        if let Some(t) = node.get("tex0") {
            return build_tex0(int(&t[0]) as u32, int(&t[1]) as u16, int(&t[2]) as u16, &self.build(&node["pixels"]));
        }
        if let Some(format) = node.get("plt0") {
            let bytes = self.build(&node["entries"]);
            let entries: Vec<u16> =
                (0..int(&node["count"]) as usize).map(|i| u16::from_be_bytes([bytes[i * 2], bytes[i * 2 + 1]])).collect();
            return build_plt0(int(format) as u32, &entries);
        }
        if let Some(textures) = node.get("brres") {
            let named = |l: &Value| -> Vec<(String, Vec<u8>)> {
                list(l).iter().map(|t| (text(&t["name"]).to_string(), self.build(&t["data"]))).collect()
            };
            let textures = named(textures);
            let palettes = named(&node["palettes"]);
            fn refs(l: &[(String, Vec<u8>)]) -> Vec<(&str, Vec<u8>)> {
                l.iter().map(|(n, d)| (n.as_str(), d.clone())).collect()
            }
            return build_brres(&refs(&textures), &refs(&palettes));
        }
        if let Some(f) = node.get("rfnt") {
            return build_rfnt(&self.rfnt_input(f));
        }
        if let Some(spec) = node.get("rwsd") {
            let built = self.rwsd(spec);
            return if text(&node["part"]) == "header" { built.header } else { built.wave_data };
        }
        if let Some(spec) = node.get("brsar") {
            let sounds: Vec<BuildBrsarSound> = list(&spec["sounds"])
                .iter()
                .map(|s| BuildBrsarSound {
                    name: text(&s["name"]).to_string(),
                    file_id: int(&s["fileId"]) as i32,
                    index: int(&s["index"]) as i32,
                    sound_type: s.get("soundType").map(|v| int(v) as u32),
                    volume: s.get("volume").map(|v| int(v) as u8),
                })
                .collect();
            let groups: Vec<BuildBrsarGroup> = list(&spec["groups"])
                .iter()
                .map(|g| BuildBrsarGroup {
                    name: text(&g["name"]).to_string(),
                    files: list(&g["files"])
                        .iter()
                        .map(|f| BuildBrsarFile {
                            file_id: int(&f["fileId"]) as i32,
                            header: self.build(&f["header"]),
                            wave_data: self.build(&f["waveData"]),
                        })
                        .collect(),
                })
                .collect();
            return build_brsar(&sounds, &groups);
        }
        if let Some(group) = node.get("sawnd") {
            let built: Vec<(u32, Vec<u8>, Vec<u8>)> = list(&node["files"])
                .iter()
                .map(|f| (int(&f["fileId"]) as u32, self.build(&f["header"]), self.build(&f["waveData"])))
                .collect();
            let files: Vec<(u32, &[u8], &[u8])> = built.iter().map(|(id, h, w)| (*id, &h[..], &w[..])).collect();
            return build_sawnd(int(group) as u32, &files);
        }
        if let Some(f) = node.get("ttf") {
            return write_ttf(&ttf_font(f)).unwrap();
        }
        if let Some(size) = node.get("png") {
            return encode_png(int(&size[0]) as u32, int(&size[1]) as u32, &self.build(&node["rgba"])).unwrap();
        }
        if let Some(rate) = node.get("wav") {
            let channels: Vec<Vec<i16>> =
                list(&node["channels"]).iter().map(|c| list(c).iter().map(|v| int(v) as i16).collect()).collect();
            return encode_wav(rate.as_f64().unwrap(), &channels).unwrap();
        }
        panic!("a fixture: {node}");
    }
}

/// A new empty folder under the system's temporary one (`fs.mkdtemp(path.join(os.tmpdir(), prefix))`), removed
/// when the value is dropped.
pub struct TempDir(pub std::path::PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> TempDir {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
        let dir = std::env::temp_dir().join(format!(
            "{prefix}{}-{}-{nanos:x}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    pub fn join(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The tests' `{ kind, label, read: async (p) => files[p] ?? null, close: async () => undefined }`: a source that
/// has the files it was given, under exactly the paths asked for.
pub struct FakeSource {
    pub kind: ppo_brawl_assets::catalog::Origin,
    pub label: String,
    pub files: std::collections::HashMap<String, std::sync::Arc<Vec<u8>>>,
    /// Every path asked for, in order.
    pub asked: Vec<String>,
}

impl FakeSource {
    pub fn sd(label: &str, files: &[(&str, Vec<u8>)]) -> FakeSource {
        FakeSource {
            kind: ppo_brawl_assets::catalog::Origin::Sd,
            label: label.to_string(),
            files: files.iter().map(|(name, data)| (name.to_string(), std::sync::Arc::new(data.clone()))).collect(),
            asked: Vec::new(),
        }
    }
}

impl ppo_brawl_assets::sources::GameFileSource for FakeSource {
    fn kind(&self) -> ppo_brawl_assets::catalog::Origin {
        self.kind
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn read(&mut self, rel_path: &str) -> ppo_brawl_assets::Result<Option<ppo_brawl_assets::sources::FileData>> {
        self.asked.push(rel_path.to_string());
        Ok(self.files.get(rel_path).cloned())
    }

    fn close(&mut self) -> ppo_brawl_assets::Result<()> {
        Ok(())
    }
}

/// `fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, data)`.
pub fn write_under(p: &std::path::Path, data: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

/// A path as the text the crate takes.
pub fn path_text(p: &std::path::Path) -> String {
    p.to_str().unwrap().to_string()
}
