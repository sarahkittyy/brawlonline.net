//! Writes an MDL0 (version 9): the bones of a stock model as they are, with another mesh and other materials.

use super::hang::{Bone, Hung};
use super::material::{Look, MATERIAL_SIZE, REF_SIZE};
use super::maths::{Mat, Vec3};
use crate::brres_edit::{group_size, read_group, write_group};
use std::collections::HashMap;

const HEADER: usize = 0x40;
const INFO: usize = 0x40;
const BONE: usize = 0xD0;
const SECTIONS: usize = 11;
/// Matrices the graphics chip holds at once.
const SLOTS: usize = 10;

fn bad() -> String {
    "Project+'s costume can't be read.".into()
}

fn word(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4).map(|w| u32::from_be_bytes([w[0], w[1], w[2], w[3]])).ok_or_else(bad)
}

fn put(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

/// What of the stock model stays.
pub struct Stock {
    pub name: Vec<u8>,
    pub bones: Vec<Bone>,
    header: Vec<u8>,
    info: Vec<u8>,
    /// The order the bones are placed in: each with its parent.
    tree: Vec<(u16, u16)>,
    records: Vec<Vec<u8>>,
    names: Vec<Vec<u8>>,
}

impl Stock {
    /// The model at `at` of a BRRES.
    pub fn read(brres: &[u8], at: usize, name: Vec<u8>) -> Result<Stock, String> {
        let b = brres;
        if b.get(at..at + 4) != Some(b"MDL0") || word(b, at + 8)? != 9 {
            return Err(bad());
        }
        let section = |i: usize| Ok::<_, String>(at + word(b, at + 0x10 + 4 * i)? as usize);
        let bones = read_group(b, section(1)?)?;
        let mut records = Vec::new();
        let mut out = Vec::new();
        for (name, p) in &bones {
            let record = b.get(*p..*p + BONE).ok_or_else(bad)?.to_vec();
            let bind: [f32; 12] = std::array::from_fn(|i| f32::from_bits(word(b, p + 0x70 + 4 * i).unwrap_or(0)));
            out.push(Bone { name: String::from_utf8_lossy(name).into_owned(), bind: Mat::rows(bind) });
            records.push(record);
        }
        // Links between bones are kept as numbers, to be written again for where the records come to stand.
        let number: HashMap<usize, u32> = bones.iter().enumerate().map(|(i, (_, p))| (*p, i as u32 + 1)).collect();
        for ((_, p), record) in bones.iter().zip(&mut records) {
            for link in [0x5C, 0x60, 0x64, 0x68] {
                let to = word(record, link)? as i32;
                let to = if to == 0 { 0 } else { *number.get(&((*p as i64 + i64::from(to)) as usize)).ok_or_else(bad)? };
                put(record, link, to);
            }
            put(record, 0x6C, 0);
        }
        let info = b.get(at + HEADER..at + HEADER + INFO).ok_or_else(bad)?.to_vec();
        // Each bone has a matrix; the order of placing them names the parents' by its number.
        let bone_of: HashMap<u32, u16> = records.iter().enumerate().map(|(i, r)| Ok((word(r, 0x10)?, i as u16))).collect::<Result<_, String>>()?;
        let mut tree = Vec::new();
        for (name, mut p) in read_group(b, section(0)?)? {
            if name != b"NodeTree" {
                continue;
            }
            while let Some([2, a, b, c, d]) = b.get(p..p + 5) {
                let (bone, parent) = (u16::from_be_bytes([*a, *b]), u16::from_be_bytes([*c, *d]));
                // (The first bone's parent is no bone.)
                let parent = if records.get(usize::from(bone)).map(|r| word(r, 0x5C)).transpose()? == Some(0) { 0 } else { *bone_of.get(&u32::from(parent)).ok_or_else(bad)? };
                tree.push((bone, parent));
                p += 5;
            }
        }
        if out.is_empty() || tree.len() != out.len() || bone_of.len() != out.len() {
            return Err(bad());
        }
        for (i, record) in records.iter_mut().enumerate() {
            put(record, 0x10, i as u32);
        }
        Ok(Stock { name, bones: out, header: b[at..at + HEADER].to_vec(), info, tree, records, names: bones.into_iter().map(|b| b.0).collect() })
    }
}

/// A part of the new mesh.
pub struct Mesh {
    pub look: usize,
    /// The bone whose being shown shows it.
    pub shown_by: usize,
    /// The game draws the solid ones in this order.
    pub turn: u8,
    pub points: Vec<Hung>,
    pub colours: Vec<[u8; 4]>,
    pub uvs: Vec<Vec<[f32; 2]>>,
    pub triangles: Vec<[u32; 3]>,
}

pub struct Texture {
    pub name: String,
    pub has_palette: bool,
}

/// Rows of numbers without doubles.
struct Rows<const N: usize> {
    rows: Vec<[u32; N]>,
    of: HashMap<[u32; N], u16>,
}

impl<const N: usize> Rows<N> {
    fn new() -> Self {
        Rows { rows: Vec::new(), of: HashMap::new() }
    }
    fn add(&mut self, v: [f32; N]) -> Result<u16, String> {
        // (-0.0 and 0.0 are one.)
        let key = v.map(|x| (x + 0.0).to_bits());
        if let Some(&i) = self.of.get(&key) {
            return Ok(i);
        }
        let i = u16::try_from(self.rows.len()).ok().filter(|&i| i < u16::MAX).ok_or("The Melee costume has a part with too many points.")?;
        self.rows.push(key);
        self.of.insert(key, i);
        Ok(i)
    }
    fn bytes(&self) -> Vec<u8> {
        self.rows.iter().flatten().flat_map(|v| v.to_be_bytes()).collect()
    }
    fn ends(&self) -> ([f32; N], [f32; N]) {
        let mut ends = ([f32::MAX; N], [f32::MIN; N]);
        for r in &self.rows {
            for (k, v) in r.iter().enumerate() {
                let v = f32::from_bits(*v);
                (ends.0[k], ends.1[k]) = (ends.0[k].min(v), ends.1[k].max(v));
            }
        }
        ends
    }
}

/// The file as it grows, and the places in it that want a name's offset.
struct Out {
    b: Vec<u8>,
    /// Where the offset goes, what it is counted from, the name.
    names: Vec<(usize, usize, Vec<u8>)>,
}

impl Out {
    fn align(&mut self) -> usize {
        let to = self.b.len().next_multiple_of(0x20);
        self.b.resize(to, 0);
        to
    }
    /// A section's list of names, written once its data stand; returns where it is.
    fn group(&mut self, count: usize) -> usize {
        while self.b.len() % 4 != 0 {
            self.b.push(0);
        }
        let at = self.b.len();
        self.b.resize(at + group_size(count), 0);
        at
    }
    fn fill_group(&mut self, at: usize, entries: &[(Vec<u8>, usize)]) {
        let with: Vec<_> = entries.iter().map(|(n, p)| (n.clone(), 0, *p)).collect();
        write_group(&mut self.b, at, &with);
        for (i, (name, _)) in entries.iter().enumerate() {
            self.names.push((at + 8 + 16 * (i + 1) + 8, at, name.clone()));
        }
    }
    /// A record with its size and its way back to the model in front.
    fn record(&mut self, bytes: &[u8], name_at: usize, name: &[u8]) -> usize {
        let at = self.align();
        self.b.extend_from_slice(bytes);
        self.align();
        let size = (self.b.len() - at) as u32;
        put(&mut self.b, at, size);
        put(&mut self.b, at + 4, (at as u32).wrapping_neg());
        self.names.push((at + name_at, at, name.to_vec()));
        at
    }
}

fn list_record(head: usize, number: usize, kind: [u32; 2], stride: u8, count: usize, data: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; head];
    put(&mut r, 8, head as u32);
    put(&mut r, 0x10, number as u32);
    put(&mut r, 0x14, kind[0]);
    put(&mut r, 0x18, kind[1]);
    (r[0x1D], r[0x1E], r[0x1F]) = (stride, (count >> 8) as u8, count as u8);
    r.extend_from_slice(data);
    r
}

