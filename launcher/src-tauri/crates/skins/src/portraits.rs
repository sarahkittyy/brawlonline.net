//! The pictures a skin came without, made of its photographs (docs/design/skins-library.md §5.1,
//! thumbnail_service.rs): its portrait on the character select screen, its battle portrait and its stock
//! icon, framed as Project+'s own are.

use crate::extra_slots::Image;
use crate::thumbnail_service::Photos;
use crate::thumbnails::{cut_out, straight, Area, Cut};

/// Twice the game's sizes (online::pictures): the page shows them larger.
const CSP: (u32, u32) = (256, 320);
const BP: (u32, u32) = (192, 224);
const STC: (u32, u32) = (64, 64);

/// The most a fighter is enlarged past its portrait: a slim one loses its feet, a wide one its sides.
const CLOSER: f32 = 1.25;
/// The room left around a portrait, of its size.
const CSP_MARGIN: f32 = 0.02;
/// A battle portrait's width, in heads, and the room over the head, of its height.
const BP_HEADS: f32 = 1.35;
const BP_TOP: f32 = 0.04;
/// The black line around a stock icon, in pixels of [`STC`].
const LINE: f32 = 2.5;
/// A head longer than this many times its other side is cut: hair, a cap's tail.
const LONGEST: f32 = 1.2;

/// A part of a picture: its left and top, and its size.
#[derive(Debug, Clone, Copy)]
struct Frame {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Frame {
    fn of((x0, y0, x1, y1): Area) -> Frame {
        Frame { x: x0 as f32, y: y0 as f32, w: (x1 - x0 + 1) as f32, h: (y1 - y0 + 1) as f32 }
    }
}

/// How much of each source pixel the output pixel `i` of `n` takes, of `len` from `from`: the ones it covers,
/// or the two it is between; only those of the `size` there are, but whole at the edge of them.
fn weights(from: f32, len: f32, n: u32, i: u32, size: u32) -> Vec<(usize, f32)> {
    let step = len / n as f32;
    let middle = from + (i as f32 + 0.5) * step;
    let half = step.max(1.0) / 2.0;
    let (a, b) = (middle - half, middle + half);
    let mut out: Vec<(usize, f32)> = (a.floor().max(0.0) as i64..=(b.floor() as i64).min(i64::from(size) - 1))
        .map(|k| (k as usize, (b.min(k as f32 + 1.0) - a.max(k as f32)).max(0.0) / (2.0 * half)))
        .filter(|w| w.1 > 0.0)
        .collect();
    if (0.0..=size as f32).contains(&middle) {
        let sum: f32 = out.iter().map(|w| w.1).sum();
        out.iter_mut().for_each(|w| w.1 /= sum);
    }
    out
}

/// `f` of a premultiplied picture as `w` x `h`; past its edges there is nothing.
fn framed(img: &Image, f: Frame, (w, h): (u32, u32)) -> Image {
    let columns: Vec<_> = (0..w).map(|i| weights(f.x, f.w, w, i, img.width)).collect();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let rows = weights(f.y, f.h, h, y, img.height);
        for column in &columns {
            let mut sum = [0f32; 4];
            for &(sy, wy) in &rows {
                for &(sx, wx) in column {
                    let at = (sy * img.width as usize + sx) * 4;
                    for (s, &v) in sum.iter_mut().zip(&img.rgba[at..at + 4]) {
                        *s += f32::from(v) * wx * wy;
                    }
                }
            }
            rgba.extend(sum.map(|s| s.round() as u8));
        }
    }
    Image { width: w, height: h, rgba }
}

/// The size the picture `kind` is kept in.
pub fn size_of(kind: &str) -> Option<(u32, u32)> {
    match kind {
        "csp" => Some(CSP),
        "stc" => Some(STC),
        "bp" => Some(BP),
        _ => None,
    }
}

/// The part of a picture at (left, top, width, height) as a picture of `size`; past its edges there is nothing.
pub fn part_of(img: &Image, (x, y, w, h): (f32, f32, f32, f32), size: (u32, u32)) -> Image {
    let mut img = img.clone();
    for p in img.rgba.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * a + 127) / 255) as u8);
    }
    let mut out = framed(&img, Frame { x, y, w, h }, size);
    for p in out.rgba.chunks_exact_mut(4) {
        let a = u32::from(p[3]).max(1);
        p[..3].iter_mut().for_each(|c| *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8);
    }
    out
}

