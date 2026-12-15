//! Clears, once, the Brawl saves of Brawl Mods builds that started from P+'s save
//! (docs/design/brawl-mods.md §6.5).
//!
//! Each build keeps its save in `<User>/Saves/<16 hex digits of its hash>/`, laid out like a NAND
//! root. Until 2026-10-14 a Brawl-based build with no save yet started from P+'s template save
//! (every Brawl mod uses Brawl's title, RSBE), kept it at the end, and so had P+'s name tags and
//! controls ("NoTap") for good (prod: REX, vanilla Brawl). Dolphin now starts such a build without
//! a save; a build's store that holds a Brawl save is deleted here once, so the game makes its own
//! next time. Other games' stores (another title) never had P+'s save and are left alone.
//!
//! The port of `mods/template_saves.ts`.

use std::fs;
use std::path::Path;

use ppo_common::node_error::NodeError;
use ppo_common::node_path::join;

use crate::save_import::{blocking, mkdir_p};

/// Brawl NTSC-U's save inside a NAND root, the title P+'s template save is for.
const BRAWL_TITLE: [&str; 3] = ["title", "00010000", "52534245"];
/// In `<User>/Saves/` once the cleanup has run.
pub const TEMPLATE_SAVES_CLEARED: &str = ".pplus-template-saves-cleared";

/// `/^[0-9a-f]{16}$/i`.
fn is_build_store(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_directory(p: &str) -> bool {
    fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

/// Deletes every build store in `<user_folder>/Saves` that holds a Brawl save, unless that was done
/// before; returns the stores deleted. Run while no Dolphin uses the User folder.
/// (`log` defaults to nothing in the original: pass `|_| {}`.)
pub async fn clear_template_seeded_saves(user_folder: &str, log: impl Fn(&str) + Send + 'static) -> Result<Vec<String>, NodeError> {
    let u = user_folder.to_owned();
    blocking(move || clear_template_seeded_saves_sync(&u, &log)).await
}

pub fn clear_template_seeded_saves_sync(user_folder: &str, log: &dyn Fn(&str)) -> Result<Vec<String>, NodeError> {
    let saves = join(&[user_folder, "Saves"]);
    let marker = join(&[&saves, TEMPLATE_SAVES_CLEARED]);
    // No build has kept a save yet: the marker still goes in, or the saves this Dolphin makes from
    // now on (without P+'s) would be cleared at the next launch.
    mkdir_p(&saves)?;
    let mut entries: Vec<String> = fs::read_dir(&saves)
        .map_err(|e| NodeError::from_io(&e, "scandir", &saves))?
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    // fs.readdir's order (by the names' bytes on macOS and Linux).
    ppo_common::node_fs::sort_as_readdir(&mut entries, |name| name);
    if entries.iter().any(|e| e == TEMPLATE_SAVES_CLEARED) {
        return Ok(Vec::new());
    }
    let mut cleared = Vec::new();
    for name in &entries {
        let store = join(&[&saves, name]);
        let mut parts = vec![store.as_str()];
        parts.extend(BRAWL_TITLE);
        if is_build_store(name) && is_directory(&join(&parts)) {
            ppo_common::node_fs::rm_blocking(Path::new(&store), ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 })?;
            cleared.push(name.clone());
        }
    }
    let now = ppo_common::js_date::to_iso_string(ppo_common::js::date_now()).unwrap_or_default();
    fs::write(&marker, format!("{now}\n")).map_err(|e| NodeError::from_io(&e, "open", &marker))?;
    log(&if cleared.is_empty() {
        "No build's Brawl save started from P+'s save".to_owned()
    } else {
        format!("Cleared the Brawl saves of {} build(s) that started from P+'s save: {}", cleared.len(), cleared.join(", "))
    });
    Ok(cleared)
}
