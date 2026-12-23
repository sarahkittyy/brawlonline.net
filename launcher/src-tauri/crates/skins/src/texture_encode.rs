//! Pictures as the GX textures a costume holds, each in the format and size the game's file has it, so
//! that a repainted texture takes exactly the bytes of the one it replaces (texture_skins.rs). Also reads
//! the .dds pictures of texture packs.

use crate::extra_slots::Image;
use ppo_brawl_assets::formats::gx::gx_format;

/// Scaled to `w` x `h`: every pixel the average of those it covers (colours weighed by their alpha).
pub fn scaled(img: &Image, w: u32, h: u32) -> Image {
    if (img.width, img.height) == (w, h) {
        return img.clone();
    }
    if img.width < w || img.height < h {
        return img.resized(w, h);
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    let span = |i: u32, of: u32, from: u32| (i * from / of, ((i + 1) * from).div_ceil(of).min(from));
    for y in 0..h {
        let (y0, y1) = span(y, h, img.height);
        for x in 0..w {
            let (x0, x1) = span(x, w, img.width);
            let (mut by_alpha, mut plain, mut alpha) = ([0u64; 3], [0u64; 3], 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &img.rgba[((sy * img.width + sx) * 4) as usize..][..4];
                    alpha += u64::from(p[3]);
                    for c in 0..3 {
                        by_alpha[c] += u64::from(p[c]) * u64::from(p[3]);
                        plain[c] += u64::from(p[c]);
                    }
                }
            }
            let n = u64::from((x1 - x0) * (y1 - y0));
            for c in 0..3 {
                rgba.push(by_alpha[c].checked_div(alpha).unwrap_or(plain[c] / n) as u8);
            }
            rgba.push((alpha / n) as u8);
        }
    }
    Image { width: w, height: h, rgba }
}

