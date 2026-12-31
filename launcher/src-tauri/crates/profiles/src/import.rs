//! A shared profile ([`crate::shared`]) brought in: what of it isn't here is fetched from where it is from, or taken from
//! the zip, and added to the libraries turned off. Only then is it turned on (setup.rs), so an import that is stopped
//! changes nothing. What can't be had any more is left out, and the page is told.

use crate::choices::Choices;
use crate::export::Parts;
use crate::shared::{Origin, Shared, SharedPack, SharedSkin, SharedSong, SharedStage};
use crate::zip::{Reader, MAX_ENTRY};
use futures::StreamExt;
use ppo_core::Scope;
use ppo_dolphin_install::disk_space::ensure_free_space;
use ppo_mod_pack::sources::{fetch_link, OnBytes};
use ppo_music::setup::choices::MusicChoices;
use ppo_music::setup::Music;
use ppo_skins::hd_textures::{installed, HdPack};
use ppo_skins::library::SkinSource;
use ppo_skins::library_setup::shared::{fetch_mod, SharedFile, WantedSkin};
use ppo_skins::library_setup::Shelf;
use ppo_skins::texture_packs::{self, PackId};
use ppo_skins::texture_skins;
use ppo_stages::art::{ArtFrom, Chosen};
use ppo_stages::library::choices::StageChoices;
use ppo_stages::library::From as StageFrom;
use ppo_stages::setup::choices::Wanted as WantedStage;
use ppo_stages::setup::Stages;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::watch;

const LOG: Scope = Scope::new("skin-profiles");
/// How many are fetched at the same time.
const AT_ONCE: usize = 4;
/// The largest file of a skin or stage in a zip.
const MAX_MODEL: u64 = 64 << 20;
const MAX_PICTURE: u64 = 32 << 20;

/// The libraries things are added to.
#[derive(Clone)]
pub struct Libraries {
    pub shelf: Shelf,
    pub stages: Arc<Stages>,
    pub music: Arc<Music>,
    /// The netplay Dolphin's User folder, which has the texture packs.
    pub user: Arc<dyn Fn() -> String + Send + Sync>,
}

/// What a file has, for the page to ask with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Part {
    pub count: usize,
    /// Those that are in the library already.
    pub here: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Look {
    pub name: String,
    pub skins: Part,
    pub textures: Part,
    pub stages: Part,
    pub music: Part,
    /// The games' HD textures among them that aren't installed here, and what each takes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hd: Vec<HdWanted>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HdWanted {
    pub game: &'static str,
    pub size: u64,
}

/// One that wasn't added.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failure {
    pub name: String,
    pub why: String,
}

/// The names things have here, by the ones they were shared under.
#[derive(Debug, Default)]
struct Kept {
    skins: BTreeMap<String, String>,
    textures: BTreeMap<PackId, PackId>,
    stages: BTreeMap<String, String>,
    songs: BTreeMap<String, String>,
}

/// What wasn't in the libraries before.
#[derive(Debug, Default)]
struct New {
    skins: Vec<String>,
    textures: Vec<PackId>,
    stages: Vec<String>,
    songs: Vec<String>,
}

#[derive(Default)]
struct Done {
    kept: Kept,
    new: New,
    failed: Vec<Failure>,
}

/// What came of an import.
pub struct Brought {
    pub choices: Choices,
    pub failed: Vec<Failure>,
    /// The games whose HD textures are on in it, and aren't installed here.
    pub hd: Vec<&'static str>,
}

/// What is fetched as one, and what of it is wanted.
enum Job {
    /// Skins, stages and texture packs behind one link.
    Link { source: SkinSource, skins: Vec<SharedSkin>, stages: Vec<SharedStage>, packs: Vec<SharedPack> },
    Sound { id: u64, songs: Vec<SharedSong> },
    /// Files in the zip.
    Skin(SharedSkin),
    Stage(SharedStage),
    Pack(SharedPack),
    Song(SharedSong),
}

