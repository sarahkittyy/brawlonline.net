//! `ppo-dolphin`'s search game pictures (dolphin/search_game_art.ts): Electron's `net.fetch` and
//! `nativeImage`, as `ppo_dolphin_base::search_game_art::SearchGameArtHost`.
//!
//! What the picture is for: the game draws it as its search screen's banner (core's SearchGames
//! `art`); the launcher keeps it as `<id>-<12 hex of the PNG's SHA-256>.png` beside the hand-off
//! file and names it there. Nothing else reads it.
//!
//! `nativeImage`, as Electron 34 does it (tests/fixtures/native_image: expected.json and the PNGs
//! Electron wrote, made by native_image.probe.js from inputs/ made by make_inputs.py):
//! - only PNG and JPEG are pictures (`createFromBuffer`): GIF, WebP, BMP, ICO, TIFF, SVG, a cut
//!   PNG, other bytes and no bytes are empty;
//! - a JPEG's EXIF orientation is not applied; a CMYK JPEG is read; a PNG's gamma is not applied;
//!   16 bits a channel keep their high byte;
//! - the picture is kept with its colours multiplied by its alpha, rounded (Skia's N32 premul),
//!   and `toPNG()` divides them back, rounded: a half-transparent pixel can come out another
//!   colour than it went in, and a fully transparent one comes out black;
//! - `toPNG()` writes 8-bit RGB when every pixel is opaque, else RGBA, with an sRGB chunk for a
//!   picture read from a PNG (a gAMA one gets Skia's ICC profile there: not written here);
//! - `resize({ quality: "best" })` is skia::ImageOperations' Lanczos3 on the premultiplied colours.
//!
//! The same here: whether a picture is empty, its size, the scaled size, the PNG's colour type and
//! every pixel of the 16 test pictures, scaled or not, are Electron's (JPEGs through libjpeg-turbo's
//! decoder as Chromium's, the scaling a port of Chromium's fixed-point convolver, the alpha division
//! skcms's float one). The PNG's bytes, and so the file's name, are not Electron's (its encoder
//! and zlib are Chromium's), and a gAMA PNG gets an sRGB chunk where Electron writes an ICC
//! profile. PORT_NOTES.md, "Differences that remain".
//!
//! `net.fetch` is `ppo-http`'s Electron `net` in a session with the launcher's user agent and
//! locale (Electron's default session).

use futures::future::BoxFuture;
use ppo_dolphin_base::error::{DolphinError, DolphinResult};
use ppo_dolphin_base::search_game_art::{ArtImage, ArtResponse, SearchGameArtHost};
use ppo_http::electron_net::{Api, NetCall, NetSession};
use ppo_http::{Signal, Trust};

/// A decoded picture: RGBA, colours premultiplied by alpha (Skia's N32 premul).
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Premultiplied RGBA.
    pub pixels: Vec<u8>,
    /// Read from a PNG: `toPNG()` then writes an sRGB chunk.
    pub srgb: bool,
}

/// `c * a / 255` rounded, as Skia's `SkMulDiv255Round`.
fn premultiply(c: u8, a: u8) -> u8 {
    let product = u32::from(c) * u32::from(a) + 128;
    ((product + (product >> 8)) >> 8) as u8
}

/// skcms's unpremul as SkPngEncoder runs it: in float, `c/255 * (1 / (a/255))`, clamped to 1,
/// times 255 plus a half, truncated; 0 for a transparent pixel.
fn unpremultiply(c: u8, a: u8) -> u8 {
    if a == 0 {
        return 0;
    }
    let inv = 1.0f32 / 255.0;
    let scale = 1.0f32 / (f32::from(a) * inv);
    let v = (f32::from(c) * inv * scale).clamp(0.0, 1.0);
    (v * 255.0 + 0.5) as u8
}

/// ConvolutionFilter1D::kShiftBits.
const FIXED_SHIFT: i32 = 14;

