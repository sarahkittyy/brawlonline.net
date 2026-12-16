//! Nintendo U8 archives (magic 0x55AA382D).
//!
//! Layout as implemented in BrawlLib (BrawlCrate, GPL-3.0): BrawlLib/SSBB/Types/U8.cs,
//! BrawlLib/SSBB/ResourceNodes/Archives/U8Node.cs; cross-checked with
//! https://wiki.tockdom.com/wiki/U8_(File_Format).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use indexmap::IndexMap;

use crate::js::{
    align, copy_into, index_of_zero, latin1_bytes, latin1_slice, put_u24be, put_u32be, read_u24be, read_u32be, Error,
    Result,
};

pub const U8_MAGIC: u32 = 0x55aa382d;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct U8File {
    pub path: String,
    pub data: Vec<u8>,
}

pub fn is_u8(buf: &[u8]) -> bool {
    buf.len() >= 0x20 && buf[0] == 0x55 && buf[1] == 0xaa && buf[2] == 0x38 && buf[3] == 0x2d
}

/// Lists every file in the archive with its full slash-separated path (no leading slash).
pub fn parse_u8(buf: &[u8]) -> Result<Vec<U8File>> {
    if !is_u8(buf) {
        return Err(Error::new("Not a U8 archive"));
    }
    let root_off = read_u32be(buf, 4)? as i64;
    let total = read_u32be(buf, root_off + 8)? as i64;
    let str_base = root_off + total * 12;
    let mut files = Vec::new();
    let name_at = |off: i64| {
        let end = index_of_zero(buf, str_base + off);
        latin1_slice(buf, str_base + off, if end < 0 { buf.len() as i64 } else { end })
    };
    // Directory stack: [endIndex, path]
    let mut stack: Vec<(i64, String)> = vec![(total, String::new())];
    for i in 1..total {
        while stack.len() > 1 && i >= stack[stack.len() - 1].0 {
            stack.pop();
        }
        let n = root_off + i * 12;
        // `buf[n]` past the end is `undefined` (a file); the read after it throws.
        let kind = crate::js::byte(buf, n);
        let name_off = read_u24be(buf, n + 1)? as i64;
        let a = read_u32be(buf, n + 4)? as i64;
        let b = read_u32be(buf, n + 8)? as i64;
        let parent_path = &stack[stack.len() - 1].1;
        let name = name_at(name_off);
        let path = if parent_path.is_empty() { name } else { format!("{parent_path}/{name}") };
        if kind == Some(1) {
            stack.push((b, path));
        } else {
            if a + b > buf.len() as i64 {
                return Err(Error::new(format!("U8: file {path} out of range")));
            }
            files.push(U8File { path, data: buf[a as usize..(a + b) as usize].to_vec() });
        }
    }
    Ok(files)
}

pub struct U8BuildFile<'a> {
    pub path: &'a str,
    pub data: &'a [u8],
}

#[derive(Default)]
struct Dir<'a> {
    name: String,
    dirs: IndexMap<String, Dir<'a>>,
    files: Vec<(String, &'a [u8])>,
}

struct Node<'a> {
    kind: u8,
    name: String,
    parent: usize,
    end: usize,
    data: Option<&'a [u8]>,
}

fn walk<'a>(d: &Dir<'a>, parent: usize, nodes: &mut Vec<Node<'a>>) {
    let idx = nodes.len();
    nodes.push(Node { kind: 1, name: d.name.clone(), parent, end: 0, data: None });
    for (name, data) in &d.files {
        nodes.push(Node { kind: 0, name: name.clone(), parent: idx, end: 0, data: Some(data) });
    }
    for sub in d.dirs.values() {
        walk(sub, idx, nodes);
    }
    nodes[idx].end = nodes.len();
}

/// Builds a U8 archive from flat paths (used by tests). Directories are created implicitly.
pub fn build_u8(files: &[U8BuildFile]) -> Vec<u8> {
    let mut root = Dir::default();
    for f in files {
        let parts: Vec<&str> = f.path.split('/').collect();
        let mut d = &mut root;
        for p in &parts[..parts.len() - 1] {
            d = d.dirs.entry(p.to_string()).or_insert_with(|| Dir { name: p.to_string(), ..Dir::default() });
        }
        d.files.push((parts[parts.len() - 1].to_string(), f.data));
    }
    let mut nodes = Vec::new();
    walk(&root, 0, &mut nodes);
    let mut names = Vec::new();
    let mut strings: Vec<u8> = Vec::new();
    for n in &nodes {
        names.push(strings.len());
        strings.extend(latin1_bytes(&n.name));
        strings.push(0);
    }
    let root_off = 0x20usize;
    let header_size = nodes.len() * 12 + strings.len();
    let data_off = align(root_off + header_size, 0x20);
    let mut cursor = data_off;
    let mut offsets = Vec::new();
    for n in &nodes {
        offsets.push(cursor);
        if let Some(data) = n.data {
            cursor = align(cursor + data.len(), 0x20);
        }
    }
    let mut out = vec![0u8; cursor];
    put_u32be(&mut out, U8_MAGIC, 0);
    put_u32be(&mut out, root_off as u32, 4);
    put_u32be(&mut out, header_size as u32, 8);
    put_u32be(&mut out, data_off as u32, 12);
    for (i, n) in nodes.iter().enumerate() {
        let o = root_off + i * 12;
        out[o] = n.kind;
        put_u24be(&mut out, names[i] as u32, o + 1);
        match n.data {
            None => {
                put_u32be(&mut out, n.parent as u32, o + 4);
                put_u32be(&mut out, n.end as u32, o + 8);
            }
            Some(data) => {
                put_u32be(&mut out, offsets[i] as u32, o + 4);
                put_u32be(&mut out, data.len() as u32, o + 8);
                copy_into(&mut out, data, offsets[i]);
            }
        }
    }
    copy_into(&mut out, &strings, root_off + nodes.len() * 12);
    out
}