impl Job {
    fn names(&self) -> Vec<String> {
        let of = |o: &Origin| o.name.clone();
        match self {
            Job::Link { skins, stages, packs, .. } => skins.iter().map(|s| of(&s.from)).chain(stages.iter().map(|s| of(&s.from))).chain(packs.iter().map(|p| of(&p.from))).collect(),
            Job::Sound { songs, .. } => songs.iter().map(|s| of(&s.from)).collect(),
            Job::Skin(s) => vec![of(&s.from)],
            Job::Stage(s) => vec![of(&s.from)],
            Job::Pack(p) => vec![of(&p.from)],
            Job::Song(s) => vec![of(&s.from)],
        }
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// The pack here that `pack` is: one from the same file, or an own one with the same textures.
fn pack_here(user: &str, all: &[texture_packs::TexturePack], pack: &SharedPack, zip: Option<&Reader>) -> Option<PackId> {
    if let Some(hd) = pack.hd_pack() {
        return installed(user, hd).map(|_| hd.id());
    }
    let id = pack.id();
    let of_build = all.iter().filter(|p| p.folder == id.folder);
    let same = |p: &&texture_packs::TexturePack| match (&pack.from.data, &pack.from.source) {
        (Some(dir), _) => zip.is_some_and(|z| {
            let inside = z.below(dir);
            p.files == inside.len() as u64 && p.size == inside.iter().map(|f| f.1).sum::<u64>() && p.name == id.name
        }),
        (None, source) => source.is_some() && texture_packs::source_of(PathBuf::from(&p.path).as_path()).0 == *source,
    };
    of_build.into_iter().find(same).map(|p| PackId { folder: p.folder.clone(), name: p.name.clone() })
}

/// The skin here that `s` is: the same one, or the same file of the same mod. (A skin added by an older launcher has no
/// hash of its file, and another one may have made it into something else.)
fn skin_here(lib: &ppo_skins::library::Library, s: &SharedSkin) -> Option<String> {
    let same_place = |have: &&ppo_skins::library::LibrarySkin| match (&have.source, &s.from.source) {
        (SkinSource::Gamebanana { file_id: a, .. }, Some(SkinSource::Gamebanana { file_id: b, .. })) => a == b && s.path.is_some() && have.origin == s.path,
        _ => false,
    };
    let same = lib.find(&s.choice.sha256, s.choice.file_sha256.as_deref());
    same.or_else(|| lib.all().iter().find(same_place)).map(|s| s.sha256.clone())
}

/// What of `shared` is in the libraries.
async fn here(l: &Libraries, shared: &Shared, zip: Option<&Arc<Mutex<Reader>>>) -> Result<Kept, String> {
    let wanted = shared.skins.clone();
    let skins = l.shelf.read(move |lib| wanted.iter().filter_map(|s| Some((s.choice.sha256.clone(), skin_here(lib, s)?))).collect()).await?;
    let (stages, music, user, shared, zip) = (l.stages.clone(), l.music.clone(), (l.user)(), shared.clone(), zip.cloned());
    blocking(move || {
        let (stage_lib, songs, packs) = (stages.read(), music.read(), texture_packs::list(&user, true));
        let zip = zip.as_ref().map(|z| locked(z));
        let zip = zip.as_deref();
        Ok(Kept {
            skins,
            textures: shared.textures.iter().filter_map(|p| Some((p.id(), pack_here(&user, &packs, p, zip)?))).collect(),
            stages: shared.stages.list.iter().filter(|s| stage_lib.get(&s.sha256).is_some()).map(|s| (s.sha256.clone(), s.sha256.clone())).collect(),
            songs: shared.music.songs.iter().filter(|s| songs.get(&s.id).is_some()).map(|s| (s.id.clone(), s.id.clone())).collect(),
        })
    })
    .await
}

/// The HD textures to download: of games that are installed.
fn wants_hd(l: &Libraries, shared: &Shared, kept: &Kept) -> Vec<&'static HdPack> {
    let mut wanted: Vec<_> = {
        let packs = shared.textures.iter().filter_map(SharedPack::hd_pack);
        packs.filter(|p| !kept.textures.contains_key(&p.id()) && l.shelf.has_game(p.build)).collect()
    };
    wanted.dedup_by_key(|p| p.build);
    wanted
}

pub async fn look(l: &Libraries, shared: &Shared, zip: Option<Reader>) -> Result<Look, String> {
    let kept = here(l, shared, zip.map(|z| Arc::new(Mutex::new(z))).as_ref()).await?;
    let on: BTreeSet<&String> = shared.stages.on.values().flat_map(|on| on.values()).collect();
    Ok(Look {
        name: shared.name.clone(),
        skins: Part { count: shared.skins.len(), here: kept.skins.len() },
        textures: Part { count: shared.textures.len(), here: kept.textures.len() },
        stages: Part { count: on.len(), here: on.iter().filter(|s| kept.stages.contains_key(**s)).count() },
        music: Part { count: shared.music.songs.len(), here: kept.songs.len() },
        hd: wants_hd(l, shared, &kept).into_iter().map(|p| HdWanted { game: p.game, size: p.bytes }).collect(),
    })
}

/// One import: what it adds to, the zip, and whether it was stopped.
#[derive(Clone)]
struct Import {
    l: Libraries,
    zip: Option<Arc<Mutex<Reader>>>,
    stop: watch::Receiver<bool>,
    builds: Vec<String>,
}

const STOPPED: &str = "stopped";

impl Import {
    /// `fetch`, unless the import is stopped meanwhile.
    async fn unless_stopped<T>(&self, fetch: impl std::future::Future<Output = Result<T, String>>) -> Result<T, String> {
        let mut stop = self.stop.clone();
        tokio::select! {
            got = fetch => got,
            _ = stop.wait_for(|s| *s) => Err(STOPPED.into()),
        }
    }