/// The matrices points hang from: a bone's own has the bone's number, mixes come after the last bone's.
struct Nodes {
    bones: usize,
    mixes: Vec<Vec<(u16, f32)>>,
    of_mix: HashMap<Vec<(usize, u32)>, u16>,
}

impl Nodes {
    fn of(&mut self, weights: &[(usize, f32)]) -> Result<u16, String> {
        if let [(bone, _)] = weights {
            return Ok(*bone as u16);
        }
        let key: Vec<(usize, u32)> = weights.iter().map(|w| (w.0, w.1.to_bits())).collect();
        if let Some(&n) = self.of_mix.get(&key) {
            return Ok(n);
        }
        let n = u16::try_from(self.bones + self.mixes.len()).map_err(|_| bad())?;
        self.mixes.push(weights.iter().map(|w| (w.0 as u16, w.1)).collect());
        self.of_mix.insert(key, n);
        Ok(n)
    }
}

/// The triangles in groups that need at most ten matrices each, as the chip has room for; then as strips.
fn draw_list(mesh: &Mesh, nodes: &[u16], own: &dyn Fn(&mut Vec<u8>, usize), by_surface: Option<usize>) -> Vec<u8> {
    let mut groups: Vec<(Vec<u16>, Vec<[u32; 3]>)> = Vec::new();
    for t in &mesh.triangles {
        let mut need: Vec<u16> = t.iter().map(|&p| nodes[p as usize]).collect();
        need.sort_unstable();
        need.dedup();
        let fits = groups.iter_mut().find_map(|(has, list)| {
            let more: Vec<u16> = need.iter().copied().filter(|n| !has.contains(n)).collect();
            (has.len() + more.len() <= SLOTS).then(|| {
                has.extend(more);
                list
            })
        });
        match fits {
            Some(list) => list.push(*t),
            None => groups.push((need, vec![*t])),
        }
    }
    let mut out = Vec::new();
    for (mut has, list) in groups {
        has.sort_unstable();
        let load = |out: &mut Vec<u8>, command: u8, to: &dyn Fn(usize) -> u16| {
            for (i, n) in has.iter().enumerate() {
                out.push(command);
                out.extend_from_slice(&n.to_be_bytes());
                out.extend_from_slice(&to(i).to_be_bytes());
            }
        };
        if by_surface.is_some() {
            load(&mut out, 0x30, &|i| 0xB078 + 12 * i as u16);
        }
        load(&mut out, 0x20, &|i| 0xB000 + 12 * i as u16);
        load(&mut out, 0x28, &|i| 0x8400 + 9 * i as u16);
        let mut draw = |command: u8, points: &[u32]| {
            for points in points.chunks(if command == 0x90 { 65_535 / 3 * 3 } else { 65_535 }) {
                out.push(command);
                out.extend_from_slice(&(points.len() as u16).to_be_bytes());
                for &p in points {
                    let slot = has.iter().position(|n| *n == nodes[p as usize]).unwrap_or(0) as u8;
                    out.push(3 * slot);
                    if by_surface.is_some() {
                        out.push(30 + 3 * slot);
                    }
                    own(&mut out, p as usize);
                }
            }
        };
        let (strips, rest) = strips(&list);
        strips.iter().for_each(|s| draw(0x98, s));
        if !rest.is_empty() {
            draw(0x90, &rest);
        }
    }
    out.resize(out.len().next_multiple_of(0x20), 0);
    out
}