fn grey(p: [u8; 4]) -> u32 {
    (u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8
}

/// A value of eight bits in four.
fn four(v: u32) -> u32 {
    (v * 15 + 127) / 255
}

fn rgb565(p: [u8; 4]) -> u16 {
    let to = |v: u8, max: u32| ((u32::from(v) * max + 127) / 255) as u16;
    (to(p[0], 31) << 11) | (to(p[1], 63) << 5) | to(p[2], 31)
}

fn from565(v: u16) -> [i32; 3] {
    let (r, g, b) = (i32::from(v >> 11), i32::from((v >> 5) & 63), i32::from(v & 31));
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

pub fn rgb5a3(p: [u8; 4]) -> u16 {
    let to = |v: u8, max: u32| ((u32::from(v) * max + 127) / 255) as u16;
    if p[3] >= 0xE0 {
        0x8000 | (to(p[0], 31) << 10) | (to(p[1], 31) << 5) | to(p[2], 31)
    } else {
        (to(p[3], 7) << 12) | (to(p[0], 15) << 8) | (to(p[1], 15) << 4) | to(p[2], 15)
    }
}

/// The blocks of a format: width, height, bytes.
fn block(format: u32) -> Option<(usize, usize)> {
    Some(match format {
        gx_format::I4 | gx_format::C4 | gx_format::CMPR => (8, 8),
        gx_format::I8 | gx_format::IA4 | gx_format::C8 => (8, 4),
        gx_format::IA8 | gx_format::RGB565 | gx_format::RGB5A3 | gx_format::RGBA8 => (4, 4),
        _ => return None,
    })
}

/// `img`'s blocks in the order of the file (a block past the edge repeats the last pixels).
fn blocks(img: &Image, bw: usize, bh: usize, mut each: impl FnMut(&[[u8; 4]])) {
    let (w, h) = (img.width as usize, img.height as usize);
    let mut px = vec![[0; 4]; bw * bh];
    for by in 0..h.div_ceil(bh) {
        for bx in 0..w.div_ceil(bw) {
            for (i, p) in px.iter_mut().enumerate() {
                let (x, y) = ((bx * bw + i % bw).min(w - 1), (by * bh + i / bw).min(h - 1));
                p.copy_from_slice(&img.rgba[(y * w + x) * 4..][..4]);
            }
            each(&px);
        }
    }
}

/// `img` in a format without a palette; None for one it can't write.
pub fn encode(format: u32, img: &Image) -> Option<Vec<u8>> {
    let (bw, bh) = block(format).filter(|_| format != gx_format::C4 && format != gx_format::C8)?;
    let mut out = Vec::new();
    blocks(img, bw, bh, |px| match format {
        gx_format::I4 => out.extend(px.as_chunks::<2>().0.iter().map(|p| ((four(grey(p[0])) << 4) | four(grey(p[1]))) as u8)),
        gx_format::I8 => out.extend(px.iter().map(|&p| grey(p) as u8)),
        gx_format::IA4 => out.extend(px.iter().map(|&p| ((four(u32::from(p[3])) << 4) | four(grey(p))) as u8)),
        gx_format::IA8 => px.iter().for_each(|&p| out.extend([p[3], grey(p) as u8])),
        gx_format::RGB565 => px.iter().for_each(|&p| out.extend(rgb565(p).to_be_bytes())),
        gx_format::RGB5A3 => px.iter().for_each(|&p| out.extend(rgb5a3(p).to_be_bytes())),
        gx_format::RGBA8 => {
            px.iter().for_each(|p| out.extend([p[3], p[0]]));
            px.iter().for_each(|p| out.extend([p[1], p[2]]));
        }
        _ => {
            for (sx, sy) in [(0, 0), (4, 0), (0, 4), (4, 4)] {
                out.extend(dxt1(&std::array::from_fn(|i| px[(sy + i / 4) * 8 + sx + i % 4])));
            }
        }
    });
    Some(out)
}

/// The indices of `img` into `palette`, in C8's or C4's tiles.
pub fn encode_indices(format: u32, img: &Image, palette: &[[u8; 4]]) -> Option<Vec<u8>> {
    let (bw, bh) = block(format).filter(|_| format == gx_format::C4 || format == gx_format::C8)?;
    let mut known = std::collections::HashMap::new();
    let mut index = |p: [u8; 4]| {
        *known.entry(p).or_insert_with(|| {
            let far = |q: &[u8; 4]| (0..4).map(|c| (i32::from(p[c]) - i32::from(q[c])).pow(2)).sum::<i32>();
            palette.iter().enumerate().min_by_key(|(_, q)| far(q)).map_or(0, |(i, _)| i as u8)
        })
    };
    let mut out = Vec::new();
    blocks(img, bw, bh, |px| {
        if format == gx_format::C8 {
            out.extend(px.iter().map(|&p| index(p)));
        } else {
            out.extend(px.as_chunks::<2>().0.iter().map(|p| (index(p[0]) << 4) | index(p[1])));
        }
    });
    Some(out)
}

/// A 4x4 block as GX's DXT1: its two colours are on the line the block's colours lie along.
fn dxt1(px: &[[u8; 4]; 16]) -> [u8; 8] {
    let clear = px.iter().any(|p| p[3] < 128);
    let solid: Vec<[f32; 3]> = px.iter().filter(|p| p[3] >= 128).map(|p| [0, 1, 2].map(|c| f32::from(p[c]))).collect();
    if solid.is_empty() {
        return [0, 0, 0, 0, 255, 255, 255, 255];
    }
    let n = solid.len() as f32;
    let mean = [0, 1, 2].map(|c| solid.iter().map(|p| p[c]).sum::<f32>() / n);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let off = |p: &[f32; 3]| [0, 1, 2].map(|c| p[c] - mean[c]);
    let mut axis = solid.iter().map(off).max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b))).unwrap_or_default();
    for _ in 0..6 {
        let mut next = [0f32; 3];
        for p in solid.iter().map(off) {
            let d = dot(p, axis);
            (0..3).for_each(|c| next[c] += p[c] * d);
        }
        let len = dot(next, next).sqrt();
        if len < 1e-3 {
            break;
        }
        axis = next.map(|v| v / len);
    }
    let len = dot(axis, axis).max(1e-6);
    let at = |t: f32| [0, 1, 2].map(|c| (mean[c] + axis[c] * t).clamp(0.0, 255.0));
    let along: Vec<f32> = solid.iter().map(|p| dot(off(p), axis) / len).collect();
    let (lo, hi) = along.iter().fold((f32::MAX, f32::MIN), |(l, h), &t| (l.min(t), h.max(t)));
    let mut ends = [at(hi), at(lo)];
    let mut best: Option<(i32, [u8; 8])> = None;
    for _ in 0..3 {
        let made = dxt1_with(px, clear, ends);
        let better = best.is_none_or(|b| made.0 < b.0);
        // The two colours that fit these picks best (least squares), tried next.
        let (mut aa, mut ab, mut bb, mut ax, mut bx) = (0f32, 0f32, 0f32, [0f32; 3], [0f32; 3]);
        for (p, &a) in px.iter().zip(&made.2).filter(|(p, _)| p[3] >= 128) {
            let b = 1.0 - a;
            (aa, ab, bb) = (aa + a * a, ab + a * b, bb + b * b);
            for c in 0..3 {
                ax[c] += a * f32::from(p[c]);
                bx[c] += b * f32::from(p[c]);
            }
        }
        if better {
            best = Some((made.0, made.1));
        }
        let det = aa * bb - ab * ab;
        if !better || det.abs() < 1e-3 {
            break;
        }
        ends = [
            [0, 1, 2].map(|c| ((ax[c] * bb - bx[c] * ab) / det).clamp(0.0, 255.0)),
            [0, 1, 2].map(|c| ((bx[c] * aa - ax[c] * ab) / det).clamp(0.0, 255.0)),
        ];
    }
    best.map(|b| b.1).unwrap_or_default()
}

