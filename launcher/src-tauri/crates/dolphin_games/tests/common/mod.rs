//! What the games tests share: packs, cards, a stand-in store, `sha`, and a scratch folder.
#![allow(dead_code)]

use ppo_dolphin_games::abort::Signal;
use ppo_dolphin_games::pack::{chunk_hash, RangeFetch, CHUNK_BYTES, STORED};
use ppo_dolphin_games::GamesError;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const CHUNK: usize = CHUNK_BYTES as usize;

/// `zlib.deflateRawSync(data)`.
pub fn deflate_raw(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

/// `zlib.deflateSync(data)`.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

pub fn sha(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

pub struct Pack {
    pub index: Vec<u8>,
    pub parts: Vec<Vec<u8>>,
}

/// A pack as tools/games/games.py writes it: the index, and the pack cut into parts.
pub fn make_pack(card: &[u8], part_bytes: usize) -> Pack {
    let chunks = card.len().div_ceil(CHUNK);
    let mut records = vec![0u8; chunks * 28];
    let mut pieces: Vec<u8> = Vec::new();
    let mut seen: HashMap<[u8; 16], (u64, u32)> = HashMap::new();
    for i in 0..chunks {
        let data = &card[i * CHUNK..((i + 1) * CHUNK).min(card.len())];
        let hash = chunk_hash(data);
        records[i * 28..i * 28 + 16].copy_from_slice(&hash);
        if data.iter().all(|b| *b == 0) {
            continue;
        }
        let at = *seen.entry(hash).or_insert_with(|| {
            let deflated = deflate_raw(data);
            let stored = deflated.len() >= data.len();
            let packed = if stored { data.to_vec() } else { deflated };
            let at = (pieces.len() as u64, packed.len() as u32 | if stored { STORED } else { 0 });
            pieces.extend_from_slice(&packed);
            at
        });
        records[i * 28 + 16..i * 28 + 20].copy_from_slice(&at.1.to_le_bytes());
        records[i * 28 + 20..i * 28 + 28].copy_from_slice(&at.0.to_le_bytes());
    }
    let mut head = vec![0u8; 24];
    head[0..4].copy_from_slice(b"BOGI");
    head[4..8].copy_from_slice(&1u32.to_le_bytes());
    head[8..12].copy_from_slice(&(CHUNK as u32).to_le_bytes());
    head[12..20].copy_from_slice(&(card.len() as u64).to_le_bytes());
    head[20..24].copy_from_slice(&(chunks as u32).to_le_bytes());
    head.extend_from_slice(&records);
    let mut parts: Vec<Vec<u8>> = pieces.chunks(part_bytes).map(|c| c.to_vec()).collect();
    if parts.is_empty() {
        parts.push(Vec::new());
    }
    Pack { index: deflate(&head), parts }
}

/// `Buffer.fill(text, from, to)`.
pub fn fill_text(buf: &mut [u8], text: &str, from: usize, to: usize) {
    let t = text.as_bytes();
    for (k, slot) in buf[from..to].iter_mut().enumerate() {
        *slot = t[k % t.len()];
    }
}

/// Bytes a seed gives every time: random-looking (does not deflate), repeating (deflates), or zeros.
pub fn make_card(chunks: usize, seed: u32, tail: usize) -> Vec<u8> {
    let mut card = vec![0u8; chunks * CHUNK + tail];
    let mut x: u32 = if seed == 0 { 1 } else { seed };
    for i in 0..chunks {
        let at = i * CHUNK;
        match i % 4 {
            0 => continue,
            1 => {
                fill_text(&mut card, &format!("chunk {seed} {} ", i % 7), at, at + CHUNK);
                continue;
            }
            _ => {}
        }
        let mut k = 0;
        while k < CHUNK {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            card[at + k..at + k + 4].copy_from_slice(&x.to_le_bytes());
            k += 4;
        }
    }
    for b in &mut card[chunks * CHUNK..] {
        *b = 7;
    }
    card
}

/// The files of a store by address, and how many bytes each was asked for.
#[derive(Clone)]
pub struct FakeStore {
    pub files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    pub asked: Arc<Mutex<HashMap<String, i64>>>,
}

impl FakeStore {
    pub fn new(files: Vec<(String, Vec<u8>)>) -> Self {
        FakeStore { files: Arc::new(Mutex::new(files.into_iter().collect())), asked: Arc::default() }
    }
    pub fn asked(&self, url: &str) -> Option<i64> {
        self.asked.lock().unwrap().get(url).copied()
    }
    pub fn asked_all(&self) -> HashMap<String, i64> {
        self.asked.lock().unwrap().clone()
    }
    pub fn set(&self, url: &str, data: Vec<u8>) {
        self.files.lock().unwrap().insert(url.to_owned(), data);
    }
    pub fn fetch_range(&self) -> RangeFetch {
        let me = self.clone();
        Arc::new(move |url: String, first: i64, last: i64, signal: Option<Signal>| {
            let me = me.clone();
            Box::pin(async move {
                if let Some(s) = &signal {
                    s.throw_if_aborted()?;
                }
                let files = me.files.lock().unwrap();
                let Some(file) = files.get(&url).filter(|f| last < f.len() as i64) else {
                    return Err(GamesError::error(format!("no such bytes: {url} {first}-{last}")));
                };
                *me.asked.lock().unwrap().entry(url.clone()).or_insert(0) += last - first + 1;
                Ok(file[first as usize..(last + 1) as usize].to_vec())
            })
        })
    }
}

/// A zip entry's data, or its bytes as another tool packed them with its method (as ppo-brawlback's
/// `testing::ZipSource`).
#[derive(Clone, Default)]
pub struct ZipSource {
    pub name: String,
    pub data: Vec<u8>,
    pub packed: Option<(Vec<u8>, u16)>,
}

pub fn zip_source(name: &str, data: Vec<u8>) -> ZipSource {
    ZipSource { name: name.to_owned(), data, packed: None }
}

/// A zip: local headers, data, the central directory, the end record (as ppo-brawlback's
/// `testing::make_zip`).
pub fn make_zip(files: &[ZipSource]) -> Vec<u8> {
    use ppo_dolphin_install::remote_zip::crc32;
    let mut parts: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for file in files {
        let offset = parts.len() as u32;
        let name = file.name.as_bytes();
        let (packed, method) = match &file.packed {
            Some((packed, method)) => (packed.clone(), *method),
            None => (deflate_raw(&file.data), 8),
        };
        let crc = crc32(&file.data, 0);
        let extra = [0x99u8, 0x99, 0x02, 0x00, 0xab, 0xcd];
        let mut local = vec![0u8; 30];
        local[0..4].copy_from_slice(&0x0403_4b50u32.to_le_bytes());
        local[4..6].copy_from_slice(&20u16.to_le_bytes());
        local[8..10].copy_from_slice(&method.to_le_bytes());
        local[14..18].copy_from_slice(&crc.to_le_bytes());
        local[18..22].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        local[22..26].copy_from_slice(&(file.data.len() as u32).to_le_bytes());
        local[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
        local[28..30].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        let mut header = vec![0u8; 46];
        header[0..4].copy_from_slice(&0x0201_4b50u32.to_le_bytes());
        header[4..6].copy_from_slice(&20u16.to_le_bytes());
        header[6..8].copy_from_slice(&20u16.to_le_bytes());
        header[10..12].copy_from_slice(&method.to_le_bytes());
        header[16..20].copy_from_slice(&crc.to_le_bytes());
        header[20..24].copy_from_slice(&(packed.len() as u32).to_le_bytes());
        header[24..28].copy_from_slice(&(file.data.len() as u32).to_le_bytes());
        header[28..30].copy_from_slice(&(name.len() as u16).to_le_bytes());
        header[42..46].copy_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(&header);
        central.extend_from_slice(name);
        parts.extend_from_slice(&local);
        parts.extend_from_slice(name);
        parts.extend_from_slice(&extra);
        parts.extend_from_slice(&packed);
    }
    let offset = parts.len() as u32;
    let mut end = vec![0u8; 22];
    end[0..4].copy_from_slice(&0x0605_4b50u32.to_le_bytes());
    end[8..10].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[10..12].copy_from_slice(&(files.len() as u16).to_le_bytes());
    end[12..16].copy_from_slice(&(central.len() as u32).to_le_bytes());
    end[16..20].copy_from_slice(&offset.to_le_bytes());
    parts.extend_from_slice(&central);
    parts.extend_from_slice(&end);
    parts
}

/// A body that is these bytes, in one piece.
pub struct VecBody(pub Option<Vec<u8>>);

impl ppo_common::download::Body for VecBody {
    fn chunk(&mut self) -> futures::future::BoxFuture<'_, Result<Option<Vec<u8>>, ppo_common::fetch_error::JsError>> {
        let piece = self.0.take();
        Box::pin(async move { Ok(piece) })
    }
}

/// `new Response(body, { status, headers })`.
pub fn response(status: u16, headers: Vec<(&str, String)>, body: Vec<u8>) -> ppo_dolphin_install::fetch::Response {
    ppo_dolphin_install::fetch::Response {
        status,
        status_text: String::new(),
        url: String::new(),
        headers: headers.into_iter().map(|(n, v)| (n.to_owned(), v)).collect(),
        body: Some(Box::new(VecBody(Some(body)))),
    }
}

/// A `fetch` given as a closure of the address and the request's `Range` header.
pub struct FnFetch<F>(pub F);

impl<F> ppo_dolphin_install::fetch::Fetch for FnFetch<F>
where
    F: Fn(&str, Option<String>) -> Result<ppo_dolphin_install::fetch::Response, ppo_dolphin_install::InstallError> + Send + Sync,
{
    fn fetch<'a>(&'a self, request: ppo_dolphin_install::fetch::Request<'a>) -> ppo_dolphin_install::BoxFuture<'a, ppo_dolphin_install::InstallResult<ppo_dolphin_install::fetch::Response>> {
        let range = request.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("range")).map(|(_, v)| v.clone());
        let answer = (self.0)(request.url, range);
        Box::pin(async move { answer })
    }
}

/// A scratch folder of its own (`mkdtemp`), deleted when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        let base = std::env::temp_dir();
        let mut n = 0u32;
        loop {
            let p = base.join(format!("{prefix}{}-{n}", std::process::id()));
            if std::fs::create_dir(&p).is_ok() {
                return TempDir(p);
            }
            n += 1;
        }
    }
    pub fn path(&self, rel: &str) -> String {
        self.0.join(rel).to_string_lossy().into_owned()
    }
    pub fn root(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