/// Triangles that share sides in rows, and the rest one by one.
fn strips(list: &[[u32; 3]]) -> (Vec<Vec<u32>>, Vec<u32>) {
    let mut by_side: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, t) in list.iter().enumerate() {
        for k in 0..3 {
            by_side.entry((t[k], t[(k + 1) % 3])).or_default().push(i);
        }
    }
    let mut used = vec![false; list.len()];
    let (mut out, mut rest) = (Vec::new(), Vec::new());
    for i in 0..list.len() {
        if used[i] {
            continue;
        }
        let mut best: (Vec<u32>, Vec<usize>) = (Vec::new(), Vec::new());
        for k in 0..3 {
            let (mut strip, mut taken) = (vec![list[i][k], list[i][(k + 1) % 3], list[i][(k + 2) % 3]], vec![i]);
            while strip.len() < 60_000 {
                let n = strip.len();
                // (Every second triangle of a strip is turned round.)
                let side = if n % 2 == 1 { (strip[n - 1], strip[n - 2]) } else { (strip[n - 2], strip[n - 1]) };
                let next = by_side.get(&side).and_then(|l| l.iter().copied().find(|j| !used[*j] && !taken.contains(j)));
                let Some(next) = next else { break };
                let t = list[next];
                let Some(third) = t.iter().copied().find(|p| *p != side.0 && *p != side.1) else { break };
                strip.push(third);
                taken.push(next);
                if taken.len() > 400 {
                    break;
                }
            }
            if taken.len() > best.1.len() {
                best = (strip, taken);
            }
        }
        best.1.iter().for_each(|&j| used[j] = true);
        if best.1.len() > 1 { out.push(best.0) } else { rest.extend(list[i]) }
    }
    (out, rest)
}