/// The block with these two colours: how far off it is, its bytes, and how much of the first each pixel has.
fn dxt1_with(px: &[[u8; 4]; 16], clear: bool, ends: [[f32; 3]; 2]) -> (i32, [u8; 8], [f32; 16]) {
    let [a, b] = ends.map(|e| rgb565([e[0].round() as u8, e[1].round() as u8, e[2].round() as u8, 255]));
    // The first the larger: four colours. Otherwise three, and the fourth is clear.
    let (a, b) = if (a > b) == clear { (b, a) } else { (a, b) };
    let four = a > b;
    let (ca, cb) = (from565(a), from565(b));
    let shares: &[f32] = if four { &[1.0, 0.0, 2.0 / 3.0, 1.0 / 3.0] } else { &[1.0, 0.0, 0.5] };
    let colours: Vec<[i32; 3]> = shares.iter().map(|s| [0, 1, 2].map(|c| (ca[c] as f32 * s + cb[c] as f32 * (1.0 - s)) as i32)).collect();
    let (mut off, mut bits, mut picks) = (0, 0u32, [0f32; 16]);
    for (i, p) in px.iter().enumerate() {
        let pick = if p[3] < 128 {
            3
        } else {
            let far = |q: &[i32; 3]| (0..3).map(|c| (i32::from(p[c]) - q[c]).pow(2)).sum::<i32>();
            let (at, d) = colours.iter().map(far).enumerate().min_by_key(|x| x.1).unwrap_or((0, 0));
            off += d;
            picks[i] = shares[at];
            at as u32
        };
        bits = (bits << 2) | pick;
    }
    let mut out = [0; 8];
    out[..2].copy_from_slice(&a.to_be_bytes());
    out[2..4].copy_from_slice(&b.to_be_bytes());
    out[4..].copy_from_slice(&bits.to_be_bytes());
    (off, out, picks)
}

/// The largest picture a .dds is read at, as import.rs's PNGs.
const MAX_PIXELS: u64 = 4096 * 4096;

