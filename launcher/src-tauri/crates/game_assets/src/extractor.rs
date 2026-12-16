//! The extraction of the look from the disc and the SD card into the asset cache.

use std::sync::Arc;

use futures::FutureExt;
use ppo_brawl_assets::extract::{
    extract_brawl_assets, extract_missing_sounds, sounds_outdated, DiscInput, MissingSoundsOptions,
};
use ppo_brawl_assets::ErrorKind;
use ppo_ipc::{IpcError, IpcResult};
use serde_json::{Map, Value};

use crate::game_assets_manager::{DiscSource, ExtractFn, ExtractOptions, FillMissingFn, FillMissingOptions};
use crate::js;
use crate::types::GameAssetManifest;

/// What ppo-brawl-assets threw, as the JavaScript error it stands for.
pub(crate) fn thrown(err: ppo_brawl_assets::Error) -> IpcError {
    match err.kind {
        ErrorKind::Range => IpcError::named("RangeError", err.message),
        _ => IpcError::new(err.message),
    }
}

pub(crate) fn disc_input(disc: &DiscSource) -> DiscInput {
    match disc {
        DiscSource::Folder { path } => DiscInput::Folder { path: path.clone() },
        DiscSource::Iso { path, dolphin_tool_path } => {
            DiscInput::Iso { path: path.clone(), dolphin_tool_path: dolphin_tool_path.clone() }
        }
    }
}

/// Runs the Brawl/P+ asset extractor (ppo-brawl-assets) for the launcher theme.
pub fn extract_game_assets() -> ExtractFn {
    Arc::new(|opts: ExtractOptions| {
        js::blocking(move || {
            let on_progress = opts.on_progress.clone();
            let mut report = move |done: u32, total: u32, label: &str| {
                if let Some(on_progress) = &on_progress {
                    on_progress(done, total, label);
                }
            };
            let manifest = extract_brawl_assets(ppo_brawl_assets::extract::ExtractOptions {
                disc: Some(disc_input(&opts.disc)),
                sd_raw_path: opts.sd_raw_path.clone(),
                cache_dir: opts.cache_dir.clone(),
                on_progress: Some(&mut report),
                all_costumes: false,
                tmp_dir: None,
            })
            .map_err(thrown)?;
            Ok(Value::Object(manifest.0))
        })
        .boxed()
    })
}

/// Adds the sound effects to a cache extracted by a launcher from before they existed, or replaces outdated ones.
pub fn fill_missing_game_assets() -> FillMissingFn {
    Arc::new(|opts: FillMissingOptions| {
        js::blocking(move || {
            let manifest = extract_missing_sounds(&MissingSoundsOptions {
                disc: disc_input(&opts.disc),
                sd_raw_path: opts.sd_raw_path.clone(),
                cache_dir: opts.cache_dir.clone(),
                tmp_dir: None,
            })
            .map_err(thrown)?;
            Ok(manifest.map(|m| Value::Object(m.0)))
        })
        .boxed()
    })
}

/// Whether a cached manifest needs fillMissingGameAssets: no sounds, or not the catalog's; no ITEM SWITCH or stage icons.
pub fn game_assets_need_fill(manifest: &GameAssetManifest) -> IpcResult<bool> {
    // A manifest.json that holds a list, a number or a text has none of the fields.
    let empty = Map::new();
    let fields = manifest.as_object().unwrap_or(&empty);
    Ok(sounds_outdated(fields).map_err(|err| IpcError::named("TypeError", err.message))?
        || !js::truthy(fields.get("items"))
        || !js::truthy(fields.get("stages")))
}
