//! The profiles' endpoints (launcher/src/profiles/ipc.ts), and turning one on.

use crate::choices::{Choices, On, There};
use crate::export::{self, Parts};
use crate::import::{self, Libraries};
use crate::shared;
use crate::store::{Profile, Store};
use futures::future::BoxFuture;
use ppo_core::Scope;
use ppo_ipc::{Empty, Events, IpcError, Registry, Success};
use ppo_music::setup::Music;
use ppo_skins::library::PPLUS;
use ppo_skins::library_setup::Shelf;
use ppo_skins::setup::{choose_packs, SkinsDolphin};
use ppo_skins::texture_packs::{self, PackId};
use ppo_stages::setup::Stages;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{watch, Mutex, MutexGuard};

const LOG: Scope = Scope::new("skin-profiles");
/// To the page: `{ done, total, part }`
pub const PROFILES_PROGRESS: &str = "profiles_progress";

/// Asks where to save a file: its name and its ending.
pub type SaveAs = Arc<dyn Fn(String, &'static str) -> BoxFuture<'static, Option<PathBuf>> + Send + Sync>;

pub struct ProfilesSetup {
    /// `<userData>`.
    pub user_data: PathBuf,
    pub dolphin: Arc<dyn SkinsDolphin>,
    pub shelf: Shelf,
    pub stages: Arc<Stages>,
    pub music: Arc<Music>,
    pub save_as: SaveAs,
    /// Shows a file in its folder.
    pub show: Arc<dyn Fn(&Path) + Send + Sync>,
}

pub struct Profiles {
    deps: ProfilesSetup,
    libraries: Libraries,
    /// One change after another; a switch holds it until all of it is done.
    store: Mutex<Store>,
    /// The import that runs.
    importing: StdMutex<Option<watch::Sender<bool>>>,
}

/// A profile as the page has it.
#[derive(Serialize)]
struct Shown {
    #[serde(flatten)]
    profile: Profile,
    on: On,
    /// The same of Project+ alone, for a Wii's card.
    pplus: On,
}

#[derive(Deserialize)]
struct IdPayload {
    id: String,
}
#[derive(Deserialize)]
struct CreatePayload {
    /// The one to copy; none: with nothing on.
    #[serde(default)]
    from: Option<String>,
}
#[derive(Deserialize)]
struct RenamePayload {
    id: String,
    name: String,
}
#[derive(Deserialize)]
struct ExportPayload {
    id: String,
    parts: Parts,
    files: bool,
}
#[derive(Deserialize)]
struct PathPayload {
    path: PathBuf,
}
#[derive(Deserialize)]
struct ImportPayload {
    path: PathBuf,
    parts: Parts,
    /// The name of the profile it becomes; none: it goes into the one that is on.
    #[serde(default)]
    name: Option<String>,
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// A file's name of a profile's.
fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if (c as u32) < 32 || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches('.').trim();
    if clean.is_empty() { "Profile".into() } else { clean.into() }
}

impl Profiles {
    fn new(deps: ProfilesSetup) -> Arc<Profiles> {
        let d = deps.dolphin.clone();
        let libraries = Libraries { shelf: deps.shelf.clone(), stages: deps.stages.clone(), music: deps.music.clone(), user: Arc::new(move || d.netplay_user_folder()) };
        let store = Mutex::new(Store::open(&deps.user_data));
        Arc::new(Profiles { deps, libraries, store, importing: StdMutex::default() })
    }

    /// The profiles, once a switch that the launcher was closed in is finished.
    async fn store(&self) -> Result<MutexGuard<'_, Store>, String> {
        let mut store = self.store.lock().await;
        if let Some(id) = store.unfinished().map(str::to_owned) {
            LOG.warn("A switch of profiles was not finished: it is now");
            let choices = store.read(&id)?;
            self.apply(choices).await?;
            store.finish()?;
        }
        Ok(store)
    }

    /// What is on now.
    async fn now(&self) -> Result<Choices, String> {
        let skins = self.deps.shelf.choices().await?;
        let (user, showing) = (self.deps.dolphin.netplay_user_folder(), self.deps.dolphin.custom_textures_on().await);
        let (stages, music) = (self.deps.stages.clone(), self.deps.music.clone());
        blocking(move || Ok(Choices { skins, textures: texture_packs::on_now(&user, showing), stages: stages.choices(), music: music.choices() })).await
    }

    async fn choices_in(&self, store: &Store, id: &str) -> Result<Choices, String> {
        if store.get(id)?.id == store.current() { self.now().await } else { store.read(id) }
    }

    /// What the profile `id` holds; none: it is the one that is on, or there is none like it.
    pub async fn choices_of_other(&self, id: &str) -> Result<Option<Choices>, String> {
        let store = self.store().await?;
        if store.current() == id { Ok(None) } else { store.read(id).map(Some) }
    }

    /// Exactly `choices` on. Answers what could not be.
    async fn apply(&self, choices: Choices) -> Result<Vec<String>, String> {
        let Choices { skins, textures, stages, music } = choices;
        self.deps.shelf.choose(skins).await?;
        let (s, m) = (self.deps.stages.clone(), self.deps.music.clone());
        blocking(move || {
            s.choose(&stages, false)?;
            m.choose(&music)
        })
        .await?;
        choose_packs(&self.deps.dolphin, textures, false).await
    }

    /// `choices` on top of what is on. Answers what there was no room for, by name or why.
    async fn apply_too(&self, choices: Choices) -> Result<Vec<String>, String> {
        let Choices { skins, textures, stages, music } = choices;
        let mut left = self.deps.shelf.choose_too(skins).await?;
        let (s, m) = (self.deps.stages.clone(), self.deps.music.clone());
        left.extend(
            blocking(move || {
                s.choose(&stages, true)?;
                m.choose_too(&music)
            })
            .await?,
        );
        if !textures.is_empty() {
            left.extend(choose_packs(&self.deps.dolphin, textures, true).await?);
        }
        Ok(left)
    }

    async fn switch(&self, store: &mut Store, id: &str) -> Result<Vec<String>, String> {
        if store.get(id)?.id == store.current() {
            return Ok(Vec::new());
        }
        // (Read first: one that can't be is an error before anything changes.)
        let next = store.read(id)?;
        let was = self.now().await?;
        let start = std::time::Instant::now();
        store.begin(id, &was)?;
        let failed = self.apply(next).await?;
        store.finish()?;
        LOG.info(format!("Switched profiles in {:?}{}", start.elapsed(), if failed.is_empty() { String::new() } else { format!("; not on: {failed:?}") }));
        Ok(failed)
    }

    async fn create(&self, from: Option<String>) -> Result<Vec<String>, String> {
        let mut store = self.store().await?;
        let new = match from {
            Some(id) => {
                let (name, choices) = (store.get(&id)?.name.clone(), self.choices_in(&store, &id).await?);
                store.add(Some(&name), &choices)?
            }
            None => store.add(None, &self.blank())?,
        };
        self.switch(&mut store, &new.id).await
    }

    fn blank(&self) -> Choices {
        Choices { music: self.deps.music.as_shipped(), ..Choices::default() }
    }

    async fn remove(&self, id: &str) -> Result<Vec<String>, String> {
        let mut store = self.store().await?;
        let mut failed = Vec::new();
        if store.get(id)?.id == store.current() {
            let all = store.all();
            let at = all.iter().position(|p| p.id == id).unwrap_or(0);
            let next = all.get(at + 1).or_else(|| at.checked_sub(1).and_then(|i| all.get(i))).ok_or("There is no other profile.")?.id.clone();
            failed = self.switch(&mut store, &next).await?;
        }
        store.remove(id)?;
        Ok(failed)
    }

    /// The profiles, each with what is on in it.
    async fn state(&self) -> Result<Value, String> {
        let store = self.store().await?;
        let now = self.now().await?;
        let skins = self.deps.shelf.read(|lib| lib.all().iter().map(|s| s.sha256.clone()).collect::<BTreeSet<_>>()).await?;
        let of: Vec<(Profile, Choices)> = store.all().iter().map(|p| {
            let choices = if p.id == store.current() { now.clone() } else { store.read(&p.id).unwrap_or_else(|e| {
                LOG.warn(format!("A profile can't be read: {e}"));
                Choices::default()
            }) };
            (p.clone(), choices)
        }).collect();
        let current = store.current().to_owned();
        drop(store);
        let (stages, music, user) = (self.deps.stages.clone(), self.deps.music.clone(), self.deps.dolphin.netplay_user_folder());
        blocking(move || {
            let mut textures: BTreeSet<PackId> = texture_packs::list(&user, true).into_iter().map(|p| PackId { folder: p.folder, name: p.name }).collect();
            textures.extend(ppo_skins::hd_textures::all_installed(&user).into_iter().map(|(id, _)| id));
            let stages: BTreeSet<String> = stages.all().into_iter().map(|s| s.sha256).collect();
            let songs = music.read();
            let there = There { skins: &skins, textures: &textures, stages: &stages, songs: &songs };
            let shown: Vec<Shown> = of.into_iter().map(|(profile, c)| Shown { profile, on: c.on(&there, None), pplus: c.on(&there, Some(PPLUS)) }).collect();
            Ok(json!({ "current": current, "profiles": shown }))
        })
        .await
    }

    /// The state after a change, and what of it could not be turned on.
    async fn changed(&self, failed: Vec<String>) -> Result<Value, String> {
        Ok(json!({ "state": self.state().await?, "failed": failed }))
    }

    /// Runs `f` with what an export of the profile `id` reads.
    async fn export<T: Send + 'static>(&self, id: &str, f: impl FnOnce(&str, &Choices, &export::From) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let (name, choices) = {
            let store = self.store().await?;
            (store.get(id)?.name.clone(), self.choices_in(&store, id).await?)
        };
        let skins = self.deps.shelf.read(|lib| {
            let files = |s: &ppo_skins::library::LibrarySkin| {
                let pictures = s.custom.iter().filter_map(|k| Some((k.clone(), lib.picture_path(&s.sha256, k)?))).collect();
                (s.clone(), lib.pac_path(&s.sha256), pictures)
            };
            lib.all().iter().map(files).collect::<Vec<_>>()
        });
        let (skins, user) = (skins.await?, self.deps.dolphin.netplay_user_folder());
        let (stages, music) = (self.deps.stages.clone(), self.deps.music.clone());
        blocking(move || f(&name, &choices, &export::From { skins, user, stages: &stages, music: &music })).await
    }

    async fn export_to(&self, p: ExportPayload) -> Result<Option<PathBuf>, String> {
        let name = file_name(&self.store().await?.get(&p.id)?.name);
        let Some(to) = (self.deps.save_as)(name, if p.files { "zip" } else { "json" }).await else { return Ok(None) };
        let at = to.clone();
        self.export(&p.id, move |name, choices, from| export::write(name, choices, from, p.parts, p.files, &at)).await?;
        LOG.info(format!("Exported a profile ({})", if p.files { "with files" } else { "links" }));
        (self.deps.show)(&to);
        Ok(Some(to))
    }

    async fn import(&self, events: &Events, p: ImportPayload) -> Result<Value, String> {
        let stop = {
            let mut importing = self.importing.lock().unwrap_or_else(|e| e.into_inner());
            if importing.is_some() {
                return Err("A profile is being imported already.".into());
            }
            let (tx, rx) = watch::channel(false);
            *importing = Some(tx);
            rx
        };
        let done = self.import_now(events, p, stop).await;
        *self.importing.lock().unwrap_or_else(|e| e.into_inner()) = None;
        done
    }

    async fn import_now(&self, events: &Events, p: ImportPayload, stop: watch::Receiver<bool>) -> Result<Value, String> {
        let path = p.path.clone();
        let (all, zip) = blocking(move || shared::read(&path)).await?.ok_or("This profile can't be read.")?;
        let shared = import::only(all, p.parts);
        let (events, last) = (events.clone(), StdMutex::new((usize::MAX, -1.0)));
        let told: import::Told = Arc::new(move |done, total, part| {
            let mut last = last.lock().unwrap_or_else(|e| e.into_inner());
            if done != last.0 || part - last.1 >= 0.005 {
                *last = (done, part);
                events.emit(PROFILES_PROGRESS, json!({ "done": done, "total": total, "part": part }));
            }
        });
        let Some(got) = import::bring(&self.libraries, shared, zip, stop, told).await? else { return Ok(json!({ "imported": null })) };
        let mut store = self.store().await?;
        let mut left = Vec::new();
        if let Some(name) = &p.name {
            // (On top of nothing: what is turned on is checked as any other import's.)
            let new = store.add(Some(name), &self.blank())?;
            left.extend(self.switch(&mut store, &new.id).await?);
        }
        left.extend(self.apply_too(got.choices).await?);
        drop(store);
        LOG.info(format!("Imported a profile{}: {} not had, {} without room", if p.name.is_some() { "" } else { " into the one that is on" }, got.failed.len(), left.len()));
        Ok(json!({ "imported": { "state": self.state().await?, "failed": got.failed, "leftOff": left, "hd": got.hd } }))
    }

    /// Drops the stage pictures that no profile shows any more.
    async fn tidy(&self) {
        let Ok(store) = self.store().await else { return };
        let others: Result<Vec<Choices>, String> = store.all().iter().filter(|p| p.id != store.current()).map(|p| store.read(&p.id)).collect();
        let stages = self.deps.stages.clone();
        // (With one that can't be read, nobody knows.)
        if let Ok(others) = others {
            let _ = blocking(move || {
                stages.prune_own_art(others.iter().map(|c| &c.stages));
                Ok(())
            })
            .await;
        }
    }
}