    fn scratch(&self) -> PathBuf {
        static NO: AtomicUsize = AtomicUsize::new(0);
        self.l.shelf.scratch(&format!("profile-{}", NO.fetch_add(1, Ordering::Relaxed)))
    }

    fn entry(&self, name: &str, max: u64) -> Result<Vec<u8>, String> {
        locked(self.zip.as_ref().ok_or("The file is missing.")?).read(name, max)
    }

    async fn read(&self, name: &str, max: u64) -> Result<Vec<u8>, String> {
        let (i, name) = (self.clone(), name.to_owned());
        blocking(move || i.entry(&name, max)).await
    }

    async fn wanted(&self, s: &SharedSkin) -> WantedSkin {
        let mut pictures = Vec::new();
        for (kind, at) in &s.pictures {
            match self.read(at, MAX_PICTURE).await {
                Ok(png) => pictures.push((kind.clone(), png)),
                Err(e) => LOG.warn(format!("A shared skin's picture was left out: {e}")),
            }
        }
        WantedSkin { sha256: s.choice.sha256.clone(), file_sha256: s.choice.file_sha256.clone(), path: s.path.clone(), name: s.from.name.clone(), pictures }
    }

    async fn skins(&self, file: SharedFile, of: &[SharedSkin], done: &mut Done) -> Result<(), String> {
        let mut wanted = Vec::new();
        for s in of {
            wanted.push(self.wanted(s).await);
        }
        let added = self.l.shelf.add_shared(file, wanted).await?;
        for s in of {
            let sha = &s.choice.sha256;
            match added.kept.get(sha) {
                None => done.failed.push(Failure { name: s.from.name.clone(), why: "This file isn't in the mod any more.".into() }),
                // (Its sharper textures are named after the very file's own.)
                Some(kept) if kept == sha && added.new.contains(sha) && s.sharp.is_some() => {
                    let (i, dir, sha) = (self.clone(), s.sharp.clone().unwrap_or_default(), sha.clone());
                    let sharp = blocking(move || {
                        let names = locked(i.zip.as_ref().ok_or("The file is missing.")?).below(&dir);
                        let files = names.into_iter().map(|(n, _)| Ok((n[dir.len()..].to_owned(), i.entry(&n, MAX_ENTRY)?))).collect::<Result<Vec<_>, String>>()?;
                        texture_skins::keep_sharp_of(&(i.l.user)(), &sha, &files)
                    });
                    if let Err(e) = sharp.await {
                        LOG.warn(format!("A shared skin's textures were left out: {e}"));
                    }
                }
                Some(_) => {}
            }
        }
        done.kept.skins.extend(added.kept);
        done.new.skins.extend(added.new);
        Ok(())
    }

