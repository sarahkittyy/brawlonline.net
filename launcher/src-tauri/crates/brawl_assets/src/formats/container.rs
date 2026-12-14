//! Recursive view over nested Brawl containers: compressed streams, ARC, U8 and BRRES.
//!
//! Every node has a slash-separated path made of ARC entry names (`MiscData[0]`), U8 paths, and BRRES
//! sub-file names (`Textures(NW4R)/MenMainBtn01`), e.g. `MiscData[0]/Textures(NW4R)/MenMainBtn01`.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use super::arc::{is_arc, parse_arc};
use super::brres::{is_brres, list_brres_textures, parse_brres, BrresTexture};
use super::lz77::{decompress, detect_compression};
use super::rfnt::is_rfnt;
use super::u8::{is_u8, parse_u8};
use crate::js::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Arc,
    U8,
    Brres,
    Rfnt,
    Data,
}

impl NodeKind {
    /// The TypeScript's name of the kind: "arc", "u8", "brres", "rfnt" or "data".
    pub fn name(self) -> &'static str {
        match self {
            NodeKind::Arc => "arc",
            NodeKind::U8 => "u8",
            NodeKind::Brres => "brres",
            NodeKind::Rfnt => "rfnt",
            NodeKind::Data => "data",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerNode {
    pub path: String,
    pub kind: NodeKind,
    /// Decompressed bytes.
    pub data: Vec<u8>,
    pub compressed: bool,
}

/// Decompresses `buf` if it is a Nintendo-compressed stream whose payload is a recognised container.
/// Returns the decompressed bytes, or `None` when `buf` is to be taken as it is.
pub fn unwrap(buf: &[u8]) -> Option<Vec<u8>> {
    if detect_compression(buf).is_some() {
        // An error: not actually compressed.
        if let Ok(out) = decompress(buf) {
            if kind_of(&out) != NodeKind::Data {
                return Some(out);
            }
        }
    }
    None
}

pub fn kind_of(buf: &[u8]) -> NodeKind {
    if is_arc(buf) {
        return NodeKind::Arc;
    }
    if is_u8(buf) {
        return NodeKind::U8;
    }
    if is_brres(buf) {
        return NodeKind::Brres;
    }
    if is_rfnt(buf) {
        return NodeKind::Rfnt;
    }
    NodeKind::Data
}

/// The TypeScript's generator: nodes come one at a time, and an archive is only opened when the node
/// after it is asked for, so a caller that stops early never meets a later archive's error.
pub struct Walk {
    /// What is left to visit, the next one last.
    stack: Vec<(Vec<u8>, String)>,
    /// The archive whose node was just given: its entries are listed when the next node is asked for.
    opened: Option<(NodeKind, Vec<u8>, String)>,
    failed: bool,
}

/// Walks a file (and everything nested in it), yielding every container/leaf node.
pub fn walk(buf: &[u8]) -> Walk {
    walk_from(buf, "")
}

pub fn walk_from(buf: &[u8], base_path: &str) -> Walk {
    Walk { stack: vec![(buf.to_vec(), base_path.to_string())], opened: None, failed: false }
}

impl Walk {
    fn open(&mut self, kind: NodeKind, data: &[u8], base_path: &str) -> Result<()> {
        let join = |p: &str| if base_path.is_empty() { p.to_string() } else { format!("{base_path}/{p}") };
        let mut children: Vec<(Vec<u8>, String)> = Vec::new();
        if kind == NodeKind::Arc {
            for e in parse_arc(data)?.entries {
                if !e.data.is_empty() {
                    let path = join(&e.name);
                    children.push((e.data, path));
                }
            }
        } else if kind == NodeKind::U8 {
            for f in parse_u8(data)? {
                let path = join(&f.path);
                children.push((f.data, path));
            }
        }
        children.reverse();
        self.stack.extend(children);
        Ok(())
    }
}

impl Iterator for Walk {
    type Item = Result<ContainerNode>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        if let Some((kind, data, path)) = self.opened.take() {
            if let Err(err) = self.open(kind, &data, &path) {
                self.failed = true;
                return Some(Err(err));
            }
        }
        let (buf, path) = self.stack.pop()?;
        let (data, compressed) = match unwrap(&buf) {
            Some(out) => (out, true),
            None => (buf, false),
        };
        let kind = kind_of(&data);
        if kind == NodeKind::Arc || kind == NodeKind::U8 {
            self.opened = Some((kind, data.clone(), path.clone()));
        }
        Some(Ok(ContainerNode { path, kind, data, compressed }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundTexture {
    pub tex: super::brres::Tex0Info,
    pub palette: Option<super::brres::Plt0Info>,
    pub brres_path: String,
    pub path: String,
}

impl FoundTexture {
    /// The texture and its palette, as `decodeTex0(t.tex, t.palette)` took them.
    pub fn texture(&self) -> BrresTexture {
        BrresTexture { tex: self.tex.clone(), palette: self.palette.clone() }
    }
}

/// Lists every TEX0 in every BRRES nested anywhere in `buf`.
pub fn find_textures(buf: &[u8]) -> Result<Vec<FoundTexture>> {
    let mut out = Vec::new();
    for node in walk(buf) {
        let node = node?;
        if node.kind != NodeKind::Brres {
            continue;
        }
        for t in list_brres_textures(&parse_brres(&node.data)?)? {
            let path = format!("{}Textures(NW4R)/{}", if node.path.is_empty() { String::new() } else { format!("{}/", node.path) }, t.tex.name);
            out.push(FoundTexture { tex: t.tex, palette: t.palette, brres_path: node.path.clone(), path });
        }
    }
    Ok(out)
}

/// Lists every RFNT nested anywhere in `buf`: its path and bytes.
pub fn find_fonts(buf: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    for node in walk(buf) {
        let node = node?;
        if node.kind == NodeKind::Rfnt {
            out.push((node.path, node.data));
        }
    }
    Ok(out)
}