/// The model in a BRRES of its own. `looks`: each material with its name; nothing is drawn with the steel copies among them
/// until the game asks.
pub fn write(stock: &Stock, meshes: &[Mesh], looks: &[(String, Look)], textures: &[Texture]) -> Result<Vec<u8>, String> {
    let bones = stock.bones.len();
    let mut nodes = Nodes { bones, mixes: Vec::new(), of_mix: HashMap::new() };
    let point_nodes: Vec<Vec<u16>> = meshes.iter().map(|m| m.points.iter().map(|p| nodes.of(&p.weights)).collect::<Result<_, _>>()).collect::<Result<_, String>>()?;
    let node_count = bones + nodes.mixes.len();

    let mut o = Out { b: stock.header.clone(), names: vec![(0x3C, 0, stock.name.clone())] };
    o.b.extend_from_slice(&stock.info);
    let table = o.b.len();
    o.b.extend_from_slice(&(node_count as u32).to_be_bytes());
    (0..bones as u32).chain(nodes.mixes.iter().map(|_| u32::MAX)).for_each(|v| o.b.extend_from_slice(&v.to_be_bytes()));
    let mut sections = [0usize; SECTIONS];

    // What is done for a frame, in order: the bones placed, mixed, the solid parts drawn, then the see-through ones.
    let mut mix = Vec::new();
    let mut mixed: Vec<u16> = nodes.mixes.iter().flatten().map(|m| m.0).collect();
    mixed.sort_unstable();
    mixed.dedup();
    for bone in mixed {
        mix.push(5);
        mix.extend_from_slice(&bone.to_be_bytes());
        mix.extend_from_slice(&bone.to_be_bytes());
    }
    for (i, parts) in nodes.mixes.iter().enumerate() {
        mix.push(3);
        mix.extend_from_slice(&((bones + i) as u16).to_be_bytes());
        mix.push(parts.len() as u8);
        for (n, weight) in parts {
            mix.extend_from_slice(&n.to_be_bytes());
            mix.extend_from_slice(&weight.to_be_bytes());
        }
    }
    let draws = |see_through: bool| {
        let mut d = Vec::new();
        for (i, m) in meshes.iter().enumerate().filter(|(_, m)| looks[m.look].1.see_through == see_through) {
            d.push(4);
            [m.look, i, m.shown_by].iter().for_each(|v| d.extend_from_slice(&(*v as u16).to_be_bytes()));
            d.push(if see_through { (d.len() / 8).min(250) as u8 } else { m.turn });
        }
        d
    };
    let tree = stock.tree.iter().flat_map(|(bone, parent)| [[2].as_slice(), &bone.to_be_bytes(), &parent.to_be_bytes()].concat()).collect();
    let mut lists = vec![("NodeTree", tree), ("NodeMix", mix), ("DrawOpa", draws(false)), ("DrawXlu", draws(true))];
    lists.retain(|(_, l)| !l.is_empty());
    sections[0] = o.group(lists.len());
    let entries: Vec<_> = lists
        .iter()
        .map(|(name, l)| {
            let at = o.b.len();
            o.b.extend_from_slice(l);
            o.b.push(1);
            (name.as_bytes().to_vec(), at)
        })
        .collect();
    o.fill_group(sections[0], &entries);

    sections[1] = o.group(stock.records.len());
    let first = o.b.len();
    let mut entries = Vec::new();
    for (i, (record, name)) in stock.records.iter().zip(&stock.names).enumerate() {
        let at = first + BONE * i;
        o.b.extend_from_slice(record);
        put(&mut o.b, at + 4, (at as u32).wrapping_neg());
        for link in [0x5C, 0x60, 0x64, 0x68] {
            let to = word(record, link)?;
            let offset = if to == 0 { 0 } else { (to as i32 - 1 - i as i32) * BONE as i32 };
            put(&mut o.b, at + link, offset as u32);
        }
        o.names.push((at + 8, at, name.clone()));
        entries.push((name.clone(), at));
    }
    o.fill_group(sections[1], &entries);

    // Each part's lists of points, and the part itself.
    struct Lists {
        places: Rows<3>,
        normals: Rows<3>,
        colours: Vec<[u8; 4]>,
        uvs: Vec<Rows<2>>,
        draw: Vec<u8>,
        first_uv: usize,
        uses: Vec<u16>,
        drawn: usize,
    }
    let mut first_uv = 0;
    let mut all = Vec::new();
    for (mesh, nodes) in meshes.iter().zip(&point_nodes) {
        let mut l = Lists { places: Rows::new(), normals: Rows::new(), colours: Vec::new(), uvs: mesh.uvs.iter().map(|_| Rows::new()).collect(), draw: Vec::new(), first_uv, uses: nodes.clone(), drawn: 0 };
        let mut numbers: Vec<Vec<u16>> = Vec::with_capacity(mesh.points.len());
        let mut colour_of: HashMap<[u8; 4], u16> = HashMap::new();
        for (i, p) in mesh.points.iter().enumerate() {
            // One bone's points are kept in its own axes, mixed ones where the body stands.
            let (place, normal): (Vec3, Vec3) = match p.weights[..] {
                [(bone, _)] => {
                    let back = stock.bones[bone].bind.inverse().ok_or_else(bad)?;
                    (back.point(p.place), stock.bones[bone].bind.inverse().ok_or_else(bad)?.normal(p.normal))
                }
                _ => (p.place, p.normal),
            };
            let colour = mesh.colours[i];
            let next = colour_of.len() as u16;
            let colour = *colour_of.entry(colour).or_insert_with(|| {
                l.colours.push(colour);
                next
            });
            // (Steps too small to see, so that equal ones are found equal.)
            let step = |v: f32, by: f32| (v * by).round() / by;
            let mut n = vec![l.places.add(place.map(|v| step(v, 4096.0)))?, l.normals.add(normal.map(|v| step(v, 128.0)))?, colour];
            for (rows, uv) in l.uvs.iter_mut().zip(&mesh.uvs) {
                n.push(rows.add(uv[i].map(|v| step(v, 4096.0)))?);
            }
            numbers.push(n);
        }
        l.draw = draw_list(mesh, nodes, &|out, p| numbers[p].iter().for_each(|n| out.extend_from_slice(&n.to_be_bytes())), Some(mesh.uvs.len()));
        l.uses.sort_unstable();
        l.uses.dedup();
        l.drawn = 3 * mesh.triangles.len();
        first_uv += l.uvs.len();
        all.push(l);
    }
    let name = |kind: &str, i: usize| format!("{kind}{i}").into_bytes();
    sections[2] = o.group(all.len());
    let mut entries = Vec::new();
    for (i, l) in all.iter().enumerate() {
        let mut r = list_record(0x40, i, [1, 4], 12, l.places.rows.len(), &l.places.bytes());
        let (low, high) = l.places.ends();
        low.iter().chain(&high).enumerate().for_each(|(k, v)| put(&mut r, 0x20 + 4 * k, v.to_bits()));
        entries.push((name("polygon", i), o.record(&r, 0xC, &name("polygon", i))));
    }
    o.fill_group(sections[2], &entries);
    sections[3] = o.group(all.len());
    let mut entries = Vec::new();
    for (i, l) in all.iter().enumerate() {
        let r = list_record(0x20, i, [0, 4], 12, l.normals.rows.len(), &l.normals.bytes());
        entries.push((name("polygon", i), o.record(&r, 0xC, &name("polygon", i))));
    }
    o.fill_group(sections[3], &entries);
    sections[4] = o.group(all.len());
    let mut entries = Vec::new();
    for (i, l) in all.iter().enumerate() {
        let mut r = list_record(0x20, i, [1, 5], 0, l.colours.len(), l.colours.as_flattened());
        // (A colour list's row size stands one byte before the others'.)
        r[0x1C] = 4;
        r[0x1D] = 0;
        entries.push((name("polygon", i), o.record(&r, 0xC, &name("polygon", i))));
    }
    o.fill_group(sections[4], &entries);
    if first_uv > 0 {
        sections[5] = o.group(first_uv);
        let mut entries = Vec::new();
        for (i, rows) in all.iter().flat_map(|l| &l.uvs).enumerate() {
            let mut r = list_record(0x40, i, [1, 4], 8, rows.rows.len(), &rows.bytes());
            let (low, high) = rows.ends();
            low.iter().chain(&high).enumerate().for_each(|(k, v)| put(&mut r, 0x20 + 4 * k, v.to_bits()));
            entries.push((name("#", i), o.record(&r, 0xC, &name("#", i))));
        }
        o.fill_group(sections[5], &entries);
    }

    sections[6] = o.group(looks.len());
    let mut entries = Vec::new();
    for (i, (name, look)) in looks.iter().enumerate() {
        let at = o.record(&look.record(), 8, name.as_bytes());
        put(&mut o.b, at + 0xC, i as u32);
        for (k, r) in look.refs.iter().enumerate() {
            let from = at + MATERIAL_SIZE + REF_SIZE * k;
            let texture = &textures[r.texture];
            o.names.push((from, from, texture.name.as_bytes().to_vec()));
            if texture.has_palette {
                o.names.push((from + 4, from, texture.name.as_bytes().to_vec()));
            }
        }
        entries.push((name.as_bytes().to_vec(), at));
    }
    let materials = entries.clone();
    o.fill_group(sections[6], &entries);

    // Shaders: one for each kind, named once for every material that uses it.
    sections[7] = o.group(looks.len());
    let mut made: HashMap<&[u8], usize> = HashMap::new();
    let mut entries = Vec::new();
    for ((name, look), (_, material)) in looks.iter().zip(&materials) {
        let at = match made.get(look.shader.as_slice()) {
            Some(&at) => at,
            None => {
                let at = o.align();
                o.b.extend_from_slice(&look.shader);
                put(&mut o.b, at + 4, (at as u32).wrapping_neg());
                put(&mut o.b, at + 8, made.len() as u32);
                made.insert(&look.shader, at);
                at
            }
        };
        put(&mut o.b, material + 0x28, (at - material) as u32);
        entries.push((name.as_bytes().to_vec(), at));
    }
    o.fill_group(sections[7], &entries);

    sections[8] = o.group(all.len());
    let mut entries = Vec::new();
    for (i, (l, mesh)) in all.iter().zip(meshes).enumerate() {
        let uvs = l.uvs.len();
        // Its matrix, the one its surface's direction takes, then numbers of two bytes for all it has.
        let low: u32 = 1 | 1 << (1 + uvs) | 3 << 9 | 3 << 11 | 3 << 13;
        let high: u32 = (0..uvs).map(|k| 3 << (2 * k)).sum();
        let specs = 1 | 1 << 2 | (uvs as u32) << 4;
        let mut r = vec![0u8; 0x64];
        put(&mut r, 8, u32::MAX);
        put(&mut r, 0xC, low);
        put(&mut r, 0x10, high);
        put(&mut r, 0x14, specs);
        r.extend_from_slice(&(l.uses.len() as u32).to_be_bytes());
        l.uses.iter().for_each(|n| r.extend_from_slice(&n.to_be_bytes()));
        r.resize(r.len().next_multiple_of(0x20), 0);
        let how = r.len();
        // How the points are written, for the chip.
        r.resize(how + 10, 0);
        for (command, v) in [(0x0850u16, low), (0x0860, high)] {
            r.extend_from_slice(&command.to_be_bytes());
            r.extend_from_slice(&v.to_be_bytes());
        }
        r.extend_from_slice(&[0x10, 0, 0, 0x10, 0x08]);
        r.extend_from_slice(&specs.to_be_bytes());
        r.push(0);
        r.extend_from_slice(&[0x08, 0x70, 0x41, 0x37, 0x70, 0x09, 0x08, 0x80, 0xC8, 0x24, 0x12, 0x09, 0x08, 0x90, 0x04, 0x82, 0x41, 0x20]);
        r.resize(how + 0xE0, 0);
        let draw = r.len();
        r.extend_from_slice(&l.draw);
        put(&mut r, 0x18, 0xE0);
        put(&mut r, 0x1C, 0x80);
        put(&mut r, 0x20, (how - 0x18) as u32);
        put(&mut r, 0x24, l.draw.len() as u32);
        put(&mut r, 0x28, l.draw.len() as u32);
        put(&mut r, 0x2C, (draw - 0x24) as u32);
        put(&mut r, 0x30, 1 | 1 << (1 + uvs) | 1 << 9 | 1 << 10 | 1 << 11 | (0..uvs).map(|k| 1 << (13 + k)).sum::<u32>());
        put(&mut r, 0x3C, i as u32);
        put(&mut r, 0x40, l.drawn as u32);
        put(&mut r, 0x44, mesh.triangles.len() as u32);
        r[0x48..0x60].fill(0xFF);
        for (at, v) in [(0x48, i), (0x4A, i), (0x4C, i)].into_iter().chain((0..uvs).map(|k| (0x50 + 2 * k, l.first_uv + k))) {
            r[at..at + 2].copy_from_slice(&(v as u16).to_be_bytes());
        }
        put(&mut r, 0x60, 0x64);
        entries.push((name("polygon", i), o.record(&r, 0x38, &name("polygon", i))));
    }
    o.fill_group(sections[8], &entries);

    // Who uses which texture: the game goes by these lists when it puts them on.
    for (section, palettes) in [(9, false), (10, true)] {
        let users: Vec<(usize, Vec<(usize, usize)>)> = textures
            .iter()
            .enumerate()
            .filter(|(_, t)| !palettes || t.has_palette)
            .map(|(i, _)| {
                let of = looks.iter().zip(&materials).flat_map(|((_, l), (_, at))| l.refs.iter().enumerate().filter(|(_, r)| r.texture == i).map(move |(k, _)| (*at, at + MATERIAL_SIZE + REF_SIZE * k)));
                (i, of.collect())
            })
            .collect();
        let users: Vec<_> = users.into_iter().filter(|u| !u.1.is_empty()).collect();
        if users.is_empty() {
            continue;
        }
        sections[section] = o.group(users.len());
        let mut entries = Vec::new();
        for (i, uses) in users {
            let at = o.b.len();
            o.b.extend_from_slice(&(uses.len() as u32).to_be_bytes());
            for (material, from) in uses {
                o.b.extend_from_slice(&((material as i64 - at as i64) as i32).to_be_bytes());
                o.b.extend_from_slice(&((from as i64 - at as i64) as i32).to_be_bytes());
            }
            entries.push((textures[i].name.as_bytes().to_vec(), at));
        }
        o.fill_group(sections[section], &entries);
    }

    let size = o.align();
    put(&mut o.b, 4, size as u32);
    sections.iter().enumerate().for_each(|(i, s)| put(&mut o.b, 0x10 + 4 * i, *s as u32));
    let info = HEADER;
    put(&mut o.b, info + 0x10, all.iter().map(|l| l.drawn as u32).sum());
    put(&mut o.b, info + 0x14, meshes.iter().map(|m| m.triangles.len() as u32).sum());
    put(&mut o.b, info + 0x1C, node_count as u32);
    // (Directions and mirrored textures want matrices of their own: both are worked out.)
    o.b[info + 0x20..info + 0x22].fill(1);
    put(&mut o.b, info + 0x24, (table - info) as u32);
    Ok(in_brres(o, &stock.name))
}