    async fn stages(&self, file: String, bytes: Arc<Vec<u8>>, from: StageFrom, of: &[SharedStage], done: &mut Done) -> Result<(), String> {
        let wanted: Vec<WantedStage> = of.iter().map(|s| WantedStage { sha256: s.sha256.clone(), file: s.file.clone(), name: s.from.name.clone() }).collect();
        let (stages, builds) = (self.l.stages.clone(), self.builds.clone());
        let (added, had) = blocking(move || {
            let had: BTreeSet<String> = stages.all().into_iter().map(|s| s.sha256).collect();
            Ok((stages.add_shared(&builds, &file, &bytes, &from, &wanted)?, had))
        })
        .await?;
        for s in of.iter().filter(|s| !added.contains_key(&s.sha256)) {
            done.failed.push(Failure { name: s.from.name.clone(), why: "This file isn't in the mod any more.".into() });
        }
        done.new.stages.extend(added.values().filter(|s| !had.contains(*s)).cloned());
        done.kept.stages.extend(added);
        Ok(())
    }

    /// The textures at `from` as the pack `of`, off.
    async fn pack(&self, from: PathBuf, of: &SharedPack, source: Option<(SkinSource, Option<String>)>, done: &mut Done) -> Result<(), String> {
        let (user, of, handle) = ((self.l.user)(), of.clone(), tokio::runtime::Handle::current());
        let id = of.id();
        let here = blocking(move || {
            let room = |bytes: u64| handle.block_on(ensure_free_space(&user, bytes as f64, "The textures", None)).map_err(|e| e.message);
            let name = texture_packs::import(&user, &of.build, &[from], Some(&of.from.name), &room)?;
            let here = PackId { folder: of.id().folder, name };
            // (An import puts it where it shows.)
            texture_packs::move_pack(&user, &here.folder, &here.name, false)?;
            if let Some((source, author)) = source {
                texture_packs::set_source(&user, &here.folder, &here.name, &source, author.as_deref())?;
            }
            Ok(here)
        })
        .await?;
        done.new.textures.push(here.clone());
        done.kept.textures.insert(id, here);
        Ok(())
    }

    /// A pack of the zip, its files put in a folder first. (Their names are made safe as the pack is imported; here they
    /// have others.)
    async fn unpacked(&self, dir: String) -> Result<PathBuf, String> {
        let (i, to) = (self.clone(), self.scratch());
        let user = (self.l.user)();
        let need = locked(self.zip.as_ref().ok_or("The file is missing.")?).below(&dir).iter().map(|f| f.1).sum::<u64>();
        ensure_free_space(&user, need as f64 * 2.0, "The textures", None).await.map_err(|e| e.message)?;
        blocking(move || {
            let made = (|| {
                let names = locked(i.zip.as_ref().ok_or("The file is missing.")?).below(&dir);
                for (name, _) in names {
                    if *i.stop.borrow() {
                        return Err(STOPPED.to_owned());
                    }
                    let rel = &name[dir.len()..];
                    let Some(at) = plain_path(rel) else { continue };
                    let at = to.join(at);
                    let bytes = i.entry(&name, MAX_ENTRY)?;
                    ppo_common::fs_stat::create_dir_all(at.parent().unwrap_or(&to)).and_then(|()| std::fs::write(&at, bytes)).map_err(|e| format!("{rel}: {e}"))?;
                }
                Ok(())
            })();
            if made.is_err() {
                let _ = std::fs::remove_dir_all(&to);
            }
            made.map(|()| to)
        })
        .await
    }