/// A head without what hangs from it: the top of a long one, and the side it faces of a wide one (the fighter
/// looks to the right).
fn trimmed(head: Frame) -> Frame {
    let (w, h) = (head.w.min(head.h * LONGEST), head.h.min(head.w * LONGEST));
    Frame { x: head.x + head.w - w, y: head.y, w, h }
}

/// The whole fighter, filling the picture.
fn csp(body: &Cut) -> Image {
    let b = Frame::of(body.area);
    let (w, h) = (CSP.0 as f32, CSP.1 as f32);
    let (by_width, by_height) = (w * (1.0 - 2.0 * CSP_MARGIN) / b.w, h * (1.0 - 2.0 * CSP_MARGIN) / b.h);
    let scale = by_width.max(by_height).min(by_width.min(by_height) * CLOSER);
    let (fw, fh) = (w / scale, h / scale);
    let margin = fh * CSP_MARGIN;
    // It stands on the picture's bottom, or loses its feet there.
    let y = if b.h + 2.0 * margin <= fh { b.y + b.h + margin - fh } else { b.y - margin };
    framed(&body.image, Frame { x: b.x + (b.w - fw) / 2.0, y, w: fw, h: fh }, CSP)
}

/// Its head and shoulders; of one that is all head, as much as fills the picture.
fn bp(body: &Cut, head: Option<Frame>) -> Image {
    let shape = BP.1 as f32 / BP.0 as f32;
    let frame = match head {
        Some(head) => {
            let w = head.w.max(head.h) * BP_HEADS;
            Frame { x: head.x + (head.w - w) / 2.0, y: head.y - w * shape * BP_TOP, w, h: w * shape }
        }
        None => {
            let b = Frame::of(body.area);
            let w = b.w.min(b.h);
            Frame { x: b.x + (b.w - w) / 2.0, y: b.y + (b.h - w * shape) / 2.0, w, h: w * shape }
        }
    };
    framed(&body.image, frame, BP)
}

/// Its head alone, with a black line around it.
fn stc(cut: &Cut, head: Frame) -> Image {
    let room = STC.0 as f32 - 2.0 * (LINE + 1.0);
    let scale = room / head.w.max(head.h);
    let size = STC.0 as f32 / scale;
    let frame = Frame { x: head.x + (head.w - size) / 2.0, y: head.y + (head.h - size) / 2.0, w: size, h: size };
    let mut img = framed(&cut.image, frame, STC);
    // (What was trimmed off is in the frame still.)
    let (left, right) = ((head.x - frame.x) * scale, (head.x + head.w - frame.x) * scale);
    let (top, bottom) = ((head.y - frame.y) * scale, (head.y + head.h - frame.y) * scale);
    for (i, p) in img.rgba.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % STC.0) as f32 + 0.5, (i as u32 / STC.0) as f32 + 0.5);
        if x < left || x > right || y < top || y > bottom {
            p.fill(0);
        }
    }
    let alpha: Vec<u8> = img.rgba.chunks_exact(4).map(|p| p[3]).collect();
    let reach = LINE.ceil() as i32;
    for y in 0..STC.1 as i32 {
        for x in 0..STC.0 as i32 {
            let mut line = 0f32;
            for (dy, dx) in (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (dy, dx))) {
                let (nx, ny) = (x + dx, y + dy);
                if (0..STC.0 as i32).contains(&nx) && (0..STC.1 as i32).contains(&ny) {
                    let near = (LINE + 0.5 - ((dx * dx + dy * dy) as f32).sqrt()).clamp(0.0, 1.0);
                    line = line.max(near * f32::from(alpha[(ny * STC.0 as i32 + nx) as usize]));
                }
            }
            let a = &mut img.rgba[(y * STC.0 as i32 + x) as usize * 4 + 3];
            *a = (f32::from(*a) + line * (1.0 - f32::from(*a) / 255.0)).round() as u8;
        }
    }
    img
}

/// The one of `cuts` most like the others: a blink is in fewer than half of them.
fn usual(cuts: &[Cut]) -> usize {
    let small: Vec<Image> = cuts.iter().map(|c| framed(&c.image, trimmed(Frame::of(c.area)), STC)).collect();
    let apart = |a: &Image, b: &Image| a.rgba.iter().zip(&b.rgba).map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>();
    (0..cuts.len()).min_by_key(|&i| small.iter().map(|other| apart(&small[i], other)).sum::<u64>()).unwrap_or(0)
}