fn clamp_to_8(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

/// image_operations.cc EvalLanczos(3, x), in float as there.
fn lanczos3(x: f32) -> f32 {
    const SIZE: f32 = 3.0;
    if x <= -SIZE || x >= SIZE {
        return 0.0;
    }
    if x > -f32::EPSILON && x < f32::EPSILON {
        return 1.0;
    }
    let xpi = x * std::f32::consts::PI;
    (xpi.sin() / xpi) * (xpi / SIZE).sin() / (xpi / SIZE)
}

/// ResizeFilter::ComputeFilters for one direction: per output pixel, the first source pixel and
/// the fixed-point taps (truncated, the leftover added to the middle tap).
fn lanczos3_filters(src_size: usize, dest_size: usize) -> Vec<(usize, Vec<i16>)> {
    let scale = dest_size as f32 / src_size as f32;
    let clamped_scale = scale.min(1.0);
    let src_support = 3.0 / clamped_scale;
    let inv_scale = 1.0 / scale;
    let to_fixed = |f: f32| (f * (1 << FIXED_SHIFT) as f32) as i16;
    (0..dest_size)
        .map(|i| {
            let src_pixel = (i as f32 + 0.5) * inv_scale;
            let begin = ((src_pixel - src_support).floor() as i64).max(0) as usize;
            let end = ((src_pixel + src_support).ceil() as i64).min(src_size as i64 - 1) as usize;
            let values: Vec<f32> = (begin..=end).map(|p| lanczos3(((p as f32 + 0.5) - src_pixel) * clamped_scale)).collect();
            let sum: f32 = values.iter().sum();
            let mut fixed: Vec<i16> = values.iter().map(|v| to_fixed(v / sum)).collect();
            let fixed_sum = fixed.iter().fold(0i16, |a, b| a.wrapping_add(*b));
            let middle = fixed.len() / 2;
            fixed[middle] = fixed[middle].wrapping_add(to_fixed(1.0).wrapping_sub(fixed_sum));
            (begin, fixed)
        })
        .collect()
}

/// A JPEG as Skia's SkJpegCodec reads it with libjpeg-turbo: the slow integer DCT, fancy
/// upsampling, RGBA out; CMYK and YCCK are taken as Adobe's inverted CMYK and each colour is
/// `SkMulDiv255Round(c, k)` (SkSwizzler's swizzle_cmyk_to_rgba). Opaque, so nothing to premultiply.
fn decode_jpeg(bytes: &[u8]) -> Option<Picture> {
    let read = || -> std::io::Result<Option<Picture>> {
        let mut decompress = mozjpeg::Decompress::new_mem(bytes)?;
        decompress.dct_method(mozjpeg::DctMethod::IntegerSlow);
        decompress.do_fancy_upsampling(true);
        let cmyk = matches!(decompress.color_space(), mozjpeg::ColorSpace::JCS_CMYK | mozjpeg::ColorSpace::JCS_YCCK);
        let out = if cmyk { mozjpeg::ColorSpace::JCS_CMYK } else { mozjpeg::ColorSpace::JCS_EXT_RGBA };
        let mut started = decompress.to_colorspace(out)?;
        let (width, height) = (started.width() as u32, started.height() as u32);
        let mut pixels: Vec<u8> = started.read_scanlines()?;
        started.finish()?;
        if width == 0 || height == 0 || pixels.len() != width as usize * height as usize * 4 {
            return Ok(None);
        }
        if cmyk {
            for px in pixels.chunks_exact_mut(4) {
                let k = px[3];
                px[0] = premultiply(px[0], k);
                px[1] = premultiply(px[1], k);
                px[2] = premultiply(px[2], k);
                px[3] = 0xFF;
            }
        }
        Ok(Some(Picture { width, height, pixels, srgb: false }))
    };
    // libjpeg's fatal errors unwind out of the decoder.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).ok()?.ok()?
}

/// `nativeImage.createFromBuffer(bytes)`: `None` is an empty image.
pub fn decode(bytes: &[u8]) -> Option<Picture> {
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return decode_jpeg(bytes);
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let srgb = true;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png);
    reader.no_limits();
    let decoded = reader.decode().ok()?;
    let (width, height) = (decoded.width(), decoded.height());
    if width == 0 || height == 0 {
        return None;
    }
    // 16 bits a channel: the high byte, as libpng's strip_16.
    let rgba: Vec<u8> = match &decoded {
        image::DynamicImage::ImageRgb16(_) | image::DynamicImage::ImageRgba16(_) | image::DynamicImage::ImageLuma16(_) | image::DynamicImage::ImageLumaA16(_) => {
            decoded.to_rgba16().into_raw().into_iter().map(|v| (v >> 8) as u8).collect()
        }
        _ => decoded.to_rgba8().into_raw(),
    };
    let mut pixels = rgba;
    for px in pixels.chunks_exact_mut(4) {
        let a = px[3];
        if a != 255 {
            px[0] = premultiply(px[0], a);
            px[1] = premultiply(px[1], a);
            px[2] = premultiply(px[2], a);
        }
    }
    Some(Picture { width, height, pixels, srgb })
}

impl Picture {
    /// The colours divided back by alpha (what `toPNG()` and `toBitmap()` show).
    pub fn straight_rgba(&self) -> Vec<u8> {
        let mut out = self.pixels.clone();
        for px in out.chunks_exact_mut(4) {
            let a = px[3];
            if a != 255 {
                px[0] = unpremultiply(px[0], a);
                px[1] = unpremultiply(px[1], a);
                px[2] = unpremultiply(px[2], a);
            }
        }
        out
    }

