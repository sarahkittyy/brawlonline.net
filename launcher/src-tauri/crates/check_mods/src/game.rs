//! The game files the checks compare with: the card of the Project+ release the launcher installs, and
//! the Brawl disc's files (put there by hand).

use ppo_dolphin_install::pplus_release::{pplus_release, PPLUS_SD_CARD_ENTRY};
use ppo_dolphin_install::remote_zip::{extract_large_entry, open_remote_zip, ExtractLargeEntry, OpenRemoteZip};
use std::path::{Path, PathBuf};

/// The card in `dir`, fetched when there is none of the release yet; an older release's is deleted.
pub async fn card(dir: &Path) -> Result<PathBuf, String> {
    let release = pplus_release();
    let card = dir.join(format!("pplus-{}.raw", release.version));
    if !card.is_file() {
        println!("fetching Project+ {}'s card", release.version);
        let zip = open_remote_zip(&release.url, OpenRemoteZip::default()).await.map_err(|e| e.message)?;
        let entry = zip.entries.iter().find(|e| e.name == PPLUS_SD_CARD_ENTRY).ok_or("the release has no card")?;
        // (What arrived of a failed download is gone on with the next time.)
        let packed = dir.join(format!("pplus-{}.packed", release.version));
        let opts = ExtractLargeEntry { verify_crc: true, ..Default::default() };
        extract_large_entry(&zip, entry, &card.to_string_lossy(), &packed.to_string_lossy(), opts).await.map_err(|e| e.message)?;
    }
    for old in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let name = old.file_name().to_string_lossy().into_owned();
        if name.starts_with("pplus-") && old.path() != card {
            println!("deleting {name}");
            let _ = std::fs::remove_file(old.path());
        }
    }
    Ok(card)
}