    async fn song(&self, file: String, bytes: Vec<u8>, s: &SharedSong, done: &mut Done) -> Result<(), String> {
        let last = match &s.last_stock {
            Some(at) => self.read(at, MAX_ENTRY).await.ok(),
            None => None,
        };
        let (music, like) = (self.l.music.clone(), s.like());
        let (id, new) = blocking(move || music.add_shared(bytes, &file, &like, last)).await?;
        if new {
            done.new.songs.push(id.clone());
        }
        done.kept.songs.insert(s.id.clone(), id);
        Ok(())
    }

    async fn fetch(&self, source: &SkinSource, on_bytes: OnBytes) -> Result<SharedFile, String> {
        match source {
            SkinSource::Gamebanana { mod_id, file_id, .. } => self.unless_stopped(fetch_mod(*mod_id, *file_id, on_bytes)).await,
            SkinSource::Url { url } => {
                let got = self.unless_stopped(fetch_link(url)).await?;
                let name = got.name.rsplit_once('.').map_or(got.name.as_str(), |(s, _)| s).to_owned();
                Ok(SharedFile { file: got.name, bytes: got.bytes, source: source.clone(), name, author: None })
            }
            SkinSource::File => Err("The file is missing.".into()),
        }
    }

    async fn link(&self, source: &SkinSource, skins: &[SharedSkin], stages: &[SharedStage], packs: &[SharedPack], on_bytes: OnBytes, done: &mut Done) -> Result<(), String> {
        let got = self.fetch(source, on_bytes).await?;
        let mut fail = |of: Vec<&Origin>, why: String| done.failed.extend(of.into_iter().map(|o| Failure { name: o.name.clone(), why: why.clone() }));
        let mut later = Vec::new();
        let bytes = Arc::new(got.bytes);
        let author = got.author.clone();
        // (Each kind by itself: what is wrong with one doesn't take the others along.)
        let mut all = Done::default();
        if !skins.is_empty() {
            let file = SharedFile { file: got.file.clone(), bytes: bytes.to_vec(), source: got.source.clone(), name: got.name.clone(), author: author.clone() };
            if let Err(e) = self.skins(file, skins, &mut all).await {
                fail(skins.iter().map(|s| &s.from).collect(), e);
            }
        }
        if !stages.is_empty() {
            let picture = stages.iter().find_map(|s| s.picture.clone());
            let from = StageFrom { name: got.name.clone(), author: author.clone(), source: got.source.clone(), picture };
            if let Err(e) = self.stages(got.file.clone(), bytes.clone(), from, stages, &mut all).await {
                fail(stages.iter().map(|s| &s.from).collect(), e);
            }
        }
        if !packs.is_empty() {
            let at = self.scratch();
            let (to, bytes) = (at.clone(), bytes.clone());
            blocking(move || ppo_common::fs_stat::create_dir_all(to.parent().unwrap_or(&to)).and_then(|()| std::fs::write(&to, &*bytes)).map_err(|e| e.to_string())).await?;
            for p in packs {
                if let Err(e) = self.pack(at.clone(), p, Some((got.source.clone(), author.clone())), &mut all).await {
                    later.push((&p.from, e));
                }
            }
            let _ = std::fs::remove_file(&at);
        }
        later.into_iter().for_each(|(o, e)| fail(vec![o], e));
        done.join(all);
        Ok(())
    }