fn in_brres(o: Out, name: &[u8]) -> Vec<u8> {
    const FOLDER: &[u8] = b"3DModels(NW4R)";
    const AT: usize = 0x80;
    let mut b = vec![0u8; AT];
    b.extend_from_slice(&o.b);
    put(&mut b, AT + 0xC, (AT as u32).wrapping_neg());
    let mut wanted: Vec<&[u8]> = o.names.iter().map(|n| n.2.as_slice()).chain([FOLDER, name]).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let mut place: HashMap<&[u8], usize> = HashMap::new();
    for n in wanted {
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend_from_slice(&(n.len() as u32).to_be_bytes());
        place.insert(n, b.len());
        b.extend_from_slice(n);
        b.push(0);
    }
    b.resize(b.len().next_multiple_of(0x20), 0);
    for (at, from, n) in &o.names {
        put(&mut b, AT + at, (place[n.as_slice()] - AT - from) as u32);
    }
    let size = b.len() as u32;
    b[..8].copy_from_slice(b"bres\xFE\xFF\0\0");
    put(&mut b, 8, size);
    b[0xC..0x10].copy_from_slice(&[0, 0x10, 0, 2]);
    b[0x10..0x14].copy_from_slice(b"root");
    put(&mut b, 0x14, 0x58);
    write_group(&mut b, 0x18, &[(FOLDER.to_vec(), place[FOLDER], 0x40)]);
    write_group(&mut b, 0x40, &[(name.to_vec(), place[name], AT)]);
    b
}
