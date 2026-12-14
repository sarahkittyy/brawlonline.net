//! What the tests of zips share: brawlback/testing.ts's `makeZip`, and the tests' `fetch` that
//! answers `file:` addresses and notes each request's `Range`.
#![allow(dead_code)]

use ppo_dolphin_install::fetch::{Fetch, NodeFetch, Request, Response, WithLocalFiles};
use ppo_dolphin_install::remote_zip::crc32;
use ppo_dolphin_install::{BoxFuture, InstallResult};
use std::sync::Mutex;

/// brawlback/testing.ts's `ZipSource`.
#[derive(Clone, Default)]
pub struct ZipSource {
    pub name: String,
    pub data: Vec<u8>,
    pub store: bool,
    /// The entry's bytes as some other tool packed them, with its method (Deflate64: 9).
    pub packed: Option<(Vec<u8>, u16)>,
}

pub fn source(name: &str, data: Vec<u8>, store: bool) -> ZipSource {
    ZipSource { name: name.to_owned(), data, store, packed: None }
}

/// `zlib.deflateRawSync(data)`.
pub fn deflate_raw(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// brawlback/testing.ts's `makeZip`: a plain zip of `files`, written by hand: local headers,
/// data, the central directory, the end record.
pub fn make_zip(files: &[ZipSource]) -> Vec<u8> {
    let mut parts: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for file in files {
        let offset = parts.len() as u32;
        let name = file.name.as_bytes();
        let (packed, method) = match &file.packed {
            Some((packed, method)) => (packed.clone(), *method),
            None if file.store => (file.data.clone(), 0),
            None => (deflate_raw(&file.data), 8),
        };
        let crc = crc32(&file.data, 0);
        // An extra field in the local header only: its length must come from the local header.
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

/// `pathToFileURL(file).toString()`.
pub fn file_url(file: &str) -> String {
    url::Url::from_file_path(file).unwrap().to_string()
}

/// The tests' `fetchFn`: `withLocalFiles(fetch)` with each request's `Range` noted.
#[derive(Default)]
pub struct Recorder {
    pub requests: Mutex<Vec<String>>,
}

impl Recorder {
    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        self.requests.lock().unwrap().clear();
    }
}

impl Fetch for Recorder {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        let range = request.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("range")).map_or(String::new(), |(_, v)| v.clone());
        self.requests.lock().unwrap().push(range);
        Box::pin(async move { WithLocalFiles(&NodeFetch).fetch(request).await })
    }
}
