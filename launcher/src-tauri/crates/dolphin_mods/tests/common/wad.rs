//! makeWad of wad.test.ts, for the ported tests and the golden ones.
#![allow(dead_code)]

use sha1::{Digest, Sha1};

pub struct Content {
    pub id: u32,
    pub index: u16,
    pub kind: u16,
    pub data: Vec<u8>,
}

pub struct WadOptions {
    pub title_id: u64,
    pub title_version: u16,
    pub ios: u64,
    pub contents: Option<Vec<Content>>,
    pub cert_fill: u8,
    pub ticket_fill: u8,
    pub tmd_signature_fill: u8,
    pub tmd_padding: u16,
    pub footer: Vec<u8>,
}

impl Default for WadOptions {
    fn default() -> Self {
        WadOptions {
            title_id: 0x000100014e414c45,
            title_version: 2,
            ios: 0x000000010000003a,
            contents: None,
            cert_fill: 1,
            ticket_fill: 2,
            tmd_signature_fill: 3,
            tmd_padding: 0,
            footer: Vec::new(),
        }
    }
}

fn align(n: usize) -> usize {
    n.div_ceil(0x40) * 0x40
}

fn padded(mut p: Vec<u8>) -> Vec<u8> {
    let n = align(p.len());
    p.resize(n, 0);
    p
}

/// A WAD laid out as Dolphin reads one (DiscIO/VolumeWad.cpp); the contents are not encrypted, as
/// only the TMD is read here.
pub fn make_wad(o: WadOptions) -> Vec<u8> {
    let contents = o.contents.unwrap_or_else(|| {
        vec![Content { id: 0, index: 0, kind: 1, data: b"the boot DOL".to_vec() }, Content { id: 5, index: 1, kind: 1, data: vec![7; 100] }]
    });
    let cert = vec![o.cert_fill; 0xa00];
    let ticket = vec![o.ticket_fill; 0x2a4];
    let mut tmd = vec![0u8; 0x1e4 + contents.len() * 0x24];
    tmd[0..4].copy_from_slice(&0x00010001u32.to_be_bytes());
    tmd[4..0x104].fill(o.tmd_signature_fill);
    tmd[0x140..0x140 + 26].copy_from_slice(b"Root-CA00000001-CP00000004");
    tmd[0x184..0x18c].copy_from_slice(&o.ios.to_be_bytes());
    tmd[0x18c..0x194].copy_from_slice(&o.title_id.to_be_bytes());
    tmd[0x194..0x198].copy_from_slice(&1u32.to_be_bytes());
    tmd[0x198..0x19a].copy_from_slice(b"01");
    tmd[0x1e2..0x1e4].copy_from_slice(&o.tmd_padding.to_be_bytes());
    tmd[0x1dc..0x1de].copy_from_slice(&o.title_version.to_be_bytes());
    tmd[0x1de..0x1e0].copy_from_slice(&(contents.len() as u16).to_be_bytes());
    for (i, c) in contents.iter().enumerate() {
        let at = 0x1e4 + i * 0x24;
        tmd[at..at + 4].copy_from_slice(&c.id.to_be_bytes());
        tmd[at + 4..at + 6].copy_from_slice(&c.index.to_be_bytes());
        tmd[at + 6..at + 8].copy_from_slice(&c.kind.to_be_bytes());
        tmd[at + 8..at + 16].copy_from_slice(&(c.data.len() as u64).to_be_bytes());
        tmd[at + 16..at + 36].copy_from_slice(&Sha1::digest(&c.data));
    }
    let data: Vec<u8> = contents.iter().flat_map(|c| padded(c.data.clone())).collect();
    let mut header = vec![0u8; 0x20];
    header[0..4].copy_from_slice(&0x20u32.to_be_bytes());
    header[4..6].copy_from_slice(b"Is");
    header[8..12].copy_from_slice(&(cert.len() as u32).to_be_bytes());
    header[0x10..0x14].copy_from_slice(&(ticket.len() as u32).to_be_bytes());
    header[0x14..0x18].copy_from_slice(&(tmd.len() as u32).to_be_bytes());
    header[0x18..0x1c].copy_from_slice(&(data.len() as u32).to_be_bytes());
    header[0x1c..0x20].copy_from_slice(&(o.footer.len() as u32).to_be_bytes());
    [header, cert, ticket, tmd, data, o.footer].into_iter().flat_map(padded).collect()
}

