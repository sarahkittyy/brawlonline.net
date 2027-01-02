//! The skins of a profile (ppo-profiles, docs/design/skin-profiles.md): the choices read and set, and skins of a shared
//! profile added to the library without being turned on.

use super::*;
use crate::library::choices::SkinChoice;

/// A skin of a shared profile that is to be in the library.
#[derive(Debug, Clone, Default)]
pub struct WantedSkin {
    pub sha256: String,
    /// The SHA-256 of its file in what it came in, and that file's path there.
    pub file_sha256: Option<String>,
    pub path: Option<String>,
    pub name: String,
    /// The pictures the player gave it (their kind, a PNG).
    pub pictures: Vec<(String, Vec<u8>)>,
}

/// A mod's file with where it is from.
pub struct SharedFile {
    pub file: String,
    pub bytes: Vec<u8>,
    pub source: SkinSource,
    pub name: String,
    pub author: Option<String>,
}

/// The file `file_id` of the GameBanana mod `mod_id`, else the one an install would take: its author may have replaced it.
pub async fn fetch_mod(mod_id: u64, file_id: u64, on_bytes: ppo_mod_pack::sources::OnBytes) -> Result<SharedFile, String> {
    let (name, author, files) = gamebanana_mod(mod_id).await?;
    let file = files.iter().find(|f| f.id == file_id).or_else(|| best_file(&files)).ok_or("No file of this mod can be read")?;
    let got = Gamebanana.download(file, MAX_DOWNLOAD, Some(on_bytes)).await?;
    Ok(SharedFile { file: file.name.clone(), bytes: got.bytes, source: Gamebanana.source_of(&mod_id.to_string(), file), name, author: Some(author) })
}

/// The file a link stands for: SSBM Nucleus's page of a mod, or a file's own link.
pub async fn fetch_url(url: &str, on_bytes: ppo_mod_pack::sources::OnBytes) -> Result<SharedFile, String> {
    if let Some(n) = post_of(url) {
        return fetch_nucleus(n, Some(on_bytes)).await;
    }
    let got = fetch_link(url).await?;
    let name = got.name.rsplit_once('.').map_or(got.name.as_str(), |(s, _)| s).to_owned();
    Ok(SharedFile { file: got.name, bytes: got.bytes, source: SkinSource::Url { url: url.to_owned() }, name, author: None })
}

/// What was added: each skin by the sha256 it was shared under, with the one it has here; and those that are new.
#[derive(Debug, Default)]
pub struct AddedSkins {
    pub kept: BTreeMap<String, String>,
    pub new: Vec<String>,
}

fn add_wanted(lib: &mut Library, card: &Path, file: SharedFile, wanted: &[WantedSkin]) -> Result<AddedSkins, String> {
    let SharedFile { file, bytes, source, name, author } = file;
    let found = find_skins(files_of(&file, bytes)?);
    let alone = found.len() == 1 && wanted.len() == 1;
    let mut take: Vec<(String, String, Found)> = Vec::new();
    for f in found {
        let sha = crate::library::sha256_hex(&f.pac);
        let same = |w: &&WantedSkin| w.sha256 == sha || w.file_sha256.as_ref() == Some(&sha);
        let is = wanted.iter().find(same).or_else(|| wanted.iter().find(|w| alone || w.path.as_ref() == Some(&f.path)));
        if let Some(w) = is.filter(|w| !take.iter().any(|t| t.0 == w.sha256)) {
            take.push((w.sha256.clone(), sha, f));
        }
    }
    if take.is_empty() {
        return Err("No costume of a fighter found.".into());
    }
    let had: std::collections::BTreeSet<String> = lib.all().iter().map(|s| s.sha256.clone()).collect();
    let (ids, found): (Vec<_>, Vec<_>) = take.into_iter().map(|(id, sha, f)| ((id, sha, f.path.clone()), f)).unzip();
    let result = lib.add(found, Some(card), source, &name)?;
    let mut out = AddedSkins::default();
    for (id, sha, path) in ids {
        let same_file = |s: &&LibrarySkin| s.file_sha256.as_ref() == Some(&sha);
        let Some(skin) = result.added.iter().find(same_file).or_else(|| result.added.iter().find(|s| s.origin.as_ref() == Some(&path))) else { continue };
        let sha = skin.sha256.clone();
        if !had.contains(&sha) {
            if let Some(w) = wanted.iter().find(|w| w.sha256 == id) {
                let name: String = w.name.trim().chars().take(80).collect();
                if !name.is_empty() {
                    lib.rename(&sha, &name)?;
                }
                for (kind, png) in &w.pictures {
                    if let Err(e) = picture_of(png, kind).and_then(|img| lib.set_picture(&sha, kind, &img)) {
                        LOG.warn(format!("A shared skin's picture was left out: {e}"));
                    }
                }
            }
            out.new.push(sha.clone());
        }
        out.kept.insert(id, sha);
    }
    if out.kept.is_empty() {
        let why = result.refused.iter().find_map(|r| if let ImportRefusal::NotACostume { detail, .. } = r { Some(detail.clone()) } else { None });
        return Err(why.unwrap_or_else(|| "Can't be used with this fighter.".into()));
    }
    if let Some(a) = author {
        lib.set_author(&out.new, &a)?;
    }
    Ok(out)
}

impl Shelf {
    async fn with<T: Send + 'static>(&self, f: impl FnOnce(&mut Library, &Path) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let card = PathBuf::from((self.card)());
        with_library(&self.lock, &self.user_data, move |lib| f(lib, &card)).await.map_err(|e| e.message)
    }

    pub async fn choices(&self) -> Result<Vec<SkinChoice>, String> {
        self.with(|lib, _| Ok(lib.choices())).await
    }

    /// Exactly `choices`.
    pub async fn choose(&self, choices: Vec<SkinChoice>) -> Result<(), String> {
        self.with(move |lib, _| lib.choose(&choices)).await
    }

    /// `choices` on top of what is on; answers the names of the skins there was no room for.
    pub async fn choose_too(&self, choices: Vec<SkinChoice>) -> Result<Vec<String>, String> {
        self.with(move |lib, card| lib.choose_too(&choices, card)).await
    }

    /// Reads the library.
    pub async fn read<T: Send + 'static>(&self, f: impl FnOnce(&Library) -> T + Send + 'static) -> Result<T, String> {
        self.with(move |lib, _| Ok(f(lib))).await
    }

    /// Adds the skins `wanted` that are in `file`, off.
    pub async fn add_shared(&self, file: SharedFile, wanted: Vec<WantedSkin>) -> Result<AddedSkins, String> {
        let added = self.with(move |lib, card| add_wanted(lib, card, file, &wanted)).await?;
        let shas = added.new.clone();
        let new = self.read(move |lib| shas.iter().filter_map(|s| lib.get(s).cloned()).collect()).await?;
        self.thumbs.added(&ImportResult { added: new, refused: Vec::new() });
        Ok(added)
    }

    pub async fn remove_all(&self, shas: Vec<String>) -> Result<(), String> {
        shas.iter().for_each(|sha| self.thumbs.forget(sha));
        self.with(move |lib, _| lib.remove_all(&shas)).await
    }
}