    /// `resize({ width, height, quality: "best" })`: skia::ImageOperations::Resize with
    /// RESIZE_LANCZOS3 (skia/ext/image_operations.cc and convolver.cc), on the premultiplied
    /// colours: the rows first, then the columns, in 14-bit fixed point.
    pub fn resize_best(&self, width: u32, height: u32) -> Picture {
        let (width, height) = (width.max(1), height.max(1));
        let (sw, sh) = (self.width as usize, self.height as usize);
        let (dw, dh) = (width as usize, height as usize);
        let has_alpha = self.pixels.chunks_exact(4).any(|px| px[3] != 255);
        let x_filter = lanczos3_filters(sw, dw);
        let y_filter = lanczos3_filters(sh, dh);
        // Rows: every source row to the new width.
        let mut rows = vec![0u8; sh * dw * 4];
        for y in 0..sh {
            let src = &self.pixels[y * sw * 4..(y + 1) * sw * 4];
            let dst = &mut rows[y * dw * 4..(y + 1) * dw * 4];
            for (x, (begin, taps)) in x_filter.iter().enumerate() {
                let mut accum = [0i32; 4];
                for (j, &tap) in taps.iter().enumerate() {
                    let px = &src[(begin + j) * 4..(begin + j) * 4 + 4];
                    for c in 0..4 {
                        accum[c] += i32::from(tap) * i32::from(px[c]);
                    }
                }
                for c in 0..4 {
                    dst[x * 4 + c] = clamp_to_8(accum[c] >> FIXED_SHIFT);
                }
            }
        }
        // Columns.
        let mut pixels = vec![0u8; dh * dw * 4];
        for (y, (begin, taps)) in y_filter.iter().enumerate() {
            for x in 0..dw {
                let mut accum = [0i32; 4];
                for (j, &tap) in taps.iter().enumerate() {
                    let at = ((begin + j) * dw + x) * 4;
                    for c in 0..4 {
                        accum[c] += i32::from(tap) * i32::from(rows[at + c]);
                    }
                }
                let out = &mut pixels[(y * dw + x) * 4..(y * dw + x) * 4 + 4];
                for c in 0..3 {
                    out[c] = clamp_to_8(accum[c] >> FIXED_SHIFT);
                }
                if has_alpha {
                    // convolver.cc: alpha is raised to the largest colour, never the colour lowered.
                    let alpha = clamp_to_8(accum[3] >> FIXED_SHIFT);
                    out[3] = alpha.max(out[0]).max(out[1]).max(out[2]);
                } else {
                    out[3] = 0xFF;
                }
            }
        }
        Picture { width, height, pixels, srgb: self.srgb }
    }

    /// `toPNG()`: 8-bit RGB when opaque, else RGBA; an sRGB chunk for a picture read from a PNG.
    pub fn to_png(&self) -> Vec<u8> {
        let straight = self.straight_rgba();
        let opaque = straight.chunks_exact(4).all(|px| px[3] == 255);
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_depth(png::BitDepth::Eight);
            if self.srgb {
                encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            }
            let data: Vec<u8> = if opaque {
                encoder.set_color(png::ColorType::Rgb);
                straight.chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect()
            } else {
                encoder.set_color(png::ColorType::Rgba);
                straight
            };
            let mut writer = encoder.write_header().expect("PNG to memory");
            writer.write_image_data(&data).expect("PNG to memory");
        }
        out
    }
}

/// `nativeImage`, as search_game_art.ts uses it.
struct NativeImage(Option<Picture>);

impl ArtImage for NativeImage {
    fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    fn size(&self) -> (f64, f64) {
        self.0.as_ref().map(|p| (f64::from(p.width), f64::from(p.height))).unwrap_or((0.0, 0.0))
    }

    fn resize_best(&self, width: f64, height: f64) -> Box<dyn ArtImage> {
        Box::new(NativeImage(self.0.as_ref().map(|p| p.resize_best(width as u32, height as u32))))
    }

    fn to_png(&self) -> Vec<u8> {
        self.0.as_ref().map(Picture::to_png).unwrap_or_default()
    }
}

/// The app's `SearchGameArtHost`: Electron's default session's `net.fetch` and `nativeImage`.
pub struct AppArtHost {
    session: NetSession,
}

impl AppArtHost {
    /// `user_agent`: the launcher's (window.rs `user_agent`); `locale`: `app.getLocale()`.
    pub fn new(user_agent: &str, locale: &str) -> Self {
        Self { session: NetSession::new(user_agent, locale, Trust::System { extra: Vec::new() }) }
    }
}

