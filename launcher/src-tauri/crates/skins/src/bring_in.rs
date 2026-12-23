//! What a player imports (docs/design/skins-library.md §4.4): files, a folder or a link, whatever is in them.
//! Costume files become skins (import.rs). Textures become skins where they repaint a costume of Project+
//! (texture_skins.rs), and what is left of them a texture pack (texture_packs.rs). The player isn't asked
//! which of the two they have.

use crate::import::{costume_name, find_skins, ArchiveFile};
use crate::ipc::{SKINS_IMPORT_LINK, SKINS_LIBRARY_IMPORT};
use crate::library::{ImportRefusal, ImportResult, PPLUS};
use crate::library_setup::{files_of, Shelf};
use crate::pack::wanted;
use crate::setup::{files, ipc_error, show_pack, SkinsDolphin};
use crate::texture_packs;
use ppo_core::Scope;
use ppo_dolphin_install::disk_space::ensure_free_space;
use ppo_ipc::{IpcError, Registry};
use ppo_mod_pack::archive::{format_of, Format, Limits};
use serde::Deserialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const LOG: Scope = Scope::new("skins");
/// The largest archive read for costumes. (Texture packs are larger, and are read from the file.)
const MAX_IMPORT: u64 = 64 * 1024 * 1024;
const TOO_LARGE: &str = "The file is too large.";

#[derive(Deserialize)]
struct ImportPayload {
    paths: Vec<String>,
    build: String,
}

#[derive(Deserialize)]
struct LinkPayload {
    url: String,
    build: String,
}

/// What an import brought in.
#[derive(Default)]
struct Brought {
    result: ImportResult,
    /// The texture packs it left.
    packs: usize,
}

/// The costume files of a folder and their pictures; none when no file in it is a costume's.
fn folder_costumes(dir: &Path) -> Result<Vec<ArchiveFile>, String> {
    fn walk(dir: &Path, base: &str, limits: &Limits, seen: &mut usize, out: &mut Vec<(PathBuf, String, u64)>) -> Result<(), String> {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            *seen += 1;
            if *seen > limits.max_entries {
                return Err(TOO_LARGE.into());
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = if base.is_empty() { name } else { format!("{base}/{name}") };
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path(), &rel, limits, seen, out)?,
                Ok(t) if t.is_file() && wanted(&rel, 0) => out.push((e.path(), rel, e.metadata().map_or(0, |m| m.len()))),
                _ => {}
            }
        }
        Ok(())
    }
    let limits = Limits::default();
    let mut found = Vec::new();
    walk(dir, "", &limits, &mut 0, &mut found)?;
    if !found.iter().any(|f| costume_name(&f.1).is_some()) {
        return Ok(Vec::new());
    }
    found.retain(|f| f.2 <= limits.max_entry);
    if found.iter().map(|f| f.2).sum::<u64>() > limits.max_total {
        return Err(TOO_LARGE.into());
    }
    found.sort();
    found.into_iter().map(|(at, path, _)| Ok(ArchiveFile { data: std::fs::read(&at).map_err(|e| format!("{path}: {e}"))?, path })).collect()
}

/// The costume files of `path`, a folder, an archive or a costume file.
fn costumes_of(path: &Path) -> Result<Vec<ArchiveFile>, String> {
    if ppo_common::fs_stat::is_dir(path) {
        return folder_costumes(path);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if ppo_common::fs_stat::metadata(path).map_err(|e| e.to_string())?.len() > MAX_IMPORT {
        return Err(TOO_LARGE.into());
    }
    files_of(&name, std::fs::read(path).map_err(|e| e.to_string())?)
}

/// `paths` as they are imported: loose textures are one pack, everything else is its own.
fn grouped(paths: Vec<PathBuf>) -> Vec<Vec<PathBuf>> {
    let (textures, others): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| texture_packs::is_texture_file(p));
    others.into_iter().map(|p| vec![p]).chain((!textures.is_empty()).then_some(textures)).collect()
}