/// The first level of a .dds: BC1, BC2, BC3, BC7 or 32-bit colours, as texture packs have them.
pub fn decode_dds(data: &[u8]) -> Result<Image, String> {
    let u32_at = |at: usize| data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or("a damaged .dds");
    if !data.starts_with(b"DDS ") {
        return Err("not a .dds".into());
    }
    let (h, w) = (u32_at(12)?, u32_at(16)?);
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err("picture too large".into());
    }
    let four_cc = data.get(84..88).ok_or("a damaged .dds")?;
    let (kind, at) = match four_cc {
        b"DXT1" => (1, 128),
        b"DXT2" | b"DXT3" => (2, 128),
        b"DXT4" | b"DXT5" => (3, 128),
        b"DX10" => {
            let kind = match u32_at(128)? {
                70..=72 => 1,
                73..=75 => 2,
                76..=78 => 3,
                97..=99 => 7,
                27..=29 => 32,
                87 | 90 | 91 => 33,
                f => return Err(format!("a .dds of a format not read ({f})")),
            };
            (kind, 148)
        }
        _ if u32_at(88)? == 32 => (if u32_at(92)? == 0xFF { 32 } else { 33 }, 128),
        _ => return Err("a .dds of a format not read".into()),
    };
    let (w, h) = (w as usize, h as usize);
    let body = &data[at.min(data.len())..];
    let mut rgba = vec![0u8; w * h * 4];
    if kind >= 32 {
        let from = body.get(..w * h * 4).ok_or("a damaged .dds")?;
        for (to, p) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0) {
            *to = if kind == 32 { *p } else { [p[2], p[1], p[0], p[3]] };
        }
        return Ok(Image { width: w as u32, height: h as u32, rgba });
    }
    let size = if kind == 1 { 8 } else { 16 };
    let across = w.div_ceil(4);
    let body = body.get(..across * h.div_ceil(4) * size).ok_or("a damaged .dds")?;
    for (i, b) in body.chunks_exact(size).enumerate() {
        let mut px = [0u8; 64];
        match kind {
            1 => bcdec_rs::bc1(b, &mut px, 16),
            2 => bcdec_rs::bc2(b, &mut px, 16),
            3 => bcdec_rs::bc3(b, &mut px, 16),
            _ => bcdec_rs::bc7(b, &mut px, 16),
        }
        let (x0, y0) = (i % across * 4, i / across * 4);
        for y in y0..(y0 + 4).min(h) {
            let n = 4.min(w - x0);
            rgba[(y * w + x0) * 4..][..n * 4].copy_from_slice(&px[(y - y0) * 16..][..n * 4]);
        }
    }
    Ok(Image { width: w as u32, height: h as u32, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_brawl_assets::formats::gx::{decode_gx, gx_image_size};

    fn picture(w: u32, h: u32, alpha: bool) -> Image {
        let px = |x: u32, y: u32| [(x * 255 / w) as u8, (y * 255 / h) as u8, 90, if alpha && x < w / 2 { 0 } else { 255 }];
        Image { width: w, height: h, rgba: (0..h).flat_map(|y| (0..w).flat_map(move |x| px(x, y))).collect() }
    }

    fn off(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
    }

    #[test]
    fn every_format_reads_back_as_the_picture() {
        for format in [gx_format::RGB565, gx_format::RGB5A3, gx_format::RGBA8, gx_format::CMPR] {
            let img = picture(36, 20, false);
            let data = encode(format, &img).unwrap();
            assert_eq!(data.len(), gx_image_size(format, 36, 20).unwrap());
            let back = decode_gx(format, &data, 36, 20, None).unwrap();
            assert!(off(&back, &img.rgba) < 5.0, "{format}: {}", off(&back, &img.rgba));
        }
        let img = Image { rgba: (0..64u32 * 4).map(|i| if i % 4 == 3 { 255 } else { (i / 4 * 4) as u8 }).collect(), width: 8, height: 8 };
        for format in [gx_format::I4, gx_format::I8, gx_format::IA4, gx_format::IA8] {
            let back = decode_gx(format, &encode(format, &img).unwrap(), 8, 8, None).unwrap();
            let grey = |b: &[u8]| b.as_chunks::<4>().0.iter().flat_map(|p| [p[0], p[1], p[2]]).collect::<Vec<u8>>();
            assert!(off(&grey(&back), &grey(&img.rgba)) < 5.0, "{format}");
        }
        assert!(encode(gx_format::C8, &img).is_none());
    }

    #[test]
    fn clear_pixels_stay_clear() {
        let img = picture(8, 8, true);
        let back = decode_gx(gx_format::CMPR, &encode(gx_format::CMPR, &img).unwrap(), 8, 8, None).unwrap();
        for (a, b) in back.as_chunks::<4>().0.iter().zip(img.rgba.as_chunks::<4>().0) {
            assert_eq!(a[3], b[3]);
        }
    }

    #[test]
    fn shrinks_by_the_average() {
        let mut img = Image { width: 4, height: 2, rgba: vec![255; 32] };
        img.rgba[..4].copy_from_slice(&[0, 0, 0, 0]); // Clear: its colour doesn't count.
        img.rgba[8..12].copy_from_slice(&[55, 55, 55, 255]);
        let small = scaled(&img, 2, 1);
        assert_eq!(small.rgba, [255, 255, 255, 191, 205, 205, 205, 255]);
    }

    #[test]
    fn reads_a_dds() {
        let mut dds = vec![0u8; 128];
        dds[..4].copy_from_slice(b"DDS ");
        dds[12] = 4;
        dds[16] = 4;
        dds[84..88].copy_from_slice(b"DXT1");
        dds.extend([0x00, 0xF8, 0, 0, 0, 0, 0, 0]); // All the first colour, red.
        let img = decode_dds(&dds).unwrap();
        assert_eq!((img.width, &img.rgba[..4]), (4, &[255, 0, 0, 255][..]));
        assert!(decode_dds(&dds[..130]).is_err());
        assert!(decode_dds(b"DDS ").is_err());
    }
}