    async fn run(&self, job: &Job, on_bytes: OnBytes, done: &mut Done) -> Result<(), String> {
        if *self.stop.borrow() {
            return Err(STOPPED.into());
        }
        const MISSING: &str = "The file is missing.";
        match job {
            Job::Link { source, skins, stages, packs } => self.link(source, skins, stages, packs, on_bytes, done).await,
            Job::Sound { id, songs } => {
                let got = self.unless_stopped(ppo_music::listing::sound(*id)).await?;
                for s in songs {
                    if let Err(why) = self.song(got.file.clone(), got.bytes.clone(), s, done).await {
                        done.failed.push(Failure { name: s.from.name.clone(), why });
                    }
                }
                Ok(())
            }
            Job::Skin(s) => {
                let bytes = self.read(s.from.data.as_ref().ok_or(MISSING)?, MAX_MODEL).await?;
                // (The import knows a costume by its file's name.)
                let file = s.path.as_deref().and_then(|p| p.rsplit(['/', '\\']).next()).unwrap_or("skin.pac").to_owned();
                let file = SharedFile { file, bytes, source: SkinSource::File, name: s.from.name.clone(), author: s.from.author.clone() };
                self.skins(file, std::slice::from_ref(s), done).await
            }
            Job::Stage(s) => {
                let bytes = self.read(s.from.data.as_ref().ok_or(MISSING)?, MAX_MODEL).await?;
                let from = StageFrom { name: s.from.name.clone(), author: s.from.author.clone(), source: SkinSource::File, picture: None };
                let file = s.file.rsplit(['/', '\\']).next().unwrap_or(&s.file).to_owned();
                self.stages(file, Arc::new(bytes), from, std::slice::from_ref(s), done).await
            }
            Job::Pack(p) => {
                let dir = self.unpacked(p.from.data.clone().ok_or(MISSING)?).await?;
                let made = self.pack(dir.clone(), p, None, done).await;
                let _ = std::fs::remove_dir_all(&dir);
                made
            }
            Job::Song(s) => {
                let at = s.from.data.as_ref().ok_or(MISSING)?;
                let bytes = self.read(at, MAX_ENTRY).await?;
                let ending = at.rsplit('.').next().unwrap_or("brstm");
                self.song(format!("{}.{ending}", s.from.name), bytes, s, done).await
            }
        }
    }

    /// Takes back what was added.
    async fn undo(&self, new: New) {
        let user = (self.l.user)();
        let (stages, music) = (self.l.stages.clone(), self.l.music.clone());
        let skins = self.l.shelf.remove_all(new.skins).await;
        let others = blocking(move || {
            stages.remove_all(&new.stages)?;
            music.remove_all(&new.songs)?;
            new.textures.iter().try_for_each(|p| texture_packs::remove(&user, &p.folder, &p.name))
        })
        .await;
        for e in [skins, others].into_iter().filter_map(Result::err) {
            LOG.warn(format!("Not all of a stopped import was removed: {e}"));
        }
    }
}

impl Done {
    fn join(&mut self, other: Done) {
        self.kept.skins.extend(other.kept.skins);
        self.kept.textures.extend(other.kept.textures);
        self.kept.stages.extend(other.kept.stages);
        self.kept.songs.extend(other.kept.songs);
        self.new.skins.extend(other.new.skins);
        self.new.textures.extend(other.new.textures);
        self.new.stages.extend(other.new.stages);
        self.new.songs.extend(other.new.songs);
        self.failed.extend(other.failed);
    }
}

/// A path of plain names below a folder.
fn plain_path(path: &str) -> Option<PathBuf> {
    let bad = |p: &&str| p.is_empty() || *p == "." || *p == ".." || p.ends_with(['.', ' ']) || p.chars().any(|c| (c as u32) < 32 || "<>:\"|?*\\".contains(c));
    let parts: Vec<&str> = path.split('/').collect();
    if parts.iter().any(bad) { None } else { Some(parts.iter().collect()) }
}

/// What has to be fetched, each link once.
fn jobs(shared: &Shared, kept: &Kept) -> Vec<Job> {
    let mut out: Vec<Job> = Vec::new();
    fn link<'a>(out: &'a mut Vec<Job>, of: &SkinSource) -> &'a mut Job {
        let at = out.iter().position(|j| matches!(j, Job::Link { source, .. } if source == of)).unwrap_or_else(|| {
            out.push(Job::Link { source: of.clone(), skins: Vec::new(), stages: Vec::new(), packs: Vec::new() });
            out.len() - 1
        });
        &mut out[at]
    }
    for s in shared.skins.iter().filter(|s| !kept.skins.contains_key(&s.choice.sha256)) {
        match &s.from.source {
            Some(source) if s.from.data.is_none() => {
                if let Job::Link { skins, .. } = link(&mut out, source) {
                    skins.push(s.clone());
                }
            }
            _ => out.push(Job::Skin(s.clone())),
        }
    }
    let on: BTreeSet<&String> = shared.stages.on.values().flat_map(|on| on.values()).collect();
    for s in shared.stages.list.iter().filter(|s| on.contains(&s.sha256) && !kept.stages.contains_key(&s.sha256)) {
        match &s.from.source {
            Some(source) if s.from.data.is_none() => {
                if let Job::Link { stages, .. } = link(&mut out, source) {
                    stages.push(s.clone());
                }
            }
            _ => out.push(Job::Stage(s.clone())),
        }
    }
    for p in shared.textures.iter().filter(|p| !p.hd && !kept.textures.contains_key(&p.id())) {
        match &p.from.source {
            Some(source) if p.from.data.is_none() => {
                if let Job::Link { packs, .. } = link(&mut out, source) {
                    packs.push(p.clone());
                }
            }
            _ => out.push(Job::Pack(p.clone())),
        }
    }
    for s in shared.music.songs.iter().filter(|s| !kept.songs.contains_key(&s.id)) {
        let Some(id) = s.sound().filter(|_| s.from.data.is_none()) else {
            out.push(Job::Song(s.clone()));
            continue;
        };
        match out.iter_mut().find_map(|j| if let Job::Sound { id: of, songs } = j { (*of == id).then_some(songs) } else { None }) {
            Some(songs) => songs.push(s.clone()),
            None => out.push(Job::Sound { id, songs: vec![s.clone()] }),
        }
    }
    out
}