#[derive(Clone)]
struct Importer {
    dolphin: Arc<dyn SkinsDolphin>,
    shelf: Shelf,
}

impl Importer {
    /// The textures of `from`: the skins made of them when `skins` (else a pack that would make some is dropped:
    /// the costume files that came with it are those), and whether a pack is left.
    async fn textures(&self, from: Vec<PathBuf>, name: Option<String>, build: &str, skins: bool) -> Result<Brought, IpcError> {
        let user = self.dolphin.netplay_user_folder();
        let folder = crate::card_list::texture_folder(build);
        let handle = tokio::runtime::Handle::current();
        let (u, b) = (user.clone(), build.to_owned());
        let made = files(move || {
            let room = |bytes: u64| handle.block_on(ensure_free_space(&u, bytes as f64, "The textures", None)).map_err(|e| e.message);
            match texture_packs::import(&u, &b, &from, name.as_deref(), &room) {
                Err(e) if e == texture_packs::NO_TEXTURES => Ok(None),
                made => made.map(Some),
            }
        })
        .await?;
        let Some(name) = made else { return Ok(Brought::default()) };
        let dir = Path::new(&user).join("Load").join("Textures").join(&folder).join(&name);
        let mut out = Brought { packs: 1, ..Brought::default() };
        if !skins {
            if self.shelf.repaints(dir).await? {
                let (u, f, n) = (user, folder, name);
                files(move || texture_packs::remove(&u, &f, &n)).await?;
                return Ok(Brought::default());
            }
        } else if build == PPLUS {
            // (The extra slots skins go in are Project+'s: another game's pack stays one.)
            match self.shelf.take_textures(dir, name.clone(), user).await {
                Ok(added) => {
                    for why in &added.kept {
                        LOG.info(format!("{name} stays a texture pack: {why}"));
                    }
                    out = Brought { result: added.result, packs: usize::from(added.left) };
                }
                Err(e) => LOG.warn(format!("No skins made of {name}: {e}")),
            }
        }
        LOG.info(format!("Textures imported: {folder}/{name}, {} skins{}", out.result.added.len(), if out.packs > 0 { ", and a pack" } else { "" }));
        // (The pack, or the skins' own sharp pictures.)
        show_pack(&self.dolphin, folder, name, out.packs > 0).await?;
        Ok(out)
    }

    /// What the costume files (`costumes`) came to, then the textures of `from`. An error is one only when
    /// nothing came of either.
    async fn both(&self, costumes: Result<ImportResult, IpcError>, from: Vec<PathBuf>, name: Option<String>, build: &str) -> Result<Brought, IpcError> {
        let came = costumes.as_ref().is_ok_and(|r| !r.added.is_empty());
        let textures = self.textures(from, name, build, !came).await;
        match (costumes, textures) {
            (Ok(result), Ok(t)) if came => Ok(Brought { result, packs: t.packs }),
            (Ok(result), Err(e)) if came => {
                LOG.warn(format!("Its textures were not imported: {e}"));
                Ok(Brought { result, packs: 0 })
            }
            (_, Ok(t)) if t.packs > 0 || !t.result.added.is_empty() => Ok(t),
            (Err(e), Ok(_)) | (_, Err(e)) => Err(e),
            (Ok(result), Ok(_)) => Ok(Brought { result, packs: 0 }),
        }
    }

    async fn paths(&self, from: Vec<PathBuf>, build: &str) -> Result<Brought, IpcError> {
        if from.iter().all(|p| texture_packs::is_texture_file(p)) {
            return self.both(Ok(ImportResult::default()), from, None, build).await;
        }
        let at = from[0].clone();
        let costumes = async {
            let read = files(move || costumes_of(&at).map(|f| (at, find_skins(f)))).await?;
            self.shelf.add_found(read.1, &read.0).await
        }
        .await;
        self.both(costumes, from, None, build).await
    }

