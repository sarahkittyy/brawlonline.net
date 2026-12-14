//! launcher/src/dolphin/search_game_art.ts
//!
//! A search game's picture (the server's `look.art`, or one the launcher made of a mod's own
//! files) as a file the game can draw as its search screen's banner: a PNG no larger than the
//! banner needs, since the game decodes it on a thread and uploads it to the GPU while the menu
//! runs. Kept beside the hand-off file; the hand-off names it.
//!
//! The picture itself is Electron's there (`nativeImage`: decoded, scaled and written as PNG by
//! Chromium) and its download Electron's `net.fetch`: here both are the host's (`SearchGameArtHost`).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{DolphinError, DolphinResult};
use crate::from_others::file_exists;
use crate::js::math_round;
use crate::node_path;
use futures::future::BoxFuture;
use sha2::{Digest, Sha256};

pub use crate::types::SearchGameLook;

/// The folder in the game's Online folder the search games' pictures are kept in.
pub const SEARCH_GAME_ART_FOLDER: &str = "search-games-art";

const ART_TIMEOUT_MS: u64 = 8000;
/// The banner is about a third of the screen high: a picture this high stays sharp up to 4K.
const ART_MAX_HEIGHT: f64 = 480.0;
const ART_MAX_WIDTH: f64 = 960.0;

/// `net.fetch`'s response: `ok`, `status` and the body.
pub struct ArtResponse {
    pub ok: bool,
    pub status: u16,
    pub body: Vec<u8>,
}

/// Electron's `NativeImage`, what this file asks of it.
pub trait ArtImage: Send {
    fn is_empty(&self) -> bool;
    /// `getSize()`: width and height.
    fn size(&self) -> (f64, f64);
    /// `resize({ width, height, quality: "best" })`.
    fn resize_best(&self, width: f64, height: f64) -> Box<dyn ArtImage>;
    fn to_png(&self) -> Vec<u8>;
}

pub trait SearchGameArtHost: Send + Sync {
    /// `net.fetch(url, { signal: AbortSignal.timeout(timeout_ms) })`, with its body read.
    fn fetch(&self, url: &str, timeout_ms: u64) -> BoxFuture<'_, DolphinResult<ArtResponse>>;
    /// `nativeImage.createFromBuffer(bytes)`.
    fn create_image(&self, bytes: &[u8]) -> Box<dyn ArtImage>;
}

async fn art_bytes(host: &dyn SearchGameArtHost, url: &str) -> DolphinResult<Vec<u8>> {
    if url.starts_with("file:") {
        // (`fileURLToPath`: the url crate's reading of a file URL. See PORT_NOTES.md.)
        let parsed = url::Url::parse(url).map_err(|_| DolphinError { message: "Invalid URL".into(), code: Some("ERR_INVALID_URL"), name: Some("TypeError") })?;
        let file = parsed
            .to_file_path()
            .map_err(|()| DolphinError { message: "File URL path must be absolute".into(), code: Some("ERR_INVALID_FILE_URL_PATH"), name: Some("TypeError") })?;
        return Ok(tokio::fs::read(file).await?);
    }
    let response = host.fetch(url, ART_TIMEOUT_MS).await?;
    if !response.ok {
        return Err(DolphinError::new(format!("HTTP {}", response.status)));
    }
    Ok(response.body)
}

/// `^(.*)-[0-9a-f]{12}\.png$`: what is before the hash.
fn art_name(file: &str) -> Option<&str> {
    if file.len() < 17 || !file.is_char_boundary(file.len() - 17) {
        return None;
    }
    let (rest, tail) = file.split_at(file.len() - 17);
    let tail = tail.as_bytes();
    let hex = tail[1..13].iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && &tail[13..] == b".png";
    // (`.` is any character but a line's end.)
    let one_line = !rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']);
    (tail[0] == b'-' && hex && one_line).then_some(rest)
}

/// The picture at `url` as a PNG the game reads (core's SearchGames `art`), in `dir`: `<id>-<hash>.png`, so a new
/// picture is a new file (the game keeps the pictures it has drawn by file). The game's older ones are removed. `None`
/// when it can't be read.
pub async fn keep_search_game_art(host: &dyn SearchGameArtHost, url: &str, dir: &str, id: &str) -> DolphinResult<Option<String>> {
    let mut image = host.create_image(&art_bytes(host, url).await?);
    if image.is_empty() {
        return Ok(None);
    }
    let (width, height) = image.size();
    let scale = 1f64.min(ART_MAX_HEIGHT / height).min(ART_MAX_WIDTH / width);
    if scale < 1.0 {
        image = image.resize_best(1f64.max(math_round(width * scale)), 1f64.max(math_round(height * scale)));
    }
    let png = image.to_png();
    // (Each UTF-16 unit that is not one of these is a "_": two for a character past U+FFFF.)
    let name: String = id.encode_utf16().map(|u| char::from_u32(u as u32).filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).unwrap_or('_')).collect();
    let hash: String = Sha256::digest(&png).iter().map(|b| format!("{b:02x}")).collect();
    let file = node_path::join(&[dir, &format!("{name}-{}.png", &hash[..12])]);
    if !file_exists(&file).await {
        let tmp = format!("{file}.tmp");
        tokio::fs::write(&tmp, &png).await?;
        tokio::fs::rename(&tmp, &file).await?;
    }
    let mut others: Vec<String> = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            others.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    for other in others {
        if art_name(&other) == Some(name.as_str()) && node_path::join(&[dir, &other]) != file {
            let _ = tokio::fs::remove_file(node_path::join(&[dir, &other])).await;
        }
    }
    Ok(Some(file))
}