/// Registers the endpoints; answers the profiles, which the Wii page's card is made of too.
pub fn setup(registry: &mut Registry, events: Events, deps: ProfilesSetup) -> Arc<Profiles> {
    let profiles = Profiles::new(deps);
    if tokio::runtime::Handle::try_current().is_ok() {
        let p = profiles.clone();
        tokio::spawn(async move { p.tidy().await });
    }

    let p = profiles.clone();
    registry.handle("profiles_state", move |_: Empty| {
        let p = p.clone();
        async move { p.state().await.map_err(IpcError::new) }
    });
    let p = profiles.clone();
    registry.handle("profiles_create", move |CreatePayload { from }| {
        let p = p.clone();
        async move { p.changed(p.create(from).await.map_err(IpcError::new)?).await.map_err(IpcError::new) }
    });
    let p = profiles.clone();
    registry.handle("profiles_switch", move |IdPayload { id }| {
        let p = p.clone();
        async move {
            let failed = {
                let mut store = p.store().await.map_err(IpcError::new)?;
                p.switch(&mut store, &id).await.map_err(IpcError::new)?
            };
            p.changed(failed).await.map_err(IpcError::new)
        }
    });
    let p = profiles.clone();
    registry.handle("profiles_rename", move |RenamePayload { id, name }| {
        let p = p.clone();
        async move {
            p.store().await.and_then(|mut s| s.rename(&id, &name)).map_err(IpcError::new)?;
            p.changed(Vec::new()).await.map_err(IpcError::new)
        }
    });
    let p = profiles.clone();
    registry.handle("profiles_remove", move |IdPayload { id }| {
        let p = p.clone();
        async move { p.changed(p.remove(&id).await.map_err(IpcError::new)?).await.map_err(IpcError::new) }
    });
    let p = profiles.clone();
    registry.handle("profiles_exportAbout", move |IdPayload { id }| {
        let p = p.clone();
        async move { p.export(&id, |_, choices, from| export::about(choices, from)).await.map_err(IpcError::new) }
    });
    let p = profiles.clone();
    registry.handle("profiles_export", move |payload: ExportPayload| {
        let p = p.clone();
        async move { Ok(json!({ "path": p.export_to(payload).await.map_err(IpcError::new)? })) }
    });
    let p = profiles.clone();
    registry.handle("profiles_look", move |PathPayload { path }| {
        let p = p.clone();
        async move {
            let read = blocking(move || shared::read(&path)).await.map_err(IpcError::new)?;
            let look = match read {
                Some((shared, zip)) => Some(import::look(&p.libraries, &shared, zip).await.map_err(IpcError::new)?),
                None => None,
            };
            Ok(json!({ "profile": look }))
        }
    });
    let (p, e) = (profiles.clone(), events);
    registry.handle("profiles_import", move |payload: ImportPayload| {
        let (p, e) = (p.clone(), e.clone());
        async move {
            p.import(&e, payload).await.map_err(|e| {
                LOG.warn(format!("Profile not imported: {e}"));
                IpcError::new(e)
            })
        }
    });
    let p = profiles.clone();
    registry.handle("profiles_cancel", move |_: Empty| {
        if let Some(stop) = p.importing.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = stop.send(true);
        }
        async { Ok(Success::OK) }
    });
    profiles
}