/// Leaves out the parts that weren't asked for.
pub fn only(mut shared: Shared, parts: Parts) -> Shared {
    if !parts.skins {
        shared.skins.clear();
    }
    if !parts.textures {
        shared.textures.clear();
    }
    if !parts.stages {
        shared.stages = Default::default();
    }
    if !parts.music {
        shared.music = Default::default();
    }
    shared
}

/// How far an import is: `done` of `total` files, and how much of all of it that is (0 to 1).
pub type Told = Arc<dyn Fn(usize, usize, f64) + Send + Sync>;

/// Brings everything of `shared` into the libraries, on nowhere yet. None: it was stopped, and nothing is left of it.
pub async fn bring(l: &Libraries, shared: Shared, zip: Option<Reader>, stop: watch::Receiver<bool>, told: Told) -> Result<Option<Brought>, String> {
    let zip = zip.map(|z| Arc::new(Mutex::new(z)));
    let kept = here(l, &shared, zip.as_ref()).await?;
    let jobs = jobs(&shared, &kept);
    let i = Import { l: l.clone(), zip, stop, builds: shared.stages.on.keys().cloned().collect() };
    let mut done = Done { kept, ..Done::default() };
    let total = jobs.len();
    let parts = Arc::new(Mutex::new(vec![0.0f64; total]));
    told(0, total, 0.0);
    let tell = {
        let (parts, told) = (parts.clone(), told.clone());
        Arc::new(move |no: usize, part: f64| {
            let mut parts = locked(&parts);
            parts[no] = part;
            told(parts.iter().filter(|p| **p >= 1.0).count(), total, parts.iter().sum::<f64>() / total as f64);
        })
    };
    let run = |(no, job): (usize, Job)| {
        let (i, tell) = (i.clone(), tell.clone());
        async move {
            let t = tell.clone();
            // (The last tenth is adding it.)
            let on_bytes: OnBytes = Arc::new(move |here, of| t(no, if of > 0 { 0.9 * here as f64 / of as f64 } else { 0.0 }.min(0.9)));
            let mut done = Done::default();
            if let Err(why) = i.run(&job, on_bytes, &mut done).await {
                LOG.info(format!("Not imported: {why}"));
                done.failed.extend(job.names().into_iter().map(|name| Failure { name, why: why.clone() }));
            }
            tell(no, 1.0);
            done
        }
    };
    let mut running = futures::stream::iter(jobs.into_iter().enumerate()).map(run).buffer_unordered(AT_ONCE);
    while let Some(one) = running.next().await {
        done.join(one);
    }
    drop(running);
    if *i.stop.borrow() {
        i.undo(done.new).await;
        return Ok(None);
    }
    let nothing = done.kept.skins.is_empty() && done.kept.textures.is_empty() && done.kept.stages.is_empty() && done.kept.songs.is_empty();
    if let Some(f) = done.failed.first().filter(|_| nothing) {
        return Err(f.why.clone());
    }
    let hd = wants_hd(l, &shared, &done.kept).into_iter().map(|p| p.build).collect();
    let (stages, music, failed) = (l.stages.clone(), l.music.clone(), std::mem::take(&mut done.failed));
    let choices = {
        let i = i.clone();
        blocking(move || turned(&i, &stages, &music, shared, done.kept)).await?
    };
    Ok(Some(Brought { choices, failed, hd }))
}