/// The portrait, stock icon and battle portrait of a skin photographed. `None`: nothing was drawn.
pub fn portraits(photos: &Photos) -> Option<[Image; 3]> {
    let cut = |frames: &[Image], one: bool| frames.iter().map(|f| cut_out(f, one)).collect::<Option<Vec<Cut>>>().filter(|c| !c.is_empty());
    let mut bodies = cut(&photos.body, false)?;
    // (None: one that is all head, Kirby.)
    let heads = cut(&photos.head, true);
    let at = usual(heads.as_deref().unwrap_or(&bodies));
    let body = bodies.swap_remove(at.min(bodies.len() - 1));
    let head = heads.map(|mut h| h.swap_remove(at));
    let area = head.as_ref().map(|h| trimmed(Frame::of(h.area)));
    let mut made = [csp(&body), stc(head.as_ref().unwrap_or(&body), area.unwrap_or(Frame::of(body.area))), bp(&body, area)];
    made.iter_mut().for_each(straight);
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnails::KEY;

    const BODY: [u8; 3] = [200, 40, 40];
    const FACE: [u8; 3] = [40, 180, 60];
    const SHUT: [u8; 3] = [240, 240, 240];

    /// A frame with these boxes (left, top, right, bottom) on the key colour.
    fn frame(boxes: &[((u32, u32, u32, u32), [u8; 3])]) -> Image {
        let (w, h) = (480, 360);
        let at = |x, y| boxes.iter().rev().find(|(b, _)| (b.0..b.2).contains(&x) && (b.1..b.3).contains(&y)).map_or(KEY, |b| b.1);
        let rgba = (0..w * h).flat_map(|i| at(i % w, i / w)).collect::<Vec<u8>>();
        Image { width: w, height: h, rgba: rgba.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect() }
    }

    fn colour(img: &Image, x: u32, y: u32) -> [u8; 4] {
        img.rgba[((y * img.width + x) * 4) as usize..][..4].try_into().unwrap()
    }

    /// A body with its head on top, the face `c`.
    fn shots(faces: &[[u8; 3]]) -> Photos {
        let head = (210, 80, 260, 130);
        Photos {
            body: faces.iter().map(|&c| frame(&[((200, 130, 270, 260), BODY), (head, c)])).collect(),
            head: faces.iter().map(|&c| frame(&[(head, c)])).collect(),
        }
    }

    #[test]
    fn a_portrait_an_icon_and_a_battle_portrait() {
        let [csp, stc, bp] = portraits(&shots(&[FACE])).unwrap();
        for (img, kind) in [(&csp, "csp"), (&stc, "stc"), (&bp, "bp")] {
            assert_eq!(Some((img.width, img.height)), size_of(kind));
            assert_eq!(colour(img, 0, 0)[3], 0, "{kind}: nothing around it");
        }
        // The whole fighter, standing on the bottom.
        assert_eq!(colour(&csp, CSP.0 / 2, 20), [40, 180, 60, 255]);
        assert_eq!(colour(&csp, CSP.0 / 2, CSP.1 - 12), [200, 40, 40, 255]);
        // Its head alone, in a black line.
        assert_eq!(colour(&stc, STC.0 / 2, STC.1 / 2), [40, 180, 60, 255]);
        assert!(stc.rgba.chunks_exact(4).all(|p| p[0] < 60), "nothing of the body");
        assert_eq!(colour(&stc, STC.0 / 2, 2)[..3], [0, 0, 0]);
        // Its head and what is under it.
        assert_eq!(colour(&bp, BP.0 / 2, BP.1 / 3), [40, 180, 60, 255]);
        assert_eq!(colour(&bp, BP.0 / 2, BP.1 - 4), [200, 40, 40, 255]);
    }

    #[test]
    fn a_blink_is_passed_over() {
        let made = portraits(&shots(&[SHUT, SHUT, FACE, FACE, FACE])).unwrap();
        assert_eq!(colour(&made[1], STC.0 / 2, STC.1 / 2), [40, 180, 60, 255]);
    }

    #[test]
    fn a_fighter_that_is_all_head_has_all_three() {
        let ball = Photos { body: vec![frame(&[((200, 150, 280, 230), FACE)])], head: Vec::new() };
        for img in portraits(&ball).unwrap() {
            assert_eq!(colour(&img, img.width / 2, img.height / 2)[3], 255);
        }
        assert!(portraits(&Photos { body: vec![frame(&[])], head: Vec::new() }).is_none());
    }
}
