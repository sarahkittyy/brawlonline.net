//! A build's hash as text and its SHA-256: the renderer's room list tells a room's mod by its hash
//! (renderer/pages/home/mods/game_items.ts), and build_hash.ts hashes builds with the same
//! function. The port of `mods/build_hash_text.ts`.

use crate::hash::sha256_hex;
use crate::types::{CardCodeset, ModBuildParts};

pub const BUILD_HASH_PREFIX: &str = "brawl-mods-build-v4\n";

/// A codeset on the build's card as its hash names it (`parts.codes`, docs/design/sd-only-mods.md).
pub fn card_codes_part(codes: &CardCodeset) -> String {
    format!("{}|{}", codes.gct, codes.config.as_deref().unwrap_or("-"))
}

/// Combines the parts' hashes (hex, or null for a part the build does not have).
pub fn combine_build_hash(parts: &ModBuildParts) -> String {
    // The card's codeset (card_codes.ts) only when the build boots with one, so every other build keeps its hash.
    let codes = match parts.codes.as_ref().and_then(|c| c.as_deref()).filter(|c| !c.is_empty()) {
        Some(codes) => format!("codes:{codes}\n"),
        None => String::new(),
    };
    let text = format!(
        "{BUILD_HASH_PREFIX}disc:{}\nlauncher:{}\nsd:{}\n{codes}",
        parts.disc,
        parts.launcher.as_deref().unwrap_or("-"),
        if parts.sd { "card" } else { "-" },
    );
    sha256_hex(text.as_bytes())
}