impl SearchGameArtHost for AppArtHost {
    fn fetch(&self, url: &str, timeout_ms: u64) -> BoxFuture<'_, DolphinResult<ArtResponse>> {
        let url = url.to_string();
        Box::pin(async move {
            let signal = Signal::timeout(timeout_ms);
            let call = NetCall { signal: Some(signal), ..Default::default() };
            let mut redirects = Vec::new();
            let failed = |err: ppo_http::HttpError| DolphinError::new(err.message);
            let Some(mut response) = self.session.call(Api::Fetch, &url, call, &mut redirects).await.map_err(failed)? else {
                return Err(DolphinError::new("Failed to fetch"));
            };
            let body = response.bytes().await.map_err(failed)?;
            Ok(ArtResponse { ok: (200..300).contains(&response.status), status: response.status, body })
        })
    }

    fn create_image(&self, bytes: &[u8]) -> Box<dyn ArtImage> {
        Box::new(NativeImage(decode(bytes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const ART_MAX_HEIGHT: f64 = 480.0;
    const ART_MAX_WIDTH: f64 = 960.0;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("native_image")
    }

    fn rgba_of_png(bytes: &[u8]) -> (u32, u32, png::ColorType, bool, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut reader = decoder.read_info().unwrap();
        let srgb = reader.info().srgb.is_some();
        let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut buffer).unwrap();
        let data = &buffer[..info.buffer_size()];
        let rgba = match info.color_type {
            png::ColorType::Rgb => data.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
            png::ColorType::Rgba => data.to_vec(),
            other => panic!("Electron wrote {other:?}"),
        };
        (info.width, info.height, info.color_type, srgb, rgba)
    }

    fn numbers(value: &serde_json::Value) -> Vec<f64> {
        value.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect()
    }

    /// Each input as search_game_art.ts treats it, against what Electron 34 did with it.
    #[test]
    fn pictures_are_read_scaled_and_written_as_electron_s_native_image_does() {
        let root = fixtures();
        let expected: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("expected.json")).unwrap()).unwrap();
        let mut report = Vec::new();
        let mut failures = Vec::new();
        for case in expected.as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let bytes = std::fs::read(root.join("inputs").join(name)).unwrap();
            let host_image = NativeImage(decode(&bytes));
            assert_eq!(host_image.is_empty(), case["empty"].as_bool().unwrap(), "{name}: empty");
            if host_image.is_empty() {
                continue;
            }
            let (width, height) = host_image.size();
            assert_eq!(numbers(&case["size"]), vec![width, height], "{name}: size");
            let scale = 1f64.min(ART_MAX_HEIGHT / height).min(ART_MAX_WIDTH / width);
            let picture = host_image.0.clone().unwrap();
            let kept = if scale < 1.0 {
                let (w, h) = (1f64.max((width * scale).round()), 1f64.max((height * scale).round()));
                assert_eq!(numbers(&case["resized"]), vec![w, h], "{name}: scaled size");
                picture.resize_best(w as u32, h as u32)
            } else {
                assert!(case.get("resized").is_none(), "{name}");
                picture
            };
            let ours = rgba_of_png(&kept.to_png());
            let theirs = rgba_of_png(&std::fs::read(root.join("electron").join(format!("{name}.png"))).unwrap());
            assert_eq!((ours.0, ours.1, ours.2), (theirs.0, theirs.1, theirs.2), "{name}: size and colour type");
            // gamma1.png: Electron writes Skia's ICC profile, not an sRGB chunk.
            if name != "gamma1.png" {
                assert_eq!(ours.3, theirs.3, "{name}: sRGB chunk");
            }
            let worst = ours.4.iter().zip(&theirs.4).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
            let differing = ours.4.iter().zip(&theirs.4).filter(|(a, b)| a != b).count();
            report.push(format!("{name}: {worst} ({differing} of {})", ours.4.len()));
            if worst != 0 {
                failures.push(format!("{name}: a channel {worst} off ({differing} channels differ)"));
            }
        }
        eprintln!("worst channel difference per picture: {}", report.join(", "));
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn colours_go_through_alpha_as_skia_s_do() {
        // Pixels of rgba.png and what Electron wrote for them.
        let round_trip = |c: u8, a: u8| unpremultiply(premultiply(c, a), a);
        assert_eq!((round_trip(12, 12), round_trip(21, 12)), (21, 21));
        assert_eq!((round_trip(16, 16), round_trip(28, 16)), (16, 32));
        assert_eq!((round_trip(20, 20), round_trip(35, 20)), (26, 38));
        assert_eq!((round_trip(4, 4), round_trip(7, 4)), (0, 0));
        assert_eq!(round_trip(200, 0), 0);
        assert_eq!(round_trip(200, 255), 200);
    }

    #[test]
    fn nothing_but_png_and_jpeg_is_a_picture() {
        assert!(decode(b"").is_none());
        assert!(decode(b"GIF89a").is_none());
        assert!(decode(b"\x89PNG\r\n\x1a\n").is_none());
    }
}