    async fn link(&self, url: &str, build: &str) -> Result<Brought, IpcError> {
        let (name, bytes, costumes) = self.shelf.add_link(url).await?;
        if format_of(&bytes) == Format::File {
            return costumes.map(|result| Brought { result, packs: 0 });
        }
        let at = self.shelf.scratch("link");
        let to = at.clone();
        files(move || ppo_common::fs_stat::create_dir_all(to.parent().unwrap_or(&to)).and_then(|()| std::fs::write(&to, bytes)).map_err(|e| e.to_string())).await?;
        let brought = self.both(costumes, vec![at.clone()], Some(name), build).await;
        let _ = files(move || std::fs::remove_file(&at).map_err(|e| e.to_string())).await;
        brought
    }
}

fn answer(what: &str, b: Brought) -> serde_json::Value {
    LOG.info(format!("Imported {what}: {} skins ({} refused), {} texture packs", b.result.added.len(), b.result.refused.len(), b.packs));
    for r in &b.result.refused {
        if let ImportRefusal::NotACostume { path, detail } = r {
            LOG.info(format!("Refused {path}: {detail}"));
        }
    }
    json!({ "result": b.result, "packs": b.packs })
}

pub fn setup(registry: &mut Registry, dolphin: Arc<dyn SkinsDolphin>, shelf: Shelf, builds: crate::library_setup::BuildsSource) {
    let known = move |build: &str| {
        if build == PPLUS || builds().iter().any(|b| b.id == build) {
            return Ok(());
        }
        Err(ipc_error("This game is not installed.".into()))
    };
    let importer = Importer { dolphin, shelf };

    let (i, k) = (importer.clone(), known.clone());
    registry.handle(SKINS_LIBRARY_IMPORT, move |ImportPayload { paths, build }| {
        let (i, ok) = (i.clone(), k(&build));
        async move {
            ok?;
            let mut out = Brought::default();
            let mut failed = None;
            for from in grouped(paths.into_iter().map(PathBuf::from).collect()) {
                match i.paths(from, &build).await {
                    Ok(one) => {
                        out.result.added.extend(one.result.added);
                        out.result.refused.extend(one.result.refused);
                        out.packs += one.packs;
                    }
                    Err(e) => {
                        LOG.warn(format!("Not imported: {e}"));
                        failed = failed.or(Some(e));
                    }
                }
            }
            match failed {
                Some(e) if out.result.added.is_empty() && out.packs == 0 => Err(e),
                _ => Ok(answer("files", out)),
            }
        }
    });

    registry.handle(SKINS_IMPORT_LINK, move |LinkPayload { url, build }| {
        let (i, ok) = (importer.clone(), known(&build));
        async move {
            ok?;
            Ok(answer("a link", i.link(&url, &build).await?))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::encode_png;
    use crate::texture_skins::tests::{cmpr, rig, squares, with};
    use futures::future::BoxFuture;
    use ppo_common::fs_stat::{create_dir_all, exists};
    use ppo_dolphin_base::netplay_args::CardOverlay;
    use ppo_dolphin_base::render_queue::RenderDolphin;
    use ppo_ipc::{Events, RecordedEvents};
    use serde_json::Value;

    struct NoDolphin(String);

    impl SkinsDolphin for NoDolphin {
        fn netplay_user_folder(&self) -> String {
            self.0.clone()
        }
        fn launch_skin_preview_dolphin(&self, _: Option<CardOverlay>) -> Arc<dyn RenderDolphin> {
            unreachable!()
        }
        fn launch_skin_thumbs_dolphin(&self, _: CardOverlay, _: u32) -> Arc<dyn RenderDolphin> {
            unreachable!()
        }
        /// (So no thumbnail is made.)
        fn render_busy(&self) -> bool {
            true
        }
        fn custom_textures_on(&self) -> BoxFuture<'static, bool> {
            Box::pin(async { true })
        }
        fn set_custom_textures(&self, _: bool) -> BoxFuture<'static, Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn whatever_is_in_it() {
        let r = rig("bring-in");
        let card = Path::new(&r.user).join("Wii").join("sd.raw");
        create_dir_all(card.parent().unwrap()).unwrap();
        std::fs::rename(&r.card, &card).unwrap();
        let mut registry = Registry::new();
        crate::setup::setup(
            &mut registry,
            Events::new(RecordedEvents::new()),
            crate::setup::SkinsSetup {
                dolphin: Arc::new(NoDolphin(r.user.clone())),
                user_data: r.dir.join("data").to_string_lossy().into_owned(),
                builds: Arc::new(Vec::new),
                website: String::new(),
            },
        );
        let put = |path: &str, data: &[u8]| {
            let at = r.dir.join(path);
            create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, data).unwrap();
            at.to_string_lossy().into_owned()
        };
        let import = |paths: Vec<String>| {
            let call = registry.invoke(SKINS_LIBRARY_IMPORT, json!({ "paths": paths, "build": "pplus" })).unwrap();
            async move { call.await.map(|v| (v["result"]["added"].as_array().map_or(0, Vec::len), v["packs"].as_u64().unwrap(), v["result"]["refused"].clone())) }
        };
        let none = Value::Array(Vec::new());
        let folder = |name: &str| r.dir.join(name).to_string_lossy().into_owned();
        let packs = Path::new(&r.user).join("Load").join("Textures").join("RSBE01-pplus");
        let green = encode_png(&squares(64, [20, 200, 20], [240, 240, 240])).unwrap();
        let other = "tex1_16x16_00000000000000aa_14.png";

        // A costume's textures.
        put(&format!("Green/{}", r.names["Body"]), &green);
        assert_eq!(import(vec![folder("Green")]).await.unwrap(), (1, 0, none.clone()));
        // A costume file, by itself and in a folder below, whose textures are for the same costume in another way.
        let pac = |c: [u8; 3]| with(&[cmpr("Body", &squares(64, c, [0, 0, 0]))]);
        let file = put("FitMario09.pac", &pac([1, 200, 200]));
        assert_eq!(import(vec![file]).await.unwrap(), (1, 0, none.clone()));
        put("Both/P+/FitMario10.pac", &pac([200, 1, 200]));
        put(&format!("Both/Dolphin/{}", r.names["Body"]), &green);
        assert_eq!(import(vec![folder("Both")]).await.unwrap(), (1, 0, none.clone()));
        assert!(!exists(packs.join("Both")));
        // Textures of something else beside a costume file, and loose ones: packs.
        put("Mixed/FitMario11.pac", &pac([200, 200, 1]));
        put(&format!("Mixed/{other}"), &green);
        assert_eq!(import(vec![folder("Mixed")]).await.unwrap(), (1, 1, none.clone()));
        let loose = vec![put(&format!("Loose/{other}"), &green), put("Loose/tex1_16x16_00000000000000bb_14.png", &green)];
        assert_eq!(import(loose).await.unwrap(), (0, 1, none.clone()));
        assert!(exists(packs.join("Mixed").join(other)) && exists(packs.join("Loose").join(other)));
        // Neither; and a path that isn't there, which keeps nothing else from coming in.
        let text = put("Text/readme.txt", b"hello");
        assert_eq!(import(vec![folder("Text")]).await.unwrap(), (0, 0, json!([{ "reason": "noCostume" }])));
        assert_eq!(import(vec![text]).await.unwrap(), (0, 0, json!([{ "reason": "noCostume" }])));
        assert!(import(vec![folder("Gone")]).await.is_err());
        let again = put("FitMario12.pac", &pac([90, 20, 200]));
        assert_eq!(import(vec![folder("Gone"), again]).await.unwrap(), (1, 0, none));
        let _ = std::fs::remove_dir_all(&r.dir);
    }
}
