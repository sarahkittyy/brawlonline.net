//! `make_data_bin`: an exported Wii save (data.bin) for the tests.
#![allow(dead_code)]

use aes::cipher::{BlockEncryptMut, KeyIvInit};
use md5::{Digest, Md5};

const SD_KEY: [u8; 16] = [0xab, 0x01, 0xb9, 0xd8, 0xe1, 0x62, 0x2b, 0x08, 0xaf, 0xba, 0xd8, 0x4d, 0xbf, 0xc2, 0xa5, 0x5d];
const SD_IV: [u8; 16] = [0x21, 0x67, 0x12, 0xe6, 0xaa, 0x1f, 0x68, 0x9f, 0x95, 0xc5, 0xa2, 0x23, 0x24, 0xdc, 0x6a, 0x98];
const BLANKER: [u8; 16] = [0x0e, 0x65, 0x37, 0x81, 0x99, 0xbe, 0x45, 0x17, 0xab, 0x06, 0xec, 0x22, 0x45, 0x1a, 0x57, 0x93];

fn encrypt(data: &[u8], iv: &[u8; 16]) -> Vec<u8> {
    let mut buf = data.to_vec();
    let len = buf.len();
    cbc::Encryptor::<aes::Aes128>::new(&SD_KEY.into(), iv.into())
        .encrypt_padded_mut::<cbc::cipher::block_padding::NoPadding>(&mut buf, len)
        .unwrap();
    buf
}

pub struct BinFile {
    pub name: String,
    pub data: Option<Vec<u8>>,
}

pub fn file(name: &str, data: &[u8]) -> BinFile {
    BinFile { name: name.to_owned(), data: Some(data.to_vec()) }
}

pub fn folder(name: &str) -> BinFile {
    BinFile { name: name.to_owned(), data: None }
}

/// A data.bin as Dolphin's WiiSave::Export writes it.
pub fn make_data_bin(title_id: &str, banner: &[u8], files: &[BinFile]) -> Vec<u8> {
    let tid = u64::from_str_radix(title_id, 16).unwrap();
    let mut header = vec![0u8; 0xf0c0];
    header[0..8].copy_from_slice(&tid.to_be_bytes());
    header[8..12].copy_from_slice(&(banner.len() as u32).to_be_bytes());
    header[12] = 0x34;
    header[14..30].copy_from_slice(&BLANKER);
    header[32..32 + banner.len()].copy_from_slice(banner);
    let md5 = Md5::digest(&header);
    header[14..30].copy_from_slice(&md5);
    let mut body: Vec<u8> = Vec::new();
    for f in files {
        let mut fh = vec![0u8; 0x80];
        fh[0..4].copy_from_slice(&0x03adf17eu32.to_be_bytes());
        fh[8] = 0x3c;
        fh[10] = if f.data.is_some() { 1 } else { 2 };
        let name: Vec<u8> = f.name.chars().map(|c| c as u32 as u8).collect();
        let n = name.len().min(0x80 - 11);
        fh[11..11 + n].copy_from_slice(&name[..n]);
        if let Some(data) = &f.data {
            fh[4..8].copy_from_slice(&(data.len() as u32).to_be_bytes());
            let mut padded = vec![0u8; data.len().div_ceil(64) * 64];
            padded[..data.len()].copy_from_slice(data);
            body.extend(fh);
            body.extend(encrypt(&padded, &[0u8; 16]));
        } else {
            body.extend(fh);
        }
    }
    let size_of_files = body.len() as u32;
    let mut bk = vec![0u8; 0x80];
    bk[0..4].copy_from_slice(&0x70u32.to_be_bytes());
    bk[4..8].copy_from_slice(&0x426b0001u32.to_be_bytes());
    bk[8..12].copy_from_slice(&0x0403ac68u32.to_be_bytes());
    bk[12..16].copy_from_slice(&(files.len() as u32).to_be_bytes());
    bk[16..20].copy_from_slice(&size_of_files.to_be_bytes());
    bk[28..32].copy_from_slice(&(size_of_files + 0x3c0).to_be_bytes());
    bk[0x60..0x68].copy_from_slice(&tid.to_be_bytes());
    let mut out = encrypt(&header, &SD_IV);
    out.extend(bk);
    out.extend(body);
    out.extend(vec![0xaa; 0x3c0]);
    out
}