/// The choices of `shared` with the names things have here.
fn turned(i: &Import, stages: &Stages, music: &Music, shared: Shared, kept: Kept) -> Result<Choices, String> {
    let mut out = Choices::default();
    for s in shared.skins {
        if let Some(sha) = kept.skins.get(&s.choice.sha256) {
            out.skins.push(ppo_skins::library::choices::SkinChoice { sha256: sha.clone(), file_sha256: None, ..s.choice });
        }
    }
    out.textures = kept.textures.into_values().collect();
    let here = |sha: &String| kept.stages.get(sha).cloned();
    let mut on = StageChoices::default();
    for (build, places) in shared.stages.on {
        let places: BTreeMap<String, String> = places.into_iter().filter_map(|(l, sha)| Some((l, here(&sha)?))).collect();
        if !places.is_empty() {
            on.on.insert(build, places);
        }
    }
    for (of, art) in shared.stages.art {
        let place = of.split_once('.').map(|(b, l)| (b.to_owned(), l.to_owned()));
        let Some(key) = (if place.is_some() { Some(of.clone()) } else { here(&of) }) else { continue };
        let chosen = match (art.from, &art.files) {
            (ArtFrom::Own, Some([icon, wide])) => {
                let (build, of) = place.unwrap_or_else(|| (ppo_skins::library::PPLUS.into(), key.clone()));
                let pictures = i.entry(icon, MAX_PICTURE).and_then(|a| Ok([a, i.entry(wide, MAX_PICTURE)?]));
                match pictures.and_then(|p| stages.add_shared_art(&build, &of, p)) {
                    Ok(chosen) => chosen,
                    Err(e) => {
                        LOG.warn(format!("A shared stage picture was left out: {e}"));
                        continue;
                    }
                }
            }
            (from, _) => Chosen { from, own: None },
        };
        on.art.insert(key, chosen);
    }
    out.stages = on;
    let lists = shared.music.playlists.into_iter().map(|mut p| {
        p.songs = p.songs.iter().filter_map(|s| if ppo_music::library::is_built_in(s) { Some(s.clone()) } else { kept.songs.get(s).cloned() }).collect();
        p
    });
    let lists: Vec<_> = lists.filter(|p| !p.songs.is_empty()).collect();
    let playlists = if lists.is_empty() { BTreeMap::new() } else { music.add_playlists(&lists)? };
    let games = shared.music.games.into_iter().map(|(g, m)| (g, m.renamed(&kept.songs, &playlists)));
    out.music = MusicChoices { games: games.collect(), ..MusicChoices::default() };
    Ok(out)
}
